// SPDX-License-Identifier: BSD-3-Clause
//! A call link caches only immutable layout, never a publication. Resolve
//! and pin both endpoints once per non-reentrant dispatch. Every transfer
//! back into the interpreter goes through the ordinary frame lease path.

use super::*;
use crate::baseline::capacity::Lease;
use crate::baseline::function::active::{Exits, Route, Target, Window};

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
        let pair = if !recursive && code.osr_bytecode_offset().is_none() {
            let target = callee?;
            let caller_id = id?;
            let body = self.compiled_block(Some(target))?;
            let (back_pc, back_site) = body.single_call()?;
            let (back_reg, back_id) = self.script.block_call_target(Some(target), back_pc)?;
            if back_id != id
                || back_reg != back_site.callee_raw_reg
                || !self.script.is_direct_chain_callee(caller_id)
            {
                return None;
            }
            Some((caller_id, body.route(back_pc, back_site)?))
        } else {
            None
        };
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
            // The capture check below additionally proves the input layout.
            if callee.is_some_and(|expected| expected != index)
                || !self.script.is_chainable_closure_callee(index)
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
                (recursive || pair.is_some()).then_some(limits.max_depth),
            )?;
            self.roots
                .mapped(Some(index), 0, locals, target.args())
                .then_some(target)
        };
        let (first, rest) = link.variants.split_first_mut()?;
        let mut target = prepare(first)?;
        let mut other = match rest.first_mut() {
            None => None,
            Some(second) => Some(prepare(second)?),
        };
        if let Some((root, back)) = pair {
            if other.is_some() {
                return None;
            }
            other = Some(self.reverse_target(root, &target, back, limits)?);
        }
        let inputs = capture::Inputs {
            script: self.script,
            caches: &self.scope_caches,
            roots: &self.roots,
        };
        inputs.check(&mut target, frame, parent, dynamic.is_some())?;
        if let Some(second) = &mut other {
            inputs.check(second, frame, parent, dynamic.is_some())?;
        }
        Some(Window {
            reverse: pair.map(|(_, route)| route),
            stack_avoided: 0,
            caller,
            route,
            target,
            other,
            dynamic,
            parked: Default::default(),
            stack: std::mem::take(&mut self.recursion),
        })
    }

    // A two-cycle may have different frame sizes, arities and return
    // offsets on its two edges. Validate the reverse publication and
    // exact maps independently before entering either prepared target.
    fn reverse_target(
        &mut self,
        root: usize,
        forward: &Target,
        route: Route,
        limits: ChainLimits,
    ) -> Option<Target> {
        let id = Some(forward.id);
        let link = self.call_links.get_mut(&(id, route.pc))?;
        if link.state != CallSiteState::Monomorphic {
            return None;
        }
        let v = link.variants.first_mut()?;
        if v.callee_index != root || v.is_bound || v.new_target_identity.is_some() {
            return None;
        }
        if v.dependency.is_none() {
            v.dependency = self.resident.call_dependency(&id, &Some(root));
        }
        let pin =
            self.resident
                .pin_call(&id, &forward.owner, &Some(root), v.dependency.as_ref()?)?;
        let n = forward.owner.enter()?.as_ref().ok()?.locals();
        let m = pin.enter()?.as_ref().ok()?.locals();
        let back = Target::new(
            root,
            pin,
            route,
            limits.available_words,
            Some(limits.max_depth),
        )?;
        if !self.roots.mapped(id, route.pc, n, forward.args())
            || !self.roots.mapped(id, route.resume, n, forward.args())
            || !self.roots.mapped(Some(root), 0, m, back.args())
        {
            return None;
        }
        Some(back)
    }

    pub(super) fn finish_window(&mut self, id: Option<usize>, window: Window<'_>) -> Exits {
        let n = window.target.returns + window.other.as_ref().map_or(0, |t| t.returns);
        let poly = if window.other.is_some() && window.reverse.is_none() {
            n
        } else {
            0
        };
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
        self.stats.chain_avoided_words += window.stack_avoided;
        for (i, target) in std::iter::once(&window.target)
            .chain(&window.other)
            .enumerate()
        {
            self.stats.chain_copy_words += target.copies;
            self.stats.chain_reused_words += target.reused;
            if target.reads != 0 {
                let reads = target.reads;
                self.stats.active_scope_reads += reads;
                self.stats.native_scope_handoffs += reads;
                self.stats.native_scope_resumes += reads;
                self.stats.scope_cache_hits += reads;
                let child = self.counters_mut(Some(target.id));
                child.scope_handoffs += reads;
                child.scope_resumes += reads;
                child.scope_cache_hits += reads;
            }
            let count = target.returns;
            if count == 0 {
                continue;
            }
            let (owner, pc) = match (i, window.reverse) {
                (1, Some(back)) => (Some(window.target.id), back.pc),
                _ => (id, window.route.pc),
            };
            let hits = if poly > 0 { count } else { 0 };
            let parent = self.counters_mut(owner);
            parent.call_handoffs += count;
            parent.call_resumes += count;
            parent.call_ic_hits += count;
            parent.call_ic_polymorphic_hits += hits;
            if let Some(feedback) = self.call_feedback.get_mut(&(owner, pc)) {
                feedback.hits += count;
                feedback.polymorphic_hits += hits;
            }
            let child = self.counters_mut(Some(target.id));
            child.entries += count;
            child.returns += count;
            child.direct_call_chain_entries += count;
            child.direct_call_chain_returns += count;
            if let Some(variant) = self.call_links.get_mut(&(owner, pc)).and_then(|link| {
                link.variants
                    .iter_mut()
                    .find(|v| v.callee_index == target.id)
            }) && variant.identity != target.observed
            {
                variant.identity = None;
            }
        }
        window.parked
    }
}
