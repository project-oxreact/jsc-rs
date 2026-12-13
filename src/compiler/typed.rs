// SPDX-License-Identifier: BSD-3-Clause
//! Typed array construction shares the VM frame, budget and unwinder
//! used for the other first-class intrinsic constructors.

use super::*;
use conversion::Hint;
use interpreter::TypedOp;

impl Compiler<'_> {
    fn typed_step(&mut self, op: TypedOp, inputs: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::Typed(op)), inputs, (0, 0), false)
    }

    pub(super) fn typed_construct(&mut self) -> Result<i32> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let callee = interpreter::CALLEE as i32;
        // A primitive length is checked before GetPrototypeFromConstructor.
        // For objects the prototype precedes even the iterator lookup.
        self.typed_step(TypedOp::CheckLength, &[first])?;
        let prototype = self.iterator_member(target, "prototype")?;
        let buffer = self.typed_step(TypedOp::IsBuffer, &[first])?;
        let other = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(buffer)], other)?;
        let offset = self.primitive(first + 1, (0, 0), Hint::Number)?;
        let offset = self.typed_step(TypedOp::Offset, &[callee, offset])?;
        let length = self.primitive(first + 2, (0, 0), Hint::Number)?;
        let result = self.typed_step(
            TypedOp::Construct,
            &[callee, target, prototype, first, offset, length],
        )?;
        self.emit("op_ret", &[Register(result)])?;

        self.out.bind(other)?;
        let list = self.typed_step(TypedOp::NeedsList, &[first])?;
        let collect = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(list)], collect)?;
        let result = self.typed_step(TypedOp::Construct, &[callee, target, prototype, first])?;
        self.emit("op_ret", &[Register(result)])?;

        self.out.bind(collect)?;
        let (source, length) = self.typed_items(first)?;
        let output = self.typed_step(TypedOp::Construct, &[callee, target, prototype, length])?;
        self.typed_initialize(output, source, length, None)?;
        Ok(output)
    }

    // Iterator values must all be rooted before the first conversion.
    // The array-like path instead retains the original object and reads
    // each element immediately before converting it.
    fn typed_items(&mut self, items: i32) -> Result<(i32, i32)> {
        let source = self.local()?;
        let zero = self.constant(Word::from_i32(0))?;
        let length = self.snapshot(zero)?;
        let indexed = self.out.new_label();
        let step = self.out.new_label();
        let done = self.out.new_label();
        let iterator =
            self.open_sync_iterator(items, true, enumeration::Consumer::Typed { indexed })?;
        self.emit(
            "op_new_array_with_size",
            &[Register(source), Register(zero)],
        )?;
        self.out.bind(step)?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        // Only failure while consuming an already obtained value closes
        // this iterator. Steps and value access can themselves throw.
        let guard = self.protect_iterator(None)?;
        self.emit_call(
            Callee::Host(Host::ArrayFromLimit),
            &[iterator.state, iterator.cursor_mode, length],
            (0, 0),
            false,
        )?;
        self.set_member((source, length), iterator.item, true)?;
        self.emit("op_inc", &[Register(length), Unsigned(0)])?;
        self.finish_iterator(guard, &iterator, step)?;
        self.out.bind(indexed)?;
        let count = self.array_like_length(items, (0, 0))?;
        self.mov(length, count)?;
        self.mov(source, items)?;
        self.out.bind(done)?;
        Ok((source, length))
    }

    pub(super) fn typed_static(&mut self, from: bool) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let ctor = first - 1;
        let (source, length, mapper, params) = if from {
            self.typed_step(TypedOp::CheckStatic, &[ctor, first + 1])?;
            let (source, length) = self.typed_items(first)?;
            (source, length, Some((first + 1, first + 2)), 3)
        } else {
            self.typed_step(TypedOp::CheckStatic, &[ctor])?;
            let source = self.local()?;
            self.emit("op_create_rest", &[Register(source), Unsigned(0)])?;
            (source, self.iterator_member(source, "length")?, None, 0)
        };
        let output = self.emit_call_with_receiver(
            Callee::Register(ctor),
            &[length],
            (0, 0),
            true,
            Some(ctor),
        )?;
        self.typed_step(TypedOp::CheckResult, &[output, length])?;
        self.typed_initialize(output, source, length, mapper)?;
        Ok((output, params))
    }

    fn typed_initialize(
        &mut self,
        output: i32,
        source: i32,
        length: i32,
        mapper: Option<(i32, i32)>,
    ) -> Result<()> {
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
        let value = self.get_member((source, index))?;
        if let Some((map, receiver)) = mapper {
            let store = self.out.new_label();
            let missing = self.emit_call(Callee::Host(Host::IsUndefined), &[map], (0, 0), false)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(missing)], store)?;
            let mapped = self.emit_call_with_receiver(
                Callee::Register(map),
                &[value, index],
                (0, 0),
                false,
                Some(receiver),
            )?;
            self.mov(value, mapped)?;
            self.out.bind(store)?;
        }
        let converted = self.primitive(value, (0, 0), Hint::Element)?;
        self.set_member((output, index), converted, false)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        Ok(())
    }
}
