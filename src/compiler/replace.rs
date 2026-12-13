// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust is BSD-3-Clause. Dispatch and conversion order follow WebKit
// Source/JavaScriptCore/runtime/{StringPrototype,RegExpPrototype}.cpp.
// See ../interpreter/object/regex_replace.rs for notices and COPYING.LIB.

//! Both protocols use ordinary VM calls. The string receiver remains
//! unconverted until we know that no custom @@replace will receive it.

use super::*;
use crate::interpreter::{ReplaceStep, WellKnown};
use conversion::Hint;

impl Compiler<'_> {
    fn replacement_step(&mut self, step: ReplaceStep, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::Replace(step)), args, (0, 0), false)
    }

    fn replacement_text(&mut self, input: i32) -> Result<i32> {
        let primitive = self.primitive(input, (0, 0), Hint::Source)?;
        self.emit_call(
            Callee::Host(Host::FunctionString),
            &[primitive],
            (0, 0),
            false,
        )
    }

    fn replacement_symbol(&mut self, object: i32, kind: WellKnown) -> Result<i32> {
        let key = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(kind)),
            &[],
            (0, 0),
            false,
        )?;
        self.get_member((object, key))
    }

    fn replacement_callable(&mut self, value: i32) -> Result<i32> {
        self.emit_call(Callee::Host(Host::IsCallable), &[value], (0, 0), false)
    }

    fn replacement_flags(&mut self, object: i32) -> Result<(i32, i32)> {
        let key = self.constant(RuntimeValue::text("flags"))?;
        let flags = self.regexp_flags_member((object, key), (0, 0))?;
        let flags = self.replacement_text(flags)?;
        let global = self.emit_call(Callee::Host(Host::HasGlobalFlag), &[flags], (0, 0), false)?;
        Ok((flags, global))
    }

    fn replace_all_check(&mut self, pattern: i32) -> Result<()> {
        let done = self.out.new_label();
        let validate = self.out.new_label();
        let absent = self.out.new_label();
        let matcher = self.replacement_symbol(pattern, WellKnown::Match)?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(matcher), Register(undefined)],
            absent,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(matcher)], done)?;
        self.out.branch(opcode("op_jmp"), &[], validate)?;
        self.out.bind(absent)?;
        let branded = self.emit_call(
            Callee::Host(Host::IsBuiltInRegExp),
            &[pattern],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(branded)], done)?;
        self.out.bind(validate)?;
        let (_, global) = self.replacement_flags(pattern)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(global)], done)?;
        self.throw_error(
            "TypeError",
            "String.prototype.replaceAll argument must not be a non-global regular expression",
        )?;
        self.out.bind(done)?;
        Ok(())
    }

    pub(super) fn string_replace_frame(&mut self, first: i32, all: bool) -> Result<i32> {
        let receiver = first - 1;
        let pattern = first;
        let replacement = first + 1;
        let valid = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(receiver)],
            valid,
        )?;
        self.throw_error(
            "TypeError",
            if all {
                "String.prototype.replaceAll requires |this| not to be null nor undefined"
            } else {
                "String.prototype.replace requires that |this| not be null or undefined"
            },
        )?;
        self.out.bind(valid)?;
        let default = self.out.new_label();
        let done = self.out.new_label();
        let object = self.conversion_test("op_is_object", pattern)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], default)?;
        if all {
            self.replace_all_check(pattern)?
        }
        let method = self.replacement_symbol(pattern, WellKnown::Replace)?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            default,
        )?;
        self.emit_call(
            Callee::Host(Host::CheckReplaceMethod),
            &[method],
            (0, 0),
            false,
        )?;
        // Only an unmodified local RegExp can bypass the ordinary call.
        // Coercing the input can invalidate that decision.
        let result = self.local()?;
        let ordinary = self.out.new_label();
        let fast = self.replacement_step(ReplaceStep::Fast, &[pattern, method])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(fast)], ordinary)?;
        let input = self.replacement_text(receiver)?;
        let fast = self.replacement_step(ReplaceStep::Fast, &[pattern, method])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(fast)], ordinary)?;
        let callable = self.replacement_callable(replacement)?;
        let stream = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], stream)?;
        let text = self.replacement_text(replacement)?;
        let value = self.replacement_step(ReplaceStep::FastText, &[input, pattern, text])?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(stream)?;
        let job = self.replacement_step(ReplaceStep::Stream, &[input, pattern])?;
        let next = self.out.new_label();
        let finish = self.out.new_label();
        self.out.bind(next)?;
        let found = self.replacement_step(ReplaceStep::Next, &[job])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(found)], finish)?;
        let groups = self.replacement_step(ReplaceStep::Groups, &[job])?;
        self.call_replacer(job, replacement, groups)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(finish)?;
        let value = self.replacement_step(ReplaceStep::Finish, &[job])?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(ordinary)?;
        let value = self.emit_call_with_receiver(
            Callee::Register(method),
            &[receiver, replacement],
            (0, 0),
            false,
            Some(pattern),
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(default)?;
        let input = self.replacement_text(receiver)?;
        let search = self.replacement_text(pattern)?;
        let callable = self.replacement_callable(replacement)?;
        let callback = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], callback)?;
        let text = self.replacement_text(replacement)?;
        let value = self.replacement_step(ReplaceStep::Literal(all), &[input, search, text])?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(callback)?;
        let job = self.replacement_step(ReplaceStep::Start(all), &[input, search])?;
        let next = self.out.new_label();
        let finish = self.out.new_label();
        self.out.bind(next)?;
        let position = self.replacement_step(ReplaceStep::Find, &[job])?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(position)],
            finish,
        )?;
        let answer = self.emit_call(
            Callee::Register(replacement),
            &[search, position, input],
            (0, 0),
            false,
        )?;
        let text = self.replacement_text(answer)?;
        self.replacement_step(ReplaceStep::Append, &[job, text])?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(finish)?;
        let value = self.replacement_step(ReplaceStep::Finish, &[job])?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }
}

impl Compiler<'_> {
    pub(super) fn regexp_replace_frame(&mut self, first: i32) -> Result<i32> {
        let rx = first - 1;
        let replacement = first + 1;
        let object = self.conversion_test("op_is_object", rx)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error(
            "TypeError",
            "RegExp.prototype.@@replace requires that |this| be an Object",
        )?;
        self.out.bind(valid)?;
        let input = self.replacement_text(first)?;
        let functional = self.replacement_callable(replacement)?;
        let template = self.local()?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(template, undefined)?;
        let flags = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(functional)], flags)?;
        let text = self.replacement_text(replacement)?;
        self.mov(template, text)?;
        self.out.bind(flags)?;
        let (flags, global) = self.replacement_flags(rx)?;
        let job = self.replacement_step(ReplaceStep::Begin, &[input, flags, template])?;
        self.collect_replacements(job, rx, input, global)?;

        let next = self.out.new_label();
        let builtin = self.out.new_label();
        let ready = self.out.new_label();
        let substitute = self.out.new_label();
        let finish = self.out.new_label();
        let groups = self.local()?;
        self.out.bind(next)?;
        let result = self.replacement_step(ReplaceStep::Next, &[job])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(result)], finish)?;
        let yes = self.constant(Word::TRUE)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(result), Register(yes)],
            builtin,
        )?;
        // A custom exec may reuse and mutate its result, even across calls.
        self.read_replacement_result(job, result)?;
        let value = self.iterator_member(result, "groups")?;
        self.mov(groups, value)?;
        self.out.branch(opcode("op_jmp"), &[], ready)?;
        self.out.bind(builtin)?;
        let value = self.replacement_step(ReplaceStep::Groups, &[job])?;
        self.mov(groups, value)?;
        self.out.bind(ready)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(functional)], substitute)?;
        self.call_replacer(job, replacement, groups)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(substitute)?;
        let more = self.out.new_label();
        let previous = self.local()?;
        self.mov(previous, undefined)?;
        self.out.bind(more)?;
        let name = self.replacement_step(ReplaceStep::Substitute, &[job, groups, previous])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(name)], next)?;
        let capture = self.replacement_capture(groups, name)?;
        self.mov(previous, capture)?;
        self.out.branch(opcode("op_jmp"), &[], more)?;
        self.out.bind(finish)?;
        self.replacement_step(ReplaceStep::Finish, &[job])
    }

    fn collect_replacements(&mut self, job: i32, rx: i32, input: i32, global: i32) -> Result<()> {
        let key = self.constant(RuntimeValue::text("lastIndex"))?;
        let zero = self.constant(Word::from_u32(0))?;
        let next = self.out.new_label();
        let custom = self.out.new_label();
        let advance = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(global)], next)?;
        self.set_member((rx, key), zero, false)?;
        self.out.bind(next)?;
        let exec = self.iterator_member(rx, "exec")?;
        let builtin = self.replacement_step(ReplaceStep::Builtin, &[rx, exec])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(builtin)], custom)?;
        let index = self.get_member((rx, key))?;
        let index = self.numeric_input(index)?;
        let empty = self.replacement_step(ReplaceStep::Execute, &[job, rx, index])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(empty)], done)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(global)], done)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(empty)], next)?;
        self.out.branch(opcode("op_jmp"), &[], advance)?;

        self.out.bind(custom)?;
        let result = self.emit_call_with_receiver(
            Callee::Register(exec),
            &[input],
            (0, 0),
            false,
            Some(rx),
        )?;
        let found = self.emit_call(
            Callee::Host(Host::RegExpTestResult),
            &[result],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(found)], done)?;
        self.replacement_step(ReplaceStep::Record, &[job, result])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(global)], done)?;
        let matched = self.get_member((result, zero))?;
        let matched = self.replacement_text(matched)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(matched)], next)?;
        self.out.bind(advance)?;
        let index = self.get_member((rx, key))?;
        let index = self.numeric_input(index)?;
        let index = self.replacement_step(ReplaceStep::Advance, &[job, index])?;
        self.set_member((rx, key), index, false)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(done)?;
        Ok(())
    }

    fn replacement_capture(&mut self, object: i32, key: i32) -> Result<i32> {
        let capture = self.get_member((object, key))?;
        let ready = self.out.new_label();
        let undefined = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(capture), Register(undefined)],
            ready,
        )?;
        let text = self.replacement_text(capture)?;
        self.mov(capture, text)?;
        self.out.bind(ready)?;
        Ok(capture)
    }

    fn read_replacement_result(&mut self, job: i32, result: i32) -> Result<()> {
        let length = self.array_like_length(result, (0, 0))?;
        let zero = self.constant(Word::from_u32(0))?;
        let matched = self.get_member((result, zero))?;
        let matched = self.replacement_text(matched)?;
        let position = self.iterator_member(result, "index")?;
        let position = self.numeric_input(position)?;
        let index =
            self.replacement_step(ReplaceStep::Prepare, &[job, matched, position, length])?;
        let next = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(next)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(index)], done)?;
        let value = self.replacement_capture(result, index)?;
        let updated = self.replacement_step(ReplaceStep::Capture, &[job, value])?;
        self.mov(index, updated)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(done)?;
        Ok(())
    }

    fn call_replacer(&mut self, job: i32, callback: i32, groups: i32) -> Result<()> {
        let args = self.replacement_step(ReplaceStep::Arguments, &[job, groups])?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let answer = self.emit_varargs(
            Callee::Register(callback),
            undefined,
            args,
            (0, 0),
            CallKind::Call,
        )?;
        let text = self.replacement_text(answer)?;
        self.replacement_step(ReplaceStep::Commit, &[job, text])?;
        Ok(())
    }
}
