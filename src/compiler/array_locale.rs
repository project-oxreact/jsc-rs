// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `Array.prototype.toLocaleString` dispatch order and separator are adapted
// from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//
// That file is available under the GNU Lesser General Public License, version 2
// or later. See COPYING.LIB in this repository.
//

// ArrayPrototype.cpp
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

//! Lower `Array.prototype.toLocaleString` into an indexed loop.
//!
//! The loop appends the locale separator before every element after the first,
//! leaves null and undefined elements empty, dispatches a present
//! `toLocaleString` property, and falls back to the default string form for
//! intrinsic values. The fallback array path uses the existing recursive join
//! guard for cyclic input.

use super::*;
use crate::interpreter::TypedStep;

impl Compiler<'_> {
    pub(super) fn locale_string(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let array = self.out.new_label();
        let done = self.out.new_label();
        let function = self.conversion_test("op_is_callable", inputs[0])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(function)], array)?;
        let result = self.function_locale_string(inputs[0], call)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(array)?;
        let value = self.array_to_locale_string(inputs, call)?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    // Object.prototype.toLocaleString invokes the current toString with
    // no arguments. In particular it does not use @@toPrimitive or valueOf.
    fn function_locale_string(&mut self, receiver: i32, call: (usize, usize)) -> Result<i32> {
        let method = self.out.new_label();
        let done = self.out.new_label();
        let key = self.constant(RuntimeValue::text("toString"))?;
        let present = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: Some(interpreter::PrototypeKind::Object),
                optional: false,
            }),
            &[key, receiver],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(present)], method)?;
        let result = self.borrowed_object_to_string(&[receiver], call)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(method)?;
        let target = self.get_member((receiver, key))?;
        let value = self.emit_call_with_receiver(
            Callee::Register(target),
            &[],
            call,
            false,
            Some(receiver),
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn array_to_locale_string(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let array = inputs[0];
        let length =
            self.emit_call(Callee::Host(Host::ArrayLocaleLength), &[array], call, false)?;
        self.locale_string_loop(inputs, length, call)
    }

    /// The frame of `Array.prototype.toLocaleString`, with `this` in its first register, then
    /// `locales` and `options`: `ToObject` of the receiver, its length, and each element's own
    /// `toLocaleString` called with the two arguments, joined by commas.
    pub(super) fn locale_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let copies = self.constant(Word::FALSE)?;
        let object = self.sort_step(TypedStep::ReverseReceiver, &[first - 1, copies])?;
        let begin = self.out.position();
        let length = self.array_like_length(object, call)?;
        let result = self.locale_string_loop(&[object, first, first + 1], length, call)?;
        self.native_frames
            .push((begin..self.out.position(), "toLocaleString"));
        Ok(result)
    }

    /// The elements of `inputs[0]` below `length`, converted and joined.
    fn locale_string_loop(
        &mut self,
        inputs: &[i32],
        length: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let array = inputs[0];
        let undefined = self.constant(Word::UNDEFINED)?;
        let locales = inputs.get(1).copied().unwrap_or(undefined);
        let options = inputs.get(2).copied().unwrap_or(undefined);
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let empty = self.constant(RuntimeValue::text(""))?;
        let result = self.snapshot(empty)?;
        let separator = self.constant(RuntimeValue::text(","))?;
        let key = self.constant(RuntimeValue::text("toLocaleString"))?;

        let next = self.out.new_label();
        let advance = self.out.new_label();
        let custom = self.out.new_label();
        let done = self.out.new_label();

        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;

        let has_prefix = self.binary(BinaryOp::Gt, index, zero, call.0)?;
        let no_prefix = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(has_prefix)], no_prefix)?;
        let joined = self.binary(BinaryOp::Add, result, separator, call.0)?;
        self.mov(result, joined)?;
        self.out.bind(no_prefix)?;

        let value = self.get_member((array, index))?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(value)], advance)?;

        let present = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: None,
                optional: false,
            }),
            &[key, value],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(present)], custom)?;

        let ordinary = self.out.new_label();
        let append = self.out.new_label();
        // An object without a `toLocaleString` of its own or a prototype's, a function included,
        // is converted as `Object.prototype.toLocaleString` does, with its `toString`.
        let function = self.conversion_test("op_is_object", value)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(function)], ordinary)?;
        let localized = self.function_locale_string(value, call)?;
        let text = self.string_value(localized, call)?;
        self.out.branch(opcode("op_jmp"), &[], append)?;
        self.out.bind(ordinary)?;
        let fallback = self.emit_call(
            Callee::Host(Host::ArrayLocaleDefault),
            &[value],
            call,
            false,
        )?;
        self.mov(text, fallback)?;
        self.out.bind(append)?;
        let joined = self.binary(BinaryOp::Add, result, text, call.0)?;
        self.mov(result, joined)?;
        self.out.branch(opcode("op_jmp"), &[], advance)?;

        self.out.bind(custom)?;
        let method = self.get_member((value, key))?;
        self.emit_call(
            Callee::Host(Host::CheckLocaleStringMethod),
            &[method, value],
            call,
            false,
        )?;
        let localized = self.emit_call_with_receiver(
            Callee::Register(method),
            &[locales, options],
            call,
            false,
            Some(value),
        )?;
        let text = self.string_value(localized, call)?;
        let joined = self.binary(BinaryOp::Add, result, text, call.0)?;
        self.mov(result, joined)?;

        self.out.bind(advance)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
