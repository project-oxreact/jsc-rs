// SPDX-License-Identifier: BSD-3-Clause
//! Lifetime analysis for the sealed leaf. Bytecode locals are not the
//! unit of allocation. A checked operation can still need old definitions
//! after their last normal use, even when it redefines that same local.
use super::*;

pub(super) struct Layout {
    pub(super) checks: inline_checks::Checks,
    pub(super) moves: inline_moves::Moves,
    pub(super) forward: Vec<Forward>,
    pub(super) proofs: induction::Proofs,
    pub(super) overflow: Vec<Option<i32>>,
    pub(super) motion: motion::Motion,
    pub(super) slots: Vec<usize>,
    pub(super) values: usize,
    pub(super) words: usize,
    pub(super) constants: Vec<u64>,
}

impl Layout {
    pub(super) fn disp(&self, id: ValueId) -> Result<i32> {
        slot(self.slots[id.index() as usize])
    }
    pub(super) fn build(plan: &Checked, stop: &AtomicBool) -> Result<Self> {
        let code = plan.program();
        let p = code.procedure();
        let n = p.len();
        let mut owners = Vec::with_capacity(n);
        let mut pinned = vec![false; n];
        let mut regs = code.signature().len();
        for block in p.blocks() {
            if stop.load(Ordering::Acquire) {
                return Err(ErrKind::Lowering(crate::ftl::Error::Cancelled));
            }
            // OSR writes the complete header state simultaneously.
            let point = code.block_entry(block).ok_or(ErrKind::InvalidPlan)?;
            for (id, _) in point.locals.into_iter().flatten() {
                pinned[id.index() as usize] = true;
            }
            for &id in p.block_values(block) {
                if id.index() as usize != owners.len() {
                    return Err(ErrKind::InvalidPlan);
                }
                owners.push(block);
                if let Some(reg) = p.value(id).as_argument_reg() {
                    regs = regs.max(reg.index() as usize + 1);
                }
            }
        }
        if owners.len() != n || regs > b3::GPR_COUNT as usize {
            return Err(ErrKind::InvalidPlan);
        }
        let mut ends: Vec<_> = (0..n).collect();
        let mut uses = vec![0usize; n];
        let mut observe = |source: ValueId, at: ValueId| {
            let i = source.index() as usize;
            uses[i] += 1;
            let j = at.index() as usize;
            // Conservatively reserve distinct storage across control flow.
            // Linear order alone would shorten a value carried around a loop.
            if owners[i] != owners[j] || i >= j {
                pinned[i] = true;
            }
            ends[i] = ends[i].max(j);
        };
        for block in p.blocks() {
            let ids = p.block_values(block);
            for &id in ids {
                for &child in p.value(id).children() {
                    observe(child, id)
                }
            }
            let &last = ids.last().ok_or(ErrKind::InvalidPlan)?;
            for &to in p.successors_of(block).ok_or(ErrKind::InvalidPlan)? {
                for edge in code.transfers(block, to) {
                    if edge.register.index() as usize >= regs {
                        return Err(ErrKind::InvalidPlan);
                    }
                    observe(edge.source, last);
                }
            }
        }
        for site in code.exits() {
            let map = code.stack_map(site.node).ok_or(ErrKind::InvalidPlan)?;
            for &id in map.iter().flatten() {
                observe(id, site.value);
            }
        }

        let motion = motion::Motion::analyze(plan, &mut pinned)?;
        // A block-local copy may share the lifetime of its source.
        // Extend in reverse definition order to cover chains and
        // snapshots. Imported, transferred and hoisted definitions
        // keep independent locations across control flow.
        let proofs = induction::Proofs::analyze(plan)?;
        let checks = inline_checks::Checks::analyze(plan, &pinned, &proofs);
        let mut copies = Vec::new();
        for block in p.blocks() {
            for &id in p.block_values(block) {
                let i = id.index() as usize;
                let v = p.value(id);
                if let Some(src) = checks.source[i] {
                    let src = src.index() as usize;
                    if src >= i {
                        return Err(ErrKind::InvalidPlan);
                    }
                    copies.push((i, src));
                    uses[src] += 1;
                } else if !pinned[i] && v.opcode() == O::Identity {
                    let src = v.child(0).index() as usize;
                    if src < i {
                        copies.push((i, src));
                    }
                }
            }
        }
        let mut alias = vec![None; n];
        for &(i, src) in copies.iter().rev() {
            ends[src] = ends[src].max(ends[i]);
            alias[i] = Some(src);
        }
        // All reads precede the result store. A failing check branches
        // before that store, so the old bits survive on the failure path.
        let mut free = Vec::new();
        let mut expire = vec![Vec::new(); n + 1];
        let mut slots = Vec::with_capacity(n);
        // Deduplicate immutable raw bits, including the sign of zero.
        // Never share this prefix with a mutable OSR local.
        let mut constant_slots = vec![None; n];
        let mut constants = Vec::new();
        let mut pool = std::collections::BTreeMap::new();
        for block in p.blocks() {
            for &id in p.block_values(block) {
                let i = id.index() as usize;
                if pinned[i] {
                    continue;
                }
                let v = p.value(id);
                let bits = match v.opcode() {
                    O::Const32 => v.as_const32().ok_or(ErrKind::InvalidPlan)? as u32 as u64,
                    O::ConstDouble => v.as_const_double().ok_or(ErrKind::InvalidPlan)?.to_bits(),
                    _ => continue,
                };
                constant_slots[i] = Some(*pool.entry(bits).or_insert_with(|| {
                    constants.push(bits);
                    constants.len() - 1
                }));
            }
        }
        // ArgumentReg is normally consumed immediately by a cast. Its
        // guarded register bank is immutable until the edge transfers.
        // Never forward a raw register into a parallel assignment.
        let mut direct = Vec::new();
        for block in p.blocks() {
            for pair in p.block_values(block).windows(2) {
                let (id, next) = (pair[0], p.value(pair[1]));
                let i = id.index() as usize;
                if let Some(reg) = p.value(id).as_argument_reg()
                    && !pinned[i]
                    && ends[i] == i + 1
                    && matches!(next.opcode(), O::Trunc | O::BitwiseCast)
                    && next.child(0) == id
                {
                    direct.push((i, reg.index() as usize));
                }
            }
        }
        let mut values = constants.len();
        for i in 0..n {
            free.append(&mut expire[i]);
            if let Some(src) = alias[i] {
                slots.push(slots[src]);
                continue;
            }
            if let Some(word) = constant_slots[i] {
                slots.push(word);
                continue;
            }
            let word = if pinned[i] { None } else { free.pop() }.unwrap_or_else(|| {
                values += 1;
                values - 1
            });
            slots.push(word);
            if !pinned[i] {
                expire[ends[i].max(i + 1)].push(word);
            }
        }
        for (i, reg) in direct {
            slots[i] = values + reg;
        }
        let mut words = values + regs;
        let mut overflow = vec![None; n];
        for header in motion.headers.iter().flatten() {
            for &id in &header.ops {
                if matches!(
                    p.value(id).opcode(),
                    O::CheckAdd | O::CheckSub | O::CheckMul
                ) {
                    overflow[id.index() as usize] = Some(slot(words)?);
                    words += 1;
                }
            }
        }
        let moves = inline_moves::Moves::analyze(
            plan,
            &mut slots,
            &pinned,
            &uses,
            values,
            constants.len(),
            &checks,
        );
        Ok(Self {
            moves,
            forward: transfers::analyze(plan, &slots, &pinned)?,
            proofs,
            checks,
            overflow,
            motion,
            slots,
            values,
            words,
            constants,
        })
    }
}
