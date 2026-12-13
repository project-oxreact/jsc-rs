// SPDX-License-Identifier: BSD-3-Clause
//! Final physical copy and predicate decisions. Do this after coalescing
//! since distinct SSA names can now denote the same scratch word.
use super::*;

#[derive(Default, Clone, Copy)]
pub(super) enum Forward {
    #[default]
    None,
    Phi,
    Compare(C),
}

pub(super) fn analyze(plan: &Checked, slots: &[usize], fixed: &[bool]) -> Result<Vec<Forward>> {
    let code = plan.program();
    let p = code.procedure();
    let mut decisions = vec![Forward::None; p.len()];
    let mut conflicts = vec![false; p.len()];
    for block in p.blocks() {
        let ids = p.block_values(block);
        let successors = p.successors_of(block).ok_or(ErrKind::InvalidPlan)?;
        for &to in successors {
            let moves = code.transfers(block, to);
            for edge in moves {
                let i = edge.phi.index() as usize;
                if !fixed[i] {
                    return Err(ErrKind::InvalidPlan);
                }
                // A direct destination must be disjoint from *every*
                // incoming source on every edge, including old phis.
                // Leave cycles and self-copies in the parallel bank.
                if moves
                    .iter()
                    .any(|other| slots[other.source.index() as usize] == slots[i])
                {
                    conflicts[i] = true;
                }
                decisions[i] = Forward::Phi;
            }
        }
        let [.., id, branch] = ids else { continue };
        let term = p.value(*branch);
        // Floating predicates are already emitted as a fused sequence.
        // Their final B3 integer comparison has no materialized inputs.
        if code.comparisons.values().any(|(_, result)| result == id)
            || term.opcode() != O::Branch
            || term.child(0) != *id
            || fixed[id.index() as usize]
            || plan.charges(*branch).iter().any(|s| !s.consumes)
            || successors
                .iter()
                .any(|&to| code.transfers(block, to).iter().any(|e| e.source == *id))
        {
            continue;
        }
        // The immediately preceding predicate has just one consumer.
        // Charge both opcodes before setting flags. No intervening store
        // can overwrite either input, even if the result reused a slot.
        let v = p.value(*id);
        let inverse = match v.opcode() {
            O::LessThan => C::GreaterOrEqual,
            O::LessEqual => C::Greater,
            O::GreaterThan => C::LessOrEqual,
            O::GreaterEqual => C::Less,
            O::Equal => C::NotEqual,
            O::NotEqual => C::Equal,
            _ => continue,
        };
        if p.value(v.child(0)).ty() == b3::Type::Int32
            && p.value(v.child(1)).ty() == b3::Type::Int32
        {
            decisions[id.index() as usize] = Forward::Compare(inverse);
        }
    }
    for (decision, conflict) in decisions.iter_mut().zip(conflicts) {
        if conflict {
            *decision = Forward::None;
        }
    }
    Ok(decisions)
}
