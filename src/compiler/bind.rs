// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Bound function behavior adapted
// from WebKit Source/JavaScriptCore/runtime/FunctionPrototype.cpp.
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2022 Apple Inc. All rights reserved.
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
use super::*;
use crate::interpreter::ReflectMethod;

impl Compiler<'_> {
    pub(super) fn bind_frame(&mut self) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let callable = self.conversion_test("op_is_callable", target)?;
        let ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], ok)?;
        self.throw_error(
            "TypeError",
            "|this| is not a function inside Function.prototype.bind",
        )?;
        self.out.bind(ok)?;

        // Pinned JSC queries length and name before looking up the
        // prototype. All three operations can run arbitrary script.
        let key = self.constant(RuntimeValue::text("length"))?;
        let own = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetOwnPropertyDescriptor)),
            &[target, key],
            (0, 0),
            false,
        )?;
        let length = self.emit_call(
            Callee::Host(Host::BindDefault(false)),
            &[target],
            (0, 0),
            false,
        )?;
        let name_lookup = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(own)],
            name_lookup,
        )?;
        let actual = self.get_member((target, key))?;
        self.mov(length, actual)?;
        self.out.bind(name_lookup)?;
        let name = self.emit_call(
            Callee::Host(Host::BindDefault(true)),
            &[target],
            (0, 0),
            false,
        )?;
        let ready = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(name)], ready)?;
        let actual = self.iterator_member(target, "name")?;
        self.mov(name, actual)?;
        self.out.bind(ready)?;
        let proto = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
            &[target],
            (0, 0),
            false,
        )?;
        let tail = self.local()?;
        self.emit("op_create_rest", &[Register(tail), Unsigned(1)])?;
        let bound = self.emit_call(
            Callee::Host(Host::BindFunction),
            &[target, first, tail, length, name, proto],
            (0, 0),
            false,
        )?;
        Ok((bound, 1))
    }
}
