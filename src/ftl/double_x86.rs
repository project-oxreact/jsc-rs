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

// Binary long division avoids rounding a large quotient to an integer.
// At each subtraction the dividend is in [divisor, 2*divisor), so the
// difference is exact. Powers of two scale exactly, including subnormals.
// IEEE binary64 has at most 2098 occupied exponents (-1074 through 1023).
// Both loops are bounded by that count, independent of the bytecode fuel.
pub(super) fn remainder(a: &mut Asm) -> Result<()> {
    use super::super::x86_64::Xmm::Xmm2;
    const EXPONENTS: i32 = 2098;
    // Separate the dividend sign and compare positive bit patterns.
    a.movq_i64r((-0.0f64).to_bits(), Rdx);
    a.movl_i32r(0, R8);
    a.testq_rr(Rax, Rax);
    let positive = a.jns_rel32();
    a.movq_rr(Rdx, R8);
    a.xorq_rr(Rdx, Rax);
    here(a, positive)?;
    a.testq_rr(Rcx, Rcx);
    let positive = a.jns_rel32();
    a.xorq_rr(Rdx, Rcx);
    here(a, positive)?;

    a.movq_i64r(f64::INFINITY.to_bits(), Rdx);
    a.cmpq_rr(Rdx, Rax);
    let nonfinite = a.jae_rel32();
    a.cmpq_rr(Rdx, Rcx);
    let nan = a.ja_rel32();
    a.testq_rr(Rcx, Rcx);
    let zero = a.je_rel32();
    a.cmpq_rr(Rcx, Rax);
    let small = a.jb_rel32();

    // RCX retains the largest scaled divisor no greater than |x|.
    a.movq_gpr_xmm(Rax, Xmm0);
    a.movq_gpr_xmm(Rcx, Xmm1);
    a.movl_i32r(1, Rdx);
    let scale = a.len();
    a.addsd_rr(Xmm1, Xmm1);
    a.ucomisd_rr(Xmm0, Xmm1);
    let large = a.ja_rel32();
    a.movq_xmm_gpr(Xmm1, Rcx);
    a.addq_ir(1, Rdx);
    a.cmpl_ir(EXPONENTS, Rdx);
    let again = a.jb_rel32();
    link(a, again, scale)?;
    here(a, large)?;
    a.movq_gpr_xmm(Rcx, Xmm1);
    a.movq_i64r(0.5f64.to_bits(), Rcx);
    a.movq_gpr_xmm(Rcx, Xmm2);
    let reduce = a.len();
    a.ucomisd_rr(Xmm1, Xmm0);
    let skip = a.jb_rel32();
    a.subsd_rr(Xmm1, Xmm0);
    here(a, skip)?;
    a.decq_r(Rdx);
    let done = a.je_rel32();
    a.mulsd_rr(Xmm2, Xmm1);
    let again = a.jmp_rel32();
    link(a, again, reduce)?;
    here(a, done)?;
    a.movq_xmm_gpr(Xmm0, Rax);
    here(a, small)?;
    a.orq_rr(R8, Rax);
    let result = a.jmp_rel32();
    for invalid in [nonfinite, nan, zero] {
        here(a, invalid)?;
    }
    a.movq_i64r(crate::values::PNAN_BITS, Rax);
    here(a, result)
}
