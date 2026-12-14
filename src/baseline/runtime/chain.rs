// SPDX-License-Identifier: BSD-3-Clause
//! Execute linked script callees without entering the interpreter loop.
//! Each native invocation goes through the same typed windows, safepoint
//! maps and version checks as an ordinary entry. No raw native address or
//! synthetic word survives the call. Owned argument/local banks and the
//! exact suspended publication move together on transfer to the VM.
use super::*;

pub(super) fn fits(code: &CompiledBaselineBlock, limits: ChainLimits) -> bool {
    code.inlined_callees().is_empty()
        || (limits.max_depth > 0 && code.max_inlined_frame_words() <= limits.available_words)
}

type Frame = MaterializedChainFrame;
type Pending = (usize, usize, u32);

impl Frame {
    fn native<'a>(&'a mut self, script: &'a Script) -> NativeFrame<'a> {
        NativeFrame {
            locals: &mut self.locals,
            arguments: &mut self.arguments,
            pending: &mut self.lease,
            captured: script.chain_captures(self.callee_index),
        }
    }
}

fn borrow_frame<'a>(f: &'a mut NativeFrame<'_>) -> NativeFrame<'a> {
    NativeFrame {
        locals: f.locals,
        arguments: f.arguments,
        captured: f.captured,
        pending: f.pending,
    }
}

impl BaselineTier<'_> {
    pub(super) fn inline_valid(&self, code: &CompiledBaselineBlock) -> bool {
        code.inlined_callees().iter().all(|&id| {
            let key = Some(id);
            !matches!(
                self.cache.get(&key),
                Some(BlockSlot::Jettisoned { .. } | BlockSlot::Retired { .. })
            ) && (!self.resident.contains_key(&key) || self.resident.get(&key).is_some())
        })
    }

    pub(super) fn retire_inliners(
        &mut self,
        id: Option<usize>,
        reason: JettisonReason,
        cooldown: usize,
    ) {
        let Some(index) = id else { return };
        // Only pure leaves can be inlined, so there is no recursive
        // inlining graph. The resident table bounds this scan.
        let dependents: Vec<_> = self
            .cache
            .keys()
            .copied()
            .filter(|&k| {
                self.compiled_block(k)
                    .is_some_and(|code| code.inlined_callees().contains(&index))
            })
            .collect();
        for caller in dependents {
            self.jettison_internal(caller, reason, cooldown);
        }
    }

    fn linked_child(
        &mut self,
        id: Option<usize>,
        (pc, resume): (usize, usize),
        input: Option<super::capture::Guard>,
        spare: &mut Vec<Frame>,
        caller: &NativeFrame<'_>,
        limits: ChainLimits,
    ) -> Option<(Frame, Pending, ChainLimits)> {
        let (mut parent_frame, mut parent_version) = limits.root_parent?;
        let pin = &caller.pending.as_ref()?.owner;
        if !self.resident.accepts(&id, pin) {
            return None;
        }
        let site = self.call_site_info(id, pc)?;
        if site.kind != CallSiteKind::Call
            || site.resume_pc != resume
            || !self.compiled_block(id)?.has_call_resume_offset(resume)
        {
            return None;
        }
        let count = (site.arg_count_including_this as usize).checked_sub(1)?;
        let end = site.this_local as usize;
        let actual = caller.locals.get(end.checked_sub(count)?..=end)?;
        let (reg, target) = self.script.block_call_target(id, pc)?;
        if reg != site.callee_raw_reg {
            return None;
        }
        let undef = RuntimeValue::Scalar(ValueBits::UNDEFINED);
        let (callee_index, identity, observed) = if let Some(index) = target {
            if !self.script.is_direct_chain_callee(index) {
                return None;
            }
            (index, undef.clone(), None)
        } else {
            let value = match VirtualRegister::from_offset(reg)? {
                VirtualRegister::Local(i) => caller.locals.get(i as usize)?,
                VirtualRegister::Argument(i) => caller.arguments.get(i as usize)?,
                VirtualRegister::Constant(_) => return None,
            };
            let RuntimeValue::Object(object) = value else {
                return None;
            };
            let (index, owner, version, identity) = object.chainable_script_callback()?;
            // Only an already committed closure exit can carry a
            // non-root parent. Recheck the exact live callback before
            // restoring it, including slow exits that throw.
            if let Some(sample) = input {
                if !sample.matches(owner, version, identity) {
                    return None;
                }
                (parent_frame, parent_version) = (owner, version);
            }
            if (owner, version) != (parent_frame, parent_version)
                || !self.script.is_chainable_closure_callee(index)
            {
                return None;
            }
            (index, value.clone(), Some(identity))
        };
        // Specialize newly gained dynamic identities before admitting the
        // callee. Capacity admission never evicts the pinned caller, and the
        // callee is not pinned yet, so this cannot strand a live frame.
        if !self.session.is_requested(Some(callee_index)) {
            self.maybe_specialize_dynamic_inlines(Some(callee_index));
        }
        // Never admit or recompile between a guard and a jump. Cold,
        // revoked and megamorphic calls use the ordinary VM link path.
        let callee = self.compiled_block(Some(callee_index))?;
        let nargs = FIRST_ARGUMENT.checked_add(callee.parameters().max(count))?;
        let n = callee.locals();
        let child_limits = ChainLimits {
            max_depth: limits.max_depth.checked_sub(1)?,
            available_words: limits.available_words.checked_sub(n.checked_add(nargs)?)?,
            ..limits
        };
        if !self.inline_valid(callee) || !fits(callee, child_limits) {
            return None;
        }
        let link = self.call_links.get_mut(&(id, pc))?;
        if !matches!(
            link.state,
            CallSiteState::Monomorphic | CallSiteState::Polymorphic
        ) {
            return None;
        }
        let variant = link.variants.iter_mut().find(|v| {
            v.callee_index == callee_index && !v.is_bound && v.new_target_identity.is_none()
        })?;
        if variant.dependency.is_none() {
            variant.dependency = self.resident.call_dependency(&id, &Some(callee_index));
        }
        let lease =
            self.resident
                .pin_call(&id, pin, &Some(callee_index), variant.dependency.as_ref()?)?;
        let (mut locals, mut arguments) = spare
            .pop()
            .map(|f| (f.locals, f.arguments))
            .unwrap_or_default();
        locals.resize(n, undef.clone());
        arguments.resize(nargs, undef);
        self.stats.chain_copy_words += count;
        arguments[CALLEE] = identity;
        for (dst, src) in arguments[FIRST_ARGUMENT - 1..]
            .iter_mut()
            .zip(actual.iter().rev())
        {
            *dst = src.clone();
        }
        if variant.identity != observed {
            variant.identity = None;
        }
        let poly = usize::from(link.state == CallSiteState::Polymorphic);
        self.stats.call_ic_hits += 1;
        self.stats.call_ic_polymorphic_hits += poly;
        let counters = self.counters_mut(id);
        counters.call_ic_hits += 1;
        counters.call_ic_polymorphic_hits += poly;
        if let Some(feedback) = self.call_feedback.get_mut(&(id, pc)) {
            feedback.hits += 1;
            feedback.polymorphic_hits += poly;
        }
        let frame = Frame {
            lease: Some(FrameLease::new(lease, EntryKind::FunctionEntry)),
            callee_index,
            locals,
            arguments,
            arg_count: count,
            parent_frame,
            parent_version,
            pending_call: None,
        };
        Some((frame, (pc, resume, site.dst_local), child_limits))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn dispatch_chain(
        &mut self,
        root_id: Option<usize>,
        entry: EntryKind,
        mut root: NativeFrame<'_>,
        budget: usize,
        mut limits: ChainLimits,
        realm: Option<&Rc<Realm>>,
        global_scope_mask: u64,
    ) -> Option<Result<ChainExecution, ExecError>> {
        let mut parked = Default::default();
        let exit = match self.run_frame(
            root_id,
            entry,
            limits,
            borrow_frame(&mut root),
            budget,
            realm,
            global_scope_mask,
            &mut parked,
        )? {
            Ok(exit) => exit,
            Err(err) => return Some(Err(err)),
        };
        if !matches!(exit, NativeExecution::CallHandoff { .. }) {
            return Some(Ok(ChainExecution::Direct(exit)));
        }
        Some(self.continue_chain(root_id, &mut root, exit, &mut limits, parked, realm))
    }

    fn continue_chain(
        &mut self,
        root_id: Option<usize>,
        root: &mut NativeFrame<'_>,
        mut exit: NativeExecution,
        limits: &mut ChainLimits,
        mut parked: super::super::function::active::Exits,
        realm: Option<&Rc<Realm>>,
    ) -> Result<ChainExecution, ExecError> {
        let mut frames = Vec::<Frame>::new();
        let mut root_pending = None;
        let mut spare = Vec::<Frame>::new();
        loop {
            let id = frames.last().map_or(root_id, |x| Some(x.callee_index));
            let frame = match frames.last_mut() {
                None => borrow_frame(root),
                Some(frame) => frame.native(self.script),
            };
            let (entry, budget) = match exit {
                NativeExecution::CallHandoff {
                    pc,
                    resume_pc,
                    remaining_budget,
                } if remaining_budget > 0
                    && let Some((child, pending, next)) = self.linked_child(
                        id,
                        (pc, resume_pc),
                        parked.front().and_then(|p| p.input),
                        &mut spare,
                        &frame,
                        *limits,
                    ) =>
                {
                    let suspended = frame.pending.as_mut().ok_or(ExecError::ChainTransfer)?;
                    self.guard_resolved_target(id, resume_pc, child.callee_index, suspended);
                    if let Some(caller) = frames.last_mut() {
                        caller.pending_call = Some(pending)
                    } else {
                        root_pending = Some(pending)
                    }
                    self.stats.direct_call_chain_entries += 1;
                    self.counters_mut(Some(child.callee_index))
                        .direct_call_chain_entries += 1;
                    frames.push(child);
                    *limits = next;
                    (EntryKind::FunctionEntry, remaining_budget - 1)
                }
                NativeExecution::Return {
                    value,
                    remaining_budget,
                } if !frames.is_empty() => {
                    let mut child = frames.pop().ok_or(ExecError::ChainTransfer)?;
                    limits.available_words += child.locals.len() + child.arguments.len();
                    limits.max_depth += 1;
                    // At most a small bounded pool of banks, local to this
                    // dispatch. Clear every owner before reuse or GC.
                    if spare.len() < 8
                        && child.locals.capacity() + child.arguments.capacity() <= 256
                    {
                        child.locals.clear();
                        child.arguments.clear();
                        debug_assert!(child.lease.is_none());
                        spare.push(child);
                    }
                    let (locals, pending) = match frames.last_mut() {
                        None => (&mut *root.locals, root_pending.take()),
                        Some(caller) => (&mut caller.locals[..], caller.pending_call.take()),
                    };
                    let (_, resume, dst) = pending.ok_or(ExecError::ChainTransfer)?;
                    *locals
                        .get_mut(dst as usize)
                        .ok_or(ExecError::ChainTransfer)? = value;
                    self.stats.direct_call_chain_returns += 1;
                    self.counters_mut(id).direct_call_chain_returns += 1;
                    (EntryKind::CallResume(resume), remaining_budget)
                }
                _ if !parked.is_empty() => return Err(ExecError::ChainTransfer),
                other => {
                    let Some((root_call_pc, root_resume_pc, root_dst_local)) = root_pending else {
                        return Ok(ChainExecution::Direct(other));
                    };
                    self.stats.direct_call_chain_deopts += 1;
                    self.counters_mut(id).direct_call_chain_deopts += 1;
                    return Ok(ChainExecution::Transfer {
                        root_call_pc,
                        root_resume_pc,
                        root_dst_local,
                        frames,
                        leaf_exit: other,
                    });
                }
            };
            let (id, frame) = match frames.last_mut() {
                Some(child) => (Some(child.callee_index), child.native(self.script)),
                None => (root_id, borrow_frame(root)),
            };
            // After a nested entry commits, restarting the root would repeat
            // stores. All fallible guards precede descent. A broken invariant
            // here is terminal and releases the entire private frame stack.
            exit = self
                .run_frame(id, entry, *limits, frame, budget, realm, 0, &mut parked)
                .and_then(Result::ok)
                .ok_or(ExecError::ChainTransfer)?;
        }
    }
}
