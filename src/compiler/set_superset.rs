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
//! The set-like-key paths of `Set.prototype.isSubsetOf`,
//! `isSupersetOf` and `isDisjointFrom`.
//!
//! Real Set/Map arguments keep the internal storage fast path. Any other
//! object follows GetSetRecord. Subset walks the receiver's protected live
//! internal iterator, disjoint chooses the smaller side and closes `keys` when
//! a shared key ends the operation early.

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

        let (other_size, _has, keys) = self.set_like_record(call, "Set.prototype.isSupersetOf")?;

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

    pub(super) fn set_is_disjoint_from(&mut self, call: (usize, usize)) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let fast = self.emit_call(
            Callee::Host(Host::SetDisjointReal),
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

        let (other_size, has, keys) = self.set_like_record(call, "Set.prototype.isDisjointFrom")?;
        // Reading size, has and keys may have changed the receiver.
        let this_size = self.emit_call(
            Callee::Host(Host::SetInternalSize),
            &[receiver],
            call,
            false,
        )?;
        let other_path = self.out.new_label();
        let true_done = self.out.new_label();
        let own_false = self.out.new_label();
        let keys_false = self.out.new_label();
        let larger = self.binary(BinaryOp::Gt, this_size, other_size, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(larger)], other_path)?;

        // thisSize <= otherSize: walk this Set's live storage and call other.has.
        let own_iterator = self.emit_call(
            Callee::Host(Host::SetInternalKeysIterator),
            &[receiver],
            call,
            false,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let own_loop = self.out.new_label();
        self.out.bind(own_loop)?;
        let step = self.emit_call(
            Callee::Host(Host::SetInternalIteratorNext),
            &[own_iterator],
            call,
            false,
        )?;
        let step_done = self.get_member((step, zero))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(step_done)], true_done)?;
        let item = self.get_member((step, one))?;
        let other_has =
            self.emit_call_with_receiver(Callee::Register(has), &[item], call, false, Some(first))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(other_has)], own_false)?;
        self.out.branch(opcode("op_jmp"), &[], own_loop)?;

        // thisSize > otherSize: walk other.keys and check this Set's storage.
        self.out.bind(other_path)?;
        let keys_result = self.iterator_call(first, keys, &[], call)?;
        let next = self.iterator_member(keys_result, "next")?;
        self.require_callable(
            next,
            "Set.prototype.isDisjointFrom expects other.keys().next to be callable",
        )?;
        let iter = self.direct_iterator(keys_result, next)?;
        let keys_loop = self.out.new_label();
        self.out.bind(keys_loop)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], true_done)?;
        let has_value = self.emit_call(
            Callee::Host(Host::SetHasValue),
            &[receiver, iter.item],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(has_value)], keys_false)?;
        self.out.branch(opcode("op_jmp"), &[], keys_loop)?;

        self.out.bind(own_false)?;
        let false_value = self.constant(Word::FALSE)?;
        self.mov(result, false_value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(keys_false)?;
        // A shared key from keys() closes the iterator before returning false.
        self.close_iterator(iter.state, call)?;
        let false_value = self.constant(Word::FALSE)?;
        self.mov(result, false_value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(true_done)?;
        let true_value = self.constant(Word::TRUE)?;
        self.mov(result, true_value)?;
        self.out.bind(done)?;
        Ok((result, 1))
    }

    pub(super) fn set_symmetric_difference(
        &mut self,
        call: (usize, usize),
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let fast = self.emit_call(
            Callee::Host(Host::SetSymmetricDifferenceReal),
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

        let (_other_size, _has, keys) =
            self.set_like_record(call, "Set.prototype.symmetricDifference")?;
        let keys_result =
            self.emit_call_with_receiver(Callee::Register(keys), &[], call, false, Some(first))?;
        let next = self.iterator_member(keys_result, "next")?;
        self.require_callable(
            next,
            "Set.prototype.symmetricDifference expects other.keys().next to be callable",
        )?;
        // Snapshot after keys().next is read, before the keys are drained.
        let result_set = self.emit_call(
            Callee::Host(Host::SetCloneReceiver),
            &[receiver],
            call,
            false,
        )?;
        self.mov(result, result_set)?;
        let iter = self.direct_iterator(keys_result, next)?;
        let keys_loop = self.out.new_label();
        self.out.bind(keys_loop)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
        // Membership is read from the live receiver, not the result snapshot.
        let has_value = self.emit_call(
            Callee::Host(Host::SetHasValue),
            &[receiver, iter.item],
            call,
            false,
        )?;
        let remove = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(has_value)], remove)?;
        self.emit_call(
            Callee::Host(Host::SetAddValue),
            &[result_set, iter.item],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], keys_loop)?;
        self.out.bind(remove)?;
        self.emit_call(
            Callee::Host(Host::SetRemoveValue),
            &[result_set, iter.item],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], keys_loop)?;

        self.out.bind(done)?;
        Ok((result, 1))
    }

    pub(super) fn set_difference(&mut self, call: (usize, usize)) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let fast = self.emit_call(
            Callee::Host(Host::SetDifferenceReal),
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

        let (other_size, has, keys) = self.set_like_record(call, "Set.prototype.difference")?;
        // Snapshot the receiver before the branch and any further argument effects.
        let result_set = self.emit_call(
            Callee::Host(Host::SetCloneReceiver),
            &[receiver],
            call,
            false,
        )?;
        self.mov(result, result_set)?;
        let result_size = self.emit_call(
            Callee::Host(Host::SetInternalSize),
            &[result_set],
            call,
            false,
        )?;
        let keys_path = self.out.new_label();
        let larger = self.binary(BinaryOp::Gt, result_size, other_size, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(larger)], keys_path)?;

        // resultSize <= otherSize: walk the cloned result and remove has hits.
        let iterator = self.emit_call(
            Callee::Host(Host::SetInternalKeysIterator),
            &[result_set],
            call,
            false,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let own_loop = self.out.new_label();
        self.out.bind(own_loop)?;
        let step = self.emit_call(
            Callee::Host(Host::SetInternalIteratorNext),
            &[iterator],
            call,
            false,
        )?;
        let step_done = self.get_member((step, zero))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(step_done)], done)?;
        let item = self.get_member((step, one))?;
        let other_has =
            self.emit_call_with_receiver(Callee::Register(has), &[item], call, false, Some(first))?;
        let keep = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(other_has)], keep)?;
        self.emit_call(
            Callee::Host(Host::SetRemoveValue),
            &[result_set, item],
            call,
            false,
        )?;
        self.out.bind(keep)?;
        self.out.branch(opcode("op_jmp"), &[], own_loop)?;

        // resultSize > otherSize: drain other.keys and remove present members.
        self.out.bind(keys_path)?;
        let keys_result =
            self.emit_call_with_receiver(Callee::Register(keys), &[], call, false, Some(first))?;
        let next = self.iterator_member(keys_result, "next")?;
        self.require_callable(
            next,
            "Set.prototype.difference expects other.keys().next to be callable",
        )?;
        let iter = self.direct_iterator(keys_result, next)?;
        let keys_loop = self.out.new_label();
        self.out.bind(keys_loop)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
        let has_value = self.emit_call(
            Callee::Host(Host::SetHasValue),
            &[result_set, iter.item],
            call,
            false,
        )?;
        let skip = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(has_value)], skip)?;
        let guard = self.protect_iterator(None)?;
        self.emit_call(
            Callee::Host(Host::SetRemoveValue),
            &[result_set, iter.item],
            call,
            false,
        )?;
        self.finish_iterator(guard, &iter, keys_loop)?;
        self.out.bind(skip)?;
        self.out.branch(opcode("op_jmp"), &[], keys_loop)?;

        self.out.bind(done)?;
        Ok((result, 1))
    }

    pub(super) fn set_intersection(&mut self, call: (usize, usize)) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let fast = self.emit_call(
            Callee::Host(Host::SetIntersectionReal),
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

        let (other_size, has, keys) = self.set_like_record(call, "Set.prototype.intersection")?;
        // The result exists before the size branch and the keys call.
        let result_set = self.emit_call(Callee::Host(Host::SetNewResult), &[], call, false)?;
        self.mov(result, result_set)?;
        let this_size = self.emit_call(
            Callee::Host(Host::SetInternalSize),
            &[receiver],
            call,
            false,
        )?;
        let keys_path = self.out.new_label();
        let larger = self.binary(BinaryOp::Gt, this_size, other_size, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(larger)], keys_path)?;

        // thisSize <= otherSize: walk this Set live and keep values other has.
        let iterator = self.emit_call(
            Callee::Host(Host::SetInternalKeysIterator),
            &[receiver],
            call,
            false,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let own_loop = self.out.new_label();
        self.out.bind(own_loop)?;
        let step = self.emit_call(
            Callee::Host(Host::SetInternalIteratorNext),
            &[iterator],
            call,
            false,
        )?;
        let step_done = self.get_member((step, zero))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(step_done)], done)?;
        let item = self.get_member((step, one))?;
        let other_has =
            self.emit_call_with_receiver(Callee::Register(has), &[item], call, false, Some(first))?;
        let keep = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(other_has)], keep)?;
        self.out.branch(opcode("op_jmp"), &[], own_loop)?;
        self.out.bind(keep)?;
        self.emit_call(
            Callee::Host(Host::SetAddValue),
            &[result_set, item],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], own_loop)?;

        // thisSize > otherSize: drain other.keys, keeping internal members.
        self.out.bind(keys_path)?;
        let keys_result =
            self.emit_call_with_receiver(Callee::Register(keys), &[], call, false, Some(first))?;
        let object = self.conversion_test("op_is_object", keys_result)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error("TypeError", "Type error")?;
        self.out.bind(valid)?;
        let next = self.iterator_member(keys_result, "next")?;
        self.require_callable(next, "Type error")?;
        let iter = self.direct_iterator(keys_result, next)?;
        let keys_loop = self.out.new_label();
        self.out.bind(keys_loop)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
        let has_value = self.emit_call(
            Callee::Host(Host::SetHasValue),
            &[receiver, iter.item],
            call,
            false,
        )?;
        let skip = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(has_value)], skip)?;
        let guard = self.protect_iterator(None)?;
        self.emit_call(
            Callee::Host(Host::SetAddValue),
            &[result_set, iter.item],
            call,
            false,
        )?;
        self.finish_iterator(guard, &iter, keys_loop)?;
        self.out.bind(skip)?;
        self.out.branch(opcode("op_jmp"), &[], keys_loop)?;

        self.out.bind(done)?;
        Ok((result, 1))
    }

    pub(super) fn set_union(&mut self, call: (usize, usize)) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let fast = self.emit_call(
            Callee::Host(Host::SetUnionReal),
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

        let (_other_size, _has, keys) = self.set_like_record(call, "Set.prototype.union")?;
        let keys_result =
            self.emit_call_with_receiver(Callee::Register(keys), &[], call, false, Some(first))?;
        let object = self.conversion_test("op_is_object", keys_result)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error("TypeError", "Type error")?;
        self.out.bind(valid)?;
        let next = self.iterator_member(keys_result, "next")?;
        self.require_callable(next, "Type error")?;
        let iter = self.direct_iterator(keys_result, next)?;
        // Copy the receiver after keys().next is read but before iteration.
        let result_set = self.emit_call(
            Callee::Host(Host::SetCloneReceiver),
            &[receiver],
            call,
            false,
        )?;
        self.mov(result, result_set)?;
        let step = self.out.new_label();
        self.out.bind(step)?;
        self.iterator_next(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
        let guard = self.protect_iterator(None)?;
        self.emit_call(
            Callee::Host(Host::SetAddValue),
            &[result_set, iter.item],
            call,
            false,
        )?;
        self.finish_iterator(guard, &iter, step)?;
        self.out.bind(done)?;
        Ok((result, 1))
    }

    pub(super) fn set_is_subset_of(&mut self, call: (usize, usize)) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let fast = self.emit_call(
            Callee::Host(Host::SetSubsetReal),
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

        let (other_size, has, _keys) = self.set_like_record(call, "Set.prototype.isSubsetOf")?;
        // Reading size, has and keys may have changed the receiver.
        let this_size = self.emit_call(
            Callee::Host(Host::SetInternalSize),
            &[receiver],
            call,
            false,
        )?;
        let false_done = self.out.new_label();
        let true_done = self.out.new_label();
        let larger = self.binary(BinaryOp::Gt, this_size, other_size, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(larger)], false_done)?;

        let iterator = self.emit_call(
            Callee::Host(Host::SetInternalKeysIterator),
            &[receiver],
            call,
            false,
        )?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let step_loop = self.out.new_label();
        self.out.bind(step_loop)?;
        let step = self.emit_call(
            Callee::Host(Host::SetInternalIteratorNext),
            &[iterator],
            call,
            false,
        )?;
        let done_value = self.get_member((step, zero))?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(done_value)], true_done)?;
        let item = self.get_member((step, one))?;
        let other_has =
            self.emit_call_with_receiver(Callee::Register(has), &[item], call, false, Some(first))?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(other_has)], false_done)?;
        self.out.branch(opcode("op_jmp"), &[], step_loop)?;

        self.out.bind(false_done)?;
        let false_value = self.constant(Word::FALSE)?;
        self.mov(result, false_value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(true_done)?;
        let true_value = self.constant(Word::TRUE)?;
        self.mov(result, true_value)?;
        self.out.bind(done)?;
        Ok((result, 1))
    }

    /// GetSetRecord as shared by the Set predicates: the argument object, its
    /// converted size, and its callable has and keys methods.
    fn set_like_record(&mut self, call: (usize, usize), method: &str) -> Result<(i32, i32, i32)> {
        let first = FIRST_ARGUMENT as i32;
        self.emit_call(Callee::Host(Host::SetLikeObject), &[first], call, false)?;
        let size_key = self.constant(RuntimeValue::text("size"))?;
        let raw_size = self.get_member((first, size_key))?;
        let size_number = self.primitive(raw_size, call, Hint::Number)?;
        let other_size =
            self.emit_call(Callee::Host(Host::SetLikeSize), &[size_number], call, false)?;
        let has_key = self.constant(RuntimeValue::text("has"))?;
        let has = self.get_member((first, has_key))?;
        self.require_callable(has, &format!("{method} expects other.has to be callable"))?;
        let keys_key = self.constant(RuntimeValue::text("keys"))?;
        let keys = self.get_member((first, keys_key))?;
        self.require_callable(keys, &format!("{method} expects other.keys to be callable"))?;
        Ok((other_size, has, keys))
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
