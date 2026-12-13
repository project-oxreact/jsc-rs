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

//! Lower `Array.prototype.fill.call` over array-like receivers through
//! bytecode so property writes, offset conversions and typed-array detach or
//! resize checks stay observable.

use super::array_slice::Step;
use super::conversion::Hint;
use super::*;

impl Compiler<'_> {
    pub(super) fn borrowed_fill(&mut self, inputs: &[i32], call: (usize, usize)) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        let source = self.slice_step(Step::FillReceiver, &[receiver], call)?;
        let length = self.array_like_length(source, call)?;
        let zero = self.constant(Word::from_i32(0))?;
        let start = if let Some(&raw) = inputs.get(2) {
            let value = self.primitive(raw, call, Hint::Number)?;
            self.slice_step(Step::Start, &[value, length], call)?
        } else {
            zero
        };
        let end = if let Some(&raw) = inputs.get(3) {
            let value = self.primitive(raw, call, Hint::Number)?;
            self.slice_step(Step::End, &[value, length, raw], call)?
        } else {
            length
        };
        // The fill value is written as it is. Each [[Set]] performs its own
        // destination conversion instead of converting the value up front.
        let value = inputs.get(1).copied().unwrap_or(undefined);

        let done = self.out.new_label();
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
        Ok(source)
    }
}
