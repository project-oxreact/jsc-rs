// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the order of operations of the TypedArray prototype
// methods forEach, map, filter, every, some, find, findIndex, findLast,
// findLastIndex, reduce and reduceRight from WebKit:
//
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewPrototypeFunctions.h
//     typedArrayViewForEachImpl
//     genericTypedArrayViewProtoFuncForEach
//     genericTypedArrayViewProtoFuncMap
//     genericTypedArrayViewProtoFuncFilter
//     genericTypedArrayViewProtoFuncEvery
//     genericTypedArrayViewProtoFuncSome
//     genericTypedArrayViewProtoFuncFind
//     genericTypedArrayViewProtoFuncFindIndex
//     genericTypedArrayViewProtoFuncFindLast
//     genericTypedArrayViewProtoFuncFindLastIndex
//     genericTypedArrayViewProtoFuncReduce
//     genericTypedArrayViewProtoFuncReduceRight
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Those files are covered by the following notice:
//
// Copyright (C) 2013-2021 Apple Inc. All rights reserved.
// Copyright (C) 2013-2023 Apple Inc. All rights reserved.
// Copyright (C) 2015-2023 Apple Inc. All rights reserved.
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
//

//! The host steps behind `forEach`, `map`, `filter` and the predicate searches (`every`, `some`,
//! `find`, `findIndex`, `findLast`, `findLastIndex`) and the folds (`reduce`, `reduceRight`) on a
//! typed array, Number or BigInt.
//!
//! The callbacks are called by ordinary bytecode that `crate::compiler` emits, as for the
//! array methods, so they share the VM's call stack, exception handlers and instruction
//! budget. What the loop needs from the heap is here:
//!
//! * [`Runtime::typed_callback_prepare`] makes the checks JavaScriptCore makes before the
//!   first call, in its order: the receiver's view must be in bounds, then the callback must
//!   be callable.
//! * [`TypedStep`] are the pieces of the loop: the length snapshot, a result array of the
//!   receiver's element type, the capture of an element for `filter`, and the final result. A
//!   BigInt element is handed to the callback as a BigInt, and a `map` result is written through
//!   the ordinary element `Set`, which is `ToBigInt` for these views.
//!
//! Unlike the `Array` methods these never skip an index: the length is read once, and an
//! element that a callback has since removed (a shrunk resizable buffer, a detached one) reads as
//! `undefined`, and as the zero or NaN of the element type where `filter` keeps it (`0n` for a
//! BigInt view).

use super::*;
use crate::buffers::TypedArray;

/// Who is calling the sort, which decides what `SortBegin` may assume about its receiver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SortMode {
    /// `%TypedArray%.prototype.sort` or `toSorted`: the receiver is a validated typed array.
    Typed = 1,
    /// `Array.prototype.sort` or `toSorted`: the receiver is an object, of any kind. A typed
    /// array is then an array-like like any other.
    Array = 2,
    /// The array that `Array.prototype.toSorted` has filled: it is sorted in place, and its
    /// prototype is not looked at.
    Copy = 3,
}

impl SortMode {
    pub(crate) fn word(self) -> Word {
        Word::from_i32(self as i32)
    }

    pub(super) fn from_value(value: Option<&R>) -> Option<Self> {
        match value?.try_to_number().ok()? as i32 {
            1 => Some(Self::Typed),
            2 => Some(Self::Array),
            3 => Some(Self::Copy),
            _ => None,
        }
    }
}

/// A step of a typed array callback loop. `args` of each step follow the notes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TypedStep {
    /// `(view)`: the current length as a Number.
    Length,
    /// `(view, length)`: a zeroed typed array of the view's element type.
    NewLike,
    /// `(view, index, scratch, count)`: the element at `index`, or `undefined`. Its bits are
    /// stored in `scratch[count]` first, so that `filter` keeps the value the callback was
    /// given even when the callback changes the source.
    Capture,
    /// `(scratch, count)`: the first `count` captured elements.
    Finish,
    /// `(receiver, comparator, copies, mode)`: starts the sort of `sort` or `toSorted` of a typed
    /// array or an array with a comparator that is a function, and returns the sort in
    /// progress. A receiver whose elements run script answers `true`, and any other receiver
    /// answers `undefined`, which sends the call to the method itself. `mode` is a
    /// [`SortMode`].
    SortBegin,
    /// `(comparator, copies)`: the `TypeError` for a comparator that is neither `undefined` nor
    /// callable, which comes before the receiver is looked at.
    SortCheck,
    /// `(this, copies)`: `ToObject` of the receiver of `sort` or `toSorted`, with the error of
    /// the pinned engine for `null` and `undefined`.
    SortReceiver,
    /// `(this, copies)`: `ToObject` of the receiver of `Array.prototype.reverse` or
    /// `toReversed`, with the error of the pinned engine for `null` and `undefined`.
    ReverseReceiver,
    /// `(object, length)`: whether the host can run `reverse`, `toReversed`, `fill` or
    /// `copyWithin` on the object alone: an array with data elements and no indexed property
    /// further up its prototype chain, whose length is still the `length` that the method
    /// read (the argument may be left out). Any other object has elements that run script
    /// when they are read or written, which bytecode does.
    ArrayPlain,
    /// `(sort, result)`: the answer to the last comparison, which is ignored for the first
    /// call. Answers whether another comparison is wanted.
    SortNext,
    /// `(sort, which)`: the first (0) or the second (1) element of the comparison wanted.
    SortOperand,
    /// `(sort)`: commits the sorted elements and returns the sorted view or array. A sort
    /// whose elements bytecode wrote answers `true` the first time, for the bytecode to write
    /// them, and the receiver the second.
    SortFinish,
    /// `(receiver, comparator, length)`: starts the sort of an object whose elements
    /// bytecode reads and writes, and returns it.
    SortOpen,
    /// `(sort, value)`: an element that bytecode read.
    SortPush,
    /// `(sort)`: every element is read, and the sort is made of them.
    SortReady,
    /// `(sort, which)`: how many indexes the sorted elements and the `undefined` ones fill
    /// (0), and the length to delete up to (1).
    SortCount,
    /// `(sort, index)`: the value to write at the index.
    SortOutput,
    /// `(receiver, length)`: a new array for `toSorted` to read into.
    SortArray,
    /// `(array, index, value)`: defines an element of that array.
    SortStore,
}

impl Runtime<'_> {
    /// The checks that precede the first callback of an iteration method
    /// (`name`) on the typed array `receiver`. Returns `true`, which tells the loop to take
    /// its typed path.
    pub(crate) fn typed_callback_prepare(
        &self,
        receiver: &ObjectRef,
        name: &str,
        callback: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(Slot::View(view)) = receiver.typed_slot() else {
            return Err(self.unsupported(site));
        };
        self.validate_view(&view, site)?;
        if !matches!(callback, R::Object(object) if object.is_callable()?) {
            return Err(self.throw_type_error(
                &format!("TypedArray.prototype.{name} callback must be a function"),
                site,
            ));
        }
        // The embedding subset has no typed intrinsic constructors.
        if self.realm.prototypes()?.buffers.is_none()
            && matches!(name, "map" | "filter")
            && receiver.is_own(&"constructor".encode_utf16().collect::<Vec<_>>())?
        {
            return Err(self.unsupported(site));
        }
        Ok(Word::TRUE.into())
    }

    /// One step of the loop. The compiler passes the registers the step documents.
    pub(crate) fn typed_callback_step(
        &self,
        step: TypedStep,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let view = |index: usize| -> Result<TypedArray, Error> {
            match args.get(index) {
                Some(R::Object(object)) => match object.typed_slot() {
                    Some(Slot::View(view)) => Ok(view),
                    _ => Err(self.unsupported(site)),
                },
                _ => Err(self.unsupported(site)),
            }
        };
        let count = |index: usize| -> Result<u64, Error> {
            let number = element_number(args.get(index).unwrap_or(&UNDEFINED))?;
            Ok(number as u64)
        };
        match step {
            TypedStep::Length => Ok(number(view(0)?.length())),
            TypedStep::NewLike => {
                let source = view(0)?;
                self.fresh_view(source.element_type(), count(1)?, site)
            }
            TypedStep::Capture => {
                let source = view(0)?;
                let scratch = view(2)?;
                let (index, slot) = (count(1)?, count(3)?);
                let size = source.element_type().size();
                // An element that is gone is what `toNativeFromUndefined` gives: zero for an
                // integer and for a BigInt, the pure NaN for a float.
                let kept = usize::try_from(index)
                    .ok()
                    .and_then(|index| source.raw_bytes(index.checked_mul(size)?, size));
                match kept {
                    Some(bytes) => scratch
                        .write_raw_bytes(slot as usize * size, &bytes)
                        .map_err(|error| self.buffer_error(error, site))?,
                    None if source.element_type().is_bigint() => scratch
                        .write_raw_bytes(slot as usize * size, &[0; 8])
                        .map_err(|error| self.buffer_error(error, site))?,
                    None => scratch
                        .set_number(slot, f64::NAN)
                        .map_err(|error| self.buffer_error(error, site))?,
                }
                Ok(element_value(&source, index))
            }
            TypedStep::SortBegin => self.typed_sort_begin(args, site),
            TypedStep::SortCheck => self.typed_sort_check(args, site),
            TypedStep::SortReceiver => self.typed_sort_receiver(args, site),
            TypedStep::ReverseReceiver => self.array_reverse_receiver(args, site),
            TypedStep::ArrayPlain => self.array_plain(args, site),
            TypedStep::SortNext => self.typed_sort_next(args, site),
            TypedStep::SortOperand => self.typed_sort_operand(args, site),
            TypedStep::SortFinish => self.typed_sort_finish(args, site),
            TypedStep::SortOpen => self.typed_sort_open(args, site),
            TypedStep::SortPush => self.typed_sort_push(args, site),
            TypedStep::SortReady => self.typed_sort_ready(args, site),
            TypedStep::SortCount => self.typed_sort_count(args, site),
            TypedStep::SortOutput => self.typed_sort_output(args, site),
            TypedStep::SortArray => self.typed_sort_array(args, site),
            TypedStep::SortStore => self.typed_sort_store(args, site),
            TypedStep::Finish => {
                let scratch = view(0)?;
                let kept = count(1)? as usize;
                if kept == scratch.length() {
                    return Ok(args[0].clone());
                }
                let size = scratch.element_type().size();
                let bytes = scratch
                    .raw_bytes(0, kept * size)
                    .ok_or_else(|| self.unsupported(site))?;
                let result = self.fresh_view(scratch.element_type(), kept as u64, site)?;
                let R::Object(object) = &result else {
                    return Err(Error::Heap);
                };
                let Some(Slot::View(target)) = object.typed_slot() else {
                    return Err(Error::Heap);
                };
                target
                    .write_raw_bytes(0, &bytes)
                    .map_err(|error| self.buffer_error(error, site))?;
                Ok(result)
            }
        }
    }
}
