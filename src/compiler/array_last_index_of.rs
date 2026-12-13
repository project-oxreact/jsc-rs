// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver, length,
// fromIndex and strict-equality order of `Array.prototype.lastIndexOf` is
// adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     argumentClampedIndexFromStartOrEnd
//     arrayProtoFuncLastIndexOf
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

//! Lower the explicit `Array.prototype.lastIndexOf.call` and `.apply` forms
//! for array-like receivers. The receiver must not be nullish; `length` is
//! read and converted before `fromIndex`, and a zero length returns -1 without
//! converting `fromIndex`. A missing `fromIndex` starts at the last index,
//! while an explicit `undefined` converts to zero, matching the pinned host
//! function's argument-count check. Indexes are visited from high to low, each
//! checked with `HasProperty` before an ordinary get, so holes are skipped
//! while inherited values, accessors and proxies stay visible. Values compare
//! with strict equality, so `NaN` never matches. Direct array calls use the
//! same generic loop; strings and typed arrays keep their existing paths.

use super::conversion::Hint;
use super::*;

// Bound a descending search so an enormous sparse length cannot consume the
// whole instruction budget one property visit at a time. The limit matches
// the other array element bounds in this compiler.
const MAX_SEARCH_ELEMENTS: i32 = 1 << 20;

impl Compiler<'_> {
    pub(super) fn last_index_of_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
        self.array_method_shadow(p, object, depth, call, "lastIndexOf")
    }

    /// The intrinsic `lastIndexOf` algorithm for
    /// `inputs = [receiver, searchElement, fromIndex]`, or
    /// `[receiver, argumentList]` for `apply`.
    pub(super) fn borrowed_last_index_of(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        self.last_index_of_with(inputs, apply, None, call)
    }

    /// `borrowed_last_index_of` where whether `fromIndex` was passed is a register, for a frame
    /// that is called with any number of arguments.
    pub(super) fn last_index_of_with(
        &mut self,
        inputs: &[i32],
        apply: bool,
        passed: Option<i32>,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        // A Function.prototype.apply argument list is expanded before the
        // builtin runs. Read the two arguments lastIndexOf uses in that order.
        let (search, from, present) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let search = self.emit_call(
                Callee::Host(Host::ApplyArgument),
                &[list, zero],
                call,
                false,
            )?;
            let from =
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?;
            let present = self.emit_call(
                Callee::Host(Host::ApplyArgumentPresent),
                &[list, one],
                call,
                false,
            )?;
            (search, from, present)
        } else {
            let search = inputs.get(1).copied().unwrap_or(undefined);
            let present = match passed {
                Some(register) => register,
                None => self.constant(Word::from_bool(inputs.get(2).is_some()))?,
            };
            let from = inputs.get(2).copied().unwrap_or(undefined);
            (search, from, present)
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
        let end = self.out.new_label();
        let empty = self.binary(BinaryOp::StrictEq, length, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(empty)], end)?;

        // A missing fromIndex is not the same as an explicit undefined: the
        // former starts at the last index, the latter converts to zero.
        let from = self.primitive(from, call, Hint::Number)?;
        let index = self.emit_call(
            Callee::Host(Host::ArrayLastIndexFrom),
            &[from, length, present],
            call,
            false,
        )?;

        let max_visits = self.constant(Word::from_i32(MAX_SEARCH_ELEMENTS))?;
        let budget = self.snapshot(max_visits)?;
        let next = self.out.new_label();
        let advance = self.out.new_label();
        let found = self.out.new_label();
        let limit = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Ge, index, zero, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let exhausted = self.binary(BinaryOp::StrictEq, budget, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(exhausted)], limit)?;
        // lastIndexOf skips a missing index, but an inherited or accessor
        // property makes it present and is then read.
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
        self.emit("op_dec", &[Register(index), Unsigned(0)])?;
        self.emit("op_dec", &[Register(budget), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(found)?;
        self.mov(result, index)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(limit)?;
        self.emit_call(Callee::Host(Host::ArraySearchLimit), &[], call, false)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(done)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(end)?;
        Ok(result)
    }
}
