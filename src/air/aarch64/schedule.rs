// SPDX-License-Identifier: BSD-3-Clause
//! Bounded physical island scheduling for linked ARM64 blocks.
//!
//! The scheduler walks the final block order, inserts aligned literal pools
//! after bounded windows, and places one shared direct-call or tail-call
//! veneer per symbol and window when a previous copy is outside the modeled
//! reuse distance. Local cold edges keep a trampoline in their source window.
//! Every displacement is checked before a word is emitted. Old pool data is
//! dropped; branches, calls, origins, stack maps and register locations are
//! remapped to the new word stream.

use std::collections::BTreeMap;

use super::decoder::{Decoded, decode_word};
use super::encoding::{adr, b, bl, br, ldr_literal};
use super::link::{
    BranchForm, BranchRecord, LinkError, LinkOptions, Linked, LiteralRecord, LocalVeneerRecord,
    Origin, RegisterLocation, Relocation, RelocationKind, StackMap, VeneerRecord,
    link_with_options, reencode_branch, validate_linked,
};
use super::lower::{AdrRecord, Lowering};
use super::unwind::{UnwindError, UnwindPlan};

/// Bounds for physical scheduling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduleOptions {
    /// Maximum code words between island windows, excluding inserted pools.
    pub max_island_words: u32,
    /// Maximum absolute word distance for reusing an older veneer copy.
    /// Zero keeps reuse inside the current window only.
    pub veneer_window_words: u32,
    /// Literal pool start alignment in words. Two words is an 8-byte pool;
    /// each slot remains 8-byte aligned.
    pub literal_align_words: u32,
}

impl Default for ScheduleOptions {
    fn default() -> Self {
        Self {
            max_island_words: 1 << 16,
            veneer_window_words: 1 << 25,
            literal_align_words: 2,
        }
    }
}

/// Whether a placed veneer serves a direct or tail call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VeneerKind {
    Direct,
    Tail,
}

/// One physical veneer copy and its call sites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedVeneer {
    pub symbol: u32,
    pub kind: VeneerKind,
    pub window: u32,
    pub calls: Vec<usize>,
    pub veneer_word: usize,
    pub literal_word: usize,
}

/// One aligned literal slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedLiteral {
    pub symbol: u32,
    pub word: usize,
    pub window: u32,
}

/// One local trampoline in a window pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedTrampoline {
    pub branch_word: usize,
    pub veneer_word: usize,
    pub target_block: u32,
    pub window: u32,
}

/// One scheduled island window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleWindow {
    pub start_word: usize,
    pub end_word: usize,
    pub blocks: Vec<u32>,
    pub pool_start: usize,
    pub pool_end: usize,
    pub veneers: Vec<usize>,
    pub literals: Vec<usize>,
    pub trampolines: Vec<usize>,
}

/// A linked image after physical scheduling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scheduled {
    pub linked: Linked,
    pub windows: Vec<ScheduleWindow>,
    pub veneers: Vec<PlacedVeneer>,
    pub literals: Vec<PlacedLiteral>,
    pub trampolines: Vec<PlacedTrampoline>,
    /// Old word index to new word index, or `usize::MAX` for dropped pool data.
    pub source_map: Vec<usize>,
}

impl Scheduled {
    /// Move an unwind and exception plan onto the scheduled word stream.
    pub fn remap_unwind(&self, plan: &UnwindPlan) -> Result<UnwindPlan, UnwindError> {
        super::unwind::remap_unwind(plan, &self.source_map)
    }
}

/// Why physical scheduling failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    EmptyCode,
    BlockTooLarge { block: u32, words: usize },
    BlockOrder,
    WindowFallthrough(usize),
    BranchTooFar { word: usize, distance: i64 },
    DisplacementOverflow(usize),
    RecordOutsideCode(usize),
    DuplicateCall(usize),
    UnknownTarget(usize),
    MisalignedLiteral(usize),
    BadAlignment(u32),
    AdrOutOfRange(usize),
}

impl std::fmt::Display for ScheduleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyCode => write!(f, "the linked image has no code"),
            Self::BlockTooLarge { block, words } => {
                write!(
                    f,
                    "block {block} spans {words} words, over the island bound"
                )
            }
            Self::BlockOrder => write!(f, "block offsets are not increasing"),
            Self::WindowFallthrough(word) => {
                write!(f, "window ending at word {word} can fall into its pool")
            }
            Self::BranchTooFar { word, distance } => {
                write!(f, "word {word} cannot reach distance {distance}")
            }
            Self::DisplacementOverflow(word) => write!(f, "word {word} displacement overflowed"),
            Self::RecordOutsideCode(word) => write!(f, "record word {word} is not block code"),
            Self::DuplicateCall(word) => write!(f, "call word {word} has two records"),
            Self::UnknownTarget(word) => write!(f, "word {word} targets no block label"),
            Self::MisalignedLiteral(word) => write!(f, "literal word {word} is not aligned"),
            Self::BadAlignment(words) => {
                write!(f, "literal alignment {words} is not a power of two")
            }
            Self::AdrOutOfRange(word) => write!(f, "ADR record at word {word} is out of range"),
        }
    }
}

impl std::error::Error for ScheduleError {}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn encode_bytes(words: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes
}

fn distance(from: usize, to: usize) -> Result<i64, ScheduleError> {
    let from = i64::try_from(from).map_err(|_| ScheduleError::DisplacementOverflow(from))?;
    let to = i64::try_from(to).map_err(|_| ScheduleError::DisplacementOverflow(to))?;
    from.checked_mul(4)
        .and_then(|from| to.checked_mul(4).and_then(|to| to.checked_sub(from)))
        .ok_or(ScheduleError::DisplacementOverflow(from as usize))
}

fn code_end(linked: &Linked) -> usize {
    let total = linked.words();
    linked
        .veneers
        .iter()
        .map(|veneer| veneer.veneer_word)
        .chain(linked.tail_veneers.iter().map(|veneer| veneer.veneer_word))
        .chain(linked.local_veneers.iter().map(|veneer| veneer.veneer_word))
        .chain(linked.literals.iter().map(|literal| literal.word))
        .chain(linked.tables.iter().map(|table| table.base_word))
        .min()
        .unwrap_or(total)
}

fn block_index(blocks: &[u32], word: usize) -> Option<usize> {
    let byte = word.checked_mul(4)?;
    let target = u32::try_from(byte).ok()?;
    blocks.iter().position(|offset| *offset == target)
}

fn block_at(blocks: &[u32], word: usize, end: usize) -> Option<usize> {
    let mut found = None;
    for (index, offset) in blocks.iter().enumerate() {
        let start = (*offset as usize) / 4;
        if start <= word {
            found = Some(index);
        } else {
            break;
        }
    }
    found.filter(|index| {
        let stop = blocks
            .get(*index + 1)
            .map_or(end, |next| (*next as usize) / 4);
        word < stop
    })
}

fn is_terminal(word: u32) -> bool {
    matches!(
        decode_word(word),
        Ok(Decoded::Ret) | Ok(Decoded::Br { .. }) | Ok(Decoded::Branch { .. })
    )
}

/// Check existing ADR records against their final table bases before moving
/// any code. The scheduler rejects table data, but an out-of-range ADR is a
/// distinct, reportable failure.
pub fn validate_adr_ranges(linked: &Linked) -> Result<(), ScheduleError> {
    for record in &linked.adrs {
        if record.word >= linked.words() {
            return Err(ScheduleError::AdrOutOfRange(record.word));
        }
        let table = linked
            .tables
            .get(record.table as usize)
            .ok_or(ScheduleError::AdrOutOfRange(record.word))?;
        let dst = match decode_word(words(&linked.bytes)[record.word]) {
            Ok(Decoded::Adr { dst, .. }) => dst,
            _ => return Err(ScheduleError::AdrOutOfRange(record.word)),
        };
        let offset = i64::try_from(table.base_word)
            .ok()
            .and_then(|base| {
                i64::try_from(record.word)
                    .ok()
                    .and_then(|word| base.checked_sub(word))
            })
            .and_then(|words| words.checked_mul(4))
            .ok_or(ScheduleError::AdrOutOfRange(record.word))?;
        adr(dst, offset).map_err(|_| ScheduleError::AdrOutOfRange(record.word))?;
    }
    Ok(())
}

/// Schedule one linked image into bounded physical windows.
pub fn schedule_blocks(
    linked: &Linked,
    options: ScheduleOptions,
) -> Result<Scheduled, ScheduleError> {
    if !linked.adrs.is_empty() {
        validate_adr_ranges(linked)?;
    }
    validate_linked(linked).map_err(|_| ScheduleError::BlockOrder)?;
    if linked.blocks.is_empty() || linked.bytes.len() < 4 {
        return Err(ScheduleError::EmptyCode);
    }
    if options.literal_align_words == 0 || !options.literal_align_words.is_power_of_two() {
        return Err(ScheduleError::BadAlignment(options.literal_align_words));
    }
    let stream = words(&linked.bytes);
    let end = code_end(linked);
    if end == 0 || end > stream.len() {
        return Err(ScheduleError::EmptyCode);
    }
    let first = (linked.blocks[0] as usize) / 4;
    if first >= end {
        return Err(ScheduleError::EmptyCode);
    }
    for (index, offset) in linked.blocks.iter().enumerate() {
        let start = (*offset as usize) / 4;
        if start >= end {
            return Err(ScheduleError::BlockOrder);
        }
        if index > 0 && *offset < linked.blocks[index - 1] {
            return Err(ScheduleError::BlockOrder);
        }
    }

    let mut ranges = Vec::with_capacity(linked.blocks.len());
    for (index, offset) in linked.blocks.iter().enumerate() {
        let start = (*offset as usize) / 4;
        let stop = linked
            .blocks
            .get(index + 1)
            .map_or(end, |next| (*next as usize) / 4);
        if stop < start || stop > end {
            return Err(ScheduleError::BlockOrder);
        }
        ranges.push((start, stop));
    }

    // Calls are assigned to the window that contains their source word.
    let mut calls: BTreeMap<usize, (u32, VeneerKind)> = BTreeMap::new();
    for veneer in &linked.veneers {
        if calls
            .insert(veneer.call_word, (veneer.symbol, VeneerKind::Direct))
            .is_some()
        {
            return Err(ScheduleError::DuplicateCall(veneer.call_word));
        }
    }
    for veneer in &linked.tail_veneers {
        if calls
            .insert(veneer.call_word, (veneer.symbol, VeneerKind::Tail))
            .is_some()
        {
            return Err(ScheduleError::DuplicateCall(veneer.call_word));
        }
    }
    for word in calls.keys() {
        if *word < first || *word >= end {
            return Err(ScheduleError::RecordOutsideCode(*word));
        }
    }
    let expanded: std::collections::BTreeSet<usize> = linked
        .branches
        .iter()
        .filter(|branch| branch.form == BranchForm::Expanded)
        .map(|branch| branch.word)
        .collect();

    // Keep the original cold-edge mapping so each branch keeps a trampoline.
    let mut cold = BTreeMap::new();
    for veneer in &linked.local_veneers {
        if veneer.branch_word < first || veneer.branch_word >= end {
            return Err(ScheduleError::RecordOutsideCode(veneer.branch_word));
        }
        cold.insert(veneer.branch_word, veneer.target_block);
    }

    // Every ordinary branch site must still name a block label.
    let mut sites = Vec::new();
    for (block, &(start, stop)) in ranges.iter().enumerate() {
        for (word, &instruction) in stream.iter().enumerate().take(stop).skip(start) {
            let kind = match decode_word(instruction) {
                Ok(Decoded::Branch { offset }) => Some(offset),
                Ok(Decoded::BranchCond { offset, .. }) => Some(offset),
                Ok(Decoded::Cbz { offset, .. }) => Some(offset),
                _ => None,
            };
            let Some(offset) = kind else {
                continue;
            };
            if cold.contains_key(&word) || calls.contains_key(&word) || expanded.contains(&word) {
                continue;
            }
            let target = i64::try_from(word)
                .ok()
                .and_then(|word| word.checked_mul(4))
                .and_then(|byte| byte.checked_add(offset))
                .and_then(|byte| usize::try_from(byte / 4).ok())
                .and_then(|target| block_index(&linked.blocks, target))
                .ok_or(ScheduleError::UnknownTarget(word))?;
            sites.push((word, target, block, instruction));
        }
    }

    let mut windows: Vec<ScheduleWindow> = Vec::new();
    let mut window_blocks: Vec<Vec<u32>> = Vec::new();
    let mut current = Vec::new();
    let mut window_start = ranges[0].0;
    for (block, &(start, stop)) in ranges.iter().enumerate() {
        let length = stop.saturating_sub(start);
        if length > options.max_island_words as usize {
            return Err(ScheduleError::BlockTooLarge {
                block: block as u32,
                words: length,
            });
        }
        if !current.is_empty()
            && stop.saturating_sub(window_start) > options.max_island_words as usize
        {
            window_blocks.push(std::mem::take(&mut current));
            window_start = start;
        }
        if current.is_empty() {
            window_start = start;
        }
        current.push(block as u32);
    }
    if !current.is_empty() {
        window_blocks.push(current);
    }
    let mut block_window = vec![0usize; linked.blocks.len()];
    for (index, blocks) in window_blocks.iter().enumerate() {
        for block in blocks {
            block_window[*block as usize] = index;
        }
        windows.push(ScheduleWindow {
            start_word: ranges[blocks[0] as usize].0,
            end_word: ranges[*blocks.last().unwrap() as usize].1,
            blocks: blocks.clone(),
            pool_start: 0,
            pool_end: 0,
            veneers: Vec::new(),
            literals: Vec::new(),
            trampolines: Vec::new(),
        });
    }
    if windows.is_empty() {
        return Err(ScheduleError::EmptyCode);
    }
    // A window that can fall through gets a synthetic branch over its pool.
    let mut overruns: Vec<(usize, usize)> = Vec::new();

    let mut source_map = vec![usize::MAX; stream.len()];
    let mut out = Vec::with_capacity(stream.len() + 32);
    let mut new_blocks = vec![0u32; linked.blocks.len()];
    for word in 0..first {
        source_map[word] = out.len();
        out.push(stream[word]);
    }

    let next_starts: Vec<Option<usize>> = (0..windows.len())
        .map(|index| {
            windows
                .get(index + 1)
                .and_then(|window| window.blocks.first().copied())
        })
        .map(|block| block.map(|block| block as usize))
        .collect();
    let mut placements: Vec<PlacedVeneer> = Vec::new();
    let mut literals: Vec<PlacedLiteral> = Vec::new();
    let mut trampolines: Vec<PlacedTrampoline> = Vec::new();
    let mut cold_map: BTreeMap<usize, usize> = BTreeMap::new();

    for (index, window) in windows.iter_mut().enumerate() {
        let window_index = index as u32;
        for block in &window.blocks {
            let block = *block as usize;
            let (start, stop) = ranges[block];
            new_blocks[block] = u32::try_from(out.len() * 4)
                .map_err(|_| ScheduleError::DisplacementOverflow(out.len()))?;
            for word in start..stop {
                source_map[word] = out.len();
                out.push(stream[word]);
            }
        }
        let falls_through = window.end_word == 0 || !is_terminal(stream[window.end_word - 1]);
        if falls_through {
            let Some(next_block) = next_starts[index] else {
                return Err(ScheduleError::WindowFallthrough(window.end_word));
            };
            let overrun = out.len();
            out.push(0);
            overruns.push((overrun, next_block));
        }
        let code_stop = out.len();
        let mut window_placements = Vec::new();
        for (&old_call, &(symbol, kind)) in &calls {
            if block_window[block_at(&linked.blocks, old_call, end)
                .ok_or(ScheduleError::RecordOutsideCode(old_call))?]
                != index
            {
                continue;
            }
            let call_word = source_map[old_call];
            if call_word == usize::MAX {
                return Err(ScheduleError::RecordOutsideCode(old_call));
            }
            let mut existing = None;
            for (placement_id, placement) in placements.iter().enumerate() {
                if placement.symbol != symbol
                    || placement.kind != kind
                    || placement.veneer_word == 0
                {
                    continue;
                }
                let reusable = if placement.window == window_index {
                    true
                } else if options.veneer_window_words == 0 {
                    false
                } else {
                    distance(placement.veneer_word, call_word)
                        .map(|offset| {
                            offset.unsigned_abs() / 4 <= u64::from(options.veneer_window_words)
                        })
                        .unwrap_or(false)
                };
                if reusable {
                    existing = Some(placement_id);
                    break;
                }
            }
            if let Some(existing) = existing {
                placements[existing].calls.push(call_word);
            } else if let Some(current) = placements.iter().position(|placement| {
                placement.symbol == symbol
                    && placement.kind == kind
                    && placement.window == window_index
                    && placement.veneer_word == 0
            }) {
                placements[current].calls.push(call_word);
            } else {
                let placement = PlacedVeneer {
                    symbol,
                    kind,
                    window: window_index,
                    calls: vec![call_word],
                    veneer_word: 0,
                    literal_word: 0,
                };
                placements.push(placement);
                window_placements.push(placements.len() - 1);
            }
        }

        for (&old_branch, &target_block) in &cold {
            if block_window[block_at(&linked.blocks, old_branch, end)
                .ok_or(ScheduleError::RecordOutsideCode(old_branch))?]
                != index
            {
                continue;
            }
            if let Some((_, existing)) = cold_map.iter().find(|(old, id)| {
                let word = **old;
                block_window
                    .get(block_at(&linked.blocks, word, end).unwrap_or(0))
                    .copied()
                    == Some(index)
                    && trampolines[**id].target_block == target_block
            }) {
                cold_map.insert(old_branch, *existing);
                continue;
            }
            let trampoline = PlacedTrampoline {
                branch_word: old_branch,
                veneer_word: 0,
                target_block,
                window: window_index,
            };
            trampolines.push(trampoline);
            let id = trampolines.len() - 1;
            cold_map.insert(old_branch, id);
            window.trampolines.push(id);
        }

        let needs_pool = !window_placements.is_empty() || !window.trampolines.is_empty();
        if !needs_pool {
            window.pool_start = code_stop;
            window.pool_end = code_stop;
            continue;
        }
        window.pool_start = code_stop;
        let align = options.literal_align_words as usize;
        while out.len() % align != 0 {
            out.push(0);
        }
        // Literal slots are allocated before the veneer code that loads them.
        for &placement_id in &window_placements {
            let word = out.len();
            if word % 2 != 0 {
                return Err(ScheduleError::MisalignedLiteral(word));
            }
            out.push(0);
            out.push(0);
            placements[placement_id].literal_word = word;
            let ledger = PlacedLiteral {
                symbol: placements[placement_id].symbol,
                word,
                window: window_index,
            };
            window.literals.push(literals.len());
            literals.push(ledger);
        }
        for &trampoline_id in &window.trampolines {
            let word = out.len();
            out.push(0);
            trampolines[trampoline_id].veneer_word = word;
        }
        for &placement_id in &window_placements {
            let veneer_word = out.len();
            let literal_word = placements[placement_id].literal_word;
            let offset = distance(veneer_word, literal_word)?;
            let load = ldr_literal(16, offset).map_err(|_| ScheduleError::BranchTooFar {
                word: veneer_word,
                distance: offset,
            })?;
            out.push(load);
            out.push(br(16).map_err(|_| ScheduleError::DisplacementOverflow(veneer_word))?);
            placements[placement_id].veneer_word = veneer_word;
            window.veneers.push(placement_id);
        }
        window.pool_end = out.len();
    }

    // Patch cold trampolines now that every block has its final offset.
    for trampoline in &trampolines {
        let target = new_blocks[trampoline.target_block as usize] as usize / 4;
        let offset = distance(trampoline.veneer_word, target)?;
        out[trampoline.veneer_word] = b(offset).map_err(|_| ScheduleError::BranchTooFar {
            word: trampoline.veneer_word,
            distance: offset,
        })?;
    }

    // Point every call, including calls that reused an older window copy,
    // at its selected veneer now that all pool positions are final.
    for placement in &placements {
        for &call_word in &placement.calls {
            let offset = distance(call_word, placement.veneer_word)?;
            let encoded = match placement.kind {
                VeneerKind::Direct => bl(offset),
                VeneerKind::Tail => b(offset),
            }
            .map_err(|_| ScheduleError::BranchTooFar {
                word: call_word,
                distance: offset,
            })?;
            out[call_word] = encoded;
        }
    }

    // Re-encode every ordinary branch against the final block offsets.
    for (word, target, _, instruction) in &sites {
        let new_word = source_map[*word];
        if new_word == usize::MAX {
            return Err(ScheduleError::RecordOutsideCode(*word));
        }
        let target_word = new_blocks[*target] as usize / 4;
        out[new_word] =
            reencode_branch(*instruction, new_word, target_word).map_err(|error| match error {
                LinkError::BranchTooFar { distance, .. } => ScheduleError::BranchTooFar {
                    word: new_word,
                    distance,
                },
                _ => ScheduleError::UnknownTarget(*word),
            })?;
    }

    // Cold branch words are ordinary branch instructions too. Shared
    // trampolines still keep one record per original branch word.
    for (&branch_word, &trampoline_id) in &cold_map {
        let new_word = source_map[branch_word];
        if new_word == usize::MAX {
            return Err(ScheduleError::RecordOutsideCode(branch_word));
        }
        let offset = distance(new_word, trampolines[trampoline_id].veneer_word)?;
        out[new_word] = b(offset).map_err(|_| ScheduleError::BranchTooFar {
            word: new_word,
            distance: offset,
        })?;
    }

    for &(overrun_word, next_block) in &overruns {
        let target_word = new_blocks[next_block] as usize / 4;
        let offset = distance(overrun_word, target_word)?;
        out[overrun_word] = b(offset).map_err(|_| ScheduleError::BranchTooFar {
            word: overrun_word,
            distance: offset,
        })?;
    }

    // Relocate jump-table data after all windows and pools. Each table base
    // starts on an eight-byte boundary and every entry is a signed 64-bit
    // target-minus-base displacement.
    let mut tables = Vec::with_capacity(linked.tables.len());
    for table in &linked.tables {
        if out.len() % 2 != 0 {
            out.push(0);
        }
        let base_word = out.len();
        let mut entries = Vec::with_capacity(table.entries.len());
        for &(_, target) in &table.entries {
            if target as usize >= new_blocks.len() {
                return Err(ScheduleError::UnknownTarget(base_word));
            }
            let entry_word = out.len();
            out.push(0);
            out.push(0);
            entries.push((entry_word, target));
        }
        tables.push(super::lower::LinkedJumpTable { base_word, entries });
    }
    for table in &tables {
        for &(entry_word, target) in &table.entries {
            let target_word = new_blocks[target as usize] as usize / 4;
            let value = (target_word as i64 - table.base_word as i64) * 4;
            out[entry_word] = value as u32;
            out[entry_word + 1] = (value >> 32) as u32;
        }
    }
    let mut adrs = Vec::with_capacity(linked.adrs.len());
    for record in &linked.adrs {
        let new_word = source_map[record.word];
        if new_word == usize::MAX {
            return Err(ScheduleError::RecordOutsideCode(record.word));
        }
        let table = tables
            .get(record.table as usize)
            .ok_or(ScheduleError::AdrOutOfRange(record.word))?;
        let Some(&instruction) = stream.get(record.word) else {
            return Err(ScheduleError::AdrOutOfRange(record.word));
        };
        let Ok(Decoded::Adr { dst, .. }) = decode_word(instruction) else {
            return Err(ScheduleError::AdrOutOfRange(record.word));
        };
        let offset = distance(new_word, table.base_word)?;
        out[new_word] = adr(dst, offset).map_err(|_| ScheduleError::AdrOutOfRange(record.word))?;
        adrs.push(AdrRecord {
            word: new_word,
            table: record.table,
        });
    }

    let map = |word: usize| -> Result<usize, ScheduleError> {
        let mapped = source_map.get(word).copied().unwrap_or(usize::MAX);
        if mapped == usize::MAX {
            Err(ScheduleError::RecordOutsideCode(word))
        } else {
            Ok(mapped)
        }
    };
    let origins = linked
        .origins
        .iter()
        .map(|origin| {
            Ok(Origin {
                word: map(origin.word)?,
                bytecode_index: origin.bytecode_index,
            })
        })
        .collect::<Result<Vec<_>, ScheduleError>>()?;
    let stack_maps = linked
        .stack_maps
        .iter()
        .map(|map_entry| {
            Ok(StackMap {
                word: map(map_entry.word)?,
                live: map_entry.live.clone(),
            })
        })
        .collect::<Result<Vec<_>, ScheduleError>>()?;
    let register_locations = linked
        .register_locations
        .iter()
        .map(|location| {
            Ok(RegisterLocation {
                word: map(location.word)?,
                register: location.register,
                slot: location.slot,
            })
        })
        .collect::<Result<Vec<_>, ScheduleError>>()?;

    let mut veneers = Vec::new();
    let mut tail_veneers = Vec::new();
    let mut literals_out = Vec::new();
    let mut relocations = Vec::new();
    for placement in &placements {
        let (ledger, relocation, slot) = match placement.kind {
            VeneerKind::Direct => (
                &mut veneers,
                RelocationKind::Call26,
                RelocationKind::Literal19,
            ),
            VeneerKind::Tail => (
                &mut tail_veneers,
                RelocationKind::Tail26,
                RelocationKind::Literal19,
            ),
        };
        for &call in &placement.calls {
            ledger.push(VeneerRecord {
                call_word: call,
                veneer_word: placement.veneer_word,
                symbol: placement.symbol,
            });
            relocations.push(Relocation {
                word: call,
                symbol: placement.symbol,
                kind: relocation,
            });
        }
        relocations.push(Relocation {
            word: placement.veneer_word,
            symbol: placement.symbol,
            kind: slot,
        });
        relocations.push(Relocation {
            word: placement.literal_word,
            symbol: placement.symbol,
            kind: RelocationKind::Absolute64,
        });
    }
    for literal in &literals {
        literals_out.push(LiteralRecord {
            word: literal.word,
            symbol: literal.symbol,
        });
    }
    let local_veneers = cold_map
        .iter()
        .map(|(&branch_word, &trampoline_id)| {
            Ok(LocalVeneerRecord {
                branch_word: map(branch_word)?,
                veneer_word: trampolines[trampoline_id].veneer_word,
                target_block: trampolines[trampoline_id].target_block,
            })
        })
        .collect::<Result<Vec<_>, ScheduleError>>()?;
    let mut branches: Vec<BranchRecord> = linked
        .branches
        .iter()
        .filter_map(|branch| {
            if calls.contains_key(&branch.word) {
                return None;
            }
            let word = source_map.get(branch.word).copied().unwrap_or(usize::MAX);
            (word != usize::MAX).then_some(BranchRecord {
                word,
                form: branch.form,
            })
        })
        .collect();
    for trampoline in &trampolines {
        let word = map(trampoline.branch_word)?;
        if !branches
            .iter()
            .any(|branch| branch.word == word && branch.form == BranchForm::Trampolined)
        {
            branches.push(BranchRecord {
                word,
                form: BranchForm::Trampolined,
            });
        }
    }
    for &(overrun_word, _) in &overruns {
        branches.push(BranchRecord {
            word: overrun_word,
            form: BranchForm::Compact,
        });
    }
    branches.sort_by_key(|branch| branch.word);

    let scheduled = Linked {
        bytes: encode_bytes(&out),
        blocks: new_blocks,
        origins,
        stack_maps,
        register_locations,
        relocations,
        branches,
        veneers,
        tail_veneers,
        local_veneers,
        literals: literals_out,
        tables,
        adrs,
    };
    validate_linked(&scheduled).map_err(|_| ScheduleError::BlockOrder)?;
    Ok(Scheduled {
        linked: scheduled,
        windows,
        veneers: placements,
        literals,
        trampolines,
        source_map,
    })
}

/// Link an input and then schedule its final blocks.
pub fn schedule_lowering(
    lowering: &Lowering,
    link_options: LinkOptions,
    options: ScheduleOptions,
) -> Result<Scheduled, ScheduleError> {
    let linked = link_with_options(
        super::link::LinkInput::from_lowering(lowering),
        link_options,
    )
    .map_err(|_| ScheduleError::BlockOrder)?;
    schedule_blocks(&linked, options)
}
