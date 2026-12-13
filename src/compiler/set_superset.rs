// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Set operation order and diagnostics
// adapted from WebKit Source/JavaScriptCore/runtime/SetPrototype.cpp.
/*
 * Copyright (C) 2013-2019 Apple Inc. All rights reserved.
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
//! The set-like-key path of `Set.prototype.isSupersetOf`.
//!
//! Real Set/Map arguments keep the internal storage fast path. Any other
//! object follows GetSetRecord and uses the generic keys iterator, closing it
//! when a missing key ends the operation early.

use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    pub(super) fn set_is_superset_of(&mut self, call: (usize, usize)) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let fast = self.emit_call(
            Callee::Host(Host::SetSupersetReal),
            &[receiver, first],
            call,
            false,
        )?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        let result = self.local()?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(fast)], generic)?;
        self.mov(result, fast)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;

        self.emit_call(Callee::Host(Host::SetLikeObject), &[first], call, false)?;
        let size_key = self.constant(RuntimeValue::text("size"))?;
        let raw_size = self.get_member((first, size_key))?;
        let size_number = self.primitive(raw_size, call, Hint::Number)?;
        let other_size =
            self.emit_call(Callee::Host(Host::SetLikeSize), &[size_number], call, false)?;

        let has_key = self.constant(RuntimeValue::text("has"))?;
        let has = self.get_member((first, has_key))?;
        self.require_callable(
            has,
            "Set.prototype.isSupersetOf expects other.has to be callable",
        )?;
        let keys_key = self.constant(RuntimeValue::text("keys"))?;
        let keys = self.get_member((first, keys_key))?;
        self.require_callable(
            keys,
            "Set.prototype.isSupersetOf expects other.keys to be callable",
        )?;

        // Reading size, has and keys may have changed the receiver.
        let this_size = self.emit_call(
            Callee::Host(Host::SetInternalSize),
            &[receiver],
            call,
            false,
        )?;
        let iterate = self.out.new_label();
        let less = self.binary(BinaryOp::Lt, this_size, other_size, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(less)], iterate)?;
        let false_value = self.constant(Word::FALSE)?;
        self.mov(result, false_value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(iterate)?;

        let keys_result = self.iterator_call(first, keys, &[], call)?;
        let next = self.iterator_member(keys_result, "next")?;
        self.require_callable(
            next,
            "Set.prototype.isSupersetOf expects other.keys().next to be callable",
        )?;
        let iter = self.direct_iterator(keys_result, next)?;
        let step = self.out.new_label();
        let yes = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], yes)?;
        let has_value = self.emit_call(
            Callee::Host(Host::SetHasValue),
            &[receiver, iter.item],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(has_value)], step)?;

        // A missing key returns false after closing the iterator.
        self.close_iterator(iter.state, call)?;
        let false_value = self.constant(Word::FALSE)?;
        self.mov(result, false_value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(yes)?;
        let true_value = self.constant(Word::TRUE)?;
        self.mov(result, true_value)?;
        self.out.bind(done)?;
        Ok((result, 1))
    }

    fn require_callable(&mut self, value: i32, message: &str) -> Result<()> {
        let callable = self.emit_call(Callee::Host(Host::IsCallable), &[value], (0, 0), false)?;
        let ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
        self.throw_error("TypeError", message)?;
        self.out.bind(ok)?;
        Ok(())
    }
}
