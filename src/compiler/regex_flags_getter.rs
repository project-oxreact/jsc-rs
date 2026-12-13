// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `RegExp.prototype.flags` getter order is adapted from WebKit at revision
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

//! Lower the generic `RegExp.prototype.flags` getter.
//!
//! The getter accepts any object receiver and reads `hasIndices`, `global`,
//! `ignoreCase`, `multiline`, `dotAll`, `unicode`, `unicodeSets` and `sticky` in
//! that order. Each read is an ordinary `Get`, so a script getter resumes in
//! its own frame and proxy traps run before the next name is considered. The
//! eight results are converted to one flags string only after all reads finish.

use super::*;

const FLAG_NAMES: [&str; 8] = [
    "hasIndices",
    "global",
    "ignoreCase",
    "multiline",
    "dotAll",
    "unicode",
    "unicodeSets",
    "sticky",
];

impl Compiler<'_> {
    /// The generic algorithm with `inputs[0]` as the receiver.
    pub(super) fn regexp_flags_getter(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(RuntimeValue::Scalar(super::Word::UNDEFINED))?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        self.emit_call(
            Callee::Host(Host::RegExpFlagsReceiver),
            &[receiver],
            call,
            false,
        )?;
        let mut values = Vec::with_capacity(FLAG_NAMES.len());
        for name in FLAG_NAMES {
            let key = self.constant(RuntimeValue::text(name))?;
            values.push(self.get_member((receiver, key))?);
        }
        self.emit_call(Callee::Host(Host::RegExpFlagsJoin), &values, call, false)
    }

    /// A `flags` property read. The primordial accessor is lowered so its
    /// reads stay observable; any other resolved property uses normal dispatch.
    pub(super) fn regexp_flags_member(
        &mut self,
        (base, key): (i32, i32),
        call: (usize, usize),
    ) -> Result<i32> {
        let result = self.local()?;
        let normal = self.out.new_label();
        let done = self.out.new_label();
        let special = self.emit_call(
            Callee::Host(Host::HasPrimordialFlagsGetter),
            &[base],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(special)], normal)?;
        let value = self.regexp_flags_getter(&[base], call)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(normal)?;
        let value = self.get_member((base, key))?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(result)
    }
}
