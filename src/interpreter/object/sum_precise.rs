// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Adapted from WebKit 6468bf53e0a3
// runtime/MathObject.cpp. See src/compiler/WEBKIT-LICENSES for its terms.

//! The host half of `Math.sumPrecise`. The compiler emits the iterator loop
//! (`compiler/sum_precise.rs`); these calls validate the argument, check and add
//! each yielded value, and produce the rounded result. The exact accumulator
//! itself is `crate::precise_sum`, adapted from WebKit's `PreciseSum`.
//!
//! # Limits
//!
//! The accumulator is kept in a per-object slot, so a source only the
//! intrinsic iterator loop supports reaches these calls at all: a custom
//! `Symbol.iterator` is refused by `op_iterator_open` before the first add.
//! Each item must be a number; anything else throws the pinned `TypeError`,
//! and more than `Number.MAX_SAFE_INTEGER` items throw the pinned
//! `RangeError`.

use super::*;
use crate::precise_sum::{MAX_SUM_ITEMS, PreciseSum};
use std::cell::RefCell;
use std::collections::HashMap;

/// The per-object slots holding live `Math.sumPrecise` accumulators.
#[derive(Default)]
pub(in crate::interpreter) struct SumSlots(RefCell<HashMap<Value, PreciseSum>>);

impl SumSlots {
    fn take(&self, id: Value) -> Option<PreciseSum> {
        self.0.borrow_mut().remove(&id)
    }

    fn set(&self, id: Value, sum: PreciseSum) {
        self.0.borrow_mut().insert(id, sum);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }
}

impl Runtime<'_> {
    /// `Math.sumPrecise` with a null or undefined argument, before any
    /// iterator is opened.
    pub(crate) fn sum_precise_prepare(&self, items: &R, site: Site<'_>) -> Result<R, Error> {
        if matches!(items, R::Scalar(word) if word.is_undefined_or_null()) {
            return Err(self.throw_type_error(
                "Math.sumPrecise requires first argument not be null or undefined",
                site,
            ));
        }
        // An array's length decides the accumulator form, as the pinned builtin
        // does before iterating. Everything else, including strings and
        // collections, uses the small form.
        let expected_length = match items {
            R::Object(object) if object.is_array()? => Some(u64::from(object.array_length_any()?)),
            _ => None,
        };
        let realm = self.realm();
        realm.collect_public()?;
        let id = realm.space.new_object(None).map_err(|_| Error::Heap)?;
        realm.sums.set(id, PreciseSum::new(expected_length));
        Ok(R::Object(realm.root(id)?))
    }

    /// Check one yielded value and add it: a non-number throws the pinned
    /// `TypeError`, and past `Number.MAX_SAFE_INTEGER` items the pinned
    /// `RangeError`.
    pub(crate) fn sum_precise_add(&self, sum: &R, value: &R, site: Site<'_>) -> Result<(), Error> {
        let R::Object(object) = sum else {
            return Err(Error::Property);
        };
        let realm = self.realm();
        let id = object.identity();
        let mut acc = realm.sums.take(id).ok_or(Error::Property)?;
        let number = match value.as_scalar().and_then(Word::as_number) {
            Some(number) => number,
            None => {
                return Err(self.throw_type_error("Math.sumPrecise was passed a non-number", site));
            }
        };
        if acc.size_count() >= MAX_SUM_ITEMS {
            realm.sums.set(id, acc);
            return Err(self.throw_range_error("Math.sumPrecise exceeded maximum iterations", site));
        }
        acc.add(number);
        realm.sums.set(id, acc);
        Ok(())
    }

    /// Round the accumulator once the iteration is done.
    pub(crate) fn sum_precise_compute(&self, sum: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = sum else {
            return Err(Error::Property);
        };
        let realm = self.realm();
        let mut acc = realm.sums.take(object.identity()).ok_or(Error::Property)?;
        let value = acc.compute();
        let _ = site;
        Ok(Word::from_number_purified(value).into())
    }
}
