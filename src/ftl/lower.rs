// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use crate::dfg::{BitOp, LooseEqKind, RelOp, StrictEqKind};
use b3::{Opcode as O, Origin, Reg};

pub(super) fn emit(source: Source, stop: &AtomicBool) -> Result<Lowered, Error> {
    let mut procedure = Procedure::new();
    let blocks: Vec<_> = source
        .blocks
        .iter()
        .map(|_| procedure.append_block())
        .collect();
    let mut owners = Vec::new();
    let mut results = Vec::new();
    let mut sites = Vec::new();
    let mut maps = HashMap::new();
    for (index, body) in source.blocks.iter().enumerate() {
        let block = blocks[index];
        let mut locals: Vec<_> = body
            .head
            .iter()
            .map(|slot| slot.and_then(|i| results.get(i).copied()))
            .collect();
        for i in body.nodes.clone() {
            poll(stop)?;
            let node = &source.nodes[i];
            let o = Origin::bytecode(node.origin.offset as u32);
            let mut record = |value, reason| {
                sites.push(Site {
                    node: i,
                    origin: node.origin,
                    value,
                    reason,
                })
            };
            let p = &mut procedure;
            let input = |n: usize| results[node.children[n]];
            let value = match node.kind {
                K::GetArgument => {
                    let Some(Vr::Argument(slot)) = node.def else {
                        return Err(Error::InvalidNode(i));
                    };
                    let arg =
                        p.add_argument_reg(o, Reg::gpr((slot - FIRST) as u8).ok_or(Error::Limit)?);
                    if source.reps[i] == Rep::Double {
                        p.add_bitwise_cast(o, arg)?
                    } else {
                        p.add_trunc(o, arg)?
                    }
                }
                K::Constant => match source.literals[i].ok_or(Error::InvalidNode(i))? {
                    Scalar::Double(bits) => p.add_const_double(o, f64::from_bits(bits)),
                    other => p.add_const32(o, other.bits() as i32),
                },
                K::GetLocal if source.phis.contains_key(&i) => {
                    let arg = p.add_argument_reg(o, source.phis[&i]);
                    if source.reps[i] == Rep::Double {
                        p.add_bitwise_cast(o, arg)?
                    } else {
                        p.add_trunc(o, arg)?
                    }
                }
                K::GetLocal => p.add_identity(o, input(0))?,
                K::Return => match body.flow {
                    Flow::Return => p.add_return(o, Some(input(0)))?,
                    Flow::Jump(target) => {
                        p.set_jump(block, blocks[target])?;
                        p.add_jump(o)
                    }
                    Flow::Branch { yes, no } => {
                        p.set_branch(block, blocks[yes], blocks[no])?;
                        let mut condition = input(0);
                        if source.reps[node.children[0]] == Rep::Double {
                            let zero = p.add_const_double(o, 0.);
                            let falsy = p.add_equal_or_unordered(o, condition, zero)?;
                            let no = p.add_const32(o, 0);
                            condition = p.add_compare(O::Equal, o, falsy, no)?;
                        }
                        p.add_branch(o, condition)?
                    }
                },
                K::LogicalNot if source.reps[node.children[0]] == Rep::Double => {
                    let zero = p.add_const_double(o, 0.);
                    p.add_equal_or_unordered(o, input(0), zero)?
                }
                K::LogicalNot => {
                    let zero = p.add_const32(o, 0);
                    p.add_compare(O::Equal, o, input(0), zero)?
                }
                K::ValueBitNot => {
                    let mask = p.add_const32(o, -1);
                    p.add_bitwise(O::BitXor, o, input(0), mask)?
                }
                K::ValueBitwise(op) => p.add_bitwise(
                    match op {
                        BitOp::And => O::BitAnd,
                        BitOp::Or => O::BitOr,
                        BitOp::Xor => O::BitXor,
                    },
                    o,
                    input(0),
                    input(1),
                )?,
                K::UInt32ToNumber => {
                    let zero = p.add_const32(o, 0);
                    let negative = p.add_compare(O::LessThan, o, input(0), zero)?;
                    record(p.add_check(o, negative)?, Reason::Overflow);
                    p.add_identity(o, input(0))?
                }
                K::ValueShift(op) => p.add_shift(
                    match op {
                        ShiftOp::LShift => O::Shl,
                        ShiftOp::RShift => O::SShr,
                        ShiftOp::URShift => O::ZShr,
                    },
                    o,
                    input(0),
                    input(1),
                )?,
                K::StrictEq(_) | K::LooseEqual(_) | K::Relational(_) => {
                    let op =
                        match node.kind {
                            K::StrictEq(StrictEqKind::StrictEq)
                            | K::LooseEqual(LooseEqKind::Eq) => O::Equal,
                            K::StrictEq(StrictEqKind::NStrictEq)
                            | K::LooseEqual(LooseEqKind::Neq) => O::NotEqual,
                            K::Relational(RelOp::Less) => O::LessThan,
                            K::Relational(RelOp::LessEq) => O::LessEqual,
                            K::Relational(RelOp::Greater) => O::GreaterThan,
                            _ => O::GreaterEqual,
                        };
                    p.add_compare(op, o, input(0), input(1))?
                }
                K::ValueAdd | K::ValueSub | K::ValueMul | K::ValueNegate => {
                    let (op, x, y) = match node.kind {
                        K::ValueNegate => (O::CheckSub, p.add_const32(o, 0), input(0)),
                        K::ValueSub => (O::CheckSub, input(0), input(1)),
                        K::ValueAdd => (O::CheckAdd, input(0), input(1)),
                        _ => (O::CheckMul, input(0), input(1)),
                    };
                    let result = p.add_checked(op, o, x, y)?;
                    record(result, Reason::Overflow);
                    if matches!(node.kind, K::ValueMul | K::ValueNegate) {
                        let zero = p.add_const32(o, 0);
                        let mut bad = p.add_compare(O::Equal, o, result, zero)?;
                        if node.kind == K::ValueMul {
                            let signs = p.add_bitwise(O::BitOr, o, x, y)?;
                            let negative = p.add_compare(O::LessThan, o, signs, zero)?;
                            bad = p.add_bitwise(O::BitAnd, o, bad, negative)?;
                        }
                        record(p.add_check(o, bad)?, Reason::NegativeZero);
                    }
                    result
                }
                K::ValueDiv | K::ValueMod => {
                    let (x, y) = (input(0), input(1));
                    let zero = p.add_const32(o, 0);
                    let no_divisor = p.add_compare(O::Equal, o, y, zero)?;
                    record(p.add_check(o, no_divisor)?, Reason::DivisionByZero);
                    let remainder = p.add_chill_mod(o, x, y)?;
                    let (result, sign) = if node.kind == K::ValueDiv {
                        let min = p.add_const32(o, i32::MIN);
                        let minus_one = p.add_const32(o, -1);
                        let left = p.add_compare(O::Equal, o, x, min)?;
                        let right = p.add_compare(O::Equal, o, y, minus_one)?;
                        let overflow = p.add_bitwise(O::BitAnd, o, left, right)?;
                        record(p.add_check(o, overflow)?, Reason::Overflow);
                        record(p.add_check(o, remainder)?, Reason::Inexact);
                        (p.add_chill_div(o, x, y)?, y)
                    } else {
                        (remainder, x)
                    };
                    let is_zero = p.add_compare(O::Equal, o, result, zero)?;
                    let negative = p.add_compare(O::LessThan, o, sign, zero)?;
                    let bad = p.add_bitwise(O::BitAnd, o, is_zero, negative)?;
                    record(p.add_check(o, bad)?, Reason::NegativeZero);
                    result
                }
                _ => return Err(Error::Unsupported(i, node.kind)),
            };
            for index in owners.len()..p.len() {
                p.append_to_block(block, p.value_id(index as u32))?;
                owners.push(i);
            }
            if sites.last().is_some_and(|site| site.node == i) {
                maps.insert(i, locals.clone());
            }
            if let Some(Vr::Local(slot)) = node.def {
                locals[slot as usize] = Some(value);
            }
            results.push(value);
        }
        procedure.validate_block(block)?;
    }
    let mut edges: HashMap<_, Vec<Upsilon>> = HashMap::new();
    for edge in &source.incoming {
        poll(stop)?;
        let from = blocks[edge.from];
        let to = blocks[edge.to];
        edges.entry((from, to)).or_default().push(Upsilon {
            from,
            to,
            source: results[edge.value],
            phi: results[edge.phi],
            register: source.phis[&edge.phi],
            rep: source.reps[edge.phi],
        });
    }
    Ok(Lowered {
        source,
        procedure,
        owners,
        sites,
        edges,
        maps,
        results,
    })
}
