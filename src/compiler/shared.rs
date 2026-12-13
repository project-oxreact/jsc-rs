// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust under BSD-3-Clause. Adapted from JavaScriptCore/runtime/JSArrayBufferConstructor.cpp.
/*
 * Copyright (C) 2013, 2016 Apple Inc. All rights reserved.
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

use super::*;
use conversion::Hint;
use interpreter::{BufferMethod, BufferOp, TypedOp};

impl Compiler<'_> {
    fn buffer_step(&mut self, op: BufferOp, args: &[i32]) -> Result<i32> {
        self.typed_step(TypedOp::BufferOp(op), args)
    }

    pub(super) fn buffer_frame(
        &mut self,
        method: BufferMethod,
        first: i32,
    ) -> Result<(i32, usize)> {
        use BufferMethod::*;
        let receiver = first - 1;
        let result = match method {
            Construct { shared } => {
                // Convert and check each length before the next observable read.
                let input = self.primitive(first, (0, 0), Hint::Number)?;
                let length = self.buffer_step(BufferOp::Length, &[input])?;
                let undefined = self.constant(Word::UNDEFINED)?;
                let max = self.snapshot(undefined)?;
                let done = self.out.new_label();
                let options = first + 1;
                let object = self.conversion_test("op_is_object", options)?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(object)], done)?;
                let value = self.iterator_member(options, "maxByteLength")?;
                self.out.branch(
                    opcode("op_jstricteq"),
                    &[Register(value), Register(undefined)],
                    done,
                )?;
                let value = self.primitive(value, (0, 0), Hint::Number)?;
                let checked = self.buffer_step(BufferOp::Maximum, &[length, value])?;
                self.mov(max, checked)?;
                self.out.bind(done)?;
                let proto = self.iterator_member(receiver, "prototype")?;
                let object =
                    self.buffer_step(BufferOp::Construct(shared), &[length, max, receiver, proto])?;
                return Ok((object, 2));
            }
            ByteLength { .. } | MaxByteLength { .. } | Growable | Resizable | Detached => {
                self.buffer_step(BufferOp::Get(method), &[receiver])?
            }
            Grow => {
                self.buffer_step(BufferOp::CheckGrow, &[receiver])?;
                let n = self.primitive(first, (0, 0), Hint::Number)?;
                self.buffer_step(BufferOp::Grow, &[receiver, n])?
            }
            Resize | Transfer { .. } => {
                self.buffer_step(BufferOp::CheckOrdinary(method), &[receiver])?;
                let n = self.primitive(first, (0, 0), Hint::Number)?;
                let op = match method {
                    Transfer { fixed } => Host::BufferTransfer { fixed },
                    _ => Host::BufferResize,
                };
                // The absence of an argument and an object converting to
                // undefined have different transfer lengths.
                if matches!(method, Transfer { .. }) {
                    let undefined = self.constant(Word::UNDEFINED)?;
                    let ready = self.out.new_label();
                    self.out.branch(
                        opcode("op_jstricteq"),
                        &[Register(first), Register(undefined)],
                        ready,
                    )?;
                    let number =
                        self.emit_call(Callee::Host(Host::ToNumber), &[n], (0, 0), false)?;
                    self.mov(n, number)?;
                    self.out.bind(ready)?;
                }
                let output = self.emit_call(Callee::Host(op), &[receiver, n], (0, 0), false)?;
                return Ok((output, 1));
            }
            Slice { shared } => self.buffer_slice(receiver, first, shared)?,
        };
        Ok((result, method.length() as usize))
    }

    fn buffer_slice(&mut self, receiver: i32, first: i32, shared: bool) -> Result<i32> {
        use array_slice::Step;
        // Snapshot the extent before either coercion, but read the bytes
        // only after all species hooks have finished.
        let length = self.buffer_step(BufferOp::SliceLength(shared), &[receiver])?;
        let start = self.primitive(first, (0, 0), Hint::Number)?;
        let start = self.slice_step(Step::Start, &[start, length], (0, 0))?;
        let end = self.primitive(first + 1, (0, 0), Hint::Number)?;
        let end = self.slice_step(Step::End, &[end, length, first + 1], (0, 0))?;
        let count = self.slice_step(Step::Count, &[start, end], (0, 0))?;
        let target = self.buffer_step(BufferOp::DefaultConstructor(shared), &[])?;
        let ctor = self.iterator_member(receiver, "constructor")?;
        let done = self.out.new_label();
        let lookup = self.out.new_label();
        let undefined = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(ctor), Register(undefined)],
            done,
        )?;
        let object = self.conversion_test("op_is_object", ctor)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], lookup)?;
        self.throw_error("TypeError", "constructor property should not be null")?;
        self.out.bind(lookup)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Species)),
            &[],
            (0, 0),
            false,
        )?;
        let species = self.get_member((ctor, key))?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(species)], done)?;
        self.buffer_step(BufferOp::CheckSpecies, &[species])?;
        self.mov(target, species)?;
        self.out.bind(done)?;
        let output = self.emit_call_with_receiver(
            Callee::Register(target),
            &[count],
            (0, 0),
            true,
            Some(target),
        )?;
        self.buffer_step(BufferOp::Copy(shared), &[receiver, output, start, count])
    }
}
