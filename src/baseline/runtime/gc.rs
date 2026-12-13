// SPDX-License-Identifier: BSD-3-Clause
//! The native thunk cannot call the collector. On exit it has already
//! materialized every word into a RuntimeValue. These own root guards, so
//! keeping a live slot in place traces it during GC in a slow operation,
//! nested activation or argument conversion. We can release dead guards
//! without a second stack of strong handles or any machine stack walk.

mod bridge;
mod exit;
#[cfg(test)]
mod tests;
pub(in crate::baseline) use bridge::{CELL_CALLABLE_BIT, CELL_OBJECT_BIT, FrameScratch};

use super::{EntryKind, NativeExecution, RuntimeValue};
use crate::baseline::safepoint::{FramePlan, RootMap, Slot};
use crate::values::ValueBits;
use std::collections::HashMap;

const MAX_PLANS: usize = 32;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RootStats {
    /// Actual allocation or growth events for the native ABI vectors.
    pub bridge_growths: usize,
    /// Capacity of those vectors retained after the most recent entry.
    pub scratch_bytes: usize,
    /// Synthetic handles backed directly by caller slots.
    pub borrowed_inputs: usize,
    /// New owners required by non-scalar native results or moves.
    pub output_clones: usize,
    /// Number of materialized values inspected by root recovery alone.
    pub scanned_slots: usize,
    /// Number of slots a full pass over the same mapped banks would inspect.
    pub mapped_slots: usize,
    /// Live storage and backing allocations for published location maps.
    pub plan_bytes: usize,
    pub plan_allocations: usize,
    pub invalidated_blocks: usize,
    pub revoked_entries: usize,
    pub guarded_calls: usize,
    pub stale_call_dependencies: usize,
    pub uncached_sites: usize,
    pub mapped_osr: usize,
    pub mapped_resumes: usize,
    pub mapped_handoffs: usize,
    pub mapped_guard_exits: usize,
    pub conservative_frames: usize,
    pub live_cell_slots: usize,
    pub cleared_cell_slots: usize,
    pub cleared_argument_cells: usize,
}

type Id = Option<usize>;

#[derive(Default)]
pub(super) struct Maps {
    plans: HashMap<Id, FramePlan>,
    pub(super) stats: RootStats,
}

pub(crate) struct Frame<'a> {
    pub(crate) pending: &'a mut Option<super::FrameLease>,
    pub(crate) locals: &'a mut [RuntimeValue],
    pub(crate) arguments: &'a mut [RuntimeValue],
    pub(crate) captured: &'a [usize],
}

impl Maps {
    pub(super) fn mapped(&self, id: Id, pc: usize, locals: usize, arguments: usize) -> bool {
        self.plans
            .get(&id)
            .and_then(|plan| plan.at(pc))
            .is_some_and(|map| map.fits(locals, arguments))
    }
    pub(super) fn prepare(&self, block: crate::compiler::BlockView<'_>) -> Option<FramePlan> {
        (self.plans.len() < MAX_PLANS)
            .then(|| FramePlan::build(block).ok())
            .flatten()
    }

    pub(super) fn install(&mut self, id: Id, plan: Option<FramePlan>) {
        self.forget(id);
        if let Some(plan) = plan {
            self.stats.plan_bytes += plan.metadata_bytes();
            self.stats.plan_allocations += plan.allocations();
            self.plans.insert(id, plan);
        }
    }

    pub(super) fn forget(&mut self, id: Id) {
        if let Some(old) = self.plans.remove(&id) {
            self.stats.plan_bytes -= old.metadata_bytes();
            self.stats.plan_allocations -= old.allocations();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn enter<'a>(
        &'a mut self,
        id: Id,
        entry: EntryKind,
        locals: usize,
        args: &'a mut [RuntimeValue],
        captured: &'a [usize],
        keep_locals: &'a [u32],
        keep_args: &'a [u32],
    ) -> Incoming<'a> {
        let (pc, counter) = match entry {
            EntryKind::FunctionEntry => return Incoming::Direct(args),
            EntryKind::OsrLoop(pc) => (pc, &mut self.stats.mapped_osr),
            EntryKind::CallResume(pc)
            | EntryKind::ScopeResume(pc)
            | EntryKind::SlowResume(pc)
            | EntryKind::PropertyResume(pc) => (pc, &mut self.stats.mapped_resumes),
        };
        let Some(map) = self
            .plans
            .get(&id)
            .and_then(|plan| plan.at(pc))
            .filter(|m| m.fits(locals, args.len()))
        else {
            self.stats.conservative_frames += 1;
            return Incoming::Direct(args);
        };
        *counter += 1;
        Incoming::Mapped {
            args,
            captured,
            map,
            stats: &mut self.stats,
            keep_locals,
            keep_args,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn exit(
        &mut self,
        id: Id,
        exit: &NativeExecution,
        frame: &mut Frame<'_>,
        scratch: &FrameScratch,
        keep_locals: &[u32],
        keep_args: &[u32],
    ) {
        let (pc, counter) = match *exit {
            NativeExecution::CallHandoff { pc, .. }
            | NativeExecution::PropertyHandoff { pc, .. }
            | NativeExecution::ScopeHandoff { pc, .. } => (pc, &mut self.stats.mapped_handoffs),
            NativeExecution::SlowExit { pc, .. } => (pc, &mut self.stats.mapped_guard_exits),
            NativeExecution::Return { .. } | NativeExecution::BudgetExceeded { .. } => return,
        };
        let Some(map) = self
            .plans
            .get(&id)
            .and_then(|plan| plan.at(pc))
            .filter(|m| m.fits(frame.locals.len(), frame.arguments.len()))
        else {
            self.stats.conservative_frames += 1;
            return;
        };
        *counter += 1;
        recover(
            map,
            frame.locals,
            frame.arguments,
            frame.captured,
            &scratch.cells,
            None,
            &mut self.stats,
            keep_locals,
            keep_args,
        );
    }
}

/// Direct ABI clients and unplanned frames keep the complete frame. A VM
/// resume can prune only after validating all words, before native entry.
pub(in crate::baseline) enum Incoming<'a> {
    Direct(&'a [RuntimeValue]),
    Mapped {
        args: &'a mut [RuntimeValue],
        captured: &'a [usize],
        map: &'a RootMap,
        stats: &'a mut RootStats,
        keep_locals: &'a [u32],
        keep_args: &'a [u32],
    },
}

impl<'a> Incoming<'a> {
    pub(in crate::baseline) fn values(&self) -> &[RuntimeValue] {
        match self {
            Self::Direct(args) => args,
            Self::Mapped { args, .. } => args,
        }
    }

    pub(in crate::baseline) fn recover(
        self,
        locals: &mut [RuntimeValue],
        scratch: &mut FrameScratch,
    ) -> &'a [RuntimeValue] {
        match self {
            Self::Direct(args) => args,
            Self::Mapped {
                args,
                captured,
                map,
                stats,
                keep_locals,
                keep_args,
            } => {
                recover(
                    map,
                    locals,
                    args,
                    captured,
                    &scratch.cells,
                    Some(&mut scratch.words),
                    stats,
                    keep_locals,
                    keep_args,
                );
                args
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn recover(
    map: &RootMap,
    locals: &mut [RuntimeValue],
    args: &mut [RuntimeValue],
    captured: &[usize],
    cells: &bridge::Cells,
    mut words: Option<&mut [u64]>,
    stats: &mut RootStats,
    keep_locals: &[u32],
    keep_args: &[u32],
) {
    let n = locals.len();
    stats.mapped_slots += n + map.argument_slots();
    for i in cells.indices() {
        let (slot, value) = if i < n {
            (Slot::Local(i), &mut locals[i])
        } else if i - n < map.argument_slots() {
            (Slot::Argument(i - n), &mut args[i - n])
        } else {
            continue;
        };
        stats.scanned_slots += 1;
        // A formal cleared on entry can still be in the exit set. No
        // mutation occurs during the thunk other than writes to locals.
        if !matches!(value, RuntimeValue::Object(_) | RuntimeValue::Symbol(_)) {
            continue;
        }
        let kept_by_fast_path = if i < n {
            keep_locals.binary_search(&(i as u32)).is_ok()
        } else {
            keep_args.binary_search(&((i - n) as u32)).is_ok()
        };
        if map.contains(slot) || captured.binary_search(&i).is_ok() || kept_by_fast_path {
            stats.live_cell_slots += 1;
        } else {
            *value = RuntimeValue::Scalar(ValueBits::UNDEFINED);
            if let Some(bank) = words.as_deref_mut() {
                bank[i] = ValueBits::UNDEFINED.raw();
            }
            stats.cleared_cell_slots += 1;
            stats.cleared_argument_cells += usize::from(i >= n);
        }
    }
}
