// SPDX-License-Identifier: BSD-3-Clause
//! A suspended activation owns its caller. The target is a weak guard:
//! it can retire while the VM runs a getter, collection or host callback.
//! Losing that guard falls through at the post-call PC with the completed
//! result. Never invoke an already completed call a second time.

use super::{BaselineTier, Body, EntryKind};
use crate::baseline::capacity::{CallDependency, Lease};

pub(crate) struct FrameLease {
    pub(super) owner: Lease<Body>,
    resume: EntryKind,
    dependency: Option<CallDependency>,
}

impl FrameLease {
    pub(super) fn new(owner: Lease<Body>, resume: EntryKind) -> Self {
        Self {
            owner,
            resume,
            dependency: None,
        }
    }
}

impl BaselineTier<'_> {
    pub(super) fn guard_resolved_target(
        &mut self,
        caller: Option<usize>,
        resume: usize,
        callee: usize,
        lease: &mut FrameLease,
    ) {
        // The guard belongs to this invocation only. Closures, proxies
        // and bound functions can change targets between calls at one PC.
        if lease.resume == EntryKind::CallResume(resume)
            && self.resident.accepts(&caller, &lease.owner)
            && self.compiled_block(Some(callee)).is_some()
            && let Some(edge) = self.resident.call_dependency(&caller, &Some(callee))
        {
            lease.dependency = Some(edge);
            self.roots.stats.guarded_calls += 1;
        }
    }

    pub(super) fn resume_frame(
        &mut self,
        id: Option<usize>,
        entry: EntryKind,
        pending: FrameLease,
    ) -> Option<Lease<Body>> {
        if pending.resume != entry || !self.resident.accepts(&id, &pending.owner) {
            return None;
        }
        if pending.dependency.is_some_and(|edge| !edge.is_valid()) {
            self.roots.stats.stale_call_dependencies += 1;
            return None;
        }
        Some(pending.owner)
    }
}
