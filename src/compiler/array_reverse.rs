// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. The order of the reads, writes and deletes follows
// WebKit Source/JavaScriptCore/runtime/ArrayPrototype.cpp at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (arrayProtoFuncReverse and
// arrayProtoFuncToReversed) and JSObject.cpp (UnableToDeletePropertyError). See
// ../interpreter/object/array.rs, WEBKIT-LICENSES and the repository's COPYING.LIB for
// upstream terms.

//! The frames of `Array.prototype.reverse` and `toReversed`.
//!
//! Both convert the receiver with `ToObject`. An array of data elements with no indexed
//! property above it is reversed or copied by the host in one step, as the pinned engine does
//! with its butterfly. Any other receiver has elements that run script when they are read or
//! written (an accessor, a proxy, an object that is not an array, an inherited element that a
//! hole reaches), so bytecode does the access, step by step, in the order of the pinned engine:
//!
//! * `reverse` reads `length` once, then for each `lower` below the middle does `HasProperty`
//!   and `Get` of `lower`, then of `upper = length - lower - 1`. When neither is present it
//!   moves on. Otherwise it `Set`s `lower` to the upper value, or `DeleteProperty`s it when
//!   the upper is absent, then does the same for `upper`. A refused `Set` throws, and so does
//!   a refused delete.
//! * `toReversed` reads the length (a `RangeError` above 2 ** 32 - 1), then `Get`s each index
//!   from the end, with no `HasProperty`, and defines the values in a new array, so a hole is
//!   read through the prototype chain and is present in the copy.

use super::builtins::ArrayMethod;
use super::*;
use crate::interpreter::TypedStep;

impl Compiler<'_> {
    /// The frame of `Array.prototype.reverse`, with `this` in its first register.
    pub(super) fn reverse_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let undefined = self.constant(Word::UNDEFINED)?;
        let copies = self.constant(Word::FALSE)?;
        let object = self.sort_step(TypedStep::ReverseReceiver, &[first - 1, copies])?;
        let start = self.out.position();
        let result = self.snapshot(undefined)?;
        let end = self.out.new_label();
        let generic = self.out.new_label();
        let plain = self.sort_step(TypedStep::ReversePlain, &[object])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let reversed = self.emit_call(
            Callee::Host(Host::ArrayMethod(ArrayMethod::Reverse)),
            &[object],
            call,
            false,
        )?;
        self.mov(result, reversed)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(generic)?;

        let length = self.array_like_length(object, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let lower = self.snapshot(zero)?;
        let step = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let from_end = self.binary(BinaryOp::Sub, length, lower, call.0)?;
        let upper = self.binary(BinaryOp::Sub, from_end, one, call.0)?;
        // `lower < length / 2` for a whole `lower`.
        let more = self.binary(BinaryOp::Lt, lower, upper, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;

        let lower_value = self.snapshot(undefined)?;
        let lower_exists = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(lower_exists), Register(object), Register(lower)],
        )?;
        let no_lower = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(lower_exists)], no_lower)?;
        let value = self.get_member((object, lower))?;
        self.mov(lower_value, value)?;
        self.out.bind(no_lower)?;

        let upper_value = self.snapshot(undefined)?;
        let upper_exists = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(upper_exists), Register(object), Register(upper)],
        )?;
        let no_upper = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(upper_exists)], no_upper)?;
        let value = self.get_member((object, upper))?;
        self.mov(upper_value, value)?;
        self.out.bind(no_upper)?;

        // Neither present: nothing to do for this pair.
        let some = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(lower_exists)], some)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(upper_exists)], next)?;
        self.out.bind(some)?;

        let remove_lower = self.out.new_label();
        let lower_done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(upper_exists)], remove_lower)?;
        self.set_array_property(object, lower, upper_value)?;
        self.out.branch(opcode("op_jmp"), &[], lower_done)?;
        self.out.bind(remove_lower)?;
        self.delete_or_throw(object, lower)?;
        self.out.bind(lower_done)?;

        let remove_upper = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(lower_exists)], remove_upper)?;
        self.set_array_property(object, upper, lower_value)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(remove_upper)?;
        self.delete_or_throw(object, upper)?;

        self.out.bind(next)?;
        self.emit("op_inc", &[Register(lower), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.mov(result, object)?;
        self.out.bind(end)?;
        // A throw from a getter, a setter or a trap shows the native function in its stack.
        self.native_frames
            .push((start..self.out.position(), "reverse"));
        Ok(result)
    }

    /// The frame of `Array.prototype.toReversed`, with `this` in its first register.
    pub(super) fn reversed_copy_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let undefined = self.constant(Word::UNDEFINED)?;
        let copies = self.constant(Word::TRUE)?;
        let object = self.sort_step(TypedStep::ReverseReceiver, &[first - 1, copies])?;
        let start = self.out.position();
        let length = self.array_like_length(object, call)?;
        self.check_copy_length(length)?;
        let result = self.snapshot(undefined)?;
        let end = self.out.new_label();
        let generic = self.out.new_label();
        let plain = self.sort_step(TypedStep::ReversePlain, &[object])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let copy = self.emit_call(
            Callee::Host(Host::ArrayMethod(ArrayMethod::ToReversed)),
            &[object],
            call,
            false,
        )?;
        self.mov(result, copy)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(generic)?;

        let zero = self.constant(Word::from_i32(0))?;
        let one = self.constant(Word::from_i32(1))?;
        let clone = self.sort_step(TypedStep::SortArray, &[object, length])?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let from_end = self.binary(BinaryOp::Sub, length, index, call.0)?;
        let from = self.binary(BinaryOp::Sub, from_end, one, call.0)?;
        let value = self.get_member((object, from))?;
        self.sort_step(TypedStep::SortStore, &[clone, index, value])?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.mov(result, clone)?;
        self.out.bind(end)?;
        self.native_frames
            .push((start..self.out.position(), "toReversed"));
        Ok(result)
    }
}
