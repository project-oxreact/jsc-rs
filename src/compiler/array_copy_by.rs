// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The order of the reads, the
// conversions and the checks of `Array.prototype.with` and `Array.prototype.toSpliced` is
// adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     arrayProtoFuncWith
//     arrayProtoFuncToSpliced
//
// That file is available under the GNU Lesser General Public License, version 2 or later.
// See COPYING.LIB in this repository.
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

//! `Array.prototype.with` and `Array.prototype.toSpliced` on any receiver. A plain array is
//! copied in one step by the host method; anything else, whose reads can run script, takes the
//! algorithm in the frame, each read observable.

use super::array_slice::Step;
use super::builtins::ArrayMethod;
use super::conversion::Hint;
use super::*;
use crate::interpreter::TypedStep;

impl Compiler<'_> {
    /// `with`, `toSpliced` or `flat` of a plain array run inline: the call whose property is the
    /// original function asks the host for the answer, which it gives only for an array that
    /// nothing can observe now that the arguments have run, and otherwise calls the function.
    pub(super) fn copy_fast_call(
        &mut self,
        method: ArrayMethod,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let (host, builtin) = match method {
            ArrayMethod::With => (Host::ArrayWithFast, interpreter::ArrayBuiltin::With),
            ArrayMethod::ToSpliced => (
                Host::ArrayToSplicedArgs,
                interpreter::ArrayBuiltin::ToSpliced,
            ),
            _ => (Host::ArrayFlatFast, interpreter::ArrayBuiltin::Flat),
        };
        let result = self.emit_call(Callee::Host(host), inputs, call, false)?;
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(result), Register(undefined)],
            done,
        )?;
        let slow = self.emit_call_with_receiver(
            Callee::Array(builtin),
            &inputs[1..],
            call,
            false,
            Some(inputs[0]),
        )?;
        self.mov(result, slow)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// The frame of `Array.prototype.with`, with `this` in its first register, then the index and
    /// the value. The length is read first, then the index is converted, and the range and the
    /// length of the copy are checked before anything is read from the receiver.
    pub(super) fn with_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let begin = self.out.position();
        // A plain array and a number index inside it have nothing to observe: one step.
        let undefined = self.constant(Word::UNDEFINED)?;
        let result = self.emit_call(
            Callee::Host(Host::ArrayWithFast),
            &[first - 1, first, first + 1],
            call,
            false,
        )?;
        let end = self.out.new_label();
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(result), Register(undefined)],
            end,
        )?;
        let name = self.constant(RuntimeValue::text("with"))?;
        let object = self.sort_step(TypedStep::ReverseReceiver, &[first - 1, name])?;
        let length = self.array_like_length(object, call)?;
        let index = self.primitive(first, call, Hint::Number)?;
        let actual = self.slice_step(Step::WithIndex, &[index, length], call)?;
        self.check_copy_length(length)?;
        let value = first + 1;
        let generic = self.out.new_label();
        let plain = self.sort_step(TypedStep::ArrayPlain, &[object, length])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let copy = self.emit_call(
            Callee::Host(Host::ArrayMethod(ArrayMethod::With)),
            &[object, actual, value],
            call,
            false,
        )?;
        self.mov(result, copy)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(generic)?;

        let zero = self.constant(Word::from_i32(0))?;
        let clone = self.sort_step(TypedStep::SortArray, &[object, length])?;
        let at = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        let replaced = self.out.new_label();
        let store = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, at, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let element = self.local()?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(at), Register(actual)],
            replaced,
        )?;
        let read = self.get_member((object, at))?;
        self.mov(element, read)?;
        self.out.branch(opcode("op_jmp"), &[], store)?;
        self.out.bind(replaced)?;
        self.mov(element, value)?;
        self.out.bind(store)?;
        self.sort_step(TypedStep::SortStore, &[clone, at, element])?;
        self.emit("op_inc", &[Register(at), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.mov(result, clone)?;
        self.out.bind(end)?;
        self.native_frames
            .push((begin..self.out.position(), "with"));
        Ok(result)
    }

    /// The frame of `Array.prototype.toSpliced`, with `this` in its first register. How many
    /// arguments were passed decides what the start and the count are, so the frame keeps them
    /// in a rest array. The conversions come first, in the order of the pinned engine: the
    /// length, the start, the count, then the length of the copy.
    pub(super) fn spliced_copy_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let begin = self.out.position();
        let rest = self.local()?;
        self.emit("op_create_rest", &[Register(rest), Unsigned(0)])?;
        // A plain array and number arguments have nothing to observe: one step.
        let undefined = self.constant(Word::UNDEFINED)?;
        let result = self.emit_call(
            Callee::Host(Host::ArrayToSplicedFast),
            &[receiver, rest],
            call,
            false,
        )?;
        let end = self.out.new_label();
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(result), Register(undefined)],
            end,
        )?;
        let name = self.constant(RuntimeValue::text("toSpliced"))?;
        let object = self.sort_step(TypedStep::ReverseReceiver, &[receiver, name])?;
        let length = self.array_like_length(object, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let two = self.constant(Word::from_i32(2))?;
        let passed = self.iterator_member(rest, "length")?;

        // Without a first argument the start is `undefined`, which is 0.
        let raw = self.snapshot(undefined)?;
        let no_start = self.out.new_label();
        let any = self.binary(BinaryOp::Gt, passed, zero, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(any)], no_start)?;
        let given = self.get_member((rest, zero))?;
        self.mov(raw, given)?;
        self.out.bind(no_start)?;
        let value = self.primitive(raw, call, Hint::Number)?;
        let start = self.slice_step(Step::Start, &[value, length], call)?;
        let remaining = self.binary(BinaryOp::Sub, length, start, call.0)?;

        // No arguments remove nothing, a start alone removes the rest, and a count is
        // converted only when it was passed.
        let count = self.snapshot(zero)?;
        let counted = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(any)], counted)?;
        self.mov(count, remaining)?;
        let many = self.binary(BinaryOp::Gt, passed, one, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(many)], counted)?;
        let given = self.get_member((rest, one))?;
        let value = self.primitive(given, call, Hint::Number)?;
        let converted = self.slice_step(Step::DeleteCount, &[value, remaining], call)?;
        self.mov(count, converted)?;
        self.out.bind(counted)?;

        let insert = self.snapshot(zero)?;
        let no_items = self.out.new_label();
        let items = self.binary(BinaryOp::Gt, passed, two, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(items)], no_items)?;
        let surplus = self.binary(BinaryOp::Sub, passed, two, call.0)?;
        self.mov(insert, surplus)?;
        self.out.bind(no_items)?;
        let delta = self.binary(BinaryOp::Sub, insert, count, call.0)?;
        let new_len = self.binary(BinaryOp::Add, length, delta, call.0)?;
        let max = self.constant(Word::from_number_purified(9007199254740991.0))?;
        let too_long = self.binary(BinaryOp::Gt, new_len, max, call.0)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_long)], valid)?;
        self.throw_error("TypeError", "Array length exceeds 2**53 - 1")?;
        self.out.bind(valid)?;
        self.check_copy_length(new_len)?;

        let generic = self.out.new_label();
        let plain = self.sort_step(TypedStep::ArrayPlain, &[object, length])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let copy = self.emit_call(
            Callee::Host(Host::ArrayToSplicedPlan),
            &[object, start, count, rest],
            call,
            false,
        )?;
        self.mov(result, copy)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(generic)?;

        let clone = self.sort_step(TypedStep::SortArray, &[object, new_len])?;
        let at = self.snapshot(zero)?;
        let head = self.out.new_label();
        let head_done = self.out.new_label();
        self.out.bind(head)?;
        let more = self.binary(BinaryOp::Lt, at, start, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], head_done)?;
        let read = self.get_member((object, at))?;
        self.sort_step(TypedStep::SortStore, &[clone, at, read])?;
        self.emit("op_inc", &[Register(at), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], head)?;
        self.out.bind(head_done)?;

        let item = self.snapshot(two)?;
        let items_next = self.out.new_label();
        let items_done = self.out.new_label();
        self.out.bind(items_next)?;
        let more = self.binary(BinaryOp::Lt, item, passed, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], items_done)?;
        let given = self.get_member((rest, item))?;
        self.sort_step(TypedStep::SortStore, &[clone, at, given])?;
        self.emit("op_inc", &[Register(at), Unsigned(0)])?;
        self.emit("op_inc", &[Register(item), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], items_next)?;
        self.out.bind(items_done)?;

        let from = self.binary(BinaryOp::Add, start, count, call.0)?;
        let from = self.snapshot(from)?;
        let tail = self.out.new_label();
        let tail_done = self.out.new_label();
        self.out.bind(tail)?;
        let more = self.binary(BinaryOp::Lt, at, new_len, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], tail_done)?;
        let read = self.get_member((object, from))?;
        self.sort_step(TypedStep::SortStore, &[clone, at, read])?;
        self.emit("op_inc", &[Register(at), Unsigned(0)])?;
        self.emit("op_inc", &[Register(from), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], tail)?;
        self.out.bind(tail_done)?;
        self.mov(result, clone)?;
        self.out.bind(end)?;
        self.native_frames
            .push((begin..self.out.position(), "toSpliced"));
        Ok(result)
    }
}
