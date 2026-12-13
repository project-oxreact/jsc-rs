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
        let result = self.emit_call_with_receiver(
            Callee::Register(method),
            &[receiver, replacement],
            (0, 0),
            false,
            Some(pattern),
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(default)?;
        let input = self.replacement_text(receiver)?;
        let literal = self.out.new_label();
        let regex = self.emit_call(
            Callee::Host(Host::IsBuiltInRegExp),
            &[pattern],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(regex)], literal)?;
        let shadowed = self.emit_call(
            Callee::Host(Host::SymbolHasMethod(WellKnown::Replace)),
            &[pattern],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(shadowed)], literal)?;
        let callable = self.replacement_callable(replacement)?;
        let string = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], string)?;
        self.replacement_step(ReplaceStep::Literal(all), &[input, pattern, replacement])?;
        self.out.bind(string)?;
        let text = self.replacement_text(replacement)?;
        let value = self.replacement_step(ReplaceStep::Literal(all), &[input, pattern, text])?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(literal)?;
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
