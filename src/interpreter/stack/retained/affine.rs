// SPDX-License-Identifier: BSD-3-Clause
//! Bounded abstract execution of straight-line integer expressions and loops
//! with statically known control flow. Stores only reach fresh, non-escaping
//! literals. A missing own key, unknown operand or possible call ends analysis.
use super::{Block, RuntimeValue};
use crate::bytecode::{FIRST_CONSTANT_REGISTER, Value, decode_at};
use crate::values::ValueBits;

const ARGS: usize = 3;
#[derive(Clone, Copy)]
struct Linear {
    offset: i32,
    terms: [i32; ARGS],
}

impl Linear {
    fn constant(offset: i32) -> Self {
        Self {
            offset,
            terms: [0; ARGS],
        }
    }
    fn literal(self) -> Option<i32> {
        (self.terms == [0; ARGS]).then_some(self.offset)
    }
    // Prove *every* intermediate fits an int32 for every admitted input.
    // Multiplication by a positive constant cannot produce negative zero.
    fn combine(mut self, other: Self, scale: i32) -> Option<Self> {
        self.offset = self.offset.checked_add(other.offset.checked_mul(scale)?)?;
        let mut bound = i64::from(self.offset).abs();
        for (a, b) in self.terms.iter_mut().zip(other.terms) {
            *a = a.checked_add(b.checked_mul(scale)?)?;
            bound += i64::from(*a).abs() * 32768;
        }
        (bound <= i64::from(i32::MAX)).then_some(self)
    }
}

pub(super) struct Plan {
    result: Linear,
    arity: usize,
    body: usize,
}

impl Plan {
    pub(super) fn execute(
        &self,
        args: &[RuntimeValue],
        budget: &mut usize,
    ) -> Option<RuntimeValue> {
        if args.len() != self.arity {
            return None;
        }
        let mut n = self.result.offset;
        for (arg, c) in args.iter().zip(self.result.terms) {
            let x = i16::try_from(arg.as_scalar()?.as_i32()?).ok()?;
            n += i32::from(x) * c;
        }
        // The forwarding frame charges entry, argument moves, and return.
        *budget = budget.checked_sub(self.body + 4 + 2 * args.len())?;
        Some(ValueBits::from_i32(n).into())
    }
}

#[derive(Clone, Copy)]
enum Item {
    Unknown,
    Name(usize),
    Number(Linear),
    Flag(bool),
    Object(usize),
}
impl Item {
    fn number(self) -> Option<Linear> {
        if let Self::Number(v) = self {
            Some(v)
        } else {
            None
        }
    }
    fn integer(self) -> Option<i32> {
        self.number()?.literal()
    }
}

struct Literal {
    length: Option<i32>,
    fields: Vec<(i32, Linear)>,
}
impl Literal {
    // Never mix string and integer keys. Ordinary objects use interned
    // string names, arrays use in-bounds indices exclusively.
    fn key(&self, key: Item) -> Option<i32> {
        match (self.length, key) {
            (None, Item::Name(n)) => i32::try_from(n).ok(),
            (Some(len), key) => {
                let n = key.integer()?;
                (0..len).contains(&n).then_some(n)
            }
            _ => None,
        }
    }
}

pub(super) fn compile<B>(block: &Block<B>) -> Option<Plan> {
    if block.parameters > ARGS
        || block.locals > 256
        || block.constants.len() > 256
        || !block.handlers.is_empty()
        || !block.eval_sites.is_empty()
        || !block.captured.is_empty()
        || block.global_eval.is_some()
        || block.module_plan.is_some()
        || block.code.bytes.len() > super::MAX_BYTES
    {
        return None;
    }
    let mut slots = vec![Item::Unknown; block.locals];
    let mut objects = Vec::<Literal>::new();
    let mut pc = 0;
    let mut body = 0;
    for _ in 0..8192 {
        let op = decode_at(&block.code.bytes, pc).ok()?;
        let name = op.opcode().name;
        // The interpreter refunds the loop hint immediately.
        body += usize::from(name != "op_loop_hint");
        pc = op.next_offset();
        let mut operands = op.operands();
        let mut reg = || {
            if let Value::Register(r) = operands.next()?.value {
                Some(r)
            } else {
                None
            }
        };
        let read = |r: i32| -> Option<Item> {
            if r < 0 {
                return slots.get((!r) as usize).copied();
            }
            if r >= FIRST_CONSTANT_REGISTER {
                let index = (r - FIRST_CONSTANT_REGISTER) as usize;
                let v = block.constants.get(index)?;
                return Some(match v {
                    RuntimeValue::String(s)
                        if s.len() <= 128 && !s.iter().copied().eq("__proto__".encode_utf16()) =>
                    {
                        Item::Name(
                            block.constants[..index]
                                .iter()
                                .position(|c| matches!(c,RuntimeValue::String(t) if t==s))
                                .unwrap_or(index),
                        )
                    }
                    _ => v
                        .as_scalar()
                        .and_then(|v| v.as_i32())
                        .map_or(Item::Unknown, |v| Item::Number(Linear::constant(v))),
                });
            }
            let Some(i) = (r as usize)
                .checked_sub(super::FIRST_ARGUMENT)
                .filter(|i| *i < block.parameters)
            else {
                return Some(Item::Unknown);
            };
            let mut n = Linear::constant(0);
            n.terms[i] = 1;
            Some(Item::Number(n))
        };
        let target = || {
            op.branch_target(|at| block.code.out_of_line.get(&at).copied())
                .ok()
                .flatten()
        };
        match name {
            "op_enter" | "op_loop_hint" => continue,
            "op_jmp" => {
                pc = target()?;
                continue;
            }
            "op_jless" | "op_jnless" | "op_jlesseq" | "op_jnlesseq" | "op_jgreater"
            | "op_jngreater" | "op_jgreatereq" | "op_jngreatereq" => {
                // Fused comparisons are one instruction. Only known integer
                // operands let us prove the branch independently of the call.
                let lhs = read(reg()?)?.integer()?;
                let rhs = read(reg()?)?.integer()?;
                let taken = match name {
                    "op_jless" | "op_jngreatereq" => lhs < rhs,
                    "op_jlesseq" | "op_jngreater" => lhs <= rhs,
                    "op_jgreater" | "op_jnlesseq" => lhs > rhs,
                    "op_jgreatereq" | "op_jnless" => lhs >= rhs,
                    _ => return None,
                };
                if taken {
                    pc = target()?;
                }
                continue;
            }
            "op_jfalse" | "op_jtrue" => {
                let Item::Flag(v) = read(reg()?)? else {
                    return None;
                };
                if v == (name == "op_jtrue") {
                    pc = target()?
                }
                continue;
            }
            "op_ret" => {
                return Some(Plan {
                    result: read(reg()?)?.number()?,
                    arity: block.parameters,
                    body,
                });
            }
            "op_put_by_val_direct" | "op_put_by_val" => {
                let Item::Object(i) = read(reg()?)? else {
                    return None;
                };
                let obj = objects.get_mut(i)?;
                let key = obj.key(read(reg()?)?)?;
                let val = read(reg()?)?.number()?;
                if let Some((_, prev)) = obj.fields.iter_mut().find(|(k, _)| *k == key) {
                    *prev = val
                } else if name == "op_put_by_val_direct" && obj.fields.len() < 32 {
                    obj.fields.push((key, val))
                } else {
                    return None;
                }
                continue;
            }
            _ => {}
        }
        let dst = reg()?;
        if dst >= 0 {
            return None;
        }
        let result = match name {
            "op_mov" => read(reg()?)?,
            "op_create_lexical_environment" => Item::Unknown,
            "op_new_object" | "op_new_array_with_size" => {
                if objects.len() >= 8 {
                    return None;
                }
                let length = if name == "op_new_object" {
                    None
                } else {
                    let n = read(reg()?)?.integer()?;
                    if !(0..=32).contains(&n) {
                        return None;
                    }
                    Some(n)
                };
                objects.push(Literal {
                    length,
                    fields: Vec::new(),
                });
                Item::Object(objects.len() - 1)
            }
            "op_get_by_val" => {
                let Item::Object(i) = read(reg()?)? else {
                    return None;
                };
                let obj = objects.get(i)?;
                let key = obj.key(read(reg()?)?)?;
                Item::Number(obj.fields.iter().find(|(k, _)| *k == key)?.1)
            }
            "op_is_object" => match read(reg()?)? {
                Item::Number(_) => Item::Flag(false),
                Item::Object(_) => Item::Flag(true),
                _ => return None,
            },
            "op_less" => Item::Flag(read(reg()?)?.integer()? < read(reg()?)?.integer()?),
            "op_to_numeric" => Item::Number(read(reg()?)?.number()?),
            "op_inc" => Item::Number(read(dst)?.number()?.combine(Linear::constant(1), 1)?),
            "op_bitor" => {
                // Every numeric input and intermediate has already been
                // proven a signed int32. A zero mask preserves that value.
                let a = read(reg()?)?.number()?;
                let b = read(reg()?)?.number()?;
                Item::Number(if a.literal() == Some(0) {
                    b
                } else if b.literal() == Some(0) {
                    a
                } else {
                    Linear::constant(a.literal()? | b.literal()?)
                })
            }
            "op_bitand" => Item::Number(Linear::constant(
                read(reg()?)?.integer()? & read(reg()?)?.integer()?,
            )),
            "op_add" | "op_sub" | "op_mul" => {
                let a = read(reg()?)?.number()?;
                let b = read(reg()?)?.number()?;
                Item::Number(if name == "op_mul" {
                    let (scale, n) = if let Some(s) = a.literal() {
                        (s, b)
                    } else {
                        (b.literal()?, a)
                    };
                    if scale <= 0 {
                        return None;
                    }
                    Linear::constant(0).combine(n, scale)?
                } else {
                    a.combine(b, if name == "op_add" { 1 } else { -1 })?
                })
            }
            _ => return None,
        };
        *slots.get_mut((!dst) as usize)? = result;
    }
    None
}
