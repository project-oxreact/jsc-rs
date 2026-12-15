// SPDX-License-Identifier: BSD-3-Clause
//! Guarded interpreter fast paths for hot primitive string operations.
//!
//! These helpers accelerate plain primitive string (`RuntimeValue::String` and
//! `RuntimeValue::Rope`) property access (`length`, indexed UTF-16 code units),
//! method calls (`charAt`, `charCodeAt`, `codePointAt`, `slice`, `concat`),
//! equality/relational comparisons, and concatenation without flattening ropes
//! or allocating on ASCII/empty/identity guard hits.
//!
//! Every fast path verifies strict preconditions and falls back cleanly to the
//! ordinary observable VM path on any misuse, prototype override, wrapper
//! object, symbol, BigInt, overflow, or host limit boundary.
//!
//! Counters are bounded saturating `u64` totals held in thread-local storage
//! with zero JS heap references, so observing fast-path activity never extends
//! GC object lifetimes.

use super::{BuiltinFrame, Error, HOST_STRING_LIMIT, RuntimeValue};
use crate::property::parse_array_index;
use crate::rope::{Rope, should_share_slice};
use crate::values::ValueBits as Word;
use std::cell::Cell;
use std::sync::{Arc, OnceLock};

/// Maximum argument count accepted by the inline `String.prototype.concat`
/// fast path; larger calls fall back to the VM frame.
pub(crate) const MAX_FAST_CONCAT_ARGS: usize = 8;

/// Maximum rope-needle UTF-16 length accepted by bounded rope search without
/// heap-flattening the needle.
const MAX_STACK_ROPE_NEEDLE: usize = 256;

const LENGTH_UTF16: &[u16] = &[
    b'l' as u16,
    b'e' as u16,
    b'n' as u16,
    b'g' as u16,
    b't' as u16,
    b'h' as u16,
];

/// Whether `units` is the canonical `"length"` property name.
#[cfg(feature = "baseline-jit")]
#[must_use]
pub(crate) fn is_string_length_key(units: &[u16]) -> bool {
    units == LENGTH_UTF16
}

/// Shared empty UTF-16 string storage (`""`), avoiding repeated allocations.
pub(crate) fn empty_string() -> RuntimeValue {
    static EMPTY: OnceLock<Arc<[u16]>> = OnceLock::new();
    RuntimeValue::String(Arc::clone(EMPTY.get_or_init(|| Arc::from([] as [u16; 0]))))
}

/// Shared single-code-unit UTF-16 string storage. ASCII code units (`< 128`)
/// clone a static `Arc<[u16]>` with zero heap allocation; non-ASCII units
/// allocate a single-unit slice.
pub(crate) fn single_unit_string(unit: u16) -> (RuntimeValue, bool) {
    static ASCII: OnceLock<[Arc<[u16]>; 128]> = OnceLock::new();
    if unit < 128 {
        let table = ASCII.get_or_init(|| std::array::from_fn(|code| Arc::from([code as u16])));
        (
            RuntimeValue::String(Arc::clone(&table[unit as usize])),
            true,
        )
    } else {
        (RuntimeValue::String(Arc::from([unit])), false)
    }
}

/// Bounded saturating counters for interpreter string specialization fast paths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StringFastPathCounters {
    pub length_hits: u64,
    pub length_rope_hits: u64,
    pub length_fallbacks: u64,
    pub index_hits: u64,
    pub index_zero_alloc_hits: u64,
    pub index_rope_hits: u64,
    pub index_fallbacks: u64,
    pub char_at_hits: u64,
    pub char_at_zero_alloc_hits: u64,
    pub char_at_rope_hits: u64,
    pub char_at_fallbacks: u64,
    pub char_code_at_hits: u64,
    pub char_code_at_rope_hits: u64,
    pub char_code_at_fallbacks: u64,
    pub code_point_at_hits: u64,
    pub code_point_at_rope_hits: u64,
    pub code_point_at_fallbacks: u64,
    pub slice_hits: u64,
    pub slice_zero_alloc_hits: u64,
    pub slice_rope_hits: u64,
    pub slice_fallbacks: u64,
    pub substring_hits: u64,
    pub substring_zero_alloc_hits: u64,
    pub substring_rope_hits: u64,
    pub substring_fallbacks: u64,
    pub substr_hits: u64,
    pub substr_zero_alloc_hits: u64,
    pub substr_rope_hits: u64,
    pub substr_fallbacks: u64,
    pub concat_hits: u64,
    pub concat_zero_alloc_hits: u64,
    pub concat_rope_hits: u64,
    pub concat_fallbacks: u64,
    pub starts_with_hits: u64,
    pub starts_with_rope_hits: u64,
    pub starts_with_fallbacks: u64,
    pub ends_with_hits: u64,
    pub ends_with_rope_hits: u64,
    pub ends_with_fallbacks: u64,
    pub includes_hits: u64,
    pub includes_rope_hits: u64,
    pub includes_fallbacks: u64,
    pub index_of_hits: u64,
    pub index_of_rope_hits: u64,
    pub index_of_fallbacks: u64,
    pub last_index_of_hits: u64,
    pub last_index_of_rope_hits: u64,
    pub last_index_of_fallbacks: u64,
    pub equality_hits: u64,
    pub equality_rope_hits: u64,
    pub equality_fallbacks: u64,
    pub relational_hits: u64,
    pub relational_rope_hits: u64,
    pub relational_fallbacks: u64,
    /// Multi-unit slices served via zero-copy validated range descriptors
    /// (`Rope::from_shared_slice` / `Rope::slice`) with deferred flat
    /// materialization.
    pub slice_deferred_hits: u64,
    /// Non-empty concatenations served via zero-copy balanced ropes with
    /// deferred flat materialization.
    pub concat_deferred_hits: u64,
    /// Bounded multi-unit rope searches (`indexOf`/`includes`/`lastIndexOf`)
    /// served without flattening the haystack rope.
    pub rope_search_hits: u64,
    /// Total UTF-16 payload bytes copied by fast-path slicing, non-ASCII
    /// single-unit extraction, small flat concatenation, and bounded
    /// flattening. Zero for ASCII/empty/identity hits, zero-copy range-slice
    /// descriptors, deferred rope concatenations, and rope searches.
    pub copied_bytes: u64,
}

impl StringFastPathCounters {
    /// Total guarded fast-path hits across all string operation categories.
    #[must_use]
    pub const fn total_hits(self) -> u64 {
        self.length_hits
            .saturating_add(self.index_hits)
            .saturating_add(self.char_at_hits)
            .saturating_add(self.char_code_at_hits)
            .saturating_add(self.code_point_at_hits)
            .saturating_add(self.slice_hits)
            .saturating_add(self.substring_hits)
            .saturating_add(self.substr_hits)
            .saturating_add(self.concat_hits)
            .saturating_add(self.starts_with_hits)
            .saturating_add(self.ends_with_hits)
            .saturating_add(self.includes_hits)
            .saturating_add(self.index_of_hits)
            .saturating_add(self.last_index_of_hits)
            .saturating_add(self.equality_hits)
            .saturating_add(self.relational_hits)
    }

    /// Total guard misses / fallbacks across all string operation categories.
    #[must_use]
    pub const fn total_fallbacks(self) -> u64 {
        self.length_fallbacks
            .saturating_add(self.index_fallbacks)
            .saturating_add(self.char_at_fallbacks)
            .saturating_add(self.char_code_at_fallbacks)
            .saturating_add(self.code_point_at_fallbacks)
            .saturating_add(self.slice_fallbacks)
            .saturating_add(self.substring_fallbacks)
            .saturating_add(self.substr_fallbacks)
            .saturating_add(self.concat_fallbacks)
            .saturating_add(self.starts_with_fallbacks)
            .saturating_add(self.ends_with_fallbacks)
            .saturating_add(self.includes_fallbacks)
            .saturating_add(self.index_of_fallbacks)
            .saturating_add(self.last_index_of_fallbacks)
            .saturating_add(self.equality_fallbacks)
            .saturating_add(self.relational_fallbacks)
    }

    /// Fraction of guarded string fast-path checks that hit (`0.0..=1.0`), or
    /// `1.0` when no fast-path checks were recorded.
    #[must_use]
    pub fn hit_rate(self) -> f64 {
        let hits = self.total_hits();
        let total = hits.saturating_add(self.total_fallbacks());
        if total == 0 {
            1.0
        } else {
            hits as f64 / total as f64
        }
    }
}

thread_local! {
    static COUNTERS: Cell<StringFastPathCounters> = Cell::new(StringFastPathCounters::default());
}

fn update_counters(update: impl FnOnce(&mut StringFastPathCounters)) {
    COUNTERS.with(|cell| {
        let mut stats = cell.get();
        update(&mut stats);
        cell.set(stats);
    });
}

/// Snapshot the current thread's interpreter string fast-path counters.
#[must_use]
pub fn string_fast_path_counters() -> StringFastPathCounters {
    COUNTERS.with(Cell::get)
}

/// Reset the current thread's interpreter string fast-path counters to zero.
pub fn reset_string_fast_path_counters() {
    COUNTERS.with(|cell| cell.set(StringFastPathCounters::default()));
}

/// Extract a non-negative integer index from a scalar `Word` without string
/// allocation. Handles Int32 and exact non-negative integral f64 (including
/// `-0.0`, which converts to `"0"` per ES262 `ToString`).
pub(crate) fn scalar_array_index(word: Word) -> Option<usize> {
    if let Some(i) = word.get_u32() {
        return Some(i as usize);
    }
    let n = word.as_number()?;
    if n.is_finite() && n.fract() == 0.0 && n >= 0.0 && n <= u32::MAX as f64 {
        // `-0.0` normalizes to `0`.
        Some(n as u32 as usize)
    } else {
        None
    }
}

/// Guarded fast path for primitive string `s.length` and indexed UTF-16 code
/// unit extraction (`s[i]`, `s["0"]`).
///
/// Returns `Some(value)` on a verified guard hit (zero flattening on ropes,
/// zero allocation for `length` and ASCII characters). Returns `None` on any
/// out-of-bounds index, negative/non-integer index, non-canonical key, or
/// non-string receiver so the ordinary prototype lookup runs observably.
pub(crate) fn try_read_string_property(
    base: &RuntimeValue,
    property: &RuntimeValue,
) -> Option<RuntimeValue> {
    let Some(len) = base.string_len() else {
        if let RuntimeValue::String(key) = property
            && key.as_ref() == LENGTH_UTF16
            && matches!(base, RuntimeValue::Object(obj) if obj.is_string_wrapper())
        {
            update_counters(|c| c.length_fallbacks = c.length_fallbacks.saturating_add(1));
        }
        return None;
    };
    let is_rope = base.is_rope();

    match property {
        RuntimeValue::String(key) if key.as_ref() == LENGTH_UTF16 => {
            update_counters(|c| {
                c.length_hits = c.length_hits.saturating_add(1);
                if is_rope {
                    c.length_rope_hits = c.length_rope_hits.saturating_add(1);
                }
            });
            Some(Word::from_u32(len as u32).into())
        }
        RuntimeValue::Scalar(word) => {
            if let Some(index) = scalar_array_index(*word)
                && index < len
                && let Some(unit) = base.code_unit_at(index)
            {
                let (value, zero_alloc) = single_unit_string(unit);
                update_counters(|c| {
                    c.index_hits = c.index_hits.saturating_add(1);
                    if zero_alloc {
                        c.index_zero_alloc_hits = c.index_zero_alloc_hits.saturating_add(1);
                    }
                    if is_rope {
                        c.index_rope_hits = c.index_rope_hits.saturating_add(1);
                    }
                });
                return Some(value);
            }
            update_counters(|c| c.index_fallbacks = c.index_fallbacks.saturating_add(1));
            None
        }
        RuntimeValue::String(key) => {
            if let Some(index) = parse_array_index(key) {
                let index = index as usize;
                if index < len
                    && let Some(unit) = base.code_unit_at(index)
                {
                    let (value, zero_alloc) = single_unit_string(unit);
                    update_counters(|c| {
                        c.index_hits = c.index_hits.saturating_add(1);
                        if zero_alloc {
                            c.index_zero_alloc_hits = c.index_zero_alloc_hits.saturating_add(1);
                        }
                        if is_rope {
                            c.index_rope_hits = c.index_rope_hits.saturating_add(1);
                        }
                    });
                    return Some(value);
                }
                update_counters(|c| c.index_fallbacks = c.index_fallbacks.saturating_add(1));
                return None;
            }
            if key.first().is_some_and(|&ch| {
                ch == b'-' as u16 || ch == b'+' as u16 || (b'0' as u16..=b'9' as u16).contains(&ch)
            }) {
                update_counters(|c| c.index_fallbacks = c.index_fallbacks.saturating_add(1));
            }
            None
        }
        RuntimeValue::Rope(_) | RuntimeValue::BigInt(_) => {
            update_counters(|c| c.index_fallbacks = c.index_fallbacks.saturating_add(1));
            None
        }
        RuntimeValue::Object(_) | RuntimeValue::Symbol(_) | RuntimeValue::RegExp { .. } => None,
    }
}

/// Converts a guard-eligible scalar argument to `ToIntegerOrInfinity` without
/// invoking user code or string parsing. Returns `None` for strings, objects,
/// symbols, and BigInts so the caller falls back to the observable VM frame.
pub(crate) fn fast_scalar_to_integer_or_infinity(arg: Option<&RuntimeValue>) -> Option<f64> {
    let Some(value) = arg else {
        return Some(0.0);
    };
    let RuntimeValue::Scalar(word) = value else {
        return None;
    };
    if word.is_undefined_or_null() {
        return Some(0.0);
    }
    if let Some(boolean) = word.as_bool() {
        return Some(if boolean { 1.0 } else { 0.0 });
    }
    let number = word.as_number()?;
    if number.is_nan() || number == 0.0 {
        Some(0.0)
    } else if number.is_infinite() {
        Some(number)
    } else {
        Some(number.trunc())
    }
}

fn clamp_slice_index(value: f64, len: usize) -> usize {
    if value == f64::NEG_INFINITY {
        0
    } else if value < 0.0 {
        ((len as f64) + value).max(0.0) as usize
    } else {
        value.min(len as f64) as usize
    }
}

/// Materialize the validated `[from, to)` range of a guarded primitive string,
/// preferring zero-copy validated range descriptors (`Rope::from_shared_slice`
/// / `Rope::slice`) over flat buffer copies when within the backing retention
/// policy.
///
/// Returns `None` only when `receiver` is not a primitive string or the range
/// is invalid.
pub(crate) fn slice_validated_range(
    receiver: &RuntimeValue,
    from: usize,
    to: usize,
) -> Option<(RuntimeValue, bool)> {
    if from >= to {
        return Some((empty_string(), true));
    }
    let len = receiver.string_len()?;
    if from == 0 && to == len {
        return Some((receiver.clone(), true));
    }
    if to - from == 1 {
        let unit = receiver.code_unit_at(from)?;
        let (value, zero_alloc) = single_unit_string(unit);
        if !zero_alloc {
            update_counters(|c| c.copied_bytes = c.copied_bytes.saturating_add(2));
        }
        return Some((value, zero_alloc));
    }
    match receiver {
        RuntimeValue::String(units) => {
            let slice_len = to - from;
            if should_share_slice(units.len(), slice_len)
                && let Some(sliced) = Rope::from_shared_slice(Arc::clone(units), from, to)
            {
                update_counters(|c| {
                    c.slice_deferred_hits = c.slice_deferred_hits.saturating_add(1);
                });
                return Some((RuntimeValue::Rope(sliced), true));
            }
            let copied = (slice_len as u64).saturating_mul(2);
            update_counters(|c| c.copied_bytes = c.copied_bytes.saturating_add(copied));
            Some((RuntimeValue::String(Arc::from(&units[from..to])), false))
        }
        RuntimeValue::Rope(rope) => {
            let sliced = rope.slice(from, to)?;
            update_counters(|c| {
                c.slice_deferred_hits = c.slice_deferred_hits.saturating_add(1);
            });
            Some((RuntimeValue::Rope(sliced), true))
        }
        _ => None,
    }
}

/// Concatenate two validated primitive strings via deferred zero-copy rope
/// materialization (used by Baseline `StringHandoff`).
///
/// Returns `None` on non-string operands or string length overflow so the
/// caller falls back to the exact observable VM path / `RangeError`.
#[cfg(feature = "baseline-jit")]
pub(crate) fn concat_validated_strings(
    lhs: &RuntimeValue,
    rhs: &RuntimeValue,
) -> Option<RuntimeValue> {
    if !lhs.is_string_like() || !rhs.is_string_like() {
        update_counters(|c| c.concat_fallbacks = c.concat_fallbacks.saturating_add(1));
        return None;
    }
    let any_rope = lhs.is_rope() || rhs.is_rope();
    let (joined, copied) = match lhs.concat_deferred(rhs) {
        Ok(pair) => pair,
        Err(_) => {
            update_counters(|c| c.concat_fallbacks = c.concat_fallbacks.saturating_add(1));
            return None;
        }
    };
    let is_deferred_rope = copied == 0 && joined.is_rope();
    update_counters(|c| {
        c.concat_hits = c.concat_hits.saturating_add(1);
        if copied == 0 {
            c.concat_zero_alloc_hits = c.concat_zero_alloc_hits.saturating_add(1);
        }
        if any_rope || joined.is_rope() {
            c.concat_rope_hits = c.concat_rope_hits.saturating_add(1);
        }
        if is_deferred_rope {
            c.concat_deferred_hits = c.concat_deferred_hits.saturating_add(1);
        }
        c.copied_bytes = c.copied_bytes.saturating_add(copied);
    });
    Some(joined)
}

/// Record a guarded `substring` or `substr` hit from a Baseline validated-range
/// handoff.
#[cfg(feature = "baseline-jit")]
pub(crate) fn record_baseline_slice_hit(substring: bool, is_rope: bool, zero_alloc: bool) {
    update_counters(|c| {
        if substring {
            c.substring_hits = c.substring_hits.saturating_add(1);
            if zero_alloc {
                c.substring_zero_alloc_hits = c.substring_zero_alloc_hits.saturating_add(1);
            }
            if is_rope {
                c.substring_rope_hits = c.substring_rope_hits.saturating_add(1);
            }
        } else {
            c.substr_hits = c.substr_hits.saturating_add(1);
            if zero_alloc {
                c.substr_zero_alloc_hits = c.substr_zero_alloc_hits.saturating_add(1);
            }
            if is_rope {
                c.substr_rope_hits = c.substr_rope_hits.saturating_add(1);
            }
        }
    });
}

/// Extract a needle's UTF-16 units without heap allocation: borrows contiguous
/// `String` or single-slice `Rope` storage directly, or copies a bounded
/// multi-leaf rope needle (`<= MAX_STACK_ROPE_NEEDLE`) into caller stack space.
fn borrow_or_stack_needle<'a>(
    search: &'a RuntimeValue,
    stack_buf: &'a mut [u16; MAX_STACK_ROPE_NEEDLE],
) -> Option<&'a [u16]> {
    if let Some(units) = search.as_utf16() {
        return Some(units);
    }
    if let RuntimeValue::Rope(rope) = search
        && rope.len() <= MAX_STACK_ROPE_NEEDLE
    {
        let mut len = 0usize;
        for chunk in rope.chunks() {
            stack_buf[len..len + chunk.len()].copy_from_slice(chunk);
            len += chunk.len();
        }
        return Some(&stack_buf[..len]);
    }
    None
}

/// `String.fromCharCode` and `String.fromCodePoint` of Numbers alone run no
/// script, so the call needs no builtin frame and no second copy of its list.
/// Anything else, a range error included, takes the frame.
fn string_of_numbers(method: BuiltinFrame, args: &[RuntimeValue]) -> Option<RuntimeValue> {
    let build = match method {
        BuiltinFrame::FromCharCode => crate::strings::from_char_code,
        BuiltinFrame::FromCodePoint => crate::strings::from_code_point,
        _ => return None,
    };
    let numbers = args
        .iter()
        .map(|value| match value {
            RuntimeValue::Scalar(word) => word.as_number(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let units = build(&numbers).ok()?;
    (units.len() <= crate::compiler::MAX_STRING_UNITS).then(|| RuntimeValue::String(units.into()))
}

/// Guarded fast path for plain primitive string `charAt`, `charCodeAt`,
/// `codePointAt`, `slice`, and `concat` calls before entering a VM builtin
/// frame.
///
/// Returns `Ok(Some(value))` on a verified guard hit (spending 1 budget unit),
/// `Ok(None)` on any guard miss or overflow so the full observable VM frame
/// executes in the callee's realm, or `Err(Error::BudgetExceeded(offset))` when
/// the execution budget is exhausted.
pub(crate) fn try_string_method_call(
    method: BuiltinFrame,
    receiver: &RuntimeValue,
    args: &[RuntimeValue],
) -> Result<Option<RuntimeValue>, Error> {
    if let Some(value) = string_of_numbers(method, args) {
        return Ok(Some(value));
    }
    if !matches!(
        method,
        BuiltinFrame::StringCharAt
            | BuiltinFrame::StringCharCodeAt
            | BuiltinFrame::StringCodePointAt
            | BuiltinFrame::StringSlice
            | BuiltinFrame::StringSubstring
            | BuiltinFrame::StringSubstr
            | BuiltinFrame::StringConcat(_)
            | BuiltinFrame::StringStartsWith
            | BuiltinFrame::StringEndsWith
            | BuiltinFrame::StringIncludes
            | BuiltinFrame::StringIndexOf
            | BuiltinFrame::StringLastIndexOf
    ) {
        return Ok(None);
    }

    let Some(len) = receiver.string_len() else {
        update_counters(|c| match method {
            BuiltinFrame::StringCharAt => {
                c.char_at_fallbacks = c.char_at_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringCharCodeAt => {
                c.char_code_at_fallbacks = c.char_code_at_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringCodePointAt => {
                c.code_point_at_fallbacks = c.code_point_at_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringSlice => c.slice_fallbacks = c.slice_fallbacks.saturating_add(1),
            BuiltinFrame::StringSubstring => {
                c.substring_fallbacks = c.substring_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringSubstr => c.substr_fallbacks = c.substr_fallbacks.saturating_add(1),
            BuiltinFrame::StringConcat(_) => {
                c.concat_fallbacks = c.concat_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringStartsWith => {
                c.starts_with_fallbacks = c.starts_with_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringEndsWith => {
                c.ends_with_fallbacks = c.ends_with_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringIncludes => {
                c.includes_fallbacks = c.includes_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringIndexOf => {
                c.index_of_fallbacks = c.index_of_fallbacks.saturating_add(1)
            }
            BuiltinFrame::StringLastIndexOf => {
                c.last_index_of_fallbacks = c.last_index_of_fallbacks.saturating_add(1)
            }
            _ => {}
        });
        return Ok(None);
    };
    let is_rope = receiver.is_rope();

    match method {
        BuiltinFrame::StringCharAt => {
            let Some(pos) = fast_scalar_to_integer_or_infinity(args.first()) else {
                update_counters(|c| c.char_at_fallbacks = c.char_at_fallbacks.saturating_add(1));
                return Ok(None);
            };
            let (result, zero_alloc) = if pos < 0.0 || pos >= len as f64 {
                (empty_string(), true)
            } else {
                let unit = receiver.code_unit_at(pos as usize).expect("in range");
                single_unit_string(unit)
            };
            update_counters(|c| {
                c.char_at_hits = c.char_at_hits.saturating_add(1);
                if zero_alloc {
                    c.char_at_zero_alloc_hits = c.char_at_zero_alloc_hits.saturating_add(1);
                }
                if is_rope {
                    c.char_at_rope_hits = c.char_at_rope_hits.saturating_add(1);
                }
            });
            Ok(Some(result))
        }
        BuiltinFrame::StringCharCodeAt => {
            let Some(pos) = fast_scalar_to_integer_or_infinity(args.first()) else {
                update_counters(|c| {
                    c.char_code_at_fallbacks = c.char_code_at_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let result = if pos < 0.0 || pos >= len as f64 {
                Word::from_number_purified(f64::NAN).into()
            } else {
                let unit = receiver.code_unit_at(pos as usize).expect("in range");
                Word::from_i32(i32::from(unit)).into()
            };
            update_counters(|c| {
                c.char_code_at_hits = c.char_code_at_hits.saturating_add(1);
                if is_rope {
                    c.char_code_at_rope_hits = c.char_code_at_rope_hits.saturating_add(1);
                }
            });
            Ok(Some(result))
        }
        BuiltinFrame::StringCodePointAt => {
            let Some(pos) = fast_scalar_to_integer_or_infinity(args.first()) else {
                update_counters(|c| {
                    c.code_point_at_fallbacks = c.code_point_at_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let result = if pos < 0.0 || pos >= len as f64 {
                Word::UNDEFINED.into()
            } else {
                let index = pos as usize;
                let first = receiver.code_unit_at(index).expect("in range");
                let cp = if (0xD800..=0xDBFF).contains(&first)
                    && let Some(second @ 0xDC00..=0xDFFF) = receiver.code_unit_at(index + 1)
                {
                    0x10000 + ((u32::from(first) - 0xD800) << 10) + (u32::from(second) - 0xDC00)
                } else {
                    u32::from(first)
                };
                Word::from_i32(cp as i32).into()
            };
            update_counters(|c| {
                c.code_point_at_hits = c.code_point_at_hits.saturating_add(1);
                if is_rope {
                    c.code_point_at_rope_hits = c.code_point_at_rope_hits.saturating_add(1);
                }
            });
            Ok(Some(result))
        }
        BuiltinFrame::StringSlice => {
            let Some(start) = fast_scalar_to_integer_or_infinity(args.first()) else {
                update_counters(|c| c.slice_fallbacks = c.slice_fallbacks.saturating_add(1));
                return Ok(None);
            };
            let end = match args.get(1) {
                None => len as f64,
                Some(RuntimeValue::Scalar(word)) if word.is_undefined() => len as f64,
                other => match fast_scalar_to_integer_or_infinity(other) {
                    Some(value) => value,
                    None => {
                        update_counters(|c| {
                            c.slice_fallbacks = c.slice_fallbacks.saturating_add(1);
                        });
                        return Ok(None);
                    }
                },
            };
            let from = clamp_slice_index(start, len);
            let to = clamp_slice_index(end, len);
            let Some((result, zero_alloc)) = slice_validated_range(receiver, from, to) else {
                update_counters(|c| c.slice_fallbacks = c.slice_fallbacks.saturating_add(1));
                return Ok(None);
            };
            update_counters(|c| {
                c.slice_hits = c.slice_hits.saturating_add(1);
                if zero_alloc {
                    c.slice_zero_alloc_hits = c.slice_zero_alloc_hits.saturating_add(1);
                }
                if is_rope {
                    c.slice_rope_hits = c.slice_rope_hits.saturating_add(1);
                }
            });
            Ok(Some(result))
        }
        BuiltinFrame::StringSubstring | BuiltinFrame::StringSubstr => {
            let substring = matches!(method, BuiltinFrame::StringSubstring);
            let Some(start) = fast_scalar_to_integer_or_infinity(args.first()) else {
                update_counters(|c| {
                    if substring {
                        c.substring_fallbacks = c.substring_fallbacks.saturating_add(1);
                    } else {
                        c.substr_fallbacks = c.substr_fallbacks.saturating_add(1);
                    }
                });
                return Ok(None);
            };
            let second = match args.get(1) {
                None => None,
                Some(RuntimeValue::Scalar(word)) if word.is_undefined() => None,
                other => match fast_scalar_to_integer_or_infinity(other) {
                    Some(value) => Some(value),
                    None => {
                        update_counters(|c| {
                            if substring {
                                c.substring_fallbacks = c.substring_fallbacks.saturating_add(1);
                            } else {
                                c.substr_fallbacks = c.substr_fallbacks.saturating_add(1);
                            }
                        });
                        return Ok(None);
                    }
                },
            };
            let (from, to) = if substring {
                crate::strings::substring_range(len, start, second)
            } else {
                crate::strings::substr_range(len, start, second)
            };
            let Some((result, zero_alloc)) = slice_validated_range(receiver, from, to) else {
                update_counters(|c| {
                    if substring {
                        c.substring_fallbacks = c.substring_fallbacks.saturating_add(1);
                    } else {
                        c.substr_fallbacks = c.substr_fallbacks.saturating_add(1);
                    }
                });
                return Ok(None);
            };
            update_counters(|c| {
                if substring {
                    c.substring_hits = c.substring_hits.saturating_add(1);
                    if zero_alloc {
                        c.substring_zero_alloc_hits = c.substring_zero_alloc_hits.saturating_add(1);
                    }
                    if is_rope {
                        c.substring_rope_hits = c.substring_rope_hits.saturating_add(1);
                    }
                } else {
                    c.substr_hits = c.substr_hits.saturating_add(1);
                    if zero_alloc {
                        c.substr_zero_alloc_hits = c.substr_zero_alloc_hits.saturating_add(1);
                    }
                    if is_rope {
                        c.substr_rope_hits = c.substr_rope_hits.saturating_add(1);
                    }
                }
            });
            Ok(Some(result))
        }
        BuiltinFrame::StringConcat(_) => {
            if args.len() > MAX_FAST_CONCAT_ARGS || !args.iter().all(RuntimeValue::is_string_like) {
                update_counters(|c| c.concat_fallbacks = c.concat_fallbacks.saturating_add(1));
                return Ok(None);
            }
            let mut acc = receiver.clone();
            let mut any_rope = is_rope;
            let mut zero_alloc = true;
            let mut copied_total = 0u64;
            let mut deferred_rope = false;
            for arg in args {
                if arg.is_rope() {
                    any_rope = true;
                }
                if arg.string_len() == Some(0) {
                    continue;
                }
                if acc.string_len() == Some(0) {
                    acc = arg.clone();
                    continue;
                }
                match acc.concat_deferred(arg) {
                    Ok((joined, copied)) => {
                        if copied > 0 {
                            zero_alloc = false;
                            copied_total = copied_total.saturating_add(copied);
                        } else if joined.is_rope() {
                            deferred_rope = true;
                        }
                        if joined.is_rope() {
                            any_rope = true;
                        }
                        acc = joined;
                    }
                    Err(Error::StringOverflow | Error::StringLimit) => {
                        // Fall back to the callee-realm VM frame so overflow
                        // throws the exact callee-realm RangeError with frame info.
                        update_counters(|c| {
                            c.concat_fallbacks = c.concat_fallbacks.saturating_add(1);
                        });
                        return Ok(None);
                    }
                    Err(error) => return Err(error),
                }
            }
            update_counters(|c| {
                c.concat_hits = c.concat_hits.saturating_add(1);
                if zero_alloc {
                    c.concat_zero_alloc_hits = c.concat_zero_alloc_hits.saturating_add(1);
                }
                if any_rope {
                    c.concat_rope_hits = c.concat_rope_hits.saturating_add(1);
                }
                if deferred_rope {
                    c.concat_deferred_hits = c.concat_deferred_hits.saturating_add(1);
                }
                c.copied_bytes = c.copied_bytes.saturating_add(copied_total);
            });
            Ok(Some(acc))
        }
        BuiltinFrame::StringStartsWith => {
            let Some(search) = args.first().filter(|arg| arg.is_string_like()) else {
                update_counters(|c| {
                    c.starts_with_fallbacks = c.starts_with_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let Some(pos) = fast_scalar_to_integer_or_infinity(args.get(1)) else {
                update_counters(|c| {
                    c.starts_with_fallbacks = c.starts_with_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let search_len = search.string_len().expect("search verified string-like");
            let start = if pos <= 0.0 {
                0
            } else {
                pos.min(len as f64) as usize
            };
            let matched = if search_len == 0 {
                true
            } else if len - start < search_len {
                false
            } else {
                match (receiver, search) {
                    (RuntimeValue::String(hay), RuntimeValue::String(needle)) => {
                        hay[start..start + search_len] == needle[..]
                    }
                    _ => {
                        let Ok(hay_rope) = receiver.clone().into_rope() else {
                            update_counters(|c| {
                                c.starts_with_fallbacks = c.starts_with_fallbacks.saturating_add(1);
                            });
                            return Ok(None);
                        };
                        let Some(sliced) = hay_rope.slice(start, start + search_len) else {
                            update_counters(|c| {
                                c.starts_with_fallbacks = c.starts_with_fallbacks.saturating_add(1);
                            });
                            return Ok(None);
                        };
                        match RuntimeValue::Rope(sliced)
                            .eq_strings_bounded(search, HOST_STRING_LIMIT)
                        {
                            Ok(eq) => eq,
                            Err(_) => {
                                update_counters(|c| {
                                    c.starts_with_fallbacks =
                                        c.starts_with_fallbacks.saturating_add(1);
                                });
                                return Ok(None);
                            }
                        }
                    }
                }
            };
            let any_rope = is_rope || search.is_rope();
            update_counters(|c| {
                c.starts_with_hits = c.starts_with_hits.saturating_add(1);
                if any_rope {
                    c.starts_with_rope_hits = c.starts_with_rope_hits.saturating_add(1);
                }
            });
            Ok(Some(Word::from_bool(matched).into()))
        }
        BuiltinFrame::StringEndsWith => {
            let Some(search) = args.first().filter(|arg| arg.is_string_like()) else {
                update_counters(|c| {
                    c.ends_with_fallbacks = c.ends_with_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let end = match args.get(1) {
                None => len,
                Some(RuntimeValue::Scalar(word)) if *word == Word::UNDEFINED => len,
                arg => {
                    let Some(pos) = fast_scalar_to_integer_or_infinity(arg) else {
                        update_counters(|c| {
                            c.ends_with_fallbacks = c.ends_with_fallbacks.saturating_add(1);
                        });
                        return Ok(None);
                    };
                    if pos <= 0.0 {
                        0
                    } else {
                        pos.min(len as f64) as usize
                    }
                }
            };
            let search_len = search.string_len().expect("search verified string-like");
            let matched = if search_len == 0 {
                true
            } else if end < search_len {
                false
            } else {
                let start = end - search_len;
                match (receiver, search) {
                    (RuntimeValue::String(hay), RuntimeValue::String(needle)) => {
                        hay[start..end] == needle[..]
                    }
                    _ => {
                        let Ok(hay_rope) = receiver.clone().into_rope() else {
                            update_counters(|c| {
                                c.ends_with_fallbacks = c.ends_with_fallbacks.saturating_add(1);
                            });
                            return Ok(None);
                        };
                        let Some(sliced) = hay_rope.slice(start, end) else {
                            update_counters(|c| {
                                c.ends_with_fallbacks = c.ends_with_fallbacks.saturating_add(1);
                            });
                            return Ok(None);
                        };
                        match RuntimeValue::Rope(sliced)
                            .eq_strings_bounded(search, HOST_STRING_LIMIT)
                        {
                            Ok(eq) => eq,
                            Err(_) => {
                                update_counters(|c| {
                                    c.ends_with_fallbacks = c.ends_with_fallbacks.saturating_add(1);
                                });
                                return Ok(None);
                            }
                        }
                    }
                }
            };
            let any_rope = is_rope || search.is_rope();
            update_counters(|c| {
                c.ends_with_hits = c.ends_with_hits.saturating_add(1);
                if any_rope {
                    c.ends_with_rope_hits = c.ends_with_rope_hits.saturating_add(1);
                }
            });
            Ok(Some(Word::from_bool(matched).into()))
        }
        BuiltinFrame::StringIncludes => {
            let Some(search) = args.first().filter(|arg| arg.is_string_like()) else {
                update_counters(|c| {
                    c.includes_fallbacks = c.includes_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let Some(pos) = fast_scalar_to_integer_or_infinity(args.get(1)) else {
                update_counters(|c| {
                    c.includes_fallbacks = c.includes_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let search_len = search.string_len().expect("search verified string-like");
            let start = if pos <= 0.0 {
                0
            } else {
                pos.min(len as f64) as usize
            };
            let mut needle_stack = [0u16; MAX_STACK_ROPE_NEEDLE];
            let mut used_rope_search = false;
            let matched = if search_len == 0 {
                true
            } else if len - start < search_len {
                false
            } else if let (Some(hay), Some(needle)) = (
                receiver.as_utf16(),
                borrow_or_stack_needle(search, &mut needle_stack),
            ) {
                crate::strings::includes(hay, needle, Some(start as f64))
            } else if let RuntimeValue::Rope(rope) = receiver
                && let Some(needle) = borrow_or_stack_needle(search, &mut needle_stack)
            {
                match rope.find_units_bounded(needle, start, HOST_STRING_LIMIT) {
                    Ok(hit) => {
                        used_rope_search = true;
                        hit.is_some()
                    }
                    Err(_) => {
                        update_counters(|c| {
                            c.includes_fallbacks = c.includes_fallbacks.saturating_add(1);
                        });
                        return Ok(None);
                    }
                }
            } else {
                update_counters(|c| {
                    c.includes_fallbacks = c.includes_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let any_rope = is_rope || search.is_rope();
            update_counters(|c| {
                c.includes_hits = c.includes_hits.saturating_add(1);
                if any_rope {
                    c.includes_rope_hits = c.includes_rope_hits.saturating_add(1);
                }
                if used_rope_search {
                    c.rope_search_hits = c.rope_search_hits.saturating_add(1);
                }
            });
            Ok(Some(Word::from_bool(matched).into()))
        }
        BuiltinFrame::StringIndexOf => {
            let Some(search) = args.first().filter(|arg| arg.is_string_like()) else {
                update_counters(|c| {
                    c.index_of_fallbacks = c.index_of_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let Some(pos) = fast_scalar_to_integer_or_infinity(args.get(1)) else {
                update_counters(|c| {
                    c.index_of_fallbacks = c.index_of_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let search_len = search.string_len().expect("search verified string-like");
            let start = if pos <= 0.0 {
                0
            } else {
                pos.min(len as f64) as usize
            };
            let mut needle_stack = [0u16; MAX_STACK_ROPE_NEEDLE];
            let mut used_rope_search = false;
            let found = if search_len == 0 {
                Some(start)
            } else if len - start < search_len {
                None
            } else if let (Some(hay), Some(needle)) = (
                receiver.as_utf16(),
                borrow_or_stack_needle(search, &mut needle_stack),
            ) {
                crate::strings::find_from(hay, needle, start)
            } else if let RuntimeValue::Rope(rope) = receiver
                && let Some(needle) = borrow_or_stack_needle(search, &mut needle_stack)
            {
                match rope.find_units_bounded(needle, start, HOST_STRING_LIMIT) {
                    Ok(hit) => {
                        used_rope_search = true;
                        hit
                    }
                    Err(_) => {
                        update_counters(|c| {
                            c.index_of_fallbacks = c.index_of_fallbacks.saturating_add(1);
                        });
                        return Ok(None);
                    }
                }
            } else {
                update_counters(|c| {
                    c.index_of_fallbacks = c.index_of_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let any_rope = is_rope || search.is_rope();
            update_counters(|c| {
                c.index_of_hits = c.index_of_hits.saturating_add(1);
                if any_rope {
                    c.index_of_rope_hits = c.index_of_rope_hits.saturating_add(1);
                }
                if used_rope_search {
                    c.rope_search_hits = c.rope_search_hits.saturating_add(1);
                }
            });
            let result = match found {
                Some(index) => Word::from_number_purified(index as f64),
                None => Word::from_i32(-1),
            };
            Ok(Some(result.into()))
        }
        BuiltinFrame::StringLastIndexOf => {
            let Some(search) = args.first().filter(|arg| arg.is_string_like()) else {
                update_counters(|c| {
                    c.last_index_of_fallbacks = c.last_index_of_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let pos = match args.get(1) {
                None => None,
                Some(RuntimeValue::Scalar(word)) if *word == Word::UNDEFINED => None,
                Some(RuntimeValue::Scalar(word)) if *word == Word::NULL => Some(0.0),
                Some(RuntimeValue::Scalar(word)) => {
                    if let Some(boolean) = word.as_bool() {
                        Some(if boolean { 1.0 } else { 0.0 })
                    } else if let Some(number) = word.as_number() {
                        Some(number)
                    } else {
                        update_counters(|c| {
                            c.last_index_of_fallbacks = c.last_index_of_fallbacks.saturating_add(1);
                        });
                        return Ok(None);
                    }
                }
                _ => {
                    update_counters(|c| {
                        c.last_index_of_fallbacks = c.last_index_of_fallbacks.saturating_add(1);
                    });
                    return Ok(None);
                }
            };
            let mut needle_stack = [0u16; MAX_STACK_ROPE_NEEDLE];
            let Some(needle) = borrow_or_stack_needle(search, &mut needle_stack) else {
                update_counters(|c| {
                    c.last_index_of_fallbacks = c.last_index_of_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let mut used_rope_search = false;
            let found = if let Some(hay) = receiver.as_utf16() {
                crate::strings::last_index_of(hay, needle, pos)
            } else if let RuntimeValue::Rope(rope) = receiver {
                let max_start = match pos {
                    None => len,
                    Some(n) if n.is_nan() => len,
                    Some(n) if n <= 0.0 => 0,
                    Some(n) => n.trunc().min(len as f64) as usize,
                };
                match rope.rfind_units_bounded(needle, max_start, HOST_STRING_LIMIT) {
                    Ok(hit) => {
                        used_rope_search = true;
                        hit
                    }
                    Err(_) => {
                        update_counters(|c| {
                            c.last_index_of_fallbacks = c.last_index_of_fallbacks.saturating_add(1);
                        });
                        return Ok(None);
                    }
                }
            } else {
                update_counters(|c| {
                    c.last_index_of_fallbacks = c.last_index_of_fallbacks.saturating_add(1);
                });
                return Ok(None);
            };
            let any_rope = is_rope || search.is_rope();
            update_counters(|c| {
                c.last_index_of_hits = c.last_index_of_hits.saturating_add(1);
                if any_rope {
                    c.last_index_of_rope_hits = c.last_index_of_rope_hits.saturating_add(1);
                }
                if used_rope_search {
                    c.rope_search_hits = c.rope_search_hits.saturating_add(1);
                }
            });
            let result = match found {
                Some(index) => Word::from_number_purified(index as f64),
                None => Word::from_i32(-1),
            };
            Ok(Some(result.into()))
        }
        _ => Ok(None),
    }
}
