// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Frame layout and call/return behavior
// adapted from WebKit Source/JavaScriptCore/interpreter/CallFrame.h and
// llint/LowLevelInterpreter{,64}.asm. See WEBKIT-LICENSES and COPYING.LIB.

use super::object::CallArguments;
use super::{Error, Exit, Frame, Runtime, RuntimeValue, Word};
use crate::emitter::Bytecode;
use std::collections::HashMap;

// In JSVALUE64 five header registers precede 'this'. Keep the layout for
// argument addressing, but store control state separately from scalar words.
pub(crate) const FIRST_ARGUMENT: usize = 6;
const MAX_CALLS: usize = 256;
const MAX_STACK_WORDS: usize = 1 << 20;

#[derive(Clone, Copy)]
pub(crate) enum Callee<B> {
    Host(B),
    Function(usize),
    Parameter(i32),
}

/// Ranges are half-open bytecode offsets in a single block. An inner
/// handler precedes its enclosing handler in the table.
pub(crate) struct Handler {
    pub range: std::ops::Range<usize>,
    /// Locals allocated inside the protected statement. Hoisted vars and
    /// enclosing loops have already been allocated before this range.
    pub temporaries: std::ops::Range<usize>,
    pub target: usize,
    pub binding: i32,
}

/// Immutable after emission. Each block owns its call sites and constants.
pub(crate) struct Block<B> {
    pub code: Bytecode,
    pub level: u32,
    pub constants: Vec<RuntimeValue>,
    pub locals: usize,
    pub parameters: usize,
    pub handlers: Vec<Handler>,
    pub calls: HashMap<usize, (i32, Callee<B>)>,
}

struct Activation<'a, B> {
    block: &'a Block<B>,
    // Stack index of the lexical parent, which can differ from the caller.
    // The direct-only call model guarantees it outlives this activation.
    parent: Option<usize>,
    generation: usize,
    registers: Vec<RuntimeValue>,
    arguments: CallArguments,
    pc: usize,
    call_site: usize,
    // When suspended, this is the destination in this frame for op_ret.
    dst: i32,
}

impl<'a, B> Activation<'a, B> {
    fn new(
        block: &'a Block<B>,
        args: &[RuntimeValue],
        available: usize,
        parent: Option<usize>,
    ) -> Result<Self, Error> {
        let size = block
            .locals
            .checked_add(FIRST_ARGUMENT)
            .and_then(|n| n.checked_add(block.parameters.max(args.len())))
            .filter(|&n| n <= available)
            .ok_or(Error::StackOverflow)?;
        let mut registers = vec![RuntimeValue::Scalar(Word::UNDEFINED); size];
        let formals = &mut registers[block.locals + FIRST_ARGUMENT..];
        // Retain surplus actuals and pad missing formals independently of
        // the observable argument count. Both consume the stack budget.
        formals[..args.len()].clone_from_slice(args);
        Ok(Self {
            block,
            parent,
            generation: 0,
            registers,
            arguments: CallArguments::new(args.len(), block.parameters),
            pc: 0,
            call_site: 0,
            dst: 0,
        })
    }

    fn frame(&mut self) -> (Frame<'_, RuntimeValue>, &mut CallArguments) {
        let (locals, arguments) = self.registers.split_at_mut(self.block.locals);
        (
            Frame {
                locals,
                arguments,
                constants: &self.block.constants,
                jumps: &self.block.code.out_of_line,
            },
            &mut self.arguments,
        )
    }
}

// Follow lexical links, never dynamic caller frames. In particular, a
// recursive or sibling call reuses the current function's parent.
fn ancestor<B>(stack: &[Activation<'_, B>], hops: u32) -> Option<usize> {
    let mut index = stack.len().checked_sub(1)?;
    for _ in 0..hops {
        index = stack.get(index)?.parent?;
    }
    Some(index)
}

// JavaScript recursion never recurses through Rust. Bound both the number
// of calls and their aggregate register storage, including the script.
pub(crate) fn execute_script<B: Copy>(
    main: &Block<B>,
    functions: &[Block<B>],
    mut budget: usize,
    mut host: impl FnMut(B, &[RuntimeValue], Runtime<'_>) -> Result<RuntimeValue, Error>,
) -> Result<RuntimeValue, Error> {
    let realm = std::rc::Rc::default();
    let entry = Activation::new(main, &[], MAX_STACK_WORDS, None)?;
    let mut available = MAX_STACK_WORDS - entry.registers.len();
    let mut stack = vec![entry];
    let mut generation = 0usize;
    loop {
        let active = stack.last_mut().expect("script frame");
        let block = active.block;
        let pc = active.pc;
        let (mut frame, arguments) = active.frame();
        let result = frame.resume(&block.code.bytes, pc, &mut budget, &realm, arguments);
        if let Err(Error::Thrown { offset, value }) = result {
            if let Some(value) = unwind(&mut stack, &mut available, offset, value)? {
                return Err(Error::Thrown { offset, value });
            }
            continue;
        }
        match result? {
            Exit::NewCallback {
                offset,
                resume,
                dst,
                index,
            } => {
                if functions
                    .get(index)
                    .is_none_or(|child| child.level != block.level + 1)
                {
                    return Err(Error::Unsupported {
                        offset,
                        opcode: "op_new_func_exp",
                    });
                }
                active.pc = resume;
                let owner = active.generation;
                let callback = realm.callback(index, stack.len() - 1, owner)?;
                stack.last_mut().unwrap().frame().0.write(dst, callback)?;
            }
            Exit::Return(value) => {
                available += active.registers.len();
                stack.pop();
                let Some(caller) = stack.last_mut() else {
                    return Ok(value);
                };
                let dst = caller.dst;
                caller.frame().0.write(dst, value)?;
            }
            Exit::Scope {
                offset,
                resume,
                hops,
                slot,
                local,
                store,
            } => {
                active.pc = resume;
                let owner =
                    ancestor(&stack, hops)
                        .filter(|_| hops > 0)
                        .ok_or(Error::Unsupported {
                            offset,
                            opcode: if store {
                                "op_put_to_scope"
                            } else {
                                "op_get_from_scope"
                            },
                        })?;
                let current = stack.len() - 1;
                let (src, from, dst, to) = if store {
                    (current, local, owner, slot)
                } else {
                    (owner, slot, current, local)
                };
                let value = stack[src].frame().0.read(from)?;
                stack[dst].frame().0.write(to, value)?;
            }
            Exit::Call {
                offset,
                resume,
                dst,
                callee,
                args,
            } => {
                let unsupported = Error::Unsupported {
                    offset,
                    opcode: "op_call",
                };
                let Some(&(reg, target)) = block.calls.get(&offset) else {
                    return Err(unsupported);
                };
                if reg != callee {
                    return Err(unsupported);
                }
                active.pc = resume;
                match target {
                    Callee::Host(builtin) => {
                        match host(builtin, &args, Runtime::new(&realm)) {
                            Ok(value) => active.frame().0.write(dst, value)?,
                            // A builtin's exception is thrown from its call
                            // instruction and may be caught by a handler.
                            Err(Error::Thrown { offset, value }) => {
                                if let Some(value) =
                                    unwind(&mut stack, &mut available, offset, value)?
                                {
                                    return Err(Error::Thrown { offset, value });
                                }
                            }
                            Err(Error::Property) => {
                                let value = realm.property_error()?;
                                if let Some(value) =
                                    unwind(&mut stack, &mut available, offset, value)?
                                {
                                    return Err(Error::Thrown { offset, value });
                                }
                            }
                            Err(Error::StringOverflow) => {
                                let value = realm
                                    .exception("RangeError", RuntimeValue::text("Out of memory"))?;
                                if let Some(value) =
                                    unwind(&mut stack, &mut available, offset, value)?
                                {
                                    return Err(Error::Thrown { offset, value });
                                }
                            }
                            Err(Error::StackOverflow) => {
                                let value = realm.exception(
                                    "RangeError",
                                    RuntimeValue::text("Maximum call stack size exceeded."),
                                )?;
                                if unwind(&mut stack, &mut available, offset, value)?.is_some() {
                                    return Err(Error::StackOverflow);
                                }
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    Callee::Function(_) | Callee::Parameter(_) => {
                        active.dst = dst;
                        active.call_site = offset;
                        let (index, parent) = match target {
                            Callee::Function(index) => {
                                let callee =
                                    functions.get(index).ok_or_else(|| unsupported.clone())?;
                                let parent = callee
                                    .level
                                    .checked_sub(1)
                                    .and_then(|level| block.level.checked_sub(level))
                                    .and_then(|hops| ancestor(&stack, hops))
                                    .ok_or_else(|| unsupported.clone())?;
                                (index, parent)
                            }
                            Callee::Parameter(reg) => {
                                let value = active.frame().0.read(reg)?;
                                let Some(info) =
                                    value.object().ok().and_then(|obj| obj.callback_info())
                                else {
                                    let value = realm.exception(
                                        "TypeError",
                                        RuntimeValue::text("Value is not a function"),
                                    )?;
                                    if let Some(value) =
                                        unwind(&mut stack, &mut available, offset, value)?
                                    {
                                        return Err(Error::Thrown { offset, value });
                                    }
                                    continue;
                                };
                                if stack
                                    .get(info.parent)
                                    .is_none_or(|frame| frame.generation != info.generation)
                                {
                                    return Err(unsupported);
                                }
                                (info.index, info.parent)
                            }
                            Callee::Host(_) => unreachable!(),
                        };
                        let callee = functions.get(index).ok_or(unsupported)?;
                        let child = if stack.len() > MAX_CALLS {
                            Err(Error::StackOverflow)
                        } else {
                            Activation::new(callee, &args, available, Some(parent))
                        };
                        let child = match child {
                            Ok(child) => child,
                            Err(Error::StackOverflow) => {
                                let value = realm.exception(
                                    "RangeError",
                                    RuntimeValue::text("Maximum call stack size exceeded."),
                                )?;
                                if unwind(&mut stack, &mut available, offset, value)?.is_some() {
                                    return Err(Error::StackOverflow);
                                }
                                continue;
                            }
                            Err(e) => return Err(e),
                        };
                        let mut child = child;
                        generation = generation.checked_add(1).ok_or(Error::StackOverflow)?;
                        child.generation = generation;
                        available -= child.registers.len();
                        stack.push(child);
                    }
                }
            }
        }
    }
}

// Returning Some means no handler claimed this exception. Always search the
// call instruction itself, since its return address may be outside the range.
fn unwind<B>(
    stack: &mut Vec<Activation<'_, B>>,
    available: &mut usize,
    mut site: usize,
    value: RuntimeValue,
) -> Result<Option<RuntimeValue>, Error> {
    while let Some(frame) = stack.last_mut() {
        if let Some(handler) = frame
            .block
            .handlers
            .iter()
            .find(|h| h.range.contains(&site))
        {
            frame.pc = handler.target;
            // A throw bypasses loop exits. Drop abandoned key snapshots and
            // other temporary roots before entering the catch block. The
            // thrown value itself is held independently in this function.
            frame.registers[handler.temporaries.clone()].fill(Word::UNDEFINED.into());
            frame.frame().0.write(handler.binding, value)?;
            return Ok(None);
        }
        *available += frame.registers.len();
        stack.pop();
        if let Some(caller) = stack.last() {
            site = caller.call_site;
        }
    }
    Ok(Some(value))
}
