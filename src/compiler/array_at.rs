// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver, length
// and index conversion order of `Array.prototype.at` is adapted from WebKit at
// revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/builtins/ArrayPrototype.js
//     at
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
//
// The `Array.prototype.at` algorithm itself is the ordinary script builtin
// `at` above. This file lowers its explicit `.call`/`.apply` forms so the
// length and index conversions stay observable in the caller's frames.

//! Lower the explicit `Array.prototype.at.call` and `.apply` forms for
//! array-like receivers. The receiver must not be nullish, then `length` is
//! read and converted before the index argument is converted, exactly as the
//! pinned builtin orders those steps. A present index is read with an ordinary
//! property get, so inherited values, holes, proxies and getters behave as in
//! `%Array.prototype.at%`.

use super::conversion::Hint;
use super::*;
use crate::interpreter::PrototypeKind;

impl Compiler<'_> {
    /// Recognize `Array.prototype.at.call(...)` and `.apply(...)` before their
    /// arguments run. The virtual builtin has no value to look up, so a
    /// concrete `Array.prototype.at` shadow falls back to ordinary dispatch.
    pub(super) fn at_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(i32, Label)>> {
        let ExprKind::Member {
            object: prototype,
            property: method,
            optional: false,
        } = &p.expr(object).kind
        else {
            return Ok(None);
        };
        let ExprKind::Member {
            object: base,
            property,
            optional: false,
        } = &p.expr(*prototype).kind
        else {
            return Ok(None);
        };
        if self.prototype_kind(p, *base, property) != Some(PrototypeKind::Array)
            || Self::spelled_key(p, method).as_deref() != Some("at")
        {
            return Ok(None);
        }
        let (array, key) = self.member(p, object, depth)?;
        let shadow = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: Some(PrototypeKind::Array),
                optional: false,
            }),
            &[key, array],
            call,
            false,
        )?;
        let args = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(shadow)], args)?;
        Ok(Some((shadow, args)))
    }

    /// The intrinsic `at` algorithm for `inputs = [receiver, index]`, or
    /// `[receiver, argumentList]` for `apply`.
    pub(super) fn borrowed_at(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let receiver = self.emit_call(
            Callee::Host(Host::ArrayAtReceiver),
            &[receiver],
            call,
            false,
        )?;

        // Step 2 of the pinned builtin reads and converts `length` before the
        // index argument is touched. A length object's valueOf is observable.
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let raw_length = self.get_member((receiver, length_key))?;
        let raw_length = self.primitive(raw_length, call, Hint::Number)?;
        let length = self.emit_call(
            Callee::Host(Host::ArrayAtLength),
            &[raw_length],
            call,
            false,
        )?;

        let index = match inputs.get(1) {
            Some(&list) if apply => {
                self.emit_call(Callee::Host(Host::ApplyFirstArgument), &[list], call, false)?
            }
            Some(&index) => index,
            None => undefined,
        };
        let index = self.primitive(index, call, Hint::Number)?;
        let relative = self.emit_call(
            Callee::Host(Host::ArrayAtIndex),
            &[index, length],
            call,
            false,
        )?;

        let zero = self.constant(Word::from_i32(0))?;
        let result = self.local()?;
        let miss = self.out.new_label();
        let done = self.out.new_label();
        let negative = self.binary(BinaryOp::Lt, relative, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(negative)], miss)?;
        let past = self.binary(BinaryOp::Ge, relative, length, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(past)], miss)?;
        let value = self.get_member((receiver, relative))?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(miss)?;
        self.mov(result, undefined)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
