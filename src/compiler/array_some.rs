// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver, length,
// callback and short-circuit order of `Array.prototype.some` is adapted from
// WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/builtins/ArrayPrototype.js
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

//! Lower the explicit `Array.prototype.some.call` and `.apply` forms for
//! array-like receivers. The receiver is boxed as needed, `length` is read and
//! converted, then the callback is checked for callability, matching the pinned
//! builtin's order. The shared indexed loop reads each present index with an
//! ordinary get and calls back with `(element, index, receiver)`, honoring
//! `thisArg` and stopping at the first truthy result. Holes are skipped;
//! inherited values, accessors and proxies stay visible.

use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    pub(super) fn some_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(i32, Label)>> {
        self.array_method_shadow(p, object, depth, call, "some")
    }

    /// The intrinsic `some` algorithm for `inputs = [receiver, callback, thisArg]`,
    /// or `[receiver, argumentList]` for `apply`.
    pub(super) fn borrowed_some(
        &mut self,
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

        let receiver = inputs.first().copied().unwrap_or(undefined);
        let receiver = self.emit_call(
            Callee::Host(Host::ArraySomeReceiver),
            &[receiver],
            call,
            false,
        )?;

        // The pinned builtin reads and converts length before checking that
        // the callback is callable.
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
            Callee::Host(Host::SomeCallbackCheck),
            &[callback],
            call,
            false,
        )?;

        let result = self.local()?;
        let none = self.constant(Word::from_bool(false))?;
        self.mov(result, none)?;
        let stop = self.out.new_label();
        let iteration_inputs = [receiver, callback, this_arg];
        self.indexed_iteration(
            super::array_iteration::Iteration::Any,
            &iteration_inputs,
            call,
            length,
            result,
            stop,
        )?;
        Ok(result)
    }
}
