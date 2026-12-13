// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver and index
// conversion order of `String.prototype.at`, `charAt`, `charCodeAt` and
// `codePointAt` is adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//     stringProtoFuncAt
//     stringProtoFuncCharAt
//     stringProtoFuncCharCodeAt
//     stringProtoFuncCodePointAt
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
use crate::interpreter::PrototypeKind;

impl Compiler<'_> {
    pub(super) fn string_at_shadow(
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
        if self.prototype_kind(p, *base, property) != Some(PrototypeKind::String)
            || Self::spelled_key(p, method).as_deref() != Some(name)
        {
            return Ok(None);
        }
        let (array, key) = self.member(p, object, depth)?;
        let shadow = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: Some(PrototypeKind::String),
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
