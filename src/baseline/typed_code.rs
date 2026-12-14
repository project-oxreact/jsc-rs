// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from the typed array fast paths of WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp (`emitIntTypedArrayGetByVal`,
//     `emitFloatTypedArrayGetByVal`, `emitIntTypedArrayPutByVal`,
//     `emitFloatTypedArrayPutByVal`)
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Machine code for typed array element access and the members of a view.
//!
//! Each emitter writes the whole fast path of one bytecode instruction and returns the branches
//! that leave it. Every one of them is taken before anything is written (no local, no byte of an
//! image, no counter, no budget), so each can be linked to the instruction's ordinary handoff
//! and the host then does the instruction exactly as it did before this module existed. When
//! every guard holds the instruction charges the one unit of budget the interpreter charges and
//! execution continues at the next instruction.
//!
//! The guards, in order, for an element access:
//! 1. the entry built windows at all (the table pointer is not null);
//! 2. the key is an Int32;
//! 3. the register holds the cell word of one of the descriptors (the host builds at least one
//!    whenever it hands over a table);
//! 4. the key, as an unsigned 32-bit number, is below the view's length (a negative Int32 is a
//!    large unsigned one, so it fails here);
//! 5. the element type is one this converts exactly, and for a store the value is a Number the
//!    type converts without a rounding or wrapping rule the host owns (an Int32 for the integer
//!    types, any Number for the float types; a Uint32 load that does not fit an Int32 is left
//!    to the host, which boxes it as a double).
//!
//! The image is the raw bytes of the buffer in the host's own memory, so a load or store is one
//! instruction of the element's width at `data + index * size`, and the bounds are the view's
//! length, which the host checked against the image when it built the descriptor.

use super::platform::CTX_TYPED_PTR_OFFSET;
use super::typed_window::{
    COUNTER_LOADS, COUNTER_MEMBERS, COUNTER_STORES, D_BYTE_LENGTH, D_BYTE_OFFSET, D_CELL, D_COUNT,
    D_DATA, D_DIRTY_HI, D_DIRTY_LO, D_FIRST, D_HINT, D_KIND, D_LENGTH, D_MEMBERS, D_PITCH, D_PREV,
    D_USES, DESCRIPTOR_COUNT, DESCRIPTOR_STRIDE, FIRST_DESCRIPTOR, TypedPlan, member_bit,
};
use super::x86_64::{BranchSite, Gpr, X86_64Encoder, Xmm};
use super::{CompileError, RefusalReason, VirtualRegister};
use crate::interpreter::RuntimeValue;
use crate::interpreter::typed_access::ViewMember;
use crate::values::{VALUE_UNDEFINED, ValueBits};

type Result<T> = std::result::Result<T, CompileError>;

/// Element kinds in the order generated code tests them, with the descriptor code of each.
const LOAD_ORDER: [Kind; 10] = [
    Kind::Float64,
    Kind::Int32,
    Kind::Uint8,
    Kind::Int16,
    Kind::Float32,
    Kind::Uint8Clamped,
    Kind::Uint16,
    Kind::Int8,
    Kind::Uint32,
    Kind::Float16,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Float64 = 1,
    Int32 = 2,
    Uint8 = 3,
    Uint8Clamped = 4,
    Int16 = 5,
    Uint16 = 6,
    Int8 = 7,
    Uint32 = 8,
    Float32 = 9,
    Float16 = 10,
}

impl Kind {
    /// `log2` of the element size.
    const fn shift(self) -> u8 {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 0,
            Self::Int16 | Self::Uint16 | Self::Float16 => 1,
            Self::Int32 | Self::Uint32 | Self::Float32 => 2,
            Self::Float64 => 3,
        }
    }
}

fn link(enc: &mut X86_64Encoder, site: BranchSite, target: usize) -> Result<()> {
    enc.patch_rel32(site, target)
        .map(|_| ())
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))
}

fn link_err(e: super::x86_64::LinkError) -> CompileError {
    CompileError::Refused(RefusalReason::Link(e))
}

fn slot_disp(index: usize) -> Result<i32> {
    index
        .checked_mul(8)
        .and_then(|bytes| i32::try_from(bytes).ok())
        .ok_or(CompileError::Refused(RefusalReason::FrameOffsetOverflow))
}

fn load_vreg(enc: &mut X86_64Encoder, vreg: VirtualRegister, dst: Gpr) -> Result<()> {
    match vreg {
        VirtualRegister::Local(index) => enc.movq_mr(slot_disp(index as usize)?, Gpr::Rbx, dst),
        VirtualRegister::Argument(offset) => {
            enc.movq_mr(slot_disp(offset as usize)?, Gpr::Rbp, dst);
        }
        VirtualRegister::Constant(index) => enc.movq_mr(slot_disp(index as usize)?, Gpr::R12, dst),
    }
    Ok(())
}

/// `shl rdx, count` (`REX.W C1 /4 ib`).
fn shl_rdx(enc: &mut X86_64Encoder, count: u8) {
    if count != 0 {
        enc.append_raw_verified_fast_path(&[0x48, 0xC1, 0xE2, count]);
    }
}

/// The checks every access makes before it looks at an element: the entry has a table, and the
/// base register holds the cell word of one of its descriptors. Leaves the table in `rdi` and
/// the descriptor in `r8`.
fn guard_cell(
    enc: &mut X86_64Encoder,
    base: VirtualRegister,
    guards: &mut Vec<BranchSite>,
) -> Result<()> {
    load_vreg(enc, base, Gpr::Rsi)?;
    enc.movq_mr(CTX_TYPED_PTR_OFFSET, Gpr::R15, Gpr::Rdi);
    enc.testq_rr(Gpr::Rdi, Gpr::Rdi);
    guards.push(enc.je_rel32());
    enc.movq_mr(DESCRIPTOR_COUNT, Gpr::Rdi, Gpr::Rcx);
    enc.movq_rr(Gpr::Rdi, Gpr::R8);
    enc.addq_ir(FIRST_DESCRIPTOR, Gpr::R8);
    let scan = enc.len();
    enc.movq_mr(D_CELL, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rsi);
    let found = enc.je_rel32();
    enc.addq_ir(DESCRIPTOR_STRIDE, Gpr::R8);
    enc.decq_r(Gpr::Rcx);
    let again = enc.jne_rel32();
    link(enc, again, scan)?;
    guards.push(enc.jmp_rel32());
    let here = enc.len();
    link(enc, found, here)
}

/// The constants of `WTF::convertFloat64ToFloat16`, as the host's `f64_to_f16_bits` has them.
const HALF_INFINITY_AND_NAN_INFIMUM: u64 = (1023 + 16) << 52;
const HALF_MIN_NORMAL: u64 = (1023 - 14) << 52;
const HALF_DENORMAL_MAGIC: u64 = ((1023 - 14) + (52 - 10)) << 52;
const HALF_REBIAS_AND_ROUND: u64 =
    (15u64.wrapping_sub(1023) << 52).wrapping_add((1 << ((52 - 10) - 1)) - 1);
const DOUBLE_INFINITY: u64 = 2047 << 52;

/// Rounds the double whose bits are in `rax` to the bits of a half precision float in `rax`,
/// round to nearest and ties to even, with the same steps as the host. Uses `rcx`, `r9`,
/// `xmm0` and `xmm1`.
///
/// The sign is kept in `r9` and the magnitude rounded by one of three ways: a magnitude of
/// 2^16 or more is an infinity or a NaN (`0x7c00`, `0x7e00`); one below the smallest half
/// normal is added to 2^28 (a power of two chosen so the hardware add rounds it to a multiple
/// of 2^-24 in the low bits, ties to even, and a subnormal result needs no other work); and any
/// other is rebased in place, the rounding bias carrying into the exponent as it must.
fn emit_double_to_half(enc: &mut X86_64Encoder) -> Result<()> {
    enc.movq_rr(Gpr::Rax, Gpr::R9);
    // shr r9, 48
    enc.append_raw_verified_fast_path(&[0x49, 0xC1, 0xE9, 48]);
    enc.andl_ir(0x8000, Gpr::R9);
    // shl rax, 1; shr rax, 1 clears the sign
    enc.append_raw_verified_fast_path(&[0x48, 0xD1, 0xE0, 0x48, 0xD1, 0xE8]);

    enc.movq_i64r(HALF_INFINITY_AND_NAN_INFIMUM, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    let big = enc.jae_rel32();
    enc.movq_i64r(HALF_MIN_NORMAL, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    let small = enc.jb_rel32();

    // A normal number: add the low bit of the half mantissa and the rebias-and-round constant,
    // then drop the 42 bits the half does not keep.
    enc.movq_rr(Gpr::Rax, Gpr::Rcx);
    // shr rcx, 42
    enc.append_raw_verified_fast_path(&[0x48, 0xC1, 0xE9, 42]);
    enc.andl_ir(1, Gpr::Rcx);
    enc.addq_rr(Gpr::Rcx, Gpr::Rax);
    enc.movq_i64r(HALF_REBIAS_AND_ROUND, Gpr::Rcx);
    enc.addq_rr(Gpr::Rcx, Gpr::Rax);
    // shr rax, 42
    enc.append_raw_verified_fast_path(&[0x48, 0xC1, 0xE8, 42]);
    let normal_done = enc.jmp_rel32();

    let big_at = enc.len();
    link(enc, big, big_at)?;
    enc.movq_i64r(DOUBLE_INFINITY, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    let nan = enc.ja_rel32();
    enc.movl_i32r(0x7C00, Gpr::Rax);
    let infinity_done = enc.jmp_rel32();
    let nan_at = enc.len();
    link(enc, nan, nan_at)?;
    enc.movl_i32r(0x7E00, Gpr::Rax);
    let nan_done = enc.jmp_rel32();

    let small_at = enc.len();
    link(enc, small, small_at)?;
    enc.movq_gpr_xmm(Gpr::Rax, Xmm::Xmm0);
    enc.movq_i64r(HALF_DENORMAL_MAGIC, Gpr::Rcx);
    enc.movq_gpr_xmm(Gpr::Rcx, Xmm::Xmm1);
    enc.addsd_rr(Xmm::Xmm1, Xmm::Xmm0);
    enc.movq_xmm_gpr(Xmm::Xmm0, Gpr::Rax);
    enc.subq_rr(Gpr::Rcx, Gpr::Rax);
    // movzx eax, ax
    enc.append_raw_verified_fast_path(&[0x0F, 0xB7, 0xC0]);

    let joined = enc.len();
    for site in [normal_done, infinity_done, nan_done] {
        link(enc, site, joined)?;
    }
    enc.orq_rr(Gpr::R9, Gpr::Rax);
    Ok(())
}

/// The steps of [`emit_double_to_half`] in Rust, for the tests to check against the host's
/// conversion over every case that matters without running any script.
#[cfg(test)]
fn model_double_to_half(value: u64) -> u16 {
    let sign = ((value >> 48) & 0x8000) as u16;
    let magnitude = value << 1 >> 1;
    let bits = if magnitude >= HALF_INFINITY_AND_NAN_INFIMUM {
        if magnitude > DOUBLE_INFINITY {
            0x7E00
        } else {
            0x7C00
        }
    } else if magnitude < HALF_MIN_NORMAL {
        let rounded = f64::from_bits(magnitude) + f64::from_bits(HALF_DENORMAL_MAGIC);
        (rounded.to_bits().wrapping_sub(HALF_DENORMAL_MAGIC) & 0xFFFF) as u16
    } else {
        let odd = (magnitude >> 42) & 1;
        (magnitude
            .wrapping_add(odd)
            .wrapping_add(HALF_REBIAS_AND_ROUND)
            >> 42) as u16
    };
    bits | sign
}

/// Decodes the half precision float in the low 16 bits of `rax` to the boxed Number in `rax`.
///
/// The sign is moved to bit 63. A zero stays a zero; a subnormal is its significand times 2^-24,
/// exact in a double; a normal number or an infinity or NaN has its exponent and significand
/// moved into place (`h << 42`) and the exponent re-biased by 1008, or by 2016 for 31, which is
/// the all-ones exponent of a double. Boxing purifies a NaN as it does for every Number.
fn emit_half_to_double(enc: &mut X86_64Encoder) -> Result<()> {
    enc.movl_rr(Gpr::Rax, Gpr::Rcx);
    enc.andl_ir(0x8000, Gpr::Rcx);
    // shl rcx, 48
    enc.append_raw_verified_fast_path(&[0x48, 0xC1, 0xE1, 48]);
    enc.andl_ir(0x7FFF, Gpr::Rax);
    enc.testl_rr(Gpr::Rax, Gpr::Rax);
    let zero = enc.je_rel32();
    enc.movl_rr(Gpr::Rax, Gpr::Rdx);
    enc.shrl_i8r(10, Gpr::Rdx);
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let subnormal = enc.je_rel32();
    enc.cmpl_ir(31, Gpr::Rdx);
    let special = enc.je_rel32();
    // shl rax, 42
    enc.append_raw_verified_fast_path(&[0x48, 0xC1, 0xE0, 42]);
    enc.movq_i64r(1008u64 << 52, Gpr::Rdx);
    enc.addq_rr(Gpr::Rdx, Gpr::Rax);
    let normal_done = enc.jmp_rel32();

    let special_at = enc.len();
    link(enc, special, special_at)?;
    enc.append_raw_verified_fast_path(&[0x48, 0xC1, 0xE0, 42]);
    enc.movq_i64r(2016u64 << 52, Gpr::Rdx);
    enc.addq_rr(Gpr::Rdx, Gpr::Rax);
    let special_done = enc.jmp_rel32();

    let subnormal_at = enc.len();
    link(enc, subnormal, subnormal_at)?;
    enc.cvtsi2sd_rr(Gpr::Rax, Xmm::Xmm0);
    enc.movq_i64r(0x3E70_0000_0000_0000, Gpr::Rdx);
    enc.movq_gpr_xmm(Gpr::Rdx, Xmm::Xmm1);
    enc.mulsd_rr(Xmm::Xmm1, Xmm::Xmm0);
    enc.movq_xmm_gpr(Xmm::Xmm0, Gpr::Rax);
    let subnormal_done = enc.jmp_rel32();

    let zero_at = enc.len();
    link(enc, zero, zero_at)?;
    // rax is already zero
    let joined = enc.len();
    for site in [normal_done, special_done, subnormal_done] {
        link(enc, site, joined)?;
    }
    enc.orq_rr(Gpr::Rcx, Gpr::Rax);
    enc.movq_gpr_xmm(Gpr::Rax, Xmm::Xmm0);
    enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
        .map_err(link_err)
}

/// Takes the key in `rdx` (an Int32, already known) to its slot in the window, or leaves when it
/// is not inside the window: the window is a copy of part of the view, so an index outside it is
/// the host's. The absolute index is recorded first, as the descriptor's hint, and the one it
/// replaces as the one before, which is how the next entry learns where the loop is working, how
/// far it reaches and how far it steps. Leaves the slot in `rdx`.
///
/// A dense window's slot is the index less the first index. A window of runs holds one element of
/// every `D_PITCH` from `D_FIRST`, so the slot is the quotient of that distance by the pitch, and
/// an index that is not a whole number of pitches from the first, or is before it, or is past the
/// last run, is outside. The division is 32 bits wide, and a distance that does not fit 32 bits
/// is outside before it is made. Uses `rax`, `rcx` and `rdx`.
fn guard_window(enc: &mut X86_64Encoder, guards: &mut Vec<BranchSite>) -> Result<()> {
    enc.movl_rr(Gpr::Rdx, Gpr::Rdx);
    enc.movq_mr(D_HINT, Gpr::R8, Gpr::Rax);
    enc.movq_rm(Gpr::Rax, D_PREV, Gpr::R8);
    enc.movq_rm(Gpr::Rdx, D_HINT, Gpr::R8);
    enc.movq_mr(D_FIRST, Gpr::R8, Gpr::Rax);
    enc.subq_rr(Gpr::Rax, Gpr::Rdx);
    enc.movq_mr(D_PITCH, Gpr::R8, Gpr::Rcx);
    enc.testq_rr(Gpr::Rcx, Gpr::Rcx);
    let runs = enc.jne_rel32();
    enc.movq_mr(D_COUNT, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdx);
    guards.push(enc.jae_rel32());
    let counted = enc.jmp_rel32();

    let strided = enc.len();
    link(enc, runs, strided)?;
    // shr rax, 32 after a copy of the distance: anything left is a distance 32 bits do not hold,
    // which includes an index before the first, the subtraction having wrapped.
    enc.movq_rr(Gpr::Rdx, Gpr::Rax);
    enc.append_raw_verified_fast_path(&[0x48, 0xC1, 0xE8, 32]);
    guards.push(enc.jne_rel32());
    // eax = distance, edx = 0, div ecx: eax = the run, edx = how far past it.
    enc.movl_rr(Gpr::Rdx, Gpr::Rax);
    enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
    enc.append_raw_verified_fast_path(&[0xF7, 0xF1]);
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    guards.push(enc.jne_rel32());
    enc.movl_rr(Gpr::Rax, Gpr::Rdx);
    enc.movq_mr(D_COUNT, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdx);
    guards.push(enc.jae_rel32());

    let inside = enc.len();
    link(enc, counted, inside)?;
    // inc qword [r8 + D_USES]: the window answered one more access.
    let [a, b, c, d] = D_USES.to_le_bytes();
    enc.append_raw_verified_fast_path(&[0x49, 0xFF, 0x80, a, b, c, d]);
    Ok(())
}

/// Widens the range of window-relative indices stored to, `[lo, hi)`, to take in the index in
/// `rdx`, which is kept. Done before the value is checked, so a store that then leaves has
/// claimed an index it did not write: the host writes back bytes the image still holds as the
/// buffer has them, which changes nothing.
fn note_store(enc: &mut X86_64Encoder) -> Result<()> {
    enc.movq_mr(D_DIRTY_LO, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdx);
    let lower = enc.jae_rel32();
    enc.movq_rm(Gpr::Rdx, D_DIRTY_LO, Gpr::R8);
    let after_lo = enc.len();
    link(enc, lower, after_lo)?;
    enc.movq_rr(Gpr::Rdx, Gpr::Rax);
    enc.addq_ir(1, Gpr::Rax);
    enc.movq_mr(D_DIRTY_HI, Gpr::R8, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    let higher = enc.jbe_rel32();
    enc.movq_rm(Gpr::Rax, D_DIRTY_HI, Gpr::R8);
    let after_hi = enc.len();
    link(enc, higher, after_hi)
}

/// Counts the access, charges its instruction and writes `rax` to `dst`.
fn finish(enc: &mut X86_64Encoder, counter: i32, dst: Option<u32>) -> Result<()> {
    enc.movq_mr(counter, Gpr::Rdi, Gpr::Rcx);
    enc.addq_ir(1, Gpr::Rcx);
    enc.movq_rm(Gpr::Rcx, counter, Gpr::Rdi);
    enc.decq_r(Gpr::R13);
    if let Some(dst) = dst {
        enc.movq_rm(Gpr::Rax, slot_disp(dst as usize)?, Gpr::Rbx);
    }
    Ok(())
}

/// The branches that leave the fast path of `dst = base[key]` or `dst = base.length` (and the
/// other two members), or none when the instruction has no typed fast path. The constant key
/// decides which: a member name is a member read, another string is an ordinary property.
pub(super) fn emit_get_site(
    enc: &mut X86_64Encoder,
    plan: &mut TypedPlan,
    constants: &[RuntimeValue],
    base: VirtualRegister,
    key: VirtualRegister,
    dst: u32,
) -> Result<Vec<BranchSite>> {
    if let VirtualRegister::Constant(index) = key
        && let Some(units) = constants
            .get(index as usize)
            .and_then(RuntimeValue::as_utf16)
    {
        return match ViewMember::named(units) {
            Some(member) => emit_member(enc, plan, base, member, dst),
            None => Ok(Vec::new()),
        };
    }
    emit_load(enc, plan, base, key, dst)
}

/// The branches that leave the fast path of `base[key] = value`, or none when the key is a
/// constant string and so names an ordinary property.
pub(super) fn emit_put_site(
    enc: &mut X86_64Encoder,
    plan: &mut TypedPlan,
    constants: &[RuntimeValue],
    base: VirtualRegister,
    key: VirtualRegister,
    value: VirtualRegister,
) -> Result<Vec<BranchSite>> {
    if let VirtualRegister::Constant(index) = key
        && constants
            .get(index as usize)
            .and_then(RuntimeValue::as_utf16)
            .is_some()
    {
        return Ok(Vec::new());
    }
    emit_store(enc, plan, base, key, value)
}

/// Guard that `key` holds a boxed Int32 or `-0.0`, normalizing `-0.0` to boxed `Int32(0)`.
/// `ToPropertyKey(-0.0)` is `"0"`, identical to `ToPropertyKey(0)`.
fn guard_index_key(
    enc: &mut X86_64Encoder,
    key: Gpr,
    scratch: Gpr,
    guards: &mut Vec<BranchSite>,
) -> Result<()> {
    let not_int32 = enc.branch_if_not_int32(key, Gpr::R14);
    let ok_int32 = enc.jmp_rel32();
    let check_neg_zero = enc.len();
    link(enc, not_int32, check_neg_zero)?;
    enc.movq_i64r(ValueBits::from_number_purified(-0.0).raw(), scratch);
    enc.cmpq_rr(scratch, key);
    guards.push(enc.jne_rel32());
    enc.movq_rr(Gpr::R14, key);
    let done = enc.len();
    link(enc, ok_int32, done)
}

/// `dst = base[key]` for an array in a window.
pub(super) fn emit_load(
    enc: &mut X86_64Encoder,
    plan: &mut TypedPlan,
    base: VirtualRegister,
    key: VirtualRegister,
    dst: u32,
) -> Result<Vec<BranchSite>> {
    if matches!(base, VirtualRegister::Constant(_)) {
        return Ok(Vec::new());
    }
    plan.use_site(None);
    let mut guards = Vec::new();
    load_vreg(enc, key, Gpr::Rdx)?;
    guard_cell(enc, base, &mut guards)?;
    guard_index_key(enc, Gpr::Rdx, Gpr::Rax, &mut guards)?;
    // Any Int32 key < 0 or >= view.length is an out-of-bounds canonical numeric index on a live
    // TypedArray: ECMA-262 IntegerIndexedElementGet returns `undefined` without walking the
    // prototype chain or disturbing window placement hints.
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let neg_oob = enc.js_rel32();
    enc.movl_rr(Gpr::Rdx, Gpr::Rdx);
    enc.movq_mr(D_LENGTH, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdx);
    let high_oob = enc.jae_rel32();
    guard_window(enc, &mut guards)?;
    enc.movq_mr(D_DATA, Gpr::R8, Gpr::Rsi);
    enc.movq_mr(D_KIND, Gpr::R8, Gpr::Rcx);

    let mut done = Vec::new();
    for kind in LOAD_ORDER {
        enc.cmpq_ir(kind as i32, Gpr::Rcx);
        let next = enc.jne_rel32();
        shl_rdx(enc, kind.shift());
        enc.addq_rr(Gpr::Rdx, Gpr::Rsi);
        match kind {
            Kind::Int8 => enc.append_raw_verified_fast_path(&[0x0F, 0xBE, 0x06]),
            Kind::Uint8 | Kind::Uint8Clamped => {
                enc.append_raw_verified_fast_path(&[0x0F, 0xB6, 0x06]);
            }
            Kind::Int16 => enc.append_raw_verified_fast_path(&[0x0F, 0xBF, 0x06]),
            Kind::Uint16 | Kind::Float16 => enc.append_raw_verified_fast_path(&[0x0F, 0xB7, 0x06]),
            Kind::Int32 | Kind::Uint32 => enc.append_raw_verified_fast_path(&[0x8B, 0x06]),
            Kind::Float32 => {
                enc.append_raw_verified_fast_path(&[0xF3, 0x0F, 0x10, 0x06]);
                enc.append_raw_verified_fast_path(&[0xF3, 0x0F, 0x5A, 0xC0]);
            }
            Kind::Float64 => enc.append_raw_verified_fast_path(&[0xF2, 0x0F, 0x10, 0x06]),
        }
        match kind {
            Kind::Float32 | Kind::Float64 => {
                enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                    .map_err(link_err)?;
            }
            Kind::Float16 => emit_half_to_double(enc)?,
            Kind::Uint32 => {
                // Below 2^31 the element is an Int32. Above it, a double, which is the 64-bit
                // conversion of the zero-extended element, boxed the way the host boxes it.
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                let wide = enc.js_rel32();
                enc.orq_rr(Gpr::R14, Gpr::Rax);
                done.push(enc.jmp_rel32());
                let wide_at = enc.len();
                link(enc, wide, wide_at)?;
                // cvtsi2sd xmm0, rax
                enc.append_raw_verified_fast_path(&[0xF2, 0x48, 0x0F, 0x2A, 0xC0]);
                enc.box_number_purified(Xmm::Xmm0, Xmm::Xmm1, Gpr::Rax, Gpr::Rcx, Gpr::R14)
                    .map_err(link_err)?;
            }
            _ => enc.orq_rr(Gpr::R14, Gpr::Rax),
        }
        done.push(enc.jmp_rel32());
        let after = enc.len();
        link(enc, next, after)?;
    }
    // An element type the descriptor does not describe: not reachable for a descriptor the
    // host built, but the code that reads one must not run past what it knows.
    guards.push(enc.jmp_rel32());
    let oob_at = enc.len();
    link(enc, neg_oob, oob_at)?;
    link(enc, high_oob, oob_at)?;
    // Only answer OOB natively when the descriptor covers the whole view; partial sub-windows
    // keep leaving to the host so large-view stride/backoff policies remain exact.
    enc.movq_mr(D_COUNT, Gpr::R8, Gpr::Rax);
    enc.movq_mr(D_LENGTH, Gpr::R8, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    // inc qword [r8 + D_USES]: count the native OOB answer so mixed in-bounds/OOB sites stay hot.
    let [a, b, c, d] = D_USES.to_le_bytes();
    enc.append_raw_verified_fast_path(&[0x49, 0xFF, 0x80, a, b, c, d]);
    enc.movq_i64r(VALUE_UNDEFINED, Gpr::Rax);
    let end = enc.len();
    for site in done {
        link(enc, site, end)?;
    }
    finish(enc, COUNTER_LOADS, Some(dst))?;
    Ok(guards)
}

/// `base[key] = value` for an array in a window.
pub(super) fn emit_store(
    enc: &mut X86_64Encoder,
    plan: &mut TypedPlan,
    base: VirtualRegister,
    key: VirtualRegister,
    value: VirtualRegister,
) -> Result<Vec<BranchSite>> {
    if matches!(base, VirtualRegister::Constant(_)) {
        return Ok(Vec::new());
    }
    plan.use_site(None);
    let mut guards = Vec::new();
    load_vreg(enc, key, Gpr::Rdx)?;
    load_vreg(enc, value, Gpr::R9)?;
    guard_cell(enc, base, &mut guards)?;
    guard_index_key(enc, Gpr::Rdx, Gpr::Rax, &mut guards)?;
    // Out-of-bounds TypedArray store (`key < 0` or `key >= view.length`) is a side-effect-free
    // no-op in both sloppy and strict mode once `value` is confirmed to be a Number (so `ToNumber`
    // cannot invoke script or throw on BigInt/Symbol).
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let neg_oob = enc.js_rel32();
    enc.movl_rr(Gpr::Rdx, Gpr::Rdx);
    enc.movq_mr(D_LENGTH, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdx);
    let high_oob = enc.jae_rel32();
    guard_window(enc, &mut guards)?;
    note_store(enc)?;
    enc.movq_mr(D_DATA, Gpr::R8, Gpr::Rsi);
    enc.movq_mr(D_KIND, Gpr::R8, Gpr::Rcx);

    let mut done = Vec::new();
    for kind in LOAD_ORDER {
        enc.cmpq_ir(kind as i32, Gpr::Rcx);
        let next = enc.jne_rel32();
        match kind {
            Kind::Float64 | Kind::Float32 => {
                guards.push(
                    enc.extract_number_to_xmm(Gpr::R9, Gpr::Rax, Xmm::Xmm0, Gpr::R14)
                        .map_err(link_err)?,
                );
                if kind == Kind::Float32 {
                    enc.append_raw_verified_fast_path(&[0xF2, 0x0F, 0x5A, 0xC0]);
                }
                shl_rdx(enc, kind.shift());
                enc.addq_rr(Gpr::Rdx, Gpr::Rsi);
                if kind == Kind::Float32 {
                    enc.append_raw_verified_fast_path(&[0xF3, 0x0F, 0x11, 0x06]);
                } else {
                    enc.append_raw_verified_fast_path(&[0xF2, 0x0F, 0x11, 0x06]);
                }
            }
            Kind::Float16 => {
                // Any Number rounds to half precision as the host rounds it; a value that is
                // not a Number leaves, since converting it can run script.
                guards.push(
                    enc.extract_number_to_xmm(Gpr::R9, Gpr::Rax, Xmm::Xmm0, Gpr::R14)
                        .map_err(link_err)?,
                );
                enc.movq_xmm_gpr(Xmm::Xmm0, Gpr::Rax);
                emit_double_to_half(enc)?;
                shl_rdx(enc, kind.shift());
                enc.addq_rr(Gpr::Rdx, Gpr::Rsi);
                enc.append_raw_verified_fast_path(&[0x66, 0x89, 0x06]);
            }
            _ => {
                // An integer element takes an Int32 and keeps the bits its width holds, which
                // is `ToInt8`, `ToUint16` and the others for an Int32; Uint8Clamped clamps.
                guards.push(enc.branch_if_not_int32(Gpr::R9, Gpr::R14));
                enc.movl_rr(Gpr::R9, Gpr::Rax);
                if kind == Kind::Uint8Clamped {
                    enc.testl_rr(Gpr::Rax, Gpr::Rax);
                    let positive = enc.jns_rel32();
                    enc.xorl_rr(Gpr::Rax, Gpr::Rax);
                    let zeroed = enc.jmp_rel32();
                    let check = enc.len();
                    link(enc, positive, check)?;
                    enc.cmpl_ir(255, Gpr::Rax);
                    let fits = enc.jbe_rel32();
                    enc.movl_i32r(255, Gpr::Rax);
                    let clamped = enc.len();
                    link(enc, fits, clamped)?;
                    link(enc, zeroed, clamped)?;
                }
                shl_rdx(enc, kind.shift());
                enc.addq_rr(Gpr::Rdx, Gpr::Rsi);
                match kind.shift() {
                    0 => enc.append_raw_verified_fast_path(&[0x88, 0x06]),
                    1 => enc.append_raw_verified_fast_path(&[0x66, 0x89, 0x06]),
                    _ => enc.append_raw_verified_fast_path(&[0x89, 0x06]),
                }
            }
        }
        done.push(enc.jmp_rel32());
        let after = enc.len();
        link(enc, next, after)?;
    }
    guards.push(enc.jmp_rel32());
    let oob_at = enc.len();
    link(enc, neg_oob, oob_at)?;
    link(enc, high_oob, oob_at)?;
    enc.movq_mr(D_COUNT, Gpr::R8, Gpr::Rax);
    enc.movq_mr(D_LENGTH, Gpr::R8, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    guards.push(enc.branch_if_not_number(Gpr::R9, Gpr::R14));
    // inc qword [r8 + D_USES]: count the native OOB no-op store without marking any dirty range.
    let [a, b, c, d] = D_USES.to_le_bytes();
    enc.append_raw_verified_fast_path(&[0x49, 0xFF, 0x80, a, b, c, d]);
    let end = enc.len();
    for site in done {
        link(enc, site, end)?;
    }
    finish(enc, COUNTER_STORES, None)?;
    Ok(guards)
}

/// `dst = base.length`, `base.byteLength` or `base.byteOffset` for an array in a window whose
/// lookup the host found to reach the realm's own accessor when it built the descriptor.
pub(super) fn emit_member(
    enc: &mut X86_64Encoder,
    plan: &mut TypedPlan,
    base: VirtualRegister,
    member: ViewMember,
    dst: u32,
) -> Result<Vec<BranchSite>> {
    if matches!(base, VirtualRegister::Constant(_)) {
        return Ok(Vec::new());
    }
    plan.use_site(Some(member));
    let mut guards = Vec::new();
    guard_cell(enc, base, &mut guards)?;
    enc.movq_mr(D_MEMBERS, Gpr::R8, Gpr::Rax);
    enc.andq_ir(member_bit(member) as i32, Gpr::Rax);
    guards.push(enc.je_rel32());
    let field = match member {
        ViewMember::Length => D_LENGTH,
        ViewMember::ByteLength => D_BYTE_LENGTH,
        ViewMember::ByteOffset => D_BYTE_OFFSET,
    };
    enc.movq_mr(field, Gpr::R8, Gpr::Rax);
    enc.orq_rr(Gpr::R14, Gpr::Rax);
    finish(enc, COUNTER_MEMBERS, Some(dst))?;
    Ok(guards)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffers::{f16_to_f64, f64_to_f16_bits};

    fn check(bits: u64) {
        let value = f64::from_bits(bits);
        assert_eq!(
            model_double_to_half(bits),
            f64_to_f16_bits(value),
            "bits {bits:016x}"
        );
    }

    #[test]
    fn the_steps_agree_with_the_host_for_every_half_its_midpoints_and_their_neighbours() {
        for half in 0..=u16::MAX {
            let exact = f16_to_f64(half);
            if exact.is_nan() {
                continue;
            }
            let bits = exact.to_bits();
            // The value itself, and one double ulp either side of it.
            for near in [bits.wrapping_sub(1), bits, bits.wrapping_add(1)] {
                check(near);
            }
            // The midpoint with the next half up in magnitude, an exact tie, and its neighbours.
            let next = f16_to_f64(half.wrapping_add(1));
            if !next.is_nan()
                && half & 0x7FFF != 0x7FFF
                && (half >> 15) == (half.wrapping_add(1) >> 15)
            {
                let mid = ((exact + next) / 2.0).to_bits();
                for near in [mid.wrapping_sub(1), mid, mid.wrapping_add(1)] {
                    check(near);
                }
            }
        }
    }

    #[test]
    fn the_steps_agree_with_the_host_at_the_edges_of_the_double_range() {
        let patterns: [u64; 24] = [
            0,
            1 << 63,
            1,
            (1 << 63) | 1,
            0x000F_FFFF_FFFF_FFFF,
            0x0010_0000_0000_0000,
            // 2^-25, the largest value that rounds to zero, and the next double up
            0x3E60_0000_0000_0000,
            0x3E60_0000_0000_0001,
            // 2^-24, the smallest half subnormal, and 1.5 of it (a tie to even)
            0x3E70_0000_0000_0000,
            0x3E78_0000_0000_0000,
            // the largest subnormal half and the smallest normal one
            0x3F0F_F800_0000_0000,
            0x3F10_0000_0000_0000,
            // the largest half, the tie with 2^16 (rounds to infinity), and just below it
            0x40EF_FC00_0000_0000,
            0x40EF_FE00_0000_0000,
            0x40EF_FDFF_FFFF_FFFF,
            0x40F0_0000_0000_0000,
            0x7FEF_FFFF_FFFF_FFFF,
            DOUBLE_INFINITY,
            DOUBLE_INFINITY | 1 << 63,
            DOUBLE_INFINITY | 1,
            0x7FF8_0000_0000_0000,
            0xFFF8_0000_0000_0000,
            0x7FF0_0000_0000_0001,
            0xFFFF_FFFF_FFFF_FFFF,
        ];
        for bits in patterns {
            check(bits);
            check(bits ^ (1 << 63));
        }
    }

    #[test]
    fn the_steps_agree_with_the_host_over_a_spread_of_exponents_and_mantissas() {
        // Every exponent, with mantissas whose rounding bits are all zeros, all ones, a tie
        // and either side of one: 2,048 exponents of both signs, 8 mantissas each.
        let mantissas: [u64; 8] = [
            0,
            1,
            (1 << 41) - 1,
            1 << 41,
            (1 << 41) + 1,
            (1 << 42) | (1 << 41),
            (1 << 52) - 1,
            0x5_5555_5555_5555,
        ];
        for exponent in 0..2048u64 {
            for mantissa in mantissas {
                for sign in [0, 1 << 63] {
                    check(sign | exponent << 52 | mantissa);
                }
            }
        }
    }

    #[test]
    fn ties_go_to_even_and_a_negative_zero_stays_negative() {
        let tie = |bits: u64| model_double_to_half(bits);
        // 1 + 2^-11 is halfway between 1 and 1 + 2^-10: even is 1.
        assert_eq!(tie(0x3FF0_0200_0000_0000), 0x3C00);
        // 1 + 3 * 2^-11 is halfway between 1 + 2^-10 and 1 + 2^-9: even is the latter.
        assert_eq!(tie(0x3FF0_0600_0000_0000), 0x3C02);
        assert_eq!(tie(1 << 63), 0x8000);
        assert_eq!(tie(0x8000_0000_0000_0001), 0x8000);
        // 2^-25 ties to zero and 3 * 2^-25 ties to 2^-23.
        assert_eq!(tie(0x3E60_0000_0000_0000), 0);
        assert_eq!(tie(0x3E78_0000_0000_0000), 2);
    }
}
