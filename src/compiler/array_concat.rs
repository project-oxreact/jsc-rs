// SPDX-License-Identifier: BSD-3-Clause
//! Observable Array.prototype.concat. Keep a single loop regardless of the
//! argument count so the number of temporary registers stays bounded.

use super::array_slice::Step;
use super::*;
use crate::interpreter::{Error as VmError, Runtime, WellKnown};

pub(super) fn needs_script(
    args: &[RuntimeValue],
    runtime: &Runtime<'_>,
) -> std::result::Result<bool, VmError> {
    let RuntimeValue::Object(source) = &args[0] else {
        return Ok(false);
    };
    if !source.is_array()? {
        return Ok(false);
    }
    if !runtime.plain_array_copy(source)? {
        return Ok(true);
    }
    for item in args {
        if let RuntimeValue::Object(object) = item
            && (object.is_proxy()
                || object.has_well_known(WellKnown::IsConcatSpreadable)?
                || (object.is_array()? && !object.plain_search(None)?))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Compiler<'_> {
    pub(super) fn borrowed_concat(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let source = self.slice_step(Step::BoxReceiver, &[receiver], call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let result = self.local()?;
        self.array_species_create(source, zero, result, call)?;
        // A private, dense argument snapshot avoids running an iterator or
        // consulting Array.of on the user's constructor.
        let items = inputs.get(1..).unwrap_or_default();
        let list = self.emit_call(Callee::Host(Host::ArrayOf), items, call, false)?;
        let count = self.constant(Word::from_i32(
            i32::try_from(items.len()).map_err(|_| Error::Limit)?,
        ))?;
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
        self.set_array_result_length(result, out)?;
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
