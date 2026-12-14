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
//     padString
//     stringProtoFuncPadStart
//     stringProtoFuncPadEnd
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
use crate::interpreter::WellKnown;
use crate::strings::HtmlMethod;

impl Compiler<'_> {
    /// Frame of `String.prototype.at`, `charAt`, `charCodeAt`, and
    /// `codePointAt`: converts `this` with observable ToString, then the index
    /// with ToNumber, and indexes UTF-16 code units (or surrogate pairs for
    /// `codePointAt`), including O(log n) indexing on ropes.
    pub(super) fn string_at_frame(&mut self, method: StringMethod) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, call)?;
        let index = self.primitive(first, call, Hint::Number)?;
        let index = self.emit_call(Callee::Host(Host::ToNumber), &[index], call, false)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, index],
            call,
            false,
        )?;
        let name = match method {
            StringMethod::At => "at",
            StringMethod::CharAt => "charAt",
            StringMethod::CharCodeAt => "charCodeAt",
            StringMethod::CodePointAt => "codePointAt",
            _ => unreachable!("only code-unit access methods use string_at_frame"),
        };
        self.native_frames
            .push((start_of_region..self.out.position(), name));
        Ok((result, 1))
    }

    /// Frame of `String.prototype.slice`, `substring`, and `substr`.
    /// Converts `this` with observable ToString, then `start` with ToNumber,
    /// then an absent/undefined second argument stays undefined while any
    /// other value converts with ToNumber (so `{ valueOf() { return undefined; } }`
    /// becomes `NaN` rather than looking omitted).
    pub(super) fn string_slice_frame(&mut self, method: StringMethod) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, call)?;
        let start = self.primitive(first, call, Hint::Number)?;
        let start = self.emit_call(Callee::Host(Host::ToNumber), &[start], call, false)?;
        let second = self.string_position_value(first + 1, call)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, start, second],
            call,
            false,
        )?;
        let name = match method {
            StringMethod::Slice => "slice",
            StringMethod::Substring => "substring",
            StringMethod::Substr => "substr",
            _ => unreachable!("only slice, substring and substr use string_slice_frame"),
        };
        self.native_frames
            .push((start_of_region..self.out.position(), name));
        Ok((result, 2))
    }

    /// Frame of `String.prototype.repeat`: checks nullish receiver with
    /// repeat's message, converts receiver with observable ToString, converts
    /// count with ToNumber, then repeats with rope support and catchable OOM.
    pub(super) fn string_repeat_frame(&mut self) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.emit_call(
            Callee::Host(Host::StringRepeatReceiver),
            &[first - 1],
            call,
            false,
        )?;
        let receiver = self.string_coerce(receiver, call)?;
        let count = self.primitive(first, call, Hint::Number)?;
        let count = self.emit_call(Callee::Host(Host::ToNumber), &[count], call, false)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Repeat)),
            &[receiver, count],
            call,
            false,
        )?;
        self.native_frames
            .push((start_of_region..self.out.position(), "repeat"));
        Ok((result, 1))
    }

    pub(super) fn string_receiver_coerce(
        &mut self,
        value: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let receiver = self.emit_call(
            Callee::Host(Host::StringMethodReceiver),
            &[value],
            call,
            false,
        )?;
        self.string_coerce(receiver, call)
    }

    /// Frame of `String.prototype.padStart` / `padEnd`, matching `padString`:
    /// reject nullish receivers with the method's own message, convert `this`
    /// with observable ToString, convert `maxLength` with exact `ToLength`,
    /// return early without inspecting `fillString` when `maxLength <=
    /// string.length`, coerce non-undefined `fillString` lazily with
    /// observable ToString, return early on empty filler before length limits,
    /// then pad with UTF-16 code-unit truncation and bounded output checks.
    pub(super) fn string_pad_frame(&mut self, method: StringMethod) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let pad_start = matches!(method, StringMethod::PadStart);
        let start_of_region = self.out.position();
        let receiver = self.emit_call(
            Callee::Host(Host::PadReceiver(pad_start)),
            &[first - 1],
            call,
            false,
        )?;
        let receiver = self.string_coerce(receiver, call)?;
        let receiver = self.snapshot(receiver)?;
        let max_length = self.primitive(first, call, Hint::Number)?;
        let max_length = self.emit_call(
            Callee::Host(Host::ArrayIncludesLength),
            &[max_length],
            call,
            false,
        )?;
        let result = self.snapshot(receiver)?;
        let done = self.out.new_label();
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let string_length = self.get_member((receiver, length_key))?;
        let already_long = self.binary(BinaryOp::Le, max_length, string_length, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(already_long)], done)?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let fill_arg = first + 1;
        let fill_is_undefined = self.binary(BinaryOp::StrictEq, fill_arg, undefined, call.0)?;
        let space = self.constant(RuntimeValue::text(" "))?;
        let fill = self.local()?;
        let defaulted = self.out.new_label();
        let pad = self.out.new_label();
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(fill_is_undefined)],
            defaulted,
        )?;
        let converted_fill = self.string_coerce(fill_arg, call)?;
        let fill_length = self.get_member((converted_fill, length_key))?;
        let zero = self.constant(Word::from_i32(0))?;
        let empty_fill = self.binary(BinaryOp::StrictEq, fill_length, zero, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(empty_fill)], done)?;
        self.mov(fill, converted_fill)?;
        self.out.branch(opcode("op_jmp"), &[], pad)?;
        self.out.bind(defaulted)?;
        self.mov(fill, space)?;
        self.out.bind(pad)?;
        let padded = self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, max_length, fill],
            call,
            false,
        )?;
        self.mov(result, padded)?;
        self.out.bind(done)?;
        self.native_frames.push((
            start_of_region..self.out.position(),
            if pad_start { "padStart" } else { "padEnd" },
        ));
        Ok((result, 2))
    }

    /// Frame of the Annex B HTML methods, matching `createHTML`: reject a
    /// nullish receiver with the method's own message, then ToString `this`
    /// and, for a method with an attribute, ToString its argument.
    pub(super) fn string_html_frame(&mut self, method: HtmlMethod) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.emit_call(
            Callee::Host(Host::HtmlReceiver(method)),
            &[first - 1],
            call,
            false,
        )?;
        let receiver = self.string_coerce(receiver, call)?;
        let receiver = self.snapshot(receiver)?;
        let value = if method.attribute().is_some() {
            self.string_coerce(first, call)?
        } else {
            self.constant(RuntimeValue::text(""))?
        };
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Html(method))),
            &[receiver, value],
            call,
            false,
        )?;
        self.native_frames
            .push((start_of_region..self.out.position(), method.name()));
        Ok((result, usize::from(method.attribute().is_some())))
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

    /// Frame of `String.prototype.indexOf` and `lastIndexOf`: converts `this`
    /// with observable ToString, then `searchString` with observable ToString,
    /// then `position` with ToNumber.
    pub(super) fn string_search_frame(&mut self, method: StringMethod) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, call)?;
        let search = self.string_coerce(first, call)?;
        let position = self.string_position_value(first + 1, call)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, search, position],
            call,
            false,
        )?;
        let name = match method {
            StringMethod::IndexOf => "indexOf",
            StringMethod::LastIndexOf => "lastIndexOf",
            _ => unreachable!("only indexOf and lastIndexOf use string_search_frame"),
        };
        self.native_frames
            .push((start_of_region..self.out.position(), name));
        Ok((result, 2))
    }

    /// Frame of `String.prototype.startsWith`, `endsWith`, and `includes`:
    /// converts `this` with observable ToString, runs `IsRegExp` (including
    /// observable `Symbol.match` lookup) on `searchString`, converts
    /// `searchString` with observable ToString, then converts `position`.
    pub(super) fn string_predicate_frame(&mut self, method: StringMethod) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, call)?;
        let search = self.string_pattern_value(method, first, call)?;
        let position = self.string_position_value(first + 1, call)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver, search, position],
            call,
            false,
        )?;
        let name = match method {
            StringMethod::StartsWith => "startsWith",
            StringMethod::EndsWith => "endsWith",
            StringMethod::Includes => "includes",
            _ => unreachable!("only startsWith, endsWith and includes use string_predicate_frame"),
        };
        self.native_frames
            .push((start_of_region..self.out.position(), name));
        Ok((result, 2))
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
        self.string_coerce(value, call)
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

    /// Frame of zero-argument `String.prototype` methods (`trim`, `trimStart`,
    /// `trimEnd`, `isWellFormed`, `toWellFormed`, `toLowerCase`, `toUpperCase`).
    pub(super) fn string_no_args_frame(&mut self, method: StringMethod) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, call)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(method)),
            &[receiver],
            call,
            false,
        )?;
        let name = match method {
            StringMethod::Trim => "trim",
            StringMethod::TrimStart => "trimStart",
            StringMethod::TrimEnd => "trimEnd",
            StringMethod::IsWellFormed => "isWellFormed",
            StringMethod::ToWellFormed => "toWellFormed",
            StringMethod::ToLowerCase => "toLowerCase",
            StringMethod::ToUpperCase => "toUpperCase",
            _ => unreachable!("only zero-arg string methods use string_no_args_frame"),
        };
        self.native_frames
            .push((start_of_region..self.out.position(), name));
        Ok((result, 0))
    }

    /// StringPrototype.cpp toLocaleCase converts the receiver before reading
    /// the first argument. Every locale is validated even though only the
    /// first locale determines the mapping.
    pub(super) fn string_locale_case_frame(&mut self, upper: bool) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let start = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, (0, 0))?;
        let (locales, _) = self.intl_get_canonical_locales(first)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::LocaleCase(upper))),
            &[receiver, locales],
            (0, 0),
            false,
        )?;
        let name = if upper {
            "toLocaleUpperCase"
        } else {
            "toLocaleLowerCase"
        };
        self.native_frames.push((start..self.out.position(), name));
        Ok((result, 1))
    }

    /// Frame of `String.prototype.normalize`: converts `this` with observable
    /// ToString, keeps an absent or explicit `undefined` form as the NFC
    /// default, and converts any other form argument with observable ToString.
    pub(super) fn string_normalize_frame(&mut self) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, call)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let form = self.local()?;
        self.mov(form, undefined)?;
        let is_undefined = self.binary(BinaryOp::StrictEq, first, undefined, call.0)?;
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_undefined)], ready)?;
        let coerced = self.string_coerce(first, call)?;
        self.mov(form, coerced)?;
        self.out.bind(ready)?;
        let result = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::Normalize)),
            &[receiver, form],
            call,
            false,
        )?;
        self.native_frames
            .push((start_of_region..self.out.position(), "normalize"));
        Ok((result, 1))
    }

    /// Frame of `String.prototype[Symbol.iterator]`: rejects nullish `this`,
    /// converts generic receivers and overridden String wrappers with
    /// observable ToString, and allocates a `%StringIteratorPrototype%`
    /// instance in the callee realm without flattening ropes.
    pub(super) fn string_iterator_frame(&mut self) -> Result<(i32, usize)> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let start_of_region = self.out.position();
        let receiver = self.string_receiver_coerce(first - 1, call)?;
        let result = self.emit_call(
            Callee::Host(Host::CreateStringIterator),
            &[receiver],
            call,
            false,
        )?;
        self.native_frames
            .push((start_of_region..self.out.position(), "[Symbol.iterator]"));
        Ok((result, 0))
    }
}
