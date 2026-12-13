// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGLivenessAnalysisPhase.cpp,
//     DFGRegisterAllocationPhase.cpp,DFGOSRExit.cpp}
//   Source/JavaScriptCore/jit/RegisterAtOffsetList.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Interval-based allocation with spill-slot reuse, call-clobber splits,
//! rematerialization and precise safepoints for the numeric CFG.
//!
//! Intervals are block-local position ranges. A value live across a call is
//! split at the call: the pre-call half can stay in a register, while the
//! post-call half lives in a checked frame slot. Constants are rematerialized
//! instead of spilled. Every call, exit and block boundary gets a safepoint
//! recording the exact location of each live value.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::adapter::{ExitValue, Location, NumericKind};
use super::encode::{EncodeError, EncodedProgram, encode};
use super::exit::{
    Block, BytecodeState, ExitError, ExitPoint, ExitSideTable, FrameLayout, Liveness, Op, OpExit,
    Position, Program, PureDoubleOp, PureOp, Remat, ValueId, ValueLocator,
};
use super::{
    BailoutKind, BailoutPlan, Condition, Fpr, Gpr, Instruction, Machine, Recovery, RunOutcome,
};

/// Upper bound on modelled machine steps for one `run_with_inputs` call.
const STEP_LIMIT: usize = 1_000_000;

const CALLEE_GPR_START: u8 = 19;
const CALLEE_GPR_END: u8 = 25;
const CALLEE_FPR_START: u8 = 8;
const CALLEE_FPR_END: u8 = 15;

fn is_callee_gpr(index: u8) -> bool {
    (CALLEE_GPR_START..=CALLEE_GPR_END).contains(&index)
}

fn is_callee_fpr(index: u8) -> bool {
    (CALLEE_FPR_START..=CALLEE_FPR_END).contains(&index)
}

/// One contiguous live range in a block. Positions are inclusive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub block: u32,
    pub start: u32,
    pub end: u32,
    pub location: Location,
    pub kind: NumericKind,
}

/// Exact live-value locations at one program point.
#[derive(Clone, Debug, PartialEq)]
pub struct Safepoint {
    pub position: Position,
    pub locations: BTreeMap<ValueId, Location>,
    pub remat: BTreeMap<ValueId, Remat>,
}

/// Interval allocation result.
#[derive(Clone, Debug, PartialEq)]
pub struct IntervalAllocation {
    pub segments: BTreeMap<ValueId, Vec<Segment>>,
    pub remat: BTreeMap<ValueId, Remat>,
    pub frame: FrameLayout,
    pub safepoints: BTreeMap<Position, Safepoint>,
    pub spilled: usize,
    pub spill_slots_reused: usize,
    pub rematerialized: usize,
    pub call_splits: usize,
    pub coalesced_edges: usize,
    pub callee_saved_gprs: BTreeSet<u8>,
    pub callee_saved_fprs: BTreeSet<u8>,
}

impl ValueLocator for IntervalAllocation {
    fn location_at(&self, value: ValueId, position: Position) -> Option<Location> {
        self.segments.get(&value)?.iter().find_map(|segment| {
            (segment.block == position.block
                && segment.start <= position.index
                && position.index <= segment.end)
                .then_some(segment.location)
        })
    }

    fn remat_at(&self, value: ValueId, position: Position) -> Option<Remat> {
        if self.location_at(value, position).is_some() {
            None
        } else {
            self.remat.get(&value).copied()
        }
    }

    fn frame(&self) -> &FrameLayout {
        &self.frame
    }
}

impl IntervalAllocation {
    pub fn location(&self, value: ValueId) -> Option<Location> {
        self.segments
            .get(&value)
            .and_then(|segments| segments.first())
            .map(|segment| segment.location)
    }

    pub fn safepoint(&self, position: Position) -> Option<&Safepoint> {
        self.safepoints.get(&position)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IntervalError {
    MissingKind(ValueId),
    NoLocation(ValueId, Position),
    KindMismatch {
        value: ValueId,
        position: Position,
        location: Location,
    },
    MissingInput(ValueId),
    InputKindMismatch {
        value: ValueId,
        expected: NumericKind,
        found: NumericKind,
    },
    RematUnavailable(ValueId),
    ReservedRegister {
        value: ValueId,
        register: u8,
    },
    FrameSlotOutOfRange {
        value: ValueId,
        slot: u32,
        frame: usize,
    },
    NoReturn,
    MultipleReturns(usize),
    StepLimit,
    Machine(super::MachineError),
    CallException(Option<Box<super::call_sim::Simulation>>),
    Frame(super::exit::FrameError),
    Exit(ExitError),
}

impl fmt::Display for IntervalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingKind(value) => write!(f, "value {value} has no kind"),
            Self::NoLocation(value, position) => {
                write!(f, "value {value} has no location at {position:?}")
            }
            Self::KindMismatch {
                value,
                position,
                location,
            } => write!(f, "value {value} at {position:?} does not fit {location:?}"),
            Self::MissingInput(value) => write!(f, "input value {value} was not supplied"),
            Self::InputKindMismatch {
                value,
                expected,
                found,
            } => write!(
                f,
                "input value {value} has kind {found:?}, expected {expected:?}"
            ),
            Self::RematUnavailable(value) => {
                write!(f, "rematerialized value {value} is not representable")
            }
            Self::ReservedRegister { value, register } => write!(
                f,
                "value {value} is allocated to reserved register {register}"
            ),
            Self::FrameSlotOutOfRange { value, slot, frame } => write!(
                f,
                "value {value} spills to slot {slot} outside the {frame}-slot frame"
            ),
            Self::NoReturn => write!(f, "program has no return block"),
            Self::MultipleReturns(count) => {
                write!(f, "program has {count} return blocks")
            }
            Self::StepLimit => write!(f, "execution exceeded the bounded step limit"),
            Self::Machine(error) => write!(f, "machine: {error}"),
            Self::CallException(_) => write!(f, "nested call raised an exception"),
            Self::Frame(error) => write!(f, "frame: {error}"),
            Self::Exit(error) => write!(f, "exit: {error}"),
        }
    }
}

impl std::error::Error for IntervalError {}

impl From<ExitError> for IntervalError {
    fn from(error: ExitError) -> Self {
        Self::Exit(error)
    }
}

impl From<super::exit::FrameError> for IntervalError {
    fn from(error: super::exit::FrameError) -> Self {
        Self::Frame(error)
    }
}

#[derive(Clone, Debug)]
struct Interval {
    block: u32,
    start: u32,
    end: u32,
    value: ValueId,
    kind: NumericKind,
    forced_frame: bool,
}

#[derive(Clone, Debug)]
struct Active {
    block: u32,
    value: ValueId,
    kind: NumericKind,
    end: u32,
    segment_start: u32,
    location: Location,
}

/// Allocate intervals with a linear scan. Values live across a call are split
/// at the call and their post-call half is forced into a frame slot.
pub fn allocate(
    program: &Program,
    liveness: &Liveness,
) -> Result<IntervalAllocation, IntervalError> {
    let remat = rematerializable(program);
    let mut intervals = Vec::new();
    for block in &program.blocks {
        let block_index = block.id;
        let len = block.instructions.len() as u32;
        let mut phi_defs = BTreeSet::new();
        for phi in &block.phis {
            phi_defs.insert(phi.dst);
        }
        let mut calls = Vec::new();
        for (index, op) in block.instructions.iter().enumerate() {
            if matches!(op, Op::Call { .. } | Op::CallKnown { .. }) {
                calls.push(index as u32);
            }
        }
        for (&value, &kind) in &program.value_kinds {
            let mut live = vec![false; len as usize + 1];
            if liveness.live_in[block_index as usize].contains(&value) || phi_defs.contains(&value)
            {
                live[0] = true;
            }
            for index in 0..block.instructions.len() {
                if liveness.live_before[block_index as usize][index].contains(&value) {
                    live[index] = true;
                }
                if liveness.live_after[block_index as usize][index].contains(&value) {
                    live[index + 1] = true;
                }
            }
            let mut start = None;
            for (position, &is_live) in live.iter().enumerate() {
                if is_live && start.is_none() {
                    start = Some(position as u32);
                } else if !is_live && let Some(first) = start.take() {
                    push_interval(
                        &mut intervals,
                        block_index,
                        first,
                        position as u32 - 1,
                        value,
                        kind,
                        &calls,
                        liveness,
                    );
                }
            }
            if let Some(first) = start {
                push_interval(
                    &mut intervals,
                    block_index,
                    first,
                    len,
                    value,
                    kind,
                    &calls,
                    liveness,
                );
            }
        }
    }
    intervals.sort_by_key(|interval| (interval.block, interval.start, interval.end));

    let mut free_gpr: BTreeSet<u8> = (0..=super::exit::MAX_ALLOC_GPR)
        .filter(|index| !is_callee_gpr(*index))
        .collect();
    let mut free_fpr: BTreeSet<u8> = (0..=super::exit::MAX_ALLOC_FPR)
        .filter(|index| !is_callee_fpr(*index))
        .collect();
    let mut free_callee_gpr: BTreeSet<u8> = (CALLEE_GPR_START..=CALLEE_GPR_END).collect();
    let mut free_callee_fpr: BTreeSet<u8> = (CALLEE_FPR_START..=CALLEE_FPR_END).collect();
    let mut callee_saved_gprs = BTreeSet::new();
    let mut callee_saved_fprs = BTreeSet::new();
    let mut free_slots: BTreeMap<NumericKind, Vec<u32>> = BTreeMap::new();
    let mut frame = FrameLayout::default();
    let mut segments: BTreeMap<ValueId, Vec<Segment>> = BTreeMap::new();
    let mut active: Vec<Active> = Vec::new();
    let mut spilled = 0usize;
    let mut spill_slots_reused = 0usize;
    let mut rematerialized = 0usize;
    let mut call_splits = 0usize;

    for interval in intervals {
        expire(
            &mut active,
            interval.block,
            interval.start,
            &mut free_gpr,
            &mut free_fpr,
            &mut free_callee_gpr,
            &mut free_callee_fpr,
            &mut free_slots,
            &mut segments,
        );
        let kind = interval.kind;
        if interval.forced_frame {
            if remat.contains_key(&interval.value) {
                rematerialized += 1;
                continue;
            }
            let callee = if kind == NumericKind::Double {
                free_callee_fpr.iter().next().copied().map(|index| {
                    free_callee_fpr.remove(&index);
                    callee_saved_fprs.insert(index);
                    Location::Fpr(Fpr(index))
                })
            } else {
                free_callee_gpr.iter().next().copied().map(|index| {
                    free_callee_gpr.remove(&index);
                    callee_saved_gprs.insert(index);
                    Location::Gpr(Gpr(index))
                })
            };
            if let Some(location) = callee {
                push_segment(
                    &mut segments,
                    interval.value,
                    Segment {
                        block: interval.block,
                        start: interval.start,
                        end: interval.end,
                        location,
                        kind,
                    },
                );
                active.push(Active {
                    block: interval.block,
                    value: interval.value,
                    kind,
                    end: interval.end,
                    segment_start: interval.start,
                    location,
                });
                call_splits += 1;
                continue;
            }
            let slot = allocate_slot(&mut frame, &mut free_slots, &mut spill_slots_reused, kind);
            push_segment(
                &mut segments,
                interval.value,
                Segment {
                    block: interval.block,
                    start: interval.start,
                    end: interval.end,
                    location: Location::Frame(slot),
                    kind,
                },
            );
            active.push(Active {
                block: interval.block,
                value: interval.value,
                kind,
                end: interval.end,
                segment_start: interval.start,
                location: Location::Frame(slot),
            });
            call_splits += 1;
            continue;
        }
        let free = if kind == NumericKind::Double {
            free_fpr.iter().next().copied().map(|index| {
                free_fpr.remove(&index);
                Location::Fpr(Fpr(index))
            })
        } else {
            free_gpr.iter().next().copied().map(|index| {
                free_gpr.remove(&index);
                Location::Gpr(Gpr(index))
            })
        };
        if let Some(location) = free {
            push_segment(
                &mut segments,
                interval.value,
                Segment {
                    block: interval.block,
                    start: interval.start,
                    end: interval.end,
                    location,
                    kind,
                },
            );
            active.push(Active {
                block: interval.block,
                value: interval.value,
                kind,
                end: interval.end,
                segment_start: interval.start,
                location,
            });
            continue;
        }
        if remat.contains_key(&interval.value) {
            rematerialized += 1;
            continue;
        }
        // Spill the active interval with the furthest end, or the current one.
        let candidate = active
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.kind == kind)
            .filter(|(_, entry)| matches!(entry.location, Location::Gpr(_) | Location::Fpr(_)))
            .filter(|(_, entry)| entry.end > interval.end)
            .max_by_key(|(_, entry)| entry.end)
            .map(|(index, _)| index);
        if let Some(index) = candidate {
            let old = active[index].clone();
            if old.segment_start <= interval.start.saturating_sub(1) {
                push_segment(
                    &mut segments,
                    old.value,
                    Segment {
                        block: interval.block,
                        start: old.segment_start,
                        end: interval.start - 1,
                        location: old.location,
                        kind,
                    },
                );
            }
            match old.location {
                Location::Gpr(register) => {
                    if is_callee_gpr(register.0) {
                        free_callee_gpr.insert(register.0);
                        callee_saved_gprs.remove(&register.0);
                    } else {
                        free_gpr.insert(register.0);
                    }
                }
                Location::Fpr(register) => {
                    if is_callee_fpr(register.0) {
                        free_callee_fpr.insert(register.0);
                        callee_saved_fprs.remove(&register.0);
                    } else {
                        free_fpr.insert(register.0);
                    }
                }
                Location::Frame(slot) => {
                    free_slots.entry(kind).or_default().push(slot);
                }
            }
            let slot = allocate_slot(&mut frame, &mut free_slots, &mut spill_slots_reused, kind);
            active[index].location = Location::Frame(slot);
            active[index].segment_start = interval.start;
            spilled += 1;
            let free = if kind == NumericKind::Double {
                free_fpr.iter().next().copied().map(|index| {
                    free_fpr.remove(&index);
                    Location::Fpr(Fpr(index))
                })
            } else {
                free_gpr.iter().next().copied().map(|index| {
                    free_gpr.remove(&index);
                    Location::Gpr(Gpr(index))
                })
            };
            let location = free.expect("freed register is available");
            push_segment(
                &mut segments,
                interval.value,
                Segment {
                    block: interval.block,
                    start: interval.start,
                    end: interval.end,
                    location,
                    kind,
                },
            );
            active.push(Active {
                block: interval.block,
                value: interval.value,
                kind,
                end: interval.end,
                segment_start: interval.start,
                location,
            });
        } else {
            let slot = allocate_slot(&mut frame, &mut free_slots, &mut spill_slots_reused, kind);
            push_segment(
                &mut segments,
                interval.value,
                Segment {
                    block: interval.block,
                    start: interval.start,
                    end: interval.end,
                    location: Location::Frame(slot),
                    kind,
                },
            );
            active.push(Active {
                block: interval.block,
                value: interval.value,
                kind,
                end: interval.end,
                segment_start: interval.start,
                location: Location::Frame(slot),
            });
            spilled += 1;
        }
    }
    expire(
        &mut active,
        u32::MAX,
        u32::MAX,
        &mut free_gpr,
        &mut free_fpr,
        &mut free_callee_gpr,
        &mut free_callee_fpr,
        &mut free_slots,
        &mut segments,
    );

    let allocation = IntervalAllocation {
        segments,
        remat,
        frame,
        safepoints: BTreeMap::new(),
        spilled,
        spill_slots_reused,
        rematerialized,
        call_splits,
        coalesced_edges: 0,
        callee_saved_gprs,
        callee_saved_fprs,
    };
    let allocation = coalesce(program, liveness, allocation);
    let allocation = build_safepoints(program, liveness, allocation);
    Ok(allocation)
}

#[allow(clippy::too_many_arguments)]
fn push_interval(
    intervals: &mut Vec<Interval>,
    block: u32,
    start: u32,
    end: u32,
    value: ValueId,
    kind: NumericKind,
    calls: &[u32],
    liveness: &Liveness,
) {
    let mut boundaries = Vec::new();
    for &call in calls {
        if start <= call
            && call < end
            && liveness.live_after[block as usize][call as usize].contains(&value)
        {
            boundaries.push(call);
        }
    }
    if boundaries.is_empty() {
        intervals.push(Interval {
            block,
            start,
            end,
            value,
            kind,
            forced_frame: false,
        });
        return;
    }
    let mut cursor = start;
    let mut forced = false;
    for call in boundaries {
        if cursor <= call {
            intervals.push(Interval {
                block,
                start: cursor,
                end: call,
                value,
                kind,
                forced_frame: forced,
            });
        }
        cursor = call + 1;
        forced = true;
    }
    if cursor <= end {
        intervals.push(Interval {
            block,
            start: cursor,
            end,
            value,
            kind,
            forced_frame: true,
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn expire(
    active: &mut Vec<Active>,
    block: u32,
    start: u32,
    free_gpr: &mut BTreeSet<u8>,
    free_fpr: &mut BTreeSet<u8>,
    free_callee_gpr: &mut BTreeSet<u8>,
    free_callee_fpr: &mut BTreeSet<u8>,
    free_slots: &mut BTreeMap<NumericKind, Vec<u32>>,
    segments: &mut BTreeMap<ValueId, Vec<Segment>>,
) {
    let mut index = 0;
    while index < active.len() {
        if active[index].block < block
            || (active[index].block == block && active[index].end < start)
        {
            let entry = active.remove(index);
            push_segment(
                segments,
                entry.value,
                Segment {
                    block: entry.block,
                    start: entry.segment_start,
                    end: entry.end,
                    location: entry.location,
                    kind: entry.kind,
                },
            );
            match entry.location {
                Location::Gpr(register) => {
                    if is_callee_gpr(register.0) {
                        free_callee_gpr.insert(register.0);
                    } else {
                        free_gpr.insert(register.0);
                    }
                }
                Location::Fpr(register) => {
                    if is_callee_fpr(register.0) {
                        free_callee_fpr.insert(register.0);
                    } else {
                        free_fpr.insert(register.0);
                    }
                }
                Location::Frame(slot) => {
                    free_slots.entry(entry.kind).or_default().push(slot);
                }
            }
        } else {
            index += 1;
        }
    }
}

fn push_segment(segments: &mut BTreeMap<ValueId, Vec<Segment>>, value: ValueId, segment: Segment) {
    segments.entry(value).or_default().push(segment);
}

fn allocate_slot(
    frame: &mut FrameLayout,
    free_slots: &mut BTreeMap<NumericKind, Vec<u32>>,
    reused: &mut usize,
    kind: NumericKind,
) -> u32 {
    if let Some(slot) = free_slots.get_mut(&kind).and_then(Vec::pop) {
        *reused += 1;
        slot
    } else {
        frame.allocate(kind)
    }
}

fn rematerializable(program: &Program) -> BTreeMap<ValueId, Remat> {
    let mut remat = BTreeMap::new();
    for block in &program.blocks {
        for op in &block.instructions {
            match op {
                Op::Const32 { dst, value } => {
                    remat.insert(*dst, Remat::Const32(*value));
                }
                Op::Const64 { dst, value } => {
                    remat.insert(*dst, Remat::Const64(*value));
                }
                Op::ConstDouble { dst, value } => {
                    remat.insert(*dst, Remat::ConstDouble(*value));
                }
                Op::Copy32 { dst, src } | Op::Copy64 { dst, src } | Op::CopyDouble { dst, src } => {
                    if let Some(value) = remat.get(src).copied() {
                        remat.insert(*dst, value);
                    }
                }
                Op::Add32 { dst, lhs, rhs } | Op::CheckedAdd32 { dst, lhs, rhs } => {
                    if let (Some(Remat::Const32(lhs)), Some(Remat::Const32(rhs))) =
                        (remat.get(lhs).copied(), remat.get(rhs).copied())
                    {
                        let expression = Remat::Pure32 {
                            op: PureOp::Add,
                            lhs,
                            rhs,
                        };
                        if expression.evaluate().is_some() {
                            remat.insert(*dst, expression);
                        }
                    }
                }
                Op::CheckedMul32 {
                    dst,
                    lhs,
                    rhs,
                    check_negative_zero,
                } => {
                    if let (Some(Remat::Const32(lhs)), Some(Remat::Const32(rhs))) =
                        (remat.get(lhs).copied(), remat.get(rhs).copied())
                        && (!*check_negative_zero || ((lhs as i32) >= 0 && (rhs as i32) >= 0))
                    {
                        let expression = Remat::Pure32 {
                            op: PureOp::Mul,
                            lhs,
                            rhs,
                        };
                        if expression.evaluate().is_some() {
                            remat.insert(*dst, expression);
                        }
                    }
                }
                Op::Neg32 {
                    dst,
                    src,
                    check_negative_zero,
                } => {
                    if let Some(Remat::Const32(src)) = remat.get(src).copied()
                        && (!*check_negative_zero || (src as i32) != 0)
                    {
                        let expression = Remat::Pure32 {
                            op: PureOp::Neg,
                            lhs: src,
                            rhs: 0,
                        };
                        if expression.evaluate().is_some() {
                            remat.insert(*dst, expression);
                        }
                    }
                }
                Op::Fadd { dst, lhs, rhs } => {
                    if let (Some(Remat::ConstDouble(lhs)), Some(Remat::ConstDouble(rhs))) =
                        (remat.get(lhs).copied(), remat.get(rhs).copied())
                    {
                        let expression = Remat::PureDouble {
                            op: PureDoubleOp::Add,
                            lhs: lhs.to_bits(),
                            rhs: rhs.to_bits(),
                        };
                        if expression.evaluate().is_some() {
                            remat.insert(*dst, expression);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    remat
}

fn coalesce(
    program: &Program,
    liveness: &Liveness,
    mut allocation: IntervalAllocation,
) -> IntervalAllocation {
    let mut changed = true;
    let mut rounds = 0;
    while changed && rounds < 32 {
        changed = false;
        rounds += 1;
        for block in &program.blocks {
            let block_index = block.id;
            let length = block.instructions.len() as u32;
            let has_call = block
                .instructions
                .iter()
                .any(|op| matches!(op, Op::Call { .. } | Op::CallKnown { .. }));
            for successor in block.successors() {
                let successor_index = successor;
                let values: Vec<ValueId> = liveness.live_out[block_index as usize]
                    .intersection(&liveness.live_in[successor_index as usize])
                    .copied()
                    .collect();
                for value in values {
                    let source = allocation.location_at(
                        value,
                        Position {
                            block: block_index,
                            index: length,
                        },
                    );
                    let target = allocation.location_at(
                        value,
                        Position {
                            block: successor_index,
                            index: 0,
                        },
                    );
                    let (Some(source), Some(target)) = (source, target) else {
                        continue;
                    };
                    if source == target {
                        continue;
                    }
                    let same_file = matches!(
                        (source, target),
                        (Location::Gpr(_), Location::Gpr(_)) | (Location::Fpr(_), Location::Fpr(_))
                    );
                    if !same_file {
                        continue;
                    }
                    if has_call {
                        match target {
                            Location::Gpr(register) if register.0 <= 18 || register.0 == 30 => {
                                continue;
                            }
                            Location::Fpr(register) if register.0 <= 7 || register.0 >= 16 => {
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if !can_use_location(
                        program,
                        liveness,
                        &allocation,
                        successor_index,
                        value,
                        source,
                    ) {
                        continue;
                    }
                    if let Some(segments) = allocation.segments.get_mut(&value) {
                        for segment in segments {
                            if segment.block == successor_index {
                                segment.location = source;
                            }
                        }
                        allocation.coalesced_edges += 1;
                        changed = true;
                    }
                }
            }
        }
    }
    allocation
}

fn can_use_location(
    program: &Program,
    liveness: &Liveness,
    allocation: &IntervalAllocation,
    block: u32,
    value: ValueId,
    target: Location,
) -> bool {
    let Some(segments) = allocation.segments.get(&value) else {
        return false;
    };
    for segment in segments {
        if segment.block != block {
            continue;
        }
        for index in segment.start..=segment.end {
            let position = Position { block, index };
            let live = if index == 0 {
                &liveness.live_in[block as usize]
            } else if index as usize <= liveness.live_after[block as usize].len() {
                &liveness.live_after[block as usize][index as usize - 1]
            } else {
                &liveness.live_out[block as usize]
            };
            for other in live {
                if *other == value {
                    continue;
                }
                if allocation.location_at(*other, position) == Some(target) {
                    return false;
                }
            }
        }
    }
    let _ = program;
    true
}

fn build_safepoints(
    program: &Program,
    liveness: &Liveness,
    mut allocation: IntervalAllocation,
) -> IntervalAllocation {
    let mut points: BTreeMap<Position, BTreeSet<ValueId>> = BTreeMap::new();
    for block in &program.blocks {
        let block_index = block.id;
        let len = block.instructions.len() as u32;
        points
            .entry(Position {
                block: block_index,
                index: 0,
            })
            .or_default()
            .extend(liveness.live_in[block_index as usize].iter().copied());
        for (index, op) in block.instructions.iter().enumerate() {
            if matches!(op, Op::Call { .. } | Op::CallKnown { .. }) {
                points
                    .entry(Position {
                        block: block_index,
                        index: index as u32 + 1,
                    })
                    .or_default()
                    .extend(
                        liveness.live_after[block_index as usize][index]
                            .iter()
                            .copied(),
                    );
            }
        }
        points
            .entry(Position {
                block: block_index,
                index: len,
            })
            .or_default()
            .extend(liveness.live_out[block_index as usize].iter().copied());
        for exit in &block.exits {
            points
                .entry(Position {
                    block: block_index,
                    index: exit.after as u32,
                })
                .or_default()
                .extend(
                    liveness
                        .live_at_exit(block_index, exit.after, &exit.operands)
                        .iter()
                        .copied(),
                );
        }
    }
    for (position, live) in points {
        let mut locations = BTreeMap::new();
        let mut remat = BTreeMap::new();
        for value in live {
            if let Some(location) = allocation.location_at(value, position) {
                locations.insert(value, location);
            } else if let Some(constant) = allocation.remat_at(value, position) {
                remat.insert(value, constant);
            }
        }
        allocation.safepoints.insert(
            position,
            Safepoint {
                position,
                locations,
                remat,
            },
        );
    }
    allocation
}

/// A lowered plan that uses interval allocation.
#[derive(Clone, Debug)]
pub struct LoweredIntervalPlan {
    pub program: Program,
    pub liveness: Liveness,
    pub allocation: IntervalAllocation,
    pub code: Vec<Instruction>,
    pub exits: BTreeMap<usize, ExitSideTable>,
    pub result_block: usize,
    pub result_values: Vec<ValueId>,
    /// Frame slots holding the formal arguments at entry, one per input value.
    pub input_slots: BTreeMap<ValueId, u32>,
}

/// Structural checks a lowered plan needs before emitting words. A manual or
/// edited graph can hand the allocator a reserved register, a frame slot
/// outside its layout, a segment whose kind disagrees with the graph, or an
/// unrepresentable rematerialization.
pub fn validate_allocation(
    program: &Program,
    allocation: &IntervalAllocation,
) -> Result<(), IntervalError> {
    let frame = allocation.frame.len();
    for (value, segments) in &allocation.segments {
        let kind = *program
            .value_kinds
            .get(value)
            .ok_or(IntervalError::MissingKind(*value))?;
        for segment in segments {
            let position = Position {
                block: segment.block,
                index: segment.start,
            };
            if segment.kind != kind {
                return Err(IntervalError::KindMismatch {
                    value: *value,
                    position,
                    location: segment.location,
                });
            }
            match (kind, segment.location) {
                (NumericKind::Double, Location::Gpr(register))
                    if register.0 <= super::exit::MAX_ALLOC_GPR =>
                {
                    return Err(IntervalError::KindMismatch {
                        value: *value,
                        position,
                        location: Location::Gpr(register),
                    });
                }
                (NumericKind::Int32 | NumericKind::Int52, Location::Fpr(register))
                    if register.0 <= super::exit::MAX_ALLOC_FPR =>
                {
                    return Err(IntervalError::KindMismatch {
                        value: *value,
                        position,
                        location: Location::Fpr(register),
                    });
                }
                _ => {}
            }
            match segment.location {
                Location::Gpr(register) => {
                    if register.0 > super::exit::MAX_ALLOC_GPR {
                        return Err(IntervalError::ReservedRegister {
                            value: *value,
                            register: register.0,
                        });
                    }
                }
                Location::Fpr(register) => {
                    if register.0 > super::exit::MAX_ALLOC_FPR {
                        return Err(IntervalError::ReservedRegister {
                            value: *value,
                            register: register.0,
                        });
                    }
                }
                Location::Frame(slot) => {
                    if slot as usize >= frame {
                        return Err(IntervalError::FrameSlotOutOfRange {
                            value: *value,
                            slot,
                            frame,
                        });
                    }
                }
            }
        }
    }
    for (value, remat) in &allocation.remat {
        if remat.evaluate().is_none() {
            return Err(IntervalError::RematUnavailable(*value));
        }
    }
    Ok(())
}

impl LoweredIntervalPlan {
    pub fn compile(program: Program) -> Result<Self, IntervalError> {
        program
            .validate()
            .map_err(|_| IntervalError::MissingKind(0))?;
        let liveness = program
            .liveness()
            .map_err(|_| IntervalError::MissingKind(0))?;
        let allocation = allocate(&program, &liveness)?;
        validate_allocation(&program, &allocation)?;
        let returns: Vec<usize> = program
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| {
                matches!(block.terminator, super::exit::Terminator::Return).then_some(index)
            })
            .collect();
        let result_block = match returns.as_slice() {
            [] => return Err(IntervalError::NoReturn),
            [only] => *only,
            _ => return Err(IntervalError::MultipleReturns(returns.len())),
        };
        let mut input_values = Vec::new();
        for block in &program.blocks {
            for op in &block.instructions {
                if let Op::Input32 { dst } | Op::Input64 { dst } | Op::InputDouble { dst } = op {
                    input_values.push(*dst);
                }
            }
        }
        let argument_base = allocation.frame.len() as u32;
        let input_slots: BTreeMap<ValueId, u32> = input_values
            .iter()
            .enumerate()
            .map(|(index, value)| (*value, argument_base + index as u32))
            .collect();
        let mut code = Vec::new();
        let mut exits = BTreeMap::new();
        let terminal_label = program.blocks.len() as u32 + 1;
        let mut next_label = terminal_label + 1;
        let mut next_exit = 0u32;
        for block in &program.blocks {
            code.push(Instruction::Label(block.id));
            emit_block_exits(
                &program,
                &liveness,
                &allocation,
                block,
                0,
                &mut code,
                &mut exits,
            )?;
            for (index, op) in block.instructions.iter().enumerate() {
                let position = Position {
                    block: block.id,
                    index: index as u32,
                };
                let (op_code, op_exits) = lower_op(
                    op,
                    &allocation,
                    &liveness,
                    &input_slots,
                    block,
                    index as u32,
                );
                let start = code.len();
                code.extend(op_code);
                for op_exit in op_exits {
                    let pc = start + op_exit.instruction;
                    let exit_point = ExitPoint {
                        id: next_exit,
                        kind: op_exit.kind,
                        condition: op_exit.condition,
                        bytecode_offset: block.bytecode_offset,
                        after: index,
                        operands: op.uses(),
                        recovery: op_exit.recovery,
                        speculation: None,
                    };
                    next_exit += 1;
                    let table = ExitSideTable::build_at(
                        &program,
                        &liveness,
                        &allocation,
                        position,
                        block.id,
                        &exit_point,
                    )?;
                    exits.insert(pc, table);
                }
                emit_block_exits(
                    &program,
                    &liveness,
                    &allocation,
                    block,
                    index + 1,
                    &mut code,
                    &mut exits,
                )?;
            }
            match block.terminator {
                super::exit::Terminator::Jump(target) => {
                    code.extend(edge_shuffle(
                        &program,
                        &liveness,
                        &allocation,
                        block.id,
                        target,
                    )?);
                    code.push(Instruction::B { target });
                }
                super::exit::Terminator::Branch {
                    condition,
                    taken,
                    fallthrough,
                } => {
                    let taken_label = next_label;
                    next_label += 1;
                    code.push(Instruction::Bcond {
                        condition,
                        target: taken_label,
                    });
                    code.extend(edge_shuffle(
                        &program,
                        &liveness,
                        &allocation,
                        block.id,
                        fallthrough,
                    )?);
                    code.push(Instruction::B {
                        target: fallthrough,
                    });
                    code.push(Instruction::Label(taken_label));
                    code.extend(edge_shuffle(
                        &program,
                        &liveness,
                        &allocation,
                        block.id,
                        taken,
                    )?);
                    code.push(Instruction::B { target: taken });
                }
                super::exit::Terminator::Return => {
                    code.push(Instruction::B {
                        target: terminal_label,
                    });
                }
            }
        }
        code.push(Instruction::Label(terminal_label));
        Ok(Self {
            result_values: program.result_values.clone(),
            program,
            liveness,
            allocation,
            code,
            exits,
            result_block,
            input_slots,
        })
    }

    pub fn encode(&self) -> Result<EncodedProgram, EncodeError> {
        encode(&self.code)
    }

    pub fn instruction_count(&self) -> usize {
        self.code
            .iter()
            .filter(|instruction| !matches!(instruction, Instruction::Label(_)))
            .count()
    }

    pub fn spill_slot_count(&self) -> usize {
        self.allocation.frame.len()
    }

    pub fn run_with_inputs(
        &self,
        inputs: &BTreeMap<ValueId, ExitValue>,
    ) -> Result<IntervalRun, IntervalError> {
        self.run_with_inputs_calls(inputs, BTreeMap::new(), 0)
    }

    /// Execute with an opt-in bounded nested call graph. Registered call
    /// builtins are refused if the graph is empty.
    pub fn run_with_inputs_calls(
        &self,
        inputs: &BTreeMap<ValueId, ExitValue>,
        call_graph: BTreeMap<u32, super::call_sim::CallNode>,
        call_fuel: usize,
    ) -> Result<IntervalRun, IntervalError> {
        let mut machine = Machine::new().with_calls(call_graph, call_fuel);
        let frame = self.allocation.frame.len();
        let limit = frame + self.input_slots.len();
        machine.ensure_frame(limit);
        machine.frame_limit = Some(limit);
        for (value, slot) in &self.input_slots {
            let kind = *self
                .program
                .value_kinds
                .get(value)
                .ok_or(IntervalError::MissingKind(*value))?;
            let input = inputs
                .get(value)
                .copied()
                .ok_or(IntervalError::MissingInput(*value))?;
            if input.kind() != kind {
                return Err(IntervalError::InputKindMismatch {
                    value: *value,
                    expected: kind,
                    found: input.kind(),
                });
            }
            set_argument(&mut machine, *slot, input);
        }
        let outcome = match machine.try_run_from(&self.code, 0, STEP_LIMIT) {
            Ok(outcome) => outcome,
            Err(super::MachineError::CallException) => {
                return Err(IntervalError::CallException(
                    machine.last_call.clone().map(Box::new),
                ));
            }
            Err(error) => return Err(IntervalError::Machine(error)),
        };
        if outcome == RunOutcome::Completed {
            let block = self
                .program
                .blocks
                .get(self.result_block)
                .ok_or(IntervalError::NoReturn)?;
            let position = Position {
                block: block.id,
                index: block.instructions.len() as u32,
            };
            let mut values = BTreeMap::new();
            for value in &self.result_values {
                let kind = *self
                    .program
                    .value_kinds
                    .get(value)
                    .ok_or(IntervalError::MissingKind(*value))?;
                if let Some(location) = self.allocation.location_at(*value, position) {
                    let read = read_value(&machine, location, kind).ok_or(
                        IntervalError::KindMismatch {
                            value: *value,
                            position,
                            location,
                        },
                    )?;
                    values.insert(*value, read);
                } else if let Some(remat) = self.allocation.remat_at(*value, position) {
                    let read = remat
                        .evaluate()
                        .ok_or(IntervalError::RematUnavailable(*value))?;
                    values.insert(*value, read);
                }
            }
            return Ok(IntervalRun {
                outcome,
                values,
                exit: None,
                state: None,
            });
        }
        let pc = machine.bailout_pc.unwrap_or(usize::MAX);
        let exit = self
            .exits
            .get(&pc)
            .cloned()
            .ok_or(IntervalError::Exit(ExitError::BadBlock(0)))?;
        let state = exit.rebuild_with(&self.program, &self.allocation, &machine)?;
        Ok(IntervalRun {
            outcome,
            values: BTreeMap::new(),
            exit: Some(exit),
            state: Some(state),
        })
    }
}

/// One interval-allocation run.
#[derive(Clone, Debug)]
pub struct IntervalRun {
    pub outcome: RunOutcome,
    pub values: BTreeMap<ValueId, ExitValue>,
    pub exit: Option<ExitSideTable>,
    pub state: Option<BytecodeState>,
}

fn emit_block_exits(
    program: &Program,
    liveness: &Liveness,
    allocation: &IntervalAllocation,
    block: &Block,
    after: usize,
    code: &mut Vec<Instruction>,
    exits: &mut BTreeMap<usize, ExitSideTable>,
) -> Result<(), IntervalError> {
    for exit in block.exits.iter().filter(|exit| exit.after == after) {
        let pc = code.len();
        code.push(Instruction::BailoutIf(BailoutPlan {
            kind: exit.kind,
            condition: exit.condition,
            recovery: exit.recovery,
        }));
        let table = ExitSideTable::build_at(
            program,
            liveness,
            allocation,
            Position {
                block: block.id,
                index: after as u32,
            },
            block.id,
            exit,
        )?;
        exits.insert(pc, table);
    }
    Ok(())
}

fn edge_shuffle(
    program: &Program,
    liveness: &Liveness,
    allocation: &IntervalAllocation,
    from: u32,
    to: u32,
) -> Result<Vec<Instruction>, IntervalError> {
    let from_block = &program.blocks[from as usize];
    let to_block = &program.blocks[to as usize];
    let source_position = Position {
        block: from,
        index: from_block.instructions.len() as u32,
    };
    let target_position = Position {
        block: to,
        index: 0,
    };
    let mut moves = Vec::new();
    let mut out = Vec::new();
    for phi in &to_block.phis {
        let input = phi
            .inputs
            .iter()
            .find(|input| input.from == from)
            .ok_or(IntervalError::MissingKind(phi.dst))?;
        let kind = program.value_kinds[&phi.dst];
        let dst = allocation
            .location_at(phi.dst, target_position)
            .ok_or(IntervalError::NoLocation(phi.dst, target_position))?;
        if let Some(src) = allocation.location_at(input.value, source_position) {
            moves.push(super::exit::Move { dst, src, kind });
        } else if let Some(remat) = allocation.remat_at(input.value, source_position) {
            out.extend(materialize_to(remat, dst));
        } else {
            return Err(IntervalError::NoLocation(input.value, source_position));
        }
    }
    let phi_dsts: BTreeSet<ValueId> = to_block.phis.iter().map(|phi| phi.dst).collect();
    for value in &liveness.live_in[to as usize] {
        if phi_dsts.contains(value) {
            continue;
        }
        let src = allocation.location_at(*value, source_position);
        let dst = allocation.location_at(*value, target_position);
        if let (Some(src), Some(dst)) = (src, dst) {
            if src != dst {
                moves.push(super::exit::Move {
                    dst,
                    src,
                    kind: program.value_kinds[value],
                });
            }
        } else if let Some(dst) = dst
            && let Some(remat) = allocation.remat_at(*value, source_position)
        {
            out.extend(materialize_to(remat, dst));
        }
    }
    out.extend(
        super::exit::lower_parallel_moves(&moves)
            .map_err(|_| IntervalError::NoLocation(0, source_position))?,
    );
    Ok(out)
}

fn materialize_to(remat: Remat, dst: Location) -> Vec<Instruction> {
    let mut code = Vec::new();
    match (remat.evaluate(), dst) {
        (Some(ExitValue::Int32(value)), Location::Gpr(dst)) => {
            code.push(Instruction::MovImm32 {
                dst,
                value: value as u32,
            });
        }
        (Some(ExitValue::Int32(value)), Location::Frame(slot)) => {
            code.push(Instruction::MovImm32 {
                dst: Gpr(super::exit::SPILL_SCRATCH_GPR),
                value: value as u32,
            });
            code.push(Instruction::StoreFrame32 {
                src: Gpr(super::exit::SPILL_SCRATCH_GPR),
                slot,
            });
        }
        (Some(ExitValue::Int52(value)), Location::Gpr(dst)) => {
            code.push(Instruction::MovImm64 {
                dst,
                value: value as u64,
            });
        }
        (Some(ExitValue::Int52(value)), Location::Frame(slot)) => {
            code.push(Instruction::MovImm64 {
                dst: Gpr(super::exit::SPILL_SCRATCH_GPR),
                value: value as u64,
            });
            code.push(Instruction::StoreFrame64 {
                src: Gpr(super::exit::SPILL_SCRATCH_GPR),
                slot,
            });
        }
        (Some(ExitValue::Double(value)), Location::Fpr(dst)) => {
            code.push(Instruction::MovImm64 {
                dst: Gpr(super::exit::CONST_SCRATCH_GPR),
                value: value.to_bits(),
            });
            code.push(Instruction::FmovFromGpr {
                dst,
                src: Gpr(super::exit::CONST_SCRATCH_GPR),
            });
        }
        (Some(ExitValue::Double(value)), Location::Frame(slot)) => {
            code.push(Instruction::MovImm64 {
                dst: Gpr(super::exit::CONST_SCRATCH_GPR),
                value: value.to_bits(),
            });
            code.push(Instruction::FmovFromGpr {
                dst: Fpr(super::exit::SPILL_SCRATCH_FPR),
                src: Gpr(super::exit::CONST_SCRATCH_GPR),
            });
            code.push(Instruction::StoreFrameFpr {
                src: Fpr(super::exit::SPILL_SCRATCH_FPR),
                slot,
            });
        }
        _ => {}
    }
    code
}

/// Load a formal argument from its entry frame slot into the allocator's home
/// at the instruction position. This replaces entry-time pre-seeding, so a
/// late input can reuse a register or spill slot without being clobbered.
fn materialize_input(
    value: ValueId,
    kind: NumericKind,
    allocation: &IntervalAllocation,
    position: Position,
    input_slots: &BTreeMap<ValueId, u32>,
    code: &mut Vec<Instruction>,
) {
    let Some(slot) = input_slots.get(&value).copied() else {
        return;
    };
    let Some(location) = allocation.location_at(value, position) else {
        return;
    };
    match (location, kind) {
        (Location::Gpr(register), NumericKind::Int32) => {
            code.push(Instruction::LoadFrame32 {
                dst: register,
                slot,
            });
        }
        (Location::Gpr(register), NumericKind::Int52) => {
            code.push(Instruction::LoadFrame64 {
                dst: register,
                slot,
            });
        }
        (Location::Fpr(register), NumericKind::Double) => {
            code.push(Instruction::LoadFrameFpr {
                dst: register,
                slot,
            });
        }
        (Location::Frame(destination), NumericKind::Int32) => {
            let scratch = Gpr(super::exit::SPILL_SCRATCH_GPR);
            code.push(Instruction::LoadFrame32 { dst: scratch, slot });
            code.push(Instruction::StoreFrame32 {
                src: scratch,
                slot: destination,
            });
        }
        (Location::Frame(destination), NumericKind::Int52) => {
            let scratch = Gpr(super::exit::SPILL_SCRATCH_GPR);
            code.push(Instruction::LoadFrame64 { dst: scratch, slot });
            code.push(Instruction::StoreFrame64 {
                src: scratch,
                slot: destination,
            });
        }
        (Location::Frame(destination), NumericKind::Double) => {
            let scratch = Fpr(super::exit::SPILL_SCRATCH_FPR);
            code.push(Instruction::LoadFrameFpr { dst: scratch, slot });
            code.push(Instruction::StoreFrameFpr {
                src: scratch,
                slot: destination,
            });
        }
        _ => {}
    }
}

fn lower_op(
    op: &Op,
    allocation: &IntervalAllocation,
    liveness: &Liveness,
    input_slots: &BTreeMap<ValueId, u32>,
    block: &Block,
    index: u32,
) -> (Vec<Instruction>, Vec<OpExit>) {
    let position = Position {
        block: block.id,
        index,
    };
    let result = position.after();
    let mut code = Vec::new();
    let mut exits = Vec::new();
    match op {
        Op::Input32 { dst } => materialize_input(
            *dst,
            NumericKind::Int32,
            allocation,
            result,
            input_slots,
            &mut code,
        ),
        Op::Input64 { dst } => materialize_input(
            *dst,
            NumericKind::Int52,
            allocation,
            result,
            input_slots,
            &mut code,
        ),
        Op::InputDouble { dst } => materialize_input(
            *dst,
            NumericKind::Double,
            allocation,
            result,
            input_slots,
            &mut code,
        ),
        Op::Const32 { dst, value } => {
            if allocation.location_at(*dst, result).is_none()
                && allocation.remat_at(*dst, result).is_some()
            {
                return (code, exits);
            }
            let (dst, slot) = dest_gpr(
                *dst,
                allocation,
                result,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
            );
            code.push(Instruction::MovImm32 { dst, value: *value });
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrame32 { src: dst, slot });
            }
        }
        Op::Const64 { dst, value } => {
            if allocation.location_at(*dst, result).is_none()
                && allocation.remat_at(*dst, result).is_some()
            {
                return (code, exits);
            }
            let (dst, slot) = dest_gpr(
                *dst,
                allocation,
                result,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
            );
            code.push(Instruction::MovImm64 { dst, value: *value });
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrame64 { src: dst, slot });
            }
        }
        Op::ConstDouble { dst, value } => {
            if allocation.location_at(*dst, result).is_none()
                && allocation.remat_at(*dst, result).is_some()
            {
                return (code, exits);
            }
            code.push(Instruction::MovImm64 {
                dst: Gpr(super::exit::CONST_SCRATCH_GPR),
                value: value.to_bits(),
            });
            let (dst, slot) = dest_fpr(
                *dst,
                allocation,
                result,
                Fpr(super::exit::SPILL_SCRATCH_FPR),
            );
            code.push(Instruction::FmovFromGpr {
                dst,
                src: Gpr(super::exit::CONST_SCRATCH_GPR),
            });
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrameFpr { src: dst, slot });
            }
        }
        Op::Copy32 { dst, src } => {
            let src = load_gpr(
                *src,
                NumericKind::Int32,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
                &mut code,
            );
            let (dst, slot) = dest_gpr(
                *dst,
                allocation,
                result,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
            );
            if src != dst {
                code.push(Instruction::Mov32 { dst, src });
            }
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrame32 { src: dst, slot });
            }
        }
        Op::Copy64 { dst, src } => {
            let src = load_gpr(
                *src,
                NumericKind::Int52,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
                &mut code,
            );
            let (dst, slot) = dest_gpr(
                *dst,
                allocation,
                result,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
            );
            if src != dst {
                code.push(Instruction::Mov64 { dst, src });
            }
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrame64 { src: dst, slot });
            }
        }
        Op::CopyDouble { dst, src } => {
            let src = load_fpr(
                *src,
                allocation,
                position,
                Fpr(super::exit::SPILL_SCRATCH_FPR),
                &mut code,
            );
            let (dst, slot) = dest_fpr(
                *dst,
                allocation,
                result,
                Fpr(super::exit::SPILL_SCRATCH_FPR),
            );
            if src != dst {
                code.push(Instruction::FmovFpr { dst, src });
            }
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrameFpr { src: dst, slot });
            }
        }
        Op::Add32 { dst, lhs, rhs } => {
            lower_add32(
                *dst, *lhs, *rhs, allocation, position, result, &mut code, None, &mut exits,
            );
        }
        Op::CheckedAdd32 { dst, lhs, rhs } => {
            lower_add32(
                *dst,
                *lhs,
                *rhs,
                allocation,
                position,
                result,
                &mut code,
                Some(BailoutKind::Overflow),
                &mut exits,
            );
        }
        Op::CheckedMul32 {
            dst,
            lhs,
            rhs,
            check_negative_zero,
        } => {
            let lhs_reg = load_gpr(
                *lhs,
                NumericKind::Int32,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
                &mut code,
            );
            let rhs_reg = load_gpr(
                *rhs,
                NumericKind::Int32,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR2),
                &mut code,
            );
            let (dst_reg, slot) = dest_gpr(
                *dst,
                allocation,
                result,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
            );
            let result_reg = if *check_negative_zero
                && (slot.is_some() || dst_reg == lhs_reg || dst_reg == rhs_reg)
            {
                Gpr(super::exit::MUL_SCRATCH_GPR)
            } else {
                dst_reg
            };
            code.push(Instruction::Mul32 {
                dst: result_reg,
                lhs: lhs_reg,
                rhs: rhs_reg,
            });
            let overflow = code.len();
            code.push(Instruction::BailoutIf(BailoutPlan {
                kind: BailoutKind::Overflow,
                condition: Condition::Vs,
                recovery: Recovery::None,
            }));
            exits.push(OpExit {
                instruction: overflow,
                kind: BailoutKind::Overflow,
                condition: Condition::Vs,
                recovery: Recovery::None,
            });
            if *check_negative_zero {
                code.push(Instruction::Tst32 {
                    lhs: lhs_reg,
                    rhs: lhs_reg,
                });
                let lhs_check = code.len();
                code.push(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Mi,
                    recovery: Recovery::None,
                }));
                exits.push(OpExit {
                    instruction: lhs_check,
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Mi,
                    recovery: Recovery::None,
                });
                code.push(Instruction::Tst32 {
                    lhs: rhs_reg,
                    rhs: rhs_reg,
                });
                let rhs_check = code.len();
                code.push(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Mi,
                    recovery: Recovery::None,
                }));
                exits.push(OpExit {
                    instruction: rhs_check,
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Mi,
                    recovery: Recovery::None,
                });
            }
            if result_reg != dst_reg {
                code.push(Instruction::Mov32 {
                    dst: dst_reg,
                    src: result_reg,
                });
            }
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrame32 { src: dst_reg, slot });
            }
        }
        Op::Neg32 {
            dst,
            src,
            check_negative_zero,
        } => {
            let src_reg = load_gpr(
                *src,
                NumericKind::Int32,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
                &mut code,
            );
            let (dst_reg, slot) = dest_gpr(
                *dst,
                allocation,
                result,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
            );
            let result_reg = if *check_negative_zero && dst_reg == src_reg {
                Gpr(super::exit::MUL_SCRATCH_GPR)
            } else {
                dst_reg
            };
            code.push(Instruction::Neg32 {
                dst: result_reg,
                src: src_reg,
            });
            let overflow = code.len();
            code.push(Instruction::BailoutIf(BailoutPlan {
                kind: BailoutKind::Overflow,
                condition: Condition::Vs,
                recovery: Recovery::None,
            }));
            exits.push(OpExit {
                instruction: overflow,
                kind: BailoutKind::Overflow,
                condition: Condition::Vs,
                recovery: Recovery::None,
            });
            if *check_negative_zero {
                let zero = code.len();
                code.push(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Eq,
                    recovery: Recovery::None,
                }));
                exits.push(OpExit {
                    instruction: zero,
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Eq,
                    recovery: Recovery::None,
                });
            }
            if result_reg != dst_reg {
                code.push(Instruction::Mov32 {
                    dst: dst_reg,
                    src: result_reg,
                });
            }
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrame32 { src: dst_reg, slot });
            }
        }
        Op::Add64 { dst, lhs, rhs } => {
            let lhs = load_gpr(
                *lhs,
                NumericKind::Int52,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
                &mut code,
            );
            let rhs = load_gpr(
                *rhs,
                NumericKind::Int52,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR2),
                &mut code,
            );
            let (dst, slot) = dest_gpr(
                *dst,
                allocation,
                result,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
            );
            code.push(Instruction::Add64 { dst, lhs, rhs });
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrame64 { src: dst, slot });
            }
        }
        Op::Fadd { dst, lhs, rhs } => {
            let lhs = load_fpr(
                *lhs,
                allocation,
                position,
                Fpr(super::exit::SPILL_SCRATCH_FPR),
                &mut code,
            );
            let rhs = load_fpr(
                *rhs,
                allocation,
                position,
                Fpr(super::exit::SPILL_SCRATCH_FPR2),
                &mut code,
            );
            let (dst, slot) = dest_fpr(
                *dst,
                allocation,
                result,
                Fpr(super::exit::SPILL_SCRATCH_FPR),
            );
            code.push(Instruction::Fadd { dst, lhs, rhs });
            if let Some(slot) = slot {
                code.push(Instruction::StoreFrameFpr { src: dst, slot });
            }
        }
        Op::Cmp32 { lhs, rhs } => {
            let lhs = load_gpr(
                *lhs,
                NumericKind::Int32,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR),
                &mut code,
            );
            let rhs = load_gpr(
                *rhs,
                NumericKind::Int32,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR2),
                &mut code,
            );
            code.push(Instruction::Cmp32 { lhs, rhs });
        }
        Op::Call { dst, args, builtin } => {
            let live = &liveness.live_after[block.id as usize][index as usize];
            for value in live {
                if Some(*value) == *dst {
                    continue;
                }
                let Some(post) = allocation.location_at(*value, position.after()) else {
                    continue;
                };
                let pre = allocation.location_at(*value, position);
                if pre == Some(post) {
                    continue;
                }
                let kind = allocation
                    .segments
                    .get(value)
                    .and_then(|segments| segments.first())
                    .map(|segment| segment.kind)
                    .unwrap_or(NumericKind::Int32);
                match post {
                    Location::Frame(slot) => {
                        if let Some(pre) = pre {
                            code.extend(store_location(pre, slot, allocation, *value));
                        } else if let Some(remat) = allocation.remat_at(*value, position) {
                            code.extend(materialize_to(remat, Location::Frame(slot)));
                        }
                    }
                    Location::Gpr(target) => match pre {
                        Some(Location::Gpr(source)) => {
                            if kind == NumericKind::Int52 {
                                code.push(Instruction::Mov64 {
                                    dst: target,
                                    src: source,
                                });
                            } else {
                                code.push(Instruction::Mov32 {
                                    dst: target,
                                    src: source,
                                });
                            }
                        }
                        Some(Location::Frame(slot)) => {
                            if kind == NumericKind::Int52 {
                                code.push(Instruction::LoadFrame64 { dst: target, slot });
                            } else {
                                code.push(Instruction::LoadFrame32 { dst: target, slot });
                            }
                        }
                        None => {
                            if let Some(remat) = allocation.remat_at(*value, position) {
                                code.extend(materialize_to(remat, Location::Gpr(target)));
                            }
                        }
                        Some(Location::Fpr(_)) => {}
                    },
                    Location::Fpr(target) => match pre {
                        Some(Location::Fpr(source)) => {
                            code.push(Instruction::FmovFpr {
                                dst: target,
                                src: source,
                            });
                        }
                        Some(Location::Frame(slot)) => {
                            code.push(Instruction::LoadFrameFpr { dst: target, slot });
                        }
                        None => {
                            if let Some(remat) = allocation.remat_at(*value, position) {
                                code.extend(materialize_to(remat, Location::Fpr(target)));
                            }
                        }
                        Some(Location::Gpr(_)) => {}
                    },
                }
            }
            for (arg_index, arg) in args.iter().take(2).enumerate() {
                let target = Gpr(arg_index as u8);
                let src = load_gpr(
                    *arg,
                    NumericKind::Int32,
                    allocation,
                    position,
                    Gpr(super::exit::SPILL_SCRATCH_GPR),
                    &mut code,
                );
                if src != target {
                    code.push(Instruction::Mov32 { dst: target, src });
                }
            }
            code.push(Instruction::Call { builtin: *builtin });
            if let Some(dst) = dst {
                let (dst, slot) = dest_gpr(
                    *dst,
                    allocation,
                    result,
                    Gpr(super::exit::SPILL_SCRATCH_GPR),
                );
                if dst != Gpr(0) {
                    code.push(Instruction::Mov32 { dst, src: Gpr(0) });
                }
                if let Some(slot) = slot {
                    code.push(Instruction::StoreFrame32 { src: dst, slot });
                }
            }
        }
        Op::CheckCallIdentity {
            callee, identity, ..
        } => {
            let callee = load_gpr(
                *callee,
                NumericKind::Int32,
                allocation,
                position,
                Gpr(super::exit::SPILL_SCRATCH_GPR2),
                &mut code,
            );
            code.push(Instruction::MovImm32 {
                dst: Gpr(super::exit::SPILL_SCRATCH_GPR),
                value: *identity,
            });
            code.push(Instruction::Cmp32 {
                lhs: callee,
                rhs: Gpr(super::exit::SPILL_SCRATCH_GPR),
            });
            exits.push(OpExit {
                instruction: code.len(),
                kind: BailoutKind::BadType,
                condition: Condition::Ne,
                recovery: Recovery::None,
            });
            code.push(Instruction::BailoutIf(BailoutPlan {
                kind: BailoutKind::BadType,
                condition: Condition::Ne,
                recovery: Recovery::None,
            }));
        }
        Op::CallKnown {
            dst,
            callee,
            args,
            arg_kinds,
            result,
            arg_locations,
            ..
        } => {
            let live = &liveness.live_after[block.id as usize][index as usize];
            for value in live {
                if Some(*value) == *dst {
                    continue;
                }
                let Some(post) = allocation.location_at(*value, position.after()) else {
                    continue;
                };
                let pre = allocation.location_at(*value, position);
                if pre == Some(post) {
                    continue;
                }
                let kind = allocation
                    .segments
                    .get(value)
                    .and_then(|segments| segments.first())
                    .map(|segment| segment.kind)
                    .unwrap_or(NumericKind::Int32);
                match post {
                    Location::Frame(slot) => {
                        if let Some(pre) = pre {
                            code.extend(store_location(pre, slot, allocation, *value));
                        } else if let Some(remat) = allocation.remat_at(*value, position) {
                            code.extend(materialize_to(remat, Location::Frame(slot)));
                        }
                    }
                    Location::Gpr(target) => match pre {
                        Some(Location::Gpr(source)) => {
                            if kind == NumericKind::Int52 {
                                code.push(Instruction::Mov64 {
                                    dst: target,
                                    src: source,
                                });
                            } else {
                                code.push(Instruction::Mov32 {
                                    dst: target,
                                    src: source,
                                });
                            }
                        }
                        Some(Location::Frame(slot)) => {
                            if kind == NumericKind::Int52 {
                                code.push(Instruction::LoadFrame64 { dst: target, slot });
                            } else {
                                code.push(Instruction::LoadFrame32 { dst: target, slot });
                            }
                        }
                        None => {
                            if let Some(remat) = allocation.remat_at(*value, position) {
                                code.extend(materialize_to(remat, Location::Gpr(target)));
                            }
                        }
                        Some(Location::Fpr(_)) => {}
                    },
                    Location::Fpr(target) => match pre {
                        Some(Location::Fpr(source)) => {
                            code.push(Instruction::FmovFpr {
                                dst: target,
                                src: source,
                            });
                        }
                        Some(Location::Frame(slot)) => {
                            code.push(Instruction::LoadFrameFpr { dst: target, slot });
                        }
                        None => {
                            if let Some(remat) = allocation.remat_at(*value, position) {
                                code.extend(materialize_to(remat, Location::Fpr(target)));
                            }
                        }
                        Some(Location::Gpr(_)) => {}
                    },
                }
            }
            for ((arg, kind), location) in args.iter().zip(arg_kinds).zip(arg_locations) {
                match (location, kind) {
                    (Location::Gpr(target), NumericKind::Int32)
                    | (Location::Gpr(target), NumericKind::Int52) => {
                        let src = load_gpr(
                            *arg,
                            *kind,
                            allocation,
                            position,
                            Gpr(super::exit::SPILL_SCRATCH_GPR),
                            &mut code,
                        );
                        if src != *target {
                            if *kind == NumericKind::Int52 {
                                code.push(Instruction::Mov64 { dst: *target, src });
                            } else {
                                code.push(Instruction::Mov32 { dst: *target, src });
                            }
                        }
                    }
                    (Location::Fpr(target), NumericKind::Double) => {
                        let src = load_fpr(
                            *arg,
                            allocation,
                            position,
                            Fpr(super::exit::SPILL_SCRATCH_FPR),
                            &mut code,
                        );
                        if src != *target {
                            code.push(Instruction::FmovFpr { dst: *target, src });
                        }
                    }
                    _ => {}
                }
            }
            code.push(Instruction::Call {
                builtin: super::call_registry::CallRegistry::builtin(*callee),
            });
            if let (Some(dst), Some(kind)) = (dst, result) {
                if *kind == NumericKind::Double {
                    let (dst, slot) = dest_fpr(
                        *dst,
                        allocation,
                        position.after(),
                        Fpr(super::exit::SPILL_SCRATCH_FPR),
                    );
                    if dst != Fpr(0) {
                        code.push(Instruction::FmovFpr { dst, src: Fpr(0) });
                    }
                    if let Some(slot) = slot {
                        code.push(Instruction::StoreFrameFpr { src: dst, slot });
                    }
                } else {
                    let (dst, slot) = dest_gpr(
                        *dst,
                        allocation,
                        position.after(),
                        Gpr(super::exit::SPILL_SCRATCH_GPR),
                    );
                    if dst != Gpr(0) {
                        code.push(Instruction::Mov32 { dst, src: Gpr(0) });
                    }
                    if let Some(slot) = slot {
                        code.push(Instruction::StoreFrame32 { src: dst, slot });
                    }
                }
            }
        }
        Op::BailoutIf {
            kind,
            condition,
            recovery,
        } => {
            code.push(Instruction::BailoutIf(BailoutPlan {
                kind: *kind,
                condition: *condition,
                recovery: *recovery,
            }));
        }
    }
    (code, exits)
}

#[allow(clippy::too_many_arguments)]
fn lower_add32(
    dst: ValueId,
    lhs: ValueId,
    rhs: ValueId,
    allocation: &IntervalAllocation,
    position: Position,
    result: Position,
    code: &mut Vec<Instruction>,
    bailout: Option<BailoutKind>,
    exits: &mut Vec<OpExit>,
) {
    let lhs = load_gpr(
        lhs,
        NumericKind::Int32,
        allocation,
        position,
        Gpr(super::exit::SPILL_SCRATCH_GPR),
        code,
    );
    let rhs = load_gpr(
        rhs,
        NumericKind::Int32,
        allocation,
        position,
        Gpr(super::exit::SPILL_SCRATCH_GPR2),
        code,
    );
    let (dst, slot) = dest_gpr(dst, allocation, result, Gpr(super::exit::SPILL_SCRATCH_GPR));
    let result_reg = if bailout.is_some() && (slot.is_some() || dst == lhs || dst == rhs) {
        Gpr(super::exit::MUL_SCRATCH_GPR)
    } else {
        dst
    };
    code.push(Instruction::Add32 {
        dst: result_reg,
        lhs,
        rhs,
    });
    if let Some(kind) = bailout {
        let index = code.len();
        code.push(Instruction::BailoutIf(BailoutPlan {
            kind,
            condition: Condition::Vs,
            recovery: Recovery::None,
        }));
        exits.push(OpExit {
            instruction: index,
            kind,
            condition: Condition::Vs,
            recovery: Recovery::None,
        });
    }
    if result_reg != dst {
        code.push(Instruction::Mov32 {
            dst,
            src: result_reg,
        });
    }
    if let Some(slot) = slot {
        code.push(Instruction::StoreFrame32 { src: dst, slot });
    }
}

fn load_gpr(
    value: ValueId,
    kind: NumericKind,
    allocation: &IntervalAllocation,
    position: Position,
    scratch: Gpr,
    code: &mut Vec<Instruction>,
) -> Gpr {
    if let Some(location) = allocation.location_at(value, position) {
        match location {
            Location::Gpr(register) => register,
            Location::Frame(slot) => {
                match kind {
                    NumericKind::Int32 => {
                        code.push(Instruction::LoadFrame32 { dst: scratch, slot })
                    }
                    NumericKind::Int52 => {
                        code.push(Instruction::LoadFrame64 { dst: scratch, slot })
                    }
                    NumericKind::Double => panic!("double in GPR"),
                }
                scratch
            }
            Location::Fpr(_) => panic!("fpr in GPR"),
        }
    } else if let Some(remat) = allocation.remat_at(value, position) {
        match remat.evaluate() {
            Some(ExitValue::Int32(value)) => code.push(Instruction::MovImm32 {
                dst: scratch,
                value: value as u32,
            }),
            Some(ExitValue::Int52(value)) => code.push(Instruction::MovImm64 {
                dst: scratch,
                value: value as u64,
            }),
            Some(ExitValue::Double(_)) | None => panic!("invalid GPR remat"),
        }
        scratch
    } else {
        panic!("value has no location")
    }
}

fn load_fpr(
    value: ValueId,
    allocation: &IntervalAllocation,
    position: Position,
    scratch: Fpr,
    code: &mut Vec<Instruction>,
) -> Fpr {
    if let Some(location) = allocation.location_at(value, position) {
        match location {
            Location::Fpr(register) => register,
            Location::Frame(slot) => {
                code.push(Instruction::LoadFrameFpr { dst: scratch, slot });
                scratch
            }
            Location::Gpr(_) => panic!("gpr in FPR"),
        }
    } else if let Some(remat) = allocation.remat_at(value, position) {
        match remat.evaluate() {
            Some(ExitValue::Double(value)) => {
                code.push(Instruction::MovImm64 {
                    dst: Gpr(super::exit::CONST_SCRATCH_GPR),
                    value: value.to_bits(),
                });
                code.push(Instruction::FmovFromGpr {
                    dst: scratch,
                    src: Gpr(super::exit::CONST_SCRATCH_GPR),
                });
                scratch
            }
            _ => panic!("invalid FPR remat"),
        }
    } else {
        panic!("value has no location")
    }
}

fn dest_gpr(
    value: ValueId,
    allocation: &IntervalAllocation,
    position: Position,
    scratch: Gpr,
) -> (Gpr, Option<u32>) {
    match allocation.location_at(value, position) {
        Some(Location::Gpr(register)) => (register, None),
        Some(Location::Frame(slot)) => (scratch, Some(slot)),
        _ => panic!("value has no GPR destination"),
    }
}

fn dest_fpr(
    value: ValueId,
    allocation: &IntervalAllocation,
    position: Position,
    scratch: Fpr,
) -> (Fpr, Option<u32>) {
    match allocation.location_at(value, position) {
        Some(Location::Fpr(register)) => (register, None),
        Some(Location::Frame(slot)) => (scratch, Some(slot)),
        _ => panic!("value has no FPR destination"),
    }
}

fn store_location(
    source: Location,
    slot: u32,
    allocation: &IntervalAllocation,
    value: ValueId,
) -> Vec<Instruction> {
    let kind = allocation
        .segments
        .get(&value)
        .and_then(|segments| segments.first())
        .map(|segment| segment.kind);
    match (source, kind) {
        (Location::Gpr(register), Some(NumericKind::Int52)) => {
            vec![Instruction::StoreFrame64 {
                src: register,
                slot,
            }]
        }
        (Location::Gpr(register), _) => vec![Instruction::StoreFrame32 {
            src: register,
            slot,
        }],
        (Location::Fpr(register), _) => vec![Instruction::StoreFrameFpr {
            src: register,
            slot,
        }],
        (Location::Frame(source), _) => {
            let mut code = Vec::new();
            match kind {
                Some(NumericKind::Int52) => {
                    code.push(Instruction::LoadFrame64 {
                        dst: Gpr(super::exit::SPILL_SCRATCH_GPR),
                        slot: source,
                    });
                    code.push(Instruction::StoreFrame64 {
                        src: Gpr(super::exit::SPILL_SCRATCH_GPR),
                        slot,
                    });
                }
                Some(NumericKind::Double) => {
                    code.push(Instruction::LoadFrameFpr {
                        dst: Fpr(super::exit::SPILL_SCRATCH_FPR),
                        slot: source,
                    });
                    code.push(Instruction::StoreFrameFpr {
                        src: Fpr(super::exit::SPILL_SCRATCH_FPR),
                        slot,
                    });
                }
                _ => {
                    code.push(Instruction::LoadFrame32 {
                        dst: Gpr(super::exit::SPILL_SCRATCH_GPR),
                        slot: source,
                    });
                    code.push(Instruction::StoreFrame32 {
                        src: Gpr(super::exit::SPILL_SCRATCH_GPR),
                        slot,
                    });
                }
            }
            code
        }
    }
}

fn read_value(machine: &Machine, location: Location, kind: NumericKind) -> Option<ExitValue> {
    Some(match (location, kind) {
        (Location::Gpr(register), NumericKind::Int32) => {
            ExitValue::Int32(machine.u64(register) as u32 as i32)
        }
        (Location::Gpr(register), NumericKind::Int52) => {
            ExitValue::Int52(machine.u64(register) as i64)
        }
        (Location::Fpr(register), NumericKind::Double) => ExitValue::Double(machine.f64(register)),
        (Location::Frame(slot), NumericKind::Int32) => {
            ExitValue::Int32(machine.frame_u64(slot) as u32 as i32)
        }
        (Location::Frame(slot), NumericKind::Int52) => {
            ExitValue::Int52(machine.frame_u64(slot) as i64)
        }
        (Location::Frame(slot), NumericKind::Double) => ExitValue::Double(machine.frame_f64(slot)),
        _ => return None,
    })
}

fn set_argument(machine: &mut Machine, slot: u32, value: ExitValue) {
    match value {
        ExitValue::Int32(value) => machine.set_frame_u64(slot, u64::from(value as u32)),
        ExitValue::Int52(value) => machine.set_frame_u64(slot, value as u64),
        ExitValue::Double(value) => machine.set_frame_f64(slot, value),
    }
}
