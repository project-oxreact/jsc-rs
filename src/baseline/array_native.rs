// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/JITPropertyAccess.cpp
// See WEBKIT-LICENSES for complete original notices and terms.

//! Native reads and writes of `array[index]` and `array.length` in the numeric copies of
//! [`super::array_frame`].
//!
//! JavaScriptCore's baseline `emit_op_get_by_val` loads an element inline when the base is a
//! cell whose indexing type the `ArrayProfile` has seen, the index is an int32 below the public
//! length, and the slot is not a hole, and sends everything else to a slow case that repeats
//! the access in the runtime; `emit_op_put_by_val` does the same for a store into existing
//! elements and for one at the end when the vector has room. The same split is made here, with
//! the copy in the place of the butterfly: the base word must be the handle of a register whose
//! array was copied into the frame, the key must be an int32, and the index must be below the
//! length of the copy (or, for a store that appends, equal to it with room left).
//! Everything else, which includes every other key, every base that was not copied, every value
//! that is not a number, every store the array's attributes or prototypes would treat
//! differently and every index past the end, leaves before anything is read or written, so the
//! code that follows (the typed array fast path, and then the ordinary property handoff) does
//! the instruction exactly as it did before this module existed.
//!
//! An access charges one instruction like the handoff it replaces, after the budget check
//! that stops before the instruction, so budgets and the point where a budget runs out are
//! exactly those of the handoff. It cannot throw, call, run a getter or allocate. A store
//! changes only the copy: the host gives it back to the array when native code leaves.
//!
//! Registers: the caller has the budget in `r13`, the number tag in `r14`, the locals base in
//! `rbx` and the constants base in `r12`. The code uses `rax`, `rcx`, `rdx`, `rsi`, `rdi`, `r8`
//! and `r9`.

use super::array_frame::{
    APPEND_HITS, FLAG_POP, FLAG_PUSH, FLAG_SHRINKABLE, FLAG_WRITABLE, GET_HITS, LENGTH_HITS,
    METHOD_HITS, POP_HITS, PUSH_HITS, R_CAPACITY, R_DIRTY_HI, R_DIRTY_LO, R_FLAGS, R_LENGTH,
    R_MIN_LENGTH, R_OFFSET, SHRINK_HITS, SLOT_BASE, SLOT_WORDS, SLOTS, STORE_HITS,
};
use super::x86_64::{BranchSite, Gpr, X86_64Encoder};
use super::{CompileError, RefusalReason, VirtualRegister};
use crate::values::{VALUE_FALSE, VALUE_UNDEFINED, ValueBits};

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

/// A field of the record in `r9`, as a displacement.
fn field(index: usize) -> Result<i32> {
    slot_disp(index)
}

/// With the base word in `base`, find the record of its copy and leave its address in `r9`;
/// branch to the slow list if no slot holds that handle.
fn emit_lookup(
    enc: &mut X86_64Encoder,
    constants: usize,
    base: Gpr,
    slow: &mut Vec<BranchSite>,
) -> Result<()> {
    let mut found = Vec::with_capacity(SLOTS);
    for slot in 0..SLOTS {
        let word = constants + SLOT_BASE + slot * SLOT_WORDS;
        enc.movq_mr(slot_disp(word)?, Gpr::R12, Gpr::Rax);
        enc.cmpq_rr(Gpr::Rax, base);
        let next = enc.jne_rel32();
        enc.movq_mr(slot_disp(word + 1)?, Gpr::R12, Gpr::R9);
        found.push(enc.jmp_rel32());
        let here = enc.len();
        link(enc, next, here)?;
    }
    slow.push(enc.jmp_rel32());
    let here = enc.len();
    for site in found {
        link(enc, site, here)?;
    }
    enc.addq_rr(Gpr::R12, Gpr::R9);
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

/// Leave the address of element `rdi` (an index already known to be in the copy or at its end)
/// in `rdx`, given the record in `r9`. Keeps the index, now zero-extended, in `rdi`.
fn emit_element_address(enc: &mut X86_64Encoder) -> Result<()> {
    enc.movl_rr(Gpr::Rdi, Gpr::Rdi);
    enc.movq_rr(Gpr::Rdi, Gpr::Rdx);
    for _ in 0..3 {
        enc.addq_rr(Gpr::Rdx, Gpr::Rdx);
    }
    enc.movq_mr(field(R_OFFSET)?, Gpr::R9, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::Rdx);
    enc.addq_rr(Gpr::R12, Gpr::Rdx);
    Ok(())
}

/// Guard that `rdi` holds a boxed Int32 or `-0.0` (normalized to `Int32(0)`).
fn emit_guard_index_key(enc: &mut X86_64Encoder, slow: &mut Vec<BranchSite>) -> Result<()> {
    let not_int32 = enc.branch_if_not_int32(Gpr::Rdi, Gpr::R14);
    let ok_int32 = enc.jmp_rel32();
    let check_neg_zero = enc.len();
    link(enc, not_int32, check_neg_zero)?;
    enc.movq_i64r(ValueBits::from_number_purified(-0.0).raw(), Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdi);
    slow.push(enc.jne_rel32());
    enc.movq_rr(Gpr::R14, Gpr::Rdi);
    let done = enc.len();
    link(enc, ok_int32, done)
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
    emit_guard_index_key(enc, &mut slow)?;
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    enc.movq_mr(field(R_LENGTH)?, Gpr::R9, Gpr::Rcx);
    // An index at or past the length is unsigned-above, and so is every negative int32.
    enc.cmpl_rr(Gpr::Rcx, Gpr::Rdi);
    slow.push(enc.jae_rel32());
    emit_element_address(enc)?;
    enc.movq_mr(0, Gpr::Rdx, Gpr::Rax);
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
    enc.movq_mr(field(R_LENGTH)?, Gpr::R9, Gpr::Rcx);
    // The length is below the copy limit, so it is an int32 with its upper half clear.
    enc.box_int32(Gpr::Rcx, Gpr::Rax, Gpr::R14);
    enc.decq_r(Gpr::R13);
    enc.movq_rm(Gpr::Rax, slot_disp(dst as usize)?, Gpr::Rbx);
    emit_count(enc, constants, LENGTH_HITS)?;
    let done = enc.jmp_rel32();
    Ok(Branches { slow, done })
}

/// Widen the range of indexes stored to, in the record in `r9`, to take in the index in `rdi`,
/// which is kept. Clobbers `rax` and `rcx`.
fn emit_note_store(enc: &mut X86_64Encoder) -> Result<()> {
    enc.movq_mr(field(R_DIRTY_LO)?, Gpr::R9, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::Rdi);
    let lower = enc.jae_rel32();
    enc.movq_rm(Gpr::Rdi, field(R_DIRTY_LO)?, Gpr::R9);
    let after_lo = enc.len();
    link(enc, lower, after_lo)?;
    enc.movq_rr(Gpr::Rdi, Gpr::Rax);
    enc.addq_ir(1, Gpr::Rax);
    enc.movq_mr(field(R_DIRTY_HI)?, Gpr::R9, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    let higher = enc.jbe_rel32();
    enc.movq_rm(Gpr::Rax, field(R_DIRTY_HI)?, Gpr::R9);
    let after_hi = enc.len();
    link(enc, higher, after_hi)
}

/// `base[key] = value` into a copy, or a branch to the slow list. An index below the length
/// replaces an element when every element of the array is writable; an index equal to the
/// length appends when the copy has room (which it has only for an array whose own store would
/// append). The value must be a Number.
pub(super) fn emit_element_store(
    enc: &mut X86_64Encoder,
    constants: usize,
    base: VirtualRegister,
    key: VirtualRegister,
    value: VirtualRegister,
) -> Result<Branches> {
    let mut slow = Vec::new();
    load_vreg(enc, base, Gpr::Rsi)?;
    load_vreg(enc, key, Gpr::Rdi)?;
    load_vreg(enc, value, Gpr::R8)?;
    emit_guard_index_key(enc, &mut slow)?;
    slow.push(enc.branch_if_not_number(Gpr::R8, Gpr::R14));
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    enc.movq_mr(field(R_LENGTH)?, Gpr::R9, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::Rdi);
    let inside = enc.jb_rel32();
    slow.push(enc.jne_rel32());

    // An append: the index is the length and the copy has room for one more element.
    enc.movq_mr(field(R_CAPACITY)?, Gpr::R9, Gpr::Rax);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    slow.push(enc.jae_rel32());
    emit_element_address(enc)?;
    enc.movq_rm(Gpr::R8, 0, Gpr::Rdx);
    enc.addq_ir(1, Gpr::Rcx);
    enc.movq_rm(Gpr::Rcx, field(R_LENGTH)?, Gpr::R9);
    emit_note_store(enc)?;
    emit_count(enc, constants, APPEND_HITS)?;
    let appended = enc.jmp_rel32();

    // A replacement: every element of the array is writable.
    let here = enc.len();
    link(enc, inside, here)?;
    enc.movq_mr(field(R_FLAGS)?, Gpr::R9, Gpr::Rax);
    enc.andl_ir(FLAG_WRITABLE as i32, Gpr::Rax);
    slow.push(enc.je_rel32());
    emit_element_address(enc)?;
    enc.movq_rm(Gpr::R8, 0, Gpr::Rdx);
    emit_note_store(enc)?;
    emit_count(enc, constants, STORE_HITS)?;
    let joined = enc.len();
    link(enc, appended, joined)?;
    enc.decq_r(Gpr::R13);
    let done = enc.jmp_rel32();
    Ok(Branches { slow, done })
}

/// `base.length = value` into a copy, or a branch to the slow list. The value must be an int32
/// not above the length, and every element of the array must be deletable.
pub(super) fn emit_length_store(
    enc: &mut X86_64Encoder,
    constants: usize,
    base: VirtualRegister,
    value: VirtualRegister,
) -> Result<Branches> {
    let mut slow = Vec::new();
    load_vreg(enc, base, Gpr::Rsi)?;
    load_vreg(enc, value, Gpr::R8)?;
    slow.push(enc.branch_if_not_int32(Gpr::R8, Gpr::R14));
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    enc.movq_mr(field(R_FLAGS)?, Gpr::R9, Gpr::Rax);
    enc.andl_ir(FLAG_SHRINKABLE as i32, Gpr::Rax);
    slow.push(enc.je_rel32());
    enc.movl_rr(Gpr::R8, Gpr::R8);
    enc.movq_mr(field(R_LENGTH)?, Gpr::R9, Gpr::Rcx);
    // A length above the current one makes holes; a negative one is a RangeError.
    enc.cmpl_rr(Gpr::Rcx, Gpr::R8);
    slow.push(enc.ja_rel32());
    enc.movq_rm(Gpr::R8, field(R_LENGTH)?, Gpr::R9);
    enc.movq_mr(field(R_MIN_LENGTH)?, Gpr::R9, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::R8);
    let kept = enc.jae_rel32();
    enc.movq_rm(Gpr::R8, field(R_MIN_LENGTH)?, Gpr::R9);
    let after = enc.len();
    link(enc, kept, after)?;
    enc.decq_r(Gpr::R13);
    emit_count(enc, constants, SHRINK_HITS)?;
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

/// The answer `false` to the question whether `push` or `pop` is a function of script, for a
/// receiver whose copy was found to have the original method, or a branch to the slow list.
pub(super) fn emit_method_check(
    enc: &mut X86_64Encoder,
    constants: usize,
    dst: u32,
    receiver: VirtualRegister,
    push: bool,
) -> Result<Branches> {
    let mut slow = Vec::new();
    load_vreg(enc, receiver, Gpr::Rsi)?;
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    emit_require_flag(enc, if push { FLAG_PUSH } else { FLAG_POP }, &mut slow)?;
    enc.movl_i32r(VALUE_FALSE as i32, Gpr::Rax);
    enc.decq_r(Gpr::R13);
    enc.movq_rm(Gpr::Rax, slot_disp(dst as usize)?, Gpr::Rbx);
    emit_count(enc, constants, METHOD_HITS)?;
    let done = enc.jmp_rel32();
    Ok(Branches { slow, done })
}

/// Branch to the slow list unless the record in `r9` has `flag`. Clobbers `rax`.
fn emit_require_flag(enc: &mut X86_64Encoder, flag: u64, slow: &mut Vec<BranchSite>) -> Result<()> {
    enc.movq_mr(field(R_FLAGS)?, Gpr::R9, Gpr::Rax);
    enc.andl_ir(flag as i32, Gpr::Rax);
    slow.push(enc.je_rel32());
    Ok(())
}

/// `dst = receiver.push(value)` in a copy that has room for one more number, or a branch to
/// the slow list before anything is written. The result is the new length.
pub(super) fn emit_push(
    enc: &mut X86_64Encoder,
    constants: usize,
    dst: u32,
    receiver: VirtualRegister,
    value: VirtualRegister,
) -> Result<Branches> {
    let mut slow = Vec::new();
    load_vreg(enc, receiver, Gpr::Rsi)?;
    load_vreg(enc, value, Gpr::R8)?;
    slow.push(enc.branch_if_not_number(Gpr::R8, Gpr::R14));
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    emit_require_flag(enc, FLAG_PUSH, &mut slow)?;
    enc.movq_mr(field(R_LENGTH)?, Gpr::R9, Gpr::Rcx);
    enc.movq_mr(field(R_CAPACITY)?, Gpr::R9, Gpr::Rax);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    slow.push(enc.jae_rel32());
    enc.movq_rr(Gpr::Rcx, Gpr::Rdi);
    emit_element_address(enc)?;
    enc.movq_rm(Gpr::R8, 0, Gpr::Rdx);
    enc.addq_ir(1, Gpr::Rcx);
    enc.movq_rm(Gpr::Rcx, field(R_LENGTH)?, Gpr::R9);
    emit_note_store(enc)?;
    // Noting the store used `rcx`: the new length is read back from the record.
    enc.movq_mr(field(R_LENGTH)?, Gpr::R9, Gpr::Rcx);
    enc.box_int32(Gpr::Rcx, Gpr::Rax, Gpr::R14);
    enc.decq_r(Gpr::R13);
    enc.movq_rm(Gpr::Rax, slot_disp(dst as usize)?, Gpr::Rbx);
    emit_count(enc, constants, PUSH_HITS)?;
    let done = enc.jmp_rel32();
    Ok(Branches { slow, done })
}

/// `dst = receiver.pop()` in a copy whose elements can all be deleted, or a branch to the slow
/// list before anything is written. An empty array answers `undefined` and stays as it is.
pub(super) fn emit_pop(
    enc: &mut X86_64Encoder,
    constants: usize,
    dst: u32,
    receiver: VirtualRegister,
) -> Result<Branches> {
    let mut slow = Vec::new();
    load_vreg(enc, receiver, Gpr::Rsi)?;
    emit_lookup(enc, constants, Gpr::Rsi, &mut slow)?;
    emit_require_flag(enc, FLAG_POP, &mut slow)?;
    emit_require_flag(enc, FLAG_SHRINKABLE, &mut slow)?;
    enc.movq_mr(field(R_LENGTH)?, Gpr::R9, Gpr::Rcx);
    enc.movl_i32r(VALUE_UNDEFINED as i32, Gpr::Rax);
    enc.testq_rr(Gpr::Rcx, Gpr::Rcx);
    let empty = enc.je_rel32();
    enc.subq_ir(1, Gpr::Rcx);
    enc.movq_rr(Gpr::Rcx, Gpr::Rdi);
    emit_element_address(enc)?;
    enc.movq_mr(0, Gpr::Rdx, Gpr::Rax);
    enc.movq_rm(Gpr::Rcx, field(R_LENGTH)?, Gpr::R9);
    enc.movq_mr(field(R_MIN_LENGTH)?, Gpr::R9, Gpr::Rdx);
    enc.cmpq_rr(Gpr::Rdx, Gpr::Rcx);
    let kept = enc.jae_rel32();
    enc.movq_rm(Gpr::Rcx, field(R_MIN_LENGTH)?, Gpr::R9);
    let after = enc.len();
    link(enc, kept, after)?;
    let here = enc.len();
    link(enc, empty, here)?;
    enc.decq_r(Gpr::R13);
    enc.movq_rm(Gpr::Rax, slot_disp(dst as usize)?, Gpr::Rbx);
    emit_count(enc, constants, POP_HITS)?;
    let done = enc.jmp_rel32();
    Ok(Branches { slow, done })
}
