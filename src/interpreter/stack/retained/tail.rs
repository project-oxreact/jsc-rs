// SPDX-License-Identifier: BSD-3-Clause
//! Recognize an ordinary tail call of a global, forwarding only arguments.
//! Resolve the binding again on every invocation. Never invoke a getter,
//! proxy or typed host as part of checking the specialization.
use super::*;
use crate::bytecode::{FIRST_CONSTANT_REGISTER, Value};
use crate::property::PropertyKey;

pub(in crate::interpreter::stack) struct Tail {
    pub call: HostCall,
    pub pc: usize,
    pub site: usize,
    pub dst: i32,
}

pub(super) struct Plan {
    key: PropertyKey,
    lexical: bool,
    prefix: usize,
    pc: usize,
    site: usize,
    dst: i32,
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Undefined,
    Other,
    Parameter(usize),
    Name(usize),
    Binding,
    Answer,
}

impl Plan {
    pub(super) fn compile<B: ScriptHost>(block: &Block<B>) -> Option<Self> {
        if !block.handlers.is_empty()
            || !block.captured.is_empty()
            || !block.eval_sites.is_empty()
            || block.global_eval.is_some()
            || block.module_plan.is_some()
            || block.calls.len() != 2
            || block.parameters > 3
            || block.locals > 32
            || block.code.bytes.len() > super::MAX_BYTES
        {
            return None;
        }
        let mut slots = [Source::Undefined; 32];
        let mut global = None;
        let mut tail = None;
        for (n, op) in crate::bytecode::instructions(&block.code.bytes).enumerate() {
            let op = op.ok()?;
            let mut operands = op.operands();
            let mut reg = || {
                if let Value::Register(r) = operands.next()?.value {
                    Some(r)
                } else {
                    None
                }
            };
            let local = |r: i32| (((!r) as usize) < block.locals).then_some((!r) as usize);
            match op.opcode().name {
                "op_enter" if n == 0 => {}
                "op_ret" if slots[local(reg()?)?] == Source::Answer => return tail,
                "op_mov" if tail.is_none() => {
                    let dst = local(reg()?)?;
                    let r = reg()?;
                    slots[dst] = match r {
                        ..0 => slots[local(r)?],
                        FIRST_CONSTANT_REGISTER.. => {
                            let i = (r - FIRST_CONSTANT_REGISTER) as usize;
                            match block.constants.get(i)? {
                                RuntimeValue::String(_) => Source::Name(i),
                                RuntimeValue::Scalar(w) if *w == Word::UNDEFINED => {
                                    Source::Undefined
                                }
                                _ => Source::Other,
                            }
                        }
                        _ if r as usize >= FIRST_ARGUMENT => {
                            Source::Parameter(r as usize - FIRST_ARGUMENT)
                        }
                        _ => Source::Other,
                    }
                }
                "op_call" if tail.is_none() => {
                    let dst = reg()?;
                    let function = reg()?;
                    let count = (operands.next()?.raw as usize).checked_sub(1)?;
                    let end = (operands.next()?.raw as usize).checked_sub(FIRST_ARGUMENT)?;
                    if end >= block.locals || count > end || slots[end] != Source::Undefined {
                        return None;
                    }
                    let &(callee, target) = block.calls.get(&op.offset())?;
                    if callee != function {
                        return None;
                    }
                    match target {
                        Callee::Host(host) if global.is_none() && count == 1 => {
                            let (lexical, false) = host.read_global()? else {
                                return None;
                            };
                            let Source::Name(i) = slots[end - 1] else {
                                return None;
                            };
                            let RuntimeValue::String(name) = block.constants.get(i)? else {
                                return None;
                            };
                            global = Some((PropertyKey::String(name.to_vec()), lexical));
                            slots[local(dst)?] = Source::Binding;
                        }
                        Callee::Register(r)
                            if r == function
                                && slots[local(r)?] == Source::Binding
                                && count == block.parameters =>
                        {
                            if !(0..count).all(|i| slots[end - i - 1] == Source::Parameter(i)) {
                                return None;
                            }
                            let (key, lexical) = global.take()?;
                            tail = Some(Self {
                                key,
                                lexical,
                                prefix: n + 1,
                                pc: op.next_offset(),
                                site: op.offset(),
                                dst,
                            });
                            slots[local(dst)?] = Source::Answer;
                        }
                        _ => return None,
                    }
                }
                _ => return None,
            }
        }
        None
    }
    pub(super) fn enter(
        &self,
        realm: &Rc<Realm>,
        args: &[RuntimeValue],
        budget: &mut usize,
    ) -> Option<Tail> {
        let remaining = budget.checked_sub(3 + 2 * args.len() + self.prefix)?;
        if remaining < 2 || !args.iter().all(|v| v.as_scalar().is_some()) {
            return None;
        }
        let (id, function) = realm.plain_global_host(&self.key, self.lexical)?;
        *budget = remaining;
        Some(Tail {
            call: HostCall {
                id,
                function,
                receiver: Word::UNDEFINED.into(),
                args: args.to_vec(),
                construct: false,
            },
            pc: self.pc,
            site: self.site,
            dst: self.dst,
        })
    }
}
