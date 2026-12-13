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
    pub arguments: Vec<Scalar>,
    /// None denotes an unavailable/dead local.
    pub locals: Vec<Option<Scalar>>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Cancelled,
    Arguments,
    ArgumentType(usize),
    Budget,
    InvalidCode,
}
impl Rep {
    pub(super) fn decode(self, x: u64) -> Result<Scalar, Fault> {
        match self {
            Rep::Int32 => Ok(Scalar::Int32(x as i32)),
            Rep::Double => Ok(Scalar::double(f64::from_bits(x))),
            Rep::Boolean if matches!(x, 0 | 1) => Ok(Scalar::Boolean(x != 0)),
            _ => Err(Fault::InvalidCode),
        }
    }
}
fn high(kind: K, x: i32, y: i32) -> Result<i32, Reason> {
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
        K::UInt32ToNumber => {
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
fn integer_op(s: &Source, n: &Node, values: &[u64]) -> Result<i32, Reason> {
    let mut inputs = [0; 2];
    for (input, &child) in inputs.iter_mut().zip(&n.children) {
        *input = if s.reps[child] == Rep::Double {
            crate::values::try_convert_to_strict_int32(f64::from_bits(values[child]))
                .ok_or(Reason::Inexact)?
        } else {
            values[child] as i32
        };
    }
    high(n.kind, inputs[0], inputs[1])
}

fn number_op(kind: K, x: f64, y: f64) -> Result<u64, Fault> {
    Ok(match kind {
        K::ValueAdd => (x + y).to_bits(),
        K::ValueSub => (x - y).to_bits(),
        K::ValueMul => (x * y).to_bits(),
        K::ValueDiv => (x / y).to_bits(),
        K::ValueMod => (x % y).to_bits(),
        K::ValueNegate => (-x).to_bits(),
        K::StrictEq(StrictEqKind::StrictEq) | K::LooseEqual(LooseEqKind::Eq) => u64::from(x == y),
        K::StrictEq(StrictEqKind::NStrictEq) | K::LooseEqual(LooseEqKind::Neq) => u64::from(x != y),
        K::Relational(RelOp::Less) => u64::from(x < y),
        K::Relational(RelOp::LessEq) => u64::from(x <= y),
        K::Relational(RelOp::Greater) => u64::from(x > y),
        K::Relational(RelOp::GreaterEq) => u64::from(x >= y),
        _ => return Err(Fault::InvalidCode),
    })
}
fn low(
    p: &Procedure,
    value: &b3::Value,
    values: &[u64],
    args: &[u64],
) -> Result<Option<u64>, Fault> {
    let raw = |i| values[value.child(i).index() as usize];
    let child = |i| raw(i) as i32;
    if value.opcode() == O::IToD {
        return Ok(Some(f64::from(child(0)).to_bits()));
    }
    if value
        .children()
        .first()
        .is_some_and(|&id| p.value(id).ty() == b3::Type::Double)
    {
        let x = f64::from_bits(raw(0));
        let y = || f64::from_bits(raw(1));
        return Ok(Some(match value.opcode() {
            O::Identity | O::BitwiseCast => raw(0),
            O::Neg => (-x).to_bits(),
            O::Add => (x + y()).to_bits(),
            O::Sub => (x - y()).to_bits(),
            O::Mul => (x * y()).to_bits(),
            O::Div => (x / y()).to_bits(),
            O::Mod => b3::ConstDouble::new(x)
                .rem(Some(b3::ConstDouble::new(y())))
                .ok_or(Fault::InvalidCode)?
                .value()
                .to_bits(),
            O::FMin => b3::ConstDouble::new(x)
                .f_min(Some(b3::ConstDouble::new(y())))
                .ok_or(Fault::InvalidCode)?
                .value()
                .to_bits(),
            O::EqualOrUnordered => u64::from(x == y() || x.is_nan() || y().is_nan()),
            _ => return Err(Fault::InvalidCode),
        }));
    }
    let binary = |op: fn(Const32, Option<Const32>) -> Option<Const32>| {
        op(Const32::new(child(0)), Some(Const32::new(child(1)))).map(Const32::value)
    };
    let compare = |op: fn(Const32, Option<Const32>) -> Option<bool>| {
        op(Const32::new(child(0)), Some(Const32::new(child(1)))).map(i32::from)
    };
    Ok(match value.opcode() {
        O::Const32 => value.as_const32(),
        O::ConstDouble => return Ok(value.as_const_double().map(f64::to_bits)),
        O::ArgumentReg => {
            return Ok(Some(
                args[value.as_argument_reg().ok_or(Fault::InvalidCode)?.index() as usize],
            ));
        }
        O::Identity | O::BitwiseCast => return Ok(Some(raw(0))),
        O::Trunc => Some(child(0)),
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
        O::NotEqual if p.value(value.child(0)).ty() == b3::Type::Int64 => {
            Some(i32::from(raw(0) != raw(1)))
        }
        O::NotEqual => compare(Const32::not_equal),
        O::LessThan => compare(Const32::less_than),
        O::GreaterThan => compare(Const32::greater_than),
        O::LessEqual => compare(Const32::less_equal),
        O::GreaterEqual => compare(Const32::greater_equal),
        _ => return Err(Fault::InvalidCode),
    }
    .map(|x| x as u32 as u64))
}
impl Lowered {
    /// Definition of each local immediately before an exiting DFG node.
    pub fn stack_map(&self, node: usize) -> Option<&[Option<ValueId>]> {
        self.maps.get(&node).map(Vec::as_slice)
    }
    /// Evaluate the source nodes, updating bytecode registers only after a
    /// successful operation. Fuel counts DFG nodes.
    pub fn eval_dfg(&self, args: &[i32], fuel: usize) -> Result<Outcome, Fault> {
        self.eval_dfg_with(args, &mut Budget::new(fuel, &ACTIVE))
    }
    pub fn eval_dfg_with(&self, args: &[i32], budget: &mut Budget<'_>) -> Result<Outcome, Fault> {
        self.eval_dfg_scalars(&self.legacy_args(args)?, budget)
    }
    pub fn eval_dfg_scalars(
        &self,
        args: &[Scalar],
        budget: &mut Budget<'_>,
    ) -> Result<Outcome, Fault> {
        let s = &self.source;
        self.check_args(args)?;
        let mut values = vec![0; s.nodes.len()];
        let mut locals: Vec<Option<Scalar>> = vec![None; s.locals];
        let mut block = 0;
        loop {
            let body: &Block = &s.blocks[block];
            for (slot, def) in locals.iter_mut().zip(&body.head) {
                if def.is_none() {
                    *slot = None;
                }
            }
            for i in body.nodes.clone() {
                let n = &s.nodes[i];
                budget.step()?;
                let x = n.children.first().map_or(0, |&id| values[id]);
                let truthy = || match s.reps[n.children[0]] {
                    Rep::Double => f64::from_bits(x) != 0. && !f64::from_bits(x).is_nan(),
                    _ => x != 0,
                };
                let value = match (n.kind, n.def) {
                    (K::LogicalNot, _) => u64::from(!truthy()),
                    (K::GetArgument, Some(Vr::Argument(slot))) => {
                        args[(slot - FIRST) as usize].bits()
                    }
                    (K::Constant, _) => s.literals[i].ok_or(Fault::InvalidCode)?.bits(),
                    (K::GetLocal, Some(Vr::Local(r))) if n.children.is_empty() => {
                        let slot = locals[r as usize].ok_or(Fault::InvalidCode)?;
                        match (s.reps[i], slot) {
                            (Rep::Double, Scalar::Int32(x)) => f64::from(x).to_bits(),
                            (rep, v) if rep == v.rep() => v.bits(),
                            _ => return Err(Fault::InvalidCode),
                        }
                    }
                    (K::Return, _) => {
                        block = match body.flow {
                            Flow::Return => {
                                return Ok(Outcome::Return(s.reps[n.children[0]].decode(x)?));
                            }
                            Flow::Jump(to) => to,
                            Flow::Branch { yes, no } => {
                                if truthy() {
                                    yes
                                } else {
                                    no
                                }
                            }
                        };
                        break;
                    }
                    (K::GetLocal, _) => x,
                    _ if !matches!(
                        n.kind,
                        K::ValueBitNot | K::ValueBitwise(_) | K::ValueShift(_)
                    ) && (s.reps[i] == Rep::Double
                        || n.children.iter().any(|&id| s.reps[id] == Rep::Double)) =>
                    {
                        let mut operands = [0.; 2];
                        for (slot, &id) in operands.iter_mut().zip(&n.children) {
                            *slot = match s.reps[id] {
                                Rep::Int32 => f64::from(values[id] as i32),
                                Rep::Double => f64::from_bits(values[id]),
                                _ => return Err(Fault::InvalidCode),
                            }
                        }
                        number_op(n.kind, operands[0], operands[1])?
                    }
                    _ => match integer_op(s, n, &values) {
                        Ok(value) => value as u32 as u64,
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
        }
    }
    fn read_scalar(&self, id: ValueId, values: &[u64]) -> Result<Scalar, Fault> {
        let index = id.index() as usize;
        self.source.reps[self.owners[index]].decode(values[index])
    }
    pub(super) fn exit(
        &self,
        id: ValueId,
        args: &[Scalar],
        values: &[u64],
    ) -> Result<Execution, Fault> {
        let index = self
            .sites
            .binary_search_by_key(&id, |s| s.value)
            .map_err(|_| Fault::InvalidCode)?;
        self.snapshot(self.sites[index], args.to_vec(), |id| {
            values[id.index() as usize]
        })
        .map(Execution::Exit)
    }
    pub(super) fn snapshot(
        &self,
        site: Site,
        arguments: Vec<Scalar>,
        read: impl Fn(ValueId) -> u64,
    ) -> Result<Snapshot, Fault> {
        let saved = self.maps[&site.node]
            .iter()
            .map(|slot| {
                slot.map(|v| {
                    self.source.reps[self.owners[v.index() as usize]]
                        .decode(read(v))
                        .map(|s| (v, s))
                })
                .transpose()
            })
            .collect::<Result<_, _>>()?;
        Ok(Snapshot {
            site,
            arguments,
            saved,
        })
    }
    /// Evaluate the emitted procedure, recovering the bytecode frame on a guard failure.
    pub fn eval_b3(&self, args: &[i32], fuel: usize) -> Result<Outcome, Fault> {
        Ok(match self.capture_b3(args, fuel)? {
            Execution::Return(value) => Outcome::Return(value),
            Execution::Exit(snapshot) => {
                let Site {
                    node,
                    origin,
                    reason,
                    ..
                } = snapshot.site();
                Outcome::Exit {
                    node,
                    origin,
                    reason,
                    frame: snapshot.frame(),
                }
            }
        })
    }
    /// Retain just the exit arguments and saved definitions. Fuel counts
    /// B3 instructions, guards and parallel edge assignments.
    pub fn capture_b3(&self, args: &[i32], fuel: usize) -> Result<Execution, Fault> {
        self.capture_b3_with(args, &mut Budget::new(fuel, &ACTIVE))
    }
    pub fn capture_b3_with(
        &self,
        args: &[i32],
        budget: &mut Budget<'_>,
    ) -> Result<Execution, Fault> {
        self.capture_b3_scalars(&self.legacy_args(args)?, budget)
    }
    pub fn capture_b3_scalars(
        &self,
        args: &[Scalar],
        budget: &mut Budget<'_>,
    ) -> Result<Execution, Fault> {
        self.check_args(args)?;
        let p = &self.procedure;
        let mut values = vec![0; p.len()];
        let mut block = p.block_id(0);
        let mut regs = [0; b3::GPR_COUNT as usize];
        for (reg, arg) in regs.iter_mut().zip(args) {
            *reg = arg.bits();
        }
        loop {
            for &id in p.block_values(block) {
                budget.step()?;
                let v = p.value(id);
                match v.opcode() {
                    O::Return => {
                        return Ok(Execution::Return(self.read_scalar(v.child(0), &values)?));
                    }
                    O::Jump | O::Branch => {
                        let next = usize::from(
                            v.opcode() == O::Branch && values[v.child(0).index() as usize] == 0,
                        );
                        let to = p.successors_of(block).ok_or(Fault::InvalidCode)?[next];
                        for edge in self.transfers(block, to) {
                            budget.step()?;
                            regs[edge.register.index() as usize] =
                                values[edge.source.index() as usize];
                        }
                        block = to;
                        break;
                    }
                    _ => {}
                }
                let Some(result) = low(p, v, &values, &regs)? else {
                    return self.exit(id, args, &values);
                };
                values[id.index() as usize] = result;
            }
        }
    }
}
