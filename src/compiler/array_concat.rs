// SPDX-License-Identifier: BSD-3-Clause
//! Observable Array.prototype.concat. Keep a single loop regardless of the
//! argument count so the number of temporary registers stays bounded.

use super::array_slice::Step;
use super::*;
use crate::interpreter::{Error as VmError, Runtime, WellKnown};

/// Whether `receiver.concat(...rest)` is a plain copy: the receiver is an array that the host
/// copies as the pinned engine does, and no argument can run script when it is looked at or
/// read (a proxy, a spreadability override, an array that is not plain).
pub(super) fn plain(
    args: &[RuntimeValue],
    runtime: &Runtime<'_>,
) -> std::result::Result<bool, VmError> {
    let (RuntimeValue::Object(source), RuntimeValue::Object(rest)) = (&args[0], &args[1]) else {
        return Ok(false);
    };
    // The receiver is the first element of the walk, so its own flag decides too.
    if !source.is_array()?
        || source.has_well_known(WellKnown::IsConcatSpreadable)?
        || !runtime.plain_array_copy(source)?
    {
        return Ok(false);
    }
    for index in 0..rest.array_length()? {
        if let RuntimeValue::Object(object) = rest.array_get(index)?
            && (object.is_proxy()
                || object.has_well_known(WellKnown::IsConcatSpreadable)?
                || (object.is_array()? && !object.plain_search(None)?))
        {
            return Ok(false);
        }
    }
    Ok(true)
}

impl Compiler<'_> {
    /// The frame of `Array.prototype.concat`. The arguments are in a rest array, which is the
    /// private, dense snapshot that the algorithm walks. A plain array with plain arguments is
    /// copied by the host in one step; anything else, which can run script while it reads
    /// (a species constructor, a spreadability getter, a proxy trap, an accessor), takes the
    /// generic algorithm in this frame, so its exceptions show the native function in their
    /// stack.
    pub(super) fn concat_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let receiver = FIRST_ARGUMENT as i32 - 1;
        let begin = self.out.position();
        let rest = self.local()?;
        self.emit("op_create_rest", &[Register(rest), Unsigned(0)])?;
        let plain = self.slice_step(Step::PlainConcat, &[receiver, rest], call)?;
        let generic = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        let result = self.emit_call(
            Callee::Host(Host::ConcatRest),
            &[receiver, rest],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;
        let copy = self.generic_concat(receiver, rest, call)?;
        self.mov(result, copy)?;
        self.out.bind(done)?;
        self.native_frames
            .push((begin..self.out.position(), "concat"));
        Ok(result)
    }

    /// `receiver.concat(...rest)` by the algorithm of the specification, each read and write
    /// observable.
    fn generic_concat(&mut self, receiver: i32, rest: i32, call: (usize, usize)) -> Result<i32> {
        let source = self.slice_step(Step::ConcatReceiver, &[receiver], call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let result = self.local()?;
        self.array_species_create(source, zero, result, call)?;
        let list = rest;
        let count = self.iterator_member(rest, "length")?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(WellKnown::IsConcatSpreadable)),
            &[],
            call,
            false,
        )?;
        let item = self.snapshot(source)?;
        let arg = self.snapshot(zero)?;
        let out = self.snapshot(zero)?;
        let step = self.out.new_label();
        let fallback = self.out.new_label();
        let single = self.out.new_label();
        let spread = self.out.new_label();
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        let object = self.conversion_test("op_is_object", item)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], single)?;
        let flag = self.get_member((item, key))?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(flag), Register(undefined)],
            fallback,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(flag)], spread)?;
        self.out.branch(opcode("op_jmp"), &[], single)?;
        self.out.bind(fallback)?;
        let array = self.emit_call(Callee::Host(Host::IsArray), &[item], call, false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(array)], spread)?;
        self.out.bind(single)?;
        let one = self.constant(Word::from_i32(1))?;
        self.check_concat_size(out, one, call.0)?;
        self.concat_store(result, out, item, call)?;
        self.emit("op_inc", &[Register(out), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;

        self.out.bind(spread)?;
        let length = self.array_like_length(item, call)?;
        self.check_concat_size(out, length, call.0)?;
        let index = self.snapshot(zero)?;
        let read = self.out.new_label();
        let advance = self.out.new_label();
        self.out.bind(read)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            next,
        )?;
        let present = self.local()?;
        self.emit(
            "op_in_by_val",
            &[Register(present), Register(item), Register(index)],
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], advance)?;
        let value = self.get_member((item, index))?;
        self.concat_store(result, out, value, call)?;
        self.out.bind(advance)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.emit("op_inc", &[Register(out), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], read)?;

        self.out.bind(next)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(arg), Register(count)],
            done,
        )?;
        let value = self.get_member((list, arg))?;
        self.mov(item, value)?;
        self.emit("op_inc", &[Register(arg), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        self.set_builtin_length(result, out, call)?;
        Ok(result)
    }

    // A typed array species result stores through the integer-indexed exotic:
    // an out-of-bounds index throws even though an ordinary assignment would
    // ignore it.
    fn concat_store(
        &mut self,
        result: i32,
        out: i32,
        value: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let typed = self.emit_call(
            Callee::Host(Host::ArrayFromTypedIndex),
            &[result, out],
            call,
            false,
        )?;
        let ordinary = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(typed)], ordinary)?;
        let converted = self.primitive(value, call, conversion::Hint::Element)?;
        self.set_member((result, out), converted, false)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(ordinary)?;
        self.set_member((result, out), value, true)?;
        self.out.bind(done)?;
        Ok(())
    }

    fn check_concat_size(&mut self, out: i32, length: i32, offset: usize) -> Result<()> {
        let total = self.binary(BinaryOp::Add, out, length, offset)?;
        let max = self.constant(Word::from_number_purified(9007199254740991.0))?;
        let valid = self.binary(BinaryOp::Le, total, max, offset)?;
        let proceed = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(valid)], proceed)?;
        self.throw_error("TypeError", "Length exceeded the maximum array length")?;
        self.out.bind(proceed)?;
        Ok(())
    }
}
