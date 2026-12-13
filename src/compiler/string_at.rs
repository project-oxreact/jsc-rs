// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver and index
// conversion order of `String.prototype.at`, `charAt`, `charCodeAt`,
// `codePointAt`, `startsWith`, `endsWith`, `includes`, `repeat`, `trim`,
// `trimStart` and `trimEnd` is adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//     stringProtoFuncAt
//     stringProtoFuncCharAt
//     stringProtoFuncCharCodeAt
//     stringProtoFuncCodePointAt
//     stringProtoFuncStartsWith
//     stringProtoFuncEndsWith
//     stringProtoFuncTrim
//     stringProtoFuncTrimStart
//     stringProtoFuncTrimEnd
//     stringProtoFuncConcat
//
// That file is available under the GNU Lesser General Public License, version
// 2 or later. See COPYING.LIB in this repository.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/StringPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2024 Apple Inc. All rights reserved.
 *  Copyright (C) 2009 Torch Mobile, Inc.
 *  Copyright (C) 2015 Jordan Harband (ljharb@gmail.com)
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
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

//! Lower the explicit `String.prototype.at`, `charAt`, `charCodeAt` and
//! `codePointAt` `.call`/`.apply` forms. The receiver is converted with
//! ToString (observable for objects) and the index with ToIntegerOrInfinity,
//! then the existing string method implementation produces the UTF-16 code
//! unit or supplementary code point.

use super::builtins::StringMethod;
use super::conversion::Hint;
use super::*;
use crate::interpreter::{PrototypeKind, WellKnown};

impl Compiler<'_> {
    pub(super) fn string_at_shadow(
        &mut self,
        p: &Program,
        object: ExprId,
        depth: u16,
        call: (usize, usize),
        name: &str,
    ) -> Result<Option<(methods::MethodLookup, Label)>> {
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
        if self.prototype_kind(p, *base, property) != Some(PrototypeKind::String)
            || Self::spelled_key(p, method).as_deref() != Some(name)
        {
            return Ok(None);
        }
        self.borrowed_lookup(p, object, depth, call, PrototypeKind::String)
    }

    /// `inputs` is `[receiver, index]` for `.call` or `[receiver, argumentList]`
    /// for `.apply`.
    pub(super) fn borrowed_string_at(
        &mut self,
        method: StringMethod,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let index = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            self.emit_call(
                Callee::Host(Host::ApplyArgument),
                &[list, zero],
                call,
                false,
            )?
        } else {
            inputs.get(1).copied().unwrap_or(undefined)
        };
        let receiver = self.string_receiver(inputs.first().copied().unwrap_or(undefined), call)?;
        let index = self.primitive(index, call, Hint::Number)?;
        self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, index],
            call,
            false,
        )
    }

    /// `String.prototype.slice` / `substring` called explicitly. `inputs` is
    /// `[receiver, start, end]` for `.call` or `[receiver, argumentList]` for
    /// `.apply`. The
    /// receiver converts with the same observable ToString as the other borrowed
    /// string methods, then start and end convert with the number hint, in
    /// order, before the extraction runs.
    pub(super) fn borrowed_string_slice(
        &mut self,
        method: StringMethod,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let (start, end) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            (
                self.emit_call(
                    Callee::Host(Host::ApplyArgument),
                    &[list, zero],
                    call,
                    false,
                )?,
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?,
            )
        } else {
            (
                inputs.get(1).copied().unwrap_or(undefined),
                inputs.get(2).copied().unwrap_or(undefined),
            )
        };
        let receiver = self.string_receiver(inputs.first().copied().unwrap_or(undefined), call)?;
        let start = self.primitive(start, call, Hint::Number)?;
        let end = self.primitive(end, call, Hint::Number)?;
        self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, start, end],
            call,
            false,
        )
    }

    /// `String.prototype.substr` called explicitly. Same borrowed shape as
    /// slice/substring, but the second argument is a length: an explicit
    /// `undefined` length selects the rest of the string, while any other
    /// value converts with the number hint after start. The receiver
    /// conversion runs first.
    pub(super) fn borrowed_string_substr(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let (start, length) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            (
                self.emit_call(
                    Callee::Host(Host::ApplyArgument),
                    &[list, zero],
                    call,
                    false,
                )?,
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?,
            )
        } else {
            (
                inputs.get(1).copied().unwrap_or(undefined),
                inputs.get(2).copied().unwrap_or(undefined),
            )
        };
        let receiver = self.string_receiver(inputs.first().copied().unwrap_or(undefined), call)?;
        let start = self.primitive(start, call, Hint::Number)?;
        // Only an absent or explicit undefined second argument keeps the
        // default length; any other value converts with the number hint.
        let length = self.string_position_value(length, call)?;
        self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Substr)),
            &[receiver, start, length],
            call,
            false,
        )
    }

    /// `String.prototype.padStart` or `padEnd` called explicitly. `inputs` is `[receiver,
    /// maxLength, fill]` for `.call` or `[receiver, argumentList]` for
    /// `.apply`. The receiver converts with the observable ToString, then
    /// maxLength with the number hint, then the fill string — an absent or
    /// explicit undefined fill defaults to a single space.
    pub(super) fn borrowed_string_pad(
        &mut self,
        method: StringMethod,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        // padStart/padEnd have their own nullish message, unlike the generic
        // "Type error" the shared receiver helper produces.
        let receiver = inputs
            .first()
            .copied()
            .unwrap_or(self.constant(Word::UNDEFINED)?);
        let pad_start = matches!(method, StringMethod::PadStart);
        let receiver = self.emit_call(
            Callee::Host(Host::PadReceiver(pad_start)),
            &[receiver],
            call,
            false,
        )?;
        let receiver = self.primitive(receiver, call, Hint::String)?;
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[receiver],
            call,
            false,
        )?;
        let receiver =
            self.emit_call(Callee::Host(Host::ToStringValue), &[receiver], call, false)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let (max_length, fill) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            (
                self.emit_call(
                    Callee::Host(Host::ApplyArgument),
                    &[list, zero],
                    call,
                    false,
                )?,
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?,
            )
        } else {
            (
                inputs.get(1).copied().unwrap_or(undefined),
                inputs.get(2).copied().unwrap_or(undefined),
            )
        };
        let max_length = self.primitive(max_length, call, Hint::Number)?;
        let max_length = self.emit_call(
            Callee::Host(Host::ArrayIncludesLength),
            &[max_length],
            call,
            false,
        )?;
        let fill_is_undefined = self.binary(BinaryOp::StrictEq, fill, undefined, call.0)?;
        // The reference reads ToLength(maxLength) before the fill and only
        // converts the fill when padding will actually happen: a maxLength at
        // or below the string length returns the string without touching the
        // fill, so a symbol fill does not throw there.
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let string_length = self.get_member((receiver, length_key))?;
        let already_long = self.binary(BinaryOp::Le, max_length, string_length, call.0)?;
        // Only an absent or explicit undefined fill keeps the space default.
        let space = self.constant(RuntimeValue::text(" "))?;
        let converted = self.local()?;
        let defaulted = self.out.new_label();
        let fill_done = self.out.new_label();
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(fill_is_undefined)],
            defaulted,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(already_long)], fill_done)?;
        let converted_fill = self.string_search_value(fill, call)?;
        self.mov(converted, converted_fill)?;
        self.out.branch(opcode("op_jmp"), &[], fill_done)?;
        self.out.bind(defaulted)?;
        self.mov(converted, space)?;
        self.out.bind(fill_done)?;
        let fill = converted;
        self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, max_length, fill],
            call,
            false,
        )
    }

    /// Frame of `String.prototype.concat`, matching `stringProtoFuncConcat`:
    /// reject nullish receivers with concat's message, convert the receiver
    /// with observable ToString, then convert and append each argument in
    /// order. Specialized for 0, 1 and 2 arguments to avoid allocating a rest
    /// array and to match WebKit's two-argument conversion order.
    pub(super) fn string_concat_frame(&mut self, arity: u8) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.emit_call(
            Callee::Host(Host::ConcatReceiver),
            &[first - 1],
            call,
            false,
        )?;
        let receiver = self.string_coerce(receiver, call)?;
        let (result, parameters) = match arity {
            0 => (receiver, 0),
            1 => {
                let arg0 = self.string_coerce(first, call)?;
                (self.binary(BinaryOp::Add, receiver, arg0, call.0)?, 1)
            }
            2 => {
                let arg0 = self.string_coerce(first, call)?;
                let arg1 = self.string_coerce(first + 1, call)?;
                let joined = self.binary(BinaryOp::Add, receiver, arg0, call.0)?;
                (self.binary(BinaryOp::Add, joined, arg1, call.0)?, 2)
            }
            _ => {
                let acc = self.snapshot(receiver)?;
                let args = self.local()?;
                self.emit("op_create_rest", &[Register(args), Unsigned(0)])?;
                let length = self.iterator_member(args, "length")?;
                let zero = self.constant(Word::from_i32(0))?;
                let index = self.snapshot(zero)?;
                let step = self.out.new_label();
                let done = self.out.new_label();
                self.out.bind(step)?;
                self.out.branch(
                    opcode("op_jstricteq"),
                    &[Register(index), Register(length)],
                    done,
                )?;
                let item = self.get_member((args, index))?;
                let converted = self.string_coerce(item, call)?;
                let joined = self.binary(BinaryOp::Add, acc, converted, call.0)?;
                self.mov(acc, joined)?;
                self.emit("op_inc", &[Register(index), Unsigned(0)])?;
                self.out.branch(opcode("op_jmp"), &[], step)?;
                self.out.bind(done)?;
                (acc, 0)
            }
        };
        self.native_frames
            .push((start_of_region..self.out.position(), "concat"));
        Ok((result, parameters))
    }

    /// Observable `ToString` using the general string-hint conversion
    /// (`Hint::Join`) so arrays, plain objects, wrappers with overridden
    /// hooks and `Symbol.toPrimitive` all convert in VM frames while symbols
    /// throw.
    pub(super) fn string_coerce(&mut self, value: i32, call: (usize, usize)) -> Result<i32> {
        let value = self.primitive(value, call, Hint::Join)?;
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[value],
            call,
            false,
        )?;
        self.emit_call(Callee::Host(Host::ToStringValue), &[value], call, false)
    }

    /// `indexOf` and `lastIndexOf` read a search value and a position. The
    /// search value is converted before the position, both after the receiver.
    pub(super) fn borrowed_string_search(
        &mut self,
        method: StringMethod,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let (search, position) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            (
                self.emit_call(
                    Callee::Host(Host::ApplyArgument),
                    &[list, zero],
                    call,
                    false,
                )?,
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?,
            )
        } else {
            (
                inputs.get(1).copied().unwrap_or(undefined),
                inputs.get(2).copied().unwrap_or(undefined),
            )
        };
        let receiver = self.string_receiver(inputs.first().copied().unwrap_or(undefined), call)?;
        let search = self.string_search_value(search, call)?;
        let position = self.primitive(position, call, Hint::Number)?;
        self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, search, position],
            call,
            false,
        )
    }

    /// `startsWith`/`endsWith`/`includes` convert the receiver, run IsRegExp
    /// on the search value (including an observable `Symbol.match` get), convert the
    /// search string, then convert the position.
    pub(super) fn borrowed_string_pattern(
        &mut self,
        method: StringMethod,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let (search, position) = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            let one = self.constant(Word::from_i32(1))?;
            (
                self.emit_call(
                    Callee::Host(Host::ApplyArgument),
                    &[list, zero],
                    call,
                    false,
                )?,
                self.emit_call(Callee::Host(Host::ApplyArgument), &[list, one], call, false)?,
            )
        } else {
            (
                inputs.get(1).copied().unwrap_or(undefined),
                inputs.get(2).copied().unwrap_or(undefined),
            )
        };
        let receiver = self.string_receiver(inputs.first().copied().unwrap_or(undefined), call)?;
        let search = self.string_pattern_value(method, search, call)?;
        let position = self.string_position_value(position, call)?;
        self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, search, position],
            call,
            false,
        )
    }

    /// IsRegExp then ToString for a `startsWith`/`endsWith`/`includes` search
    /// value. A
    /// `Symbol.match` getter and an own RegExp slot both throw before the
    /// search string is converted.
    pub(super) fn string_pattern_value(
        &mut self,
        method: StringMethod,
        value: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let object = self.conversion_test("op_is_object", value)?;
        let convert = self.out.new_label();
        let regexp = self.out.new_label();
        let internal = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], convert)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::Match)),
            &[],
            call,
            false,
        )?;
        let matcher = self.get_member((value, key))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let is_undefined = self.binary(BinaryOp::StrictEq, matcher, undefined, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_undefined)], internal)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(matcher)], regexp)?;
        self.out.branch(opcode("op_jmp"), &[], convert)?;
        self.out.bind(internal)?;
        let internal_regexp =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[value], call, false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(internal_regexp)], regexp)?;
        self.out.branch(opcode("op_jmp"), &[], convert)?;
        self.out.bind(regexp)?;
        let name = match method {
            StringMethod::StartsWith => "startsWith",
            StringMethod::EndsWith => "endsWith",
            StringMethod::Includes => "includes",
            _ => unreachable!("only startsWith, endsWith and includes use pattern values"),
        };
        self.throw_error(
            "TypeError",
            &format!("Argument to String.prototype.{name} cannot be a RegExp"),
        )?;
        self.out.bind(convert)?;
        self.string_search_value(value, call)
    }

    /// A missing or explicit `undefined` position keeps the method default;
    /// any other value is converted with the number hint and ToNumber.
    pub(super) fn string_position_value(
        &mut self,
        value: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let result = self.local()?;
        self.mov(result, undefined)?;
        let is_undefined = self.binary(BinaryOp::StrictEq, value, undefined, call.0)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_undefined)], done)?;
        let primitive = self.primitive(value, call, Hint::Number)?;
        let number = self.emit_call(Callee::Host(Host::ToNumber), &[primitive], call, false)?;
        self.mov(result, number)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// `repeat` uses its own nullish-receiver message, then the common
    /// ToString and observable count conversion.
    pub(super) fn borrowed_string_repeat(
        &mut self,
        inputs: &[i32],
        apply: bool,
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let count = if apply {
            let list = inputs.get(1).copied().unwrap_or(undefined);
            let zero = self.constant(Word::from_i32(0))?;
            self.emit_call(
                Callee::Host(Host::ApplyArgument),
                &[list, zero],
                call,
                false,
            )?
        } else {
            inputs.get(1).copied().unwrap_or(undefined)
        };
        let receiver = self.emit_call(
            Callee::Host(Host::StringRepeatReceiver),
            &[inputs.first().copied().unwrap_or(undefined)],
            call,
            false,
        )?;
        let receiver = self.primitive(receiver, call, Hint::String)?;
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[receiver],
            call,
            false,
        )?;
        let receiver =
            self.emit_call(Callee::Host(Host::ToStringValue), &[receiver], call, false)?;
        let count = self.primitive(count, call, Hint::Number)?;
        self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Repeat)),
            &[receiver, count],
            call,
            false,
        )
    }

    /// Trimming and well-formedness methods convert only the receiver.
    pub(super) fn borrowed_string_no_args(
        &mut self,
        method: StringMethod,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = self.string_receiver(inputs.first().copied().unwrap_or(undefined), call)?;
        self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver],
            call,
            false,
        )
    }

    fn string_receiver(&mut self, value: i32, call: (usize, usize)) -> Result<i32> {
        let receiver = self.emit_call(
            Callee::Host(Host::StringMethodReceiver),
            &[value],
            call,
            false,
        )?;
        let receiver = self.primitive(receiver, call, Hint::String)?;
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[receiver],
            call,
            false,
        )?;
        self.emit_call(Callee::Host(Host::ToStringValue), &[receiver], call, false)
    }

    /// Observable ToString for a search value, including symbol rejection.
    pub(super) fn string_search_value(&mut self, value: i32, call: (usize, usize)) -> Result<i32> {
        let value = self.primitive(value, call, Hint::String)?;
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[value],
            call,
            false,
        )?;
        self.emit_call(Callee::Host(Host::ToStringValue), &[value], call, false)
    }
}
