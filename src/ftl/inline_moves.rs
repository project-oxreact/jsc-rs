// SPDX-License-Identifier: BSD-3-Clause
//! Physical forwarding after expansion. The original bytecode charges
//! remain at each use even if there is no instruction to emit for a copy.
use super::*;

pub(super) struct Moves {
    pub(super) input_copies: usize,
    pub(super) transient: Vec<bool>,
}
impl Moves {
    pub(super) fn analyze(
        plan: &Checked,
        slots: &mut [usize],
        fixed: &[bool],
        uses: &[usize],
        values: usize,
        constants: usize,
        checks: &inline_checks::Checks,
    ) -> Self {
        let code = plan.program();
        let p = code.procedure();
        let mut transient = vec![false; p.len()];
        let mut input_copies = 0;
        if plan.inline_moves {
            for block in p.blocks() {
                let ids = p.block_values(block);
                // The entry guards have already normalized each physical
                // argument. Parallel edge writes never target this bank.
                for &id in ids {
                    let i = id.index() as usize;
                    let v = p.value(id);
                    if let Some(src) = checks.source[i] {
                        slots[i] = slots[src.index() as usize];
                        continue;
                    }
                    if fixed[i] || !matches!(v.opcode(), O::Trunc | O::BitwiseCast | O::Identity) {
                        continue;
                    }
                    let src = v.child(0);
                    let word = slots[src.index() as usize];
                    if (values..values + code.signature().len()).contains(&word)
                        && (v.opcode() == O::Identity || p.value(src).opcode() == O::ArgumentReg)
                    {
                        input_copies += usize::from(v.opcode() != O::Identity);
                        slots[i] = word;
                    }
                }
                // Trace a single accumulator consumer backwards through
                // coalesced copies. Uses include all side exits and edges.
                // No hint, hoisted value or parallel transfer may intervene.
                let mut required = None;
                for &id in ids.iter().rev() {
                    let i = id.index() as usize;
                    let v = p.value(id);
                    if checks.source[i].is_some() {
                        required = None;
                        continue;
                    }
                    let hint = plan.charges(id).iter().any(|s| !s.consumes);
                    if slots[i] < constants || slots[i] >= values {
                        if hint {
                            required = None;
                        }
                        continue;
                    }
                    let single = required == Some(id) && uses[i] == 1 && !fixed[i];
                    if v.opcode() == O::Identity {
                        let src = v.child(0);
                        required = (single && !hint && slots[i] == slots[src.index() as usize])
                            .then_some(src);
                    } else if matches!(
                        v.opcode(),
                        O::CheckAdd
                            | O::CheckSub
                            | O::CheckMul
                            | O::Add
                            | O::Sub
                            | O::Mul
                            | O::IToD
                            | O::Neg
                            | O::Return
                    ) && !fixed[i]
                    {
                        transient[i] = single && v.opcode() != O::Return;
                        required = (!hint).then(|| v.child(0));
                    } else {
                        required = None;
                    }
                }
            }
        }
        Self {
            input_copies,
            transient,
        }
    }
}
