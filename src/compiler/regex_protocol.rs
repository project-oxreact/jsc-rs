// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust is BSD-3-Clause. The algorithms and diagnostic strings
// follow WebKit Source/JavaScriptCore/runtime/{RegExpPrototype,StringPrototype}.cpp.
// See ../interpreter/object/regex_replace.rs for notices and COPYING.LIB.

//! Observable protocol steps run in strict VM frames. Never hold a matcher
//! borrow while calling user code or coercing a value returned by a getter.

use super::*;
use interpreter::{ObjectMethod, RegexStep, WellKnown};

impl Compiler<'_> {
    fn regex_step(&mut self, step: RegexStep, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::RegexStep(step)), args, (0, 0), false)
    }

    fn protocol_flags(&mut self, rx: i32) -> Result<i32> {
        let key = self.constant(RuntimeValue::text("flags"))?;
        let flags = self.regexp_flags_member((rx, key), (0, 0))?;
        self.protocol_text(flags)
    }

    fn protocol_text(&mut self, value: i32) -> Result<i32> {
        let primitive = self.primitive(value, (0, 0), conversion::Hint::Source)?;
        self.emit_call(
            Callee::Host(Host::FunctionString),
            &[primitive],
            (0, 0),
            false,
        )
    }

    fn protocol_member(&mut self, object: i32, key: WellKnown) -> Result<i32> {
        let key = self.emit_call(Callee::Host(Host::WellKnownSymbol(key)), &[], (0, 0), false)?;
        self.get_member((object, key))
    }

    fn call_pattern(&mut self, pattern: i32, method: i32, args: &[i32]) -> Result<i32> {
        self.emit_call(
            Callee::Host(Host::CheckSymbolMethod),
            &[method],
            (0, 0),
            false,
        )?;
        self.emit_call_with_receiver(Callee::Register(method), args, (0, 0), false, Some(pattern))
    }

    // GetMethod precedes conversion of the receiver. RegExpCreate must
    // allocate a fresh pattern and look up its protocol method again.
    pub(super) fn string_pattern_frame(&mut self, first: i32, kind: WellKnown) -> Result<i32> {
        let receiver = first - 1;
        let valid = self.out.new_label();
        self.out.branch(
            opcode("op_jnundefined_or_null"),
            &[Register(receiver)],
            valid,
        )?;
        self.throw_error(
            "TypeError",
            if kind == WellKnown::Match {
                "String.prototype.match requires that |this| not be null or undefined"
            } else {
                "String.prototype.search requires that |this| not be null or undefined"
            },
        )?;
        self.out.bind(valid)?;
        let default = self.out.new_label();
        let done = self.out.new_label();
        let object = self.conversion_test("op_is_object", first)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], default)?;
        let method = self.protocol_member(first, kind)?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            default,
        )?;
        let result = self.call_pattern(first, method, &[receiver])?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(default)?;
        let input = self.protocol_text(receiver)?;
        let pattern = self.snapshot(first)?;
        let create = self.out.new_label();
        let branded =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[first], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(branded)], create)?;
        let missing = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(first), Register(missing)],
            create,
        )?;
        let text = self.protocol_text(first)?;
        self.mov(pattern, text)?;
        self.out.bind(create)?;
        let regex = self.emit_call(
            Callee::Host(Host::RegExpConstructor),
            &[pattern],
            (0, 0),
            true,
        )?;
        let method = self.protocol_member(regex, kind)?;
        let answer = self.call_pattern(regex, method, &[input])?;
        self.mov(result, answer)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn protocol_input(&mut self, first: i32, message: &str) -> Result<i32> {
        let object = self.conversion_test("op_is_object", first - 1)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error("TypeError", message)?;
        self.out.bind(valid)?;
        self.protocol_text(first)
    }

    // RegExpExec returns the actual result, including an arbitrary object
    // from a custom exec. Non-callable exec falls back to the native matcher.
    fn protocol_exec(&mut self, rx: i32, input: i32) -> Result<(i32, i32)> {
        let exec = self.iterator_member(rx, "exec")?;
        let callable = self.emit_call(Callee::Host(Host::IsCallable), &[exec], (0, 0), false)?;
        let builtin = self.out.new_label();
        let validate = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], builtin)?;
        let result = self.emit_call_with_receiver(
            Callee::Register(exec),
            &[input],
            (0, 0),
            false,
            Some(rx),
        )?;
        self.out.branch(opcode("op_jmp"), &[], validate)?;
        self.out.bind(builtin)?;
        self.emit_call(Callee::Host(Host::RegExpExecReceiver), &[rx], (0, 0), false)?;
        let value = self.protocol_builtin(rx, input)?;
        self.mov(result, value)?;
        self.out.bind(validate)?;
        let found = self.emit_call(
            Callee::Host(Host::RegExpTestResult),
            &[result],
            (0, 0),
            false,
        )?;
        Ok((result, found))
    }

    // ToLength can call script and even recompile the receiver. Only
    // borrow the active matcher once all such conversions have completed.
    pub(super) fn protocol_builtin(&mut self, rx: i32, input: i32) -> Result<i32> {
        let index = self.iterator_member(rx, "lastIndex")?;
        let index = self.numeric_input(index)?;
        self.regex_step(RegexStep::Exec, &[rx, input, index])
    }

    pub(super) fn builtin_exec_frame(&mut self, first: i32) -> Result<i32> {
        let input = self.protocol_text(first)?;
        self.protocol_builtin(first - 1, input)
    }

    fn restore_index(&mut self, rx: i32, key: i32, current: i32, wanted: i32) -> Result<()> {
        // SameValue distinguishes -0 from +0 and compares NaN equal to itself.
        let same = self.emit_call(
            Callee::Host(Host::Object(ObjectMethod::Is)),
            &[current, wanted],
            (0, 0),
            false,
        )?;
        let skip = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(same)], skip)?;
        self.set_member((rx, key), wanted, false)?;
        self.out.bind(skip)?;
        Ok(())
    }

    pub(super) fn regexp_search_frame(&mut self, first: i32) -> Result<i32> {
        let rx = first - 1;
        let input = self.protocol_input(
            first,
            "RegExp.prototype.@@search requires that |this| be an Object",
        )?;
        let key = self.constant(RuntimeValue::text("lastIndex"))?;
        let saved = self.get_member((rx, key))?;
        let zero = self.constant(Word::from_i32(0))?;
        self.restore_index(rx, key, saved, zero)?;
        let (result, found) = self.protocol_exec(rx, input)?;
        // Restoration only follows normal completion, before Get(index).
        let current = self.get_member((rx, key))?;
        self.restore_index(rx, key, current, saved)?;
        let done = self.out.new_label();
        let missing = self.constant(Word::from_i32(-1))?;
        let answer = self.snapshot(missing)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(found)], done)?;
        let index = self.iterator_member(result, "index")?;
        self.mov(answer, index)?;
        self.out.bind(done)?;
        Ok(answer)
    }

    pub(super) fn regexp_match_frame(&mut self, first: i32) -> Result<i32> {
        let rx = first - 1;
        let input = self.protocol_input(
            first,
            "RegExp.prototype.@@match requires that |this| be an Object",
        )?;
        let flags = self.protocol_flags(rx)?;
        let global = self.emit_call(Callee::Host(Host::HasGlobalFlag), &[flags], (0, 0), false)?;
        let all = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(global)], all)?;
        let (answer, _) = self.protocol_exec(rx, input)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(all)?;
        let unicode = self.regex_step(RegexStep::Unicode, &[flags])?;
        let key = self.constant(RuntimeValue::text("lastIndex"))?;
        let zero = self.constant(Word::from_u32(0))?;
        self.set_member((rx, key), zero, false)?;
        let count = self.snapshot(zero)?;
        let array = self.local()?;
        self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
        let next = self.out.new_label();
        let finish = self.out.new_label();
        self.out.bind(next)?;
        let (result, found) = self.protocol_exec(rx, input)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(found)], finish)?;
        let item = self.get_member((result, zero))?;
        let text = self.protocol_text(item)?;
        self.set_member((array, count), text, true)?;
        self.emit("op_inc", &[Register(count), Unsigned(0)])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(text)], next)?;
        let index = self.get_member((rx, key))?;
        let index = self.numeric_input(index)?;
        let advanced = self.regex_step(RegexStep::Advance, &[input, index, unicode])?;
        self.set_member((rx, key), advanced, false)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(finish)?;
        let null = self.constant(Word::NULL)?;
        self.mov(answer, null)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(count)], done)?;
        self.mov(answer, array)?;
        self.out.bind(done)?;
        Ok(answer)
    }
}
