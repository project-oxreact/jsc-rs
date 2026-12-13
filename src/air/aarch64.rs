// SPDX-License-Identifier: BSD-3-Clause
//! Checked AArch64 code generation for the Air machine IR.
//!
//! The backend is split so each layer can be checked on its own:
//!
//! * [`encoding`] turns one instruction into a checked 32-bit word and
//!   resolves branch labels before it produces little-endian bytes. Nothing
//!   is executed and no executable memory is allocated.
//! * [`registers`] records the Darwin ARM64 register file, the caller- and
//!   callee-saved sets and the default allocator palette.
//! * [`frame`] lays out the AAPCS64 frame and its prologue and epilogue.
//! * [`lower`] lowers allocated Air arithmetic, control, memory, floating
//!   point and ABI calls to bytes.
//!
//! The forms follow the Arm Architecture Reference Manual. The pinned JSC
//! ARM64 assembler and Air lowering were consulted for the shapes and the
//! call convention; see `air/WEBKIT-LICENSES` for those notices. The code in
//! this module is original jsc-rs work under BSD-3-Clause.

mod encoding;

pub use encoding::{
    Assembler, Condition, EncodeError, GPR_COUNT, RET, VECTOR_COUNT, add_imm, add_reg, and_reg,
    asr_imm, b, b_cond, bl, blr, br, cbz, cmp_imm, cmp_reg, eor_reg, fadd_double, fdiv_double,
    fmov_double, fmov_double_from_gpr, fmov_gpr_from_double, fmul_double, fsub_double, invert, ldp,
    ldp_fp_lr_postindex, ldr_double, ldr_gpr, lsl_imm, lsr_imm, mov_imm, mov_reg, mov_sp_from,
    movk, movz, orr_reg, stp, stp_fp_lr_preindex, str_double, str_gpr, sub_imm, sub_reg,
};

#[cfg(test)]
mod tests;
