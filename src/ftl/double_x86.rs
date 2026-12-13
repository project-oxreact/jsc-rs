// SPDX-License-Identifier: BSD-3-Clause
//! Scalar doubles travel as raw IEEE bits in the same eight-byte slots
//! used by checked integer values. Only the boxed boundary uses JS tags.
use super::super::x86_64::Xmm::{Xmm0, Xmm1};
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

pub(super) fn convert(a: &mut Asm) {
    // Signed i32 is exactly representable in binary64, including MIN.
    a.cvtsi2sd_rr(Rax, Xmm0);
    a.movq_xmm_gpr(Xmm0, Rax);
}
pub(super) fn arithmetic(a: &mut Asm, op: O) -> Result<()> {
    if op == O::Neg {
        a.movq_i64r((-0.0f64).to_bits(), Rcx);
        a.xorq_rr(Rcx, Rax);
        return Ok(());
    }
    a.movq_gpr_xmm(Rax, Xmm0);
    a.movq_gpr_xmm(Rcx, Xmm1);
    match op {
        O::Add => a.addsd_rr(Xmm1, Xmm0),
        O::Sub => a.subsd_rr(Xmm1, Xmm0),
        O::Mul => a.mulsd_rr(Xmm1, Xmm0),
        O::Div => a.divsd_rr(Xmm1, Xmm0),
        _ => return Err(ErrKind::InvalidPlan),
    }
    a.movq_xmm_gpr(Xmm0, Rax);
    Ok(())
}

pub(super) fn compare(a: &mut Asm, op: O) -> Result<()> {
    a.movq_gpr_xmm(Rax, Xmm0);
    a.movq_gpr_xmm(Rcx, Xmm1);
    // Unordered sets CF, ZF and PF. Reverse less-than to use the
    // unsigned above conditions, which are false for unordered operands.
    if matches!(op, O::LessThan | O::LessEqual) {
        a.ucomisd_rr(Xmm0, Xmm1);
    } else {
        a.ucomisd_rr(Xmm1, Xmm0);
    }
    match op {
        O::LessThan | O::GreaterThan => a.setcc_r(C::Above, Rax),
        O::LessEqual | O::GreaterEqual => a.setcc_r(C::AboveOrEqual, Rax),
        O::EqualOrUnordered => a.setcc_r(C::Equal, Rax),
        O::Equal => {
            a.setcc_r(C::Equal, Rax);
            a.setcc_r(C::NotParity, Rcx);
            a.andl_rr(Rcx, Rax);
        }
        O::NotEqual => {
            a.setcc_r(C::NotEqual, Rax);
            a.setcc_r(C::Parity, Rcx);
            a.orl_rr(Rcx, Rax);
        }
        _ => return Err(ErrKind::InvalidPlan),
    }
    a.movzbl_rr(Rax, Rax);
    Ok(())
}
