// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver, length,
// callback and short-circuit order of `Array.prototype.some`,
// `Array.prototype.every`, `Array.prototype.forEach`, `Array.prototype.find`,
// `Array.prototype.findLast`, `Array.prototype.findIndex`,
// `Array.prototype.findLastIndex`, `Array.prototype.reduce` and
// `Array.prototype.reduceRight` is adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/builtins/ArrayPrototype.js
//     every
//     find
//     findIndex
//     findLast
//     findLastIndex
//     reduce
//     reduceRight
//     forEach
//     some
//
// That file is available under the BSD 2-Clause license:
//
// Copyright (C) 2014-2017 Apple Inc. All rights reserved.
// Copyright (C) 2015 Yusuke Suzuki <utatane.tea@gmail.com>.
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

//! Lower the explicit `Array.prototype.some.call`/`.every.call`/`.forEach.call`
//! `.find.call`/`.findIndex.call`/`.findLast.call`/`.findLastIndex.call` and
//! `.reduce.call`/`.reduceRight.call` forms for array-like receivers. The
//! receiver is boxed as needed, `length` is read and converted, then the
//! callback is checked for callability, matching the pinned builtins' order.
//! The shared indexed loop reads each index with an ordinary get and calls back
//! with `(element, index, receiver)`, honoring `thisArg`. `some` stops at the
//! first truthy result, `every` at the first falsy one, and `forEach` ignores
//! the result. `find`/`findLast` return the first element whose callback is
//! truthy and `findIndex`/`findLastIndex` its index, searching forward or
//! backward. Holes are skipped by the predicate and forEach methods, while the
//! find family reads them as `undefined`; inherited values, accessors and
//! proxies stay visible. `reduce` folds present elements forward and
//! `reduceRight` backward, using the first or last present element when no
//! initial value was passed.

use super::array_iteration::Iteration;
use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    fn predicate_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
        name: &str,
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.array_method_shadow(p, object, depth, call, name)
    }

    pub(super) fn some_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "some")
    }

    pub(super) fn every_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "every")
    }

    pub(super) fn for_each_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "forEach")
    }

    pub(super) fn find_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "find")
    }

    pub(super) fn find_index_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "findIndex")
    }

    pub(super) fn find_last_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "findLast")
    }

    pub(super) fn find_last_index_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "findLastIndex")
    }

    pub(super) fn reduce_right_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "reduceRight")
    }

    pub(super) fn reduce_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.predicate_shadow(p, object, depth, call, "reduce")
    }

    pub(super) fn borrowed_some(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_iteration(Iteration::Any, inputs, apply, call)
    }

    pub(super) fn borrowed_every(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_iteration(Iteration::Every, inputs, apply, call)
    }

    pub(super) fn borrowed_for_each(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_iteration(Iteration::ForEach, inputs, apply, call)
    }

    pub(super) fn borrowed_find(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_iteration(Iteration::Find, inputs, apply, call)
    }

    pub(super) fn borrowed_find_index(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_iteration(Iteration::FindIndex, inputs, apply, call)
    }

    pub(super) fn borrowed_find_last(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_iteration(Iteration::FindLast, inputs, apply, call)
    }

    pub(super) fn borrowed_find_last_index(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_iteration(Iteration::FindLastIndex, inputs, apply, call)
    }

    pub(super) fn borrowed_reduce(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_reduce_with(Iteration::Reduce, inputs, apply, call)
    }

    pub(super) fn borrowed_reduce_right(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.borrowed_reduce_with(Iteration::ReduceRight, inputs, apply, call)
    }

    fn borrowed_reduce_with(
        &mut self,
        method: Iteration,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let (callback, initial, missing) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            let callback = self.emit_call(
                Callee::Host(Host::ApplyArgument),
                &[list, zero],
                call,
                false,
            )?;
            let initial =
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?;
            let present = self.emit_call(
                Callee::Host(Host::ApplyArgumentPresent),
                &[list, one],
                call,
                false,
            )?;
            let missing = self.conversion_test("op_not", present)?;
            (callback, initial, missing)
        } else {
            let callback = inputs.get(1).copied().unwrap_or(undefined);
            let initial = inputs.get(2).copied().unwrap_or(undefined);
            let missing = self.constant(Word::from_bool(inputs.len() < 3))?;
            (callback, initial, missing)
        };

        let receiver_value = inputs.first().copied().unwrap_or(undefined);
        let (receiver, length) = self.prepare_callback(method, receiver_value, callback, call)?;
        let result = self.local()?;
        let stop = self.out.new_label();
        let iteration_inputs = [receiver, callback, initial];
        self.indexed_iteration(
            method,
            &iteration_inputs,
            call,
            length,
            result,
            stop,
            Some(missing),
        )?;
        Ok(result)
    }

    /// Box the receiver, read and convert length, then check that the callback
    /// is callable, in the pinned builtins' order.
    fn prepare_callback(
        &mut self,
        method: Iteration,
        receiver_value: i32,
        callback: i32,
        call: (usize, usize),
    ) -> Result<(i32, i32)> {
        let receiver = self.emit_call(
            Callee::Host(Host::ArrayPredicateReceiver(method)),
            &[receiver_value],
            call,
            false,
        )?;
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let raw_length = self.get_member((receiver, length_key))?;
        let raw_length = self.primitive(raw_length, call, Hint::Number)?;
        let length = self.emit_call(
            Callee::Host(Host::ArrayIncludesLength),
            &[raw_length],
            call,
            false,
        )?;
        self.emit_call(
            Callee::Host(Host::PredicateCallbackCheck(method)),
            &[callback],
            call,
            false,
        )?;
        Ok((receiver, length))
    }

    /// The intrinsic callback algorithm for
    /// `inputs = [receiver, callback, thisArg]`, or `[receiver, argumentList]`
    /// for `apply`.
    pub(super) fn borrowed_iteration(
        &mut self,
        method: Iteration,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let (callback, this_arg) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            let callback = self.emit_call(
                Callee::Host(Host::ApplyArgument),
                &[list, zero],
                call,
                false,
            )?;
            let this_arg =
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?;
            (callback, this_arg)
        } else {
            (
                inputs.get(1).copied().unwrap_or(undefined),
                inputs.get(2).copied().unwrap_or(undefined),
            )
        };

        let receiver_value = inputs.first().copied().unwrap_or(undefined);
        let (receiver, length) = self.prepare_callback(method, receiver_value, callback, call)?;

        let result = self.local()?;
        let stop = self.out.new_label();
        let iteration_inputs = [receiver, callback, this_arg];
        self.indexed_iteration(method, &iteration_inputs, call, length, result, stop, None)?;
        Ok(result)
    }
}
