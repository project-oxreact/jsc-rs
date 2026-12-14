// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
// For JSRegExpStringIterator.cpp see the BSD-2-Clause notice in
// ../interpreter/object/regex_match_all.rs.
// Original Rust is BSD-3-Clause. The algorithms and diagnostics are
// adapted from WebKit Source/JavaScriptCore/runtime. See COPYING.LIB.

// RegExpPrototype.cpp
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2021 Apple Inc. All rights reserved.
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

// StringPrototype.cpp
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2024 Apple Inc. All rights reserved.
 *  Copyright (C) 2009 Torch Mobile, Inc.
 *  Copyright (C) 2015 Jordan Harband (ljharb@gmail.com)
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

// RegExpConstructor.cpp
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2019 Apple Inc. All rights reserved.
 *  Copyright (C) 2009 Torch Mobile, Inc.
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

//! Observable protocol steps run in strict VM frames. Never hold a matcher
//! borrow while calling user code or coercing a value returned by a getter.

use super::*;
use interpreter::{ObjectMethod, RegexStep, WellKnown};

/// How `RegExp` was reached, which decides the identity check and whether
/// new.target chooses the prototype.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RegExpForm {
    Call,
    Construct,
    Derived,
}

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
            if kind == WellKnown::Split {
                "String.prototype.split requires that |this| not be null or undefined"
            } else if kind == WellKnown::MatchAll {
                "String.prototype.matchAll requires |this| not to be null nor undefined"
            } else if kind == WellKnown::Match {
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
        if kind == WellKnown::MatchAll {
            self.match_all_global_check(first)?;
        }
        let method = self.protocol_member(first, kind)?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            default,
        )?;
        let result = if kind == WellKnown::Split {
            self.emit_call(
                Callee::Host(Host::CheckSplitMethod),
                &[method],
                (0, 0),
                false,
            )?;
            self.emit_call_with_receiver(
                Callee::Register(method),
                &[receiver, first + 1],
                (0, 0),
                false,
                Some(first),
            )?
        } else {
            self.call_pattern(first, method, &[receiver])?
        };
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(default)?;
        let input = self.protocol_text(receiver)?;
        if kind == WellKnown::Split {
            let limit = self.split_limit(first + 1)?;
            let sep = self.snapshot(first)?;
            let ready = self.out.new_label();
            let missing = self.constant(Word::UNDEFINED)?;
            self.out.branch(
                opcode("op_jstricteq"),
                &[Register(sep), Register(missing)],
                ready,
            )?;
            let text = self.protocol_text(first)?;
            self.mov(sep, text)?;
            self.out.bind(ready)?;
            let parts = self.regex_step(RegexStep::Split, &[input, sep, limit])?;
            self.mov(result, parts)?;
            self.out.bind(done)?;
            return Ok(result);
        }
        let pattern = self.snapshot(first)?;
        let create = self.out.new_label();
        // RegExpCreate uses ToString even for a branded object when
        // GetMethod found a nullish override.
        let missing = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(first), Register(missing)],
            create,
        )?;
        let text = self.protocol_text(first)?;
        self.mov(pattern, text)?;
        self.out.bind(create)?;
        let flags = if kind == WellKnown::MatchAll {
            self.constant(RuntimeValue::text("g"))?
        } else {
            missing
        };
        let regex = self.emit_call(
            Callee::Host(Host::RegExpConstructor),
            &[pattern, flags],
            (0, 0),
            true,
        )?;
        let method = self.protocol_member(regex, kind)?;
        let answer = self.call_pattern(regex, method, &[input])?;
        self.mov(result, answer)?;
        self.out.bind(done)?;
        Ok(result)
    }

    // IsRegExp falls back to the internal brand only for undefined.
    // The String method validates flags before GetMethod. The RegExp
    // method subsequently reads flags again after SpeciesConstructor.
    fn match_all_global_check(&mut self, pattern: i32) -> Result<()> {
        let done = self.out.new_label();
        let check = self.out.new_label();
        let value = self.protocol_member(pattern, WellKnown::Match)?;
        let missing = self.constant(Word::UNDEFINED)?;
        let is_regex = self.snapshot(value)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(value), Register(missing)],
            check,
        )?;
        let branded = self.emit_call(
            Callee::Host(Host::IsBuiltInRegExp),
            &[pattern],
            (0, 0),
            false,
        )?;
        self.mov(is_regex, branded)?;
        self.out.bind(check)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_regex)], done)?;
        let flags = self.protocol_flags(pattern)?;
        let global = self.emit_call(Callee::Host(Host::HasGlobalFlag), &[flags], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(global)], done)?;
        self.throw_error(
            "TypeError",
            "String.prototype.matchAll argument must not be a non-global regular expression",
        )?;
        self.out.bind(done)?;
        Ok(())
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
        // After the observable reset, a pristine native exec cannot run
        // script. Consume just capture zero, retaining a VM budget check
        // on every iteration, including empty matches.
        let input = self.regex_step(RegexStep::FlatInput, &[input])?;
        let native = self.regex_step(RegexStep::NativeExec, &[rx])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(native)], next)?;
        let fast = self.out.new_label();
        self.out.bind(fast)?;
        let text = self.regex_step(RegexStep::MatchText, &[rx, input, unicode])?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(text)], finish)?;
        self.set_member((array, count), text, true)?;
        self.emit("op_inc", &[Register(count), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], fast)?;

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

    // RegExp string iterators have no executing lock. A nested next can
    // finish the iterator. Never restore a stale done flag on return.
    pub(super) fn regexp_string_next_frame(&mut self, iterator: i32) -> Result<i32> {
        let answer = self.regex_step(RegexStep::IteratorStart, &[iterator])?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(answer)], done)?;
        let matcher = self.regex_step(RegexStep::IteratorMatcher, &[iterator])?;
        let input = self.regex_step(RegexStep::IteratorInput, &[iterator])?;
        let (result, found) = self.protocol_exec(matcher, input)?;
        let complete = self.out.new_label();
        let emit = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(found)], complete)?;
        let global = self.regex_step(RegexStep::IteratorGlobal, &[iterator])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(global)], complete)?;
        let zero = self.constant(Word::from_i32(0))?;
        let value = self.get_member((result, zero))?;
        let text = self.protocol_text(value)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(text)], emit)?;
        let key = self.constant(RuntimeValue::text("lastIndex"))?;
        let index = self.get_member((matcher, key))?;
        let index = self.numeric_input(index)?;
        let unicode = self.regex_step(RegexStep::IteratorUnicode, &[iterator])?;
        let next = self.regex_step(RegexStep::Advance, &[input, index, unicode])?;
        self.set_member((matcher, key), next, false)?;
        self.out.branch(opcode("op_jmp"), &[], emit)?;
        self.out.bind(complete)?;
        self.regex_step(RegexStep::IteratorDone, &[iterator])?;
        self.out.bind(emit)?;
        let item = self.regex_step(RegexStep::IteratorYield, &[result])?;
        self.mov(answer, item)?;
        self.out.bind(done)?;
        Ok(answer)
    }

    fn split_limit(&mut self, value: i32) -> Result<i32> {
        let max = self.constant(Word::from_u32(u32::MAX))?;
        let limit = self.snapshot(max)?;
        let missing = self.constant(Word::UNDEFINED)?;
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(value), Register(missing)],
            done,
        )?;
        let number = self.numeric_input(value)?;
        let converted = self.regex_step(RegexStep::Limit, &[number])?;
        self.mov(limit, converted)?;
        self.out.bind(done)?;
        Ok(limit)
    }

    fn optional_regexp_text(&mut self, value: i32) -> Result<i32> {
        let text = self.snapshot(value)?;
        let missing = self.constant(Word::UNDEFINED)?;
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(value), Register(missing)],
            done,
        )?;
        let converted = self.protocol_text(value)?;
        self.mov(text, converted)?;
        self.out.bind(done)?;
        Ok(text)
    }

    /// `RegExp` with an object argument, or a new.target of its own, in JSC's
    /// `constructRegExp` order: IsRegExp, then for a plain call the
    /// `constructor` check, then the matcher or `source` and `flags`.
    ///
    /// A subclass used as its own species must receive a branded object
    /// whose prototype supplies the subclass exec. For a branded pattern
    /// JSC snapshots its matcher before looking up new.target.prototype.
    pub(super) fn regexp_constructor_frame(&mut self, first: i32, form: RegExpForm) -> Result<i32> {
        let target = first - 1;
        let source = self.snapshot(first)?;
        let flags = self.snapshot(first + 1)?;
        let result = self.local()?;
        let prototype = self.local()?;
        let ordinary = self.out.new_label();
        let fake = self.out.new_label();
        let install = self.out.new_label();
        let done = self.out.new_label();
        let missing = self.constant(Word::UNDEFINED)?;
        let object = self.conversion_test("op_is_object", first)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], ordinary)?;
        let matcher = self.protocol_member(first, WellKnown::Match)?;
        let branded =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[first], (0, 0), false)?;
        if form == RegExpForm::Call {
            let construct = self.out.new_label();
            let decided = self.out.new_label();
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(flags), Register(missing)],
                construct,
            )?;
            // IsRegExp: a defined @@match decides, else the matcher does.
            let is_regexp = self.snapshot(matcher)?;
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(matcher), Register(missing)],
                decided,
            )?;
            self.mov(is_regexp, branded)?;
            self.out.bind(decided)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(is_regexp)], construct)?;
            let constructor = self.iterator_member(first, "constructor")?;
            let callee = self.snapshot(interpreter::CALLEE as i32)?;
            self.out.branch(
                opcode("op_jnstricteq"),
                &[Register(constructor), Register(callee)],
                construct,
            )?;
            self.mov(result, first)?;
            self.out.branch(opcode("op_jmp"), &[], done)?;
            self.out.bind(construct)?;
        }
        self.out
            .branch(opcode("op_jfalse"), &[Register(branded)], fake)?;
        let snapshot = self.regex_step(RegexStep::Construct, &[first, missing])?;
        if form == RegExpForm::Derived {
            let parent = self.iterator_member(target, "prototype")?;
            self.mov(prototype, parent)?;
        }
        self.mov(result, snapshot)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(flags), Register(missing)],
            install,
        )?;
        let converted = self.protocol_text(flags)?;
        let copy = self.regex_step(RegexStep::Construct, &[snapshot, converted])?;
        self.mov(result, copy)?;
        self.out.branch(opcode("op_jmp"), &[], install)?;
        self.out.bind(fake)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(matcher)], ordinary)?;
        let value = self.iterator_member(first, "source")?;
        self.mov(source, value)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(flags), Register(missing)],
            ordinary,
        )?;
        let key = self.constant(RuntimeValue::text("flags"))?;
        let value = self.regexp_flags_member((first, key), (0, 0))?;
        self.mov(flags, value)?;
        self.out.bind(ordinary)?;
        let pattern = self.optional_regexp_text(source)?;
        let options = self.optional_regexp_text(flags)?;
        let fresh = self.regex_step(RegexStep::Construct, &[pattern, options])?;
        self.mov(result, fresh)?;
        if form == RegExpForm::Derived {
            let parent = self.iterator_member(target, "prototype")?;
            self.mov(prototype, parent)?;
        }
        self.out.bind(install)?;
        if form == RegExpForm::Derived {
            let installed =
                self.regex_step(RegexStep::SetPrototype, &[result, target, prototype])?;
            self.mov(result, installed)?;
        }
        self.out.bind(done)?;
        Ok(result)
    }

    fn protocol_species(&mut self, rx: i32, intrinsic: i32) -> Result<i32> {
        let species = self.snapshot(intrinsic)?;
        let ready = self.out.new_label();
        let ctor = self.iterator_member(rx, "constructor")?;
        let missing = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(ctor), Register(missing)],
            ready,
        )?;
        let object = self.conversion_test("op_is_object", ctor)?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], valid)?;
        self.throw_error(
            "TypeError",
            "|this|.constructor is not an Object or undefined",
        )?;
        self.out.bind(valid)?;
        let value = self.protocol_member(ctor, WellKnown::Species)?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(value)], ready)?;
        self.regex_step(RegexStep::CheckSpecies, &[value])?;
        self.mov(species, value)?;
        self.out.bind(ready)?;
        Ok(species)
    }

    // The intrinsic RegExp constructor runs IsRegExp even on branded
    // patterns, then uses the internal pattern or reads a custom source.
    fn protocol_construct(
        &mut self,
        species: i32,
        intrinsic: i32,
        rx: i32,
        flags: i32,
    ) -> Result<i32> {
        let custom = self.out.new_label();
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(species), Register(intrinsic)],
            custom,
        )?;
        let pattern = self.snapshot(rx)?;
        let matcher = self.protocol_member(rx, WellKnown::Match)?;
        let branded = self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[rx], (0, 0), false)?;
        let create = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(branded)], create)?;
        let convert = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(matcher)], convert)?;
        let source = self.iterator_member(rx, "source")?;
        self.mov(pattern, source)?;
        let missing = self.constant(Word::UNDEFINED)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(source), Register(missing)],
            create,
        )?;
        self.out.bind(convert)?;
        let text = self.protocol_text(pattern)?;
        self.mov(pattern, text)?;
        self.out.bind(create)?;
        let result = self.regex_step(RegexStep::Construct, &[pattern, flags])?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(custom)?;
        let splitter = self.emit_call_with_receiver(
            Callee::Register(species),
            &[rx, flags],
            (0, 0),
            true,
            Some(species),
        )?;
        self.mov(result, splitter)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn regexp_match_all_frame(&mut self, first: i32) -> Result<i32> {
        let rx = first - 1;
        let input = self.protocol_input(
            first,
            "RegExp.prototype.@@matchAll requires that |this| be an Object",
        )?;
        let intrinsic = self.emit_call(Callee::Host(Host::RegExpValue), &[], (0, 0), false)?;
        let species = self.protocol_species(rx, intrinsic)?;
        let flags = self.protocol_flags(rx)?;
        let matcher = self.protocol_construct(species, intrinsic, rx, flags)?;
        let key = self.constant(RuntimeValue::text("lastIndex"))?;
        let index = self.get_member((rx, key))?;
        let index = self.numeric_input(index)?;
        let length = self.regex_step(RegexStep::Length, &[index])?;
        self.set_member((matcher, key), length, false)?;
        let global = self.emit_call(Callee::Host(Host::HasGlobalFlag), &[flags], (0, 0), false)?;
        let unicode = self.regex_step(RegexStep::Unicode, &[flags])?;
        self.regex_step(
            RegexStep::IteratorCreate,
            &[matcher, input, global, unicode],
        )
    }

    pub(super) fn regexp_split_frame(&mut self, first: i32) -> Result<i32> {
        let rx = first - 1;
        let input = self.protocol_input(
            first,
            "RegExp.prototype.@@split requires that |this| be an Object",
        )?;
        let intrinsic = self.emit_call(Callee::Host(Host::RegExpValue), &[], (0, 0), false)?;
        let species = self.protocol_species(rx, intrinsic)?;
        let flags = self.protocol_flags(rx)?;
        let unicode = self.regex_step(RegexStep::Unicode, &[flags])?;
        let sticky = self.regex_step(RegexStep::Sticky, &[flags])?;
        let splitter = self.protocol_construct(species, intrinsic, rx, sticky)?;
        let limit = self.split_limit(first + 1)?;

        // Only a fresh, unexposed clone can elide lastIndex writes.
        // Even a limit conversion may have changed RegExp.prototype.exec.
        let slow = self.out.new_label();
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(species), Register(intrinsic)],
            slow,
        )?;
        let fast = self.regex_step(RegexStep::NativeExec, &[splitter])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(fast)], slow)?;
        let array = self.regex_step(RegexStep::Split, &[input, splitter, limit])?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(slow)?;
        let zero = self.constant(Word::from_i32(0))?;
        self.emit("op_new_array_with_size", &[Register(array), Register(zero)])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(limit)], done)?;
        // Share one UTF-16 view across repeated advances and slices.
        let input = self.regex_step(RegexStep::FlatInput, &[input])?;
        let size = self.iterator_member(input, "length")?;
        let nonempty = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(size)], nonempty)?;
        let (_, found) = self.protocol_exec(splitter, input)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(found)], done)?;
        self.set_member((array, zero), input, true)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(nonempty)?;
        let key = self.constant(RuntimeValue::text("lastIndex"))?;
        let count = self.snapshot(zero)?;
        let start = self.snapshot(zero)?;
        let search = self.snapshot(zero)?;
        let next = self.out.new_label();
        let advance = self.out.new_label();
        let tail = self.out.new_label();
        self.out.bind(next)?;
        let more = self.binary(BinaryOp::Lt, search, size, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], tail)?;
        self.set_member((splitter, key), search, false)?;
        let (result, found) = self.protocol_exec(splitter, input)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(found)], advance)?;
        let index = self.get_member((splitter, key))?;
        let index = self.numeric_input(index)?;
        let end = self.regex_step(RegexStep::Length, &[index, size])?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(end), Register(start)],
            advance,
        )?;
        let prefix = self.regex_step(RegexStep::Slice, &[input, start, search])?;
        self.set_member((array, count), prefix, true)?;
        self.emit("op_inc", &[Register(count), Unsigned(0)])?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(count), Register(limit)],
            done,
        )?;
        self.mov(start, end)?;

        // Read captures lazily. A limit hit must not touch the next getter.
        let length = self.iterator_member(result, "length")?;
        let length = self.numeric_input(length)?;
        let length = self.regex_step(RegexStep::Length, &[length])?;
        let one = self.constant(Word::from_i32(1))?;
        let i = self.snapshot(one)?;
        let capture = self.out.new_label();
        let resume = self.out.new_label();
        self.out.bind(capture)?;
        let more = self.binary(BinaryOp::Lt, i, length, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], resume)?;
        let value = self.get_member((result, i))?;
        self.set_member((array, count), value, true)?;
        self.emit("op_inc", &[Register(count), Unsigned(0)])?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(count), Register(limit)],
            done,
        )?;
        self.emit("op_inc", &[Register(i), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], capture)?;
        self.out.bind(resume)?;
        self.mov(search, start)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(advance)?;
        let advanced = self.regex_step(RegexStep::Advance, &[input, search, unicode])?;
        self.mov(search, advanced)?;
        self.out.branch(opcode("op_jmp"), &[], next)?;
        self.out.bind(tail)?;
        let suffix = self.regex_step(RegexStep::Slice, &[input, start, size])?;
        self.set_member((array, count), suffix, true)?;
        self.out.bind(done)?;
        Ok(array)
    }
}
