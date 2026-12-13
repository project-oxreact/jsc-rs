// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `RegExp.prototype.toString` order and errors are adapted from WebKit at
// revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//
// That file is available under the GNU Lesser General Public License, version 2
// or later. See COPYING.LIB in this repository.
//

// RegExpPrototype.cpp
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2021 Apple Inc. All rights reserved.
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

//! Lower `RegExp.prototype.toString` for script receivers.
//!
//! The generic algorithm requires an object receiver, reads `source` then
//! `flags`, converts both with the ordinary string hint, and joins them as
//! `/source/flags`. A direct call uses the virtual method only when the
//! receiver inherits `RegExp.prototype`; `RegExp.prototype.toString.call`
//! applies the generic algorithm to any object.

use super::builtins::StringMethod;
use super::*;
use crate::interpreter::PrototypeKind;

impl Compiler<'_> {
    /// Direct `receiver.toString()`: only receivers that resolve the method
    /// through `RegExp.prototype` use the RegExp algorithm.
    pub(super) fn regexp_to_string_call(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let receiver = inputs[0];
        let result = self.local()?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        let regexp = self.emit_call(
            Callee::Host(Host::InheritsRegExpPrototype),
            &[receiver],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(regexp)], generic)?;
        let value = self.regexp_to_string_generic(inputs, call)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        self.virtual_function_tag(receiver, result, done, call)?;
        let value = self.emit_call(
            Callee::Host(Host::StringMethod(StringMethod::ToString)),
            inputs,
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// The generic algorithm with `inputs[0]` as the receiver.
    pub(super) fn regexp_to_string_generic(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(RuntimeValue::Scalar(super::Word::UNDEFINED))?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        self.emit_call(
            Callee::Host(Host::RegExpToStringReceiver),
            &[receiver],
            call,
            false,
        )?;
        let key = self.constant(RuntimeValue::text("source"))?;
        let source = self.get_member((receiver, key))?;
        let source = self.regexp_argument(source, call)?;
        let key = self.constant(RuntimeValue::text("flags"))?;
        let flags = self.get_member((receiver, key))?;
        let flags = self.regexp_argument(flags, call)?;
        self.emit_call(
            Callee::Host(Host::RegExpToStringJoin),
            &[source, flags],
            call,
            false,
        )
    }

    /// Recognize `RegExp.prototype.toString.call(...)` after a concrete
    /// replacement; otherwise the virtual method is lowered intrinsically.
    pub(super) fn regexp_to_string_shadow(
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
        if self.prototype_kind(p, *base, property) != Some(PrototypeKind::RegExp)
            || Self::spelled_key(p, method).as_deref() != Some("toString")
        {
            return Ok(None);
        }
        let (prototype_value, key) = self.member(p, object, depth)?;
        let shadow = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: Some(PrototypeKind::RegExp),
                optional: false,
            }),
            &[key, prototype_value],
            call,
            false,
        )?;
        let args = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(shadow)], args)?;
        Ok(Some((shadow, args)))
    }
}
