// SPDX-License-Identifier: BSD-3-Clause
//! Shared VM frames for array builtins. A separate frame keeps the
//! conversion and copy loops out of each caller's register window.

use super::conversion::Hint;
use super::*;
use crate::interpreter::ArrayBuiltin;

impl Compiler<'_> {
    pub(super) fn array_frame(&mut self, method: ArrayBuiltin) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        Ok(match method {
            ArrayBuiltin::Slice => (self.slice_frame()?, 2),
            ArrayBuiltin::Splice => (self.splice_frame()?, 2),
            ArrayBuiltin::Concat => (self.concat_frame()?, 1),
            ArrayBuiltin::Push => (self.push_frame()?, 1),
            ArrayBuiltin::Pop => (self.pop_frame()?, 0),
            ArrayBuiltin::Shift => (self.shift_frame()?, 0),
            ArrayBuiltin::Unshift => (self.unshift_frame()?, 1),
            ArrayBuiltin::ToLocaleString => (self.locale_frame()?, 2),
            ArrayBuiltin::With => (self.with_frame()?, 2),
            ArrayBuiltin::ToSpliced => (self.spliced_copy_frame()?, 2),
            ArrayBuiltin::IndexOf => (self.search_frame(ArrayBuiltin::IndexOf)?, 2),
            ArrayBuiltin::LastIndexOf => (self.search_frame(ArrayBuiltin::LastIndexOf)?, 2),
            ArrayBuiltin::Includes => (self.search_frame(ArrayBuiltin::Includes)?, 2),
            ArrayBuiltin::JoinElement => (
                self.primitive(first - 1, (0, 0), conversion::Hint::Join)?,
                0,
            ),
            ArrayBuiltin::Join => {
                // `null` and `undefined` give the error of the pinned engine, which names the call.
                let receiver =
                    self.slice_step(array_slice::Step::Receiver, &[first - 1], (0, 0))?;
                (self.array_join(&[receiver, first], (0, 0))?, 1)
            }
            ArrayBuiltin::ToString => (self.array_to_string(first - 1)?, 0),
            ArrayBuiltin::At => (self.borrowed_at(&[first - 1, first], false, (0, 0))?, 1),
            ArrayBuiltin::Construct => {
                let prototype = self.iterator_member(first - 1, "prototype")?;
                let items = self.local()?;
                self.emit("op_create_rest", &[Register(items), Unsigned(0)])?;
                let value = self.emit_call(
                    Callee::Host(Host::ArrayFromRest),
                    &[prototype, items, first - 1],
                    (0, 0),
                    false,
                )?;
                (value, 0)
            }
            ArrayBuiltin::From => (self.array_from(&[first, first + 1, first + 2], (0, 0))?, 3),
            ArrayBuiltin::FromAsync => (self.array_from_async()?, 3),
            ArrayBuiltin::Of => (self.array_of()?, 0),
            ArrayBuiltin::Sort => (self.sort_frame(builtins::ArrayMethod::Sort)?, 1),
            ArrayBuiltin::ToSorted => (self.sort_frame(builtins::ArrayMethod::ToSorted)?, 1),
            ArrayBuiltin::Reverse => (self.reverse_frame()?, 0),
            ArrayBuiltin::ToReversed => (self.reversed_copy_frame()?, 0),
            ArrayBuiltin::Fill => (self.fill_frame()?, 3),
            ArrayBuiltin::CopyWithin => (self.copy_within_frame()?, 3),
            ArrayBuiltin::ForEach => (
                self.iteration_frame(array_iteration::Iteration::ForEach)?,
                2,
            ),
            ArrayBuiltin::Find => (self.iteration_frame(array_iteration::Iteration::Find)?, 2),
            ArrayBuiltin::FindIndex => (
                self.iteration_frame(array_iteration::Iteration::FindIndex)?,
                2,
            ),
            ArrayBuiltin::FindLast => (
                self.iteration_frame(array_iteration::Iteration::FindLast)?,
                2,
            ),
            ArrayBuiltin::FindLastIndex => (
                self.iteration_frame(array_iteration::Iteration::FindLastIndex)?,
                2,
            ),
            ArrayBuiltin::Some => (self.iteration_frame(array_iteration::Iteration::Any)?, 2),
            ArrayBuiltin::Every => (self.iteration_frame(array_iteration::Iteration::Every)?, 2),
            ArrayBuiltin::Map => (self.iteration_frame(array_iteration::Iteration::Map)?, 2),
            ArrayBuiltin::Filter => (self.iteration_frame(array_iteration::Iteration::Filter)?, 2),
            ArrayBuiltin::Reduce => (self.reduce_frame(array_iteration::Iteration::Reduce)?, 2),
            ArrayBuiltin::ReduceRight => (
                self.reduce_frame(array_iteration::Iteration::ReduceRight)?,
                2,
            ),
            ArrayBuiltin::Flat => (self.flat_frame()?, 2),
            ArrayBuiltin::FlatMap => (self.flat_map_frame()?, 2),
            ArrayBuiltin::FlatInto => (self.flat_into_frame()?, 5),
            ArrayBuiltin::SortRead => (self.sort_read(first - 1, first)?, 1),
            ArrayBuiltin::SortWrite => (self.sort_write(first - 1, first)?, 1),
            ArrayBuiltin::SortClone => (self.sort_clone(first - 1)?, 0),
        })
    }

    /// Define one Array.from/of result index. A typed array destination uses
    /// the integer-indexed exotic, so an out-of-bounds index or a BigInt
    /// element conversion throws as it does natively.
    pub(super) fn array_static_store(
        &mut self,
        result: i32,
        index: i32,
        value: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let typed = self.emit_call(
            Callee::Host(Host::ArrayFromTypedIndex),
            &[result, index],
            call,
            false,
        )?;
        let ordinary = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(typed)], ordinary)?;
        let converted = self.primitive(value, call, Hint::Element)?;
        self.set_member((result, index), converted, false)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(ordinary)?;
        self.set_member((result, index), value, true)?;
        self.out.bind(done)?;
        Ok(())
    }

    // Iterable Array.from calls the constructor without arguments after
    // GetMethod and before invoking the iterator. Array-likes and Array.of
    // instead pass their known length.
    pub(super) fn array_static_result(&mut self, result: i32, length: Option<i32>) -> Result<()> {
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let custom = self.emit_call(
            Callee::Host(Host::CustomArrayConstructor),
            &[receiver],
            (0, 0),
            false,
        )?;
        let plain = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(custom)], plain)?;
        let object = self.emit_call_with_receiver(
            Callee::Register(receiver),
            length.as_slice(),
            (0, 0),
            true,
            Some(receiver),
        )?;
        self.mov(result, object)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(plain)?;
        let size = match length {
            Some(length) => length,
            None => self.constant(Word::from_i32(0))?,
        };
        self.emit(
            "op_new_array_with_size",
            &[Register(result), Register(size)],
        )?;
        self.out.bind(done)?;
        Ok(())
    }

    fn array_of(&mut self) -> Result<i32> {
        let items = self.local()?;
        self.emit("op_create_rest", &[Register(items), Unsigned(0)])?;
        let length = self.iterator_member(items, "length")?;
        let result = self.local()?;
        self.array_static_result(result, Some(length))?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        let value = self.get_member((items, index))?;
        self.array_static_store(result, index, value, (0, 0))?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.set_array_result_length(result, length)?;
        Ok(result)
    }
}

impl Compiler<'_> {
    /// The frame of `indexOf`, `lastIndexOf` or `includes`: the algorithm that the borrowed calls
    /// use, with the receiver and the two arguments in the registers of the frame.
    fn search_frame(&mut self, method: ArrayBuiltin) -> Result<i32> {
        let first = FIRST_ARGUMENT as i32;
        let inputs = [first - 1, first, first + 1];
        let begin = self.out.position();
        let (result, name) = match method {
            ArrayBuiltin::IndexOf => (self.borrowed_index_of(&inputs, false, (0, 0))?, "indexOf"),
            ArrayBuiltin::LastIndexOf => {
                // A missing `fromIndex` starts at the last index and an explicit `undefined` at
                // 0, so the frame counts its arguments.
                let rest = self.local()?;
                self.emit("op_create_rest", &[Register(rest), Unsigned(0)])?;
                let count = self.iterator_member(rest, "length")?;
                let one = self.constant(Word::from_i32(1))?;
                let passed = self.binary(BinaryOp::Gt, count, one, 0)?;
                (
                    self.last_index_of_with(&inputs, false, Some(passed), (0, 0))?,
                    "lastIndexOf",
                )
            }
            _ => (self.borrowed_includes(&inputs, false, (0, 0))?, "includes"),
        };
        self.native_frames.push((begin..self.out.position(), name));
        Ok(result)
    }
}
