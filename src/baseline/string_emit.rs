// SPDX-License-Identifier: BSD-3-Clause
//! Dedicated Baseline x86-64 code generators for guarded string operations.
//!
//! Emits strict-guard native fast paths over the read-only per-activation
//! string tables ([`super::string_fast_path::ActivationStringTables`]):
//! - primitive `s.length` for flat strings and ropes (`<= i32::MAX`)
//! - dynamic and constant `s[i]` UTF-16 extraction for flat strings (ASCII and
//!   cached non-ASCII UTF-16) and native-indexed ropes (O(log n) DAG traversal
//!   with zero flattening and zero new `unsafe`)
//!
//! Every guard miss (non-string cell, wrapper, out-of-range or negative index,
//! non-Int32 dynamic key, unindexed rope, or uncached UTF-16 unit) leaves the
//! pre-instruction budget untouched and jumps to the exact handoff trampoline.

use super::VirtualRegister;
use super::function::{
    CompileError, PendingBudget, PendingCall, PendingJump, PendingProperty, PendingSlow,
    RefusalReason, SlowExitReason, emit_budget_check, emit_load_vreg, emit_store_local,
};
use super::platform::{
    CTX_ASCII_BASE_OFFSET, CTX_CELL_DATA_PTR_OFFSET, CTX_CELLS_LEN_OFFSET, CTX_CELLS_PTR_OFFSET,
    CTX_EMPTY_STRING_WORD_OFFSET, CTX_ROPE_NODES_PTR_OFFSET, CTX_STRING_METHODS_PTR_OFFSET,
    CTX_UTF16_CACHE_PTR_OFFSET,
};
use super::string_fast_path::{
    DESC_KIND_CHAR_AT, DESC_KIND_CHAR_CODE_AT, DESC_KIND_CODE_POINT_AT, DESC_KIND_CONCAT,
    DESC_KIND_ENDS_WITH, DESC_KIND_FLAT_STRING, DESC_KIND_INCLUDES, DESC_KIND_INDEX_OF,
    DESC_KIND_ROPE_STRING, DESC_KIND_STARTS_WITH, DESC_KIND_SUBSTR, DESC_KIND_SUBSTRING,
    StringMethodSlot, UTF16_CACHE_SLOTS,
};
use super::x86_64::{BranchSite, Condition, Gpr, NUMBER_TAG, X86_64Encoder, Xmm};
use crate::interpreter::RuntimeValue;
use crate::values::{
    NOT_CELL_MASK, UNDEFINED_TAG, VALUE_FALSE, VALUE_NULL, VALUE_TRUE, VALUE_UNDEFINED, ValueBits,
};

/// Maximum UTF-16 code units compared natively in one Baseline string equality
/// or relational comparison before falling back to the interpreter's bounded
/// comparison (`HOST_STRING_LIMIT`).
pub(super) const NATIVE_STR_CMP_LIMIT: u32 = 4096;

/// Maximum UTF-16 needle length compared natively against a rope receiver in
/// `startsWith` / `endsWith` before falling back to the interpreter's chunked
/// rope comparison.
const NATIVE_ROPE_AFFIX_LIMIT: u32 = 64;

/// Maximum candidate start positions scanned natively in multi-unit `includes`
/// / `indexOf` before falling back to the interpreter's Horspool search.
const NATIVE_MULTI_FIND_SPAN_LIMIT: u32 = 512;

/// Maximum needle length scanned natively in multi-unit `includes` / `indexOf`.
const NATIVE_MULTI_FIND_NEEDLE_LIMIT: u32 = 64;

/// Maximum candidate start positions scanned natively in single-unit rope
/// `includes` / `indexOf` before falling back to bounded interpreter rope search.
const NATIVE_ROPE_FIND_SINGLE_LIMIT: u32 = 1024;

/// Maximum candidate start positions scanned natively in multi-unit rope
/// `includes` / `indexOf` before falling back to bounded interpreter rope search.
const NATIVE_ROPE_FIND_MULTI_LIMIT: u32 = 256;

/// Explicit maximum DAG descent hops permitted per rope leaf lookup in native
/// Baseline search before bailing out safely to the interpreter.
const NATIVE_ROPE_DESCEND_DEPTH_LIMIT: i32 = 64;

/// Comparison relation for native Baseline string-vs-string fast paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StringCompareKind {
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl StringCompareKind {
    pub(super) fn from_opcode_name(name: &str) -> Self {
        match name {
            "op_eq" | "op_stricteq" | "op_jeq" | "op_jstricteq" => Self::Equal,
            "op_neq" | "op_nstricteq" | "op_jneq" | "op_jnstricteq" => Self::NotEqual,
            "op_less" | "op_jless" | "op_jngreatereq" => Self::Less,
            "op_lesseq" | "op_jlesseq" | "op_jngreater" => Self::LessOrEqual,
            "op_greater" | "op_jgreater" | "op_jnlesseq" => Self::Greater,
            "op_greatereq" | "op_jgreatereq" | "op_jnless" => Self::GreaterOrEqual,
            _ => unreachable!("unexpected comparison opcode: {name}"),
        }
    }

    const fn condition(self) -> Condition {
        match self {
            Self::Equal => Condition::Equal,
            Self::NotEqual => Condition::NotEqual,
            Self::Less => Condition::Less,
            Self::LessOrEqual => Condition::LessOrEqual,
            Self::Greater => Condition::Greater,
            Self::GreaterOrEqual => Condition::GreaterOrEqual,
        }
    }

    const fn equal_result(self) -> bool {
        matches!(self, Self::Equal | Self::LessOrEqual | Self::GreaterOrEqual)
    }

    const fn is_equality(self) -> bool {
        matches!(self, Self::Equal | Self::NotEqual)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum NativeIndexKey {
    /// Canonical index already proven by the constant pool.
    Constant(u32),
    /// Canonical only when the register holds a non-negative Int32.
    Dynamic(VirtualRegister),
}

/// Whether `vreg` names a constant `"length"` string key.
pub(super) fn const_string_length_key(vreg: VirtualRegister, constants: &[RuntimeValue]) -> bool {
    vreg.constant_index()
        .and_then(|index| constants.get(index as usize))
        .and_then(RuntimeValue::as_utf16)
        .is_some_and(crate::interpreter::string_fast_path::is_string_length_key)
}

/// Whether `vreg` names one of the five hot `String.prototype` methods that
/// have per-activation pristine handle slots.
pub(super) fn const_string_method_slot(
    vreg: VirtualRegister,
    constants: &[RuntimeValue],
) -> Option<StringMethodSlot> {
    const CHAR_CODE_AT: &[u16] = &[
        b'c' as u16,
        b'h' as u16,
        b'a' as u16,
        b'r' as u16,
        b'C' as u16,
        b'o' as u16,
        b'd' as u16,
        b'e' as u16,
        b'A' as u16,
        b't' as u16,
    ];
    const CHAR_AT: &[u16] = &[
        b'c' as u16,
        b'h' as u16,
        b'a' as u16,
        b'r' as u16,
        b'A' as u16,
        b't' as u16,
    ];
    const CODE_POINT_AT: &[u16] = &[
        b'c' as u16,
        b'o' as u16,
        b'd' as u16,
        b'e' as u16,
        b'P' as u16,
        b'o' as u16,
        b'i' as u16,
        b'n' as u16,
        b't' as u16,
        b'A' as u16,
        b't' as u16,
    ];
    const STARTS_WITH: &[u16] = &[
        b's' as u16,
        b't' as u16,
        b'a' as u16,
        b'r' as u16,
        b't' as u16,
        b's' as u16,
        b'W' as u16,
        b'i' as u16,
        b't' as u16,
        b'h' as u16,
    ];
    const ENDS_WITH: &[u16] = &[
        b'e' as u16,
        b'n' as u16,
        b'd' as u16,
        b's' as u16,
        b'W' as u16,
        b'i' as u16,
        b't' as u16,
        b'h' as u16,
    ];
    const INCLUDES: &[u16] = &[
        b'i' as u16,
        b'n' as u16,
        b'c' as u16,
        b'l' as u16,
        b'u' as u16,
        b'd' as u16,
        b'e' as u16,
        b's' as u16,
    ];
    const INDEX_OF: &[u16] = &[
        b'i' as u16,
        b'n' as u16,
        b'd' as u16,
        b'e' as u16,
        b'x' as u16,
        b'O' as u16,
        b'f' as u16,
    ];
    const SUBSTRING: &[u16] = &[
        b's' as u16,
        b'u' as u16,
        b'b' as u16,
        b's' as u16,
        b't' as u16,
        b'r' as u16,
        b'i' as u16,
        b'n' as u16,
        b'g' as u16,
    ];
    const SUBSTR: &[u16] = &[
        b's' as u16,
        b'u' as u16,
        b'b' as u16,
        b's' as u16,
        b't' as u16,
        b'r' as u16,
    ];
    const CONCAT: &[u16] = &[
        b'c' as u16,
        b'o' as u16,
        b'n' as u16,
        b'c' as u16,
        b'a' as u16,
        b't' as u16,
    ];
    let units = vreg
        .constant_index()
        .and_then(|index| constants.get(index as usize))
        .and_then(RuntimeValue::as_utf16)?;
    match units {
        CHAR_CODE_AT => Some(StringMethodSlot::CharCodeAt),
        CHAR_AT => Some(StringMethodSlot::CharAt),
        CODE_POINT_AT => Some(StringMethodSlot::CodePointAt),
        STARTS_WITH => Some(StringMethodSlot::StartsWith),
        ENDS_WITH => Some(StringMethodSlot::EndsWith),
        INCLUDES => Some(StringMethodSlot::Includes),
        INDEX_OF => Some(StringMethodSlot::IndexOf),
        SUBSTRING => Some(StringMethodSlot::Substring),
        SUBSTR => Some(StringMethodSlot::Substr),
        CONCAT => Some(StringMethodSlot::Concat),
        _ => None,
    }
}

/// Classify an `op_get_by_val` key for the native string index fast path.
///
/// A constant string must be a canonical array index and a constant scalar must
/// be an exact non-negative integer, mirroring `ToString`. Dynamic keys keep an
/// Int32 guard so doubles, strings, symbols and objects all fall back.
pub(super) fn native_index_key(
    key: VirtualRegister,
    constants: &[RuntimeValue],
) -> Option<NativeIndexKey> {
    let Some(index) = key.constant_index() else {
        return Some(NativeIndexKey::Dynamic(key));
    };
    match constants.get(index as usize)? {
        RuntimeValue::String(units) => {
            crate::property::parse_array_index(units).map(NativeIndexKey::Constant)
        }
        RuntimeValue::Scalar(word) => {
            crate::interpreter::string_fast_path::scalar_array_index(*word)
                .and_then(|index| u32::try_from(index).ok())
                .map(NativeIndexKey::Constant)
        }
        _ => None,
    }
}

/// Emit a cell-handle verification and descriptor lookup for `cell_reg` (`Rax`).
///
/// On success:
/// - `R9` holds the validated 0-based handle index into `cells_ptr`/`cell_data_ptr`
/// - `Rsi` holds the 32-bit descriptor kind (`DESC_KIND_FLAT_STRING` or `DESC_KIND_ROPE_STRING`)
/// - `Rcx` holds the 32-bit UTF-16 length
///
/// Any non-cell, misaligned, out-of-range, or non-string handle jumps to `guards`.
/// Clobbers `Rcx`, `Rdx`, `Rsi`, `R8` and `R9`; `Rax` is preserved.
pub(super) fn emit_guard_string_cell(enc: &mut X86_64Encoder, guards: &mut Vec<BranchSite>) {
    // Reject immediates, empty/deleted words, and misaligned patterns.
    enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
    enc.testq_rr(Gpr::Rcx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.cmpq_ir(16, Gpr::Rax);
    guards.push(enc.jb_rel32());
    enc.movq_rr(Gpr::Rax, Gpr::Rdx);
    enc.andq_ir(7, Gpr::Rdx);
    guards.push(enc.jne_rel32());

    // Handle index = (word >> 3) - 2, bounds-checked against `cells_len`.
    enc.movl_rr(Gpr::Rax, Gpr::R8);
    enc.shrl_i8r(3, Gpr::R8);
    enc.subl_ir(2, Gpr::R8);
    enc.movq_mr(CTX_CELLS_LEN_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::R8);
    guards.push(enc.jae_rel32());
    enc.movq_rr(Gpr::R8, Gpr::R9);

    // Load 64-bit descriptor: high 32 bits = kind, low 32 bits = length.
    enc.movq_mr(CTX_CELLS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.shlq_i8r(3, Gpr::R8);
    enc.addq_rr(Gpr::Rcx, Gpr::R8);
    enc.movq_mr(0, Gpr::R8, Gpr::Rdx);

    enc.movq_rr(Gpr::Rdx, Gpr::Rsi);
    enc.shrq_i8r(32, Gpr::Rsi);
    enc.cmpl_ir(DESC_KIND_FLAT_STRING as i32, Gpr::Rsi);
    guards.push(enc.jb_rel32());
    enc.cmpl_ir(DESC_KIND_ROPE_STRING as i32, Gpr::Rsi);
    guards.push(enc.ja_rel32());

    // Low 32 bits = UTF-16 length (guaranteed <= i32::MAX by descriptor builder).
    enc.movl_rr(Gpr::Rdx, Gpr::Rcx);
}

/// Load a UTF-16 code unit from a validated flat string or native-indexed rope.
///
/// Preconditions:
/// - `Rsi` = `DESC_KIND_FLAT_STRING` (1) or `DESC_KIND_ROPE_STRING` (2)
/// - `R10` = `cell_data[handle_idx]` (`*const u16` for flat, or root node index / `u64::MAX` for rope)
/// - `Rdx` = unsigned 32-bit index, already verified `< len`
///
/// Output: `R11` holds the zero-extended 16-bit UTF-16 code unit (`0..=65535`).
/// Preserves `Rsi` and `Rdi`. Unindexed ropes push a miss branch into `guards`.
pub(super) fn emit_load_unit_flat_or_rope(
    enc: &mut X86_64Encoder,
    guards: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    enc.cmpl_ir(DESC_KIND_ROPE_STRING as i32, Gpr::Rsi);
    let to_rope = enc.je_rel32();

    // Flat string path: `*(u16*)(R10 + Rdx * 2)`.
    enc.movl_rr(Gpr::Rdx, Gpr::R11);
    enc.addq_rr(Gpr::R11, Gpr::R11);
    enc.addq_rr(Gpr::R10, Gpr::R11);
    enc.movzwl_mr(0, Gpr::R11, Gpr::R11);
    let done_flat = enc.jmp_rel32();

    // Native rope DAG descent: O(log n) with zero flattening.
    let rope_entry = enc.len();
    enc.patch_rel32(to_rope, rope_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Reject unindexed ropes (`u64::MAX` sentinel) or missing node table.
    enc.cmpq_ir(-1, Gpr::R10);
    guards.push(enc.je_rel32());
    enc.movq_mr(CTX_ROPE_NODES_PTR_OFFSET, Gpr::R15, Gpr::R8);
    enc.testq_rr(Gpr::R8, Gpr::R8);
    guards.push(enc.je_rel32());

    let loop_head = enc.len();
    // node_ptr = R8 + (R10 << 4)
    enc.movq_rr(Gpr::R10, Gpr::R9);
    enc.shlq_i8r(4, Gpr::R9);
    enc.addq_rr(Gpr::R8, Gpr::R9);
    // word0 in Rax, word1 in R11.
    enc.movq_mr(0, Gpr::R9, Gpr::Rax);
    enc.movq_mr(8, Gpr::R9, Gpr::R11);
    enc.movq_rr(Gpr::Rax, Gpr::Rcx);
    enc.andq_ir(1, Gpr::Rcx);
    enc.testq_rr(Gpr::Rcx, Gpr::Rcx);
    let to_leaf = enc.jne_rel32();

    // Concat node: word0 = left_len << 1, word1 = left_idx | (right_idx << 32).
    enc.shrq_i8r(1, Gpr::Rax);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rdx);
    let go_left = enc.jb_rel32();

    // Descend right: index -= left_len; node_idx = right_idx.
    enc.subl_rr(Gpr::Rax, Gpr::Rdx);
    enc.shrq_i8r(32, Gpr::R11);
    enc.movl_rr(Gpr::R11, Gpr::R10);
    let back_right = enc.jmp_rel32();
    enc.patch_rel32(back_right, loop_head)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Descend left: node_idx = left_idx.
    let left_offset = enc.len();
    enc.patch_rel32(go_left, left_offset)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movl_rr(Gpr::R11, Gpr::R10);
    let back_left = enc.jmp_rel32();
    enc.patch_rel32(back_left, loop_head)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Leaf node: word1 = *const u16, Rdx = offset within leaf.
    let leaf_offset = enc.len();
    enc.patch_rel32(to_leaf, leaf_offset)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movl_rr(Gpr::Rdx, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::Rax);
    enc.addq_rr(Gpr::R11, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rax, Gpr::R11);

    let after = enc.len();
    enc.patch_rel32(done_flat, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    Ok(())
}

/// Convert a 16-bit UTF-16 code unit in `R11` into a boxed single-unit string
/// cell word in `R10`, using the 128-entry ASCII table for `< 128` and the
/// 64-entry direct-mapped UTF-16 cache for `>= 128`.
///
/// Any uncached non-ASCII unit jumps to `guards`.
pub(super) fn emit_unit_to_single_char_word(
    enc: &mut X86_64Encoder,
    guards: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    enc.cmpl_ir(128, Gpr::R11);
    let to_utf16 = enc.jae_rel32();

    // ASCII cell word = (ascii_base + unit + 2) << 3.
    enc.movq_mr(CTX_ASCII_BASE_OFFSET, Gpr::R15, Gpr::R10);
    enc.addq_rr(Gpr::R11, Gpr::R10);
    enc.addq_ir(2, Gpr::R10);
    enc.shlq_i8r(3, Gpr::R10);
    let done_ascii = enc.jmp_rel32();

    // Direct-mapped 64-entry non-ASCII UTF-16 cache lookup:
    // entry = (cached_unit << 48) | cell_word.
    let utf16_entry = enc.len();
    enc.patch_rel32(to_utf16, utf16_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movq_mr(CTX_UTF16_CACHE_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.testq_rr(Gpr::Rcx, Gpr::Rcx);
    guards.push(enc.je_rel32());
    // Slot hash `(unit ^ (unit >> 7)) & 63` spreads high-byte Unicode blocks
    // (0x0100, 0xD800, 0xDC00, 0xDE00, etc.) across distinct slots.
    enc.movl_rr(Gpr::R11, Gpr::Rax);
    enc.movl_rr(Gpr::R11, Gpr::Rdx);
    enc.shrl_i8r(7, Gpr::Rdx);
    enc.xorl_rr(Gpr::Rdx, Gpr::Rax);
    enc.andl_ir((UTF16_CACHE_SLOTS - 1) as i32, Gpr::Rax);
    enc.shlq_i8r(3, Gpr::Rax);
    enc.addq_rr(Gpr::Rcx, Gpr::Rax);
    enc.movq_mr(0, Gpr::Rax, Gpr::R10);
    enc.movq_rr(Gpr::R10, Gpr::Rax);
    enc.shrq_i8r(48, Gpr::Rax);
    enc.cmpl_rr(Gpr::R11, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.shlq_i8r(16, Gpr::R10);
    enc.shrq_i8r(16, Gpr::R10);

    let after = enc.len();
    enc.patch_rel32(done_ascii, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    Ok(())
}

/// Emit a native code-unit read for a flat primitive string or native-indexed
/// rope, returning either an ASCII cached handle or a cached UTF-16 single-unit
/// handle without exiting to Rust.
///
/// Any non-string receiver, wrapper, out-of-range/negative index, non-Int32
/// dynamic key, unindexed rope, or uncached non-ASCII unit jumps cleanly to
/// the string handoff trampoline.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_string_index_fast_path(
    enc: &mut X86_64Encoder,
    base: VirtualRegister,
    dst_local: u32,
    key: NativeIndexKey,
    pc: usize,
    resume_pc: usize,
    pending_properties: &mut Vec<PendingProperty>,
) -> Result<(), CompileError> {
    emit_load_vreg(enc, base, Gpr::Rax)?;
    let mut guards = Vec::new();
    emit_guard_string_cell(enc, &mut guards);

    // Canonical index: a proven constant or a non-negative Int32 register.
    match key {
        NativeIndexKey::Constant(index) => enc.movl_i32r(index as i32, Gpr::Rdx),
        NativeIndexKey::Dynamic(register) => {
            emit_load_vreg(enc, register, Gpr::Rdx)?;
            guards.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
            enc.movl_rr(Gpr::Rdx, Gpr::Rdx);
        }
    }
    enc.cmpl_rr(Gpr::Rcx, Gpr::Rdx);
    guards.push(enc.jae_rel32());

    // Load `cell_data[handle_idx]` into `R10` (`*const u16` or rope root index).
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::Rcx, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::R10);

    emit_load_unit_flat_or_rope(enc, &mut guards)?;
    emit_unit_to_single_char_word(enc, &mut guards)?;

    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::R10, dst_local)?;
    let done = enc.jmp_rel32();

    let handoff_offset = enc.len();
    let handoff = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, handoff_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    pending_properties.push(PendingProperty {
        site: handoff,
        pc,
        resume_pc,
    });
    Ok(())
}

/// Emit a native `s.length` fast path for a primitive flat string or rope.
///
/// Every structural miss (immediate, out-of-range cell, non-string cell,
/// length above `i32::MAX`) jumps to the property-handoff trampoline so the
/// interpreter guard and its exact errors remain the fallback.
pub(super) fn emit_string_length_fast_path(
    enc: &mut X86_64Encoder,
    base: VirtualRegister,
    dst_local: u32,
    pc: usize,
    resume_pc: usize,
    pending_properties: &mut Vec<PendingProperty>,
) -> Result<(), CompileError> {
    emit_load_vreg(enc, base, Gpr::Rax)?;
    let mut guards = Vec::new();
    emit_guard_string_cell(enc, &mut guards);

    // `Rcx` holds the 32-bit length (verified <= i32::MAX by descriptor builder).
    enc.movl_rr(Gpr::Rcx, Gpr::Rax);
    enc.testl_rr(Gpr::Rax, Gpr::Rax);
    guards.push(enc.js_rel32());
    enc.movq_i64r(NUMBER_TAG, Gpr::Rcx);
    enc.orq_rr(Gpr::Rcx, Gpr::Rax);
    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::Rax, dst_local)?;
    let done = enc.jmp_rel32();

    let handoff_offset = enc.len();
    let handoff = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, handoff_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    pending_properties.push(PendingProperty {
        site: handoff,
        pc,
        resume_pc,
    });
    Ok(())
}

/// Core native x86-64 string-vs-string comparison producing `0` or `1` in `Rax`.
///
/// Fast paths:
/// 1. O(1) same-handle identity for both flat strings and ropes.
/// 2. O(1) length-mismatch short-circuit for `==`/`===`/`!=`/`!==` on both flat
///    strings and ropes.
/// 3. O(1) same-payload-pointer short-circuit for flat strings.
/// 4. Bounded native UTF-16 code-unit loop (`<= NATIVE_STR_CMP_LIMIT`) for flat
///    strings across Latin-1, BMP, supplementary pairs, and lone surrogates.
///
/// Any non-string operand, object/wrapper, mixed type, equal-length distinct
/// rope pair, or comparison exceeding `NATIVE_STR_CMP_LIMIT` jumps to
/// `not_handled` without touching `R13` (budget).
fn emit_string_compare_core(
    enc: &mut X86_64Encoder,
    kind: StringCompareKind,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    not_handled: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    emit_load_vreg(enc, lhs, Gpr::Rsi)?;
    emit_load_vreg(enc, rhs, Gpr::Rdx)?;

    // Verify both operands are synthetic cell words (`(w & NOT_CELL_MASK) == 0`,
    // `w >= 16`, `(w & 7) == 0`).
    enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
    enc.orq_rr(Gpr::Rdx, Gpr::Rax);
    enc.testq_rr(Gpr::Rcx, Gpr::Rax);
    not_handled.push(enc.jne_rel32());
    enc.cmpq_ir(16, Gpr::Rsi);
    not_handled.push(enc.jb_rel32());
    enc.cmpq_ir(16, Gpr::Rdx);
    not_handled.push(enc.jb_rel32());
    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
    enc.orq_rr(Gpr::Rdx, Gpr::Rax);
    enc.andq_ir(7, Gpr::Rax);
    not_handled.push(enc.jne_rel32());

    // Handle indices in R8 (lhs) and R9 (rhs), bounds-checked against cells_len.
    enc.movl_rr(Gpr::Rsi, Gpr::R8);
    enc.shrl_i8r(3, Gpr::R8);
    enc.subl_ir(2, Gpr::R8);
    enc.movl_rr(Gpr::Rdx, Gpr::R9);
    enc.shrl_i8r(3, Gpr::R9);
    enc.subl_ir(2, Gpr::R9);
    enc.movq_mr(CTX_CELLS_LEN_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::R8);
    not_handled.push(enc.jae_rel32());
    enc.cmpl_rr(Gpr::Rcx, Gpr::R9);
    not_handled.push(enc.jae_rel32());

    // Load 64-bit descriptors: lhs_desc in Rax, rhs_desc in Rdi.
    enc.movq_mr(CTX_CELLS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.movq_rr(Gpr::R8, Gpr::R10);
    enc.shlq_i8r(3, Gpr::R10);
    enc.addq_rr(Gpr::Rcx, Gpr::R10);
    enc.movq_mr(0, Gpr::R10, Gpr::Rax);

    enc.movq_rr(Gpr::R9, Gpr::R11);
    enc.shlq_i8r(3, Gpr::R11);
    enc.addq_rr(Gpr::Rcx, Gpr::R11);
    enc.movq_mr(0, Gpr::R11, Gpr::Rdi);

    // Require primitive string cells (`kind == 1 || kind == 2`) on both sides.
    enc.movq_rr(Gpr::Rax, Gpr::R10);
    enc.shrq_i8r(32, Gpr::R10);
    enc.cmpl_ir(DESC_KIND_FLAT_STRING as i32, Gpr::R10);
    not_handled.push(enc.jb_rel32());
    enc.cmpl_ir(DESC_KIND_ROPE_STRING as i32, Gpr::R10);
    not_handled.push(enc.ja_rel32());

    enc.movq_rr(Gpr::Rdi, Gpr::R11);
    enc.shrq_i8r(32, Gpr::R11);
    enc.cmpl_ir(DESC_KIND_FLAT_STRING as i32, Gpr::R11);
    not_handled.push(enc.jb_rel32());
    enc.cmpl_ir(DESC_KIND_ROPE_STRING as i32, Gpr::R11);
    not_handled.push(enc.ja_rel32());

    // Fast path 1: identical handle word (flat or rope) -> guaranteed equal.
    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
    let same_handle = enc.je_rel32();

    // Save kinds in Rsi/Rdx? No, extract lengths first into R10 (lhs) / R11 (rhs),
    // and check equality length mismatch while descriptors still hold kinds in Rax/Rdi.
    enc.movl_rr(Gpr::Rax, Gpr::R10);
    enc.movl_rr(Gpr::Rdi, Gpr::R11);

    let len_mismatch = if kind.is_equality() {
        enc.cmpl_rr(Gpr::R11, Gpr::R10);
        Some(enc.jne_rel32())
    } else {
        None
    };

    // Load rooted flat UTF-16 payload pointers (or unwrap single-leaf Node::Slice
    // ropes directly to their contiguous `*const u16` pointer) into Rsi (lhs)
    // and Rdx (rhs). Multi-leaf or unindexed ropes jump to `not_handled`.
    enc.shrq_i8r(32, Gpr::Rax);
    enc.shrq_i8r(32, Gpr::Rdi);
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.shlq_i8r(3, Gpr::R8);
    enc.addq_rr(Gpr::Rcx, Gpr::R8);
    enc.movq_mr(0, Gpr::R8, Gpr::Rsi);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::Rcx, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::Rdx);
    emit_unwrap_single_leaf_rope(enc, Gpr::Rax, Gpr::Rsi, Gpr::Rcx, Gpr::R8, not_handled)?;
    emit_unwrap_single_leaf_rope(enc, Gpr::Rdi, Gpr::Rdx, Gpr::Rcx, Gpr::R9, not_handled)?;

    // Fast path 3: identical flat Arc buffer pointer -> compare lengths directly.
    enc.cmpq_rr(Gpr::Rdx, Gpr::Rsi);
    let same_ptr = enc.je_rel32();

    // Compute min(lhs_len, rhs_len) in Rcx and check NATIVE_STR_CMP_LIMIT.
    enc.movl_rr(Gpr::R10, Gpr::Rcx);
    enc.cmpl_rr(Gpr::R11, Gpr::Rcx);
    let lhs_shorter = enc.jbe_rel32();
    enc.movl_rr(Gpr::R11, Gpr::Rcx);
    let have_min = enc.len();
    enc.patch_rel32(lhs_shorter, have_min)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    enc.cmpl_ir(NATIVE_STR_CMP_LIMIT as i32, Gpr::Rcx);
    not_handled.push(enc.ja_rel32());

    enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
    let empty_min = enc.je_rel32();

    // Bulk 4-unit (8-byte) skip loop: compares 4 UTF-16 code units per step
    // and drops into the 1-unit loop as soon as a chunk differs (preserving
    // exact first-differing code-unit order for relational comparisons) or
    // fewer than 4 code units remain.
    let bulk_loop = enc.len();
    enc.cmpl_ir(4, Gpr::Rcx);
    let to_tail = enc.jb_rel32();
    enc.movq_mr(0, Gpr::Rsi, Gpr::Rax);
    enc.movq_mr(0, Gpr::Rdx, Gpr::R8);
    enc.cmpq_rr(Gpr::R8, Gpr::Rax);
    let bulk_diff = enc.jne_rel32();
    enc.addq_ir(8, Gpr::Rsi);
    enc.addq_ir(8, Gpr::Rdx);
    enc.subl_ir(4, Gpr::Rcx);
    let bulk_next = enc.jmp_rel32();
    enc.patch_rel32(bulk_next, bulk_loop)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let tail_check = enc.len();
    enc.patch_rel32(to_tail, tail_check)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
    let bulk_done = enc.je_rel32();

    // Tight native UTF-16 code-unit loop (tail or first differing 4-unit chunk).
    let loop_head = enc.len();
    enc.patch_rel32(bulk_diff, loop_head)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movzwl_mr(0, Gpr::Rsi, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rdx, Gpr::R8);
    enc.cmpl_rr(Gpr::R8, Gpr::Rax);
    let unit_mismatch = enc.jne_rel32();
    enc.addq_ir(2, Gpr::Rsi);
    enc.addq_ir(2, Gpr::Rdx);
    enc.subl_ir(1, Gpr::Rcx);
    let loop_next = enc.jne_rel32();
    enc.patch_rel32(loop_next, loop_head)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Prefix matched: tie-break on UTF-16 lengths (`lhs_len` vs `rhs_len`).
    let compare_lengths = enc.len();
    enc.patch_rel32(same_ptr, compare_lengths)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(empty_min, compare_lengths)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(bulk_done, compare_lengths)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_rr(Gpr::R11, Gpr::R10);

    // Flags hold exact comparison of either differing code units or lengths.
    let materialize = enc.len();
    enc.patch_rel32(unit_mismatch, materialize)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.setcc_r(kind.condition(), Gpr::Rax);
    enc.movzbl_rr(Gpr::Rax, Gpr::Rax);
    let done_main = enc.jmp_rel32();

    // Same-handle result.
    let equal_offset = enc.len();
    enc.patch_rel32(same_handle, equal_offset)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    if kind.equal_result() {
        enc.movl_i32r(1, Gpr::Rax);
    } else {
        enc.xorl_rr(Gpr::Rax, Gpr::Rax);
    }
    let done_equal = enc.jmp_rel32();

    // Length-mismatch result (equality ops only).
    let done_mismatch = if let Some(site) = len_mismatch {
        let mismatch_offset = enc.len();
        enc.patch_rel32(site, mismatch_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        if kind == StringCompareKind::NotEqual {
            enc.movl_i32r(1, Gpr::Rax);
        } else {
            enc.xorl_rr(Gpr::Rax, Gpr::Rax);
        }
        Some(enc.jmp_rel32())
    } else {
        None
    };

    let after = enc.len();
    enc.patch_rel32(done_main, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(done_equal, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    if let Some(site) = done_mismatch {
        enc.patch_rel32(site, after)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    Ok(())
}

/// Emit a native guarded string-vs-string value comparison producing `0`/`1`
/// in `Rax`. On guard miss, jumps to `not_handled` with budget untouched.
pub(super) fn emit_string_compare_value(
    enc: &mut X86_64Encoder,
    kind: StringCompareKind,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    not_handled: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    emit_string_compare_core(enc, kind, lhs, rhs, not_handled)
}

/// Emit a native guarded string-vs-string compare-and-branch.
///
/// On a hit, decrements `R13` (exact 1 budget unit) and branches to `target_bc`
/// when the condition holds (falling through otherwise). On a guard miss,
/// jumps to `not_handled` with `R13` untouched.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_string_compare_branch(
    enc: &mut X86_64Encoder,
    kind: StringCompareKind,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    target_bc: usize,
    pending_jumps: &mut Vec<PendingJump>,
    not_handled: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    emit_string_compare_core(enc, kind, lhs, rhs, not_handled)?;
    enc.decq_r(Gpr::R13);
    enc.testl_rr(Gpr::Rax, Gpr::Rax);
    let taken = enc.jne_rel32();
    pending_jumps.push(PendingJump {
        site: taken,
        target_bc,
    });
    Ok(())
}

/// Emit a guarded native load of a pristine `String.prototype` method
/// (`charCodeAt`, `charAt`, `codePointAt`, `startsWith`, `includes`) from a
/// primitive string receiver without exiting to Rust.
///
/// The guard checks that `base` is a primitive flat string or rope (rejecting
/// `new String(...)` wrappers and ordinary objects) AND that the activation's
/// `string_methods[slot]` handle is non-zero (proving `String.prototype.<name>`
/// was verified pristine on entry/resume of this native activation). Any
/// mutation, deletion, accessor, or non-string receiver falls back cleanly to
/// the string handoff trampoline.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_string_method_load_fast_path(
    enc: &mut X86_64Encoder,
    base: VirtualRegister,
    dst_local: u32,
    slot: StringMethodSlot,
    pc: usize,
    resume_pc: usize,
    pending_properties: &mut Vec<PendingProperty>,
) -> Result<(), CompileError> {
    emit_load_vreg(enc, base, Gpr::Rax)?;
    let mut guards = Vec::new();
    emit_guard_string_cell(enc, &mut guards);

    enc.movq_mr(CTX_STRING_METHODS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.testq_rr(Gpr::Rcx, Gpr::Rcx);
    guards.push(enc.je_rel32());
    enc.movq_mr((slot as i32) * 8, Gpr::Rcx, Gpr::R10);
    enc.testq_rr(Gpr::R10, Gpr::R10);
    guards.push(enc.je_rel32());

    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::R10, dst_local)?;
    let done = enc.jmp_rel32();

    let handoff_offset = enc.len();
    let handoff = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, handoff_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    pending_properties.push(PendingProperty {
        site: handoff,
        pc,
        resume_pc,
    });
    Ok(())
}

/// Emit an inline optional Int32/`undefined`/`null` index load into `Rdx`
/// (32-bit signed Int32 in `Edx`, `0` when absent/`undefined`/`null`).
/// Any other argument type jumps to `guards`.
fn emit_load_optional_int32_index(
    enc: &mut X86_64Encoder,
    arg_local: Option<u32>,
    guards: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    let Some(slot) = arg_local else {
        enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
        return Ok(());
    };
    emit_load_vreg(enc, VirtualRegister::Local(slot), Gpr::Rdx)?;
    // `undefined` (10) and `null` (2) share `(word & !UNDEFINED_TAG) == VALUE_NULL`.
    enc.movq_rr(Gpr::Rdx, Gpr::Rax);
    enc.andq_ir(!(UNDEFINED_TAG as i32), Gpr::Rax);
    enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
    let is_nullish = enc.je_rel32();

    guards.push(enc.branch_if_not_int32(Gpr::Rdx, Gpr::R14));
    enc.movl_rr(Gpr::Rdx, Gpr::Rdx);
    let done = enc.jmp_rel32();

    let nullish_offset = enc.len();
    enc.patch_rel32(is_nullish, nullish_offset)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);

    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    Ok(())
}

/// Emit a guarded native x86-64 fast path for `op_call` invoking pristine
/// `String.prototype.charCodeAt`, `charAt`, `codePointAt` (0 or 1 arg) or
/// `startsWith`, `includes` (1 or 2 args).
///
/// Exact budget: charges 1 unit (matching interpreter `op_call` +
/// `try_string_method_call`) after all guards succeed. Any guard miss (mutated
/// callee, wrapper object, RegExp or object search arg, non-Int32 index/pos,
/// unindexed rope, uncached UTF-16 char for `charAt`, or string exceeding
/// native scan bounds) falls back cleanly to `CallHandoff` with exact pre-call
/// budget.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_string_call_fast_path(
    enc: &mut X86_64Encoder,
    dst_local: u32,
    callee: VirtualRegister,
    receiver_local: u32,
    arg0_local: Option<u32>,
    arg1_local: Option<u32>,
    pc: usize,
    resume_pc: usize,
    pending_budgets: &mut Vec<PendingBudget>,
    pending_calls: &mut Vec<PendingCall>,
    pending_strings: &mut Vec<PendingProperty>,
) -> Result<(), CompileError> {
    let allow_char = arg1_local.is_none();
    let allow_search = arg0_local.is_some();
    debug_assert!(allow_char || allow_search);

    emit_budget_check(enc, pc, pending_budgets);
    let mut guards = Vec::new();
    let mut commit_jumps = Vec::new();
    let mut deferred_handoffs = Vec::new();

    // 1. Guard callee is a synthetic cell tagged as a supported pristine
    //    String.prototype builtin (`3..=5` char*, `6..=9` search, `10..=11` slice, `12` concat).
    emit_load_vreg(enc, callee, Gpr::Rax)?;
    enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
    enc.testq_rr(Gpr::Rcx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.cmpq_ir(16, Gpr::Rax);
    guards.push(enc.jb_rel32());
    enc.movq_rr(Gpr::Rax, Gpr::Rdx);
    enc.andq_ir(7, Gpr::Rdx);
    guards.push(enc.jne_rel32());
    enc.movl_rr(Gpr::Rax, Gpr::R8);
    enc.shrl_i8r(3, Gpr::R8);
    enc.subl_ir(2, Gpr::R8);
    enc.movq_mr(CTX_CELLS_LEN_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::R8);
    guards.push(enc.jae_rel32());
    enc.movq_mr(CTX_CELLS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.shlq_i8r(3, Gpr::R8);
    enc.addq_rr(Gpr::Rcx, Gpr::R8);
    enc.movq_mr(0, Gpr::R8, Gpr::Rdi);
    enc.shrq_i8r(32, Gpr::Rdi);

    let min_kind = if allow_char {
        DESC_KIND_CHAR_CODE_AT
    } else {
        DESC_KIND_STARTS_WITH
    };
    enc.cmpl_ir(min_kind as i32, Gpr::Rdi);
    guards.push(enc.jb_rel32());
    enc.cmpl_ir(DESC_KIND_CONCAT as i32, Gpr::Rdi);
    guards.push(enc.ja_rel32());

    // Route `12` (`concat`) and `10..=11` (`substring` / `substr`) for 0, 1, or 2 args.
    enc.cmpl_ir(DESC_KIND_CONCAT as i32, Gpr::Rdi);
    let to_concat = enc.je_rel32();
    enc.cmpl_ir(DESC_KIND_SUBSTRING as i32, Gpr::Rdi);
    let to_slice = enc.jae_rel32();

    // Route `6..=9` (`startsWith` / `endsWith` / `includes` / `indexOf`) when `arg0` is present.
    let (to_affix, to_find) = if allow_search {
        enc.cmpl_ir(DESC_KIND_INCLUDES as i32, Gpr::Rdi);
        let find = enc.jae_rel32();
        let affix = if allow_char {
            enc.cmpl_ir(DESC_KIND_STARTS_WITH as i32, Gpr::Rdi);
            Some(enc.jae_rel32())
        } else {
            None
        };
        (affix, Some(find))
    } else {
        // 0-argument `startsWith()` / `endsWith()` / `includes()` / `indexOf()`
        // coerce missing `search` to `"undefined"` via CallHandoff.
        enc.cmpl_ir(DESC_KIND_STARTS_WITH as i32, Gpr::Rdi);
        guards.push(enc.jae_rel32());
        (None, None)
    };

    if allow_char {
        // 2. Guard receiver is a primitive flat string or rope (`R9 = handle_idx`,
        //    `Rsi = kind`, `Rcx = len`, `Rdi` preserved).
        emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
        emit_guard_string_cell(enc, &mut guards);

        // 3. Load optional Int32/undefined/null index into `Rdx`.
        emit_load_optional_int32_index(enc, arg0_local, &mut guards)?;

        // 4. Bounds check `index < len`.
        enc.cmpl_rr(Gpr::Rcx, Gpr::Rdx);
        let to_oob = enc.jae_rel32();

        // 5. In-bounds path: load `cell_data[R9]` into `R10` and extract UTF-16 unit in `R11`.
        enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
        enc.shlq_i8r(3, Gpr::R9);
        enc.addq_rr(Gpr::Rcx, Gpr::R9);
        enc.movq_mr(0, Gpr::R9, Gpr::R10);
        emit_load_unit_flat_or_rope(enc, &mut guards)?;

        // 5a. charCodeAt(i): box UTF-16 code unit (0..=65535) as Int32.
        enc.cmpl_ir(DESC_KIND_CHAR_CODE_AT as i32, Gpr::Rdi);
        let not_char_code_at = enc.jne_rel32();
        enc.movl_rr(Gpr::R11, Gpr::R10);
        enc.orq_rr(Gpr::R14, Gpr::R10);
        commit_jumps.push(enc.jmp_rel32());

        // 5b. charAt(i): convert UTF-16 code unit to cached ASCII/UTF-16 cell word.
        let check_char_at = enc.len();
        enc.patch_rel32(not_char_code_at, check_char_at)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.cmpl_ir(DESC_KIND_CHAR_AT as i32, Gpr::Rdi);
        let is_code_point_at = enc.jne_rel32();
        enc.movq_mr(CTX_EMPTY_STRING_WORD_OFFSET, Gpr::R15, Gpr::Rcx);
        enc.testq_rr(Gpr::Rcx, Gpr::Rcx);
        guards.push(enc.je_rel32());
        emit_unit_to_single_char_word(enc, &mut guards)?;
        commit_jumps.push(enc.jmp_rel32());

        // 5c. codePointAt(i): decode surrogate pair when `first` is in 0xD800..=0xDBFF.
        let cp_entry = enc.len();
        enc.patch_rel32(is_code_point_at, cp_entry)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.cmpl_ir(DESC_KIND_CODE_POINT_AT as i32, Gpr::Rdi);
        guards.push(enc.jne_rel32());
        enc.movl_rr(Gpr::R11, Gpr::Rax);
        enc.subl_ir(0xD800, Gpr::Rax);
        enc.cmpl_ir(0x3FF, Gpr::Rax);
        let cp_single_r11 = enc.ja_rel32();

        enc.movl_rr(Gpr::R11, Gpr::Rdi);
        emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
        enc.movl_rr(Gpr::Rax, Gpr::R8);
        enc.shrl_i8r(3, Gpr::R8);
        enc.subl_ir(2, Gpr::R8);
        enc.movq_mr(CTX_CELLS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
        enc.movq_rr(Gpr::R8, Gpr::R9);
        enc.shlq_i8r(3, Gpr::R9);
        enc.addq_rr(Gpr::Rcx, Gpr::R9);
        enc.movq_mr(0, Gpr::R9, Gpr::Rcx);
        enc.movl_rr(Gpr::Rcx, Gpr::Rcx);
        enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::R9);
        enc.shlq_i8r(3, Gpr::R8);
        enc.addq_rr(Gpr::R9, Gpr::R8);
        enc.movq_mr(0, Gpr::R8, Gpr::R10);

        emit_load_optional_int32_index(enc, arg0_local, &mut guards)?;
        enc.addl_ir(1, Gpr::Rdx);
        enc.cmpl_rr(Gpr::Rcx, Gpr::Rdx);
        let cp_lone_end = enc.jae_rel32();

        emit_load_unit_flat_or_rope(enc, &mut guards)?;
        enc.movl_rr(Gpr::R11, Gpr::Rax);
        enc.subl_ir(0xDC00, Gpr::Rax);
        enc.cmpl_ir(0x3FF, Gpr::Rax);
        let cp_lone_trail = enc.ja_rel32();

        enc.subl_ir(0xD800, Gpr::Rdi);
        enc.shll_i8r(10, Gpr::Rdi);
        enc.addl_rr(Gpr::Rax, Gpr::Rdi);
        enc.addl_ir(0x10000, Gpr::Rdi);
        enc.movl_rr(Gpr::Rdi, Gpr::R10);
        enc.orq_rr(Gpr::R14, Gpr::R10);
        commit_jumps.push(enc.jmp_rel32());

        let cp_single_rdi_off = enc.len();
        enc.patch_rel32(cp_lone_end, cp_single_rdi_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.patch_rel32(cp_lone_trail, cp_single_rdi_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.movl_rr(Gpr::Rdi, Gpr::R10);
        enc.orq_rr(Gpr::R14, Gpr::R10);
        commit_jumps.push(enc.jmp_rel32());

        let cp_single_r11_off = enc.len();
        enc.patch_rel32(cp_single_r11, cp_single_r11_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.movl_rr(Gpr::R11, Gpr::R10);
        enc.orq_rr(Gpr::R14, Gpr::R10);
        commit_jumps.push(enc.jmp_rel32());

        // 6. Out-of-bounds path for charCodeAt / charAt / codePointAt.
        let oob_offset = enc.len();
        enc.patch_rel32(to_oob, oob_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.cmpl_ir(DESC_KIND_CHAR_CODE_AT as i32, Gpr::Rdi);
        let oob_not_code = enc.jne_rel32();
        enc.movq_i64r(ValueBits::nan().raw(), Gpr::R10);
        commit_jumps.push(enc.jmp_rel32());

        let oob_char_at = enc.len();
        enc.patch_rel32(oob_not_code, oob_char_at)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.cmpl_ir(DESC_KIND_CHAR_AT as i32, Gpr::Rdi);
        let oob_code_point = enc.jne_rel32();
        enc.movq_mr(CTX_EMPTY_STRING_WORD_OFFSET, Gpr::R15, Gpr::R10);
        enc.testq_rr(Gpr::R10, Gpr::R10);
        guards.push(enc.je_rel32());
        commit_jumps.push(enc.jmp_rel32());

        let oob_cp_offset = enc.len();
        enc.patch_rel32(oob_code_point, oob_cp_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.movl_i32r(VALUE_UNDEFINED as i32, Gpr::R10);
        commit_jumps.push(enc.jmp_rel32());
    }

    if let Some(needle_local) = arg0_local {
        if let Some(site) = to_affix {
            let affix_entry = enc.len();
            enc.patch_rel32(site, affix_entry)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        emit_string_search_body(
            enc,
            receiver_local,
            needle_local,
            arg1_local,
            &mut guards,
            &mut commit_jumps,
        )?;

        if let Some(site) = to_find {
            let find_entry = enc.len();
            enc.patch_rel32(site, find_entry)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        emit_string_find_body(
            enc,
            receiver_local,
            needle_local,
            arg1_local,
            &mut guards,
            &mut commit_jumps,
        )?;
    }

    let slice_entry = enc.len();
    enc.patch_rel32(to_slice, slice_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    emit_string_slice_body(
        enc,
        receiver_local,
        arg0_local,
        arg1_local,
        &mut guards,
        &mut commit_jumps,
        &mut deferred_handoffs,
    )?;

    let concat_entry = enc.len();
    enc.patch_rel32(to_concat, concat_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    emit_string_concat_body(
        enc,
        receiver_local,
        arg0_local,
        arg1_local,
        &mut guards,
        &mut commit_jumps,
        &mut deferred_handoffs,
    )?;

    // 7. Commit: charge exact 1-unit op_call budget (matching interpreter
    //    try_string_method_call), store boxed result into `dst_local`, and
    //    continue natively.
    let commit_offset = enc.len();
    for site in commit_jumps {
        enc.patch_rel32(site, commit_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::R10, dst_local)?;
    let done = enc.jmp_rel32();

    // 8a. Validated deferred materialization (`substring`/`substr` multi-unit
    //     range or non-empty `concat`): hand off via `StringHandoff` (zero-copy
    //     `Node::Slice` / bounded `Rope`) and resume directly at `resume_pc`.
    if !deferred_handoffs.is_empty() {
        let deferred_offset = enc.len();
        let string_handoff = enc.jmp_rel32();
        for site in deferred_handoffs {
            enc.patch_rel32(site, deferred_offset)
                .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        }
        pending_strings.push(PendingProperty {
            site: string_handoff,
            pc,
            resume_pc,
        });
    }

    // 8b. Guard miss: hand off to the VM call dispatcher with untouched pre-call budget.
    let handoff_offset = enc.len();
    let handoff = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, handoff_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    pending_calls.push(PendingCall {
        site: handoff,
        pc,
        resume_pc,
    });
    Ok(())
}

/// Native x86-64 body for `String.prototype.includes` (`Rdi == 8`) and
/// `String.prototype.indexOf` (`Rdi == 9`) on flat strings, zero-copy
/// single-leaf `Node::Slice` ropes, and bounded multi-leaf `Node::Concat` ropes.
///
/// Guards both receiver and `search` as primitive strings (automatically
/// rejecting `RegExp`, objects with `Symbol.match`, wrappers, and Symbols to
/// `CallHandoff`), unwraps single-leaf sliced ropes directly to contiguous
/// pointers, and executes multi-leaf rope searches with an explicit DAG descent
/// depth bound (`<= 64`) and scan work bound (`<= 1024` single-unit, `<= 256`
/// multi-unit) without flattening or copying.
fn emit_string_find_body(
    enc: &mut X86_64Encoder,
    receiver_local: u32,
    needle_local: u32,
    pos_local: Option<u32>,
    guards: &mut Vec<BranchSite>,
    commit_jumps: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    // Guard receiver is a primitive flat string or native-indexed rope:
    // `R10 = hay_len`, `R11 = hay_ptr` (flat / single-leaf rope) or `rope_root_idx`,
    // `Rdi bit 16` marks multi-leaf rope mode (`0` = contiguous flat/slice pointer).
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R10);
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::R8);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::R8, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::R11);

    let mut hay_is_multi_rope = Vec::new();
    emit_unwrap_single_leaf_rope(
        enc,
        Gpr::Rsi,
        Gpr::R11,
        Gpr::R8,
        Gpr::R9,
        &mut hay_is_multi_rope,
    )?;
    let hay_contiguous_done = enc.jmp_rel32();

    let hay_multi_off = enc.len();
    for site in hay_is_multi_rope {
        enc.patch_rel32(site, hay_multi_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    // Reject unindexed ropes (`data == u64::MAX`) or missing rope node table.
    enc.cmpq_ir(-1, Gpr::R11);
    guards.push(enc.je_rel32());
    enc.movq_mr(CTX_ROPE_NODES_PTR_OFFSET, Gpr::R15, Gpr::R8);
    enc.testq_rr(Gpr::R8, Gpr::R8);
    guards.push(enc.je_rel32());
    enc.orl_ir(0x10000, Gpr::Rdi);

    let hay_ready_off = enc.len();
    enc.patch_rel32(hay_contiguous_done, hay_ready_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Guard search argument is a contiguous flat string or single-leaf sliced rope:
    // `R8 = needle_len`, `Rsi = needle_ptr`.
    emit_load_vreg(enc, VirtualRegister::Local(needle_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R8);
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::Rax);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::Rax, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::Rax);
    emit_unwrap_single_leaf_rope(enc, Gpr::Rsi, Gpr::Rax, Gpr::Rcx, Gpr::R9, guards)?;
    enc.movq_rr(Gpr::Rax, Gpr::Rsi);

    // Load and clamp optional Int32/`undefined`/`null` `pos` into `[0, hay_len]` in `Rdx`.
    emit_load_optional_int32_index(enc, pos_local, guards)?;
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let pos_nonneg = enc.jns_rel32();
    enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
    let pos_nonneg_off = enc.len();
    enc.patch_rel32(pos_nonneg, pos_nonneg_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_rr(Gpr::R10, Gpr::Rdx);
    let pos_le_len = enc.jbe_rel32();
    enc.movl_rr(Gpr::R10, Gpr::Rdx);
    let pos_clamped_off = enc.len();
    enc.patch_rel32(pos_le_len, pos_clamped_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let mut found_jumps = Vec::new();
    let mut miss_jumps = Vec::new();

    // Empty needle matches immediately at clamped `Rdx` (`pos`).
    enc.testl_rr(Gpr::R8, Gpr::R8);
    found_jumps.push(enc.je_rel32());

    // `avail = hay_len - pos` in `R10`; needle longer than `avail` misses.
    enc.subl_rr(Gpr::Rdx, Gpr::R10);
    enc.cmpl_rr(Gpr::R8, Gpr::R10);
    miss_jumps.push(enc.jb_rel32());

    // `span = avail - needle_len + 1` in `R10`.
    enc.subl_rr(Gpr::R8, Gpr::R10);
    enc.addl_ir(1, Gpr::R10);

    // Split multi-leaf rope receiver (`Rdi & 0x10000`) from contiguous flat/slice receiver.
    enc.movl_rr(Gpr::Rdi, Gpr::Rax);
    enc.andl_ir(0x10000, Gpr::Rax);
    let to_rope_find = enc.jne_rel32();

    // --- Contiguous flat or single-leaf sliced rope receiver ---
    enc.movl_rr(Gpr::Rdx, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::R11);

    enc.cmpl_ir(1, Gpr::R8);
    let to_multi = enc.jne_rel32();

    // Single-unit scan (`span <= NATIVE_STR_CMP_LIMIT`).
    enc.cmpl_ir(NATIVE_STR_CMP_LIMIT as i32, Gpr::R10);
    guards.push(enc.ja_rel32());
    enc.movzwl_mr(0, Gpr::Rsi, Gpr::Rax);
    let single_loop = enc.len();
    enc.movzwl_mr(0, Gpr::R11, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    found_jumps.push(enc.je_rel32());
    enc.addq_ir(2, Gpr::R11);
    enc.addl_ir(1, Gpr::Rdx);
    enc.subl_ir(1, Gpr::R10);
    let single_next = enc.jne_rel32();
    enc.patch_rel32(single_next, single_loop)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    miss_jumps.push(enc.jmp_rel32());

    // Multi-unit scan with first+last-unit pre-filter (`span <= 512`, `needle_len <= 64`).
    let multi_entry = enc.len();
    enc.patch_rel32(to_multi, multi_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_ir(NATIVE_MULTI_FIND_SPAN_LIMIT as i32, Gpr::R10);
    guards.push(enc.ja_rel32());
    enc.cmpl_ir(NATIVE_MULTI_FIND_NEEDLE_LIMIT as i32, Gpr::R8);
    guards.push(enc.ja_rel32());

    let outer_loop = enc.len();
    // Filter 1: first code unit.
    enc.movzwl_mr(0, Gpr::Rsi, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::R11, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    let outer_miss_first = enc.jne_rel32();

    // Filter 2: last code unit at byte offset `R9 = (needle_len - 1) * 2`.
    enc.movl_rr(Gpr::R8, Gpr::R9);
    enc.subl_ir(1, Gpr::R9);
    enc.addq_rr(Gpr::R9, Gpr::R9);
    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
    enc.addq_rr(Gpr::R9, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rax, Gpr::Rax);
    enc.movq_rr(Gpr::R11, Gpr::Rcx);
    enc.addq_rr(Gpr::R9, Gpr::Rcx);
    enc.movzwl_mr(0, Gpr::Rcx, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    let outer_miss_last = enc.jne_rel32();

    // 2-unit needle is fully matched once first and last units match.
    enc.cmpl_ir(2, Gpr::R8);
    found_jumps.push(enc.je_rel32());

    // Inner loop: verify middle units counting byte offset `R9` down by 2 to 0.
    let inner_loop = enc.len();
    enc.subq_ir(2, Gpr::R9);
    found_jumps.push(enc.je_rel32());
    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
    enc.addq_rr(Gpr::R9, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rax, Gpr::Rax);
    enc.movq_rr(Gpr::R11, Gpr::Rcx);
    enc.addq_rr(Gpr::R9, Gpr::Rcx);
    enc.movzwl_mr(0, Gpr::Rcx, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    let inner_miss = enc.jne_rel32();
    let inner_back = enc.jmp_rel32();
    enc.patch_rel32(inner_back, inner_loop)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let outer_advance = enc.len();
    enc.patch_rel32(outer_miss_first, outer_advance)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(outer_miss_last, outer_advance)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(inner_miss, outer_advance)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.addq_ir(2, Gpr::R11);
    enc.addl_ir(1, Gpr::Rdx);
    enc.subl_ir(1, Gpr::R10);
    let outer_next = enc.jne_rel32();
    enc.patch_rel32(outer_next, outer_loop)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    miss_jumps.push(enc.jmp_rel32());

    // --- Multi-leaf native-indexed rope receiver (`Xmm0` = kind, `Xmm1` = root_idx) ---
    let rope_find_entry = enc.len();
    enc.patch_rel32(to_rope_find, rope_find_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.andl_ir(0xFFFF, Gpr::Rdi);
    enc.movq_gpr_xmm(Gpr::Rdi, Xmm::Xmm0);
    enc.movq_gpr_xmm(Gpr::R11, Xmm::Xmm1);

    let mut rope_found_jumps = Vec::new();
    let mut rope_miss_jumps = Vec::new();

    enc.cmpl_ir(1, Gpr::R8);
    let to_rope_multi = enc.jne_rel32();

    // Single-unit rope scan (`span <= NATIVE_ROPE_FIND_SINGLE_LIMIT`, depth <= 64).
    enc.cmpl_ir(NATIVE_ROPE_FIND_SINGLE_LIMIT as i32, Gpr::R10);
    guards.push(enc.ja_rel32());
    let rope_single_outer = enc.len();
    emit_rope_descend_bounded(enc, Gpr::Rdx, guards)?;
    // `R11 = leaf_ptr + local * 2`, `Rdi = leaf_avail`.
    // `Rcx = min(leaf_avail, span)`.
    enc.movl_rr(Gpr::Rdi, Gpr::Rcx);
    enc.cmpl_rr(Gpr::R10, Gpr::Rcx);
    let rs_avail_le = enc.jbe_rel32();
    enc.movl_rr(Gpr::R10, Gpr::Rcx);
    let rs_avail_off = enc.len();
    enc.patch_rel32(rs_avail_le, rs_avail_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    enc.movzwl_mr(0, Gpr::Rsi, Gpr::R9);
    let rope_single_inner = enc.len();
    enc.movzwl_mr(0, Gpr::R11, Gpr::Rax);
    enc.cmpl_rr(Gpr::R9, Gpr::Rax);
    rope_found_jumps.push(enc.je_rel32());
    enc.addq_ir(2, Gpr::R11);
    enc.addl_ir(1, Gpr::Rdx);
    enc.subl_ir(1, Gpr::R10);
    enc.subl_ir(1, Gpr::Rcx);
    let rs_inner_next = enc.jne_rel32();
    enc.patch_rel32(rs_inner_next, rope_single_inner)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.testl_rr(Gpr::R10, Gpr::R10);
    rope_miss_jumps.push(enc.je_rel32());
    let rs_outer_back = enc.jmp_rel32();
    enc.patch_rel32(rs_outer_back, rope_single_outer)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Multi-unit rope scan (`span <= NATIVE_ROPE_FIND_MULTI_LIMIT`, `needle_len <= 64`, depth <= 64).
    let rope_multi_entry = enc.len();
    enc.patch_rel32(to_rope_multi, rope_multi_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_ir(NATIVE_ROPE_FIND_MULTI_LIMIT as i32, Gpr::R10);
    guards.push(enc.ja_rel32());
    enc.cmpl_ir(NATIVE_MULTI_FIND_NEEDLE_LIMIT as i32, Gpr::R8);
    guards.push(enc.ja_rel32());

    let rope_multi_outer = enc.len();
    emit_rope_descend_bounded(enc, Gpr::Rdx, guards)?;
    // `R11 = leaf_ptr + local * 2`, `Rdi = leaf_avail` (>= 1).
    let rope_multi_leaf_loop = enc.len();
    enc.movzwl_mr(0, Gpr::Rsi, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::R11, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    let rm_miss_first = enc.jne_rel32();

    // If `leaf_avail >= needle_len`, verify entire needle directly inside current leaf.
    enc.cmpl_rr(Gpr::R8, Gpr::Rdi);
    let rm_cross_leaf = enc.jb_rel32();

    enc.movl_rr(Gpr::R8, Gpr::R9);
    enc.subl_ir(1, Gpr::R9);
    enc.addq_rr(Gpr::R9, Gpr::R9);
    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
    enc.addq_rr(Gpr::R9, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rax, Gpr::Rax);
    enc.movq_rr(Gpr::R11, Gpr::Rcx);
    enc.addq_rr(Gpr::R9, Gpr::Rcx);
    enc.movzwl_mr(0, Gpr::Rcx, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    let rm_miss_last = enc.jne_rel32();

    enc.cmpl_ir(2, Gpr::R8);
    rope_found_jumps.push(enc.je_rel32());

    let rm_in_leaf = enc.len();
    enc.subq_ir(2, Gpr::R9);
    rope_found_jumps.push(enc.je_rel32());
    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
    enc.addq_rr(Gpr::R9, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rax, Gpr::Rax);
    enc.movq_rr(Gpr::R11, Gpr::Rcx);
    enc.addq_rr(Gpr::R9, Gpr::Rcx);
    enc.movzwl_mr(0, Gpr::Rcx, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    let rm_miss_mid = enc.jne_rel32();
    let rm_in_leaf_back = enc.jmp_rel32();
    enc.patch_rel32(rm_in_leaf_back, rm_in_leaf)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Cross-leaf verification: `Rdi < R8` (`needle[0]` already matched at `R11[0]`).
    let rm_cross_off = enc.len();
    enc.patch_rel32(rm_cross_leaf, rm_cross_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    // First verify remaining `Rdi - 1` units inside current leaf.
    enc.movl_rr(Gpr::Rdi, Gpr::R9);
    enc.subl_ir(1, Gpr::R9);
    enc.testl_rr(Gpr::R9, Gpr::R9);
    let rm_head_done = enc.je_rel32();
    enc.addq_rr(Gpr::R9, Gpr::R9);
    let rm_head_loop = enc.len();
    enc.movq_rr(Gpr::Rsi, Gpr::Rax);
    enc.addq_rr(Gpr::R9, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rax, Gpr::Rax);
    enc.movq_rr(Gpr::R11, Gpr::Rcx);
    enc.addq_rr(Gpr::R9, Gpr::Rcx);
    enc.movzwl_mr(0, Gpr::Rcx, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rax, Gpr::Rcx);
    let rm_miss_head = enc.jne_rel32();
    enc.subq_ir(2, Gpr::R9);
    let rm_head_next = enc.jne_rel32();
    enc.patch_rel32(rm_head_next, rm_head_loop)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let rm_head_done_off = enc.len();
    enc.patch_rel32(rm_head_done, rm_head_done_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Save outer scan state in `Xmm2..Xmm6` and verify `needle[Rdi..R8]` across
    // subsequent rope leaves without flattening.
    enc.movq_gpr_xmm(Gpr::R11, Xmm::Xmm2);
    enc.movq_gpr_xmm(Gpr::Rdi, Xmm::Xmm3);
    enc.movq_gpr_xmm(Gpr::Rdx, Xmm::Xmm4);
    enc.movq_gpr_xmm(Gpr::R10, Xmm::Xmm5);
    enc.movq_gpr_xmm(Gpr::Rsi, Xmm::Xmm6);

    // `R10 = needle_rem = R8 - Rdi`, `Rdx = next_hay_idx = Rdx + Rdi`, `Rsi = needle_ptr + Rdi * 2`.
    enc.movl_rr(Gpr::R8, Gpr::R10);
    enc.subl_rr(Gpr::Rdi, Gpr::R10);
    enc.addl_rr(Gpr::Rdi, Gpr::Rdx);
    enc.movq_rr(Gpr::Rdi, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::Rsi);

    let rm_cont_outer = enc.len();
    emit_rope_descend_bounded(enc, Gpr::Rdx, guards)?;
    // `R11 = cont_leaf_ptr`, `Rdi = cont_leaf_avail`. `Rcx = min(Rdi, R10)`.
    enc.movl_rr(Gpr::Rdi, Gpr::Rcx);
    enc.cmpl_rr(Gpr::R10, Gpr::Rcx);
    let rm_cont_le = enc.jbe_rel32();
    enc.movl_rr(Gpr::R10, Gpr::Rcx);
    let rm_cont_le_off = enc.len();
    enc.patch_rel32(rm_cont_le, rm_cont_le_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let rm_cont_inner = enc.len();
    enc.movzwl_mr(0, Gpr::R11, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rsi, Gpr::R9);
    enc.cmpl_rr(Gpr::R9, Gpr::Rax);
    let rm_cont_mismatch = enc.jne_rel32();
    enc.addq_ir(2, Gpr::R11);
    enc.addq_ir(2, Gpr::Rsi);
    enc.addl_ir(1, Gpr::Rdx);
    enc.subl_ir(1, Gpr::R10);
    enc.subl_ir(1, Gpr::Rcx);
    let rm_cont_inner_next = enc.jne_rel32();
    enc.patch_rel32(rm_cont_inner_next, rm_cont_inner)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.testl_rr(Gpr::R10, Gpr::R10);
    let rm_cont_more = enc.jne_rel32();
    enc.patch_rel32(rm_cont_more, rm_cont_outer)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Cross-leaf match succeeded: restore `Rdx` (start index) and jump to `rope_found`.
    enc.movq_xmm_gpr(Xmm::Xmm4, Gpr::Rdx);
    rope_found_jumps.push(enc.jmp_rel32());

    // Cross-leaf mismatch: restore outer scan state and advance.
    let rm_cont_mismatch_off = enc.len();
    enc.patch_rel32(rm_cont_mismatch, rm_cont_mismatch_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movq_xmm_gpr(Xmm::Xmm2, Gpr::R11);
    enc.movq_xmm_gpr(Xmm::Xmm3, Gpr::Rdi);
    enc.movq_xmm_gpr(Xmm::Xmm4, Gpr::Rdx);
    enc.movq_xmm_gpr(Xmm::Xmm5, Gpr::R10);
    enc.movq_xmm_gpr(Xmm::Xmm6, Gpr::Rsi);

    let rm_advance = enc.len();
    enc.patch_rel32(rm_miss_first, rm_advance)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(rm_miss_last, rm_advance)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(rm_miss_mid, rm_advance)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(rm_miss_head, rm_advance)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.addq_ir(2, Gpr::R11);
    enc.addl_ir(1, Gpr::Rdx);
    enc.subl_ir(1, Gpr::R10);
    rope_miss_jumps.push(enc.je_rel32());
    enc.subl_ir(1, Gpr::Rdi);
    let rm_leaf_next = enc.jne_rel32();
    enc.patch_rel32(rm_leaf_next, rope_multi_leaf_loop)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    let rm_outer_back = enc.jmp_rel32();
    enc.patch_rel32(rm_outer_back, rope_multi_outer)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let rope_found_off = enc.len();
    for site in rope_found_jumps {
        enc.patch_rel32(site, rope_found_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.movq_xmm_gpr(Xmm::Xmm0, Gpr::Rdi);
    found_jumps.push(enc.jmp_rel32());

    let rope_miss_off = enc.len();
    for site in rope_miss_jumps {
        enc.patch_rel32(site, rope_miss_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.movq_xmm_gpr(Xmm::Xmm0, Gpr::Rdi);
    miss_jumps.push(enc.jmp_rel32());

    // Match found (`Rdx` = exact match index).
    let found_off = enc.len();
    for site in found_jumps {
        enc.patch_rel32(site, found_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.andl_ir(0xFFFF, Gpr::Rdi);
    enc.cmpl_ir(DESC_KIND_INCLUDES as i32, Gpr::Rdi);
    let hit_index_of = enc.jne_rel32();
    enc.movl_i32r(VALUE_TRUE as i32, Gpr::R10);
    commit_jumps.push(enc.jmp_rel32());
    let hit_idx_off = enc.len();
    enc.patch_rel32(hit_index_of, hit_idx_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_ir(DESC_KIND_INDEX_OF as i32, Gpr::Rdi);
    guards.push(enc.jne_rel32());
    enc.movl_rr(Gpr::Rdx, Gpr::R10);
    enc.orq_rr(Gpr::R14, Gpr::R10);
    commit_jumps.push(enc.jmp_rel32());

    // Not found.
    let miss_off = enc.len();
    for site in miss_jumps {
        enc.patch_rel32(site, miss_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.andl_ir(0xFFFF, Gpr::Rdi);
    enc.cmpl_ir(DESC_KIND_INCLUDES as i32, Gpr::Rdi);
    let miss_index_of = enc.jne_rel32();
    enc.movl_i32r(VALUE_FALSE as i32, Gpr::R10);
    commit_jumps.push(enc.jmp_rel32());
    let miss_idx_off = enc.len();
    enc.patch_rel32(miss_index_of, miss_idx_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movl_i32r(-1, Gpr::R10);
    enc.orq_rr(Gpr::R14, Gpr::R10);
    commit_jumps.push(enc.jmp_rel32());
    Ok(())
}

/// If `kind_reg == DESC_KIND_FLAT_STRING`, leaves `data_reg` (`*const u16`)
/// unchanged. If `kind_reg == DESC_KIND_ROPE_STRING` and the rope is a single
/// leaf (`Node::Leaf` or zero-copy `Node::Slice`, `word0 & 1 == 1`), replaces
/// `data_reg` with its contiguous `*const u16` payload pointer. Otherwise jumps
/// to `not_contiguous`.
fn emit_unwrap_single_leaf_rope(
    enc: &mut X86_64Encoder,
    kind_reg: Gpr,
    data_reg: Gpr,
    scratch1: Gpr,
    scratch2: Gpr,
    not_contiguous: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    enc.cmpl_ir(DESC_KIND_FLAT_STRING as i32, kind_reg);
    let already_flat = enc.je_rel32();
    enc.cmpl_ir(DESC_KIND_ROPE_STRING as i32, kind_reg);
    not_contiguous.push(enc.jne_rel32());
    enc.cmpq_ir(-1, data_reg);
    not_contiguous.push(enc.je_rel32());
    enc.movq_mr(CTX_ROPE_NODES_PTR_OFFSET, Gpr::R15, scratch1);
    enc.testq_rr(scratch1, scratch1);
    not_contiguous.push(enc.je_rel32());
    enc.movq_rr(data_reg, scratch2);
    enc.shlq_i8r(4, scratch2);
    enc.addq_rr(scratch1, scratch2);
    enc.movq_mr(0, scratch2, scratch1);
    enc.andl_ir(1, scratch1);
    not_contiguous.push(enc.je_rel32());
    enc.movq_mr(8, scratch2, data_reg);
    let done = enc.len();
    enc.patch_rel32(already_flat, done)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    Ok(())
}

/// Bounded native rope DAG descent for `indexOf` / `includes`:
/// - Input: `Xmm1` = `rope_root_idx`, `pos_reg` = logical index (`< hay_len`),
///   `CTX_ROPE_NODES_PTR_OFFSET` verified non-null.
/// - Output: `R11 = leaf_ptr + local_offset * 2`, `Rdi = leaf_avail` (`>= 1`).
/// - Clobbers: `Rax`, `Rcx`, `R9`, `R11`, `Rdi`. Preserves `Rdx` (unless
///   `pos_reg` is overwritten — `pos_reg` is read-only), `R8`, `R10`, `Rsi`.
/// - Enforces an explicit descent depth limit (`<= NATIVE_ROPE_DESCEND_DEPTH_LIMIT`),
///   bailing out safely to `guards` if exceeded.
fn emit_rope_descend_bounded(
    enc: &mut X86_64Encoder,
    pos_reg: Gpr,
    guards: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    enc.movq_xmm_gpr(Xmm::Xmm1, Gpr::R9);
    enc.movl_rr(pos_reg, Gpr::R11);
    enc.movl_i32r(NATIVE_ROPE_DESCEND_DEPTH_LIMIT, Gpr::Rdi);

    let loop_top = enc.len();
    enc.subl_ir(1, Gpr::Rdi);
    guards.push(enc.js_rel32());
    enc.movq_mr(CTX_ROPE_NODES_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.movq_rr(Gpr::R9, Gpr::Rax);
    enc.shlq_i8r(4, Gpr::Rax);
    enc.addq_rr(Gpr::Rcx, Gpr::Rax);
    enc.movq_mr(0, Gpr::Rax, Gpr::Rcx);
    enc.movq_mr(8, Gpr::Rax, Gpr::Rax);
    enc.movl_rr(Gpr::Rcx, Gpr::R9);
    enc.andl_ir(1, Gpr::R9);
    let at_leaf = enc.jne_rel32();

    // Concat node: `Rcx = left_len << 1`, `Rax = left_idx | (right_idx << 32)`.
    enc.shrq_i8r(1, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::R11);
    let go_left = enc.jb_rel32();
    enc.subl_rr(Gpr::Rcx, Gpr::R11);
    enc.shrq_i8r(32, Gpr::Rax);
    enc.movl_rr(Gpr::Rax, Gpr::R9);
    let back_right = enc.jmp_rel32();
    enc.patch_rel32(back_right, loop_top)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let go_left_off = enc.len();
    enc.patch_rel32(go_left, go_left_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movl_rr(Gpr::Rax, Gpr::R9);
    let back_left = enc.jmp_rel32();
    enc.patch_rel32(back_left, loop_top)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Leaf reached: `Rcx = (leaf_len << 1) | 1`, `Rax = leaf_ptr`, `R11 = local_offset`.
    let at_leaf_off = enc.len();
    enc.patch_rel32(at_leaf, at_leaf_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.shrq_i8r(1, Gpr::Rcx);
    enc.movl_rr(Gpr::Rcx, Gpr::Rdi);
    enc.subl_rr(Gpr::R11, Gpr::Rdi);
    enc.addq_rr(Gpr::R11, Gpr::R11);
    enc.addq_rr(Gpr::Rax, Gpr::R11);
    Ok(())
}

/// Native x86-64 zero-copy fast path for `String.prototype.substring` (`Rdi == 10`)
/// and `String.prototype.substr` (`Rdi == 11`) on flat strings and native-indexed
/// ropes.
///
/// Handles empty slices (`""`), full-string identity slices (returns receiver
/// unchanged), and single-unit slices (ASCII table + UTF-16 cache, including
/// from native-indexed ropes) with zero allocations and zero copied bytes.
/// Multi-unit proper sub-slices fall back cleanly to `CallHandoff` (hitting
/// the guarded interpreter `try_string_method_call` fast path).
fn emit_string_slice_body(
    enc: &mut X86_64Encoder,
    receiver_local: u32,
    arg0_local: Option<u32>,
    arg1_local: Option<u32>,
    guards: &mut Vec<BranchSite>,
    commit_jumps: &mut Vec<BranchSite>,
    deferred_handoffs: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    // Guard receiver is a primitive flat string or rope (`R8 = len`).
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R8);

    enc.cmpl_ir(DESC_KIND_SUBSTR as i32, Gpr::Rdi);
    let to_substr = enc.je_rel32();

    // --- substring(start[, end]) -> `from` in `Rdx`, `to` in `R10` ---
    emit_load_optional_int32_index(enc, arg0_local, guards)?;
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let sub_s_nonneg = enc.jns_rel32();
    enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
    let sub_s_nonneg_off = enc.len();
    enc.patch_rel32(sub_s_nonneg, sub_s_nonneg_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_rr(Gpr::R8, Gpr::Rdx);
    let sub_s_le = enc.jbe_rel32();
    enc.movl_rr(Gpr::R8, Gpr::Rdx);
    let sub_s_done = enc.len();
    enc.patch_rel32(sub_s_le, sub_s_done)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    if let Some(end_reg) = arg1_local {
        emit_load_vreg(enc, VirtualRegister::Local(end_reg), Gpr::Rax)?;
        enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rax);
        let sub_e_undef = enc.je_rel32();
        enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
        let sub_e_null = enc.je_rel32();
        guards.push(enc.branch_if_not_int32(Gpr::Rax, Gpr::R14));
        enc.movl_rr(Gpr::Rax, Gpr::R10);
        enc.testl_rr(Gpr::R10, Gpr::R10);
        let sub_e_nonneg = enc.jns_rel32();
        enc.xorl_rr(Gpr::R10, Gpr::R10);
        let sub_e_nonneg_off = enc.len();
        enc.patch_rel32(sub_e_nonneg, sub_e_nonneg_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.cmpl_rr(Gpr::R8, Gpr::R10);
        let sub_e_le = enc.jbe_rel32();
        enc.movl_rr(Gpr::R8, Gpr::R10);
        let sub_e_int_done = enc.jmp_rel32();

        let sub_e_null_off = enc.len();
        enc.patch_rel32(sub_e_null, sub_e_null_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.xorl_rr(Gpr::R10, Gpr::R10);
        let sub_e_null_done = enc.jmp_rel32();

        let sub_e_undef_off = enc.len();
        enc.patch_rel32(sub_e_undef, sub_e_undef_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.movl_rr(Gpr::R8, Gpr::R10);

        let sub_e_done = enc.len();
        enc.patch_rel32(sub_e_le, sub_e_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.patch_rel32(sub_e_int_done, sub_e_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.patch_rel32(sub_e_null_done, sub_e_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    } else {
        enc.movl_rr(Gpr::R8, Gpr::R10);
    }

    // Swap if `from > to`.
    enc.cmpl_rr(Gpr::R10, Gpr::Rdx);
    let sub_ordered = enc.jbe_rel32();
    enc.movl_rr(Gpr::Rdx, Gpr::Rax);
    enc.movl_rr(Gpr::R10, Gpr::Rdx);
    enc.movl_rr(Gpr::Rax, Gpr::R10);
    let sub_ordered_off = enc.len();
    enc.patch_rel32(sub_ordered, sub_ordered_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    let sub_to_dispatch = enc.jmp_rel32();

    // --- substr(start[, length]) -> `from` in `Rdx`, `to` in `R10` ---
    let substr_entry = enc.len();
    enc.patch_rel32(to_substr, substr_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    emit_load_optional_int32_index(enc, arg0_local, guards)?;
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let sr_nonneg = enc.jns_rel32();
    // Negative start: `len + start` fits in signed i32 without wrap; clamp `< 0` to `0`.
    enc.addl_rr(Gpr::R8, Gpr::Rdx);
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let sr_adj_nonneg = enc.jns_rel32();
    enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
    let sr_adj_done = enc.jmp_rel32();

    let sr_nonneg_off = enc.len();
    enc.patch_rel32(sr_nonneg, sr_nonneg_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_rr(Gpr::R8, Gpr::Rdx);
    let sr_le = enc.jbe_rel32();
    enc.movl_rr(Gpr::R8, Gpr::Rdx);

    let sr_start_done = enc.len();
    enc.patch_rel32(sr_adj_nonneg, sr_start_done)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(sr_adj_done, sr_start_done)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(sr_le, sr_start_done)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // `avail = len - from` in `Rcx`.
    enc.movl_rr(Gpr::R8, Gpr::Rcx);
    enc.subl_rr(Gpr::Rdx, Gpr::Rcx);
    if let Some(len_reg) = arg1_local {
        emit_load_vreg(enc, VirtualRegister::Local(len_reg), Gpr::Rax)?;
        enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rax);
        let sr_l_undef = enc.je_rel32();
        enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
        let sr_l_null = enc.je_rel32();
        guards.push(enc.branch_if_not_int32(Gpr::Rax, Gpr::R14));
        enc.movl_rr(Gpr::Rax, Gpr::R10);
        enc.testl_rr(Gpr::R10, Gpr::R10);
        let sr_l_nonneg = enc.jns_rel32();
        enc.xorl_rr(Gpr::R10, Gpr::R10);
        let sr_l_nonneg_off = enc.len();
        enc.patch_rel32(sr_l_nonneg, sr_l_nonneg_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.cmpl_rr(Gpr::Rcx, Gpr::R10);
        let sr_l_le = enc.jbe_rel32();
        enc.movl_rr(Gpr::Rcx, Gpr::R10);
        let sr_l_int_done = enc.jmp_rel32();

        let sr_l_null_off = enc.len();
        enc.patch_rel32(sr_l_null, sr_l_null_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.xorl_rr(Gpr::R10, Gpr::R10);
        let sr_l_null_done = enc.jmp_rel32();

        let sr_l_undef_off = enc.len();
        enc.patch_rel32(sr_l_undef, sr_l_undef_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.movl_rr(Gpr::Rcx, Gpr::R10);

        let sr_l_done = enc.len();
        enc.patch_rel32(sr_l_le, sr_l_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.patch_rel32(sr_l_int_done, sr_l_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.patch_rel32(sr_l_null_done, sr_l_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    } else {
        enc.movl_rr(Gpr::Rcx, Gpr::R10);
    }
    enc.addl_rr(Gpr::Rdx, Gpr::R10);

    // --- Dispatch zero-copy slice results (`from` in `Rdx`, `to` in `R10`, `len` in `R8`) ---
    let dispatch_off = enc.len();
    enc.patch_rel32(sub_to_dispatch, dispatch_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movl_rr(Gpr::R10, Gpr::Rcx);
    enc.subl_rr(Gpr::Rdx, Gpr::Rcx);

    // Case 1: empty slice -> shared `""`.
    enc.testl_rr(Gpr::Rcx, Gpr::Rcx);
    let not_empty = enc.jne_rel32();
    enc.movq_mr(CTX_EMPTY_STRING_WORD_OFFSET, Gpr::R15, Gpr::R10);
    enc.testq_rr(Gpr::R10, Gpr::R10);
    guards.push(enc.je_rel32());
    commit_jumps.push(enc.jmp_rel32());

    // Case 2: full-string identity slice (`slice_len == len`) -> return receiver unchanged.
    let not_empty_off = enc.len();
    enc.patch_rel32(not_empty, not_empty_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_rr(Gpr::R8, Gpr::Rcx);
    let not_full = enc.jne_rel32();
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::R10)?;
    commit_jumps.push(enc.jmp_rel32());

    // Case 3: single-unit slice (`slice_len == 1`) -> zero-copy ASCII / UTF-16 cache lookup.
    // Multi-unit proper sub-slices (`slice_len >= 2`) defer zero-copy `Node::Slice`
    // materialization to `StringHandoff` and resume natively at `resume_pc`.
    let not_full_off = enc.len();
    enc.patch_rel32(not_full, not_full_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_ir(1, Gpr::Rcx);
    deferred_handoffs.push(enc.jne_rel32());

    // Reload receiver descriptor kind (`Rsi`) and payload/root (`R10`); `Rdx = from` preserved.
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
    enc.movl_rr(Gpr::Rax, Gpr::R9);
    enc.shrl_i8r(3, Gpr::R9);
    enc.subl_ir(2, Gpr::R9);
    enc.movq_mr(CTX_CELLS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.movq_rr(Gpr::R9, Gpr::R8);
    enc.shlq_i8r(3, Gpr::R8);
    enc.addq_rr(Gpr::Rcx, Gpr::R8);
    enc.movq_mr(0, Gpr::R8, Gpr::Rsi);
    enc.shrq_i8r(32, Gpr::Rsi);
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::Rcx, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::R10);

    emit_load_unit_flat_or_rope(enc, guards)?;
    emit_unit_to_single_char_word(enc, guards)?;
    commit_jumps.push(enc.jmp_rel32());
    Ok(())
}

/// Native x86-64 fast path for `String.prototype.concat` (`Rdi == 12`, 0-2 args).
///
/// 0-arg and empty-identity cases return the primitive string handle natively
/// with zero handoffs and zero copies. Validated non-empty primitive string
/// concatenations within `MAX_STRING_LENGTH` defer materialization to
/// `StringHandoff` (zero-copy balanced `Rope`) and resume natively at `resume_pc`.
/// Non-string operands or length overflows fall back cleanly to `CallHandoff`.
fn emit_string_concat_body(
    enc: &mut X86_64Encoder,
    receiver_local: u32,
    arg0_local: Option<u32>,
    arg1_local: Option<u32>,
    guards: &mut Vec<BranchSite>,
    commit_jumps: &mut Vec<BranchSite>,
    deferred_handoffs: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    // Guard receiver is a primitive flat string or rope (`R11 = receiver_len`).
    // The guard clobbers `R8`/`R9`, so keep every length in a register the
    // following guards preserve.
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R11);

    let Some(a0_local) = arg0_local else {
        // 0-arg `s.concat()` -> return receiver unchanged.
        emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::R10)?;
        commit_jumps.push(enc.jmp_rel32());
        return Ok(());
    };

    // Guard arg0 is a primitive string/rope (`R10 = arg0_len`).
    emit_load_vreg(enc, VirtualRegister::Local(a0_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R10);

    if let Some(a1_local) = arg1_local {
        // 2-arg `s.concat(a0, a1)`: guard arg1 is primitive string/rope
        // (`Rdx = arg1_len`, safe because no further guard follows).
        emit_load_vreg(enc, VirtualRegister::Local(a1_local), Gpr::Rax)?;
        emit_guard_string_cell(enc, guards);
        enc.movl_rr(Gpr::Rcx, Gpr::Rdx);

        // If `arg0_len == 0 && arg1_len == 0`, return receiver natively.
        enc.movl_rr(Gpr::R10, Gpr::Rax);
        enc.orl_rr(Gpr::Rdx, Gpr::Rax);
        let non_empty_args = enc.jne_rel32();
        emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::R10)?;
        commit_jumps.push(enc.jmp_rel32());

        let non_empty_off = enc.len();
        enc.patch_rel32(non_empty_args, non_empty_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

        // Check `receiver_len + arg0_len + arg1_len <= i32::MAX` (64-bit unsigned).
        enc.addq_rr(Gpr::R10, Gpr::R11);
        enc.addq_rr(Gpr::Rdx, Gpr::R11);
        enc.movq_i64r(i32::MAX as u64, Gpr::Rax);
        enc.cmpq_rr(Gpr::Rax, Gpr::R11);
        guards.push(enc.ja_rel32());
        deferred_handoffs.push(enc.jmp_rel32());
        return Ok(());
    }

    // 1-arg `s.concat(a0)`:
    // If `arg0_len == 0` -> return receiver natively.
    enc.testl_rr(Gpr::R10, Gpr::R10);
    let a0_nonempty = enc.jne_rel32();
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::R10)?;
    commit_jumps.push(enc.jmp_rel32());

    let a0_nonempty_off = enc.len();
    enc.patch_rel32(a0_nonempty, a0_nonempty_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    // If `receiver_len == 0` -> return arg0 natively.
    enc.testl_rr(Gpr::R11, Gpr::R11);
    let recv_nonempty = enc.jne_rel32();
    emit_load_vreg(enc, VirtualRegister::Local(a0_local), Gpr::R10)?;
    commit_jumps.push(enc.jmp_rel32());

    let recv_nonempty_off = enc.len();
    enc.patch_rel32(recv_nonempty, recv_nonempty_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    // Check `receiver_len + arg0_len <= i32::MAX`.
    enc.addq_rr(Gpr::R10, Gpr::R11);
    enc.movq_i64r(i32::MAX as u64, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::R11);
    guards.push(enc.ja_rel32());
    deferred_handoffs.push(enc.jmp_rel32());
    Ok(())
}

/// Native x86-64 fast path for `op_add` on primitive strings (flat or rope).
///
/// Assumes the caller has already emitted `emit_budget_check` for `pc`.
/// - `"" + rhs` or `lhs + ""` writes the non-empty operand directly into
///   `dst_local`, charges 1 budget unit, and stays 100% native.
/// - Non-empty primitive string concatenation within `MAX_STRING_LENGTH` defers
///   materialization to `StringHandoff` (`ConcatAdd` -> zero-copy bounded
///   `Rope`) and resumes natively at `resume_pc`.
/// - Any non-string operand or string overflow (`> i32::MAX`) takes a precise
///   `SlowExit(slow_reason)` with untouched budget.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_string_add_fast_path(
    enc: &mut X86_64Encoder,
    lhs: VirtualRegister,
    rhs: VirtualRegister,
    dst_local: u32,
    pc: usize,
    resume_pc: usize,
    slow_reason: SlowExitReason,
    pending_slows: &mut Vec<PendingSlow>,
    pending_strings: &mut Vec<PendingProperty>,
) -> Result<(), CompileError> {
    let mut guards = Vec::new();
    let mut commit_jumps = Vec::new();

    // Guard lhs is a primitive flat string or rope (`R11 = lhs_len`). The guard
    // clobbers `R8`/`R9`, so keep the lhs length in a register it preserves
    // across the rhs guard below.
    emit_load_vreg(enc, lhs, Gpr::Rax)?;
    emit_guard_string_cell(enc, &mut guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R11);

    // Guard rhs is a primitive flat string or rope (`R10 = rhs_len`).
    emit_load_vreg(enc, rhs, Gpr::Rax)?;
    emit_guard_string_cell(enc, &mut guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R10);

    // Empty lhs -> return rhs natively.
    enc.testl_rr(Gpr::R11, Gpr::R11);
    let lhs_nonempty = enc.jne_rel32();
    emit_load_vreg(enc, rhs, Gpr::R10)?;
    commit_jumps.push(enc.jmp_rel32());

    let lhs_nonempty_off = enc.len();
    enc.patch_rel32(lhs_nonempty, lhs_nonempty_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    // Empty rhs -> return lhs natively.
    enc.testl_rr(Gpr::R10, Gpr::R10);
    let rhs_nonempty = enc.jne_rel32();
    emit_load_vreg(enc, lhs, Gpr::R10)?;
    commit_jumps.push(enc.jmp_rel32());

    let rhs_nonempty_off = enc.len();
    enc.patch_rel32(rhs_nonempty, rhs_nonempty_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    // Verify combined length `<= i32::MAX` (64-bit unsigned add).
    enc.addq_rr(Gpr::R10, Gpr::R11);
    enc.movq_i64r(i32::MAX as u64, Gpr::Rax);
    enc.cmpq_rr(Gpr::Rax, Gpr::R11);
    guards.push(enc.ja_rel32());

    // Validated non-empty string concat -> defer materialization to StringHandoff.
    let handoff = enc.jmp_rel32();
    pending_strings.push(PendingProperty {
        site: handoff,
        pc,
        resume_pc,
    });

    // Native commit for empty-string identity.
    let commit_off = enc.len();
    for site in commit_jumps {
        enc.patch_rel32(site, commit_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.decq_r(Gpr::R13);
    emit_store_local(enc, Gpr::R10, dst_local)?;
    let done = enc.jmp_rel32();

    // Guard miss or overflow -> precise SlowExit.
    let slow_off = enc.len();
    let slow = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, slow_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    pending_slows.push(PendingSlow {
        site: slow,
        pc,
        reason: slow_reason,
    });

    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    Ok(())
}

/// Emit a guarded native x86-64 fast path for `Host::HasMethod { home: Array, optional: false }`
/// preceding shared Array/String method calls (`includes`, `indexOf`).
///
/// When `receiver` is a primitive flat string or rope and `key` is the flat
/// string `"includes"` or `"indexOf"`, `Runtime::has_method` unconditionally
/// returns `true` (even when `String.prototype` was overridden or deleted, so
/// the following `op_get_by_val` performs ordinary observable lookup). Every
/// non-string receiver (Array, TypedArray, Proxy, wrapper, Object, nullish) or
/// other key hands off cleanly to `CallHandoff`.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_shared_has_method_fast_path(
    enc: &mut X86_64Encoder,
    dst_local: u32,
    key_local: u32,
    receiver_local: u32,
    pc: usize,
    resume_pc: usize,
    pending_budgets: &mut Vec<PendingBudget>,
    pending_calls: &mut Vec<PendingCall>,
) -> Result<(), CompileError> {
    const INCL_W0: u64 =
        (b'i' as u64) | ((b'n' as u64) << 16) | ((b'c' as u64) << 32) | ((b'l' as u64) << 48);
    const INCL_W1: u64 =
        (b'u' as u64) | ((b'd' as u64) << 16) | ((b'e' as u64) << 32) | ((b's' as u64) << 48);
    const INDE_W0: u64 =
        (b'i' as u64) | ((b'n' as u64) << 16) | ((b'd' as u64) << 32) | ((b'e' as u64) << 48);
    const CONC_W0: u64 =
        (b'c' as u64) | ((b'o' as u64) << 16) | ((b'n' as u64) << 32) | ((b'c' as u64) << 48);

    emit_budget_check(enc, pc, pending_budgets);
    let mut guards = Vec::new();

    // 1. Guard receiver is a primitive string or rope.
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, &mut guards);

    // 2. Guard key is flat string `"includes"` (len 8) or `"indexOf"` (len 7).
    emit_load_vreg(enc, VirtualRegister::Local(key_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, &mut guards);
    enc.cmpl_ir(DESC_KIND_FLAT_STRING as i32, Gpr::Rsi);
    guards.push(enc.jne_rel32());
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::R8);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::R8, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::R11);

    enc.cmpl_ir(8, Gpr::Rcx);
    let check_index_of = enc.jne_rel32();
    enc.movq_mr(0, Gpr::R11, Gpr::Rax);
    enc.movq_i64r(INCL_W0, Gpr::Rdx);
    enc.cmpq_rr(Gpr::Rdx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.movq_mr(8, Gpr::R11, Gpr::Rax);
    enc.movq_i64r(INCL_W1, Gpr::Rdx);
    enc.cmpq_rr(Gpr::Rdx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    let key_matched_inc = enc.jmp_rel32();

    let check_idx_off = enc.len();
    enc.patch_rel32(check_index_of, check_idx_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_ir(7, Gpr::Rcx);
    let check_concat = enc.jne_rel32();
    enc.movq_mr(0, Gpr::R11, Gpr::Rax);
    enc.movq_i64r(INDE_W0, Gpr::Rdx);
    enc.cmpq_rr(Gpr::Rdx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.movzwl_mr(8, Gpr::R11, Gpr::Rax);
    enc.cmpl_ir(b'x' as i32, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.movzwl_mr(10, Gpr::R11, Gpr::Rax);
    enc.cmpl_ir(b'O' as i32, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.movzwl_mr(12, Gpr::R11, Gpr::Rax);
    enc.cmpl_ir(b'f' as i32, Gpr::Rax);
    guards.push(enc.jne_rel32());
    let key_matched_index_of = enc.jmp_rel32();

    let check_concat_off = enc.len();
    enc.patch_rel32(check_concat, check_concat_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_ir(6, Gpr::Rcx);
    guards.push(enc.jne_rel32());
    enc.movq_mr(0, Gpr::R11, Gpr::Rax);
    enc.movq_i64r(CONC_W0, Gpr::Rdx);
    enc.cmpq_rr(Gpr::Rdx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.movzwl_mr(8, Gpr::R11, Gpr::Rax);
    enc.cmpl_ir(b'a' as i32, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.movzwl_mr(10, Gpr::R11, Gpr::Rax);
    enc.cmpl_ir(b't' as i32, Gpr::Rax);
    guards.push(enc.jne_rel32());

    let matched_off = enc.len();
    enc.patch_rel32(key_matched_inc, matched_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.patch_rel32(key_matched_index_of, matched_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.decq_r(Gpr::R13);
    enc.movl_i32r(VALUE_TRUE as i32, Gpr::R10);
    emit_store_local(enc, Gpr::R10, dst_local)?;
    let done = enc.jmp_rel32();

    let handoff_offset = enc.len();
    let handoff = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, handoff_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    pending_calls.push(PendingCall {
        site: handoff,
        pc,
        resume_pc,
    });
    Ok(())
}

/// Emit a guarded native x86-64 fast path for `Host::TypedMethodNeedsScript(_)`
/// preceding shared TypedArray/String method calls (`includes`, `indexOf`, etc.).
///
/// A primitive flat string or rope is never a TypedArray view, so the check
/// unconditionally returns `false` after charging 1 budget unit. Every other
/// receiver hands off cleanly to `CallHandoff`.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_typed_needs_script_fast_path(
    enc: &mut X86_64Encoder,
    dst_local: u32,
    receiver_local: u32,
    pc: usize,
    resume_pc: usize,
    pending_budgets: &mut Vec<PendingBudget>,
    pending_calls: &mut Vec<PendingCall>,
) -> Result<(), CompileError> {
    emit_budget_check(enc, pc, pending_budgets);
    let mut guards = Vec::new();

    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, &mut guards);

    enc.decq_r(Gpr::R13);
    enc.movl_i32r(VALUE_FALSE as i32, Gpr::R10);
    emit_store_local(enc, Gpr::R10, dst_local)?;
    let done = enc.jmp_rel32();

    let handoff_offset = enc.len();
    let handoff = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, handoff_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    pending_calls.push(PendingCall {
        site: handoff,
        pc,
        resume_pc,
    });
    Ok(())
}

/// Native x86-64 body for `String.prototype.startsWith` (`Rdi == 6`) and
/// `String.prototype.endsWith` (`Rdi == 7`) on flat primitive strings AND
/// native-indexed ropes (without flattening or allocating).
///
/// Requires a flat or rope primitive receiver and a flat string `search`
/// argument (automatically rejecting RegExp, objects with `Symbol.match`,
/// wrappers, Symbols, and rope needles into `guards`), optional
/// Int32/`undefined`/`null` position, and bounded native comparison lengths
/// (`<= NATIVE_STR_CMP_LIMIT` for flat receivers, `<= NATIVE_ROPE_AFFIX_LIMIT`
/// for native-indexed ropes). Places `VALUE_TRUE` or `VALUE_FALSE` in `R10`
/// and jumps to `commit_jumps`.
fn emit_string_search_body(
    enc: &mut X86_64Encoder,
    receiver_local: u32,
    needle_local: u32,
    pos_local: Option<u32>,
    guards: &mut Vec<BranchSite>,
    commit_jumps: &mut Vec<BranchSite>,
) -> Result<(), CompileError> {
    // Guard receiver is a flat string or rope:
    // `R10 = hay_len`, `R11 = hay_ptr` (flat) or `rope_root_idx` (rope).
    // Bit 16 of `Rdi` records whether the receiver is a rope.
    emit_load_vreg(enc, VirtualRegister::Local(receiver_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, guards);
    enc.cmpl_ir(DESC_KIND_ROPE_STRING as i32, Gpr::Rsi);
    let recv_is_flat = enc.jne_rel32();
    enc.orl_ir(0x10000, Gpr::Rdi);
    let recv_kind_ok = enc.len();
    enc.patch_rel32(recv_is_flat, recv_kind_ok)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movl_rr(Gpr::Rcx, Gpr::R10);
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::R8);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::R8, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::R11);

    // Guard search argument is a contiguous flat string or single-leaf sliced rope
    // (rejects RegExp, Symbol, objects, multi-leaf ropes):
    // `R8 = needle_len`, `Rsi = needle_ptr`. `Rdi`, `R10`, `R11` are preserved.
    emit_load_vreg(enc, VirtualRegister::Local(needle_local), Gpr::Rax)?;
    emit_guard_string_cell(enc, guards);
    enc.movl_rr(Gpr::Rcx, Gpr::R8);
    enc.movq_mr(CTX_CELL_DATA_PTR_OFFSET, Gpr::R15, Gpr::Rax);
    enc.shlq_i8r(3, Gpr::R9);
    enc.addq_rr(Gpr::Rax, Gpr::R9);
    enc.movq_mr(0, Gpr::R9, Gpr::Rax);
    emit_unwrap_single_leaf_rope(enc, Gpr::Rsi, Gpr::Rax, Gpr::Rcx, Gpr::R9, guards)?;
    enc.movq_rr(Gpr::Rax, Gpr::Rsi);

    let mut true_jumps = Vec::new();
    let mut false_jumps = Vec::new();

    enc.movl_rr(Gpr::Rdi, Gpr::Rax);
    enc.andl_ir(0xFFFF, Gpr::Rax);
    enc.cmpl_ir(DESC_KIND_ENDS_WITH as i32, Gpr::Rax);
    let to_ends_with = enc.je_rel32();

    // --- startsWith(prefix[, pos]): `undefined`/`null` -> `0`, clamp `[0, hay_len]` ---
    emit_load_optional_int32_index(enc, pos_local, guards)?;
    enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
    let pos_nonneg = enc.jns_rel32();
    enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
    let pos_nonneg_off = enc.len();
    enc.patch_rel32(pos_nonneg, pos_nonneg_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_rr(Gpr::R10, Gpr::Rdx);
    let pos_le_len = enc.jbe_rel32();
    enc.movl_rr(Gpr::R10, Gpr::Rdx);
    let pos_clamped_off = enc.len();
    enc.patch_rel32(pos_le_len, pos_clamped_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Empty needle always matches (`avail >= 0`).
    enc.testl_rr(Gpr::R8, Gpr::R8);
    true_jumps.push(enc.je_rel32());
    // Compute `avail = hay_len - pos` in `R10`; needle longer than `avail` cannot match.
    enc.subl_rr(Gpr::Rdx, Gpr::R10);
    enc.cmpl_rr(Gpr::R8, Gpr::R10);
    false_jumps.push(enc.jb_rel32());
    let sw_to_cmp = enc.jmp_rel32();

    // --- endsWith(suffix[, endPosition]): `undefined` -> `hay_len`, `null` -> `0`, clamp `[0, hay_len]` ---
    let ends_with_entry = enc.len();
    enc.patch_rel32(to_ends_with, ends_with_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    if let Some(pos_reg) = pos_local {
        emit_load_vreg(enc, VirtualRegister::Local(pos_reg), Gpr::Rax)?;
        enc.cmpq_ir(VALUE_UNDEFINED as i32, Gpr::Rax);
        let ew_use_len = enc.je_rel32();
        enc.cmpq_ir(VALUE_NULL as i32, Gpr::Rax);
        let ew_use_zero = enc.je_rel32();
        guards.push(enc.branch_if_not_int32(Gpr::Rax, Gpr::R14));
        enc.movl_rr(Gpr::Rax, Gpr::Rdx);
        enc.testl_rr(Gpr::Rdx, Gpr::Rdx);
        let ew_nonneg = enc.jns_rel32();
        enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
        let ew_nonneg_off = enc.len();
        enc.patch_rel32(ew_nonneg, ew_nonneg_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.cmpl_rr(Gpr::R10, Gpr::Rdx);
        let ew_le_len = enc.jbe_rel32();
        enc.movl_rr(Gpr::R10, Gpr::Rdx);
        let ew_int_done = enc.jmp_rel32();

        let ew_zero_off = enc.len();
        enc.patch_rel32(ew_use_zero, ew_zero_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.xorl_rr(Gpr::Rdx, Gpr::Rdx);
        let ew_zero_done = enc.jmp_rel32();

        let ew_len_off = enc.len();
        enc.patch_rel32(ew_use_len, ew_len_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.movl_rr(Gpr::R10, Gpr::Rdx);

        let ew_pos_done = enc.len();
        enc.patch_rel32(ew_le_len, ew_pos_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.patch_rel32(ew_int_done, ew_pos_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
        enc.patch_rel32(ew_zero_done, ew_pos_done)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    } else {
        enc.movl_rr(Gpr::R10, Gpr::Rdx);
    }
    enc.testl_rr(Gpr::R8, Gpr::R8);
    true_jumps.push(enc.je_rel32());
    enc.cmpl_rr(Gpr::R8, Gpr::Rdx);
    false_jumps.push(enc.jb_rel32());
    // `start = end - needle_len` in `Rdx`.
    enc.subl_rr(Gpr::R8, Gpr::Rdx);

    // --- Unified slice comparison for startsWith & endsWith ---
    // Invariant: `Rdx = start`, `R8 = needle_len (> 0)`, `Rsi = needle_ptr`,
    // `R11 = hay_ptr` (flat) or `rope_root_idx` (rope), `Rdi & 0x10000` = is_rope.
    let slice_cmp_entry = enc.len();
    enc.patch_rel32(sw_to_cmp, slice_cmp_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.andl_ir(0x10000, Gpr::Rdi);
    let to_rope_cmp = enc.jne_rel32();

    // Flat receiver: 4-unit (8-byte) bulk loop + 1-unit tail (`needle_len <= 4096`).
    enc.cmpl_ir(NATIVE_STR_CMP_LIMIT as i32, Gpr::R8);
    guards.push(enc.ja_rel32());
    enc.movl_rr(Gpr::Rdx, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::Rax);
    enc.addq_rr(Gpr::Rax, Gpr::R11);

    let flat_bulk = enc.len();
    enc.cmpl_ir(4, Gpr::R8);
    let flat_to_tail = enc.jb_rel32();
    enc.movq_mr(0, Gpr::R11, Gpr::Rax);
    enc.movq_mr(0, Gpr::Rsi, Gpr::Rcx);
    enc.cmpq_rr(Gpr::Rcx, Gpr::Rax);
    false_jumps.push(enc.jne_rel32());
    enc.addq_ir(8, Gpr::R11);
    enc.addq_ir(8, Gpr::Rsi);
    enc.subl_ir(4, Gpr::R8);
    let flat_bulk_next = enc.jmp_rel32();
    enc.patch_rel32(flat_bulk_next, flat_bulk)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let flat_tail_check = enc.len();
    enc.patch_rel32(flat_to_tail, flat_tail_check)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.testl_rr(Gpr::R8, Gpr::R8);
    true_jumps.push(enc.je_rel32());

    let sw_loop = enc.len();
    enc.movzwl_mr(0, Gpr::R11, Gpr::Rax);
    enc.movzwl_mr(0, Gpr::Rsi, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::Rax);
    false_jumps.push(enc.jne_rel32());
    enc.addq_ir(2, Gpr::R11);
    enc.addq_ir(2, Gpr::Rsi);
    enc.subl_ir(1, Gpr::R8);
    let sw_next = enc.jne_rel32();
    enc.patch_rel32(sw_next, sw_loop)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    true_jumps.push(enc.jmp_rel32());

    // Native-indexed rope receiver (`needle_len <= NATIVE_ROPE_AFFIX_LIMIT`):
    // descend DAG once per leaf boundary and compare contiguous chunks without
    // flattening or allocating.
    let rope_cmp_entry = enc.len();
    enc.patch_rel32(to_rope_cmp, rope_cmp_entry)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.cmpl_ir(NATIVE_ROPE_AFFIX_LIMIT as i32, Gpr::R8);
    guards.push(enc.ja_rel32());
    enc.cmpq_ir(-1, Gpr::R11);
    guards.push(enc.je_rel32());
    enc.movq_mr(CTX_ROPE_NODES_PTR_OFFSET, Gpr::R15, Gpr::R10);
    enc.testq_rr(Gpr::R10, Gpr::R10);
    guards.push(enc.je_rel32());

    let rope_outer = enc.len();
    enc.movq_rr(Gpr::R11, Gpr::R9);
    enc.movl_rr(Gpr::Rdx, Gpr::Rdi);

    let rope_descend = enc.len();
    enc.movq_rr(Gpr::R9, Gpr::Rax);
    enc.shlq_i8r(4, Gpr::Rax);
    enc.addq_rr(Gpr::R10, Gpr::Rax);
    enc.movq_mr(0, Gpr::Rax, Gpr::Rcx);
    enc.movq_mr(8, Gpr::Rax, Gpr::Rax);
    enc.movl_rr(Gpr::Rcx, Gpr::R9);
    enc.andl_ir(1, Gpr::R9);
    let rope_at_leaf = enc.jne_rel32();

    // Concat node: `Rcx = left_len << 1`, `Rax = left_idx | (right_idx << 32)`.
    enc.shrq_i8r(1, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::Rdi);
    let rope_go_left = enc.jb_rel32();
    enc.subl_rr(Gpr::Rcx, Gpr::Rdi);
    enc.shrq_i8r(32, Gpr::Rax);
    enc.movl_rr(Gpr::Rax, Gpr::R9);
    let rope_back_right = enc.jmp_rel32();
    enc.patch_rel32(rope_back_right, rope_descend)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    let rope_left_off = enc.len();
    enc.patch_rel32(rope_go_left, rope_left_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.movl_rr(Gpr::Rax, Gpr::R9);
    let rope_back_left = enc.jmp_rel32();
    enc.patch_rel32(rope_back_left, rope_descend)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    // Leaf node: `Rax = leaf_ptr`, `Rcx = (leaf_len << 1) | 1`, `Rdi = offset`.
    let rope_leaf_off = enc.len();
    enc.patch_rel32(rope_at_leaf, rope_leaf_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.shrq_i8r(1, Gpr::Rcx);
    enc.subl_rr(Gpr::Rdi, Gpr::Rcx);
    enc.movl_rr(Gpr::Rdi, Gpr::R9);
    enc.addq_rr(Gpr::R9, Gpr::R9);
    enc.addq_rr(Gpr::R9, Gpr::Rax);
    // `R9 = chunk = min(leaf_rem (Rcx), needle_rem (R8))`.
    enc.movl_rr(Gpr::Rcx, Gpr::R9);
    enc.cmpl_rr(Gpr::R8, Gpr::R9);
    let chunk_ok = enc.jbe_rel32();
    enc.movl_rr(Gpr::R8, Gpr::R9);
    let chunk_ok_off = enc.len();
    enc.patch_rel32(chunk_ok, chunk_ok_off)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    enc.addl_rr(Gpr::R9, Gpr::Rdx);
    enc.subl_rr(Gpr::R9, Gpr::R8);

    let rope_inner = enc.len();
    enc.movzwl_mr(0, Gpr::Rax, Gpr::Rcx);
    enc.movzwl_mr(0, Gpr::Rsi, Gpr::Rdi);
    enc.cmpl_rr(Gpr::Rdi, Gpr::Rcx);
    false_jumps.push(enc.jne_rel32());
    enc.addq_ir(2, Gpr::Rax);
    enc.addq_ir(2, Gpr::Rsi);
    enc.subl_ir(1, Gpr::R9);
    let rope_inner_next = enc.jne_rel32();
    enc.patch_rel32(rope_inner_next, rope_inner)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;

    enc.testl_rr(Gpr::R8, Gpr::R8);
    let rope_outer_next = enc.jne_rel32();
    enc.patch_rel32(rope_outer_next, rope_outer)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    true_jumps.push(enc.jmp_rel32());

    let true_off = enc.len();
    for site in true_jumps {
        enc.patch_rel32(site, true_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.movl_i32r(VALUE_TRUE as i32, Gpr::R10);
    commit_jumps.push(enc.jmp_rel32());

    let false_off = enc.len();
    for site in false_jumps {
        enc.patch_rel32(site, false_off)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    enc.movl_i32r(VALUE_FALSE as i32, Gpr::R10);
    commit_jumps.push(enc.jmp_rel32());
    Ok(())
}

/// Emit a guarded native x86-64 fast path for the compiler's `Host::CheckMethod`
/// callability check preceding a method call (`s.charCodeAt(...)`, etc.).
///
/// When `arg0` (`function`) is a synthetic cell tagged as a pristine callable
/// `String.prototype` builtin (`kind >= DESC_KIND_CHAR_CODE_AT`), callability is
/// guaranteed: charge 1 budget unit, write `undefined` to `dst_local`, and
/// continue natively without exiting to Rust. Every other value (non-callable,
/// mutated function, getter, `undefined`) hands off cleanly to `CallHandoff`.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit_check_method_fast_path(
    enc: &mut X86_64Encoder,
    dst_local: u32,
    fn_arg_local: u32,
    pc: usize,
    resume_pc: usize,
    pending_budgets: &mut Vec<PendingBudget>,
    pending_calls: &mut Vec<PendingCall>,
) -> Result<(), CompileError> {
    emit_budget_check(enc, pc, pending_budgets);
    let mut guards = Vec::new();

    emit_load_vreg(enc, VirtualRegister::Local(fn_arg_local), Gpr::Rax)?;
    enc.movq_i64r(NOT_CELL_MASK, Gpr::Rcx);
    enc.testq_rr(Gpr::Rcx, Gpr::Rax);
    guards.push(enc.jne_rel32());
    enc.cmpq_ir(16, Gpr::Rax);
    guards.push(enc.jb_rel32());
    enc.movq_rr(Gpr::Rax, Gpr::Rdx);
    enc.andq_ir(7, Gpr::Rdx);
    guards.push(enc.jne_rel32());
    enc.movl_rr(Gpr::Rax, Gpr::R8);
    enc.shrl_i8r(3, Gpr::R8);
    enc.subl_ir(2, Gpr::R8);
    enc.movq_mr(CTX_CELLS_LEN_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.cmpl_rr(Gpr::Rcx, Gpr::R8);
    guards.push(enc.jae_rel32());
    enc.movq_mr(CTX_CELLS_PTR_OFFSET, Gpr::R15, Gpr::Rcx);
    enc.shlq_i8r(3, Gpr::R8);
    enc.addq_rr(Gpr::Rcx, Gpr::R8);
    enc.movq_mr(0, Gpr::R8, Gpr::Rax);
    enc.shrq_i8r(32, Gpr::Rax);
    enc.cmpl_ir(DESC_KIND_CHAR_CODE_AT as i32, Gpr::Rax);
    guards.push(enc.jb_rel32());

    enc.decq_r(Gpr::R13);
    enc.movl_i32r(VALUE_UNDEFINED as i32, Gpr::R10);
    emit_store_local(enc, Gpr::R10, dst_local)?;
    let done = enc.jmp_rel32();

    let handoff_offset = enc.len();
    let handoff = enc.jmp_rel32();
    for guard in guards {
        enc.patch_rel32(guard, handoff_offset)
            .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    }
    let after = enc.len();
    enc.patch_rel32(done, after)
        .map_err(|e| CompileError::Refused(RefusalReason::Link(e)))?;
    pending_calls.push(PendingCall {
        site: handoff,
        pc,
        resume_pc,
    });
    Ok(())
}
