// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver, length,
// fromIndex and strict-equality order of `Array.prototype.indexOf` is adapted
// from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     argumentClampedIndexFromStartOrEnd
//     arrayProtoFuncIndexOf
//
// That file is available under the GNU Lesser General Public License, version
// 2 or later. See COPYING.LIB in this repository.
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

//! Lower the explicit `Array.prototype.indexOf.call` and `.apply` forms for
//! array-like receivers. The receiver must not be nullish; `length` is read
//! and converted before `fromIndex`, and a zero length returns -1 without
//! converting `fromIndex`. Each index is checked with `HasProperty` and only
//! then read with an ordinary property get, so holes are skipped while
//! inherited values, accessors and proxies stay visible. Values compare with
//! strict equality, so `NaN` never matches and either zero matches the other.
//! Direct array calls use the same generic loop; strings keep their existing
//! path, and typed arrays use the generic loop when an object `fromIndex` needs
//! script conversion.

use super::conversion::Hint;
use super::*;
use crate::interpreter::PrototypeKind;

impl Compiler<'_> {
    /// Recognize an explicit `.call`/`.apply` form of one of the array
    /// prototype methods lowered on this path before its arguments run. The
    /// virtual builtin has no value to look up, so a concrete shadow falls back
    /// to ordinary dispatch.
    pub(super) fn array_method_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
        name: &str,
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
            || Self::spelled_key(p, method).as_deref() != Some(name)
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

    pub(super) fn index_of_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(i32, Label)>> {
        self.array_method_shadow(p, object, depth, call, "indexOf")
    }

    /// The intrinsic `indexOf` algorithm for
    /// `inputs = [receiver, searchElement, fromIndex]`, or
    /// `[receiver, argumentList]` for `apply`.
    pub(super) fn borrowed_index_of(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        // A Function.prototype.apply argument list is expanded before the
        // builtin runs. Read the two arguments indexOf uses in that order.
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
            Callee::Host(Host::ArrayIndexOfReceiver),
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
        let not_found = self.constant(Word::from_i32(-1))?;
        self.mov(result, not_found)?;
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
        let advance = self.out.new_label();
        let found = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        // indexOf skips a missing index, but an inherited or accessor property
        // makes it present and is then read.
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(receiver), Register(index)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], advance)?;
        let value = self.get_member((receiver, index))?;
        let equal = self.binary(BinaryOp::StrictEq, search, value, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(equal)], found)?;
        self.out.bind(advance)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(found)?;
        self.mov(result, index)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
