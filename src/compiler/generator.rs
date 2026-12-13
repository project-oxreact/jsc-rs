// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Delegation adapted from WebKit
// Source/JavaScriptCore/bytecompiler/BytecodeGenerator.cpp (emitDelegateYield).
// See WEBKIT-LICENSES and ../interpreter/COPYING.LIB.

use super::*;
use crate::interpreter::ResumeMode;

impl Compiler<'_> {
    pub(super) fn emit_await(&mut self, dst: i32) -> Result<()> {
        let point = if self.async_generator {
            interpreter::ASYNC_GENERATOR_AWAIT
        } else {
            !dst as u32
        };
        self.emit("op_yield", &[Unsigned(point), Register(dst)])
    }

    // The yield point encodes a second local for the resume mode. Zero
    // denotes the implicit suspension after parameter initialization.
    pub(super) fn yield_expression(&mut self, src: i32) -> Result<i32> {
        let dst = self.snapshot(src)?;
        if self.async_generator {
            self.emit_await(dst)?;
        }
        let mode = self.suspend_yield(dst)?;
        let normal = self.out.new_label();
        let exit = self.out.new_label();
        self.resume_branch(mode, ResumeMode::Next, normal)?;
        self.resume_branch(mode, ResumeMode::Return, exit)?;
        // Execute the throw in the protected range of the original yield.
        self.emit("op_throw", &[Register(dst)])?;
        self.out.bind(exit)?;
        self.transfer(finally::Transfer::Return(dst))?;
        self.out.bind(normal)?;
        Ok(dst)
    }

    fn suspend_yield(&mut self, dst: i32) -> Result<i32> {
        let mode = self.local()?;
        self.emit("op_yield", &[Unsigned(mode.unsigned_abs()), Register(dst)])?;
        Ok(mode)
    }

    fn resume_branch(&mut self, mode: i32, test: ResumeMode, target: Label) -> Result<()> {
        let value = self.constant(Word::from_i32(test as i32))?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(mode), Register(value)],
            target,
        )?;
        Ok(())
    }
}

const MISSING_THROW: &str =
    "The iterator, to which yield* delegated iteration, does not have a 'throw' method.";

const SYNC_MISSING_THROW: &str = "Iterator does not provide a throw method.";

#[derive(Clone, Copy, PartialEq)]
enum Delegate {
    Sync,
    Async,
    FromSync,
}

impl Compiler<'_> {
    pub(super) fn delegate_yield(&mut self, source: i32, call: (usize, usize)) -> Result<i32> {
        // A method getter can reassign the original binding.
        let source = self.snapshot(source)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let value = self.snapshot(undefined)?;
        let done = self.out.new_label();
        let kind = if self.async_generator {
            let sync = self.out.new_label();
            let key = self.emit_call(
                Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::AsyncIterator)),
                &[],
                call,
                false,
            )?;
            let method = self.get_member((source, key))?;
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(method)], sync)?;
            let iterator = self.iterator_call(source, method, &[], call)?;
            let next = self.iterator_member(iterator, "next")?;
            self.delegate_loop(Delegate::Async, iterator, next, value, call)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(sync)?;
            Delegate::FromSync
        } else {
            Delegate::Sync
        };
        if !self.async_generator {
            let (iterator, next) = self.script_iterator(source, call)?;
            self.delegate_loop(kind, iterator, next, value, call)?;
            self.out.bind(done)?;
            return Ok(value);
        }
        let intrinsic = self.emit_call(
            Callee::Host(Host::IntrinsicDelegate),
            &[source],
            call,
            false,
        )?;
        let fallback = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(intrinsic)], fallback)?;
        let (iterator, next) = self.script_iterator(source, call)?;
        self.delegate_loop(kind, iterator, next, value, call)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // The adapter also uses a cursor for primitive strings. Synchronous
        // string delegation observes the first-class iterator hooks above.
        self.out.bind(fallback)?;
        let iter = self.open_iterator(source, true)?;
        let advance = self.out.new_label();
        let returning = self.out.new_label();
        self.out.bind(advance)?;
        self.iterator_next(&iter)?;
        self.mov(value, undefined)?;
        if self.async_generator {
            let present = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(iter.done)], present)?;
            self.mov(iter.item, undefined)?;
            self.out.bind(present)?;
            let item = iter.item;
            let start = self.out.position();
            self.emit_await(item)?;
            self.reject_sync_step(start)?;
            let result = self.wrap_sync_result(item, iter.done)?;
            self.await_delegate_result(result, call)?;
            let complete = self.iterator_member(result, "done")?;
            let item = self.iterator_member(result, "value")?;
            self.mov(value, item)?;
            self.out
                .branch(opcode("op_jtrue"), &[Register(complete)], done)?;
        } else {
            self.out
                .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
            self.mov(value, iter.item)?;
        }
        let mode = self.suspend_yield(value)?;
        self.resume_branch(mode, ResumeMode::Next, advance)?;
        self.resume_branch(mode, ResumeMode::Return, returning)?;
        if self.async_generator {
            self.await_tick()?;
            self.iterator_error(SYNC_MISSING_THROW, call)?;
        } else {
            self.iterator_error(MISSING_THROW, call)?;
        }
        self.out.bind(returning)?;
        if self.async_generator {
            let yes = self.constant(Word::from_bool(true))?;
            let result = self.wrap_sync_result(value, yes)?;
            self.await_delegate_result(result, call)?;
            let item = self.iterator_member(result, "value")?;
            self.mov(value, item)?;
        }
        self.transfer(finally::Transfer::Return(value))?;
        self.out.bind(done)?;
        Ok(value)
    }

    fn delegate_loop(
        &mut self,
        kind: Delegate,
        iterator: i32,
        next: i32,
        value: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let step = self.out.new_label();
        let exit = self.out.new_label();
        let inspect = self.out.new_label();
        let unwrap = self.out.new_label();
        let emit = self.out.new_label();
        let throwing = self.out.new_label();
        let returning = self.out.new_label();
        let end = self.out.new_label();
        let result = self.local()?;
        // The first next receives one argument (undefined). Later calls
        // forward the value sent to the yield* expression.
        let normal = self.constant(Word::from_i32(ResumeMode::Next as i32))?;
        let mode = self.snapshot(normal)?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(emit)?;
        self.emit("op_loop_hint", &[])?;
        // An async iterator's result was already awaited. The value
        // inside that result is delivered as-is, even if it is a promise.
        self.emit(
            "op_yield",
            &[Unsigned(mode.unsigned_abs()), Register(value)],
        )?;
        self.resume_branch(mode, ResumeMode::Next, step)?;
        self.resume_branch(mode, ResumeMode::Return, exit)?;

        let start = self.out.position();
        let throw = self.iterator_member(iterator, "throw")?;
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(throw)],
            throwing,
        )?;
        if kind == Delegate::Async {
            let close = self.iterator_member(iterator, "return")?;
            let missing = self.out.new_label();
            self.out
                .branch(opcode("op_jundefined_or_null"), &[Register(close)], missing)?;
            let result = self.delegate_call(kind, iterator, close, &[], call)?;
            self.await_delegate_result(result, call)?;
            self.out.bind(missing)?;
        } else {
            self.close_iterator(iterator, call)?;
        }
        self.iterator_error(
            if kind == Delegate::FromSync {
                SYNC_MISSING_THROW
            } else {
                MISSING_THROW
            },
            call,
        )?;
        self.out.bind(throwing)?;
        let thrown = self.delegate_call(kind, iterator, throw, &[value], call)?;
        self.mov(result, thrown)?;
        self.out.branch(opcode("op_jmp"), &[], inspect)?;

        self.out.bind(exit)?;
        let close = self.iterator_member(iterator, "return")?;
        let has_return = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(close)],
            has_return,
        )?;
        if kind == Delegate::FromSync {
            let yes = self.constant(Word::from_bool(true))?;
            let wrapped = self.wrap_sync_result(value, yes)?;
            self.mov(result, wrapped)?;
            self.out.branch(opcode("op_jmp"), &[], unwrap)?;
        } else {
            if kind == Delegate::Async {
                self.emit_await(value)?;
            }
            self.out.branch(opcode("op_jmp"), &[], returning)?;
        }
        self.out.bind(has_return)?;
        let returned = self.delegate_call(kind, iterator, close, &[value], call)?;
        self.mov(result, returned)?;
        self.out.branch(opcode("op_jmp"), &[], inspect)?;

        self.out.bind(step)?;
        let advanced = self.delegate_call(kind, iterator, next, &[value], call)?;
        self.mov(result, advanced)?;
        self.out.bind(inspect)?;
        if kind == Delegate::FromSync {
            let complete = self.iterator_member(result, "done")?;
            let item = self.iterator_member(result, "value")?;
            self.await_sync_item(item, complete, mode, iterator, call)?;
            self.reject_sync_step(start)?;
            let wrapped = self.wrap_sync_result(item, complete)?;
            self.mov(result, wrapped)?;
        }
        self.out.bind(unwrap)?;
        if kind != Delegate::Sync {
            self.await_delegate_result(result, call)?;
        }
        let complete = self.iterator_member(result, "done")?;
        let item = self.iterator_member(result, "value")?;
        self.mov(value, item)?;
        // An unfinished return (e.g. a delegate yielding in finally)
        // suspends again. Only a completed return unwinds this generator.
        self.out
            .branch(opcode("op_jfalse"), &[Register(complete)], emit)?;
        self.resume_branch(mode, ResumeMode::Return, returning)?;
        self.out.branch(opcode("op_jmp"), &[], end)?;
        self.out.bind(returning)?;
        self.transfer(finally::Transfer::Return(value))?;
        self.out.bind(end)?;
        Ok(())
    }

    fn delegate_call(
        &mut self,
        kind: Delegate,
        iterator: i32,
        method: i32,
        args: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        if kind != Delegate::Async {
            return self.iterator_call(iterator, method, args, call);
        }
        self.emit_call_with_receiver(Callee::Register(method), args, call, false, Some(iterator))
    }

    fn await_delegate_result(&mut self, result: i32, call: (usize, usize)) -> Result<()> {
        self.emit_await(result)?;
        let valid = self.out.new_label();
        let check = self.local()?;
        self.emit("op_is_object", &[Register(check), Register(result)])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(check)], valid)?;
        self.iterator_error("Iterator result interface is not an object.", call)?;
        self.out.bind(valid)?;
        Ok(())
    }

    // Emit the async-from-sync adapter in the parked frame. Its exception
    // ranges cover only the iterator operations, not the caller's finally.
    fn catch_sync_error(&mut self, start: usize) -> Result<i32> {
        let end = self.out.position();
        let binding = self.local()?;
        self.handlers.push(interpreter::Handler {
            range: start..end,
            temporaries: 0..0,
            target: end,
            binding,
        });
        Ok(binding)
    }

    fn await_sync_item(
        &mut self,
        item: i32,
        done: i32,
        mode: i32,
        iterator: i32,
        call: (usize, usize),
    ) -> Result<()> {
        let ok = self.out.new_label();
        let start = self.out.position();
        self.emit_await(item)?;
        self.out.branch(opcode("op_jmp"), &[], ok)?;
        let error = self.catch_sync_error(start)?;
        // Close on rejection from a non-final next/throw. An error in
        // cleanup must not replace the original rejection.
        let rethrow = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(done)], rethrow)?;
        self.resume_branch(mode, ResumeMode::Return, rethrow)?;
        let cleanup = self.out.position();
        self.close_iterator(iterator, call)?;
        self.catch_sync_error(cleanup)?;
        self.out.bind(rethrow)?;
        self.emit("op_throw", &[Register(error)])?;
        self.out.bind(ok)?;
        Ok(())
    }

    fn await_tick(&mut self) -> Result<()> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let tick = self.snapshot(undefined)?;
        self.emit_await(tick)
    }

    fn reject_sync_step(&mut self, start: usize) -> Result<()> {
        let ok = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], ok)?;
        let error = self.catch_sync_error(start)?;
        self.await_tick()?;
        self.emit("op_throw", &[Register(error)])?;
        self.out.bind(ok)?;
        Ok(())
    }

    fn wrap_sync_result(&mut self, item: i32, done: i32) -> Result<i32> {
        // Await the adapter's iterator result as well as the inner value.
        // This makes the second job and an inherited then getter observable.
        let result = self.local()?;
        self.emit("op_new_object", &[Register(result), Unsigned(0)])?;
        let key = self.constant(RuntimeValue::text("value"))?;
        self.set_member((result, key), item, true)?;
        let key = self.constant(RuntimeValue::text("done"))?;
        let boolean = self.local()?;
        self.emit("op_not", &[Register(boolean), Register(done)])?;
        self.emit("op_not", &[Register(boolean), Register(boolean)])?;
        self.set_member((result, key), boolean, true)?;
        Ok(result)
    }
}
