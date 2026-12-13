// SPDX-License-Identifier: BSD-3-Clause
//! Scalar doubles travel as raw IEEE bits in the same eight-byte slots
//! used by checked integer values. Only the boxed boundary uses JS tags.
use super::super::x86_64::Xmm::Xmm0;
use super::*;

pub(super) fn guard(a: &mut Asm, index: usize) -> Result<()> {
    // Well-formed double words have some but not all number tag bits.
    a.testq_rr(R10, Rcx);
    let not_number = a.je_rel32();
    a.cmpq_rr(R10, Rcx);
    let double = a.jb_rel32();
    here(a, not_number)?;
    finish(a, GUARD, index as i32);
    here(a, double)?;
    a.movq_rr(Rcx, Rax);
    a.addq_rr(R10, Rax);
    Ok(())
}

pub(super) fn box_result(a: &mut Asm) -> Result<()> {
    // Unordered results must never look like pointers or integer tags.
    a.movq_gpr_xmm(Rax, Xmm0);
    a.ucomisd_rr(Xmm0, Xmm0);
    let ordered = a.jnp_rel32();
    a.movq_i64r(crate::values::PNAN_BITS, Rax);
    here(a, ordered)?;
    a.subq_rr(R10, Rax);
    Ok(())
}

// UCOMISD sets ZF on equality and on unordered inputs. For a zero
// right operand this is precisely JS falsiness, including negative zero.
pub(super) fn falsy(a: &mut Asm) {
    use super::super::x86_64::Xmm::Xmm1;
    a.movq_gpr_xmm(Rax, Xmm0);
    a.movq_gpr_xmm(Rcx, Xmm1);
    a.ucomisd_rr(Xmm1, Xmm0);
    a.setcc_r(C::Equal, Rax);
    a.movzbl_rr(Rax, Rax);
}
