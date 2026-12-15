// SPDX-License-Identifier: BSD-3-Clause
//! Guarded Baseline string activation tables and handoff helpers.
//!
//! Keeps all Baseline-side string descriptor, rope DAG, UTF-16 single-unit
//! cache, and pristine `String.prototype` method handle construction in a
//! dedicated string module while borrowing live input values directly from
//! [`FrameScratch`] without cloning inputs or altering sparse root recovery.
//!
//! All pointers placed in [`ActivationStringTables`] reference immutable
//! `Arc<[u16]>` or `Rope` leaf `Box<[u16]>` storage rooted in the activation's
//! frame banks or `FrameScratch` for the entire duration of the native call.
//! Zero new `unsafe` is introduced, and no GC edge escapes the activation frame.

use super::VirtualRegister;
use super::runtime::FrameScratch;
use crate::interpreter::RuntimeValue;
use std::collections::HashMap;

/// Descriptor kind bits stored in the high 32 bits of `cell_descriptors[idx]`.
pub(super) const DESC_KIND_OTHER: u64 = 0;
pub(super) const DESC_KIND_FLAT_STRING: u64 = 1;
pub(super) const DESC_KIND_ROPE_STRING: u64 = 2;
pub(super) const DESC_KIND_CHAR_CODE_AT: u64 = 3;
pub(super) const DESC_KIND_CHAR_AT: u64 = 4;
pub(super) const DESC_KIND_CODE_POINT_AT: u64 = 5;
pub(super) const DESC_KIND_STARTS_WITH: u64 = 6;
pub(super) const DESC_KIND_ENDS_WITH: u64 = 7;
pub(super) const DESC_KIND_INCLUDES: u64 = 8;
pub(super) const DESC_KIND_INDEX_OF: u64 = 9;
pub(super) const DESC_KIND_SUBSTRING: u64 = 10;
pub(super) const DESC_KIND_SUBSTR: u64 = 11;
pub(super) const DESC_KIND_CONCAT: u64 = 12;

/// Sentinel stored in `cell_data[idx]` for a rope whose DAG exceeds
/// [`MAX_NATIVE_ROPE_NODES`] or is empty, instructing native code to fall back.
pub(super) const UNINDEXED_ROPE_SENTINEL: u64 = u64::MAX;

/// Maximum unique rope DAG nodes exported into one activation's read-only
/// native rope table. A `2^30`-unit doubled rope exports in ~31 nodes.
pub(super) const MAX_NATIVE_ROPE_NODES: usize = 512;

/// Number of slots in the direct-mapped non-ASCII UTF-16 single-unit cache.
pub(super) const UTF16_CACHE_SLOTS: usize = 64;

/// Maximum distinct non-ASCII code units pre-populated per activation.
const MAX_UTF16_CACHE_UNITS: usize = 32;

/// Maximum code units scanned across activation strings when populating the
/// non-ASCII UTF-16 single-unit cache so setup stays strictly bounded O(1).
const MAX_UTF16_CACHE_SCAN: usize = 512;

/// Number of pristine `String.prototype` method slots tracked per activation.
pub(super) const PRISTINE_STRING_METHOD_COUNT: usize = 10;

/// Slot indices into the per-activation `string_methods` handle table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum StringMethodSlot {
    CharCodeAt = 0,
    CharAt = 1,
    CodePointAt = 2,
    StartsWith = 3,
    EndsWith = 4,
    Includes = 5,
    IndexOf = 6,
    Substring = 7,
    Substr = 8,
    Concat = 9,
}

/// Category of a guarded Baseline string handoff site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StringHandoffSite {
    /// Validated `substring`, `substr`, or `concat` call deferred to VM handoff
    /// (zero-copy `Rope::from_shared_slice` / `Rope::slice` or bounded `Rope`
    /// concatenation).
    Call {
        dst_local: u32,
        callee: VirtualRegister,
        receiver_local: u32,
        arg0_local: Option<u32>,
        arg1_local: Option<u32>,
        resume_pc: usize,
    },
    /// Validated `op_add` primitive string concatenation deferred to VM
    /// handoff (bounded zero-copy `Rope` via `concat_deferred`).
    ConcatAdd {
        dst_local: u32,
        lhs: VirtualRegister,
        rhs: VirtualRegister,
        resume_pc: usize,
    },
}

/// Classification of a successful Baseline string handoff for stats accounting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StringHandoffKind {
    Slice,
    Concat,
}

/// Read-only per-activation string metadata handed to native x86-64 code via
/// `NativeFrameContext`. The backing descriptor, payload, and rope tables live
/// in [`FrameScratch`] so repeated native entries and resumes reuse their heap
/// allocations without rebuilding fresh vectors.
pub(super) struct ActivationStringTables {
    pub utf16_cache: Option<[u64; UTF16_CACHE_SLOTS]>,
    pub ascii_base: u64,
    pub empty_string_word: u64,
    pub string_methods: [u64; PRISTINE_STRING_METHOD_COUNT],
    pub has_string_methods: bool,
}

fn describe_non_scalar(value: &RuntimeValue) -> u64 {
    if let Some(len) = value.string_len()
        && let Ok(len32) = u32::try_from(len)
    {
        let kind = if value.is_rope() {
            DESC_KIND_ROPE_STRING
        } else {
            DESC_KIND_FLAT_STRING
        };
        return (kind << 32) | u64::from(len32);
    }
    if let RuntimeValue::Object(object) = value
        && let Some(kind) = object.baseline_string_builtin_kind()
    {
        return kind << 32;
    }
    DESC_KIND_OTHER
}

impl ActivationStringTables {
    /// Build read-only string descriptors, rope DAG nodes, ASCII/UTF-16 single-unit
    /// caches, and pristine `String.prototype` method handles directly from the
    /// activation's borrowed [`FrameScratch`], appending synthetic `Source::Moved`
    /// handles only when required by the compiled block.
    pub(super) fn build_from_scratch(
        scratch: &mut FrameScratch,
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
        constants: &[RuntimeValue],
        needs_single_unit_cells: bool,
        pristine_methods: Option<&[Option<RuntimeValue>; PRISTINE_STRING_METHOD_COUNT]>,
    ) -> Option<Self> {
        let mut non_ascii_units = Vec::new();
        if needs_single_unit_cells {
            let mut remaining_scan = MAX_UTF16_CACHE_SCAN;
            for source in &scratch.non_scalars {
                if remaining_scan == 0 || non_ascii_units.len() >= MAX_UTF16_CACHE_UNITS {
                    break;
                }
                match FrameScratch::source_value(source, locals, args, constants) {
                    RuntimeValue::String(units) => {
                        let step = units.len().min(remaining_scan);
                        for &unit in &units[..step] {
                            if unit >= 128 && !non_ascii_units.contains(&unit) {
                                non_ascii_units.push(unit);
                                if non_ascii_units.len() >= MAX_UTF16_CACHE_UNITS {
                                    break;
                                }
                            }
                        }
                        remaining_scan -= step;
                    }
                    RuntimeValue::Rope(rope) => {
                        let before = non_ascii_units.len();
                        rope.collect_non_ascii_units(
                            &mut non_ascii_units,
                            MAX_UTF16_CACHE_UNITS,
                            remaining_scan,
                        );
                        let delta = non_ascii_units.len() - before;
                        remaining_scan = remaining_scan.saturating_sub(delta.max(1) * 16);
                    }
                    _ => {}
                }
            }
        }

        let (ascii_base, empty_string_word, utf16_cache) = if needs_single_unit_cells {
            let base = scratch.non_scalars.len() as u64;
            for unit in 0..128u16 {
                scratch.push_synthetic(
                    crate::interpreter::string_fast_path::single_unit_string(unit).0,
                )?;
            }
            let empty_word =
                scratch.push_synthetic(crate::interpreter::string_fast_path::empty_string())?;

            let cache = if non_ascii_units.is_empty() {
                None
            } else {
                let mut slots = [0u64; UTF16_CACHE_SLOTS];
                for unit in non_ascii_units {
                    let slot = ((unit ^ (unit >> 7)) as usize) & (UTF16_CACHE_SLOTS - 1);
                    if slots[slot] != 0 {
                        continue;
                    }
                    let Some(word) = scratch.push_synthetic(
                        crate::interpreter::string_fast_path::single_unit_string(unit).0,
                    ) else {
                        break;
                    };
                    slots[slot] = (u64::from(unit) << 48) | word;
                }
                Some(slots)
            };
            (base, empty_word, cache)
        } else {
            (0, 0, None)
        };

        let mut string_methods = [0u64; PRISTINE_STRING_METHOD_COUNT];
        let mut has_string_methods = false;
        if let Some(methods) = pristine_methods {
            has_string_methods = true;
            for (slot, method) in methods.iter().enumerate() {
                if let Some(func) = method
                    && let Some(word) = scratch.push_synthetic(func.clone())
                {
                    string_methods[slot] = word;
                }
            }
        }

        scratch.string_cell_descriptors.clear();
        scratch.string_cell_data.clear();
        scratch.string_rope_nodes.clear();
        let count = scratch.non_scalars.len();
        scratch.string_cell_descriptors.reserve(count);
        scratch.string_cell_data.reserve(count);
        let mut rope_visited: Option<HashMap<*const u8, u32>> = None;

        for source in &scratch.non_scalars {
            let value = FrameScratch::source_value(source, locals, args, constants);
            scratch
                .string_cell_descriptors
                .push(describe_non_scalar(value));
            let data = match value {
                RuntimeValue::String(units) => units.as_ptr() as u64,
                RuntimeValue::Rope(rope) => {
                    let visited = rope_visited.get_or_insert_with(HashMap::new);
                    rope.export_native_nodes(
                        &mut scratch.string_rope_nodes,
                        visited,
                        MAX_NATIVE_ROPE_NODES,
                    )
                    .map_or(UNINDEXED_ROPE_SENTINEL, u64::from)
                }
                _ => 0,
            };
            scratch.string_cell_data.push(data);
        }

        Some(Self {
            utf16_cache,
            ascii_base,
            empty_string_word,
            string_methods,
            has_string_methods,
        })
    }

    pub(super) fn utf16_cache_ptr(&self) -> *const u64 {
        match &self.utf16_cache {
            Some(slots) => slots.as_ptr(),
            None => std::ptr::null(),
        }
    }

    pub(super) fn string_methods_ptr(&self) -> *const u64 {
        if self.has_string_methods {
            self.string_methods.as_ptr()
        } else {
            std::ptr::null()
        }
    }
}

fn read_vreg<'a>(
    reg: VirtualRegister,
    locals: &'a [RuntimeValue],
    arguments: &'a [RuntimeValue],
    constants: &'a [RuntimeValue],
) -> Option<&'a RuntimeValue> {
    match reg {
        VirtualRegister::Local(index) => locals.get(index as usize),
        VirtualRegister::Argument(index) => arguments.get(index as usize),
        VirtualRegister::Constant(index) => constants.get(index as usize),
    }
}

/// Apply a compiled guarded Baseline string handoff (validated `Slice`,
/// or deferred `ConcatAdd` / `ConcatCall`) to the exact handoff frame.
///
/// Returns `Some(kind)` when the guard verified and wrote the destination local
/// so the caller charges 1 budget unit and resumes native code at `resume_pc`.
/// Returns `None` on any guard miss or overflow so the interpreter runs the
/// original instruction observably.
pub(crate) fn try_string_handoff(
    site: &StringHandoffSite,
    locals: &mut [RuntimeValue],
    arguments: &[RuntimeValue],
    constants: &[RuntimeValue],
) -> Option<StringHandoffKind> {
    match *site {
        StringHandoffSite::Call {
            dst_local,
            callee,
            receiver_local,
            arg0_local,
            arg1_local,
            ..
        } => {
            let callee_val = read_vreg(callee, locals, arguments, constants)?;
            let RuntimeValue::Object(obj) = callee_val else {
                return None;
            };
            match obj.baseline_string_builtin_kind() {
                Some(kind @ (DESC_KIND_SUBSTRING | DESC_KIND_SUBSTR)) => {
                    let substring = kind == DESC_KIND_SUBSTRING;
                    let receiver = locals.get(receiver_local as usize)?;
                    let len = receiver.string_len()?;
                    let is_rope = receiver.is_rope();
                    let arg0 = arg0_local.and_then(|idx| locals.get(idx as usize));
                    let arg1 = arg1_local.and_then(|idx| locals.get(idx as usize));
                    let start =
                        crate::interpreter::string_fast_path::fast_scalar_to_integer_or_infinity(
                            arg0,
                        )?;
                    let second = match arg1 {
                        None => None,
                        Some(RuntimeValue::Scalar(word)) if word.is_undefined() => None,
                        other => Some(
                            crate::interpreter::string_fast_path::fast_scalar_to_integer_or_infinity(
                                other,
                            )?,
                        ),
                    };
                    let (from, to) = if substring {
                        crate::strings::substring_range(len, start, second)
                    } else {
                        crate::strings::substr_range(len, start, second)
                    };
                    let (result, zero_alloc) =
                        crate::interpreter::string_fast_path::slice_validated_range(
                            receiver, from, to,
                        )?;
                    crate::interpreter::string_fast_path::record_baseline_slice_hit(
                        substring, is_rope, zero_alloc,
                    );
                    let slot = locals.get_mut(dst_local as usize)?;
                    *slot = result;
                    Some(StringHandoffKind::Slice)
                }
                Some(DESC_KIND_CONCAT) => {
                    let receiver = locals.get(receiver_local as usize)?;
                    if !receiver.is_string_like() {
                        return None;
                    }
                    let mut acc = receiver.clone();
                    if let Some(a0_idx) = arg0_local {
                        let a0 = locals.get(a0_idx as usize)?;
                        acc = crate::interpreter::string_fast_path::concat_validated_strings(
                            &acc, a0,
                        )?;
                    }
                    if let Some(a1_idx) = arg1_local {
                        let a1 = locals.get(a1_idx as usize)?;
                        acc = crate::interpreter::string_fast_path::concat_validated_strings(
                            &acc, a1,
                        )?;
                    }
                    let slot = locals.get_mut(dst_local as usize)?;
                    *slot = acc;
                    Some(StringHandoffKind::Concat)
                }
                _ => None,
            }
        }
        StringHandoffSite::ConcatAdd {
            dst_local,
            lhs,
            rhs,
            ..
        } => {
            let lhs_val = read_vreg(lhs, locals, arguments, constants)?;
            let rhs_val = read_vreg(rhs, locals, arguments, constants)?;
            let result =
                crate::interpreter::string_fast_path::concat_validated_strings(lhs_val, rhs_val)?;
            let slot = locals.get_mut(dst_local as usize)?;
            *slot = result;
            Some(StringHandoffKind::Concat)
        }
    }
}

/// Apply the interpreter's guarded primitive-string read to a Baseline site.
///
/// Only handles plain primitive `String`/`Rope` `length` and canonical
/// in-bounds UTF-16 index reads. Returns `true` after writing the destination
/// local when the guard hits; returns `false` on any miss so normal property IC
/// or interpreter fallback handles it with exact frame and budget.
pub(super) fn try_string_read(
    dst_local: u32,
    base_reg: VirtualRegister,
    key_reg: VirtualRegister,
    locals: &mut [RuntimeValue],
    arguments: &[RuntimeValue],
    constants: &[RuntimeValue],
) -> bool {
    let Some(base) = read_vreg(base_reg, locals, arguments, constants) else {
        return false;
    };
    if !base.is_string_like() {
        return false;
    }
    let Some(key) = read_vreg(key_reg, locals, arguments, constants) else {
        return false;
    };
    let Some(value) = crate::interpreter::string_fast_path::try_read_string_property(base, key)
    else {
        return false;
    };
    let Some(slot) = locals.get_mut(dst_local as usize) else {
        return false;
    };
    *slot = value;
    true
}
