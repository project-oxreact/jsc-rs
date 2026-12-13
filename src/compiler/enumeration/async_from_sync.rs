// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/runtime/AsyncFromSyncIteratorPrototype.cpp and
// JSMicrotask.cpp (asyncFromSyncIteratorContinueOrDone).
// See ../WEBKIT-LICENSES.

use super::*;
use bindings::Slot;

// Parameters of a compiler-private async call, never installed on the
// source object. The caller retains the iterator and cached next method.
const ITERATOR: i32 = FIRST_ARGUMENT as i32;
const NEXT: i32 = ITERATOR + 1;
const INTRINSIC: i32 = NEXT + 1;
const CLOSING: i32 = INTRINSIC + 1;

impl Compiler<'_> {
    pub(super) fn open_sync_source(
        &mut self,
        source: i32,
        state: i32,
        cursor: i32,
        call: (usize, usize),
    ) -> Result<i32> {
        let intrinsic = self.emit_call(
            Callee::Host(Host::NeedsIteratorCursor),
            &[source],
            call,
            false,
        )?;
        let generic = self.out.new_label();
        let opened = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(intrinsic)], generic)?;
        // Strings, arguments and typed arrays can have a built-in cursor
        // without a corresponding first-class script iterator in this VM.
        let undefined = self.constant(Word::UNDEFINED)?;
        self.open_cursor(state, cursor, source, undefined, true)?;
        self.out.branch(opcode("op_jmp"), &[], opened)?;
        self.out.bind(generic)?;
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::Iterator)),
            &[],
            call,
            false,
        )?;
        let method = self.get_member((source, key))?;
        self.require_sync_method(method, "iterable should have an iterator symbol")?;
        let iterator =
            self.emit_call_with_receiver(Callee::Register(method), &[], call, false, Some(source))?;
        let valid = self.out.new_label();
        let object = self.conversion_test("op_is_object", iterator)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error("TypeError", "iterator method should return an object")?;
        self.out.bind(valid)?;
        self.mov(state, iterator)?;
        let next = self.iterator_member(iterator, "next")?;
        self.mov(cursor, next)?;
        self.out.bind(opened)?;
        Ok(intrinsic)
    }

    fn require_sync_method(&mut self, method: i32, message: &str) -> Result<()> {
        let callable = self.conversion_test("op_is_callable", method)?;
        let ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
        self.throw_error("TypeError", message)?;
        self.out.bind(ok)?;
        Ok(())
    }

    // A real async activation supplies both promise boundaries. An error
    // extracting done/value rejects the adapter's promise immediately.
    // Successful extraction first awaits value, even on a completed step.
    pub(super) fn async_from_sync_adapter(
        &mut self,
        cursor: i32,
        call: (usize, usize),
    ) -> Result<usize> {
        let index = self.reserve_function();
        let saved_cursor = Slot::local(self.level, cursor);
        let mut child = Compiler::new(
            self.scopes,
            self.functions,
            self.shell,
            self.argument_references,
            self.block_names,
        );
        child.level = self.level + 1;
        child.strict = true;
        child.emit("op_enter", &[])?;
        child.adapt_sync_step(saved_cursor, call)?;
        self.functions[index] = Some(child.finish(
            4,
            FunctionKind::Async {
                name: None,
                length: 0,
                class_member: false,
            },
        )?);
        Ok(index)
    }

    fn adapt_sync_step(&mut self, saved_cursor: Slot, call: (usize, usize)) -> Result<()> {
        let step = self.out.new_label();
        let missing = self.out.new_label();
        let invoke = self.out.new_label();
        let wait = self.out.new_label();
        let method = self.local()?;
        let done = self.local()?;
        let value = self.local()?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(CLOSING)], step)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(INTRINSIC)], missing)?;
        let close = self.iterator_member(ITERATOR, "return")?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(close)], missing)?;
        self.mov(method, close)?;
        self.out.branch(opcode("op_jmp"), &[], invoke)?;
        self.out.bind(missing)?;
        // With no return hook, resolve a completed result without an
        // extra await. The outer loop still awaits the adapter promise.
        let undefined = self.constant(Word::UNDEFINED)?;
        let yes = self.constant(Word::TRUE)?;
        self.return_iterator_result(undefined, yes)?;

        self.out.bind(step)?;
        self.mov(method, NEXT)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(INTRINSIC)], invoke)?;
        // Write only the private cursor slot, before suspending. Neither
        // the indexed source nor its return property is a sync iterator.
        self.mov(value, undefined)?;
        self.advance_cursor(done, value, ITERATOR, method, ITERATOR)?;
        self.store(saved_cursor, method)?;
        self.out.branch(opcode("op_jmp"), &[], wait)?;

        self.out.bind(invoke)?;
        self.require_sync_method(method, "Iterator method is not callable.")?;
        let result = self.iterator_call(ITERATOR, method, &[], call)?;
        let flag = self.iterator_member(result, "done")?;
        let more = self.conversion_test("op_not", flag)?;
        self.emit("op_not", &[Register(done), Register(more)])?;
        let item = self.iterator_member(result, "value")?;
        self.mov(value, item)?;
        self.out.bind(wait)?;
        self.await_sync_value(value, done, call)
    }

    fn return_iterator_result(&mut self, value: i32, done: i32) -> Result<()> {
        let result = self.local()?;
        self.emit("op_new_object", &[Register(result), Unsigned(0)])?;
        for (name, field) in [("value", value), ("done", done)] {
            let key = self.constant(RuntimeValue::text(name))?;
            self.set_member((result, key), field, true)?;
        }
        self.emit("op_ret", &[Register(result)])
    }

    fn await_sync_value(&mut self, value: i32, done: i32, call: (usize, usize)) -> Result<()> {
        let reason = self.local()?;
        let resolved = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        self.await_into(resolved, value)?;
        let end = self.out.position();
        self.return_iterator_result(resolved, done)?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: first..self.locals as usize,
            target: self.out.position(),
            binding: reason,
        });
        // On a rejected yield (not a rejected next or return call), close
        // the sync iterator synchronously. Ignore its return value and
        // preserve the rejection even if lookup or invocation throws.
        let rethrow = self.out.new_label();
        for flag in [CLOSING, INTRINSIC, done] {
            self.out
                .branch(opcode("op_jtrue"), &[Register(flag)], rethrow)?;
        }
        let ignored = self.local()?;
        let first = self.locals as usize;
        let start = self.out.position();
        let close = self.iterator_member(ITERATOR, "return")?;
        let callable = self.conversion_test("op_is_callable", close)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], rethrow)?;
        self.emit_call_with_receiver(Callee::Register(close), &[], call, false, Some(ITERATOR))?;
        self.out.bind(rethrow)?;
        self.handlers.push(interpreter::Handler {
            range: start..self.out.position(),
            temporaries: first..self.locals as usize,
            target: self.out.position(),
            binding: ignored,
        });
        self.emit("op_throw", &[Register(reason)])
    }
}
