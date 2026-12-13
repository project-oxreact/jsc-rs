// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The receiver, length and
// offset order of `Array.prototype.fill` is adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/ArrayPrototype.cpp
//     arrayProtoFuncFill
//     argumentClampedIndexFromStartOrEnd
//
// That file is available under the GNU Lesser General Public License, version
// 2 or later. See COPYING.LIB in this repository.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/ArrayPrototype.cpp
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2024, 2026 Apple Inc. All rights reserved.
 *  Copyright (C) 2003 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2006 Alexey Proskuryakov (ap@nypop.com)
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
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
 *  USA
 *
 */

//! The frame of `Array.prototype.fill`. The offsets are converted in the order of the pinned
//! engine (the receiver, its length, then the start and the end), then an array of data
//! elements whose length is still the one that was read is filled by the host, and any other
//! receiver is written by bytecode, so property writes, offset conversions and typed-array
//! detach or resize checks stay observable.

use super::array_slice::Step;
use super::builtins::ArrayMethod;
use super::conversion::Hint;
use super::*;
use crate::interpreter::TypedStep;

impl Compiler<'_> {
    /// The frame of `Array.prototype.fill`, with `this`, the value, the start and the end in
    /// its first four registers.
    pub(super) fn fill_frame(&mut self) -> Result<i32> {
        let call = (0, 0);
        let first = FIRST_ARGUMENT as i32;
        let (value, raw_start, raw_end) = (first, first + 1, first + 2);
        let source = self.slice_step(Step::FillReceiver, &[first - 1], call)?;
        let start_of_region = self.out.position();
        let length = self.array_like_length(source, call)?;
        let number = self.primitive(raw_start, call, Hint::Number)?;
        let start = self.slice_step(Step::Start, &[number, length], call)?;
        let number = self.primitive(raw_end, call, Hint::Number)?;
        let end = self.slice_step(Step::End, &[number, length, raw_end], call)?;
        // The fill value is written as it is. Each [[Set]] performs its own
        // destination conversion instead of converting the value up front.
        let result = self.snapshot(source)?;
        let done = self.out.new_label();
        let generic = self.out.new_label();
        let plain = self.sort_step(TypedStep::ArrayPlain, &[source, length])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(plain)], generic)?;
        self.emit_call(
            Callee::Host(Host::ArrayMethod(ArrayMethod::Fill)),
            &[source, value, start, end],
            call,
            false,
        )?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(generic)?;

        let loop_head = self.out.new_label();
        let index = self.snapshot(start)?;
        self.out.bind(loop_head)?;
        let more = self.binary(BinaryOp::Lt, index, end, call.0)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(more)], done)?;
        // JSC's fill always uses a throwing index write, even from sloppy
        // script, so a readonly destination reports TypeError.
        let strict = self.strict;
        self.strict = true;
        let written = self.set_member((source, index), value, false);
        self.strict = strict;
        written?;
        self.emit("op_inc", &[Register(index), Unsigned(0)])?;
        self.out.branch(opcode("op_jmp"), &[], loop_head)?;
        self.out.bind(done)?;
        // A throw from a getter or a trap shows the native function in its stack.
        self.native_frames
            .push((start_of_region..self.out.position(), "fill"));
        Ok(result)
    }
}
