// SPDX-License-Identifier: BSD-3-Clause
//! A call link caches only immutable layout, never a publication. Resolve
//! and pin both endpoints once per non-reentrant dispatch. Every transfer
//! back into the interpreter goes through the ordinary frame lease path.

use super::*;
use crate::baseline::capacity::Lease;
use crate::baseline::function::active::{Exits, Target, Window};

impl BaselineTier<'_> {
    /// Disable sealed call batches for work-count comparisons.
    pub fn set_active_calls(&mut self, enabled: bool) {
        self.active_calls = enabled;
    }

    pub(super) fn window<'a>(
        &mut self,
        id: Option<usize>,
        caller: &'a Lease<Body>,
        frame: &NativeFrame<'_>,
        limits: ChainLimits,
    ) -> Option<Window<'a>> {
        if !self.active_calls || limits.max_depth == 0 || !frame.captured.is_empty() {
            return None;
        }
        let parent = limits.root_parent?;
        let code = caller.enter()?.as_ref().ok()?;
        // Preparing a window does not pay for single-use callers. Keep
        // ordinary handoffs for those and keep recovery policy orthogonal.
        let (pc, site) = code.single_call()?;
        let (reg, callee) = self.script.block_call_target(id, pc)?;
        let recursive = id.is_some() && id == callee;
        if !recursive {
            code.osr_bytecode_offset()?;
        }
        let link = self.call_links.get_mut(&(id, pc))?;
        if !matches!(
            link.state,
            CallSiteState::Monomorphic | CallSiteState::Polymorphic
        ) || link.variants.len() > 2
            || self.session.profile().enabled()
        {
            return None;
        }
        let route = match link.route {
            Some(route) => route,
            None => {
                let route = code.route(pc, site)?;
                link.route = Some(route);
                route
            }
        };
        if !self
            .roots
            .mapped(id, pc, frame.locals.len(), frame.arguments.len())
            || !self
                .roots
                .mapped(id, route.resume, frame.locals.len(), frame.arguments.len())
        {
            return None;
        }
        if reg != site.callee_raw_reg {
            return None;
        }
        // A register target is identified at every native handoff. Keep
        // at most two prepared versions. Larger ICs use normal chaining.
        let dynamic = callee.is_none().then_some((site.callee, parent));
        let mut prepare = |variant: &mut CallVariantEntry| {
            let index = variant.callee_index;
            // These targets never read CALLEE or a captured binding, even
            // when the call itself was made via a live function object.
            if callee.is_some_and(|expected| expected != index)
                || !self.script.is_direct_chain_callee(index)
                || !self.script.chain_captures(index).is_empty()
                || variant.is_bound
                || variant.new_target_identity.is_some()
            {
                return None;
            }
            if variant.dependency.is_none() {
                variant.dependency = self.resident.call_dependency(&id, &Some(index));
            }
            let pin =
                self.resident
                    .pin_call(&id, caller, &Some(index), variant.dependency.as_ref()?)?;
            let locals = pin.enter()?.as_ref().ok()?.locals();
            let target = Target::new(
                index,
                pin,
                route,
                limits.available_words,
                recursive.then_some(limits.max_depth),
            )?;
            self.roots
                .mapped(Some(index), 0, locals, target.args())
                .then_some(target)
        };
        let (first, rest) = link.variants.split_first_mut()?;
        let target = prepare(first)?;
        let other = match rest.first_mut() {
            None => None,
            Some(second) => Some(prepare(second)?),
        };
        Some(Window {
            caller,
            route,
            target,
            other,
            dynamic,
            parked: Default::default(),
            stack: std::mem::take(&mut self.recursion),
        })
    }

    pub(super) fn finish_window(&mut self, id: Option<usize>, window: Window<'_>) -> Exits {
        let n = window.target.returns + window.other.as_ref().map_or(0, |t| t.returns);
        let poly = if window.other.is_some() { n } else { 0 };
        self.stats.call_ic_polymorphic_hits += poly;
        self.recursion = window.stack;
        self.stats.active_stack_growths = self.recursion.recycle();
        self.stats.active_windows += 1;
        self.stats.active_returns += n;
        self.stats.active_side_exits += usize::from(!window.parked.is_empty());
        self.stats.native_entries += n;
        self.stats.native_returns += n;
        self.stats.native_call_handoffs += n;
        self.stats.native_call_resumes += n;
        self.stats.direct_call_chain_entries += n;
        self.stats.direct_call_chain_returns += n;
        self.stats.call_ic_hits += n;
        self.roots.stats.guarded_calls += n;
        let parent = self.counters_mut(id);
        parent.call_handoffs += n;
        parent.call_resumes += n;
        parent.call_ic_hits += n;
        parent.call_ic_polymorphic_hits += poly;
        if let Some(feedback) = self.call_feedback.get_mut(&(id, window.route.pc)) {
            feedback.hits += n;
            feedback.polymorphic_hits += poly;
        }
        for target in std::iter::once(&window.target).chain(&window.other) {
            let count = target.returns;
            if count == 0 {
                continue;
            }
            let child = self.counters_mut(Some(target.id));
            child.entries += count;
            child.returns += count;
            child.direct_call_chain_entries += count;
            child.direct_call_chain_returns += count;
            if let Some(variant) =
                self.call_links
                    .get_mut(&(id, window.route.pc))
                    .and_then(|link| {
                        link.variants
                            .iter_mut()
                            .find(|v| v.callee_index == target.id)
                    })
                && variant.identity != target.observed
            {
                variant.identity = None;
            }
        }
        window.parked
    }
}
