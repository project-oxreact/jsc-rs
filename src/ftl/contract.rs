// SPDX-License-Identifier: BSD-3-Clause
//! An eligible graph owns frozen numbers and booleans. It cannot hold
//! a GC reference, touch JS state or call a user conversion. Compilation
//! can be cancelled between frontend analysis and B3 emission without
//! publishing any partially initialized procedure.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) static ACTIVE: AtomicBool = AtomicBool::new(false);
pub(super) fn poll(stop: &AtomicBool) -> Result<(), Error> {
    if stop.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// A validated, owned snapshot. The original graph and constant pool
/// can be dropped or changed before emission.
pub struct Eligible(pub(super) Source);
impl Eligible {
    pub fn node_count(&self) -> usize {
        self.0.nodes.len()
    }
    pub fn block_count(&self) -> usize {
        self.0.blocks.len()
    }
    pub fn phi_count(&self) -> usize {
        self.0.phis.len()
    }
    pub fn emit(self, stop: &AtomicBool) -> Result<Lowered, Error> {
        self.emit_with_checks(stop, false)
    }
    pub(super) fn emit_with_checks(
        self,
        stop: &AtomicBool,
        prune_proven: bool,
    ) -> Result<Lowered, Error> {
        poll(stop)?;
        let code = lower::emit(self.0, stop, prune_proven)?;
        poll(stop)?;
        Ok(code)
    }
}

/// Execution budget reusable across evaluator invocations. Cancellation
/// takes precedence over exhaustion and does not spend fuel.
pub struct Budget<'a> {
    remaining: usize,
    stop: &'a AtomicBool,
}
impl<'a> Budget<'a> {
    pub fn new(remaining: usize, stop: &'a AtomicBool) -> Self {
        Self { remaining, stop }
    }
    pub fn remaining(&self) -> usize {
        self.remaining
    }
    pub(super) fn step(&mut self) -> Result<(), Fault> {
        if self.stop.load(Ordering::Acquire) {
            return Err(Fault::Cancelled);
        }
        self.remaining = self.remaining.checked_sub(1).ok_or(Fault::Budget)?;
        Ok(())
    }
}
/// Point immediately after block arguments and before the first
/// operation. The local definitions are simultaneous, including
/// loop-carried values. No slot here can hold a heap pointer.
#[derive(Debug, PartialEq, Eq)]
pub struct Safepoint {
    pub origin: CodeOrigin,
    pub locals: Vec<Option<(ValueId, Rep)>>,
}
impl Lowered {
    pub fn block_entry(&self, block: b3::BlockId) -> Option<Safepoint> {
        if !self.procedure.is_block_live(block) {
            return None;
        }
        let body = self.source.blocks.get(block.index() as usize)?;
        let locals = body
            .head
            .iter()
            .map(|slot| slot.and_then(|id| self.result(id)))
            .collect();
        Some(Safepoint {
            origin: body.origin,
            locals,
        })
    }
}
