// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `RegExp.prototype.compile` order and errors are adapted from WebKit at
// revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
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

//! Lower `RegExp.prototype.compile` into its observable steps.
//!
//! The receiver must be a real RegExp. A RegExp pattern is copied without
//! observing its `source` or `flags`, and supplying flags with it is an error.
//! Other patterns and the flags are converted with the ordinary string hint,
//! then compiled together. A failed compile leaves the receiver's matcher and
//! `lastIndex` unchanged; a successful one replaces both and returns the
//! receiver.

use super::*;

impl Compiler<'_> {
    pub(super) fn regexp_compile(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let receiver = inputs[0];
        let undefined = self.constant(RuntimeValue::Scalar(super::Word::UNDEFINED))?;
        let pattern = inputs.get(1).copied().unwrap_or(undefined);
        let flags = inputs.get(2).copied().unwrap_or(undefined);

        self.emit_call(
            Callee::Host(Host::RegExpCompileReceiver),
            &[receiver],
            call,
            false,
        )?;

        let result = self.local()?;
        let string_path = self.out.new_label();
        let done = self.out.new_label();
        let is_regex =
            self.emit_call(Callee::Host(Host::IsBuiltInRegExp), &[pattern], call, false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_regex)], string_path)?;
        let value = self.emit_call(
            Callee::Host(Host::RegExpCompileFrom),
            &[receiver, pattern, flags],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(string_path)?;
        let source = self.local()?;
        let empty = self.constant(RuntimeValue::text(""))?;
        self.mov(source, empty)?;
        let skip_source = self.out.new_label();
        let source_missing =
            self.emit_call(Callee::Host(Host::IsUndefined), &[pattern], call, false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(source_missing)], skip_source)?;
        let text = self.regexp_argument(pattern, call)?;
        self.mov(source, text)?;
        self.out.bind(skip_source)?;

        let flag_text = self.local()?;
        let empty = self.constant(RuntimeValue::text(""))?;
        self.mov(flag_text, empty)?;
        let skip_flags = self.out.new_label();
        let flags_missing =
            self.emit_call(Callee::Host(Host::IsUndefined), &[flags], call, false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(flags_missing)], skip_flags)?;
        let text = self.regexp_argument(flags, call)?;
        self.mov(flag_text, text)?;
        self.out.bind(skip_flags)?;

        let value = self.emit_call(
            Callee::Host(Host::RegExpCompileNew),
            &[receiver, source, flag_text],
            call,
            false,
        )?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
