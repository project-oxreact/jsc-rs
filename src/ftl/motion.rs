// SPDX-License-Identifier: BSD-3-Clause
//! Native loop motion over the sealed B3 schedule. RPO alone is not a
//! dominance proof. Restrict motion to single-entry intervals with one
//! possible OSR point and no inner backedge. Both entries must supply
//! the very same reaching definitions.
use super::*;

pub(super) struct Preheader {
    pub(super) hint: usize,
    pub(super) ops: Vec<ValueId>,
}

pub(super) struct Motion {
    pub(super) headers: Vec<Option<Preheader>>,
    pub(super) moved: Vec<bool>,
    pub(super) arithmetic: usize,
}

impl Motion {
    pub(super) fn analyze(plan: &Checked, pinned: &mut [bool]) -> Result<Self> {
        let code = plan.program();
        let p = code.procedure();
        let blocks: Vec<_> = p.blocks().collect();
        let n = blocks.len();
        let mut motion = Self {
            headers: (0..n).map(|_| None).collect(),
            moved: vec![false; p.len()],
            arithmetic: 0,
        };
        let mut preds = vec![Vec::new(); n];
        let mut hints = vec![0; n];
        for (i, &b) in blocks.iter().enumerate() {
            for to in p.successors_of(b).ok_or(ErrKind::InvalidPlan)? {
                preds[to.index() as usize].push(i);
            }
            for &id in p.block_values(b) {
                hints[i] += plan.charges(id).iter().filter(|s| !s.consumes).count();
            }
        }
        for h in 1..n {
            let Some(&end) = preds[h].iter().max().filter(|&&l| l >= h) else {
                continue;
            };
            // A jump into the body or a second cycle can bypass a
            // preheader or clobber its inputs between two uses.
            if (h + 1..=end).any(|i| preds[i].iter().any(|&j| j < h || j >= i))
                || hints[h..=end].iter().sum::<usize>() != 1
            {
                continue;
            }
            let Some(hint) = (h..=end).find(|&i| hints[i] != 0) else {
                continue;
            };
            let header = code.block_entry(blocks[h]).ok_or(ErrKind::InvalidPlan)?;
            let point = code.block_entry(blocks[hint]).ok_or(ErrKind::InvalidPlan)?;
            let mut stable = vec![false; p.len()];
            let first = p.block_values(blocks[h])[0].index();
            for &(id, _) in header.locals.iter().flatten() {
                if id.index() < first && point.locals.iter().flatten().any(|v| v.0 == id) {
                    stable[id.index() as usize] = true;
                }
            }
            let mut ops = Vec::new();
            let mut arithmetic = 0;
            let mut after_hint = false;
            for &b in &blocks[hint..=end] {
                for &id in p.block_values(b) {
                    let i = id.index() as usize;
                    let v = p.value(id);
                    if plan.charges(id).iter().any(|s| !s.consumes) {
                        if !plan
                            .charges(id)
                            .iter()
                            .any(|s| !s.consumes && s.pc as usize == point.origin.offset)
                        {
                            break;
                        }
                        after_hint = true;
                    }
                    if !after_hint {
                        continue;
                    }
                    if matches!(v.opcode(), O::Const32 | O::ConstDouble) && !pinned[i] {
                        stable[i] = true;
                        continue;
                    }
                    if !v
                        .children()
                        .iter()
                        .all(|child| stable[child.index() as usize])
                    {
                        continue;
                    }
                    match v.opcode() {
                        O::Identity | O::IToD | O::BitAnd | O::BitOr | O::BitXor => (),
                        O::Equal | O::LessThan if p.value(v.child(0)).ty() == b3::Type::Int32 => (),
                        O::CheckAdd | O::CheckSub | O::CheckMul => arithmetic += 1,
                        O::Add | O::Sub | O::Mul | O::Div | O::Neg
                            if v.ty() == b3::Type::Double =>
                        {
                            arithmetic += 1
                        }
                        _ => continue,
                    }
                    stable[i] = true;
                    ops.push(id);
                }
            }
            if arithmetic == 0 {
                continue;
            }
            for id in &ops {
                let i = id.index() as usize;
                pinned[i] = true;
                motion.moved[i] = true;
            }
            motion.arithmetic += arithmetic;
            motion.headers[h] = Some(Preheader { hint, ops });
        }
        Ok(motion)
    }
}
