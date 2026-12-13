// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `Array.prototype.join` length-first and separator conversion order is adapted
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

//! Lower `Array.prototype.join` and its `.call`/`.apply` forms for array-like
//! receivers. The captured length is read before the separator is converted,
//! then elements are read and converted one at a time. Property getters and
//! script `toString` methods therefore run in the observable order.

use super::parser::Property;
use super::*;

impl Compiler<'_> {
    /// Recognize `Array.prototype.join.call(...)`, `.apply(...)` and the same
    /// forms on an array literal. Returning `None` leaves the ordinary call
    /// path untouched.
    pub(super) fn array_join_call(
        &mut self,
        p: &Program,
        id: ExprId,
        depth: u16,
    ) -> Result<Option<i32>> {
        let ExprKind::Call {
            callee,
            arguments,
            optional: false,
        } = &p.expr(id).kind
        else {
            return Ok(None);
        };
        let ExprKind::Member {
            object: join,
            property: Property::Named(method),
            optional: false,
        } = &p.expr(*callee).kind
        else {
            return Ok(None);
        };
        if method != "call" && method != "apply" || !self.is_array_join_value(p, *join) {
            return Ok(None);
        }
        if spread::contains(p, arguments) {
            return Ok(None);
        }
        let call = (p.expr(id).span.start.offset, p.expr(id).span.end.offset);
        let undefined = self.constant(RuntimeValue::Scalar(Word::UNDEFINED))?;
        let receiver = match arguments.first() {
            Some(argument) => self.expr(p, *argument, depth)?,
            None => undefined,
        };
        let separator = if method == "call" {
            match arguments.get(1) {
                Some(argument) => self.expr(p, *argument, depth)?,
                None => undefined,
            }
        } else {
            match arguments.get(1) {
                Some(argument) => {
                    let list = self.expr(p, *argument, depth)?;
                    self.emit_call(Callee::Host(Host::ApplyFirstArgument), &[list], call, false)?
                }
                None => undefined,
            }
        };
        self.array_join_with(receiver, separator, call).map(Some)
    }

    pub(super) fn array_join(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(RuntimeValue::Scalar(Word::UNDEFINED))?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let separator = inputs.get(1).copied().unwrap_or(undefined);
        self.array_join_with(receiver, separator, call)
    }

    fn is_array_join_value(&self, p: &Program, id: ExprId) -> bool {
        let ExprKind::Member {
            object,
            property: Property::Named(name),
            ..
        } = &p.expr(id).kind
        else {
            return false;
        };
        if name != "join" {
            return false;
        }
        match &p.expr(*object).kind {
            ExprKind::Member {
                object: base,
                property: Property::Named(prototype),
                ..
            } if prototype == "prototype" => {
                matches!(&p.expr(*base).kind, ExprKind::Identifier(name)
                    if name == "Array" && self.binding(name).is_none() && !self.dynamic_name(name))
            }
            ExprKind::Array(_) => true,
            _ => false,
        }
    }

    fn array_join_with(
        &mut self,
        receiver: i32,
        separator_value: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        // Step 2 captures length before step 4's separator conversion.
        let length_key = self.constant(RuntimeValue::text("length"))?;
        let raw_length = self.get_member((receiver, length_key))?;
        self.join_elements(receiver, raw_length, separator_value, call)
    }

    pub(super) fn join_elements(
        &mut self,
        receiver: i32,
        raw_length: i32,
        separator_value: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let length = self.emit_call(
            Callee::Host(Host::ArrayJoinLength),
            &[raw_length],
            call,
            false,
        )?;
        let separator = self.local()?;
        let undefined = self.emit_call(
            Callee::Host(Host::IsUndefined),
            &[separator_value],
            call,
            false,
        )?;
        let default_separator = self.out.new_label();
        let separator_done = self.out.new_label();
        self.out.branch(
            opcode("op_jtrue"),
            &[Register(undefined)],
            default_separator,
        )?;
        let text = self.string_value(separator_value, call)?;
        self.mov(separator, text)?;
        self.out.branch(opcode("op_jmp"), &[], separator_done)?;
        self.out.bind(default_separator)?;
        let comma = self.constant(RuntimeValue::text(","))?;
        self.mov(separator, comma)?;
        self.out.bind(separator_done)?;

        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let empty = self.constant(RuntimeValue::text(""))?;
        let result = self.snapshot(empty)?;

        let next = self.out.new_label();
        let advance = self.out.new_label();
        let no_prefix = self.out.new_label();
        let done = self.out.new_label();

        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let has_prefix = self.binary(BinaryOp::Gt, index, zero, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(has_prefix)], no_prefix)?;
        let joined = self.binary(BinaryOp::Add, result, separator, call.0)?;
        self.mov(result, joined)?;
        self.out.bind(no_prefix)?;

        let value = self.get_member((receiver, index))?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(value)], advance)?;
        let text = self.string_value_with(value, call, Host::ArrayJoinString)?;
        let joined = self.binary(BinaryOp::Add, result, text, call.0)?;
        self.mov(result, joined)?;

        self.out.bind(advance)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// `ToString(value)` with script conversion of an object, symbols throwing.
    pub(super) fn string_value(&mut self, value: i32, call: (usize, usize)) -> Result<i32> {
        self.string_value_with(value, call, Host::ToStringValue)
    }

    fn string_value_with(
        &mut self,
        value: i32,
        call: (usize, usize),
        conversion: Host,
    ) -> Result<i32> {
        self.emit_call(
            Callee::Host(Host::ToStringSymbolCheck),
            &[value],
            call,
            false,
        )?;
        let primitive = self.snapshot(value)?;
        let scalar = self.out.new_label();
        let object = self.conversion_test("op_is_object", value)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], scalar)?;
        let converted = self.emit_call_with_receiver(
            Callee::Array(interpreter::ArrayBuiltin::JoinElement),
            &[],
            call,
            false,
            Some(value),
        )?;
        self.mov(primitive, converted)?;
        self.out.bind(scalar)?;
        self.emit_call(Callee::Host(conversion), &[primitive], call, false)
    }

    /// Array.prototype.toString uses the live join method, falling back to
    /// Object.prototype.toString if a replacement is not callable.
    pub(super) fn array_to_string(&mut self, receiver: i32) -> Result<i32> {
        let key = self.constant(RuntimeValue::text("join"))?;
        let present = self.emit_call(
            Callee::Host(Host::HasMethod {
                home: Some(interpreter::PrototypeKind::Array),
                optional: false,
            }),
            &[key, receiver],
            (0, 0),
            false,
        )?;
        let custom = self.out.new_label();
        let tag = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(present)], custom)?;
        let result = self.array_join(&[receiver], (0, 0))?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(custom)?;
        let method = self.get_member((receiver, key))?;
        let callable = self.conversion_test("op_is_callable", method)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], tag)?;
        let raw = self.emit_call_with_receiver(
            Callee::Register(method),
            &[],
            (0, 0),
            false,
            Some(receiver),
        )?;
        self.mov(result, raw)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(tag)?;
        let symbol = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::ToStringTag)),
            &[],
            (0, 0),
            false,
        )?;
        let name = self.get_member((receiver, symbol))?;
        let tag = self.slice_step(array_slice::Step::ArrayTag, &[name], (0, 0))?;
        let prefix = self.constant(RuntimeValue::text("[object "))?;
        let suffix = self.constant(RuntimeValue::text("]"))?;
        let text = self.binary(BinaryOp::Add, prefix, tag, 0)?;
        let text = self.binary(BinaryOp::Add, text, suffix, 0)?;
        self.mov(result, text)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
