// SPDX-License-Identifier: BSD-3-Clause
//! Reuse checked Int32 arithmetic only inside a straight-line region.
//! Keys describe immutable SSA values, never scratch offsets. The first
//! check keeps its original retry point and dominates every reuse.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Operand {
    Value(u32),
    Literal(i32),
}
pub(super) struct Checks {
    pub(super) source: Vec<Option<ValueId>>,
    pub(super) count: usize,
}

impl Checks {
    pub(super) fn analyze(plan: &Checked, fixed: &[bool], proofs: &induction::Proofs) -> Self {
        let p = plan.program().procedure();
        let mut source = vec![None; p.len()];
        let mut count = 0;
        if plan.inline_moves {
            let mut original = vec![None; p.len()];
            for block in p.blocks() {
                let mut available: BTreeMap<_, ValueId> = BTreeMap::new();
                for &id in p.block_values(block) {
                    let i = id.index() as usize;
                    if plan.charges(id).iter().any(|step| !step.consumes) {
                        available.clear();
                    }
                    let v = p.value(id);
                    if fixed[i] || proofs.updates[i].is_some() {
                        continue;
                    }
                    let input = |n| {
                        let child = v.child(n);
                        original[child.index() as usize].unwrap_or(child)
                    };
                    let key = |child: ValueId| {
                        p.value(child)
                            .as_const32()
                            .map_or(Operand::Value(child.index()), Operand::Literal)
                    };
                    let op = match v.opcode() {
                        O::Identity => {
                            original[i] = Some(input(0));
                            continue;
                        }
                        O::CheckAdd => 0,
                        O::CheckSub => 1,
                        O::CheckMul => 2,
                        _ => continue,
                    };
                    let (x, y) = (input(0), input(1));
                    let (a, b) = (key(x), key(y));
                    // Negative-zero guards for multiplication or negation
                    // are separate B3 operations. They remain in place.
                    let alias = match (op, a, b) {
                        (0 | 1, _, Operand::Literal(0)) | (2, _, Operand::Literal(1)) => Some(x),
                        (0, Operand::Literal(0), _) | (2, Operand::Literal(1), _) => Some(y),
                        _ => {
                            let first = *available.entry((op, a, b)).or_insert(id);
                            (first != id).then_some(first)
                        }
                    };
                    if let Some(src) = alias {
                        source[i] = Some(src);
                        original[i] = Some(src);
                        count += 1;
                    }
                }
            }
        }
        Self { source, count }
    }
}
