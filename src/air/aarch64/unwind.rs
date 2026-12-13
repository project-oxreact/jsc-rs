// SPDX-License-Identifier: BSD-3-Clause
//! Frame stack maps and unwind intervals from final linked offsets.
//!
//! The frame plan owns the actual prologue, epilogue, call area, scratch
//! area, spills and callee saves. This module combines that plan with the
//! final block offsets after layout and relaxation, so an unwind consumer
//! sees the real `sp` adjustment and saved registers at each instruction.
//! Records are bounded to the final block region; veneers, literals and jump
//! tables after the blocks are not described as body instructions.

use super::decoder::{Decoded, decode_word};
use super::frame::SaveSlot;
use super::link::{Linked, RegisterLocation};
use super::lower::Lowering;
use crate::air::Bank;

/// One final instruction range with a constant frame adjustment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnwindInterval {
    pub start_word: usize,
    pub end_word: usize,
    /// `sp` displacement from the entry value while this range runs.
    pub sp_offset: i64,
    pub frame_size: u32,
    pub saves: Vec<SaveSlot>,
}

/// Frame areas, safepoints and saved registers for a stack map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameStackMap {
    pub frame_size: u32,
    pub call_area: u32,
    pub scratch_area: u32,
    pub save_area: u32,
    pub spill_area: u32,
    pub saves: Vec<SaveSlot>,
    /// Final words that carry a slow-exit stack map.
    pub safepoints: Vec<usize>,
    /// Final words where an allocated value lives in a stack slot.
    pub registers: Vec<RegisterLocation>,
}

/// One modeled exception range and its final handler word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExceptionInterval {
    pub start_word: usize,
    pub end_word: usize,
    pub handler_word: usize,
}

/// Unwind intervals plus the frame map they describe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnwindPlan {
    pub intervals: Vec<UnwindInterval>,
    pub stack_map: FrameStackMap,
    pub exceptions: Vec<ExceptionInterval>,
}

/// Why unwind metadata could not be derived.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnwindError {
    EmptyCode,
    Offset(usize),
    Order(usize),
    Handler(usize),
    Overflow(usize),
}

impl std::fmt::Display for UnwindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyCode => write!(f, "the final code is empty"),
            Self::Offset(word) => write!(f, "final offset {word} is outside the code"),
            Self::Order(word) => write!(f, "metadata order is invalid at word {word}"),
            Self::Handler(word) => write!(f, "exception handler {word} is outside the code"),
            Self::Overflow(word) => write!(f, "metadata arithmetic overflowed at word {word}"),
        }
    }
}

impl std::error::Error for UnwindError {}

fn code_end(linked: &Linked, words: usize) -> usize {
    linked
        .tables
        .first()
        .map_or(words, |table| table.base_word)
        .min(
            linked
                .veneers
                .iter()
                .map(|veneer| veneer.call_word.min(veneer.veneer_word))
                .chain(
                    linked
                        .tail_veneers
                        .iter()
                        .map(|veneer| veneer.call_word.min(veneer.veneer_word)),
                )
                .chain(linked.local_veneers.iter().map(|veneer| veneer.branch_word))
                .chain(linked.local_veneers.iter().map(|veneer| veneer.veneer_word))
                .chain(linked.literals.iter().map(|literal| literal.word))
                .min()
                .unwrap_or(words),
        )
}

fn stream_words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn push_interval(
    intervals: &mut Vec<UnwindInterval>,
    start: usize,
    end: usize,
    sp_offset: i64,
    frame_size: u32,
    saves: &[SaveSlot],
) {
    if start >= end {
        return;
    }
    if let Some(last) = intervals.last_mut()
        && last.end_word == start
        && last.sp_offset == sp_offset
        && last.saves == saves
    {
        last.end_word = end;
        return;
    }
    intervals.push(UnwindInterval {
        start_word: start,
        end_word: end,
        sp_offset,
        frame_size,
        saves: saves.to_vec(),
    });
}

/// Whether `word` changes `sp`, and by how much. A register add/sub is
/// resolved by the caller because the amount lives in `scratch0`.
fn sp_delta(word: u32) -> Option<i64> {
    match decode_word(word) {
        Ok(Decoded::PushFpLr) => Some(-16),
        Ok(Decoded::PopFpLr) => Some(16),
        Ok(Decoded::SubImm {
            dst: 31,
            src: 31,
            value,
            ..
        }) => Some(-i64::from(value)),
        Ok(Decoded::AddImm {
            dst: 31,
            src: 31,
            value,
            ..
        }) => Some(i64::from(value)),
        _ => Some(0),
    }
}

fn is_register_reservation(word: u32) -> bool {
    matches!(decode_word(word), Ok(Decoded::AddSpReg { sub: true, .. }))
}

fn is_register_release(word: u32) -> bool {
    matches!(decode_word(word), Ok(Decoded::AddSpReg { sub: false, .. }))
}

/// Derive unwind intervals from the final block offsets and frame operations.
pub fn derive_unwind(lowering: &Lowering, linked: &Linked) -> Result<UnwindPlan, UnwindError> {
    let total_words = linked.bytes.len() / 4;
    if total_words == 0 {
        return Err(UnwindError::EmptyCode);
    }
    let stream = stream_words(&linked.bytes);
    let end = code_end(linked, total_words);
    if end == 0 || end > total_words {
        return Err(UnwindError::EmptyCode);
    }
    for block in &linked.blocks {
        if (*block as usize) / 4 >= end {
            return Err(UnwindError::Offset((*block as usize) / 4));
        }
    }
    let frame = &lowering.frame;
    let prologue_len = frame.prologue.len();
    if prologue_len == 0 || prologue_len > end {
        return Err(UnwindError::Offset(prologue_len));
    }
    let body_offset = -16 - i64::from(frame.frame_size);
    let mut intervals = Vec::new();

    // Prologue rows: the push establishes the saved fp/lr pair, then the
    // reservation establishes the body adjustment. Until the whole prologue
    // runs, no callee save is claimed.
    let mut state = 0i64;
    let mut start = 0usize;
    for (word, &instruction) in stream[..prologue_len].iter().enumerate() {
        let next = if is_register_reservation(instruction) {
            body_offset
        } else {
            state + sp_delta(instruction).unwrap_or(0)
        };
        if next != state {
            push_interval(
                &mut intervals,
                start,
                word + 1,
                state,
                frame.frame_size,
                &[],
            );
            start = word + 1;
            state = next;
        }
    }
    // If a large-frame reservation was not decoded, the plan still owns the
    // exact body adjustment, so the remaining prologue words keep the last
    // decoded state and the body starts at the first block.
    push_interval(
        &mut intervals,
        start,
        prologue_len,
        state,
        frame.frame_size,
        &[],
    );

    let mut starts: Vec<usize> = linked
        .blocks
        .iter()
        .map(|offset| (*offset as usize) / 4)
        .filter(|start| *start < end)
        .collect();
    starts.sort_unstable();
    starts.dedup();
    for (index, &block_start) in starts.iter().enumerate() {
        let block_end = starts.get(index + 1).copied().unwrap_or(end);
        if block_end <= block_start {
            continue;
        }
        let epilogue_len = frame.epilogue.len();
        let epilogue_start = block_end.checked_sub(epilogue_len).filter(|&epi| {
            epi >= block_start
                && epi >= prologue_len
                && stream[epi..block_end] == frame.epilogue[..]
        });
        match epilogue_start {
            Some(epi) => {
                push_interval(
                    &mut intervals,
                    block_start,
                    epi,
                    body_offset,
                    frame.frame_size,
                    &frame.saves,
                );
                let mut epilogue_state = body_offset;
                let mut epilogue_row = epi;
                for (word, &instruction) in frame.epilogue.iter().enumerate() {
                    let at = epi + word;
                    let next = if is_register_release(instruction) {
                        // The release restores the 16-byte fp/lr push.
                        -16
                    } else {
                        epilogue_state + sp_delta(instruction).unwrap_or(0)
                    };
                    if next != epilogue_state {
                        let saves: &[SaveSlot] = if epilogue_state <= -16 {
                            &frame.saves
                        } else {
                            &[]
                        };
                        push_interval(
                            &mut intervals,
                            epilogue_row,
                            at + 1,
                            epilogue_state,
                            frame.frame_size,
                            saves,
                        );
                        epilogue_row = at + 1;
                        epilogue_state = next;
                    }
                }
                let saves: &[SaveSlot] = if epilogue_state <= -16 {
                    &frame.saves
                } else {
                    &[]
                };
                push_interval(
                    &mut intervals,
                    epilogue_row,
                    block_end,
                    epilogue_state,
                    frame.frame_size,
                    saves,
                );
            }
            None => push_interval(
                &mut intervals,
                block_start,
                block_end,
                body_offset,
                frame.frame_size,
                &frame.saves,
            ),
        }
    }
    intervals.sort_by_key(|interval| (interval.start_word, interval.end_word));
    if let Some(first) = intervals.first()
        && first.start_word != 0
    {
        intervals.insert(
            0,
            UnwindInterval {
                start_word: 0,
                end_word: first.start_word,
                sp_offset: 0,
                frame_size: frame.frame_size,
                saves: Vec::new(),
            },
        );
    }
    for interval in &intervals {
        if interval.start_word > interval.end_word || interval.end_word > end {
            return Err(UnwindError::Offset(interval.end_word));
        }
    }
    let mut safepoints: Vec<usize> = linked
        .stack_maps
        .iter()
        .map(|map| map.word)
        .filter(|word| *word < end)
        .collect();
    safepoints.sort_unstable();
    safepoints.dedup();
    let registers = linked
        .register_locations
        .iter()
        .filter(|location| location.word < end)
        .copied()
        .collect();
    Ok(UnwindPlan {
        intervals,
        exceptions: Vec::new(),
        stack_map: FrameStackMap {
            frame_size: frame.frame_size,
            call_area: frame.call_area,
            scratch_area: frame.scratch_area,
            save_area: frame.save_area,
            spill_area: frame.spill_area,
            saves: frame.saves.clone(),
            safepoints,
            registers,
        },
    })
}

/// Remap a plan from pre-layout words to final words.
pub fn remap_unwind(plan: &UnwindPlan, map: &[usize]) -> Result<UnwindPlan, UnwindError> {
    let remap = |word: usize| -> Result<usize, UnwindError> {
        map.get(word)
            .copied()
            .filter(|word| *word != usize::MAX)
            .ok_or(UnwindError::Offset(word))
    };
    let remap_boundary = |word: usize| -> Result<usize, UnwindError> {
        if let Some(mapped) = map.get(word).copied().filter(|word| *word != usize::MAX) {
            return Ok(mapped);
        }
        if word > 0
            && let Some(mapped) = map
                .get(word - 1)
                .copied()
                .filter(|word| *word != usize::MAX)
        {
            return mapped.checked_add(1).ok_or(UnwindError::Offset(word));
        }
        Err(UnwindError::Offset(word))
    };
    let intervals = plan
        .intervals
        .iter()
        .map(|interval| {
            Ok(UnwindInterval {
                start_word: remap(interval.start_word)?,
                end_word: remap_boundary(interval.end_word)?,
                sp_offset: interval.sp_offset,
                frame_size: interval.frame_size,
                saves: interval.saves.clone(),
            })
        })
        .collect::<Result<Vec<_>, UnwindError>>()?;
    let exceptions = plan
        .exceptions
        .iter()
        .map(|exception| {
            Ok(ExceptionInterval {
                start_word: remap(exception.start_word)?,
                end_word: remap_boundary(exception.end_word)?,
                handler_word: remap(exception.handler_word)?,
            })
        })
        .collect::<Result<Vec<_>, UnwindError>>()?;
    let safepoints = plan
        .stack_map
        .safepoints
        .iter()
        .map(|word| remap(*word))
        .collect::<Result<Vec<_>, UnwindError>>()?;
    let registers = plan
        .stack_map
        .registers
        .iter()
        .map(|location| {
            Ok(RegisterLocation {
                word: remap(location.word)?,
                register: location.register,
                slot: location.slot,
            })
        })
        .collect::<Result<Vec<_>, UnwindError>>()?;
    Ok(UnwindPlan {
        intervals,
        exceptions,
        stack_map: FrameStackMap {
            frame_size: plan.stack_map.frame_size,
            call_area: plan.stack_map.call_area,
            scratch_area: plan.stack_map.scratch_area,
            save_area: plan.stack_map.save_area,
            spill_area: plan.stack_map.spill_area,
            saves: plan.stack_map.saves.clone(),
            safepoints,
            registers,
        },
    })
}

/// Validate a final unwind and exception plan against a word bound.
pub fn validate_unwind(plan: &UnwindPlan, words: usize) -> Result<(), UnwindError> {
    if words == 0 {
        return Err(UnwindError::EmptyCode);
    }
    if plan.intervals.is_empty() {
        return Err(UnwindError::EmptyCode);
    }
    let mut previous_end = 0usize;
    for interval in &plan.intervals {
        if interval.start_word >= interval.end_word {
            return Err(UnwindError::Order(interval.start_word));
        }
        if interval.start_word < previous_end {
            return Err(UnwindError::Order(interval.start_word));
        }
        if interval.end_word > words {
            return Err(UnwindError::Offset(interval.end_word));
        }
        if interval.sp_offset > 0 || interval.sp_offset < -(i64::from(interval.frame_size) + 16) {
            return Err(UnwindError::Overflow(interval.start_word));
        }
        for save in &interval.saves {
            if save.offset_from_sp < 0 || save.offset_from_sp > i64::from(interval.frame_size) {
                return Err(UnwindError::Overflow(interval.start_word));
            }
            let end = save
                .offset_from_sp
                .checked_add(8)
                .ok_or(UnwindError::Overflow(interval.start_word))?;
            if end > i64::from(interval.frame_size) {
                return Err(UnwindError::Overflow(interval.start_word));
            }
        }
        previous_end = interval.end_word;
    }
    let mut previous_exception_end = 0usize;
    for exception in &plan.exceptions {
        if exception.start_word >= exception.end_word {
            return Err(UnwindError::Order(exception.start_word));
        }
        if exception.start_word < previous_exception_end || exception.end_word > words {
            return Err(UnwindError::Offset(exception.start_word));
        }
        if exception.handler_word >= words {
            return Err(UnwindError::Handler(exception.handler_word));
        }
        previous_exception_end = exception.end_word;
    }
    let mut previous_safepoint = 0usize;
    for &word in &plan.stack_map.safepoints {
        if word >= words {
            return Err(UnwindError::Offset(word));
        }
        if word < previous_safepoint {
            return Err(UnwindError::Order(word));
        }
        previous_safepoint = word;
    }
    for location in &plan.stack_map.registers {
        if location.word >= words {
            return Err(UnwindError::Offset(location.word));
        }
        if location.slot >= 0 || i64::from(location.slot) < -i64::from(plan.stack_map.frame_size) {
            return Err(UnwindError::Overflow(location.word));
        }
    }
    Ok(())
}

/// Whether every interval lies inside the executable block region.
#[must_use]
pub fn intervals_are_bounded(plan: &UnwindPlan, words: usize) -> bool {
    plan.intervals
        .iter()
        .all(|interval| interval.start_word <= interval.end_word && interval.end_word <= words)
}

/// The interval that covers `word`, when one exists.
#[must_use]
pub fn interval_at(plan: &UnwindPlan, word: usize) -> Option<&UnwindInterval> {
    plan.intervals
        .iter()
        .find(|interval| interval.start_word <= word && word < interval.end_word)
}

/// Count saved registers in a bank for one interval.
#[must_use]
pub fn interval_saves(interval: &UnwindInterval, bank: Bank) -> usize {
    interval
        .saves
        .iter()
        .filter(|save| save.bank == bank)
        .count()
}
