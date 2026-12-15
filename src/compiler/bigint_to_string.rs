// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `BigInt.prototype.toString` radix order and errors are adapted from WebKit
// at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/BigIntPrototype.cpp
//
// That file is available under the GNU Lesser General Public License, version 2
// or later. See COPYING.LIB in this repository.
//
// Copyright (C) 2019-2024 Apple Inc. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! Lower `BigInt.prototype.toString` so its radix argument is converted with
//! the ordinary number hint before the host formatter runs.
//!
//! Direct calls and the borrowed `.call` form reach the same primordal
//! function value. The receiver check stays in the host method; an object
//! radix runs its `Symbol.toPrimitive`, `valueOf` or `toString` in a VM frame.

use super::*;

impl Compiler<'_> {
    /// `inputs[0]` is the BigInt receiver and `inputs[1]` the optional radix.
    pub(super) fn bigint_to_string_call(
        &mut self,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(RuntimeValue::Scalar(super::Word::UNDEFINED))?;
        let receiver = inputs.first().copied().unwrap_or(undefined);
        self.emit_call(
            Callee::Host(Host::BigIntToStringReceiver),
            &[receiver],
            call,
            false,
        )?;
        let radix = inputs.get(1).copied().unwrap_or(undefined);
        // Only an argument that is `undefined` before conversion defaults to
        // radix 10; an object whose hook returns `undefined` becomes NaN -> 0
        // and throws RangeError.
        let converted = self.snapshot(radix)?;
        let done = self.out.new_label();
        self.out.branch(
            opcode("op_jstricteq"),
            &[Register(radix), Register(undefined)],
            done,
        )?;
        let numeric = self.numeric_input(radix)?;
        self.mov(converted, numeric)?;
        self.out.bind(done)?;
        self.emit_call(
            Callee::Host(Host::BigIntToString),
            &[receiver, converted],
            call,
            false,
        )
    }

    /// The script path of a member call: use the BigInt lowering when the
    /// resolved function is the primordial BigInt `toString`. The value goes
    /// into `result`.
    pub(super) fn bigint_to_string_script(
        &mut self,
        function: i32,
        inputs: &[i32],
        call: (usize, usize),
        result: i32,
    ) -> Result<()> {
        let ordinary = self.out.new_label();
        let done = self.out.new_label();
        // Before any other register is taken, the function can serve as the
        // argument window without a copy.
        let bigint = self.emit_call(
            Callee::Host(Host::IsPrimordialBigIntToString),
            &[function],
            call,
            false,
        )?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(bigint)], ordinary)?;
        let value = self.bigint_to_string_call(inputs, call)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;
        self.out.bind(ordinary)?;
        let value = self.script_method(function, inputs, None, call)?;
        self.mov(result, value)?;
        self.out.bind(done)?;
        Ok(())
    }
}
