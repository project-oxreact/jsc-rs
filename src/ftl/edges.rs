// SPDX-License-Identifier: BSD-3-Clause
//! Direct rel32 branches. Backward edges share a bounded countdown
//! across every loop in the frame. After polling cancellation the host
//! can enter only a registered stub that reloads the context registers.
use super::*;
use b3::BlockId;

#[derive(Default)]
pub(super) struct Edges {
    labels: Vec<usize>,
    forward: Vec<usize>,
    jumps: Vec<(BranchSite, BlockId)>,
    resume: std::collections::BTreeSet<BlockId>,
}
impl Edges {
    pub(super) fn label(&mut self, a: &Asm, block: BlockId, start: usize) -> Result<()> {
        if block.index() as usize != self.labels.len() {
            return Err(ErrKind::InvalidPlan);
        }
        self.labels.push(a.len());
        self.forward.push(start);
        Ok(())
    }
    fn transfer(
        &mut self,
        a: &mut Asm,
        code: &Lowered,
        from: BlockId,
        to: BlockId,
        layout: &Layout,
    ) -> Result<()> {
        // Only non-conflicting destinations bypass the parallel bank.
        for edge in code.transfers(from, to) {
            let reg = edge.register.index() as usize;
            if reg < code.signature().len() || reg >= b3::GPR_COUNT as usize {
                return Err(ErrKind::InvalidPlan);
            }
            a.movq_mr(layout.disp(edge.source)?, Rsi, Rax);
            let dst = if matches!(layout.forward[edge.phi.index() as usize], Forward::Phi) {
                layout.disp(edge.phi)?
            } else {
                slot(layout.values + reg)?
            };
            a.movq_rm(Rax, dst, Rsi);
        }
        if to.index() <= from.index() {
            a.decq_r(R11);
            let direct = a.jne_rel32();
            link(a, direct, self.labels[to.index() as usize])?;
            self.resume.insert(to);
            finish(a, BACKEDGE, to.index() as i32);
        } else {
            self.jumps.push((a.jmp_rel32(), to));
        }
        Ok(())
    }
    pub(super) fn branch(
        &mut self,
        a: &mut Asm,
        code: &Lowered,
        from: BlockId,
        id: ValueId,
        layout: &Layout,
        last: Option<ValueId>,
    ) -> Result<()> {
        let p = code.procedure();
        match *p.successors_of(from).ok_or(ErrKind::InvalidPlan)? {
            [to] if p.value(id).opcode() == O::Jump => self.transfer(a, code, from, to, layout),
            [yes, no] if p.value(id).opcode() == O::Branch => {
                let cond = p.value(id).child(0);
                let otherwise =
                    if let Forward::Compare(inverse) = layout.forward[cond.index() as usize] {
                        let v = p.value(cond);
                        if last != Some(v.child(0)) {
                            a.movq_mr(layout.disp(v.child(0))?, Rsi, Rax);
                        }
                        if let Some(imm) = p.value(v.child(1)).as_const32() {
                            a.cmpl_ir(imm, Rax);
                        } else {
                            a.movq_mr(layout.disp(v.child(1))?, Rsi, Rcx);
                            a.cmpl_rr(Rcx, Rax);
                        }
                        a.jcc_rel32_cond(inverse)
                    } else {
                        if last != Some(cond) {
                            a.movq_mr(layout.disp(cond)?, Rsi, Rax);
                        }
                        a.testl_rr(Rax, Rax);
                        a.je_rel32()
                    };
                self.transfer(a, code, from, yes, layout)?;
                here(a, otherwise)?;
                self.transfer(a, code, from, no, layout)
            }
            _ => Err(ErrKind::InvalidPlan),
        }
    }
    pub(super) fn resolve(self, a: &mut Asm) -> Result<Vec<Option<usize>>> {
        let mut resumes = vec![None; self.labels.len()];
        for (site, to) in self.jumps {
            link(a, site, self.forward[to.index() as usize])?;
        }
        for to in self.resume {
            let index = to.index() as usize;
            resumes[index] = Some(a.len());
            prologue(a);
            let jump = a.jmp_rel32();
            link(a, jump, self.labels[index])?;
        }
        Ok(resumes)
    }
}
