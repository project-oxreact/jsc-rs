// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `RegExp.prototype.test` and `RegExp.prototype.exec` dispatch order and
// errors are adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//
// That file is available under the GNU Lesser General Public License, version 2
// or later. See COPYING.LIB in this repository.
//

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

//! Lower `RegExp.prototype.test` and `RegExp.prototype.exec` into the
//! observable `RegExpExec` sequence.
//!
//! `test` requires an object receiver, converts the argument to a string, then
//! reads `exec`. A callable `exec` runs with the receiver and string; its result
//! must be null or an object. A non-callable `exec` falls back to the built-in
//! matcher, which requires a real RegExp receiver. `exec` converts its argument
//! before the built-in matcher reads `lastIndex`.
//!
//! A conversion that only the script can observe (`toString`, `valueOf` or
//! `Symbol.toPrimitive` on the argument) runs through ordinary bytecode so its
//! getter order and exceptions match the native engine. Other arguments keep
//! the intrinsic conversion, including dates, arrays and typed arrays.

use super::builtins::RegExpMethod;
use super::*;

impl Compiler<'_> {
    /// Convert a RegExp method argument with the observable `ToString`
    /// sequence, then normalize it to a string.
    pub(super) fn regexp_argument(&mut self, argument: i32, call: (usize, usize)) -> Result<i32> {
        let input = self.local()?;
        self.mov(input, argument)?;
        let needs = self.emit_call(
            Callee::Host(Host::RegExpStringNeedsConversion),
            &[argument],
            call,
            false,
        )?;
        let after_conversion = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(needs)], after_conversion)?;
        let text = self.symbol_to_string(argument, call)?;
        self.mov(input, text)?;
        self.out.bind(after_conversion)?;
        // Normalize to a string and reject symbols.
        self.emit_call(Callee::Host(Host::RegExpStringInput), &[input], call, false)
    }

    pub(super) fn regexp_test(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let receiver = inputs[0];
        let undefined = self.constant(RuntimeValue::Scalar(super::Word::UNDEFINED))?;
        let argument = inputs.get(1).copied().unwrap_or(undefined);

        let result = self.local()?;
        let direct = self.emit_call(
            Callee::Host(Host::RegExpTestDirect),
            &[receiver, argument],
            call,
            false,
        )?;
        let done = self.out.new_label();
        let slow = self.out.new_label();
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(direct)], slow)?;
        self.mov(result, direct)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(slow)?;

        self.emit_call(
            Callee::Host(Host::RegExpTestReceiver),
            &[receiver],
            call,
            false,
        )?;
        let input = self.regexp_argument(argument, call)?;

        let key = self.constant(RuntimeValue::text("exec"))?;
        let exec = self.get_member((receiver, key))?;
        let callable = self.emit_call(Callee::Host(Host::IsCallable), &[exec], call, false)?;

        let builtin = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], builtin)?;
        let skips = self.emit_call(
            Callee::Host(Host::RegExpTestSkipsExec),
            &[exec, receiver],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(skips)], builtin)?;

        let matched = self.emit_call_with_receiver(
            Callee::Register(exec),
            &[input],
            call,
            false,
            Some(receiver),
        )?;
        let value = self.emit_call(
            Callee::Host(Host::RegExpTestResult),
            &[matched],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(builtin)?;
        let value = self.emit_call(
            Callee::Host(Host::RegExpTestBuiltin),
            &[receiver, input],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }

    pub(super) fn regexp_exec(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let receiver = inputs[0];
        let undefined = self.constant(RuntimeValue::Scalar(super::Word::UNDEFINED))?;
        let argument = inputs.get(1).copied().unwrap_or(undefined);
        // ToString precedes the built-in matcher's `lastIndex` read.
        let input = self.regexp_argument(argument, call)?;
        self.emit_call(
            Callee::Host(Host::RegExpMethod(RegExpMethod::Exec)),
            &[receiver, input],
            call,
            false,
        )
    }
}
