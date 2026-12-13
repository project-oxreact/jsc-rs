// SPDX-License-Identifier: BSD-3-Clause
//! Reconstruct a guarded call stack before exposing the first slow effect.
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn materialize_native_chain<'a, B: ScriptHost>(
    stack: &mut Stack<'a, B>,
    caller_id: usize,
    root_call_pc: usize,
    root_resume_pc: usize,
    root_dst_local: u32,
    frames: Vec<MaterializedChainFrame>,
    leaf_exit: crate::baseline::NativeExecution,
    functions: &[Code<'a, B>],
    script_function_count: usize,
    realm: &std::rc::Rc<Realm>,
    available: &mut usize,
    baseline: Option<&mut (dyn BaselineHook + '_)>,
) -> Result<(), Error> {
    if let crate::baseline::NativeExecution::BudgetExceeded { pc } = leaf_exit {
        return Err(Error::BudgetExceeded(pc));
    }
    if matches!(leaf_exit, crate::baseline::NativeExecution::Return { .. }) {
        return Err(Error::Heap);
    }
    {
        let root = stack.frames[caller_id].as_mut().ok_or(Error::Heap)?;
        root.pc = root_resume_pc;
        root.call_site = root_call_pc;
        root.dst = Destination::Register(!(root_dst_local as i32));
        root.baseline_resume = Some(BaselinePendingResume {
            handoff_pc: root_call_pc,
            resume_pc: root_resume_pc,
            kind: BaselineResumeKind::Call,
        });
    }
    if frames.is_empty() || frames.len() > (MAX_CALLS + 1).saturating_sub(stack.live.len()) {
        return Err(Error::Heap);
    }
    for frame in frames {
        let callee = functions
            .get(frame.callee_index)
            .ok_or(Error::Heap)?
            .clone();
        let parent = Link {
            frame: frame.parent_frame,
            version: frame.parent_version,
        };
        if !stack
            .frames
            .get(parent.frame)
            .and_then(Option::as_ref)
            .is_some_and(|f| f.version == parent.version)
            || frame.locals.len() != callee.locals
            || frame.arguments.len() != FIRST_ARGUMENT + callee.parameters.max(frame.arg_count)
            || frame.callee_index >= script_function_count
        {
            return Err(Error::Heap);
        }
        let mut child = Activation::new(
            callee.clone(),
            &frame.arguments[FIRST_ARGUMENT..FIRST_ARGUMENT + frame.arg_count],
            *available,
            Some(parent),
        )?;
        *available -= child.registers.len();
        child.global = stack.frame(parent.frame).global;
        child.block_id = Some(Some(frame.callee_index));
        child.native_entry_attempted = true;
        child.baseline_lease = frame.lease;
        child.registers[..callee.locals].clone_from_slice(&frame.locals);
        child.registers[callee.locals..].clone_from_slice(&frame.arguments);
        if let Some((call_pc, resume_pc, dst_local)) = frame.pending_call {
            child.pc = resume_pc;
            child.call_site = call_pc;
            child.dst = Destination::Register(!(dst_local as i32));
            child.baseline_resume = Some(BaselinePendingResume {
                handoff_pc: call_pc,
                resume_pc,
                kind: BaselineResumeKind::Call,
            });
        }
        stack.push(child);
    }
    let leaf_id = *stack.live.last().ok_or(Error::Heap)?;
    let leaf_block_id = stack.frames[leaf_id]
        .as_ref()
        .ok_or(Error::Heap)?
        .block_id
        .ok_or(Error::Heap)?;
    match leaf_exit {
        crate::baseline::NativeExecution::CallHandoff {
            pc,
            resume_pc,
            remaining_budget,
        } => {
            let _ = try_baseline_call_fast_path(
                stack,
                leaf_id,
                leaf_block_id,
                pc,
                resume_pc,
                remaining_budget,
                functions,
                script_function_count,
                realm,
                available,
                baseline,
            )?;
            Ok(())
        }
        crate::baseline::NativeExecution::PropertyHandoff {
            pc,
            resume_pc,
            remaining_budget,
            ..
        } => {
            let fast_hit = if remaining_budget > 0
                && let Some(hook) = baseline
            {
                let leaf = stack.frames[leaf_id].as_mut().ok_or(Error::Heap)?;
                let leaf_block = leaf.block.clone();
                let (leaf_locals, leaf_args) = leaf.registers.split_at_mut(leaf_block.locals);
                hook.try_property_fast_path(
                    leaf_block_id,
                    pc,
                    leaf_locals,
                    leaf_args,
                    &leaf_block.constants,
                    realm,
                )?
            } else {
                false
            };
            let leaf = stack.frames[leaf_id].as_mut().ok_or(Error::Heap)?;
            if fast_hit {
                stack.budget = remaining_budget - 1;
                leaf.pc = resume_pc;
                leaf.baseline_resume = Some(BaselinePendingResume {
                    handoff_pc: pc,
                    resume_pc,
                    kind: BaselineResumeKind::Property,
                });
            } else {
                stack.budget = remaining_budget;
                leaf.pc = pc;
                leaf.baseline_resume = Some(BaselinePendingResume {
                    handoff_pc: pc,
                    resume_pc,
                    kind: BaselineResumeKind::Property,
                });
            }
            Ok(())
        }
        crate::baseline::NativeExecution::ScopeHandoff {
            pc,
            resume_pc,
            remaining_budget,
            ..
        } => {
            let fast_hit = remaining_budget > 0
                && baseline.is_some_and(|hook| hook.try_scope_fast_path(leaf_block_id, pc, stack));
            let leaf = stack.frames[leaf_id].as_mut().ok_or(Error::Heap)?;
            if fast_hit {
                stack.budget = remaining_budget - 1;
                leaf.pc = resume_pc;
                leaf.baseline_resume = Some(BaselinePendingResume {
                    handoff_pc: pc,
                    resume_pc,
                    kind: BaselineResumeKind::Scope,
                });
            } else {
                stack.budget = remaining_budget;
                leaf.pc = pc;
                leaf.baseline_resume = Some(BaselinePendingResume {
                    handoff_pc: pc,
                    resume_pc,
                    kind: BaselineResumeKind::Scope,
                });
            }
            Ok(())
        }
        crate::baseline::NativeExecution::SlowExit {
            pc,
            remaining_budget,
            ..
        } => {
            let resume_opt = baseline.and_then(|hook| hook.slow_resume_offset(leaf_block_id, pc));
            let leaf = stack.frames[leaf_id].as_mut().ok_or(Error::Heap)?;
            stack.budget = remaining_budget;
            leaf.pc = pc;
            leaf.baseline_resume = resume_opt.map(|resume_pc| BaselinePendingResume {
                handoff_pc: pc,
                resume_pc,
                kind: BaselineResumeKind::Slow,
            });
            Ok(())
        }
        crate::baseline::NativeExecution::Return { .. }
        | crate::baseline::NativeExecution::BudgetExceeded { .. } => unreachable!(),
    }
}
