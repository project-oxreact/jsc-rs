// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. The order of reads, writes and deletes
// follows WebKit Source/JavaScriptCore/runtime/ArrayPrototype.cpp at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (sortCompact, sortCommit,
// arrayProtoFuncToSorted) and JSObject.cpp (getIfPropertyExists,
// UnableToDeletePropertyError). See ../interpreter/object/array.rs,
// WEBKIT-LICENSES and the repository's COPYING.LIB for upstream terms.

//! The property access of `sort` and `toSorted` on an object that runs script when it is
//! read or written: an array with accessor elements, own or inherited, a proxy, or an object
//! that is not an array. The host cannot call script, so bytecode does the access, in the
//! frames `SortRead`, `SortWrite` and `SortClone`, and the host keeps what was read and puts
//! it in order (`Compiler::typed_sort` runs the loop between the two).
//!
//! * `SortRead` is `toLength(this.length)`, then, for each index below it, `HasProperty` and
//!   `Get`, as `getIfPropertyExists` does, giving each value to the sort. A length below two
//!   reads nothing.
//! * `SortWrite` is `sortCommit`: `Set` with `Throw` for the sorted values and then for the
//!   `undefined` ones, then `DeleteProperty` for every other index below the length, a
//!   `TypeError` when one is refused.
//! * `SortClone` is the start of `toSorted`: the length, a `RangeError` above 2 ** 32 - 1, and
//!   a `Get` for each index, defined in a new array that the ordinary sort then orders.

use super::builtins::ArrayMethod;
use super::*;
use crate::interpreter::TypedStep;

impl Compiler<'_> {
    /// The frame of `Array.prototype.sort` and `toSorted`, with `this` and the comparator in
    /// its first two registers. The comparator is checked before the receiver is looked at,
    /// as the pinned engine does, then the receiver becomes an object and the sort is the one
    /// that `typed_sort` lowers, so a receiver whose elements run script is read and written
    /// by the loops below.
    pub(super) fn sort_frame(&mut self, method: ArrayMethod) -> Result<i32> {
        let first = FIRST_ARGUMENT as i32;
        let copies = self.constant(Word::from_bool(matches!(method, ArrayMethod::ToSorted)))?;
        self.sort_step(TypedStep::SortCheck, &[first, copies])?;
        let object = self.sort_step(TypedStep::SortReceiver, &[first - 1, copies])?;
        self.typed_sort(
            method,
            &[object, first],
            (0, 0),
            crate::interpreter::SortMode::Array,
        )
    }

    pub(super) fn sort_step(&mut self, step: TypedStep, inputs: &[i32]) -> Result<i32> {
        self.emit_call(
            Callee::Host(Host::TypedIteration(step)),
            inputs,
            (0, 0),
            false,
        )
    }

    /// The frame that reads the elements of `receiver` for `sort`. Answers the sort, or
    /// `undefined` when the length is below two.
    pub(super) fn sort_read(&mut self, receiver: i32, comparator: i32) -> Result<i32> {
        let call = (0, 0);
        let undefined = self.constant(Word::UNDEFINED)?;
        let zero = self.constant(Word::from_i32(0))?;
        let two = self.constant(Word::from_i32(2))?;
        let result = self.snapshot(undefined)?;
        let length = self.array_like_length(receiver, call)?;
        let end = self.out.new_label();
        let short = self.binary(BinaryOp::Lt, length, two, call.0)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(short)], end)?;
        let sort = self.sort_step(TypedStep::SortOpen, &[receiver, comparator, length])?;
        self.mov(result, sort)?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(receiver), Register(index)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], next)?;
        let value = self.get_member((receiver, index))?;
        self.sort_step(TypedStep::SortPush, &[sort, value])?;
        self.out.bind(next)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.sort_step(TypedStep::SortReady, &[sort])?;
        self.out.bind(end)?;
        Ok(result)
    }

    /// The frame that writes the sorted elements of `sort` back into `receiver`.
    pub(super) fn sort_write(&mut self, receiver: i32, sort: i32) -> Result<i32> {
        let call = (0, 0);
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let written = self.sort_step(TypedStep::SortCount, &[sort, zero])?;
        let length = self.sort_step(TypedStep::SortCount, &[sort, one])?;
        let index = self.snapshot(zero)?;
        let put = self.out.new_label();
        let remove = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(put)?;
        let more = self.binary(BinaryOp::Lt, index, written, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], remove)?;
        let value = self.sort_step(TypedStep::SortOutput, &[sort, index])?;
        self.set_array_property(receiver, index, value)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], put)?;
        self.out.bind(remove)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        self.delete_or_throw(receiver, index)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], remove)?;
        self.out.bind(done)?;
        Ok(receiver)
    }

    /// `DeleteProperty` of `index`, and the `TypeError` of the pinned engine when it is refused.
    pub(super) fn delete_or_throw(&mut self, receiver: i32, index: i32) -> Result<()> {
        let deleted = self.local()?;
        // Not throwing: the message is the one the pinned engine gives.
        self.emit(
            "op_del_by_val",
            &[
                Register(deleted),
                Register(receiver),
                Register(index),
                Unsigned(1),
            ],
        )?;
        let kept = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(deleted)], kept)?;
        self.throw_error("TypeError", "Unable to delete property.")?;
        self.out.bind(kept)?;
        Ok(())
    }

    /// The `RangeError` of the change-by-copy methods for a length above 2 ** 32 - 1.
    pub(super) fn check_copy_length(&mut self, length: i32) -> Result<()> {
        let largest = self.constant(Word::from_number_purified(4_294_967_295.0))?;
        let too_long = self.binary(BinaryOp::Gt, length, largest, 0)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(too_long)], valid)?;
        self.throw_error(
            "RangeError",
            "Array length must be a positive integer of safe magnitude.",
        )?;
        self.out.bind(valid)?;
        Ok(())
    }

    /// The frame that reads `receiver` into a new array for `toSorted`.
    pub(super) fn sort_clone(&mut self, receiver: i32) -> Result<i32> {
        let call = (0, 0);
        let zero = self.constant(Word::from_i32(0))?;
        let length = self.array_like_length(receiver, call)?;
        self.check_copy_length(length)?;
        let clone = self.sort_step(TypedStep::SortArray, &[receiver, length])?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let value = self.get_member((receiver, index))?;
        self.sort_step(TypedStep::SortStore, &[clone, index, value])?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(clone)
    }
}
