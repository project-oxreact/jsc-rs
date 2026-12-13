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

//! `sort` and `toSorted` of a typed array with a comparator that is a function.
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

use super::*;
use crate::buffers::{TypedArray, Value as ElementValue};
use crate::typed_sort::{Sorter, Step, goes_first};

/// A sort with a comparator in progress.
pub(in crate::interpreter::object) struct SortJob {
    sorter: Sorter,
    /// The view the sorted elements are written to: the receiver, or the copy of `toSorted`.
    target: TypedArray,
    /// Whether a comparison was asked for and its answer is due.
    waiting: bool,
    done: bool,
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

    /// Starts the sort of `sort(comparator)` or `toSorted(comparator)`. `args` are the
    /// receiver, the comparator and whether the method copies.
    pub(super) fn typed_sort_begin(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let (Some(R::Object(receiver)), Some(comparator), Some(copies)) =
            (args.first(), args.get(1), args.get(2))
        else {
            return Ok(UNDEFINED);
        };
        let Some(Slot::View(view)) = receiver.typed_slot() else {
            return Ok(UNDEFINED);
        };
        // Anything but a function is the method's own business: undefined sorts by value
        // and the rest is a TypeError that is thrown before the view is looked at.
        if !matches!(comparator, R::Object(object) if object.is_callback()) {
            return Ok(UNDEFINED);
        }
        let copies = matches!(copies, R::Scalar(word) if *word == Word::TRUE);
        let name = if copies { "toSorted" } else { "sort" };
        // A property the script gave the view is the callee instead.
        if receiver.defines_method(name)? {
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
            sorter,
            target,
            waiting: false,
            done: false,
        }));
        // The hidden edge keeps the sorted view alive for as long as the sort is.
        self.realm()
            .new_view_cell(result_object, Slot::Sort { job, reserved })
            .inspect_err(|_| self.realm().unreserve(reserved))
    }

    /// Takes the answer to the last comparison and runs to the next. `args` are the sort and
    /// the comparator's result.
    pub(super) fn typed_sort_next(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let job = self.sort_job(args.first(), site)?;
        let mut job = job.borrow_mut();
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
        match job.sorter.advance(answer) {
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

    /// One of the two elements of the comparison the sort wants. `args` are the sort and 0 or 1.
    pub(super) fn typed_sort_operand(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let job = self.sort_job(args.first(), site)?;
        let job = job.borrow();
        let which = element_number(args.get(1).unwrap_or(&UNDEFINED))?;
        let (first, second) = job.sorter.operands().ok_or(Error::Heap)?;
        let item = if which == 0.0 { first } else { second };
        Ok(operand_value(job.target.element_type(), item))
    }

    /// Writes the sorted elements back and answers the sorted view. `args` are the sort.
    pub(super) fn typed_sort_finish(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let job = self.sort_job(args.first(), site)?;
        let Some(R::Object(state)) = args.first() else {
            return Err(self.unsupported(site));
        };
        let result = self.realm().buffer_object_of(state.0.id)?;
        self.realm().release_buffer(state.0.id);
        let job = job.borrow();
        if !job.done {
            return Err(Error::Heap);
        }
        let target = &job.target;
        // A detached view keeps what it has. Otherwise the view may have changed size while
        // the comparator ran, and as much of the result as it holds is written.
        if target.is_detached() {
            return Ok(result);
        }
        let size = target.element_type().size();
        let count = target.length().min(job.sorter.len());
        if count > 0 {
            target
                .write_raw_bytes(0, &job.sorter.elements()[..count * size])
                .map_err(|error| self.buffer_error(error, site))?;
        }
        Ok(result)
    }
}
