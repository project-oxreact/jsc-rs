// SPDX-License-Identifier: BSD-3-Clause
//! Prove i32 updates on a counted loop's taken edge. A single predecessor
//! and a direct latch make the comparison dominate every ordinary update.
//! OSR, which skips that comparison, validates its first update separately.
use super::*;

pub(super) struct Update {
    pub(super) step: i32,
    pc: usize,
    local: usize,
}
/// A speculation on the immutable formal's signed range. Only one
/// header may be reachable via OSR. Validate equivalent imported
/// definitions too since live locals can differ from original arguments.
pub(super) struct Gate {
    pub(super) param: usize,
    pub(super) limit: i32,
    pub(super) upper: bool,
    imports: Vec<usize>,
}
impl Gate {
    fn contains(&self, x: i32) -> bool {
        if self.upper {
            x <= self.limit
        } else {
            x >= self.limit
        }
    }
    pub(super) fn accepts(&self, arg: Option<&RuntimeValue>) -> bool {
        arg.and_then(RuntimeValue::as_scalar)
            .and_then(|v| v.as_i32())
            .is_some_and(|n| self.contains(n))
    }
    fn for_bound(
        plan: &Checked,
        point: &crate::ftl::Safepoint,
        bound: ValueId,
        step: i32,
        gap: i64,
    ) -> Option<Self> {
        let code = plan.program();
        let p = code.procedure();
        let cast = p.value(bound);
        if cast.opcode() != O::Trunc {
            return None;
        }
        let param = p.value(cast.child(0)).as_argument_reg()?.index() as usize;
        if code.signature().get(param) != Some(&Rep::Int32) {
            return None;
        }
        let observed = plan.observed.get(param).copied().flatten()?;
        let mut hints = p
            .blocks()
            .flat_map(|b| p.block_values(b))
            .flat_map(|&v| plan.charges(v))
            .filter(|s| !s.consumes);
        if hints.next()?.pc as usize != point.origin.offset || hints.next().is_some() {
            return None;
        }
        let imports: Vec<_> = point
            .locals
            .iter()
            .enumerate()
            .filter_map(|(i, v)| {
                let (id, rep) = (*v)?;
                (rep == Rep::Int32 && original(p, id) == bound).then_some(i)
            })
            .collect();
        if imports.is_empty() {
            return None;
        }
        let upper = step > 0;
        let end = if upper {
            i64::from(i32::MAX) + gap
        } else {
            i64::from(i32::MIN) - gap
        };
        let limit = i32::try_from(end - i64::from(step)).ok()?;
        let gate = Self {
            param,
            limit,
            upper,
            imports,
        };
        gate.contains(observed).then_some(gate)
    }
}
pub(super) struct Proofs {
    pub(super) gate: Option<Gate>,
    pub(super) updates: Vec<Option<Update>>,
    pub(super) count: usize,
}

fn original(p: &b3::Procedure, mut id: ValueId) -> ValueId {
    // A long copy chain only loses the optimization.
    for _ in 0..16 {
        let v = p.value(id);
        if v.opcode() != O::Identity {
            break;
        }
        id = v.child(0);
    }
    id
}

impl Proofs {
    pub(super) fn analyze(plan: &Checked) -> Result<Self> {
        let code = plan.program();
        let p = code.procedure();
        let mut proofs = Self {
            updates: (0..p.len()).map(|_| None).collect(),
            count: 0,
            gate: None,
        };
        let mut preds = vec![0usize; p.blocks().count()];
        for block in p.blocks() {
            for &to in p.successors_of(block).ok_or(ErrKind::InvalidPlan)? {
                preds[to.index() as usize] += 1;
            }
        }
        for h in p.blocks() {
            let Some(&last) = p.block_values(h).last() else {
                continue;
            };
            let branch = p.value(last);
            if branch.opcode() != O::Branch {
                continue;
            }
            let condition = p.value(original(p, branch.child(0)));
            let (less, strict) = match condition.opcode() {
                O::LessThan => (true, true),
                O::LessEqual => (true, false),
                O::GreaterThan => (false, true),
                O::GreaterEqual => (false, false),
                _ => continue,
            };
            let left = original(p, condition.child(0));
            let right = original(p, condition.child(1));
            if [left, right]
                .iter()
                .any(|&id| p.value(id).ty() != b3::Type::Int32)
            {
                continue;
            }
            for (arm, &body) in p
                .successors_of(h)
                .ok_or(ErrKind::InvalidPlan)?
                .iter()
                .enumerate()
            {
                if body.index() <= h.index()
                    || preds[body.index() as usize] != 1
                    || p.successors_of(body) != Some(&[h][..])
                {
                    continue;
                }
                let point = code.block_entry(body).ok_or(ErrKind::InvalidPlan)?;
                for edge in code.transfers(body, h) {
                    let id = original(p, edge.source);
                    let v = p.value(id);
                    if !matches!(v.opcode(), O::CheckAdd | O::CheckSub)
                        || !p.block_values(body).contains(&id)
                        || original(p, v.child(0)) != edge.phi
                    {
                        continue;
                    }
                    // An imported local initialized from a literal can
                    // have different bits on an alternate OSR entry.
                    // Fold only an actual constant in this body and
                    // copies of the phi made after the import point.
                    let here = p.block_values(body);
                    let step_id = original(p, v.child(1));
                    if !here.contains(&step_id) {
                        continue;
                    }
                    let mut input = v.child(0);
                    while input != edge.phi
                        && here.contains(&input)
                        && p.value(input).opcode() == O::Identity
                    {
                        input = p.value(input).child(0);
                    }
                    if input != edge.phi {
                        continue;
                    }
                    let Some(mut step) = p.value(step_id).as_const32() else {
                        continue;
                    };
                    if v.opcode() == O::CheckSub {
                        let Some(neg) = step.checked_neg() else {
                            continue;
                        };
                        step = neg;
                    }
                    let (bound, ascending) = if edge.phi == left {
                        (right, less)
                    } else if edge.phi == right {
                        (left, !less)
                    } else {
                        continue;
                    };
                    let up = ascending ^ (arm != 0);
                    let gap = i64::from(strict ^ (arm != 0));
                    if step == 0 || (step > 0) != up {
                        continue;
                    }
                    let literal = p
                        .value(bound)
                        .as_const32()
                        .filter(|_| p.block_values(h).contains(&bound));
                    let safe = if up {
                        i64::from(literal.unwrap_or(i32::MAX)) - gap + i64::from(step)
                            <= i64::from(i32::MAX)
                    } else {
                        i64::from(literal.unwrap_or(i32::MIN)) + gap + i64::from(step)
                            >= i64::from(i32::MIN)
                    };

                    let Some(local) = point
                        .locals
                        .iter()
                        .position(|slot| *slot == Some((edge.phi, Rep::Int32)))
                    else {
                        continue;
                    };
                    if !safe {
                        if proofs.gate.is_some() {
                            continue;
                        }
                        let Some(gate) = Gate::for_bound(plan, &point, bound, step, gap) else {
                            continue;
                        };
                        proofs.gate = Some(gate);
                    }
                    proofs.updates[id.index() as usize] = Some(Update {
                        step,
                        pc: point.origin.offset,
                        local,
                    });
                    proofs.count += 1;
                }
            }
        }
        Ok(proofs)
    }

    pub(super) fn validate_osr(&self, pc: usize, locals: &[RuntimeValue]) -> Result<()> {
        if let Some(gate) = &self.gate {
            for &index in &gate.imports {
                if !gate.accepts(locals.get(index)) {
                    return Err(ErrKind::OsrLocal(index));
                }
            }
        }
        for u in self.updates.iter().flatten().filter(|u| u.pc == pc) {
            if locals
                .get(u.local)
                .and_then(RuntimeValue::as_scalar)
                .and_then(|w| w.as_i32())
                .and_then(|i| i.checked_add(u.step))
                .is_none()
            {
                return Err(ErrKind::OsrLocal(u.local));
            }
        }
        Ok(())
    }
}
