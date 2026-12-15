// SPDX-License-Identifier: BSD-3-Clause
//! Scratch for exactly one non-collecting native entry. Synthetic handles
//! name slots, never pointers. The input banks stay live and immovable
//! during the call. No reference or handle escapes to a VM callback.

use super::exit::{Phase, Writeback};
use crate::baseline::{ExecError, is_valid_js_scalar};
use crate::interpreter::RuntimeValue;
use crate::values::{NOT_CELL_MASK, ValueBits};

const MAX_RETAINED_BYTES: usize = 64 * 1024;
const CELL_HANDLE_INDEX_MASK: u64 = 0x0000_0000_FFFF_FFF8;
pub(in crate::baseline) const CELL_OBJECT_BIT: u64 = 1u64 << 40;
pub(in crate::baseline) const CELL_CALLABLE_BIT: u64 = 1u64 << 41;

// A pristine method inserted by a string lookup is the same callable as
// one supplied in an argument. Give both paths identical metadata.
fn cell_flags(value: &RuntimeValue) -> u64 {
    let math_tag = value
        .math_builtin_name()
        .and_then(crate::baseline::numeric::math::MathIntrinsic::from_name)
        .map_or(0, crate::baseline::numeric::math::MathIntrinsic::tag);
    let obj_bit = if matches!(value, RuntimeValue::Object(_)) {
        CELL_OBJECT_BIT
    } else {
        0
    };
    let callable_bit = if matches!(value, RuntimeValue::Object(obj) if obj.is_callback()) {
        CELL_CALLABLE_BIT
    } else {
        0
    };
    (u64::from(math_tag) << 32) | obj_bit | callable_bit
}

pub(in crate::baseline) enum Source {
    Slot(usize),
    // When native code overwrites a local, its old contents may still
    // supply another local or the return value, even in a permutation.
    Moved(RuntimeValue),
}

// Rebuilt from typed input banks on every entry, including resumes after
// arbitrary VM mutations. Never infer roots from machine word patterns.
// A map covers at most MAX_FRAME_SLOTS. Extra actuals are always retained.
#[derive(Default)]
pub(super) struct Cells {
    first: u64,
    wide: Vec<u16>,
}

impl Cells {
    fn record(&mut self, i: usize, value: &RuntimeValue, growths: &mut usize) {
        if !matches!(value, RuntimeValue::Object(_) | RuntimeValue::Symbol(_)) {
            return;
        }
        if i < 64 {
            self.first |= 1u64 << i;
        } else if i < crate::baseline::safepoint::MAX_FRAME_SLOTS {
            *growths += usize::from(self.wide.len() == self.wide.capacity());
            self.wide.push(i as u16);
        }
    }

    fn clear_locals(&mut self, n: usize) {
        self.first &= u64::MAX.checked_shl(n.min(64) as u32).unwrap_or(0);
        if n > 64 {
            self.wide.retain(|&i| usize::from(i) >= n);
        }
    }

    pub(super) fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        let mut bits = self.first;
        std::iter::from_fn(move || {
            if bits == 0 {
                return None;
            }
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            Some(i)
        })
        .chain(self.wide.iter().copied().map(usize::from))
    }
}

#[derive(Default)]
pub(in crate::baseline) struct FrameScratch {
    pub(in crate::baseline) inlined: usize,
    pub(super) phase: Phase,
    pub(super) cells: Cells,
    pub(in crate::baseline) words: Vec<u64>,
    pub(in crate::baseline) non_scalars: Vec<Source>,
    pub(in crate::baseline) publications:
        Vec<Option<crate::baseline::property_fast::FastPropertyPublication>>,
    pub(in crate::baseline) native_hits: u64,
    pub(in crate::baseline) store_replays: u64,
    pub(in crate::baseline) property_cell_gets: u64,
    pub(in crate::baseline) property_cell_stores: u64,
    pub(in crate::baseline) property_cell_write_backs: u64,
    pub(in crate::baseline) property_bases: Vec<u64>,
    pub(in crate::baseline) property_values: Vec<u64>,
    pub(in crate::baseline) property_log: Vec<u64>,
    pub(in crate::baseline) property_store_plans:
        Vec<Option<crate::baseline::property_fast::FastStoreProof>>,
    pub(in crate::baseline) property_cells: Vec<u64>,
    pub(in crate::baseline) property_cell_keys: Vec<(u64, u32)>,
    pub(in crate::baseline) property_cell_plans:
        Vec<Option<crate::baseline::property_fast::FastStoreProof>>,
    pub(in crate::baseline) growths: usize,
    pub(in crate::baseline) borrowed_inputs: usize,
    pub(in crate::baseline) output_clones: usize,
    pub(in crate::baseline) has_string_like: bool,
    pub(in crate::baseline) has_dynamic_string_like: bool,
    pub(in crate::baseline) seen_objects: Vec<(crate::objects::Value, u64)>,
    pub(in crate::baseline) string_cell_descriptors: Vec<u64>,
    pub(in crate::baseline) string_cell_data: Vec<u64>,
    pub(in crate::baseline) string_rope_nodes: Vec<[u64; 2]>,
    pub(in crate::baseline) math_intrinsic_hits: u64,
    pub(in crate::baseline) math_lookup_hits: u64,
    pub(in crate::baseline) math_scope_hits: u64,
    pub(in crate::baseline) math_scope_fallbacks: u64,
    pub(in crate::baseline) profile_timings: bool,
    pub(in crate::baseline) entry_setup_nanos: u64,
    pub(in crate::baseline) native_call_nanos: u64,
}

fn scalar(word: u64) -> Result<RuntimeValue, ExecError> {
    let bits = ValueBits::from_raw(word);
    if !is_valid_js_scalar(bits) {
        return Err(ExecError::InvalidScalarBits(word));
    }
    Ok(RuntimeValue::Scalar(bits))
}

fn index(word: u64) -> Option<usize> {
    let base = word & CELL_HANDLE_INDEX_MASK;
    (base >= 16 && word & NOT_CELL_MASK == 0 && word & 7 == 0)
        .then(|| ((base >> 3) as usize).wrapping_sub(2))
}

impl FrameScratch {
    pub(in crate::baseline) fn token(index: usize) -> Result<u64, ExecError> {
        (index as u64)
            .checked_add(2)
            .and_then(|n| n.checked_mul(8))
            .filter(|w| *w <= CELL_HANDLE_INDEX_MASK && w & NOT_CELL_MASK == 0)
            .ok_or(ExecError::NonScalarTableOverflow)
    }

    pub(in crate::baseline) fn retained(&self) -> usize {
        self.cells.wide.capacity() * size_of::<u16>()
            + self.words.capacity() * size_of::<u64>()
            + self.non_scalars.capacity() * size_of::<Source>()
            + self.property_bases.capacity() * size_of::<u64>()
            + self.property_values.capacity() * size_of::<u64>()
            + self.property_log.capacity() * size_of::<u64>()
            + self.property_store_plans.capacity()
                * size_of::<Option<crate::baseline::property_fast::FastStoreProof>>()
            + self.property_cells.capacity() * size_of::<u64>()
            + self.property_cell_keys.capacity() * size_of::<(u64, u32)>()
            + self.property_cell_plans.capacity()
                * size_of::<Option<crate::baseline::property_fast::FastStoreProof>>()
            + self.seen_objects.capacity() * size_of::<(crate::objects::Value, u64)>()
            + self.string_cell_descriptors.capacity() * size_of::<u64>()
            + self.string_cell_data.capacity() * size_of::<u64>()
            + self.string_rope_nodes.capacity() * size_of::<[u64; 2]>()
    }

    /// The handle word of the register at `position` of the marshaled frame (locals, then
    /// arguments, then constants), or `None` if the register holds a scalar.
    pub(in crate::baseline) fn handle_of(&self, position: usize) -> Option<u64> {
        // Array descriptors must compare the complete word, including its
        // object and callable flags, with the native register at entry.
        let word = *self.words.get(position)?;
        match self.non_scalars.get(index(word)?) {
            Some(Source::Slot(i)) if *i == position => Some(word),
            _ => None,
        }
    }

    // Newly linked children have undefined locals. A shadow can
    // restore only scalar words. Index argument owners (notably CALLEE)
    // before exposing the reconstructed frame to the collector.
    pub(in crate::baseline) fn child_roots(&mut self, n: usize, args: &[RuntimeValue]) {
        self.cells.first = 0;
        self.cells.wide.clear();
        for (i, value) in args.iter().enumerate() {
            self.cells.record(n + i, value, &mut self.growths);
        }
    }

    pub(in crate::baseline) fn recycle(&mut self) {
        // The tier owns this outstanding writeback until it has decoded
        // the exit PC. No script or collection can run in between.
        if self.phase == Phase::Pending {
            return;
        }
        self.phase = Phase::Direct;
        fn clear<T>(v: &mut Vec<T>) {
            if v.capacity() > MAX_RETAINED_BYTES / size_of::<T>() {
                *v = Vec::new();
            } else {
                v.clear();
            }
        }
        clear(&mut self.words);
        clear(&mut self.non_scalars);
        clear(&mut self.property_bases);
        clear(&mut self.property_values);
        clear(&mut self.property_log);
        clear(&mut self.property_store_plans);
        clear(&mut self.property_cells);
        clear(&mut self.property_cell_keys);
        clear(&mut self.property_cell_plans);
        clear(&mut self.publications);
        clear(&mut self.seen_objects);
        clear(&mut self.string_cell_descriptors);
        clear(&mut self.string_cell_data);
        clear(&mut self.string_rope_nodes);
        self.has_string_like = false;
        self.has_dynamic_string_like = false;
    }

    #[inline]
    fn note_string_like(&mut self, value: &RuntimeValue, dynamic: bool) {
        if self.has_string_like && (!dynamic || self.has_dynamic_string_like) {
            return;
        }
        if value.string_len().is_some()
            || matches!(
                value,
                RuntimeValue::Object(object) if object.baseline_string_builtin_kind().is_some()
            )
        {
            self.has_string_like = true;
            if dynamic {
                self.has_dynamic_string_like = true;
            }
        }
    }

    pub(in crate::baseline) fn marshal(
        &mut self,
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
        constants: &[RuntimeValue],
    ) -> Result<(), ExecError> {
        self.cells.first = 0;
        self.cells.wide.clear();
        self.has_string_like = false;
        self.has_dynamic_string_like = false;
        debug_assert!(
            self.words.is_empty()
                && self.non_scalars.is_empty()
                && self.property_bases.is_empty()
                && self.property_values.is_empty()
                && self.property_log.is_empty()
                && self.property_store_plans.is_empty()
                && self.property_cells.is_empty()
                && self.property_cell_keys.is_empty()
                && self.property_cell_plans.is_empty()
        );
        let n = locals.len() + args.len() + constants.len();
        self.growths += usize::from(n > self.words.capacity());
        self.words.reserve(n);
        for (i, value) in locals.iter().chain(args).chain(constants).enumerate() {
            let word = if let RuntimeValue::Scalar(bits) = value {
                if !is_valid_js_scalar(*bits) {
                    return Err(ExecError::InvalidScalarBits(bits.raw()));
                }
                bits.raw()
            } else {
                let base_handle = Self::token(self.non_scalars.len())?;
                let handle = base_handle | cell_flags(value);
                let is_dynamic = i < locals.len() + args.len();
                self.note_string_like(value, is_dynamic);
                self.growths += usize::from(self.non_scalars.len() == self.non_scalars.capacity());
                if is_dynamic {
                    self.cells.record(i, value, &mut self.growths);
                }
                self.non_scalars.push(Source::Slot(i));
                handle
            };
            self.words.push(word);
        }
        self.borrowed_inputs += self.non_scalars.len();
        Ok(())
    }

    /// Publishes one value for a guarded own-slot load and returns its
    /// synthetic handle word. The value lives only for this entry.
    pub(in crate::baseline) fn publish(&mut self, value: RuntimeValue) -> Result<u64, ExecError> {
        if let RuntimeValue::Scalar(bits) = value {
            if !is_valid_js_scalar(bits) {
                return Err(ExecError::InvalidScalarBits(bits.raw()));
            }
            return Ok(bits.raw());
        }
        let handle = Self::token(self.non_scalars.len())? | cell_flags(&value);
        self.note_string_like(&value, true);
        self.growths += usize::from(self.non_scalars.len() == self.non_scalars.capacity());
        self.non_scalars.push(Source::Moved(value));
        self.borrowed_inputs += 1;
        Ok(handle)
    }

    fn decode(
        &mut self,
        word: u64,
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
        constants: &[RuntimeValue],
    ) -> Result<RuntimeValue, ExecError> {
        let Some(k) = index(word) else {
            return scalar(word);
        };
        let source = match self
            .non_scalars
            .get(k)
            .ok_or(ExecError::InvalidScalarBits(word))?
        {
            Source::Moved(value) => value,
            Source::Slot(i) if *i < locals.len() => &locals[*i],
            Source::Slot(i) if *i < locals.len() + args.len() => &args[*i - locals.len()],
            Source::Slot(i) => &constants[*i - locals.len() - args.len()],
        };
        self.output_clones += 1;
        Ok(source.clone())
    }

    /// Resolve a marshaled non-scalar source back to its live `RuntimeValue`
    /// without cloning.
    pub(in crate::baseline) fn source_value<'a>(
        source: &'a Source,
        locals: &'a [RuntimeValue],
        args: &'a [RuntimeValue],
        constants: &'a [RuntimeValue],
    ) -> &'a RuntimeValue {
        match source {
            Source::Moved(value) => value,
            Source::Slot(i) if *i < locals.len() => &locals[*i],
            Source::Slot(i) if *i < locals.len() + args.len() => &args[*i - locals.len()],
            Source::Slot(i) => &constants[*i - locals.len() - args.len()],
        }
    }

    /// Append one per-activation callee-identity guard word per guarded inline site
    /// after `marshal`. Each word is the exact marshaled handle of the unique local or
    /// argument that currently holds the expected direct script function, or `0` when
    /// the target changed, is ambiguous, or is not a chainable script callback. No
    /// persistent object reference is retained on compiled code.
    pub(in crate::baseline) fn append_guarded_words(
        &mut self,
        slots: &[crate::baseline::function::GuardedCalleeSlot],
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
        constants: &[RuntimeValue],
    ) {
        if slots.is_empty() {
            return;
        }
        let scan = locals.len() + args.len();
        let value_at = |k: usize| -> Option<&RuntimeValue> {
            match self.non_scalars.get(k)? {
                Source::Moved(value) => Some(value),
                Source::Slot(i) if *i < locals.len() => locals.get(*i),
                Source::Slot(i) if *i < scan => args.get(*i - locals.len()),
                Source::Slot(i) => constants.get(*i - scan),
            }
        };
        let mut guards = Vec::with_capacity(slots.len());
        for slot in slots {
            let mut matched: Option<u64> = None;
            let mut ambiguous = false;
            for position in 0..scan {
                let word = self.words[position];
                let Some(k) = index(word) else {
                    continue;
                };
                let Some(RuntimeValue::Object(object)) = value_at(k) else {
                    continue;
                };
                if let Some((callee_index, _, _, _)) = object.chainable_script_callback()
                    && callee_index == slot.expected_callee_index
                {
                    match matched {
                        None => matched = Some(word),
                        Some(previous) if previous == word => {}
                        Some(_) => {
                            ambiguous = true;
                            break;
                        }
                    }
                }
            }
            guards.push(if ambiguous { 0 } else { matched.unwrap_or(0) });
        }
        self.words.extend(guards);
    }

    /// Append a synthetic cell handle (e.g. pre-allocated ASCII/UTF-16 single-unit
    /// string or pristine `String.prototype` builtin) after `marshal`, returning
    /// its synthetic JSVALUE64 cell word.
    pub(in crate::baseline) fn push_synthetic(&mut self, value: RuntimeValue) -> Option<u64> {
        let handle = Self::token(self.non_scalars.len()).ok()?;
        let word = handle | cell_flags(&value);
        self.note_string_like(&value, true);
        self.non_scalars.push(Source::Moved(value));
        Some(word)
    }

    pub(in crate::baseline) fn materialize(
        &mut self,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        constants: &[RuntimeValue],
        returned: Option<u64>,
    ) -> Result<Option<RuntimeValue>, ExecError> {
        if self.phase == Phase::Native && returned.is_none() {
            self.phase = Phase::Pending;
            return Ok(None);
        }
        self.restore(locals, args, constants, returned, None)
    }

    pub(super) fn restore(
        &mut self,
        locals: &mut [RuntimeValue],
        args: &[RuntimeValue],
        constants: &[RuntimeValue],
        returned: Option<u64>,
        mut filter: Option<Writeback<'_>>,
    ) -> Result<Option<RuntimeValue>, ExecError> {
        // Evacuate only overwritten sources before writing any destination.
        // An unchanged source continues to own its original root guard.
        for (k, source) in self.non_scalars.iter_mut().enumerate() {
            let Source::Slot(i) = *source else {
                break;
            };
            if i >= locals.len() {
                break;
            }
            if index(self.words[i]) != Some(k) {
                *source = Source::Moved(std::mem::replace(
                    &mut locals[i],
                    RuntimeValue::Scalar(ValueBits::UNDEFINED),
                ));
            }
        }
        // Arguments are read-only during a native entry. Replace just
        // the local part of the sparse set using the materialized values.
        self.cells.clear_locals(locals.len());
        for i in 0..locals.len() {
            let word = self.words[i];
            if let Some(k) = index(word) {
                if !matches!(self.non_scalars.get(k),Some(Source::Slot(j)) if *j==i) {
                    locals[i] = self.decode(word, locals, args, constants)?;
                }
                self.cells.record(i, &locals[i], &mut self.growths);
            } else {
                let value = scalar(word)?;
                if let Some(select) = &mut filter
                    && select.skip(i, &locals[i], word)
                {
                    continue;
                }
                locals[i] = value;
            }
        }
        returned
            .map(|word| self.decode(word, locals, args, constants))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn borrow_inputs_and_materialize_parallel_moves_before_recycling() {
        let mut scratch = FrameScratch::default();
        let text: Arc<[u16]> = Arc::from([65]);
        let mut locals = [
            RuntimeValue::String(text.clone()),
            RuntimeValue::text("b"),
            RuntimeValue::text("c"),
        ];
        let args = [RuntimeValue::String(text.clone())];
        let constants = [RuntimeValue::text("k")];
        let before = Arc::strong_count(&text);
        scratch.marshal(&locals, &args, &constants).unwrap();
        assert_eq!(Arc::strong_count(&text), before);
        // Simulate simultaneous moves: a cycle, a fanout and return of
        // an overwritten source. Neither ABI words nor roots may escape.
        let c = scratch.words[2];
        scratch.words.swap(0, 1);
        scratch.words[2] = scratch.words[1];
        let ret = scratch
            .materialize(&mut locals, &args, &constants, Some(c))
            .unwrap()
            .unwrap();
        scratch.recycle();
        assert_eq!(ret, RuntimeValue::text("c"));
        assert_eq!(
            locals,
            [RuntimeValue::text("b"), args[0].clone(), args[0].clone()]
        );
        assert!(scratch.non_scalars.is_empty() && scratch.words.is_empty());
        assert_eq!(Arc::strong_count(&text), before + 1);
        let capacity = scratch.retained();
        scratch.marshal(&locals, &args, &constants).unwrap();
        scratch.words[0] = scratch.words[4];
        let arg = scratch.words[3];
        assert_eq!(
            scratch
                .materialize(&mut locals, &args, &constants, Some(arg))
                .unwrap(),
            Some(args[0].clone())
        );
        assert_eq!(locals[0], constants[0]);
        scratch.recycle();
        assert_eq!(scratch.retained(), capacity);
    }

    #[test]
    fn bad_input_keeps_owners_and_oversized_storage_is_released() {
        let mut scratch = FrameScratch::default();
        let bad = [
            RuntimeValue::text("a"),
            RuntimeValue::Scalar(ValueBits::from_raw(16)),
        ];
        assert!(matches!(
            scratch.marshal(&bad, &[], &[]),
            Err(ExecError::InvalidScalarBits(16))
        ));
        scratch.recycle();
        assert!(scratch.non_scalars.is_empty() && scratch.words.is_empty());
        scratch
            .words
            .reserve_exact(MAX_RETAINED_BYTES / size_of::<u64>() + 1);
        scratch
            .non_scalars
            .reserve_exact(MAX_RETAINED_BYTES / size_of::<Source>() + 1);
        scratch.recycle();
        assert_eq!(scratch.retained(), 0);
    }
}
