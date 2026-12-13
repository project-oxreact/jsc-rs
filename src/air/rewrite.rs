// Adapted from WebKit Source/JavaScriptCore/b3/air/AirAllocateRegistersByGreedy.cpp
// (`emitSpillCodeAndEnqueueNewTmps` loads a spilled use before the instruction
// and stores a spilled def after it, and one fresh temporary serves a tied
// use/def; `moveOpcode` selects a 4, 8, or 16 byte move). The fresh temporary
// is given a free physical register instead of being enqueued for another
// coloring pass. Constant rematerialization, an in-place stack operand, and a
// stack slot used as scratch are refused.
// See air/WEBKIT-LICENSES for the original notice and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause

//! Per-instruction loads and stores for a verified spill plan.
//!
//! Each spilled mention is replaced by one physical scratch of its bank.
//! The scratch is the first palette register that is not live and not an
//! overlapping operand at the points [`interval_for_spill`] covers. A tied
//! use and def share that scratch: the load happens before the instruction
//! and the store after it. Fills at one instruction are one shuffle, and
//! spills at that instruction are another. Nothing is emitted.

use super::{
    AllocateOptions, Allocation, AllocationFault, Bank, BankAllocation, Code, Error, FixKind,
    Fixup, Inst, Options, ParallelCopy, Role, ShuffleError, ShuffleLoc, ShufflePlan,
    ShuffleScratch, SpillSlot, Timing, Tmp, analyze, plan_shuffle, verify_allocation,
};
use std::collections::{BTreeMap, BTreeSet};

/// Loads or stores inserted around one instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpillRewrite {
    /// One entry per instruction, in block order.
    pub insts: Vec<InstSpill>,
}

/// The memory moves around one instruction and the physical register each
/// mention uses while that instruction runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstSpill {
    pub block: u32,
    pub inst: u32,
    pub fills: SpillMoves,
    pub spills: SpillMoves,
    /// Mention order. A spilled mention's register is the scratch.
    pub operands: Vec<OperandReg>,
}

/// Concrete transfers and the shuffle that runs them simultaneously.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpillMoves {
    pub transfers: Vec<Transfer>,
    pub shuffle: ShufflePlan,
}

/// One load or store between a spill slot and a physical scratch.
///
/// `slot_index` identifies the slot in the shuffle. It is the spilled
/// temporary's index, not the frame offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub kind: FixKind,
    pub tmp: Tmp,
    pub scratch: u32,
    pub slot_index: u32,
    pub byte_size: u32,
    pub alignment: u32,
    pub offset_from_fp: i64,
    pub timing: Timing,
    pub role: Role,
    pub mention: u32,
}

/// Physical register a mention holds during the instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperandReg {
    pub tmp: Tmp,
    pub role: Role,
    pub register: u32,
    pub spilled: bool,
}

/// Why a plan could not be lowered to loads and stores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RewriteError {
    Fault(AllocationFault),
    Liveness(Error),
    Shuffle(ShuffleError),
    /// Two different temporaries already occupy one register at overlapping
    /// points of this instruction. A coalescable move's early use and late
    /// def may share.
    Conflict {
        block: u32,
        inst: u32,
        register: u32,
        left: Tmp,
        right: Tmp,
    },
    /// No palette register is free for this spilled mention.
    NeedScratch {
        block: u32,
        inst: u32,
        tmp: Tmp,
    },
    /// The slot is not a 4 or 8 byte move, or a 16 byte FP move.
    Width {
        tmp: Tmp,
        bytes: u32,
    },
    /// The slot's alignment is not its byte size, or the offset is not aligned.
    Alignment {
        tmp: Tmp,
        alignment: u32,
        offset_from_fp: i64,
    },
    Bank {
        tmp: Tmp,
    },
    /// A use and a def of one mention disagree, so they cannot share a scratch.
    Tied {
        block: u32,
        inst: u32,
        tmp: Tmp,
    },
    /// Rematerialization, an in-place stack operand, a scratch role moved to
    /// memory, or a move between two spill slots.
    Unsupported {
        block: u32,
        inst: u32,
        tmp: Tmp,
    },
    /// A mention was neither colored nor spilled.
    Unresolved {
        block: u32,
        inst: u32,
        tmp: Tmp,
    },
    Shape {
        block: u32,
    },
}

impl std::fmt::Display for RewriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fault(fault) => write!(f, "{fault}"),
            Self::Liveness(error) => write!(f, "{error}"),
            Self::Shuffle(error) => write!(f, "{error}"),
            Self::Conflict {
                block,
                inst,
                register,
                left,
                right,
            } => write!(
                f,
                "block {block} instruction {inst} has {left} and {right} both in register {register}"
            ),
            Self::NeedScratch { block, inst, tmp } => write!(
                f,
                "block {block} instruction {inst} has no free {tmp} scratch register"
            ),
            Self::Width { tmp, bytes } => {
                write!(f, "spill of {tmp} has width {bytes}, which cannot be moved")
            }
            Self::Alignment {
                tmp,
                alignment,
                offset_from_fp,
            } => write!(
                f,
                "spill slot for {tmp} at offset {offset_from_fp} does not meet alignment {alignment}"
            ),
            Self::Bank { tmp } => write!(f, "spill of {tmp} is in the wrong bank"),
            Self::Tied { block, inst, tmp } => write!(
                f,
                "block {block} instruction {inst} ties {tmp} to two different slots"
            ),
            Self::Unsupported { block, inst, tmp } => write!(
                f,
                "block {block} instruction {inst} cannot lower {tmp} in this subset"
            ),
            Self::Unresolved { block, inst, tmp } => write!(
                f,
                "block {block} instruction {inst} has no register for {tmp}"
            ),
            Self::Shape { block } => write!(f, "block {block} does not match its spill plan"),
        }
    }
}

impl std::error::Error for RewriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Fault(fault) => Some(fault),
            Self::Liveness(error) => Some(error),
            Self::Shuffle(error) => Some(error),
            _ => None,
        }
    }
}

const EARLY_USE: u8 = 1;
const EARLY_DEF: u8 = 2;
const LATE_USE: u8 = 4;
const LATE_DEF: u8 = 8;

#[derive(Clone, Copy)]
struct Occupant {
    tmp: Tmp,
    flags: u8,
}

#[derive(Clone, Copy)]
struct Held {
    register: u32,
    timing: Timing,
}

/// Lower `allocation` to per-instruction loads and stores.
///
/// The plan must pass [`verify_allocation`]. Palette order is the scratch
/// order: the first free register is used. A 16-byte move is FP only. A
/// coalescable move whose ends are both spilled is not lowered. Calling this
/// twice on the same input returns the same sequences.
///
/// ```
/// use std::collections::BTreeMap;
/// use jsc_rs::air::{
///     AllocateOptions, BankBudget, Block, Code, Inst, Mention, Role, Tmp, allocate, rewrite_spills,
/// };
/// let tmp = Tmp::gp(1);
/// let code = Code::new([Block::new(
///     [
///         Inst::mentions([Mention::new(tmp, Role::Def)]),
///         Inst::mentions([Mention::new(tmp, Role::Use)]),
///     ],
///     [],
/// )]);
/// let mut widths = BTreeMap::new();
/// widths.insert(tmp, 8);
/// let options = AllocateOptions {
///     gp: BankBudget {
///         palette: vec![3, 4],
///         widths,
///         ..BankBudget::default()
///     },
///     ..AllocateOptions::default()
/// };
/// let plan = allocate(&code, &options).unwrap();
/// let lowered = rewrite_spills(&code, &options, &plan)?;
/// assert!(lowered.insts.iter().all(|site| site.fills.transfers.is_empty()));
/// # Ok::<(), jsc_rs::air::RewriteError>(())
/// ```
#[must_use = "spill rewrite errors are returned, not logged"]
pub fn rewrite_spills(
    code: &Code,
    options: &AllocateOptions,
    allocation: &Allocation,
) -> Result<SpillRewrite, RewriteError> {
    let live = analyze(
        code,
        Options {
            bank: None,
            minimum_temperature: options.minimum_temperature,
            storage: options.storage,
        },
    )
    .map_err(RewriteError::Liveness)?;
    check_conflicts(code, allocation)?;
    check_moves(code, allocation)?;
    verify_allocation(code, options, allocation).map_err(RewriteError::Fault)?;
    let mut insts = Vec::new();
    for (block_index, block) in code.blocks.iter().enumerate() {
        let block_id = block_index as u32;
        let facts = live
            .blocks
            .get(block_index)
            .ok_or(RewriteError::Shape { block: block_id })?;
        if facts.boundaries.len() != block.insts.len() + 1 {
            return Err(RewriteError::Shape { block: block_id });
        }
        for (inst_index, inst) in block.insts.iter().enumerate() {
            insts.push(lower_inst(
                block_id,
                inst_index as u32,
                inst,
                &facts.boundaries,
                options,
                allocation,
            )?);
        }
    }
    Ok(SpillRewrite { insts })
}

fn lower_inst(
    block: u32,
    inst_index: u32,
    inst: &Inst,
    boundaries: &[super::Boundary],
    options: &AllocateOptions,
    allocation: &Allocation,
) -> Result<InstSpill, RewriteError> {
    let early_live = difference(&boundaries[inst_index as usize]);
    let late_boundary = &boundaries[inst_index as usize + 1];
    let late_live = difference(late_boundary);
    let mut early_busy = busy_live(&early_live, allocation);
    let mut late_busy = busy_live(&late_live, allocation);
    occupy_mentions(inst, allocation, &mut early_busy, &mut late_busy);
    let groups = groups_for(block, inst_index, allocation)?;
    let mut held: Vec<(Bank, Held)> = Vec::new();
    let mut fills = Vec::new();
    let mut spills = Vec::new();
    let mut scratch_of: BTreeMap<u32, u32> = BTreeMap::new();
    for group in groups {
        let timing = group.timing;
        let bank = group.tmp.bank;
        let register = pick_scratch(
            bank,
            timing,
            palette_of(options, bank),
            &early_busy,
            &late_busy,
            &held,
        )
        .ok_or(RewriteError::NeedScratch {
            block,
            inst: inst_index,
            tmp: group.tmp,
        })?;
        held.push((bank, Held { register, timing }));
        scratch_of.insert(group.mention, register);
        let slot_index = group.tmp.index;
        for fixup in group.fixups {
            let transfer = Transfer {
                kind: fixup.kind,
                tmp: fixup.tmp,
                scratch: register,
                slot_index,
                byte_size: fixup.byte_size,
                alignment: group.slot.alignment,
                offset_from_fp: fixup.offset_from_fp,
                timing: fixup.timing,
                role: fixup.role,
                mention: fixup.mention,
            };
            match fixup.kind {
                FixKind::Fill => fills.push(transfer),
                FixKind::Spill => spills.push(transfer),
            }
        }
    }
    let operands = operands_of(block, inst_index, inst, allocation, &scratch_of)?;
    Ok(InstSpill {
        block,
        inst: inst_index,
        fills: moves_for(block, inst_index, &fills, options, &early_busy, &late_busy)?,
        spills: moves_for(block, inst_index, &spills, options, &early_busy, &late_busy)?,
        operands,
    })
}

fn moves_for(
    block: u32,
    inst: u32,
    transfers: &[Transfer],
    options: &AllocateOptions,
    early_busy: &BTreeSet<(Bank, u32)>,
    late_busy: &BTreeSet<(Bank, u32)>,
) -> Result<SpillMoves, RewriteError> {
    if transfers.is_empty() {
        return Ok(SpillMoves {
            transfers: Vec::new(),
            shuffle: ShufflePlan { steps: Vec::new() },
        });
    }
    let mut copies = Vec::with_capacity(transfers.len());
    let mut mentioned = BTreeSet::new();
    for transfer in transfers {
        let scratch = Tmp {
            bank: transfer.tmp.bank,
            index: transfer.scratch,
        };
        let slot = ShuffleLoc::slot(transfer.tmp.bank, transfer.slot_index);
        let reg = ShuffleLoc::reg(scratch);
        let (src, dst) = match transfer.kind {
            FixKind::Fill => (slot, reg),
            FixKind::Spill => (reg, slot),
        };
        copies.push(ParallelCopy {
            src,
            dst,
            width: transfer.byte_size,
        });
        mentioned.insert(scratch);
    }
    let scratch = ShuffleScratch {
        gp: free_palette(
            Bank::Gp,
            &options.gp.palette,
            early_busy,
            late_busy,
            &mentioned,
        ),
        fp: free_palette(
            Bank::Fp,
            &options.fp.palette,
            early_busy,
            late_busy,
            &mentioned,
        ),
    };
    let shuffle = plan_shuffle(&copies, &scratch).map_err(|error| match error {
        ShuffleError::NeedScratch { .. } => RewriteError::NeedScratch {
            block,
            inst,
            tmp: transfers[0].tmp,
        },
        other => RewriteError::Shuffle(other),
    })?;
    Ok(SpillMoves {
        transfers: transfers.to_vec(),
        shuffle,
    })
}

fn free_palette(
    bank: Bank,
    palette: &[u32],
    early_busy: &BTreeSet<(Bank, u32)>,
    late_busy: &BTreeSet<(Bank, u32)>,
    mentioned: &BTreeSet<Tmp>,
) -> Vec<Tmp> {
    palette
        .iter()
        .copied()
        .filter(|&register| {
            let tmp = Tmp {
                bank,
                index: register,
            };
            !mentioned.contains(&tmp)
                && !early_busy.contains(&(bank, register))
                && !late_busy.contains(&(bank, register))
        })
        .map(|register| Tmp {
            bank,
            index: register,
        })
        .collect()
}

struct Group {
    mention: u32,
    tmp: Tmp,
    timing: Timing,
    slot: SpillSlot,
    fixups: Vec<Fixup>,
}

fn groups_for(block: u32, inst: u32, allocation: &Allocation) -> Result<Vec<Group>, RewriteError> {
    let mut grouped: BTreeMap<u32, Vec<Fixup>> = BTreeMap::new();
    for fixup in fixups_at(allocation, block, inst) {
        grouped.entry(fixup.mention).or_default().push(fixup);
    }
    let mut groups = Vec::new();
    for (mention, fixups) in grouped {
        let first = fixups[0];
        let slot = slot_of(allocation, first.tmp).ok_or(RewriteError::Unresolved {
            block,
            inst,
            tmp: first.tmp,
        })?;
        let mut timing = first.timing;
        for fixup in &fixups {
            if fixup.tmp != first.tmp
                || fixup.byte_size != first.byte_size
                || fixup.offset_from_fp != first.offset_from_fp
            {
                return Err(RewriteError::Tied {
                    block,
                    inst,
                    tmp: first.tmp,
                });
            }
            timing = union_timing(timing, fixup.timing);
        }
        groups.push(Group {
            mention,
            tmp: first.tmp,
            timing,
            slot: *slot,
            fixups,
        });
    }
    Ok(groups)
}

fn operands_of(
    block: u32,
    inst: u32,
    instruction: &Inst,
    allocation: &Allocation,
    scratches: &BTreeMap<u32, u32>,
) -> Result<Vec<OperandReg>, RewriteError> {
    let mut operands = Vec::with_capacity(instruction.mentions.len());
    for (index, mention) in instruction.mentions.iter().enumerate() {
        let index = index as u32;
        if let Some(&scratch) = scratches.get(&index) {
            operands.push(OperandReg {
                tmp: mention.tmp,
                role: mention.role,
                register: scratch,
                spilled: true,
            });
            continue;
        }
        let bank = bank_of(allocation, mention.tmp.bank);
        if let Some(register) = bank.coloring.register(mention.tmp)
            && !bank.coloring.spilled(mention.tmp)
        {
            operands.push(OperandReg {
                tmp: mention.tmp,
                role: mention.role,
                register,
                spilled: false,
            });
            continue;
        }
        return Err(RewriteError::Unresolved {
            block,
            inst,
            tmp: mention.tmp,
        });
    }
    Ok(operands)
}

fn pick_scratch(
    bank: Bank,
    timing: Timing,
    palette: &[u32],
    early_busy: &BTreeSet<(Bank, u32)>,
    late_busy: &BTreeSet<(Bank, u32)>,
    held: &[(Bank, Held)],
) -> Option<u32> {
    palette.iter().copied().find(|&register| {
        if covers_early(timing) && early_busy.contains(&(bank, register)) {
            return false;
        }
        if covers_late(timing) && late_busy.contains(&(bank, register)) {
            return false;
        }
        held.iter().all(|(held_bank, item)| {
            *held_bank != bank || item.register != register || !timings_overlap(timing, item.timing)
        })
    })
}

fn check_conflicts(code: &Code, allocation: &Allocation) -> Result<(), RewriteError> {
    for (block_index, block) in code.blocks.iter().enumerate() {
        let block_id = block_index as u32;
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let mut occupants: BTreeMap<(Bank, u32, Tmp), Occupant> = BTreeMap::new();
            for mention in &inst.mentions {
                let Some(register) = register_of(allocation, mention.tmp) else {
                    continue;
                };
                let entry = occupants
                    .entry((mention.tmp.bank, register, mention.tmp))
                    .or_insert(Occupant {
                        tmp: mention.tmp,
                        flags: 0,
                    });
                if mention.role.is_early_use() {
                    entry.flags |= EARLY_USE;
                }
                if mention.role.is_early_def() {
                    entry.flags |= EARLY_DEF;
                }
                if mention.role.is_late_use() {
                    entry.flags |= LATE_USE;
                }
                if mention.role.is_late_def() {
                    entry.flags |= LATE_DEF;
                }
            }
            for &tmp in &inst.early_clobbers {
                note_clobber(&mut occupants, allocation, tmp, true);
            }
            for &tmp in &inst.late_clobbers {
                note_clobber(&mut occupants, allocation, tmp, false);
            }
            let mut by_reg: BTreeMap<(Bank, u32), Vec<Occupant>> = BTreeMap::new();
            for ((bank, register, _), occupant) in occupants {
                by_reg.entry((bank, register)).or_default().push(occupant);
            }
            for ((_, register), group) in by_reg {
                for left in 0..group.len() {
                    for right in (left + 1)..group.len() {
                        if share_illegal(group[left], group[right]) {
                            return Err(RewriteError::Conflict {
                                block: block_id,
                                inst: inst_index as u32,
                                register,
                                left: group[left].tmp,
                                right: group[right].tmp,
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn note_clobber(
    occupants: &mut BTreeMap<(Bank, u32, Tmp), Occupant>,
    allocation: &Allocation,
    tmp: Tmp,
    early: bool,
) {
    let Some(register) = register_of(allocation, tmp) else {
        return;
    };
    let entry = occupants
        .entry((tmp.bank, register, tmp))
        .or_insert(Occupant { tmp, flags: 0 });
    entry.flags |= if early { EARLY_DEF } else { LATE_DEF };
}

fn share_illegal(left: Occupant, right: Occupant) -> bool {
    if left.tmp == right.tmp {
        return false;
    }
    let pure = |flags: u8, want: u8| flags == want;
    let left_src = pure(left.flags, EARLY_USE);
    let left_dst = pure(left.flags, LATE_DEF);
    let right_src = pure(right.flags, EARLY_USE);
    let right_dst = pure(right.flags, LATE_DEF);
    !((left_src && right_dst) || (right_src && left_dst))
}

fn check_moves(code: &Code, allocation: &Allocation) -> Result<(), RewriteError> {
    for (block_index, block) in code.blocks.iter().enumerate() {
        let block_id = block_index as u32;
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let inst_id = inst_index as u32;
            if spill_to_spill(inst, allocation) {
                return Err(RewriteError::Unsupported {
                    block: block_id,
                    inst: inst_id,
                    tmp: inst.mentions[0].tmp,
                });
            }
            let mut seen: BTreeMap<u32, Fixup> = BTreeMap::new();
            for fixup in fixups_at(allocation, block_id, inst_id) {
                if fixup.role == Role::Scratch {
                    return Err(RewriteError::Unsupported {
                        block: block_id,
                        inst: inst_id,
                        tmp: fixup.tmp,
                    });
                }
                let bank = bank_of(allocation, fixup.tmp.bank);
                if bank.coloring.bank != fixup.tmp.bank || fixup.tmp.bank != bank.spills.bank {
                    return Err(RewriteError::Bank { tmp: fixup.tmp });
                }
                let Some(slot) = bank.frame.slots.get(&fixup.tmp) else {
                    return Err(RewriteError::Unresolved {
                        block: block_id,
                        inst: inst_id,
                        tmp: fixup.tmp,
                    });
                };
                if !movable_width(fixup.tmp.bank, fixup.byte_size) {
                    return Err(RewriteError::Width {
                        tmp: fixup.tmp,
                        bytes: fixup.byte_size,
                    });
                }
                if !slot_aligned(slot) || slot.byte_size != fixup.byte_size {
                    return Err(RewriteError::Alignment {
                        tmp: fixup.tmp,
                        alignment: slot.alignment,
                        offset_from_fp: slot.offset_from_fp,
                    });
                }
                if let Some(previous) = seen.get(&fixup.mention)
                    && (previous.tmp != fixup.tmp
                        || previous.byte_size != fixup.byte_size
                        || previous.offset_from_fp != fixup.offset_from_fp
                        || previous.kind == fixup.kind)
                {
                    return Err(RewriteError::Tied {
                        block: block_id,
                        inst: inst_id,
                        tmp: fixup.tmp,
                    });
                }
                seen.insert(fixup.mention, fixup);
            }
        }
    }
    Ok(())
}

fn spill_to_spill(inst: &Inst, allocation: &Allocation) -> bool {
    if !inst.coalescable_move || inst.mentions.len() != 2 {
        return false;
    }
    inst.mentions.iter().all(|mention| {
        bank_of(allocation, mention.tmp.bank)
            .coloring
            .spilled(mention.tmp)
    })
}

fn movable_width(bank: Bank, bytes: u32) -> bool {
    match bytes {
        4 | 8 => true,
        16 => bank == Bank::Fp,
        _ => false,
    }
}

fn slot_aligned(slot: &SpillSlot) -> bool {
    slot.alignment.is_power_of_two()
        && slot.alignment == slot.byte_size
        && slot.offset_from_fp < 0
        && slot.offset_from_fp.rem_euclid(i64::from(slot.alignment)) == 0
}

fn fixups_at(allocation: &Allocation, block: u32, inst: u32) -> Vec<Fixup> {
    allocation
        .gp
        .spills
        .fixups
        .iter()
        .chain(&allocation.fp.spills.fixups)
        .copied()
        .filter(|fixup| fixup.block == block && fixup.inst == inst)
        .collect()
}

fn difference(boundary: &super::Boundary) -> BTreeSet<Tmp> {
    boundary.live.difference(&boundary.defs).copied().collect()
}

fn busy_live(live: &BTreeSet<Tmp>, allocation: &Allocation) -> BTreeSet<(Bank, u32)> {
    live.iter()
        .filter_map(|tmp| register_of(allocation, *tmp).map(|register| (tmp.bank, register)))
        .collect()
}

fn occupy_mentions(
    inst: &Inst,
    allocation: &Allocation,
    early_busy: &mut BTreeSet<(Bank, u32)>,
    late_busy: &mut BTreeSet<(Bank, u32)>,
) {
    for mention in &inst.mentions {
        let Some(register) = register_of(allocation, mention.tmp) else {
            continue;
        };
        let key = (mention.tmp.bank, register);
        if mention.role.is_early_use() || mention.role.is_early_def() {
            early_busy.insert(key);
        }
        if mention.role.is_late_use() || mention.role.is_late_def() {
            late_busy.insert(key);
        }
    }
    for &tmp in &inst.early_clobbers {
        if let Some(register) = register_of(allocation, tmp) {
            early_busy.insert((tmp.bank, register));
        }
    }
    for &tmp in &inst.late_clobbers {
        if let Some(register) = register_of(allocation, tmp) {
            late_busy.insert((tmp.bank, register));
        }
    }
}

fn register_of(allocation: &Allocation, tmp: Tmp) -> Option<u32> {
    let bank = bank_of(allocation, tmp.bank);
    if bank.coloring.spilled(tmp) {
        None
    } else {
        bank.coloring.register(tmp)
    }
}

fn slot_of(allocation: &Allocation, tmp: Tmp) -> Option<&SpillSlot> {
    bank_of(allocation, tmp.bank).frame.slots.get(&tmp)
}

fn bank_of(allocation: &Allocation, bank: Bank) -> &BankAllocation {
    match bank {
        Bank::Gp => &allocation.gp,
        Bank::Fp => &allocation.fp,
    }
}

fn palette_of(options: &AllocateOptions, bank: Bank) -> &[u32] {
    match bank {
        Bank::Gp => &options.gp.palette,
        Bank::Fp => &options.fp.palette,
    }
}

fn covers_early(timing: Timing) -> bool {
    matches!(timing, Timing::OnlyEarly | Timing::EarlyAndLate)
}

fn covers_late(timing: Timing) -> bool {
    matches!(timing, Timing::OnlyLate | Timing::EarlyAndLate)
}

fn timings_overlap(left: Timing, right: Timing) -> bool {
    (covers_early(left) && covers_early(right)) || (covers_late(left) && covers_late(right))
}

fn union_timing(left: Timing, right: Timing) -> Timing {
    if left == right {
        left
    } else {
        Timing::EarlyAndLate
    }
}
