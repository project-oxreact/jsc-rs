// SPDX-License-Identifier: BSD-3-Clause
//! Interpreter side of the inline handoff. Rebuild the active chain at
//! its saved PCs. No caller bytecode, argument evaluation or callee
//! prologue is repeated.
use super::*;
use crate::{
    baseline::{EntryKind, ExecError, NativeFrame},
    ftl::{
        inline,
        inline_cache::{Action, Request},
    },
};

pub(super) struct Resume {
    remaining: usize,
    frames: Vec<inline::Frame>,
}

pub(super) fn execute(
    hook: &mut dyn BaselineHook,
    block: Option<usize>,
    entry: EntryKind,
    frame: NativeFrame<'_>,
    realm: &Rc<Realm>,
    budget: usize,
    limits: ChainLimits,
) -> Result<Option<Result<ChainExecution, ExecError>>, Resume> {
    if let Some(index) = block
        && frame.captured.is_empty()
        && matches!(entry, EntryKind::FunctionEntry | EntryKind::OsrLoop(_))
        && let Some(args) = frame.arguments.get(FIRST_ARGUMENT..)
        && let Some(action) = hook.try_inline(Request {
            realm,
            index,
            osr: if let EntryKind::OsrLoop(pc) = entry {
                Some((pc, frame.locals))
            } else {
                None
            },
            args,
            budget,
            depth: limits.max_depth,
            available: limits.available_words,
        })
    {
        return match action {
            Action::Completed(r) => Ok(Some(Ok(ChainExecution::Direct(r)))),
            Action::Interpret => Ok(None),
            Action::Resume {
                remaining,
                frames,
                copies,
            } => {
                if let Some(copies) = copies {
                    for (pc, slot) in copies {
                        if frames[0].location.pc > pc {
                            frame.locals[slot] = args[0].clone();
                        }
                    }
                }
                Err(Resume { remaining, frames })
            }
        };
    }
    Ok(hook.try_execute_chained(block, entry, frame, budget, limits))
}

impl<'a, B: Copy> Stack<'a, B> {
    pub(super) fn restore_inline(
        &mut self,
        exit: Resume,
        functions: &[Code<'a, B>],
        available: &mut usize,
    ) -> Result<(), Error> {
        self.budget = exit.remaining;
        let mut frames = exit.frames.into_iter().peekable();
        while let Some(frame) = frames.next() {
            let active = self.last_mut().ok_or(Error::Heap)?;
            if active.block_id != Some(Some(frame.location.function))
                || active.block.locals != frame.locals.len()
            {
                return Err(Error::Heap);
            }
            active.pc = frame.location.pc;
            active.native_entry_attempted = true;
            // Preserve earlier OSR attempts. They are tracked per loop header,
            // so a later loop can still enter without retrying the same header.
            for (slot, value) in active.registers.iter_mut().zip(frame.locals) {
                if let Some(x) = value {
                    *slot = RuntimeValue::Scalar(x.boxed());
                }
            }
            let Some(next) = frames.peek() else { break };
            let index = next.location.function;
            let callee = functions.get(index).ok_or(Error::Heap)?;
            let ins = crate::bytecode::decode_at(&active.block.code.bytes, active.pc)?;
            if ins.opcode().name != "op_call" {
                return Err(Error::Heap);
            }
            let identity = match active.block.calls.get(&active.pc) {
                Some((_, Callee::Function(target))) if *target == index => None,
                Some((_, Callee::Register(reg))) => {
                    let Some(crate::baseline::VirtualRegister::Local(slot)) =
                        crate::baseline::VirtualRegister::from_offset(*reg)
                    else {
                        return Err(Error::Heap);
                    };
                    let object = active
                        .registers
                        .get(slot as usize)
                        .ok_or(Error::Heap)?
                        .clone();
                    let info = object.object()?.callback_info().ok_or(Error::Heap)?;
                    if info.index != index {
                        return Err(Error::Heap);
                    }
                    Some((object, info.parent))
                }
                _ => return Err(Error::Heap),
            };
            active.dst = Destination::Register(ins.register(0).ok_or(Error::Heap)?);
            active.call_site = active.pc;
            active.pc = ins.next_offset();
            let parent = if let Some((_, parent)) = &identity {
                *parent
            } else {
                let hops = callee
                    .level
                    .checked_sub(1)
                    .and_then(|level| active.block.level.checked_sub(level))
                    .ok_or(Error::Heap)?;
                self.ancestor(hops).ok_or(Error::Heap)?
            };
            let args = next
                .arguments
                .iter()
                .map(|x| RuntimeValue::Scalar(x.boxed()))
                .collect::<Vec<_>>();
            let mut child = Activation::new(callee.clone(), &args, *available, Some(parent))?;
            if let Some((function, _)) = identity {
                child.registers[callee.locals + CALLEE] = function;
            }
            child.global = self.frame(parent.frame).global;
            child.block_id = Some(Some(index));
            *available -= child.registers.len();
            self.push(child);
        }
        Ok(())
    }
}
