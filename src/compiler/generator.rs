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
        if self.async_generator {
            self.emit_await(dst)?;
        }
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

impl Compiler<'_> {
    pub(super) fn delegate_yield(&mut self, source: i32, call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let value = self.snapshot(undefined)?;
        let intrinsic = self.emit_call(
            Callee::Host(Host::IntrinsicDelegate),
            &[source],
            call,
            false,
        )?;
        let fallback = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(intrinsic)], fallback)?;

        let (iterator, next) = self.script_iterator(source, call)?;
        let step = self.out.new_label();
        let exit = self.out.new_label();
        let inspect = self.out.new_label();
        let emit = self.out.new_label();
        let throwing = self.out.new_label();
        let result = self.local()?;
        // The first next receives one argument (undefined). Later calls
        // forward the value sent to the yield* expression.
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(emit)?;
        self.emit("op_loop_hint", &[])?;
        let mode = self.suspend_yield(value)?;
        self.resume_branch(mode, ResumeMode::Next, step)?;
        self.resume_branch(mode, ResumeMode::Return, exit)?;

        let throw = self.iterator_member(iterator, "throw")?;
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(throw)],
            throwing,
        )?;
        self.close_iterator(iterator, call)?;
        self.iterator_error(MISSING_THROW, call)?;
        self.out.bind(throwing)?;
        let thrown = self.iterator_call(iterator, throw, &[value], call)?;
        self.mov(result, thrown)?;
        self.out.branch(opcode("op_jmp"), &[], inspect)?;

        // An unfinished return (e.g. a delegate yielding in finally)
        // suspends again. Only a completed return unwinds this generator.
        self.out.bind(exit)?;
        let returning = self.out.new_label();
        let close = self.iterator_member(iterator, "return")?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(close)],
            returning,
        )?;
        let returned = self.iterator_call(iterator, close, &[value], call)?;
        let complete = self.iterator_member(returned, "done")?;
        let item = self.iterator_member(returned, "value")?;
        self.mov(value, item)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(complete)], emit)?;
        self.out.bind(returning)?;
        self.transfer(finally::Transfer::Return(value))?;

        self.out.bind(step)?;
        let advanced = self.iterator_call(iterator, next, &[value], call)?;
        self.mov(result, advanced)?;
        self.out.bind(inspect)?;
        let complete = self.iterator_member(result, "done")?;
        let item = self.iterator_member(result, "value")?;
        self.mov(value, item)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(complete)], emit)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Strings and unmodified typed arrays / arguments have only an
        // intrinsic cursor. They have neither a return nor a throw hook.
        self.out.bind(fallback)?;
        let iter = self.open_iterator(source, true)?;
        let advance = self.out.new_label();
        self.out.bind(advance)?;
        self.iterator_next(&iter)?;
        self.mov(value, undefined)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(iter.done)], done)?;
        self.mov(value, iter.item)?;
        let mode = self.suspend_yield(value)?;
        self.resume_branch(mode, ResumeMode::Next, advance)?;
        self.resume_branch(mode, ResumeMode::Return, returning)?;
        self.iterator_error(MISSING_THROW, call)?;
        self.out.bind(done)?;
        Ok(value)
    }
}
