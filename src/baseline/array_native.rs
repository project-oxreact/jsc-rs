// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp
// See WEBKIT-LICENSES for complete original notices and terms.

//! Native reads of `array[index]` and `array.length` from the numeric copies of
//! [`super::array_frame`].
//!
//! JavaScriptCore's baseline `emit_op_get_by_val` loads an element inline when the base is a
//! cell whose indexing type the `ArrayProfile` has seen, the index is an int32 below the public
//! length, and the slot is not a hole, and sends everything else to a slow case that repeats
//! the access in the runtime. The same split is made here, with the copy in the place of the
//! butterfly: the base word must be the handle of a register whose array was copied into the
//! frame, the key must be an int32, and the index must be below the length of the copy.
//! Everything else, which includes every index at or past the end, every key that is not an
//! int32 and every base that was not copied, leaves before anything is read, so the code that
//! follows (the typed array fast path, and then the ordinary property handoff) does the
//! instruction exactly as it did before this module existed.
//!
//! A native read charges one instruction like the handoff it replaces, after the budget check
//! that stops before the instruction, so budgets and the point where a budget runs out are
//! exactly those of the handoff. It cannot throw, call, run a getter or allocate.
//!
//! Registers: the caller has the budget in `r13`, the number tag in `r14`, the locals base in
//! `rbx` and the constants base in `r12`. The code uses `rax`, `rcx`, `rdx`, `rsi` and `rdi`.

use super::array_frame::{self, GET_HITS, LENGTH_HITS, SLOTS};
use super::x86_64::{BranchSite, Gpr, X86_64Encoder};
use super::{CompileError, RefusalReason, VirtualRegister};

type Result<T> = std::result::Result<T, CompileError>;

/// Where the branches of a native read go.
pub(super) struct Branches {
    /// Taken when the read cannot be answered here, before anything was written.
    pub slow: Vec<BranchSite>,
    /// Taken after a read was answered: the instruction after the site.
    pub done: BranchSite,
}

fn link(enc: &mut X86_64Encoder, site: BranchSite, target: usize) -> Result<()> {
    enc.patch_rel32(site, target)
        .map(|_| ())
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))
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

/// With the base word in `base`, load the length of its copy into `rcx` and the offset of its
/// elements into `rdx`; branch to the slow list if no slot holds that handle.
fn emit_lookup(
    enc: &mut X86_64Encoder,
    constants: usize,
    base: Gpr,
    slow: &mut Vec<BranchSite>,
) -> Result<()> {
    let mut found = Vec::with_capacity(SLOTS);
    for slot in 0..SLOTS {
        let field = |field| slot_disp(array_frame::word_index(constants, slot, field));
        enc.movq_mr(field(0)?, Gpr::R12, Gpr::Rax);
        enc.cmpq_rr(Gpr::Rax, base);
        let next = enc.jne_rel32();
        enc.movq_mr(field(1)?, Gpr::R12, Gpr::Rcx);
        enc.movq_mr(field(2)?, Gpr::R12, Gpr::Rdx);
        found.push(enc.jmp_rel32());
        let here = enc.len();
        link(enc, next, here)?;
    }
    slow.push(enc.jmp_rel32());
    let here = enc.len();
    for site in found {
        link(enc, site, here)?;
    }
    Ok(())
}

/// Add one to the counter word at `index` of the descriptor.
fn emit_count(enc: &mut X86_64Encoder, constants: usize, index: usize) -> Result<()> {
    let disp = slot_disp(constants + index)?;
    enc.movq_mr(disp, Gpr::R12, Gpr::Rcx);
    enc.addq_ir(1, Gpr::Rcx);
    enc.movq_rm(Gpr::Rcx, disp, Gpr::R12);
    Ok(())
}

/// `dst = base[key]` from a copy, or a branch to the slow list.
pub(super) fn emit_element_read(
    enc: &mut X86_64Encoder,
    constants: usize,
    dst: u32,
    base: VirtualRegister,
    key: VirtualRegister,
) -> Result<Branches> {
    let mut slow = Vec::new();
    load_vreg(enc, base, Gpr::Rsi)?;
    load_vreg(enc, key, Gpr::Rdi)?;
    slow.push(enc.branch_if_not_int32(Gpr::Rdi, Gpr::R14));
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    // An index at or past the length is unsigned-above, and so is every negative int32.
    enc.cmpl_rr(Gpr::Rcx, Gpr::Rdi);
    slow.push(enc.jae_rel32());
    enc.movl_rr(Gpr::Rdi, Gpr::Rdi);
    for _ in 0..3 {
        enc.addq_rr(Gpr::Rdi, Gpr::Rdi);
    }
    enc.addq_rr(Gpr::Rdx, Gpr::Rdi);
    enc.addq_rr(Gpr::R12, Gpr::Rdi);
    enc.movq_mr(0, Gpr::Rdi, Gpr::Rax);
    enc.decq_r(Gpr::R13);
    enc.movq_rm(Gpr::Rax, slot_disp(dst as usize)?, Gpr::Rbx);
    emit_count(enc, constants, GET_HITS)?;
    let done = enc.jmp_rel32();
    Ok(Branches { slow, done })
}

/// `dst = base.length` from a copy, or a branch to the slow list.
pub(super) fn emit_length_read(
    enc: &mut X86_64Encoder,
    constants: usize,
    dst: u32,
    base: VirtualRegister,
) -> Result<Branches> {
    let mut slow = Vec::new();
    load_vreg(enc, base, Gpr::Rsi)?;
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    // The length is below the copy limit, so it is an int32 with its upper half clear.
    enc.box_int32(Gpr::Rcx, Gpr::Rax, Gpr::R14);
    enc.decq_r(Gpr::R13);
    enc.movq_rm(Gpr::Rax, slot_disp(dst as usize)?, Gpr::Rbx);
    emit_count(enc, constants, LENGTH_HITS)?;
    let done = enc.jmp_rel32();
    Ok(Branches { slow, done })
}

/// Link the slow branches of a read to `typed`, where the code that follows it begins, and
/// `done` to `after`, the offset just past that code.
pub(super) fn link_branches(
    enc: &mut X86_64Encoder,
    branches: Branches,
    typed: usize,
    after: usize,
) -> Result<()> {
    for site in branches.slow {
        link(enc, site, typed)?;
    }
    link(enc, branches.done, after)
}
