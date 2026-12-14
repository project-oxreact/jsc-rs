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
        let length = self.local()?;
        let empty = self.constant(Word::UNDEFINED)?;
        self.mov(length, empty)?;
        let name_lookup = self.out.new_label();
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(own)],
            name_lookup,
        )?;
        let actual = self.get_member((target, key))?;
        self.mov(length, actual)?;
        self.out.bind(name_lookup)?;
        let name = self.iterator_member(target, "name")?;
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
impl Compiler<'_> {
    // OrdinaryHasInstance of a bound function delegates to InstanceofOperator
    // on its target. The same frame observes a custom `Symbol.hasInstance`
    // hook on a plain function or an ordinary object. Perform the transition
    // as a loop even for deep chains.
    pub(super) fn instance_frame(&mut self, ordinary: bool) -> Result<(i32, usize)> {
        let value = FIRST_ARGUMENT as i32;
        let target = self.snapshot(value - 1)?;
        let no = self.out.new_label();
        let lookup = self.out.new_label();
        let default_test = self.out.new_label();
        let inspect = self.out.new_label();
        let class_test = self.out.new_label();
        let ordinary_class = self.out.new_label();
        let symbol = self.emit_call(
            Callee::Host(Host::WellKnownSymbol(interpreter::WellKnown::HasInstance)),
            &[],
            (0, 0),
            false,
        )?;
        if ordinary {
            self.out.branch(opcode("op_jmp"), &[], default_test)?;
        }
        self.out.bind(lookup)?;
        let method = self.get_member((target, symbol))?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(method)],
            class_test,
        )?;
        // GetMethod rejects a non-callable hook before attempting a call.
        let callable = self.conversion_test("op_is_callable", method)?;
        let invoke = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], invoke)?;
        if ordinary {
            self.throw_error(
                "TypeError",
                "function [Symbol.hasInstance] is not a function, undefined, or null",
            )?;
        } else {
            self.emit_call(
                Callee::Host(Host::InstanceofHookNotCallable),
                &[],
                (0, 0),
                false,
            )?;
        }
        self.out.bind(invoke)?;
        let builtin = self.emit_call(
            Callee::Host(Host::IsOrdinaryInstance),
            &[method],
            (0, 0),
            false,
        )?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(builtin)], default_test)?;
        let result = self.emit_call_with_receiver(
            Callee::Register(method),
            &[value],
            (0, 0),
            false,
            Some(target),
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(result)], no)?;
        let yes = self.constant(Word::TRUE)?;
        self.emit("op_ret", &[Register(yes)])?;
        // A C class object has no `@@hasInstance` property of its own.
        self.out.bind(class_test)?;
        let hook = self.emit_call(
            Callee::Host(Host::ClassInstanceHook),
            &[target],
            (0, 0),
            false,
        )?;
        self.out.branch(
            opcode("op_jundefined_or_null"),
            &[Register(hook)],
            default_test,
        )?;
        let callable = self.conversion_test("op_is_callable", hook)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(callable)], ordinary_class)?;
        let answer = self.emit_call_with_receiver(
            Callee::Register(hook),
            &[value],
            (0, 0),
            false,
            Some(target),
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(answer)], no)?;
        self.emit("op_ret", &[Register(yes)])?;
        self.out.bind(default_test)?;
        let callable = self.conversion_test("op_is_callable", target)?;
        if ordinary {
            self.out
                .branch(opcode("op_jfalse"), &[Register(callable)], no)?;
        } else {
            let callable_target = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(callable)], callable_target)?;
            self.emit_call(
                Callee::Host(Host::InstanceofNotCallable),
                &[],
                (0, 0),
                false,
            )?;
            self.out.bind(callable_target)?;
        }
        let next = self.emit_call(Callee::Host(Host::BoundTarget), &[target], (0, 0), false)?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(next)], inspect)?;
        self.mov(target, next)?;
        self.out.branch(opcode("op_jmp"), &[], lookup)?;
        self.out.bind(ordinary_class)?;
        self.out.bind(inspect)?;
        let object = self.conversion_test("op_is_object", value)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], no)?;
        let prototype = self.iterator_member(target, "prototype")?;
        let valid = self.conversion_test("op_is_object", prototype)?;
        let walk = self.out.new_label();
        let current = self.snapshot(value)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(valid)], walk)?;
        self.throw_error(
            "TypeError",
            "instanceof called on an object with an invalid prototype property.",
        )?;
        self.out.bind(walk)?;
        let parent = self.emit_call(
            Callee::Host(Host::Reflect(ReflectMethod::GetPrototypeOf)),
            &[current],
            (0, 0),
            false,
        )?;
        self.mov(current, parent)?;
        self.out
            .branch(opcode("op_jundefined_or_null"), &[Register(current)], no)?;
        self.out.branch(
            opcode("op_jnstricteq"),
            &[Register(current), Register(prototype)],
            walk,
        )?;
        self.emit("op_ret", &[Register(yes)])?;
        self.out.bind(no)?;
        Ok((self.constant(Word::FALSE)?, 1))
    }
}
impl Compiler<'_> {
    // Accessor and job continuations supply the target as this and
    // the intended receiver (or new.target) as the first argument.
    pub(super) fn forward_bound_frame(&mut self, construct: bool) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let args = self.local()?;
        self.emit("op_create_rest", &[Register(args), Unsigned(1)])?;
        let kind = if construct {
            interpreter::CallKind::Construct
        } else {
            interpreter::CallKind::Call
        };
        Ok((
            self.emit_varargs(Callee::Register(first - 1), first, args, (0, 0), kind)?,
            1,
        ))
    }
}
