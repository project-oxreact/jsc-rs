// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The
// `BigInt.asIntN` and `BigInt.asUintN` conversion order is adapted from WebKit
// at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/BigIntConstructor.cpp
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

//! Lower the bits and value conversions of `BigInt.asIntN`/`asUintN`.
//!
//! The bits argument is ToIndex: ordinary number-hint conversion, then the
//! existing bounded range check. The value is ToBigInt: when a concrete
//! conversion method exists, its number-hint hooks run in a VM frame before
//! the existing BigInt conversion accepts a BigInt, string or boolean.

use super::*;

impl Compiler<'_> {
    pub(super) fn bigint_as_n(
        &mut self,
        host: Host,
        inputs: &[i32],
        call: (usize, usize),
    ) -> Result<i32> {
        let undefined = self.constant(RuntimeValue::Scalar(super::Word::UNDEFINED))?;
        let bits = inputs.first().copied().unwrap_or(undefined);
        let value = inputs.get(1).copied().unwrap_or(undefined);
        let bits = self.primitive(bits, call, super::conversion::Hint::Number)?;
        let bits = self.emit_call(Callee::Host(Host::ToIndex), &[bits], call, false)?;
        let value = self.bigint_to_bigint(value, call)?;
        self.emit_call(Callee::Host(host), &[bits, value], call, false)
    }

    /// ToBigInt uses the ordinary number-hint hooks, then the existing type
    /// conversion for the resulting primitive.
    fn bigint_to_bigint(&mut self, value: i32, call: (usize, usize)) -> Result<i32> {
        let result = self.local()?;
        let primitive = self.out.new_label();
        self.mov(result, value)?;
        let object = self.conversion_test("op_is_object", value)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], primitive)?;
        let skip = self.out.new_label();
        self.out.branch(opcode("op_jmp"), &[], skip)?;
        self.out.bind(primitive)?;
        let value = self.primitive(value, call, super::conversion::Hint::BigInt)?;
        self.mov(result, value)?;
        self.out.bind(skip)?;
        self.emit_call(Callee::Host(Host::ToBigInt), &[result], call, false)
    }
}
