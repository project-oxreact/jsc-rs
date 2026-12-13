// SPDX-License-Identifier: BSD-3-Clause
//! Darwin ARM64 register file facts for the Air backend.
//!
//! The numbers are the architectural register numbers, so they can be used
//! directly by [`super::encoding`] and as Air colors. Only registers the
//! backend is allowed to allocate appear in the default palettes.

/// Stack pointer, encodable as register 31 in the addressing forms.
pub const SP: u32 = 31;
/// Frame pointer (`x29`).
pub const FP: u32 = 29;
/// Link register (`x30`).
pub const LR: u32 = 30;
/// First intra-procedure scratch register (`x16`).
pub const SCRATCH0: u32 = 16;
/// Second intra-procedure scratch register (`x17`).
pub const SCRATCH1: u32 = 17;
/// Darwin platform register (`x18`); never allocated.
pub const PLATFORM: u32 = 18;

/// Callee-saved general registers on Darwin ARM64.
pub const CALLEE_SAVED_GPR: [u32; 10] = [19, 20, 21, 22, 23, 24, 25, 26, 27, 28];
/// Caller-saved general registers, including the platform register.
pub const CALLER_SAVED_GPR: [u32; 19] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18,
];
/// Callee-saved vector registers (the low 64 bits of `v8`..`v15`).
pub const CALLEE_SAVED_FP: [u32; 8] = [8, 9, 10, 11, 12, 13, 14, 15];
/// Caller-saved vector registers.
pub const CALLER_SAVED_FP: [u32; 24] = [
    0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
];

/// Default general-register palette.
///
/// `x16`/`x17` are left out so the frame prologue and lowering can use them
/// as scratch, and `x18` is reserved by the platform. `sp`, `fp` and `lr` are
/// never ordinary colors.
pub const DEFAULT_GP_PALETTE: [u32; 26] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28,
];

/// Default vector-register palette.
///
/// Only caller-saved registers are offered, so a default allocation needs no
/// vector callee saves. Pass [`CALLEE_SAVED_FP`] explicitly to use more.
pub const DEFAULT_FP_PALETTE: [u32; 24] = CALLER_SAVED_FP;

/// Whether `register` is a callee-saved general register.
#[must_use]
pub const fn is_callee_saved_gpr(register: u32) -> bool {
    register >= 19 && register <= 28
}

/// Whether `register` is a callee-saved vector register.
#[must_use]
pub const fn is_callee_saved_fp(register: u32) -> bool {
    register >= 8 && register <= 15
}

/// Whether `register` may appear as an Air color for a general temporary.
///
/// The platform register and the two intra-procedure scratch registers are
/// reserved, so a custom palette cannot make lowering depend on them.
#[must_use]
pub const fn is_allocatable_gpr(register: u32) -> bool {
    register < 29 && register != PLATFORM && register != SCRATCH0 && register != SCRATCH1
}

/// Whether `register` may appear as an Air color for a floating temporary.
#[must_use]
pub const fn is_allocatable_fp(register: u32) -> bool {
    register < 32
}
