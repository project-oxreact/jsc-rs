// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/builtins/ArrayConstructor.js (from, fromAsync and its helpers).
// See ../interpreter/object/array/from.rs for the upstream terms.
//! Lower Array.from and Array.fromAsync into ordinary bytecode. The iterable
//! and indexed paths share a map/store loop and the caller's budget.

use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    /// Keep the consumer in one activation. Both forms of iterator have
    /// async methods here, whereas an array-like awaits each indexed value.
    pub(super) fn array_from_async(&mut self) -> Result<i32> {
        let call = (0, 0);
        let items = FIRST_ARGUMENT as i32;
        let map = items + 1;
        let this_arg = items + 2;
        let undefined = self.constant(Word::UNDEFINED)?;
        let zero = self.constant(Word::from_i32(0))?;
        let result = self.local()?;
        let element = self.local()?;
        let length = self.local()?;
        let index = self.snapshot(zero)?;

        let no_map = self.binary(BinaryOp::StrictEq, map, undefined, 0)?;
        let open = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(no_map)], open)?;
        self.require_iteration_method(
            map,
            "Array.fromAsync requires that the second argument, when provided, be a function",
        )?;
        self.out.bind(open)?;
        // The first symbol lookup on a nullish input has no script call
        // site to annotate. Keep the native GetV diagnostics.
        for (value, message) in [
            (Word::NULL, "null is not an object"),
            (Word::UNDEFINED, "undefined is not an object"),
        ] {
            let other = self.out.new_label();
            let key = self.constant(value)?;
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(items), Register(key)],
                other,
            )?;
            self.throw_error("TypeError", message)?;
            self.out.bind(other)?;
        }

        let indexed = self.out.new_label();
        let read = self.out.new_label();
        let step = self.out.new_label();
        let consume = self.out.new_label();
        let done = self.out.new_label();
        let iter = self.open_async_source(items, call, Some(indexed))?;
        // GetIterator and caching next precede construction. A throw here
        // or in next/done/value must not consult the return method.
        self.array_static_result(result, None)?;
        self.out.bind(step)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(iter.script)], read)?;
        self.async_iterator_step(&iter)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
        self.emit_call(
            Callee::Host(Host::ArrayFromLimit),
            &[iter.state, iter.cursor_mode, index],
            call,
            false,
        )?;
        self.mov(element, iter.item)?;
        self.out.branch(opcode("op_jmp"), &[], consume)?;

        self.out.bind(indexed)?;
        self.mov(iter.script, undefined)?;
        let source = self.slice_step(array_slice::Step::BoxReceiver, &[items], call)?;
        let raw = self.iterator_member(source, "length")?;
        let size = self.numeric_input(raw)?;
        let count = self.emit_call(Callee::Host(Host::ArrayFromLength), &[size], call, false)?;
        self.mov(length, count)?;
        self.array_static_result(result, Some(length))?;
        self.out.bind(read)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        let value = self.get_member((source, index))?;
        self.await_into(element, value)?;

        // Protect mapping, awaiting its result and CreateDataProperty.
        // finish_iterator preserves the original abrupt completion across
        // exceptions and suspension in return. Indexed sources never close.
        self.out.bind(consume)?;
        let guard = self.protect_iterator(None)?;
        let store = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(no_map)], store)?;
        let mapped = self.emit_call_with_receiver(
            Callee::Register(map),
            &[element, index],
            call,
            false,
            Some(this_arg),
        )?;
        self.await_into(element, mapped)?;
        self.out.bind(store)?;
        // An integer-indexed exotic destination converts in a script
        // frame and writes the backing view, never an ordinary own slot.
        let typed = self.emit_call(
            Callee::Host(Host::ArrayFromTypedIndex),
            &[result, index],
            call,
            false,
        )?;
        let ordinary = self.out.new_label();
        let advance = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(typed)], ordinary)?;
        let converted = self.primitive(element, call, Hint::Element)?;
        self.set_member((result, index), converted, false)?;
        self.out.branch(opcode("op_jmp"), &[], advance)?;
        self.out.bind(ordinary)?;
        self.set_member((result, index), element, true)?;
        self.out.bind(advance)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.finish_iterator(guard, &iter, step)?;
        self.out.bind(done)?;
        self.set_array_result_length(result, index)?;
        Ok(result)
    }

    pub(super) fn array_from(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let items = inputs.first().copied().unwrap_or(undefined);
        let this_arg = inputs.get(2).copied();
        let map_fn = inputs.get(1).copied().unwrap_or(undefined);
        let zero = self.constant(Word::from_i32(0))?;

        let result = self.local()?;
        let done = self.out.new_label();

        let is_undefined = self.binary(BinaryOp::StrictEq, map_fn, undefined, call.0)?;
        // Validate mapFn before any observable access to items.
        self.emit_call(
            Callee::Host(Host::ArrayFromPrepare),
            &[items, map_fn],
            call,
            false,
        )?;
        let index = self.snapshot(zero)?;
        let step = self.out.new_label();
        let indexed = self.out.new_label();
        let invoke = self.out.new_label();
        let element = self.local()?;
        let fallback = self.out.new_label();
        let iterator = self.open_sync_iterator(
            items,
            true,
            enumeration::Consumer::ArrayFrom {
                indexed: fallback,
                result,
            },
        )?;
        let length = self.snapshot(undefined)?;
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(length)],
            indexed,
        )?;
        self.iterator_next(&iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iterator.done)], done)?;
        self.emit_call(
            Callee::Host(Host::ArrayFromLimit),
            &[iterator.state, iterator.cursor_mode, index],
            call,
            false,
        )?;
        self.mov(element, iterator.item)?;
        self.out.branch(opcode("op_jmp"), &[], invoke)?;

        // GetMethod returned null/undefined. Read and coerce length once,
        // then perform each indexed Get just before invoking mapFn.
        self.out.bind(fallback)?;
        self.mov(iterator.script, undefined)?;
        let raw = self.iterator_member(items, "length")?;
        let raw = self.primitive(raw, call, Hint::Number)?;
        let count = self.emit_call(Callee::Host(Host::ArrayFromLength), &[raw], call, false)?;
        self.array_static_result(result, Some(count))?;
        self.mov(length, count)?;
        self.out.bind(indexed)?;
        let more = self.binary(BinaryOp::Lt, index, length, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        let item = self.get_member((items, index))?;
        self.mov(element, item)?;
        self.out.bind(invoke)?;
        let guard = self.protect_iterator(None)?;
        let store = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_undefined)], store)?;
        let mapped = self.emit_call_with_receiver(
            Callee::Register(map_fn),
            &[element, index],
            call,
            false,
            this_arg,
        )?;
        self.mov(element, mapped)?;
        self.out.bind(store)?;
        self.set_member((result, index), element, true)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.finish_iterator(guard, &iterator, step)?;

        self.out.bind(done)?;
        self.set_array_result_length(result, index)?;
        Ok(result)
    }
}
