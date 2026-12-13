// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The order of the reads, the
// conversions and the checks of `Array.prototype.flat` and the recursive `flatIntoArray` is
// adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     flatIntoArray
//     arrayProtoFuncFlat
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
//
// The order of `Array.prototype.flatMap` is adapted from the same revision:
//
//   Source/JavaScriptCore/builtins/ArrayPrototype.js
//     flatMap
//     flatIntoArrayWithCallback
//
// That file is available under the BSD 2-Clause license; its header follows.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/builtins/ArrayPrototype.js
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2014-2017 Apple Inc. All rights reserved.
 * Copyright (C) 2015 Yusuke Suzuki <utatane.tea@gmail.com>.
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

//! `Array.prototype.flat` and `Array.prototype.flatMap` on any receiver, and the recursive
//! helper they share. A plain array and a depth that is a number or left out are flattened in
//! one step by the host; anything else, whose reads can run script, takes the algorithm in the
//! frames, each read observable. The helper is a function of the realm of its own, so a nesting
//! that is too deep ends in the stack limit of the engine, as the pinned engine's does.

use super::array_iteration::Iteration;
use super::array_slice::Step;
use super::conversion::Hint;
use super::*;
use crate::interpreter::TypedStep;

/// `Number.MAX_SAFE_INTEGER`: an element cannot be stored at an index from here on.
const MAX_SAFE_INDEX: f64 = 9_007_199_254_740_991.0;

impl Compiler<'_> {
    /// The frame of `Array.prototype.flat`, with `this` in its first register and then the
    /// depth. The length is read first, the depth is converted next (`undefined` is the default
    /// of one), and the result is made by `ArraySpeciesCreate` before anything is read.
    pub(super) fn flat_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let begin = self.out.position();
        // A plain array and a number depth have nothing to observe: one step.
        let undefined = self.constant(Word::UNDEFINED)?;
        let result = self.emit_call(
            Callee::Host(Host::ArrayFlatFast),
            &[first - 1, first],
            call,
            false,
        )?;
        let end = self.out.new_label();
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(result), Register(undefined)],
            end,
        )?;
        let name = self.constant(RuntimeValue::text("flat"))?;
        let object = self.sort_step(TypedStep::ReverseReceiver, &[first - 1, name])?;
        let length = self.array_like_length(object, call)?;
        let one = self.constant(Word::from_i32(1))?;
        let depth = self.snapshot(one)?;
        let defaulted = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(first), Register(undefined)],
            defaulted,
        )?;
        let value = self.primitive(first, call, Hint::Number)?;
        let converted = self.slice_step(Step::Depth, &[value], call)?;
        self.mov(depth, converted)?;
        self.out.bind(defaulted)?;
        let zero = self.constant(Word::from_i32(0))?;
        let target = self.local()?;
        self.array_species_create(object, zero, target, call)?;
        self.emit_call(
            Callee::Array(interpreter::ArrayBuiltin::FlatInto),
            &[target, object, length, zero, depth],
            call,
            false,
        )?;
        self.mov(result, target)?;
        self.out.bind(end)?;
        self.native_frames
            .push((begin..self.out.position(), "flat"));
        Ok(result)
    }

    /// The frame of `Array.prototype.flatMap`, with `this` in its first register, then the
    /// callback and `thisArg`. The receiver, its length and the callback are checked in the
    /// order of the pinned engine, the result is made by `ArraySpeciesCreate`, and then every
    /// present index is read and passed to the callback; an array it returns is flattened one
    /// level into the result.
    pub(super) fn flat_map_frame(&mut self) -> Result<i32> {
        let first = FIRST_ARGUMENT as i32;
        let begin = self.out.position();
        let target = self.flat_map_body(&[first - 1, first, first + 1], (0, 0), begin)?;
        Ok(target)
    }

    /// `flatMap` run in the frame of its caller, for a plain array whose function is the
    /// original one. The host asks once the arguments have run whether the array is still a
    /// plain one and the callback can be called, and gives its length; if not, the function is
    /// called as any other and finds out what is wrong.
    pub(super) fn flat_map_inline(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let callback = inputs.get(1).copied().unwrap_or(undefined);
        let this_arg = inputs.get(2).copied().unwrap_or(undefined);
        let result = self.local()?;
        let length = self.emit_call(
            Callee::Host(Host::ArrayFlatMapPlain),
            &[inputs[0], callback],
            call,
            false,
        )?;
        let general = self.out.new_label();
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(length), Register(undefined)],
            general,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let target = self.local()?;
        self.emit(
            "op_new_array_with_size",
            &[Register(target), Register(zero)],
        )?;
        self.flat_map_loop(inputs[0], length, callback, this_arg, target, call)?;
        self.mov(result, target)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(general)?;
        let slow = self.emit_call_with_receiver(
            Callee::Array(interpreter::ArrayBuiltin::FlatMap),
            &inputs[1..],
            call,
            false,
            Some(inputs[0]),
        )?;
        self.mov(result, slow)?;
        self.out.bind(done)?;
        Ok(result)
    }

    /// The algorithm of `flatMap` over `inputs = [receiver, callback, thisArg]`: the checks, the
    /// result of `ArraySpeciesCreate`, and the loop. The pinned engine ends in a tail call, so
    /// only what comes before the loop shows `flatMap` in a stack.
    fn flat_map_body(&mut self, inputs: &[i32], call: (usize, usize), begin: usize) -> Result<i32> {
        let (callback, this_arg) = (inputs[1], inputs[2]);
        let (receiver, length) =
            self.prepare_callback(Iteration::FlatMap, inputs[0], callback, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let target = self.local()?;
        self.array_species_create(receiver, zero, target, call)?;
        self.native_frames
            .push((begin..self.out.position(), "flatMap"));
        self.flat_map_loop(receiver, length, callback, this_arg, target, call)?;
        Ok(target)
    }

    /// The loop of `flatMap` over the first `length` indices of `receiver`, into `target`.
    fn flat_map_loop(
        &mut self,
        receiver: i32,
        length: i32,
        callback: i32,
        this_arg: i32,
        target: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let zero = self.constant(Word::from_i32(0))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let index = self.snapshot(zero)?;
        let target_index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(index), Register(length)],
            done,
        )?;
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(receiver), Register(index)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], next)?;
        let element = self.get_member((receiver, index))?;
        let args = [element, index, receiver];
        let value = self.emit_call_with_receiver(
            Callee::Register(callback),
            &args,
            call,
            false,
            Some(this_arg),
        )?;
        // A plain result and a plain value are stored by one step; a proxy, an array that
        // is not plain and everything else the host cannot do goes the general way, out of line.
        let appended = self.emit_call(
            Callee::Host(Host::ArrayFlatAppend),
            &[target, value, target_index],
            call,
            false,
        )?;
        let store = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(appended), Register(undefined)],
            store,
        )?;
        self.mov(target_index, appended)?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(store)?;
        let array = self.emit_call(Callee::Host(Host::IsArray), &[value], call, false)?;
        let single = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(array)], single)?;
        let inner = self.array_like_length(value, call)?;
        let end = self.emit_call(
            Callee::Array(interpreter::ArrayBuiltin::FlatInto),
            &[target, value, inner, target_index, zero],
            call,
            false,
        )?;
        self.mov(target_index, end)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(single)?;
        self.flat_store(target, target_index, value)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(done)?;
        Ok(())
    }

    /// The helper `flatIntoArray(target, source, sourceLength, targetIndex, depth)`, which
    /// returns the index after the last element it stored. It reads each index that is present,
    /// calls itself for an array while the depth is above zero, and defines everything else.
    pub(super) fn flat_into_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let (source, length, depth) = (first + 1, first + 2, first + 4);
        // A proxy trap that answers a write resumes into the base register: keep it a local.
        let target = self.snapshot(first)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let target_index = self.snapshot(first + 3)?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        let store = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jnless"),
            &[Register(index), Register(length)],
            done,
        )?;
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(source), Register(index)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], next)?;
        let element = self.get_member((source, index))?;
        let deeper = self.binary(BinaryOp::Gt, depth, zero, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(deeper)], store)?;
        let array = self.emit_call(Callee::Host(Host::IsArray), &[element], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(array)], store)?;
        let inner = self.array_like_length(element, call)?;
        let shallower = self.binary(BinaryOp::Sub, depth, one, call.0)?;
        let end = self.emit_call(
            Callee::Array(interpreter::ArrayBuiltin::FlatInto),
            &[target, element, inner, target_index, shallower],
            call,
            false,
        )?;
        self.mov(target_index, end)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(store)?;
        self.flat_store(target, target_index, element)?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        // The pinned engine's `flatIntoArray` is C++ and has no frame of its own.
        Ok(target_index)
    }

    /// Define `value` at `target_index` of the result and step the index, or throw the
    /// `TypeError` of an index that is no longer a safe integer.
    fn flat_store(&mut self, target: i32, target_index: i32, value: i32) -> Result<()> {
        let call = (0, 0);
        let max = self.constant(Word::from_number_purified(MAX_SAFE_INDEX))?;
        let full = self.binary(BinaryOp::Ge, target_index, max, call.0)?;
        let room = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(full)], room)?;
        self.throw_error("TypeError", "flatten array exceeds 2**53 - 1")?;
        self.out.bind(room)?;
        self.set_member((target, target_index), value, true)?;
        self.emit("op_inc", &[Register(target_index), Unsigned(0)])
    }
}
