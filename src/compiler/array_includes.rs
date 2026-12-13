// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver, length,
// fromIndex and SameValueZero order of `Array.prototype.includes` is adapted
// from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     argumentClampedIndexFromStartOrEnd
//     arrayProtoFuncIncludes
//
//   Source/JavaScriptCore/runtime/JSCJSValueInlines.h
//     sameValueZero
//
// Those files are available under the GNU Lesser General Public License,
// version 2 or later. See COPYING.LIB in this repository.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
 *  Copyright (C) 2003 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
 *  USA
 *
 */
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/JSCJSValueInlines.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2011-2021 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Lower the explicit `Array.prototype.includes.call` and `.apply` forms for
//! array-like receivers. The receiver must not be nullish; `length` is read
//! and converted before `fromIndex`, and a zero length returns false without
//! converting `fromIndex`. Each index is then read with an ordinary property
//! get and compared by SameValueZero, so holes, inherited values, getters and
//! proxies stay visible. Direct array calls use the same generic loop; strings
//! and typed arrays keep their existing paths.

use super::conversion::Hint;
use super::*;
use crate::interpreter::PrototypeKind;

impl Compiler<'_> {
    /// Recognize `Array.prototype.includes.call(...)` and `.apply(...)` before
    /// their arguments run. The virtual builtin has no value to look up, so a
    /// concrete `Array.prototype.includes` shadow falls back to dispatch.
    pub(super) fn includes_shadow(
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
            || Self::spelled_key(p, method).as_deref() != Some("includes")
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

    /// The intrinsic `includes` algorithm for
    /// `inputs = [receiver, searchElement, fromIndex]`, or
    /// `[receiver, argumentList]` for `apply`.
    pub(super) fn borrowed_includes(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        // A Function.prototype.apply argument list is expanded before the
        // builtin runs. Read the two arguments includes uses in that order.
        let (search, from) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            let search = self.emit_call(
                Callee::Host(Host::ApplyArgument),
                &[list, zero],
                call,
                false,
            )?;
            let from =
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?;
            (search, from)
        } else {
            let search = inputs.get(1).copied().unwrap_or(undefined);
            let from = inputs.get(2).copied().unwrap_or(undefined);
            (search, from)
        };

        let receiver = inputs.first().copied().unwrap_or(undefined);
        let receiver = self.emit_call(
            Callee::Host(Host::ArrayIncludesReceiver),
            &[receiver],
            call,
            false,
        )?;

        // Step 2 reads and converts length before fromIndex is touched.
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let raw_length = self.get_member((receiver, length_key))?;
        let raw_length = self.primitive(raw_length, call, Hint::Number)?;
        let length = self.emit_call(
            Callee::Host(Host::ArrayIncludesLength),
            &[raw_length],
            call,
            false,
        )?;

        let result = self.local()?;
        let false_value = self.constant(Word::from_bool(false))?;
        self.mov(result, false_value)?;
        let zero = self.constant(Word::from_i32(0))?;
        let done = self.out.new_label();
        let empty = self.binary(BinaryOp::StrictEq, length, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(empty)], done)?;

        let from = self.primitive(from, call, Hint::Number)?;
        let index = self.emit_call(
            Callee::Host(Host::ArrayIncludesFromIndex),
            &[from, length],
            call,
            false,
        )?;

        let next = self.out.new_label();
        let found = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let value = self.get_member((receiver, index))?;
        let same = self.emit_call(
            Callee::Host(Host::SameValueZero),
            &[search, value],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(same)], found)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(found)?;
        let true_value = self.constant(Word::from_bool(true))?;
        self.mov(result, true_value)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
