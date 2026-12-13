// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the order of operations of the comparator form of
// TypedArray.prototype.sort and toSorted from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototypeFunctions.h
//     genericTypedArrayViewProtoFuncSort
//     genericTypedArrayViewProtoFuncToSorted
//     genericTypedArrayViewProtoFuncSortImpl
//
//   Source/JavaScriptCore/runtime/StableSort.h
//     coerceComparatorResultToBoolean
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Those files are covered by the following notice:
//
// Copyright (C) 2013-2021 Apple Inc. All rights reserved.
// Copyright (C) 2024-2026 Apple Inc. All rights reserved.
// Copyright (C) 2018-2026 the V8 project authors. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! `sort` and `toSorted` of a typed array or an array with a comparator that is a function.
//!
//! The comparator is script code, so the compiler emits the loop that calls it
//! (`Compiler::typed_sort`) and the steps here are what that loop asks of the heap:
//!
//! * [`Runtime::typed_sort_begin`] makes the checks JavaScriptCore makes before the first
//!   call, in its order (the comparator is a function, then the view is in bounds), snapshots
//!   the elements, and answers an object that holds the sort in progress. For `toSorted` the
//!   snapshot is of the copy, which no script can see.
//! * [`Runtime::typed_sort_next`] takes the comparator's answer and runs the sort to its
//!   next comparison (`crate::typed_sort`).
//! * [`Runtime::typed_sort_operand`] gives the two elements to compare, as the Number or
//!   BigInt `toJSValue` makes of them.
//! * [`Runtime::typed_sort_finish`] writes the sorted elements back, as many as the view
//!   still holds, or none when it was detached meanwhile.
//!
//! The sort works on a snapshot and writes it back at the end, so a comparator that throws
//! leaves the view as it was, and one that changes the view (a resize, a write, a detach)
//! has its changes overwritten, except for the elements past what was sorted.
//!
//! The snapshot and the working set are reserved against the realm like a buffer of twice
//! the size, and given back when the sort commits or its object is collected. A realm that
//! cannot spare them refuses the call, as it refuses a buffer.
//!
//! An array takes the same steps. What differs is in `array::comparator`: the elements are
//! read from the array's slots, the sort is `crate::comparator_sort`, which works on
//! positions, and the sort's object points to a hidden array that holds the receiver and the
//! elements, so that the collector sees them while the comparator runs.

use super::*;
use crate::buffers::{TypedArray, Value as ElementValue};
use crate::typed_sort::{Sorter, Step, goes_first};

use super::super::array::{ArraySort, SortChoice, utf16_key};
use super::callbacks::SortMode;

/// A sort with a comparator in progress.
pub(in crate::interpreter::object) struct SortJob {
    kind: Kind,
    /// Whether a comparison was asked for and its answer is due.
    waiting: bool,
    done: bool,
    /// Whether the bytecode is writing the sorted elements back, which ends the job.
    committing: bool,
}

enum Kind {
    Typed {
        sorter: Sorter,
        /// The view the sorted elements are written to: the receiver, or the copy of
        /// `toSorted`.
        target: TypedArray,
    },
    Array(ArraySort),
}

impl SortJob {
    fn advance(&mut self, answer: Option<bool>) -> Step {
        match &mut self.kind {
            Kind::Typed { sorter, .. } => sorter.advance(answer),
            Kind::Array(sort) => match sort.sort_mut() {
                Some(sort) => sort.advance(answer),
                None => Step::Done,
            },
        }
    }
}

/// The `Number` or `BigInt` a comparator is called with for an element.
fn operand_value(element: ElementType, item: [u8; 8]) -> R {
    match ElementValue::from_native_bytes(element, item) {
        ElementValue::Number(number) => Word::from_number_purified(number).into(),
        ElementValue::BigInt64(value) => {
            crate::interpreter::bigint::make(crate::bigint::BigInt::from_i64(value))
        }
        ElementValue::BigUint64(value) => {
            crate::interpreter::bigint::make(crate::bigint::BigInt::from_u64(value))
        }
    }
}

impl Runtime<'_> {
    fn sort_job(&self, state: Option<&R>, site: Site<'_>) -> Result<Rc<RefCell<SortJob>>, Error> {
        match state {
            Some(R::Object(object)) => match object.typed_slot() {
                Some(Slot::Sort { job, .. }) => Ok(job),
                _ => Err(self.unsupported(site)),
            },
            _ => Err(self.unsupported(site)),
        }
    }

    /// Starts the sort of `sort` or `toSorted`. `args` are the receiver, the comparator,
    /// whether the method copies and the [`SortMode`]. The answer is the sort, `undefined`
    /// when the method itself runs, or `true` when the elements run script and the bytecode
    /// must read them.
    pub(super) fn typed_sort_begin(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (Some(R::Object(receiver)), Some(comparator), Some(copies)) =
            (args.first(), args.get(1), args.get(2))
        else {
            return Ok(UNDEFINED);
        };
        // A function is called by the loop. Without a comparator an array is put in order by
        // the strings of its elements, which the loop makes when they are objects. Anything
        // else is the method's own business: a TypeError, thrown before the receiver is
        // looked at.
        let by_keys = matches!(comparator, R::Scalar(word) if *word == Word::UNDEFINED);
        if !by_keys && !matches!(comparator, R::Object(object) if object.is_callback()) {
            return Ok(UNDEFINED);
        }
        let copies = matches!(copies, R::Scalar(word) if *word == Word::TRUE);
        let Some(mode) = SortMode::from_value(args.get(3)) else {
            return Err(self.unsupported(site));
        };
        // `Array.prototype.sort` treats a typed array as any other object whose elements it
        // reads and writes, so only the typed array methods take the typed sorter.
        let typed = if mode == SortMode::Typed {
            receiver.typed_slot()
        } else {
            None
        };
        let Some(Slot::View(view)) = typed else {
            // Anything else that is not an array runs script when it is read and written,
            // so bytecode does that.
            if !receiver.has_array_storage() {
                return Ok(Word::TRUE.into());
            }
            return self.array_sort_begin(receiver, copies, by_keys, mode == SortMode::Copy, site);
        };
        // The default order of a typed array has no script in it.
        if by_keys {
            return Ok(UNDEFINED);
        }
        self.validate_view(&view, site)?;
        let (result, target) = if copies {
            let (result, copy) = self.typed_copy(&view, site)?;
            (result, copy)
        } else {
            (R::Object(receiver.clone()), view)
        };
        let R::Object(result_object) = &result else {
            return Err(Error::Heap);
        };
        let size = target.element_type().size();
        let bytes = target.length().checked_mul(size);
        let reserved = bytes
            .and_then(|bytes| bytes.checked_mul(2))
            .ok_or_else(|| self.unsupported(site))?;
        let reserved = self.allocate(reserved as u64, site)?;
        let sorter = bytes
            .and_then(|bytes| target.raw_bytes(0, bytes))
            .and_then(|bytes| Sorter::new(size, bytes));
        let Some(sorter) = sorter else {
            self.realm().unreserve(reserved);
            return Err(self.unsupported(site));
        };
        let job = Rc::new(RefCell::new(SortJob {
            kind: Kind::Typed { sorter, target },
            waiting: false,
            done: false,
            committing: false,
        }));
        // The hidden edge keeps the sorted view alive for as long as the sort is.
        self.realm()
            .new_view_cell(result_object, Slot::Sort { job, reserved })
            .inspect_err(|_| self.realm().unreserve(reserved))
    }

    /// The start of the sort of an array, by a comparator that is a function or by the
    /// strings of the elements. Answers `undefined` when the method itself must run: there
    /// is nothing to sort, or the elements would run script.
    fn array_sort_begin(
        &self,
        receiver: &ObjectRef,
        copies: bool,
        by_keys: bool,
        fresh: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let plan = match receiver.array_sort_choice(copies, fresh)? {
            SortChoice::Method => return Ok(UNDEFINED),
            SortChoice::Generic => return Ok(Word::TRUE.into()),
            SortChoice::Host(plan) => plan,
        };
        let reserved =
            ArraySort::reserved_bytes(&plan, by_keys).ok_or_else(|| self.unsupported(site))?;
        let reserved = self.allocate(reserved, site)?;
        let started = receiver
            .array_sort_start(plan, copies, by_keys)
            .inspect_err(|_| self.realm().unreserve(reserved))?;
        let Some((sort, holder)) = started else {
            self.realm().unreserve(reserved);
            return Err(self.unsupported(site));
        };
        let job = Rc::new(RefCell::new(SortJob {
            kind: Kind::Array(sort),
            waiting: false,
            done: false,
            committing: false,
        }));
        // The hidden edge keeps the receiver and the elements alive as long as the sort is.
        self.realm()
            .new_view_cell(&holder, Slot::Sort { job, reserved })
            .inspect_err(|_| self.realm().unreserve(reserved))
    }

    /// Takes the answer to the last comparison and runs to the next. `args` are the sort and
    /// the comparator's result.
    pub(super) fn typed_sort_next(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let job = self.sort_job(args.first(), site)?;
        let mut job = job.borrow_mut();
        if matches!(&job.kind, Kind::Array(sort) if sort.is_keyed()) {
            return self.typed_sort_keys(&mut job, args, site);
        }
        let answer = if job.waiting {
            let result = args.get(1).unwrap_or(&UNDEFINED);
            Some(match result {
                // `coerceComparatorResultToBoolean`: a boolean is special-cased, so that
                // a comparator that answers `a < b` puts `false` first; the rest is
                // `toNumber(result) < 0`.
                R::Scalar(word) if word.is_boolean() => !(*word == Word::TRUE),
                other => goes_first(element_number(other)?),
            })
        } else {
            None
        };
        job.waiting = false;
        if job.done {
            return Ok(Word::FALSE.into());
        }
        match job.advance(answer) {
            Step::Compare => {
                job.waiting = true;
                Ok(Word::TRUE.into())
            }
            Step::Done => {
                job.done = true;
                Ok(Word::FALSE.into())
            }
        }
    }

    /// The default order of an array: takes the string that the loop made for the element
    /// it asked about, then makes the strings of the primitives that follow, and asks about
    /// the next element that is an object. When every element has its string the elements are
    /// put in order. `args` are the sort and the string.
    fn typed_sort_keys(&self, job: &mut SortJob, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let Some(R::Object(state)) = args.first() else {
            return Err(self.unsupported(site));
        };
        let R::Object(holder) = self.realm().buffer_object_of(state.0.id)? else {
            return Err(Error::Heap);
        };
        let Kind::Array(sort) = &mut job.kind else {
            return Err(self.unsupported(site));
        };
        if job.done {
            return Ok(Word::FALSE.into());
        }
        let mut pending = if std::mem::take(&mut job.waiting) {
            args.get(1)
        } else {
            None
        };
        while let Some(position) = sort.next_key_position() {
            let element;
            let value = match pending.take() {
                Some(text) => text,
                None => {
                    element = ArraySort::element(&holder, position)?;
                    if matches!(element, R::Object(_)) {
                        job.waiting = true;
                        return Ok(Word::TRUE.into());
                    }
                    &element
                }
            };
            let mut units = sort.key_units();
            let key = utf16_key(value, &mut units)?;
            self.grow_sort_reservation(state, key.len(), site)?;
            sort.push_key(key);
        }
        sort.sort_keys();
        job.done = true;
        Ok(Word::FALSE.into())
    }

    /// Reserves the storage of a string that a sort in progress keeps, to be given back
    /// with the rest of the sort's.
    fn grow_sort_reservation(
        &self,
        state: &ObjectRef,
        units: usize,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let bytes = units.checked_mul(2).ok_or_else(|| self.unsupported(site))?;
        self.grow_sort_bytes(state, bytes, site)
    }

    /// Reserves `bytes` more for the sort in the cell `state`.
    fn grow_sort_bytes(
        &self,
        state: &ObjectRef,
        bytes: usize,
        site: Site<'_>,
    ) -> Result<(), Error> {
        if bytes == 0 {
            return Ok(());
        }
        if !self.realm().reserve(bytes)? {
            return Err(self.unsupported(site));
        }
        self.realm().add_sort_reservation(state.0.id, bytes);
        Ok(())
    }

    /// One of the two elements of the comparison the sort wants. `args` are the sort and 0 or 1.
    pub(super) fn typed_sort_operand(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let job = self.sort_job(args.first(), site)?;
        let job = job.borrow();
        let which = element_number(args.get(1).unwrap_or(&UNDEFINED))?;
        match &job.kind {
            Kind::Typed { sorter, target } => {
                let (first, second) = sorter.operands().ok_or(Error::Heap)?;
                let item = if which == 0.0 { first } else { second };
                Ok(operand_value(target.element_type(), item))
            }
            Kind::Array(sort) => {
                // The element whose string is wanted, or one of a comparison.
                let position = match sort.sort() {
                    Some(order) => {
                        let (first, second) = order.operands().ok_or(Error::Heap)?;
                        if which == 0.0 { first } else { second }
                    }
                    None => sort.next_key_position().ok_or(Error::Heap)?,
                };
                let Some(R::Object(state)) = args.first() else {
                    return Err(self.unsupported(site));
                };
                let R::Object(holder) = self.realm().buffer_object_of(state.0.id)? else {
                    return Err(Error::Heap);
                };
                ArraySort::element(&holder, position)
            }
        }
    }

    /// The `TypeError` that `sort` and `toSorted` throw for a comparator that is neither
    /// `undefined` nor a function, before they look at the receiver. `args` are the comparator
    /// and whether the method copies.
    pub(super) fn typed_sort_check(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (Some(comparator), Some(copies)) = (args.first(), args.get(1)) else {
            return Err(self.unsupported(site));
        };
        let copies = matches!(copies, R::Scalar(word) if *word == Word::TRUE);
        let callable = match comparator {
            R::Scalar(word) if *word == Word::UNDEFINED => true,
            R::Object(object) => object.is_callable()?,
            _ => false,
        };
        if callable {
            return Ok(UNDEFINED);
        }
        Err(self.throw_type_error(
            if copies {
                "Array.prototype.toSorted requires the comparator argument to be a function or undefined"
            } else {
                "Array.prototype.sort requires the comparator argument to be a function or undefined"
            },
            site,
        ))
    }

    /// `ToObject` of the receiver of `sort` or `toSorted`. `args` are the receiver and
    /// whether the method copies. `toSorted` names itself when the receiver is `null` or
    /// `undefined`; `sort` quotes the call, as the engine does for `ToObject` of a receiver.
    pub(super) fn typed_sort_receiver(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (Some(receiver), Some(copies)) = (args.first(), args.get(1)) else {
            return Err(self.unsupported(site));
        };
        if receiver.as_scalar().is_some_and(Word::is_undefined_or_null) {
            let message = if matches!(copies, R::Scalar(word) if *word == Word::TRUE) {
                "Array.prototype.toSorted requires that |this| not be null or undefined".to_string()
            } else {
                let text = String::from_utf16_lossy(site.text);
                format!("{receiver} is not an object (evaluating '{text}')")
            };
            return Err(self.throw_type_error(&message, site));
        }
        self.construct_object(Some(receiver), site.offset)
    }

    /// The steps of a sort whose elements bytecode reads and writes: the job that
    /// keeps them and the receiver, and the hidden array that holds both.
    fn generic_job(
        &self,
        args: &[R],
        site: Site<'_>,
    ) -> Result<(Rc<RefCell<SortJob>>, ObjectRef, ObjectRef), Error> {
        let job = self.sort_job(args.first(), site)?;
        let Some(R::Object(state)) = args.first() else {
            return Err(self.unsupported(site));
        };
        let R::Object(holder) = self.realm().buffer_object_of(state.0.id)? else {
            return Err(Error::Heap);
        };
        if !matches!(&job.borrow().kind, Kind::Array(sort) if sort.is_generic()) {
            return Err(self.unsupported(site));
        }
        Ok((job, state.clone(), holder))
    }

    /// Starts the sort of an object whose `length` bytecode has read. `args` are the
    /// receiver, the comparator and the length.
    pub(super) fn typed_sort_open(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (Some(R::Object(receiver)), Some(comparator), Some(length)) =
            (args.first(), args.get(1), args.get(2))
        else {
            return Err(self.unsupported(site));
        };
        let by_keys = matches!(comparator, R::Scalar(word) if *word == Word::UNDEFINED);
        let length = element_number(length)?;
        if !(0.0..=9_007_199_254_740_991.0).contains(&length) {
            return Err(self.unsupported(site));
        }
        let sort = ArraySort::collecting(by_keys, length as u64);
        let holder = ArraySort::holder(self.realm(), receiver)?;
        let job = Rc::new(RefCell::new(SortJob {
            kind: Kind::Array(sort),
            waiting: false,
            done: false,
            committing: false,
        }));
        // The hidden edge keeps the receiver and the elements alive as long as the sort is.
        self.realm()
            .new_view_cell(&holder, Slot::Sort { job, reserved: 0 })
    }

    /// Takes an element that bytecode read. `args` are the sort and the value.
    pub(super) fn typed_sort_push(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (job, state, holder) = self.generic_job(args, site)?;
        let value = args.get(1).cloned().unwrap_or(UNDEFINED);
        let bytes = match &job.borrow().kind {
            Kind::Array(sort) => sort.element_bytes(),
            Kind::Typed { .. } => return Err(self.unsupported(site)),
        };
        let pushed = match &mut job.borrow_mut().kind {
            Kind::Array(sort) => sort.push(&holder, value)?,
            Kind::Typed { .. } => return Err(self.unsupported(site)),
        };
        if !pushed {
            return Err(Error::StringLimit);
        }
        self.grow_sort_bytes(&state, bytes, site)?;
        Ok(UNDEFINED)
    }

    /// Ends the reading of a sort: the sort is made of what was read. `args` are the sort.
    pub(super) fn typed_sort_ready(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (job, _, _) = self.generic_job(args, site)?;
        let ready = match &mut job.borrow_mut().kind {
            Kind::Array(sort) => sort.ready()?,
            Kind::Typed { .. } => false,
        };
        if ready {
            Ok(UNDEFINED)
        } else {
            Err(self.unsupported(site))
        }
    }

    /// What the bytecode that writes the sorted elements back asks: with 0, how many indexes
    /// it writes, and with 1, how many it deletes up to. `args` are the sort and 0 or 1.
    pub(super) fn typed_sort_count(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (job, _, _) = self.generic_job(args, site)?;
        let which = element_number(args.get(1).unwrap_or(&UNDEFINED))?;
        let job = job.borrow();
        let Kind::Array(sort) = &job.kind else {
            return Err(self.unsupported(site));
        };
        let (written, length) = sort.counts();
        Ok(Word::from_number_purified(if which == 0.0 { written } else { length } as f64).into())
    }

    /// The value to write at an index. `args` are the sort and the index.
    pub(super) fn typed_sort_output(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (job, _, holder) = self.generic_job(args, site)?;
        let index = element_number(args.get(1).unwrap_or(&UNDEFINED))?;
        let job = job.borrow();
        let Kind::Array(sort) = &job.kind else {
            return Err(self.unsupported(site));
        };
        sort.output(&holder, index as u64)
    }

    /// The new array that `toSorted` reads an object into. `args` are the receiver and the
    /// length.
    pub(super) fn typed_sort_array(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (Some(R::Object(receiver)), Some(length)) = (args.first(), args.get(1)) else {
            return Err(self.unsupported(site));
        };
        let length = element_number(length)?;
        if !(0.0..=9_007_199_254_740_991.0).contains(&length) {
            return Err(self.unsupported(site));
        }
        ArraySort::new_array(receiver, length as u64).map(R::Object)
    }

    /// Defines an element of that array. `args` are the array, the index and the value.
    pub(super) fn typed_sort_store(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (Some(R::Object(array)), Some(index), Some(value)) =
            (args.first(), args.get(1), args.get(2))
        else {
            return Err(self.unsupported(site));
        };
        let index = u32::try_from(element_number(index)? as u64).map_err(|_| Error::Heap)?;
        ArraySort::define(array, index, value.clone())?;
        Ok(UNDEFINED)
    }

    /// Writes the sorted elements back and answers the sorted view. `args` are the sort.
    pub(super) fn typed_sort_finish(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let job = self.sort_job(args.first(), site)?;
        let Some(R::Object(state)) = args.first() else {
            return Err(self.unsupported(site));
        };
        let result = self.realm().buffer_object_of(state.0.id)?;
        // The bytecode writes what a sort of its own reading puts back, and asks again.
        let generic = matches!(&job.borrow().kind, Kind::Array(sort) if sort.is_generic());
        if generic {
            let mut job = job.borrow_mut();
            if !job.done {
                return Err(Error::Heap);
            }
            if !std::mem::replace(&mut job.committing, true) {
                return Ok(Word::TRUE.into());
            }
            drop(job);
            self.realm().release_buffer(state.0.id);
            let R::Object(holder) = &result else {
                return Err(Error::Heap);
            };
            return holder.array_get(0);
        }
        self.realm().release_buffer(state.0.id);
        let job = job.borrow();
        if !job.done {
            return Err(Error::Heap);
        }
        let (sorter, target) = match &job.kind {
            Kind::Typed { sorter, target } => (sorter, target),
            Kind::Array(sort) => {
                let R::Object(holder) = &result else {
                    return Err(Error::Heap);
                };
                return sort.commit(holder);
            }
        };
        // A detached view keeps what it has. Otherwise the view may have changed size while
        // the comparator ran, and as much of the result as it holds is written.
        if target.is_detached() {
            return Ok(result);
        }
        let size = target.element_type().size();
        let count = target.length().min(sorter.len());
        if count > 0 {
            target
                .write_raw_bytes(0, &sorter.elements()[..count * size])
                .map_err(|error| self.buffer_error(error, site))?;
        }
        Ok(result)
    }
}
