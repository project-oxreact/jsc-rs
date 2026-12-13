// SPDX-License-Identifier: BSD-3-Clause
//! Independent semantic checks at the two IR boundaries. The high side
//! reads DFG node kinds. The low side sees only B3 opcodes, operands,
//! representation metadata and the side-exit table.
use super::*;
use crate::dfg::{BitOp, LooseEqKind, RelOp, StrictEqKind};
use b3::{Const32, Opcode as O};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Return(Scalar),
    Exit {
        node: usize,
        origin: CodeOrigin,
        reason: Reason,
        frame: Frame,
    },
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub arguments: Vec<i32>,
    /// None denotes an unavailable/dead local.
    pub locals: Vec<Option<Scalar>>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Arguments,
    Budget,
    InvalidCode,
}
impl Rep {
    fn decode(self, x: i32) -> Result<Scalar, Fault> {
        match self {
            Rep::Int32 => Ok(Scalar::Int32(x)),
            Rep::Boolean if matches!(x, 0 | 1) => Ok(Scalar::Boolean(x != 0)),
            _ => Err(Fault::InvalidCode),
        }
    }
}
fn step(left: &mut usize) -> Result<(), Fault> {
    *left = left.checked_sub(1).ok_or(Fault::Budget)?;
    Ok(())
}
fn high(kind: K, x: i32, y: i32, arity: usize) -> Result<i32, Reason> {
    use Reason::*;
    let result = match kind {
        K::GetLocal => x,
        K::ValueAdd => x.checked_add(y).ok_or(Overflow)?,
        K::ValueSub => x.checked_sub(y).ok_or(Overflow)?,
        K::ValueMul => {
            let product = x.checked_mul(y).ok_or(Overflow)?;
            if product == 0 && (x < 0 || y < 0) {
                return Err(NegativeZero);
            }
            product
        }
        K::ValueNegate => {
            if x == 0 {
                return Err(NegativeZero);
            }
            x.checked_neg().ok_or(Overflow)?
        }
        K::ValueDiv => {
            if y == 0 {
                return Err(DivisionByZero);
            }
            if x == 0 && y < 0 {
                return Err(NegativeZero);
            }
            let quotient = x.checked_div(y).ok_or(Overflow)?;
            if x % y != 0 {
                return Err(Inexact);
            }
            quotient
        }
        K::ValueMod => {
            if y == 0 {
                return Err(DivisionByZero);
            }
            let remainder = x.wrapping_rem(y);
            if x < 0 && remainder == 0 {
                return Err(NegativeZero);
            }
            remainder
        }
        K::ValueBitwise(BitOp::And) => x & y,
        K::ValueBitwise(BitOp::Or) => x | y,
        K::ValueBitwise(BitOp::Xor) => x ^ y,
        K::ValueBitNot => !x,
        K::ValueShift(ShiftOp::LShift) => x.wrapping_shl(y as u32),
        K::ValueShift(ShiftOp::RShift) => x.wrapping_shr(y as u32),
        K::ValueShift(ShiftOp::URShift) if arity == 1 => {
            if x < 0 {
                return Err(Overflow);
            }
            x
        }
        K::ValueShift(ShiftOp::URShift) => (x as u32).wrapping_shr(y as u32) as i32,
        K::LogicalNot => i32::from(x == 0),
        K::StrictEq(StrictEqKind::StrictEq) | K::LooseEqual(LooseEqKind::Eq) => i32::from(x == y),
        K::StrictEq(StrictEqKind::NStrictEq) | K::LooseEqual(LooseEqKind::Neq) => i32::from(x != y),
        K::Relational(RelOp::Less) => i32::from(x < y),
        K::Relational(RelOp::LessEq) => i32::from(x <= y),
        K::Relational(RelOp::Greater) => i32::from(x > y),
        K::Relational(RelOp::GreaterEq) => i32::from(x >= y),
        _ => unreachable!("validated numeric operation"),
    };
    Ok(result)
}
fn low(value: &b3::Value, values: &[i32], args: &[i32]) -> Result<Option<i32>, Fault> {
    let child = |i| values[value.child(i).index() as usize];
    let binary = |op: fn(Const32, Option<Const32>) -> Option<Const32>| {
        op(Const32::new(child(0)), Some(Const32::new(child(1)))).map(Const32::value)
    };
    let compare = |op: fn(Const32, Option<Const32>) -> Option<bool>| {
        op(Const32::new(child(0)), Some(Const32::new(child(1)))).map(i32::from)
    };
    Ok(match value.opcode() {
        O::Const32 => value.as_const32(),
        O::ArgumentReg => {
            Some(args[value.as_argument_reg().ok_or(Fault::InvalidCode)?.index() as usize])
        }
        O::Identity | O::Trunc => Some(child(0)),
        O::CheckAdd => binary(Const32::checked_add),
        O::CheckSub => binary(Const32::checked_sub),
        O::CheckMul => binary(Const32::checked_mul),
        O::Check => (child(0) == 0).then_some(0),
        O::Div => Some(b3::chill_div(child(0), child(1))),
        O::Mod => Some(b3::chill_mod(child(0), child(1))),
        O::BitAnd => binary(Const32::bit_and),
        O::BitOr => binary(Const32::bit_or),
        O::BitXor => binary(Const32::bit_xor),
        O::Shl => binary(Const32::shl),
        O::SShr => binary(Const32::s_shr),
        O::ZShr => binary(Const32::z_shr),
        O::Equal => compare(Const32::equal),
        O::NotEqual => compare(Const32::not_equal),
        O::LessThan => compare(Const32::less_than),
        O::GreaterThan => compare(Const32::greater_than),
        O::LessEqual => compare(Const32::less_equal),
        O::GreaterEqual => compare(Const32::greater_equal),
        _ => return Err(Fault::InvalidCode),
    })
}
impl Lowered {
    /// Definition of each local immediately before an exiting DFG node.
    pub fn stack_map(&self, node: usize) -> Option<&[Option<ValueId>]> {
        self.maps.get(&node).map(Vec::as_slice)
    }
    /// Evaluate the source nodes, updating bytecode registers only after a
    /// successful operation. Fuel counts DFG nodes.
    pub fn eval_dfg(&self, args: &[i32], mut fuel: usize) -> Result<Outcome, Fault> {
        let s = &self.source;
        if args.len() != s.parameters {
            return Err(Fault::Arguments);
        }
        let mut values = vec![0; s.nodes.len()];
        let mut locals = vec![None; s.locals];
        for (i, n) in s.nodes.iter().enumerate() {
            step(&mut fuel)?;
            let x = n.children.first().map_or(0, |&id| values[id]);
            let y = n.children.get(1).map_or(0, |&id| values[id]);
            let value = match (n.kind, n.def) {
                (K::GetArgument, Some(Vr::Argument(slot))) => args[(slot - FIRST) as usize],
                (K::Constant, _) => s.literals[i].ok_or(Fault::InvalidCode)?.bits(),
                (K::Return, _) => return Ok(Outcome::Return(s.reps[n.children[0]].decode(x)?)),
                _ => match high(n.kind, x, y, n.children.len()) {
                    Ok(value) => value,
                    Err(reason) => {
                        return Ok(Outcome::Exit {
                            node: i,
                            origin: n.origin,
                            reason,
                            frame: Frame {
                                arguments: args.to_vec(),
                                locals,
                            },
                        });
                    }
                },
            };
            values[i] = value;
            if let Some(Vr::Local(slot)) = n.def {
                locals[slot as usize] = Some(s.reps[i].decode(value)?)
            }
        }
        Err(Fault::InvalidCode)
    }
    fn read_scalar(&self, id: ValueId, values: &[i32]) -> Result<Scalar, Fault> {
        let index = id.index() as usize;
        self.source.reps[self.owners[index]].decode(values[index])
    }
    fn exit(&self, id: ValueId, args: &[i32], values: &[i32]) -> Result<Outcome, Fault> {
        let index = self
            .sites
            .binary_search_by_key(&id, |s| s.value)
            .map_err(|_| Fault::InvalidCode)?;
        let Site {
            node,
            origin,
            reason,
            ..
        } = self.sites[index];
        let locals = self.maps[&node]
            .iter()
            .map(|slot| slot.map(|v| self.read_scalar(v, values)).transpose())
            .collect::<Result<_, _>>()?;
        Ok(Outcome::Exit {
            node,
            origin,
            reason,
            frame: Frame {
                arguments: args.to_vec(),
                locals,
            },
        })
    }
    /// Evaluate the emitted procedure. Fuel counts B3 instructions including
    /// each guard, irrespective of how many DFG operations they represent.
    pub fn eval_b3(&self, args: &[i32], mut fuel: usize) -> Result<Outcome, Fault> {
        if args.len() != self.source.parameters {
            return Err(Fault::Arguments);
        }
        let p = &self.procedure;
        let mut values = vec![0; p.len()];
        for &id in p.block_values(b3::BlockId::new(0)) {
            step(&mut fuel)?;
            let v = p.value(id);
            if v.opcode() == O::Return {
                return Ok(Outcome::Return(self.read_scalar(v.child(0), &values)?));
            }
            let Some(result) = low(v, &values, args)? else {
                return self.exit(id, args, &values);
            };
            values[id.index() as usize] = result;
        }
        Err(Fault::InvalidCode)
    }
}
