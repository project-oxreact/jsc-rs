// SPDX-License-Identifier: BSD-3-Clause
//! The native thunk cannot call the collector. On exit it has already
//! materialized every word into a RuntimeValue. These own root guards, so
//! keeping a live slot in place traces it during GC in a slow operation,
//! nested activation or argument conversion. We can release dead guards
//! without a second stack of strong handles or any machine stack walk.

use super::{EntryKind, NativeExecution, RuntimeValue, Script};
use crate::baseline::safepoint::{FramePlan, Slot};
use crate::values::ValueBits;
use std::collections::HashMap;

const MAX_PLANS: usize = 32;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RootStats {
    pub invalidated_blocks: usize,
    pub revoked_entries: usize,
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
    plans: HashMap<Id, Option<FramePlan>>,
    pub(super) stats: RootStats,
}

pub(super) struct Frame<'a> {
    pub(super) locals: &'a mut [RuntimeValue],
    pub(super) arguments: &'a mut [RuntimeValue],
    pub(super) captured: &'a [usize],
}

impl Maps {
    pub(super) fn enter(
        &mut self,
        script: &Script,
        id: Id,
        entry: EntryKind,
        frame: &mut Frame<'_>,
    ) {
        if self.plans.len() < MAX_PLANS {
            self.plans.entry(id).or_insert_with(|| {
                let block = match id {
                    Some(i) => script.function_block(i)?,
                    None => script.entry_block(),
                };
                FramePlan::build(block).ok()
            });
        }
        match entry {
            EntryKind::FunctionEntry => (), // op_enter initializes every local
            EntryKind::OsrLoop(pc) => {
                if self.recover(id, pc, frame) {
                    self.stats.mapped_osr += 1;
                }
            }
            EntryKind::CallResume(pc)
            | EntryKind::ScopeResume(pc)
            | EntryKind::SlowResume(pc)
            | EntryKind::PropertyResume(pc) => {
                if self.recover(id, pc, frame) {
                    self.stats.mapped_resumes += 1;
                }
            }
        }
    }

    pub(super) fn exit(&mut self, id: Id, exit: &NativeExecution, frame: &mut Frame<'_>) {
        match *exit {
            NativeExecution::CallHandoff { pc, .. }
            | NativeExecution::PropertyHandoff { pc, .. }
            | NativeExecution::ScopeHandoff { pc, .. } => {
                if self.recover(id, pc, frame) {
                    self.stats.mapped_handoffs += 1;
                }
            }
            NativeExecution::SlowExit { pc, .. } => {
                if self.recover(id, pc, frame) {
                    self.stats.mapped_guard_exits += 1;
                }
            }
            // A materialized return already owns its result. A budget
            // failure unwinds directly. Neither resumes the current frame.
            NativeExecution::Return { .. } | NativeExecution::BudgetExceeded { .. } => (),
        }
    }

    fn recover(&mut self, id: Id, pc: usize, frame: &mut Frame<'_>) -> bool {
        let Some(map) = self
            .plans
            .get(&id)
            .and_then(Option::as_ref)
            .and_then(|plan| plan.at(pc))
            .filter(|map| map.fits(frame.locals.len(), frame.arguments.len()))
        else {
            self.stats.conservative_frames += 1;
            return false;
        };
        // Preserve VM-visible lexical cells independently of normal CFG
        // use. Extra actuals and aliased arguments stay with the VM.
        for (i, value) in frame.locals.iter_mut().enumerate() {
            if !matches!(value, RuntimeValue::Object(_) | RuntimeValue::Symbol(_)) {
                continue;
            }
            if map.contains(Slot::Local(i)) || frame.captured.binary_search(&i).is_ok() {
                self.stats.live_cell_slots += 1;
            } else {
                *value = RuntimeValue::Scalar(ValueBits::UNDEFINED);
                self.stats.cleared_cell_slots += 1;
            }
        }
        for (i, value) in frame.arguments[..map.argument_slots()]
            .iter_mut()
            .enumerate()
        {
            if !matches!(value, RuntimeValue::Object(_) | RuntimeValue::Symbol(_)) {
                continue;
            }
            if map.contains(Slot::Argument(i))
                || frame
                    .captured
                    .binary_search(&(frame.locals.len() + i))
                    .is_ok()
            {
                self.stats.live_cell_slots += 1;
            } else {
                *value = RuntimeValue::Scalar(ValueBits::UNDEFINED);
                self.stats.cleared_cell_slots += 1;
                self.stats.cleared_argument_cells += 1;
            }
        }
        true
    }
}
