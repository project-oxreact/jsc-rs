// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust under BSD-3-Clause. Adapted from stringRaw in
// JavaScriptCore/runtime/StringConstructor.cpp under the following terms.
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2019 Apple Inc. All rights reserved.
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

impl Compiler<'_> {
    // Keep the reads, conversions and back edge in this builtin frame. A
    // conversion can change the next property or throw into the caller.
    pub(super) fn string_raw(&mut self, first: i32) -> Result<(i32, usize)> {
        let template = self.raw_object(
            first,
            "String.raw requires template not be null or undefined",
        )?;
        let raw = self.iterator_member(template, "raw")?;
        let raw = self.raw_object(
            raw,
            "String.raw requires template.raw not be null or undefined",
        )?;
        let length = self.array_like_length(raw, (0, 0))?;

        // Only present arguments are converted. After a segment, the next
        // segment index also names the intervening substitution in arguments.
        let arguments = self.local()?;
        self.emit("op_create_cloned_arguments", &[Register(arguments)])?;
        let count = self.iterator_member(arguments, "length")?;
        let zero = self.constant(Word::from_i32(0))?;
        let index = self.snapshot(zero)?;
        let empty = self.constant(RuntimeValue::text(""))?;
        let result = self.snapshot(empty)?;
        let step = self.out.new_label();
        let done = self.out.new_label();
        self.out.bind(step)?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        self.raw_part(result, raw, index)?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(index), Register(length)],
            done,
        )?;
        let present = self.binary(BinaryOp::Lt, index, count, 0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(present)], step)?;
        self.raw_part(result, arguments, index)?;
        self.out.branch(opcode("op_jmp"), &[], step)?;
        self.out.bind(done)?;
        let text = self.emit_call(Callee::Host(Host::RawFinish), &[result], (0, 0), false)?;
        Ok((text, 1))
    }

    fn raw_object(&mut self, value: i32, message: &str) -> Result<i32> {
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jnundefined_or_null"), &[Register(value)], valid)?;
        self.throw_error("TypeError", message)?;
        self.out.bind(valid)?;
        self.emit_call(Callee::Host(Host::ObjectValue), &[value], (0, 0), false)
    }

    fn raw_part(&mut self, result: i32, object: i32, key: i32) -> Result<()> {
        let value = self.get_member((object, key))?;
        let part = self.primitive(value, (0, 0), conversion::Hint::Join)?;
        let text = self.emit_call(
            Callee::Host(Host::RawAppend),
            &[result, part],
            (0, 0),
            false,
        )?;
        self.mov(result, text)
    }
}
