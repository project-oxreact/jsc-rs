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
    COUNTER_LOADS, COUNTER_MEMBERS, COUNTER_STORES, D_BYTE_LENGTH, D_BYTE_OFFSET, D_CELL, D_DATA,
    D_DIRTY, D_KIND, D_LENGTH, D_MEMBERS, DESCRIPTOR_COUNT, DESCRIPTOR_STRIDE, FIRST_DESCRIPTOR,
    TypedPlan, member_bit,
};
use super::x86_64::{BranchSite, Gpr, X86_64Encoder, Xmm};
use super::{CompileError, RefusalReason, VirtualRegister};
use crate::interpreter::RuntimeValue;
use crate::interpreter::typed_access::ViewMember;

type Result<T> = std::result::Result<T, CompileError>;

/// Element kinds in the order generated code tests them, with the descriptor code of each.
const LOAD_ORDER: [Kind; 9] = [
    Kind::Float64,
    Kind::Int32,
    Kind::Uint8,
    Kind::Int16,
    Kind::Float32,
    Kind::Uint8Clamped,
    Kind::Uint16,
    Kind::Int8,
    Kind::Uint32,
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
}

impl Kind {
    /// `log2` of the element size.
    const fn shift(self) -> u8 {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 0,
            Self::Int16 | Self::Uint16 => 1,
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
    guards.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
    enc.movl_rr(Gpr::Rdx, Gpr::Rdx);
    enc.movq_mr(D_LENGTH, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdx);
    guards.push(enc.jae_rel32());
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
            Kind::Uint16 => enc.append_raw_verified_fast_path(&[0x0F, 0xB7, 0x06]),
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
            Kind::Uint32 => {
                // A value that does not fit an Int32 is a double, which the host boxes.
                enc.testl_rr(Gpr::Rax, Gpr::Rax);
                guards.push(enc.js_rel32());
                enc.orq_rr(Gpr::R14, Gpr::Rax);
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
    guards.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
    enc.movl_rr(Gpr::Rdx, Gpr::Rdx);
    enc.movq_mr(D_LENGTH, Gpr::R8, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdx);
    guards.push(enc.jae_rel32());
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
    let end = enc.len();
    for site in done {
        link(enc, site, end)?;
    }
    enc.movq_i32m(1, D_DIRTY, Gpr::R8);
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
