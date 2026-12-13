// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/builtins/ArrayConstructor.js (from).
// See ../interpreter/object/array/from.rs for the upstream terms.
//! Lower both forms of Array.from into ordinary bytecode. The iterable
//! and indexed paths share a map/store loop and the caller's budget.

use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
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
