// SPDX-License-Identifier: BSD-3-Clause
//! The VM hands off after observing a loop hint. Only a hint at a
//! verified block head is eligible. Populate live definitions (including
//! phi *results*) and jump past both the phi loads and the consumed hint.
//! Later backedges use the normal parallel copies and block prologue.
use super::*;
use crate::ftl::Safepoint;

struct Entry {
    offset: usize,
    point: Safepoint,
}

pub(super) struct Sites {
    entries: Vec<Entry>,
    branches: Vec<BranchSite>,
}

impl Sites {
    // Guard formal arguments once for every external entry. R8 is
    // private to these stubs until dispatch. No runtime value supplies
    // a target address, and a poll resumes inside the guarded region.
    pub(super) fn prologue(a: &mut Asm, plan: &Checked, layout: &Layout) -> Result<Self> {
        let code = plan.program();
        let p = code.procedure();
        let mut points = Vec::new();
        for block in p.blocks() {
            for &id in p.block_values(block) {
                for step in plan.charges(id).iter().filter(|s| !s.consumes) {
                    let point = code.block_entry(block).ok_or(ErrKind::InvalidPlan)?;
                    if point.origin.offset == step.pc as usize {
                        points.push(point);
                    }
                }
            }
        }
        let mut entries = Vec::new();
        if !points.is_empty() {
            a.movl_i32r(0, R8);
            let main = a.jmp_rel32();
            let mut links = vec![main];
            for point in points {
                let offset = a.len();
                a.movl_i32r(links.len() as i32, R8);
                links.push(a.jmp_rel32());
                entries.push(Entry { offset, point });
            }
            for branch in links {
                here(a, branch)?;
            }
        }
        prologue(a);
        guards(a, code, layout)?;
        let mut branches = Vec::new();
        for i in 1..=entries.len() {
            a.cmpl_ir(i as i32, R8);
            branches.push(a.je_rel32());
        }
        Ok(Self { entries, branches })
    }
    pub(super) fn link(&self, a: &mut Asm, targets: &[usize]) -> Result<()> {
        if targets.len() != self.entries.len() {
            return Err(ErrKind::InvalidPlan);
        }
        for (&branch, &target) in self.branches.iter().zip(targets) {
            link(a, branch, target)?;
        }
        Ok(())
    }
    pub(super) fn offsets(&self) -> impl Iterator<Item = usize> + '_ {
        self.entries.iter().map(|entry| entry.offset)
    }
    pub(super) fn import(
        &self,
        pc: usize,
        locals: &[RuntimeValue],
        slots: &mut [u64],
        layout: &Layout,
    ) -> Result<usize> {
        let entry = self
            .entries
            .iter()
            .find(|e| e.point.origin.offset == pc)
            .ok_or(ErrKind::MissingOsr(pc))?;
        if locals.len() != entry.point.locals.len() {
            return Err(ErrKind::Arity);
        }
        for (index, (definition, local)) in entry.point.locals.iter().zip(locals).enumerate() {
            let Some((value, rep)) = *definition else {
                continue;
            };
            let bits = local
                .as_scalar()
                .filter(|v| v.is_well_formed())
                .ok_or(ErrKind::OsrLocal(index))?;
            let raw = match rep {
                Rep::Int32 => bits.as_i32().map(|x| x as u32 as u64),
                Rep::Boolean => bits.as_bool().map(u64::from),
                Rep::Double => bits.as_number().map(f64::to_bits),
                Rep::Void => None,
            }
            .ok_or(ErrKind::OsrLocal(index))?;
            slots[layout.slots[value.index() as usize]] = raw;
        }
        layout.proofs.validate_osr(pc, locals)?;
        Ok(entry.offset)
    }
}
