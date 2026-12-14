// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Operator tables for the MVP numeric, conversion, load and store
// instructions, generated from the opcode list in WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/wasm/wasm.json (the names are WebKit's `OpType`
// enumerator spellings, which its error messages print). That file is used by
// WasmFunctionParser.h in the same directory, whose notice applies to this
// derived data:
//
// Copyright (C) 2016-2024 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! Operand and result types of the instructions that only pop and push
//! numbers, and the shape of the memory accesses.

/// A number type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Num {
    I32,
    I64,
    F32,
    F64,
}

/// A numeric instruction: one or two operands of the same type, one result.
#[derive(Clone, Copy, Debug)]
pub(super) struct NumericOp {
    pub opcode: u8,
    pub name: &'static str,
    /// The left operand for a binary operator, the only operand otherwise.
    pub lhs: Num,
    /// The right operand, for binary operators.
    pub rhs: Option<Num>,
    pub result: Num,
}

/// A load or a store.
#[derive(Clone, Copy, Debug)]
pub(super) struct MemoryOp {
    pub opcode: u8,
    pub name: &'static str,
    /// The type loaded, or the type of the value stored.
    pub value: Num,
    /// Base-2 logarithm of the natural alignment.
    pub log2_alignment: u32,
    pub is_store: bool,
}

/// Finds the numeric instruction with the given opcode.
pub(super) fn numeric(opcode: u8) -> Option<&'static NumericOp> {
    let index = NUMERIC.binary_search_by_key(&opcode, |op| op.opcode).ok()?;
    NUMERIC.get(index)
}

/// Finds the load or store with the given opcode.
pub(super) fn memory(opcode: u8) -> Option<&'static MemoryOp> {
    let index = MEMORY.binary_search_by_key(&opcode, |op| op.opcode).ok()?;
    MEMORY.get(index)
}

const fn unary(opcode: u8, name: &'static str, operand: Num, result: Num) -> NumericOp {
    NumericOp {
        opcode,
        name,
        lhs: operand,
        rhs: None,
        result,
    }
}

const fn binary(opcode: u8, name: &'static str, lhs: Num, rhs: Num, result: Num) -> NumericOp {
    NumericOp {
        opcode,
        name,
        lhs,
        rhs: Some(rhs),
        result,
    }
}

const fn access(
    opcode: u8,
    name: &'static str,
    value: Num,
    log2_alignment: u32,
    is_store: bool,
) -> MemoryOp {
    MemoryOp {
        opcode,
        name,
        value,
        log2_alignment,
        is_store,
    }
}

static NUMERIC: [NumericOp; 128] = [
    unary(0x45, "I32Eqz", Num::I32, Num::I32),
    binary(0x46, "I32Eq", Num::I32, Num::I32, Num::I32),
    binary(0x47, "I32Ne", Num::I32, Num::I32, Num::I32),
    binary(0x48, "I32LtS", Num::I32, Num::I32, Num::I32),
    binary(0x49, "I32LtU", Num::I32, Num::I32, Num::I32),
    binary(0x4a, "I32GtS", Num::I32, Num::I32, Num::I32),
    binary(0x4b, "I32GtU", Num::I32, Num::I32, Num::I32),
    binary(0x4c, "I32LeS", Num::I32, Num::I32, Num::I32),
    binary(0x4d, "I32LeU", Num::I32, Num::I32, Num::I32),
    binary(0x4e, "I32GeS", Num::I32, Num::I32, Num::I32),
    binary(0x4f, "I32GeU", Num::I32, Num::I32, Num::I32),
    unary(0x50, "I64Eqz", Num::I64, Num::I32),
    binary(0x51, "I64Eq", Num::I64, Num::I64, Num::I32),
    binary(0x52, "I64Ne", Num::I64, Num::I64, Num::I32),
    binary(0x53, "I64LtS", Num::I64, Num::I64, Num::I32),
    binary(0x54, "I64LtU", Num::I64, Num::I64, Num::I32),
    binary(0x55, "I64GtS", Num::I64, Num::I64, Num::I32),
    binary(0x56, "I64GtU", Num::I64, Num::I64, Num::I32),
    binary(0x57, "I64LeS", Num::I64, Num::I64, Num::I32),
    binary(0x58, "I64LeU", Num::I64, Num::I64, Num::I32),
    binary(0x59, "I64GeS", Num::I64, Num::I64, Num::I32),
    binary(0x5a, "I64GeU", Num::I64, Num::I64, Num::I32),
    binary(0x5b, "F32Eq", Num::F32, Num::F32, Num::I32),
    binary(0x5c, "F32Ne", Num::F32, Num::F32, Num::I32),
    binary(0x5d, "F32Lt", Num::F32, Num::F32, Num::I32),
    binary(0x5e, "F32Gt", Num::F32, Num::F32, Num::I32),
    binary(0x5f, "F32Le", Num::F32, Num::F32, Num::I32),
    binary(0x60, "F32Ge", Num::F32, Num::F32, Num::I32),
    binary(0x61, "F64Eq", Num::F64, Num::F64, Num::I32),
    binary(0x62, "F64Ne", Num::F64, Num::F64, Num::I32),
    binary(0x63, "F64Lt", Num::F64, Num::F64, Num::I32),
    binary(0x64, "F64Gt", Num::F64, Num::F64, Num::I32),
    binary(0x65, "F64Le", Num::F64, Num::F64, Num::I32),
    binary(0x66, "F64Ge", Num::F64, Num::F64, Num::I32),
    unary(0x67, "I32Clz", Num::I32, Num::I32),
    unary(0x68, "I32Ctz", Num::I32, Num::I32),
    unary(0x69, "I32Popcnt", Num::I32, Num::I32),
    binary(0x6a, "I32Add", Num::I32, Num::I32, Num::I32),
    binary(0x6b, "I32Sub", Num::I32, Num::I32, Num::I32),
    binary(0x6c, "I32Mul", Num::I32, Num::I32, Num::I32),
    binary(0x6d, "I32DivS", Num::I32, Num::I32, Num::I32),
    binary(0x6e, "I32DivU", Num::I32, Num::I32, Num::I32),
    binary(0x6f, "I32RemS", Num::I32, Num::I32, Num::I32),
    binary(0x70, "I32RemU", Num::I32, Num::I32, Num::I32),
    binary(0x71, "I32And", Num::I32, Num::I32, Num::I32),
    binary(0x72, "I32Or", Num::I32, Num::I32, Num::I32),
    binary(0x73, "I32Xor", Num::I32, Num::I32, Num::I32),
    binary(0x74, "I32Shl", Num::I32, Num::I32, Num::I32),
    binary(0x75, "I32ShrS", Num::I32, Num::I32, Num::I32),
    binary(0x76, "I32ShrU", Num::I32, Num::I32, Num::I32),
    binary(0x77, "I32Rotl", Num::I32, Num::I32, Num::I32),
    binary(0x78, "I32Rotr", Num::I32, Num::I32, Num::I32),
    unary(0x79, "I64Clz", Num::I64, Num::I64),
    unary(0x7a, "I64Ctz", Num::I64, Num::I64),
    unary(0x7b, "I64Popcnt", Num::I64, Num::I64),
    binary(0x7c, "I64Add", Num::I64, Num::I64, Num::I64),
    binary(0x7d, "I64Sub", Num::I64, Num::I64, Num::I64),
    binary(0x7e, "I64Mul", Num::I64, Num::I64, Num::I64),
    binary(0x7f, "I64DivS", Num::I64, Num::I64, Num::I64),
    binary(0x80, "I64DivU", Num::I64, Num::I64, Num::I64),
    binary(0x81, "I64RemS", Num::I64, Num::I64, Num::I64),
    binary(0x82, "I64RemU", Num::I64, Num::I64, Num::I64),
    binary(0x83, "I64And", Num::I64, Num::I64, Num::I64),
    binary(0x84, "I64Or", Num::I64, Num::I64, Num::I64),
    binary(0x85, "I64Xor", Num::I64, Num::I64, Num::I64),
    binary(0x86, "I64Shl", Num::I64, Num::I64, Num::I64),
    binary(0x87, "I64ShrS", Num::I64, Num::I64, Num::I64),
    binary(0x88, "I64ShrU", Num::I64, Num::I64, Num::I64),
    binary(0x89, "I64Rotl", Num::I64, Num::I64, Num::I64),
    binary(0x8a, "I64Rotr", Num::I64, Num::I64, Num::I64),
    unary(0x8b, "F32Abs", Num::F32, Num::F32),
    unary(0x8c, "F32Neg", Num::F32, Num::F32),
    unary(0x8d, "F32Ceil", Num::F32, Num::F32),
    unary(0x8e, "F32Floor", Num::F32, Num::F32),
    unary(0x8f, "F32Trunc", Num::F32, Num::F32),
    unary(0x90, "F32Nearest", Num::F32, Num::F32),
    unary(0x91, "F32Sqrt", Num::F32, Num::F32),
    binary(0x92, "F32Add", Num::F32, Num::F32, Num::F32),
    binary(0x93, "F32Sub", Num::F32, Num::F32, Num::F32),
    binary(0x94, "F32Mul", Num::F32, Num::F32, Num::F32),
    binary(0x95, "F32Div", Num::F32, Num::F32, Num::F32),
    binary(0x96, "F32Min", Num::F32, Num::F32, Num::F32),
    binary(0x97, "F32Max", Num::F32, Num::F32, Num::F32),
    binary(0x98, "F32Copysign", Num::F32, Num::F32, Num::F32),
    unary(0x99, "F64Abs", Num::F64, Num::F64),
    unary(0x9a, "F64Neg", Num::F64, Num::F64),
    unary(0x9b, "F64Ceil", Num::F64, Num::F64),
    unary(0x9c, "F64Floor", Num::F64, Num::F64),
    unary(0x9d, "F64Trunc", Num::F64, Num::F64),
    unary(0x9e, "F64Nearest", Num::F64, Num::F64),
    unary(0x9f, "F64Sqrt", Num::F64, Num::F64),
    binary(0xa0, "F64Add", Num::F64, Num::F64, Num::F64),
    binary(0xa1, "F64Sub", Num::F64, Num::F64, Num::F64),
    binary(0xa2, "F64Mul", Num::F64, Num::F64, Num::F64),
    binary(0xa3, "F64Div", Num::F64, Num::F64, Num::F64),
    binary(0xa4, "F64Min", Num::F64, Num::F64, Num::F64),
    binary(0xa5, "F64Max", Num::F64, Num::F64, Num::F64),
    binary(0xa6, "F64Copysign", Num::F64, Num::F64, Num::F64),
    unary(0xa7, "I32WrapI64", Num::I64, Num::I32),
    unary(0xa8, "I32TruncSF32", Num::F32, Num::I32),
    unary(0xa9, "I32TruncUF32", Num::F32, Num::I32),
    unary(0xaa, "I32TruncSF64", Num::F64, Num::I32),
    unary(0xab, "I32TruncUF64", Num::F64, Num::I32),
    unary(0xac, "I64ExtendSI32", Num::I32, Num::I64),
    unary(0xad, "I64ExtendUI32", Num::I32, Num::I64),
    unary(0xae, "I64TruncSF32", Num::F32, Num::I64),
    unary(0xaf, "I64TruncUF32", Num::F32, Num::I64),
    unary(0xb0, "I64TruncSF64", Num::F64, Num::I64),
    unary(0xb1, "I64TruncUF64", Num::F64, Num::I64),
    unary(0xb2, "F32ConvertSI32", Num::I32, Num::F32),
    unary(0xb3, "F32ConvertUI32", Num::I32, Num::F32),
    unary(0xb4, "F32ConvertSI64", Num::I64, Num::F32),
    unary(0xb5, "F32ConvertUI64", Num::I64, Num::F32),
    unary(0xb6, "F32DemoteF64", Num::F64, Num::F32),
    unary(0xb7, "F64ConvertSI32", Num::I32, Num::F64),
    unary(0xb8, "F64ConvertUI32", Num::I32, Num::F64),
    unary(0xb9, "F64ConvertSI64", Num::I64, Num::F64),
    unary(0xba, "F64ConvertUI64", Num::I64, Num::F64),
    unary(0xbb, "F64PromoteF32", Num::F32, Num::F64),
    unary(0xbc, "I32ReinterpretF32", Num::F32, Num::I32),
    unary(0xbd, "I64ReinterpretF64", Num::F64, Num::I64),
    unary(0xbe, "F32ReinterpretI32", Num::I32, Num::F32),
    unary(0xbf, "F64ReinterpretI64", Num::I64, Num::F64),
    unary(0xc0, "I32Extend8S", Num::I32, Num::I32),
    unary(0xc1, "I32Extend16S", Num::I32, Num::I32),
    unary(0xc2, "I64Extend8S", Num::I64, Num::I64),
    unary(0xc3, "I64Extend16S", Num::I64, Num::I64),
    unary(0xc4, "I64Extend32S", Num::I64, Num::I64),
];

static MEMORY: [MemoryOp; 23] = [
    access(0x28, "I32Load", Num::I32, 2, false),
    access(0x29, "I64Load", Num::I64, 3, false),
    access(0x2a, "F32Load", Num::F32, 2, false),
    access(0x2b, "F64Load", Num::F64, 3, false),
    access(0x2c, "I32Load8S", Num::I32, 0, false),
    access(0x2d, "I32Load8U", Num::I32, 0, false),
    access(0x2e, "I32Load16S", Num::I32, 1, false),
    access(0x2f, "I32Load16U", Num::I32, 1, false),
    access(0x30, "I64Load8S", Num::I64, 0, false),
    access(0x31, "I64Load8U", Num::I64, 0, false),
    access(0x32, "I64Load16S", Num::I64, 1, false),
    access(0x33, "I64Load16U", Num::I64, 1, false),
    access(0x34, "I64Load32S", Num::I64, 2, false),
    access(0x35, "I64Load32U", Num::I64, 2, false),
    access(0x36, "I32Store", Num::I32, 2, true),
    access(0x37, "I64Store", Num::I64, 3, true),
    access(0x38, "F32Store", Num::F32, 2, true),
    access(0x39, "F64Store", Num::F64, 3, true),
    access(0x3a, "I32Store8", Num::I32, 0, true),
    access(0x3b, "I32Store16", Num::I32, 1, true),
    access(0x3c, "I64Store8", Num::I64, 0, true),
    access(0x3d, "I64Store16", Num::I64, 1, true),
    access(0x3e, "I64Store32", Num::I64, 2, true),
];

/// The `v128.const` sub-opcode of the `0xfd` prefix.
pub(super) const V128_CONST: u32 = 0x0c;

/// Whether the engine has a `0xfd` instruction with this sub-opcode, relaxed
/// ones included: the values listed in `WasmSIMDOpcodes.h` of the same
/// revision.
pub(super) fn is_simd(opcode: u32) -> bool {
    matches!(
        opcode,
        0x00..=0x99
            | 0x9b..=0xa1
            | 0xa3..=0xa4
            | 0xa7..=0xae
            | 0xb1
            | 0xb5..=0xba
            | 0xbc..=0xc1
            | 0xc3..=0xc4
            | 0xc7..=0xce
            | 0xd1
            | 0xd5..=0xe1
            | 0xe3..=0xed
            | 0xef..=0x113
    )
}
