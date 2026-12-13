// SPDX-License-Identifier: BSD-3-Clause
//! Only real VM frames use delayed writeback. Direct ABI calls still
//! return a complete frame. A VM entry keeps all original owners in
//! place until the native result has been decoded and its origin checked.

use super::Frame;
use crate::baseline::{
    BaselineTier, CompiledBaselineBlock, EntryKind, ExecError, NativeExecution,
    deopt::{Mode, Origin, WriteStats},
    safepoint::{RootMap, Slot},
};
use crate::interpreter::RuntimeValue;

#[derive(Default, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Direct,
    Native,
    Pending,
}

pub(super) struct Writeback<'a> {
    map: Option<&'a RootMap>,
    captured: &'a [usize],
    counts: &'a mut WriteStats,
}

impl Writeback<'_> {
    pub(super) fn skip(&mut self, index: usize, old: &RuntimeValue, word: u64) -> bool {
        if let Some(map) = self.map {
            if !map.contains(Slot::Local(index)) && self.captured.binary_search(&index).is_err() {
                self.counts.dead += 1;
                return true;
            }
            // JS equality collapses signed zero and rejects NaN. Compare
            // exact boxed encodings when deciding to leave a slot alone.
            if matches!(old,RuntimeValue::Scalar(bits) if bits.raw()==word) {
                self.counts.unchanged += 1;
                return true;
            }
        }
        self.counts.written += 1;
        false
    }
}

impl BaselineTier<'_> {
    pub fn set_recovery_mode(&mut self, mode: Mode) {
        self.recovery = mode;
    }

    #[must_use]
    pub fn exit_writes(&self) -> WriteStats {
        self.writes
    }

    pub(in crate::baseline::runtime) fn dispatch_exit(
        &mut self,
        compiled: &CompiledBaselineBlock,
        id: Option<usize>,
        entry: EntryKind,
        frame: &mut Frame<'_>,
        budget: usize,
        window: Option<&mut crate::baseline::function::active::Window<'_>>,
    ) -> Result<NativeExecution, ExecError> {
        let incoming = self.roots.enter(
            id,
            entry,
            frame.locals.len(),
            frame.arguments,
            frame.captured,
        );
        let scratch = &mut self.scratch;
        scratch.phase = Phase::Native;
        let pristine = self.pristine_string_methods.take();
        let result = compiled.execute_incoming_with_methods(
            entry,
            frame.locals,
            incoming,
            budget,
            scratch,
            window,
            pristine.as_ref(),
        );
        self.write_exit(id, frame, result)
    }

    // Hand the same selective writeback path the already executed native
    // bank. The fresh child arguments own any dynamic CALLEE identity.
    pub(in crate::baseline::runtime) fn restore_child(
        &mut self,
        id: Option<usize>,
        frame: &mut Frame<'_>,
        done: crate::baseline::function::active::Parked,
    ) -> Result<NativeExecution, ExecError> {
        let scratch = &mut self.scratch;
        if let Err(err) = scratch.marshal(frame.locals, frame.arguments, &[]) {
            scratch.recycle();
            return Err(err);
        }
        scratch.words[..done.locals.len()].copy_from_slice(&done.locals);
        scratch.phase = Phase::Pending;
        self.write_exit(id, frame, Ok(done.exit))
    }

    fn write_exit(
        &mut self,
        id: Option<usize>,
        frame: &mut Frame<'_>,
        result: Result<NativeExecution, ExecError>,
    ) -> Result<NativeExecution, ExecError> {
        let scratch = &mut self.scratch;
        if scratch.phase != Phase::Pending {
            return result;
        }
        scratch.phase = Phase::Direct;
        // Both failure and cancellation drain the staging vectors before
        // another activation or callback can see this scratch.
        let restored = (|| {
            let pc = match &result {
                Ok(
                    NativeExecution::SlowExit { pc, .. }
                    | NativeExecution::CallHandoff { pc, .. }
                    | NativeExecution::ScopeHandoff { pc, .. }
                    | NativeExecution::PropertyHandoff { pc, .. },
                ) => Some(*pc),
                Ok(NativeExecution::BudgetExceeded { .. }) => None,
                Ok(NativeExecution::Return { .. }) | Err(_) => return Ok(()),
            };
            let filter = pc.map(|pc| {
                let map = self
                    .roots
                    .plans
                    .get(&id)
                    .and_then(|p| p.at(pc))
                    .filter(|map| {
                        self.recovery == Mode::Live
                            && map.fits(frame.locals.len(), frame.arguments.len())
                    });
                self.writes.exits += 1;
                self.writes.mapped += usize::from(map.is_some());
                self.writes.last = Some(Origin { function: id, pc });
                Writeback {
                    map,
                    captured: frame.captured,
                    counts: &mut self.writes,
                }
            });
            // Baseline publishes the immutable pool of this exact script
            // block. The active lease keeps its generation pinned.
            let block = match id {
                None => self.script.entry_block(),
                Some(index) => self
                    .script
                    .function_block(index)
                    .expect("verified Baseline block"),
            };
            scratch.restore(
                frame.locals,
                frame.arguments,
                block.constants(),
                None,
                filter,
            )?;
            Ok(())
        })();
        scratch.recycle();
        restored?;
        result
    }
}
