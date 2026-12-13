// SPDX-License-Identifier: BSD-3-Clause
//! A call link is a pair of weak publication identities. Block indices
//! and generation numbers alone can coincide after eviction or in a
//! different tier session. Links never retain an executable mapping.

use super::{Cache, Lease, Watchpoint};

#[derive(Clone)]
pub struct CallDependency {
    caller: Watchpoint,
    target: Watchpoint,
}

impl CallDependency {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.caller.is_valid() && self.target.is_valid()
    }
}

impl<K: Ord + Copy, T> Cache<K, T> {
    /// Capture only published versions. A missing or revoked endpoint
    /// must be linked anew by the owning tier.
    #[must_use]
    pub fn call_dependency(&self, caller: &K, target: &K) -> Option<CallDependency> {
        let edge = CallDependency {
            caller: self.watchpoint(caller)?,
            target: self.watchpoint(target)?,
        };
        edge.is_valid().then_some(edge)
    }

    /// Recheck the suspended caller and both publications before heating
    /// or pinning the target. Recursive calls acquire an independent pin.
    pub fn pin_call(
        &mut self,
        caller: &K,
        frame: &Lease<T>,
        target: &K,
        edge: &CallDependency,
    ) -> Option<Lease<T>> {
        if !self.accepts(caller, frame)
            || !frame.watchpoint().same_publication(&edge.caller)
            || !self.watchpoint(target)?.same_publication(&edge.target)
        {
            return None;
        }
        self.pin(target)
    }
}
