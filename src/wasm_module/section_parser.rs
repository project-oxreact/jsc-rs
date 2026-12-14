// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// all under Source/JavaScriptCore/wasm/:
//   WasmSectionParser.cpp  (section contents and their checks)
//   WasmSectionParser.h    (parser structure)
//   WasmParser.h           (parseInitExpr operand reads use its primitives)
//
// Notice of WasmSectionParser.cpp:
//
// Copyright (C) 2016-2023 Apple Inc. All rights reserved.
// Copyright (C) 2018 Yusuke Suzuki <yusukesuzuki@slowstart.org>.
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
//
// Notice of WasmSectionParser.h:
//
// Copyright (C) 2016-2025 Apple Inc. All rights reserved.
// Copyright (C) 2018 Yusuke Suzuki <yusukesuzuki@slowstart.org>.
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
//
// Notice of WasmParser.h:
//
// Copyright (C) 2016-2017 Apple Inc. All rights reserved.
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
//
// Rust adaptation: Copyright (c) 2026, jsc-rs contributors. The adaptation is
// offered under the BSD 3-Clause license in the LICENSE file at the root of
// this repository; the upstream terms above continue to apply to the portions
// derived from WebKit.
//! Section contents, ported from `JSC::Wasm::SectionParser`.
//!
//! Each `parse_*` method mirrors the method of the same name in
//! `WasmSectionParser.cpp`, including the order of its checks, so that the
//! first failure and its byte offset agree with the engine's. Forms this port
//! does not implement return [`ErrorKind::Unsupported`] at the point the
//! engine would start to parse them.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::{
    ConstExpr, CustomSection, DataMode, DataSegment, ElementMode, ElementSegment, Error, ErrorKind,
    Export, ExternalKind, FuncType, FuncTypePrecise, Global, GlobalType, Import, ImportDesc,
    Limits, MAX_DATA_SEGMENTS, MAX_EXPORTS, MAX_FUNCTION_PARAMS, MAX_FUNCTION_RETURNS,
    MAX_FUNCTIONS, MAX_GLOBALS, MAX_IMPORTS, MAX_MEMORY32_PAGES, MAX_MODULE_SIZE,
    MAX_TABLE_ENTRIES, MAX_TABLES, MAX_TYPES, Module, ParseResult, RefType, Section, TableType,
    ValType, ValueType, error,
};
use crate::wasm::Reader;

/// Parses the payload of a non-code section into `module`, returning how many
/// payload bytes were consumed.
pub(super) fn parse_section<'a>(
    module: &mut Module<'a>,
    bytes: &'a [u8],
    section: Section,
    payload: Range<usize>,
) -> ParseResult<usize> {
    let mut parser = SectionParser {
        reader: Reader::new(&bytes[payload.clone()]),
        window_start: payload.start,
        module,
        defining: None,
    };
    match section {
        Section::Type => parser.parse_type()?,
        Section::Import => parser.parse_import()?,
        Section::Function => parser.parse_function()?,
        Section::Table => parser.parse_table()?,
        Section::Memory => parser.parse_memory()?,
        Section::Global => parser.parse_global()?,
        Section::Export => parser.parse_export()?,
        Section::Start => parser.parse_start()?,
        Section::Element => parser.parse_element()?,
        Section::Data => parser.parse_data()?,
        Section::DataCount => parser.parse_data_count()?,
        Section::Custom => parser.parse_custom()?,
        Section::Exception => parser.parse_tags()?,
        Section::Code | Section::Begin => {
            unreachable!("the code section is framed by the module parser")
        }
    }
    Ok(parser.position() - payload.start)
}

/// A value type byte, classified.
enum TypeByte {
    /// A supported value type.
    Value(ValType),
    /// `v128`: valid in the engine, not a reference, not supported here.
    Vector,
    /// Another valid reference or heap type that this port does not model.
    UnsupportedReference,
    /// Not a value type at all.
    Invalid,
}

/// The static type of a constant expression.
#[derive(Clone, Copy)]
enum ExprType {
    Value(ValType),
    /// The result of `ref.func`, a non-null function reference to the
    /// function's canonical type index.
    NonNullFuncRef(u32),
}

impl ExprType {
    /// The engine's `Type::kind()` name.
    fn kind_name(self) -> &'static str {
        match self {
            ExprType::Value(value) => value_kind_name(value),
            ExprType::NonNullFuncRef(_) => "Ref",
        }
    }

    fn is_subtype_of(self, expected: ValType) -> bool {
        match self {
            ExprType::Value(value) => value.is_subtype_of(expected),
            ExprType::NonNullFuncRef(index) => {
                ValType::NonNullFuncRef(index).is_subtype_of(expected)
            }
        }
    }
}

fn value_kind_name(value: ValType) -> &'static str {
    value.kind()
}

/// How the engine's `Type::dump` spells a reference type in section parser
/// messages: abstract heap types print their kind, a typed reference prints
/// its function signature (approximated here by the type descriptor).
fn ref_type_name(value: ValType) -> String {
    match value {
        ValType::FuncRef | ValType::NonNullAbstractFuncRef => "Funcref".into(),
        ValType::ExternRef | ValType::NonNullExternRef => "Externref".into(),
        other => other.describe(),
    }
}

/// The coarse `funcref`/`externref` of a reference type.
fn coarse_ref(value: ValType) -> RefType {
    if value.is_func() {
        RefType::FuncRef
    } else {
        RefType::ExternRef
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LimitsKind {
    Memory,
    Table,
}

struct SectionParser<'m, 'a> {
    /// Reads the part of the payload that has not been skipped over.
    reader: Reader<'a>,
    /// Module offset of the first byte of `reader`'s source.
    window_start: usize,
    module: &'m mut Module<'a>,
    /// The index of the type whose definition is being read.
    defining: Option<i32>,
}

impl<'a> SectionParser<'_, 'a> {
    /// The current absolute offset in the module.
    fn position(&self) -> usize {
        self.window_start + self.reader.offset()
    }

    fn malformed(&self, message: impl Into<String>) -> Error {
        error(ErrorKind::Malformed, self.position(), message)
    }

    fn unsupported(&self, message: impl Into<String>) -> Error {
        error(ErrorKind::Unsupported, self.position(), message)
    }

    /// Moves over `length` bytes without reading them. The caller has checked
    /// that they exist.
    fn skip(&mut self, length: usize) {
        let consumed = self.reader.offset() + length;
        self.window_start += consumed;
        self.reader = Reader::new(&self.reader.source()[consumed..]);
    }

    fn var_u32(&mut self, message: impl FnOnce() -> String) -> ParseResult<u32> {
        match self.reader.parse_var_uint32() {
            Some(value) => Ok(value),
            None => Err(self.malformed(message())),
        }
    }

    /// A capacity for a vector of `count` entries that each take at least one
    /// byte, so that a lying count cannot force a large allocation.
    fn capacity_for(&self, count: u32) -> usize {
        (count as usize).min(self.reader.remaining().len())
    }

    // --- Types ------------------------------------------------------------

    fn read_type_byte(&mut self) -> Option<TypeByte> {
        let kind = self.reader.parse_int7()?;
        Some(match kind as u8 & 0x7f {
            0x7f => TypeByte::Value(ValType::I32),
            0x7e => TypeByte::Value(ValType::I64),
            0x7d => TypeByte::Value(ValType::F32),
            0x7c => TypeByte::Value(ValType::F64),
            0x70 => TypeByte::Value(ValType::FuncRef),
            0x6f => TypeByte::Value(ValType::ExternRef),
            0x69 => TypeByte::Value(ValType::ExnRef),
            0x74 => TypeByte::Value(ValType::NoExnRef),
            0x7b if crate::wasm::simd_enabled() => TypeByte::Vector,
            // `(ref null ...)` and `(ref ...)`, followed by a heap type.
            0x63 | 0x64 => {
                let nullable = kind == -29;
                match self.reader.parse_var_int32() {
                    None => TypeByte::Invalid,
                    Some(-23) if nullable => TypeByte::Value(ValType::ExnRef),
                    Some(-23) => TypeByte::Value(ValType::NonNullExnRef),
                    Some(-12) if nullable => TypeByte::Value(ValType::NoExnRef),
                    Some(-16) if nullable => TypeByte::Value(ValType::FuncRef),
                    Some(-16) => TypeByte::Value(ValType::NonNullAbstractFuncRef),
                    Some(-17) if nullable => TypeByte::Value(ValType::ExternRef),
                    Some(-17) => TypeByte::Value(ValType::NonNullExternRef),
                    Some(index) if index >= 0 => match self.reader_index(index) {
                        Some(type_index) if nullable => {
                            TypeByte::Value(ValType::NullableFuncRef(type_index))
                        }
                        Some(type_index) => TypeByte::Value(ValType::NonNullFuncRef(type_index)),
                        // A type naming itself is valid; recursive
                        // types are not modelled here.
                        None if self.defining == Some(index) => TypeByte::UnsupportedReference,
                        None => TypeByte::Invalid,
                    },
                    // The remaining abstract heap types of the GC and typed
                    // function reference proposals.
                    Some(-23..=-12) => TypeByte::UnsupportedReference,
                    Some(_) => TypeByte::Invalid,
                }
            }
            // exnref, i31ref, structref, arrayref, eqref, anyref, nullref
            // family.
            0x6a..=0x6e | 0x71..=0x73 => TypeByte::UnsupportedReference,
            _ => TypeByte::Invalid,
        })
    }

    /// The canonical type index for a parsed heap type index, or `None` when
    /// it is outside the types parsed so far.
    fn reader_index(&self, index: i32) -> Option<u32> {
        let index = usize::try_from(index).ok()?;
        self.module.canonical_types.get(index).copied()
    }

    /// The type a signature shows its callers. `value_type` declines `v128`,
    /// the one type without it.
    fn coarse(&self, ty: ValType) -> ParseResult<ValueType> {
        ty.coarse()
            .ok_or_else(|| self.unsupported("v128 is not supported"))
    }

    /// Reads a value type, mapping every failure to an error with `message`
    /// (or an unsupported-form error).
    fn value_type(&mut self, message: impl FnOnce() -> String) -> ParseResult<ValType> {
        match self.read_type_byte() {
            Some(TypeByte::Value(value)) => Ok(value),
            Some(TypeByte::Vector) => Err(self.unsupported("v128 is not supported")),
            Some(TypeByte::UnsupportedReference) => {
                Err(self.unsupported("this reference type is not supported"))
            }
            Some(TypeByte::Invalid) | None => Err(self.malformed(message())),
        }
    }

    /// Reads a value type that a consumer which predates typed references can
    /// represent, rejecting the rest as unsupported.
    fn coarse_value_type(&mut self, message: impl FnOnce() -> String) -> ParseResult<ValueType> {
        let ty = self.value_type(message)?;
        match ty {
            ValType::I32 => Ok(ValueType::I32),
            ValType::I64 => Ok(ValueType::I64),
            ValType::F32 => Ok(ValueType::F32),
            ValType::F64 => Ok(ValueType::F64),
            ValType::FuncRef => Ok(ValueType::Ref(RefType::FuncRef)),
            ValType::ExternRef => Ok(ValueType::Ref(RefType::ExternRef)),
            _ => Err(self.unsupported("typed and non-null reference types are not supported")),
        }
    }

    fn parse_type(&mut self) -> ParseResult<()> {
        let count = self.var_u32(|| "can't get Type section's count".into())?;
        if count as usize > MAX_TYPES {
            return Err(self.malformed(format!(
                "Type section's count is too big {count} maximum {MAX_TYPES}"
            )));
        }
        self.module.types.reserve(self.capacity_for(count));
        self.module
            .type_signatures
            .reserve(self.capacity_for(count));
        self.module
            .canonical_types
            .reserve(self.capacity_for(count));
        // Structurally identical function types share the first index, as the
        // engine's canonical RTTs do. Typed references inside them already
        // name canonical indices, so equality of the precise signature is
        // enough.
        let mut seen: HashMap<FuncTypePrecise, u32> = HashMap::new();
        for i in 0..count {
            let Some(kind) = self.reader.parse_int7() else {
                return Err(self.malformed(format!("can't get {i}th Type's type")));
            };
            match kind {
                -0x20 => {
                    self.defining = i32::try_from(i).ok();
                    let (function_type, precise) = self.parse_function_type(i)?;
                    let canonical = *seen.entry(precise.clone()).or_insert(i);
                    self.module.types.push(function_type);
                    self.module.type_signatures.push(precise);
                    self.module.canonical_types.push(canonical);
                }
                // struct, array, rec, sub, sub final
                -0x21 | -0x22 | -0x32 | -0x30 | -0x31 => {
                    return Err(self.unsupported("GC type definitions are not supported"));
                }
                _ => {
                    return Err(self.malformed(format!(
                        "{i}th Type is non-Func, non-Struct, and non-Array {kind}"
                    )));
                }
            }
        }
        Ok(())
    }

    fn parse_function_type(&mut self, position: u32) -> ParseResult<(FuncType, FuncTypePrecise)> {
        let argument_count =
            self.var_u32(|| format!("can't get Type's argument count at index {position}"))?;
        if argument_count as usize > MAX_FUNCTION_PARAMS {
            return Err(self.malformed(format!(
                "argument count of Type at index {position} is too big {argument_count} maximum {MAX_FUNCTION_PARAMS}"
            )));
        }
        let mut params = Vec::with_capacity(self.capacity_for(argument_count));
        let mut precise_params = Vec::with_capacity(self.capacity_for(argument_count));
        for i in 0..argument_count {
            let ty = self.value_type(|| format!("can't get {i}th argument Type"))?;
            params.push(self.coarse(ty)?);
            precise_params.push(ty);
        }
        let return_count =
            self.var_u32(|| format!("can't get Type's return count at index {position}"))?;
        if return_count as usize > MAX_FUNCTION_RETURNS {
            return Err(self.malformed(format!(
                "return count of Type at index {position} is too big {return_count} maximum {MAX_FUNCTION_RETURNS}"
            )));
        }
        let mut results = Vec::with_capacity(self.capacity_for(return_count));
        let mut precise_results = Vec::with_capacity(self.capacity_for(return_count));
        for i in 0..return_count {
            let ty = self.value_type(|| format!("can't get {i}th Type's return value"))?;
            results.push(self.coarse(ty)?);
            precise_results.push(ty);
        }
        Ok((
            FuncType { params, results },
            FuncTypePrecise {
                params: precise_params,
                results: precise_results,
            },
        ))
    }

    // --- Imports ----------------------------------------------------------

    /// Reads an external kind, including exception tags.
    fn parse_external_kind(&mut self, message: impl FnOnce() -> String) -> ParseResult<u8> {
        match self.reader.parse_uint7() {
            Some(kind @ 0..=4) => Ok(kind),
            _ => Err(self.malformed(message())),
        }
    }

    fn consume_name(
        &mut self,
        length: u32,
        message: impl FnOnce() -> String,
    ) -> ParseResult<&'a str> {
        match self.reader.consume_utf8_string(length as usize) {
            Some(name) => Ok(name),
            None => Err(self.malformed(message())),
        }
    }

    fn parse_import(&mut self) -> ParseResult<()> {
        let import_count = self.var_u32(|| "can't get Import section's count".into())?;
        if import_count as usize > MAX_IMPORTS {
            return Err(self.malformed(format!(
                "Import section's count is too big {import_count} maximum {MAX_IMPORTS}"
            )));
        }
        self.module.imports.reserve(self.capacity_for(import_count));
        for import_number in 0..import_count {
            let module_len = self
                .var_u32(|| format!("can't get {import_number}th Import's module name length"))?;
            let module_name = self.consume_name(module_len, || {
                format!("can't get {import_number}th Import's module name of length {module_len}")
            })?;
            let field_len = self.var_u32(|| {
                format!(
                    "can't get {import_number}th Import's field name length in module '{module_name}'"
                )
            })?;
            // The engine reports the module name's length here.
            let field_name = self.consume_name(field_len, || {
                format!(
                    "can't get {import_number}th Import's field name of length {module_len} in module '{module_name}'"
                )
            })?;
            let kind = self.parse_external_kind(|| {
                format!(
                    "can't get {import_number}th Import's kind in module '{module_name}' field '{field_name}'"
                )
            })?;
            let desc = match kind {
                0 => {
                    let type_index = self.var_u32(|| {
                        format!(
                            "can't get {import_number}th Import's function signature in module '{module_name}' field '{field_name}'"
                        )
                    })?;
                    if type_index as usize >= self.module.types.len() {
                        return Err(self.malformed(format!(
                            "invalid function signature for {import_number}th Import, {type_index} is out of range of {} in module '{module_name}' field '{field_name}'",
                            self.module.types.len()
                        )));
                    }
                    self.module.function_types.push(type_index);
                    self.module.imported_function_count += 1;
                    ImportDesc::Func(type_index)
                }
                1 => {
                    let table = self.parse_table_helper(true)?;
                    self.module.imported_table_count += 1;
                    ImportDesc::Table(table)
                }
                2 => {
                    let memory = self.parse_memory_helper()?;
                    self.module.imported_memory_count += 1;
                    ImportDesc::Memory(memory)
                }
                4 => {
                    let signature =
                        self.tag_signature(import_number, Some((module_name, field_name)))?;
                    self.module.tag_types.push(signature);
                    self.module.imported_tag_count += 1;
                    ImportDesc::Tag(signature)
                }
                _ => {
                    let ty = self.parse_global_type()?;
                    self.module.globals.push(Global { ty, init: None });
                    self.module.imported_global_count += 1;
                    ImportDesc::Global(ty)
                }
            };
            self.module.imports.push(Import {
                module: module_name,
                name: field_name,
                desc,
            });
        }
        Ok(())
    }

    // --- Functions, tables, memories ----------------------------------------

    fn parse_function(&mut self) -> ParseResult<()> {
        let count = self.var_u32(|| "can't get Function section's count".into())?;
        if count as usize > MAX_FUNCTIONS {
            return Err(self.malformed(format!(
                "Function section's count is too big {count} maximum {MAX_FUNCTIONS}"
            )));
        }
        self.module.function_types.reserve(self.capacity_for(count));
        for i in 0..count {
            let type_number = self.var_u32(|| format!("can't get {i}th Function's type number"))?;
            if type_number as usize >= self.module.types.len() {
                return Err(self.malformed(format!(
                    "{i}th Function type number is invalid {type_number}"
                )));
            }
            self.module.function_types.push(type_number);
        }
        Ok(())
    }

    fn parse_resizable_limits(&mut self, kind: LimitsKind) -> ParseResult<Limits> {
        const HAS_MAX: u8 = 1;
        const IS_SHARED: u8 = 1 << 1;
        const IS_64_BIT: u8 = 1 << 2;

        let Some(flags) = self.reader.parse_uint8() else {
            return Err(self.malformed("can't parse resizable limits flags"));
        };
        if flags & !0x07 != 0 {
            return Err(self.malformed(format!("resizable limits flag are not valid {flags:02x}")));
        }
        if kind != LimitsKind::Memory && flags & IS_SHARED != 0 {
            return Err(self.malformed("can't use shared limits for non memory"));
        }
        let shared = flags & IS_SHARED != 0;
        if flags & IS_64_BIT != 0 {
            return Err(self.unsupported("64-bit memories and tables are not supported"));
        }
        let initial = self.var_u32(|| "can't parse resizable limits initial page count".into())?;
        let mut maximum = None;
        if flags & HAS_MAX != 0 {
            let value =
                self.var_u32(|| "can't parse resizable limits maximum page count".into())?;
            if initial > value {
                return Err(self.malformed(format!(
                    "resizable limits has an initial page count of {initial} which is greater than its maximum {value}"
                )));
            }
            maximum = Some(value);
        }
        if shared && maximum.is_none() {
            return Err(self.malformed("shared memory must have a maximum size"));
        }
        Ok(Limits {
            initial,
            maximum,
            shared,
        })
    }

    fn parse_table_helper(&mut self, is_import: bool) -> ParseResult<TableType> {
        if self.module.tables.len() >= MAX_TABLES {
            return Err(self.malformed(format!(
                "Table count of {} is too big, maximum {MAX_TABLES}",
                self.module.tables.len()
            )));
        }
        let explicit = match self.reader.peek_int7() {
            None => return Err(self.malformed("can't parse Table information")),
            Some(-0x40) if !is_import => {
                let _ = self.reader.parse_uint8();
                if self.reader.parse_uint8() != Some(0) {
                    return Err(
                        self.malformed("can't parse explicitly initialized Table's reserved byte")
                    );
                }
                true
            }
            Some(_) => false,
        };
        let element_type = match self.read_type_byte() {
            Some(TypeByte::Value(ty)) if ty.is_exception() => {
                return Err(self.unsupported("exception tables"));
            }
            Some(TypeByte::Value(ty)) if ty.is_ref() => ty,
            Some(TypeByte::UnsupportedReference) => {
                return Err(self.unsupported("this reference type is not supported"));
            }
            Some(TypeByte::Value(other)) => {
                return Err(self.malformed(format!(
                    "Table type should be a ref type, got {}",
                    value_kind_name(other)
                )));
            }
            Some(TypeByte::Vector) => {
                return Err(self.malformed("Table type should be a ref type, got V128"));
            }
            Some(TypeByte::Invalid) | None => {
                return Err(self.malformed("can't parse Table type"));
            }
        };
        if !explicit && !is_import && !element_type.is_defaultable() {
            return Err(self.malformed("Table's type must be defaultable"));
        }
        let element = coarse_ref(element_type);
        let limits = self.parse_resizable_limits(LimitsKind::Table)?;
        let init = if explicit {
            let (expr, actual) = self.parse_init_expr()?;
            if !actual.is_subtype_of(element_type) {
                return Err(self.malformed(format!(
                    "Table init_expr opcode of type {} doesn't match table's type {}",
                    actual.kind_name(),
                    element_type.kind()
                )));
            }
            Some(expr)
        } else {
            None
        };
        let table = TableType {
            init,
            element,
            element_type,
            limits,
        };
        self.module.tables.push(table);
        Ok(table)
    }

    fn parse_table(&mut self) -> ParseResult<()> {
        let count = self.var_u32(|| "can't get Table's count".into())?;
        for _ in 0..count {
            self.parse_table_helper(false)?;
        }
        Ok(())
    }

    fn parse_memory_helper(&mut self) -> ParseResult<Limits> {
        if !self.module.memories.is_empty() {
            return Err(self.unsupported("more than one memory is not supported"));
        }
        let limits = self.parse_resizable_limits(LimitsKind::Memory)?;
        if limits.initial > MAX_MEMORY32_PAGES {
            return Err(self.malformed(format!(
                "Memory's initial page count of {} is invalid",
                limits.initial
            )));
        }
        if let Some(maximum) = limits.maximum
            && maximum > MAX_MEMORY32_PAGES
        {
            return Err(self.malformed(format!(
                "Memory's maximum page count of {maximum} is invalid"
            )));
        }
        self.module.memories.push(limits);
        Ok(limits)
    }

    fn parse_memory(&mut self) -> ParseResult<()> {
        let count = self.var_u32(|| "can't parse Memory section's count".into())?;
        if count == 0 {
            return Ok(());
        }
        for _ in 0..count {
            self.parse_memory_helper()?;
        }
        Ok(())
    }

    // --- Globals and constant expressions -----------------------------------

    fn parse_global_type(&mut self) -> ParseResult<GlobalType> {
        let value = self.coarse_value_type(|| "can't get Global's value type".into())?;
        let Some(mutability) = self.reader.parse_uint8() else {
            return Err(self.malformed("can't get Global type's mutability"));
        };
        if mutability > 1 {
            return Err(self.malformed(format!("invalid Global's mutability: 0x{mutability:02x}")));
        }
        Ok(GlobalType {
            value,
            mutable: mutability == 1,
        })
    }

    /// Parses a constant expression of the single-instruction forms
    /// (`parseInitExpr`). Anything the engine would hand to its extended
    /// constant expression parser is unsupported or malformed.
    fn parse_init_expr(&mut self) -> ParseResult<(ConstExpr, ExprType)> {
        const END: u8 = 0x0b;
        let Some(opcode) = self.reader.parse_uint8() else {
            return Err(self.malformed("can't get init_expr's opcode"));
        };
        let (expr, ty) = match opcode {
            0x41 => {
                let Some(constant) = self.reader.parse_var_int32() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's i32.const")
                    );
                };
                (ConstExpr::I32(constant), ExprType::Value(ValType::I32))
            }
            0x42 => {
                let Some(constant) = self.reader.parse_var_int64() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's i64.const")
                    );
                };
                (ConstExpr::I64(constant), ExprType::Value(ValType::I64))
            }
            0x43 => {
                let Some(constant) = self.reader.parse_uint32() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's f32.const")
                    );
                };
                (ConstExpr::F32(constant), ExprType::Value(ValType::F32))
            }
            0x44 => {
                let Some(constant) = self.reader.parse_uint64() else {
                    return Err(
                        self.malformed("can't get constant value for init_expr's f64.const")
                    );
                };
                (ConstExpr::F64(constant), ExprType::Value(ValType::F64))
            }
            0xfd if !crate::wasm::simd_enabled() => {
                return Err(self.malformed("SIMD must be enabled"));
            }
            // v128.const and GC constants.
            0xfd | 0xfb => {
                return Err(self.unsupported("SIMD and GC constant expressions are not supported"));
            }
            0x23 => {
                let Some(index) = self.reader.parse_var_uint32() else {
                    return Err(self.malformed("can't get get_global's index"));
                };
                let Some(global) = self.module.globals.get(index as usize) else {
                    return Err(self.malformed(format!(
                        "get_global's index {index} exceeds the number of globals {}",
                        self.module.globals.len()
                    )));
                };
                if global.ty.mutable {
                    return Err(
                        self.malformed(format!("get_global import kind index {index} is mutable "))
                    );
                }
                (
                    ConstExpr::GlobalGet(index),
                    ExprType::Value(ValType::from_value(global.ty.value)),
                )
            }
            0xd0 => {
                let Some(heap_type) = self.reader.parse_var_int32() else {
                    return Err(
                        self.malformed("ref.null heaptype must be funcref, externref or type_idx")
                    );
                };
                let ref_type = match heap_type {
                    -16 => ValType::FuncRef,
                    -17 => ValType::ExternRef,
                    index if index >= 0 => {
                        ValType::NullableFuncRef(self.reader_index(index).ok_or_else(|| {
                            self.malformed(
                                "ref.null heaptype must be funcref, externref or type_idx",
                            )
                        })?)
                    }
                    // Other abstract heap types.
                    other if self.is_known_heap_type(other) => {
                        return Err(self.unsupported("this heap type is not supported"));
                    }
                    _ => {
                        return Err(self.malformed(
                            "ref.null heaptype must be funcref, externref or type_idx",
                        ));
                    }
                };
                (
                    ConstExpr::RefNull(coarse_ref(ref_type)),
                    ExprType::Value(ref_type),
                )
            }
            0xd2 => {
                let Some(index) = self.reader.parse_var_uint32() else {
                    return Err(self.malformed("can't get ref.func index"));
                };
                let Some(&raw_type) = self.module.function_types.get(index as usize) else {
                    return Err(self.malformed(format!(
                        "ref.func index {index} exceeds the number of functions {}",
                        self.module.function_types.len()
                    )));
                };
                let canonical = self
                    .module
                    .canonical_types
                    .get(raw_type as usize)
                    .copied()
                    .unwrap_or(0);
                (
                    ConstExpr::RefFunc(index),
                    ExprType::NonNullFuncRef(canonical),
                )
            }
            _ => return Err(self.malformed(format!("unknown init_expr opcode {opcode}"))),
        };

        let Some(end_opcode) = self.reader.peek_uint8() else {
            return Err(self.malformed("can't get init_expr's end opcode"));
        };
        if end_opcode == END {
            let _ = self.reader.parse_uint8();
            return Ok((expr, ty));
        }
        // Anything but `end` sends the engine to its extended constant
        // expression parser, a general expression decoder whose accepted
        // language and error offsets are not modelled here.
        Err(self.unsupported("extended constant expressions are not supported"))
    }

    /// Whether a non-`funcref`, non-`externref` heap type immediate names a
    /// valid heap type: an abstract one or a defined type index.
    fn is_known_heap_type(&self, heap_type: i32) -> bool {
        match heap_type {
            -23..=-12 => true,
            0.. => (heap_type as usize) < self.module.types.len(),
            _ => false,
        }
    }

    fn tag_signature(&mut self, n: u32, import: Option<(&str, &str)>) -> ParseResult<u32> {
        let kind = if import.is_some() {
            "Import exception's"
        } else {
            "Exception"
        };
        let attribute = self
            .reader
            .parse_uint8()
            .ok_or_else(|| self.malformed(format!("can't get {n}th {kind} tag type")))?;
        if attribute != 0 {
            let kind = if import.is_some() {
                "Import exception"
            } else {
                "Exception"
            };
            return Err(self.malformed(format!(
                "{n}th {kind} has tag type {attribute} but the only supported tag type is 0"
            )));
        }
        let index = self.var_u32(|| match import {
            Some((module, name)) => format!(
                "can't get {n}th Import's exception signature in module '{module}' field '{name}'"
            ),
            None => format!("can't get {n}th Exception's type number"),
        })?;
        let Some(ty) = self.module.types.get(index as usize) else {
            return Err(self.malformed(match import{
                Some((module,name))=>format!("invalid exception signature for {n}th Import, {index} is out of range of {} in module '{module}' field '{name}'",self.module.types.len()),
                None=>format!("{n}th Exception type number is invalid {index}"),
            }));
        };
        if !ty.results.is_empty() {
            return Err(self.malformed(format!(
                "{n}th Exception type cannot have a non-void return type {index}"
            )));
        }
        Ok(index)
    }

    fn parse_tags(&mut self) -> ParseResult<()> {
        let count = self.var_u32(|| "can't get Exception section's count".into())?;
        if count > 1_000_000 {
            return Err(self.malformed(format!(
                "Exception section's count is too big {count} maximum 1000000"
            )));
        }
        for n in 0..count {
            let signature = self.tag_signature(n, None)?;
            self.module.tag_types.push(signature);
        }
        Ok(())
    }

    fn parse_global(&mut self) -> ParseResult<()> {
        let global_count = self.var_u32(|| "can't get Global section's count".into())?;
        if global_count as usize > MAX_GLOBALS {
            return Err(self.malformed(format!(
                "Global section's count is too big {global_count} maximum {MAX_GLOBALS}"
            )));
        }
        self.module.globals.reserve(self.capacity_for(global_count));
        for _ in 0..global_count {
            let ty = self.parse_global_type()?;
            let (init, init_type) = self.parse_init_expr()?;
            let expected = ValType::from_value(ty.value);
            if !init_type.is_subtype_of(expected) {
                return Err(self.malformed(format!(
                    "Global init_expr opcode of type {} doesn't match global's type {}",
                    init_type.kind_name(),
                    value_kind_name(expected)
                )));
            }
            self.module.globals.push(Global {
                ty,
                init: Some(init),
            });
        }
        Ok(())
    }

    // --- Exports and start --------------------------------------------------

    fn parse_export(&mut self) -> ParseResult<()> {
        let export_count = self.var_u32(|| "can't get Export section's count".into())?;
        if export_count as usize > MAX_EXPORTS {
            return Err(self.malformed(format!(
                "Export section's count is too big {export_count} maximum {MAX_EXPORTS}"
            )));
        }
        self.module.exports.reserve(self.capacity_for(export_count));
        let mut export_names: HashSet<&'a str> =
            HashSet::with_capacity(self.capacity_for(export_count));
        for export_number in 0..export_count {
            let field_len =
                self.var_u32(|| format!("can't get {export_number}th Export's field name length"))?;
            let name = self.consume_name(field_len, || {
                format!("can't get {export_number}th Export's field name of length {field_len}")
            })?;
            if !export_names.insert(name) {
                return Err(self.malformed(format!("duplicate export: '{name}'")));
            }
            let kind = self.parse_external_kind(|| {
                format!("can't get {export_number}th Export's kind, named '{name}'")
            })?;
            let index = self.var_u32(|| {
                format!("can't get {export_number}th Export's kind index, named '{name}'")
            })?;
            let kind = match kind {
                0 => {
                    let size = self.module.function_types.len();
                    if index as usize >= size {
                        return Err(self.malformed(format!(
                            "{export_number}th Export has invalid function number {index} it exceeds the function index space {size}, named '{name}'"
                        )));
                    }
                    ExternalKind::Func
                }
                1 => {
                    if index as usize >= self.module.tables.len() {
                        return Err(self.malformed(format!(
                            "can't export Table {index} there are {} Tables",
                            self.module.tables.len()
                        )));
                    }
                    ExternalKind::Table
                }
                2 => {
                    if index as usize >= self.module.memories.len() {
                        return Err(self.malformed(format!(
                            "can't export Memory {index} there are {} Memories",
                            self.module.memories.len()
                        )));
                    }
                    ExternalKind::Memory
                }
                4 => {
                    let size = self.module.tag_types.len();
                    if index as usize >= size {
                        return Err(self.malformed(format!("{export_number}th Export has invalid exception number {index} it exceeds the exception index space {size}, named '{name}'")));
                    }
                    ExternalKind::Tag
                }
                _ => {
                    if index as usize >= self.module.globals.len() {
                        return Err(self.malformed(format!(
                            "{export_number}th Export has invalid global number {index} it exceeds the globals count {}, named '{name}'",
                            self.module.globals.len()
                        )));
                    }
                    ExternalKind::Global
                }
            };
            self.module.exports.push(Export { name, kind, index });
        }
        Ok(())
    }

    fn parse_start(&mut self) -> ParseResult<()> {
        let start = self.var_u32(|| "can't get Start index".into())?;
        let size = self.module.function_types.len();
        if start as usize >= size {
            return Err(self.malformed(format!(
                "Start index {start} exceeds function index space {size}"
            )));
        }
        let signature = &self.module.types[self.module.function_types[start as usize] as usize];
        if !signature.params.is_empty() {
            return Err(self.malformed("Start function can't have arguments"));
        }
        if !signature.results.is_empty() {
            return Err(self.malformed("Start function can't return a value"));
        }
        self.module.start = Some(start);
        Ok(())
    }

    // --- Elements -----------------------------------------------------------

    /// `validateElementTableIdx`: the table exists and holds `element`s.
    fn validate_element_table(&self, table: u32, element: ValType) -> ParseResult<()> {
        let Some(table_type) = self.module.tables.get(table as usize) else {
            return Err(self.malformed(format!(
                "Element section for Table {table} exceeds available Table {}",
                self.module.tables.len()
            )));
        };
        if !element.is_subtype_of(table_type.element_type) {
            return Err(self.malformed(format!(
                "Table {table} must have type '{}' to have an element section",
                ref_type_name(element)
            )));
        }
        Ok(())
    }

    /// An `i32` constant expression, for segment offsets.
    fn parse_i32_init_expr(&mut self, message: &str) -> ParseResult<ConstExpr> {
        let (expr, ty) = self.parse_init_expr()?;
        if !matches!(ty, ExprType::Value(ValType::I32)) {
            return Err(self.malformed(message));
        }
        Ok(expr)
    }

    fn parse_element_kind(&mut self) -> ParseResult<()> {
        let Some(kind) = self.reader.parse_uint8() else {
            return Err(self.malformed("can't get element kind"));
        };
        if kind != 0 {
            return Err(self.malformed("element kind must be zero"));
        }
        Ok(())
    }

    fn parse_index_count(&mut self, element_number: u32) -> ParseResult<u32> {
        let count = self
            .var_u32(|| format!("can't get {element_number}th index count for Element section"))?;
        if count as usize > MAX_TABLE_ENTRIES {
            return Err(self.malformed(format!(
                "Element section's {element_number}th index count of {count} is too big, maximum {MAX_TABLE_ENTRIES}"
            )));
        }
        Ok(count)
    }

    fn parse_element_indexes(
        &mut self,
        count: u32,
        element_number: u32,
    ) -> ParseResult<Vec<ConstExpr>> {
        let mut items = Vec::with_capacity(self.capacity_for(count));
        for index in 0..count {
            let function = self.var_u32(|| {
                format!("can't get Element section's {element_number}th element's {index}th index")
            })?;
            let size = self.module.function_types.len();
            if function as usize >= size {
                return Err(self.malformed(format!(
                    "Element section's {element_number}th element's {index}th index is {function} which exceeds the function index space size of {size}"
                )));
            }
            items.push(ConstExpr::RefFunc(function));
        }
        Ok(items)
    }

    fn parse_element_expressions(
        &mut self,
        element: ValType,
        count: u32,
        element_number: u32,
    ) -> ParseResult<Vec<ConstExpr>> {
        let mut items = Vec::with_capacity(self.capacity_for(count));
        for _ in 0..count {
            let (expr, ty) = self.parse_init_expr()?;
            if !ty.is_subtype_of(element) {
                return Err(self.malformed(format!(
                    "Element section's {element_number}th element's init_expr opcode of type {} doesn't match element's type {}",
                    ty.kind_name(),
                    value_kind_name(element)
                )));
            }
            items.push(expr);
        }
        Ok(items)
    }

    /// A reference type for an element segment (`parseRefType`).
    fn parse_element_ref_type(&mut self) -> ParseResult<ValType> {
        match self.read_type_byte() {
            Some(TypeByte::Value(ty)) if ty.is_exception() => {
                Err(self.unsupported("exception element segments"))
            }
            Some(TypeByte::Value(ty)) if ty.is_ref() => Ok(ty),
            Some(TypeByte::Value(_)) => Err(self.malformed("can't parse reftype in elem section")),
            Some(TypeByte::UnsupportedReference) => {
                Err(self.unsupported("this reference type is not supported"))
            }
            _ => Err(self.malformed("can't parse reftype in elem section")),
        }
    }

    fn parse_element(&mut self) -> ParseResult<()> {
        const OFFSET_MESSAGE: &str = "Element init_expr must produce an i32";
        let element_count = self.var_u32(|| "can't get Element section's count".into())?;
        if element_count as usize > MAX_TABLE_ENTRIES {
            return Err(self.malformed(format!(
                "Element section's count is too big {element_count} maximum {MAX_TABLE_ENTRIES}"
            )));
        }
        self.module
            .elements
            .reserve(self.capacity_for(element_count));
        // Function-index forms have the engine's `(ref func)` element type;
        // expression forms carry the type they declare.
        let funcref = ValType::FuncRef;
        let non_null_funcref = ValType::NonNullAbstractFuncRef;
        for element_number in 0..element_count {
            let flags = self.var_u32(|| {
                format!("can't get {element_number}th Element reserved byte, which should be element flags")
            })?;
            let segment = match flags {
                // Active, table 0, function indexes.
                0x00 => {
                    self.validate_element_table(0, non_null_funcref)?;
                    let offset = self.parse_i32_init_expr(OFFSET_MESSAGE)?;
                    let count = self.parse_index_count(element_number)?;
                    let items = self.parse_element_indexes(count, element_number)?;
                    ElementSegment {
                        mode: ElementMode::Active { table: 0, offset },
                        element: RefType::FuncRef,
                        element_type: non_null_funcref,
                        items,
                    }
                }
                // Passive or declarative, function indexes.
                0x01 | 0x03 => {
                    self.parse_element_kind()?;
                    let count = self.parse_index_count(element_number)?;
                    let items = self.parse_element_indexes(count, element_number)?;
                    ElementSegment {
                        mode: if flags == 0x01 {
                            ElementMode::Passive
                        } else {
                            ElementMode::Declarative
                        },
                        element: RefType::FuncRef,
                        element_type: non_null_funcref,
                        items,
                    }
                }
                // Active, explicit table, function indexes.
                0x02 => {
                    let table = self
                        .var_u32(|| format!("can't get {element_number}th Element table index"))?;
                    self.validate_element_table(table, non_null_funcref)?;
                    let offset = self.parse_i32_init_expr(OFFSET_MESSAGE)?;
                    self.parse_element_kind()?;
                    let count = self.parse_index_count(element_number)?;
                    let items = self.parse_element_indexes(count, element_number)?;
                    ElementSegment {
                        mode: ElementMode::Active { table, offset },
                        element: RefType::FuncRef,
                        element_type: non_null_funcref,
                        items,
                    }
                }
                // Active, table 0, expressions.
                0x04 => {
                    self.validate_element_table(0, funcref)?;
                    let offset = self.parse_i32_init_expr(OFFSET_MESSAGE)?;
                    let count = self.parse_index_count(element_number)?;
                    let items = self.parse_element_expressions(funcref, count, element_number)?;
                    ElementSegment {
                        mode: ElementMode::Active { table: 0, offset },
                        element: RefType::FuncRef,
                        element_type: funcref,
                        items,
                    }
                }
                // Passive or declarative, reference type and expressions.
                0x05 | 0x07 => {
                    let element_type = self.parse_element_ref_type()?;
                    let count = self.parse_index_count(element_number)?;
                    let items =
                        self.parse_element_expressions(element_type, count, element_number)?;
                    ElementSegment {
                        mode: if flags == 0x05 {
                            ElementMode::Passive
                        } else {
                            ElementMode::Declarative
                        },
                        element: coarse_ref(element_type),
                        element_type,
                        items,
                    }
                }
                // Active, explicit table, reference type and expressions.
                0x06 => {
                    let table = self
                        .var_u32(|| format!("can't get {element_number}th Element table index"))?;
                    if table as usize >= self.module.tables.len() {
                        return Err(self.malformed(format!(
                            "Element section for Table {table} exceeds available Table {}",
                            self.module.tables.len()
                        )));
                    }
                    let offset = self.parse_i32_init_expr(OFFSET_MESSAGE)?;
                    let element_type = self.parse_element_ref_type()?;
                    self.validate_element_table(table, element_type)?;
                    let count = self.parse_index_count(element_number)?;
                    let items =
                        self.parse_element_expressions(element_type, count, element_number)?;
                    ElementSegment {
                        mode: ElementMode::Active { table, offset },
                        element: coarse_ref(element_type),
                        element_type,
                        items,
                    }
                }
                _ => {
                    return Err(self.malformed(format!(
                        "can't get {element_number}th Element reserved byte"
                    )));
                }
            };
            self.module.elements.push(segment);
        }
        Ok(())
    }

    // --- Data ---------------------------------------------------------------

    fn parse_data(&mut self) -> ParseResult<()> {
        const OFFSET_MESSAGE: &str = "Data init_expr must produce an i32";
        let segment_count = self.var_u32(|| "can't get Data section's count".into())?;
        if segment_count as usize > MAX_DATA_SEGMENTS {
            return Err(self.malformed(format!(
                "Data section's count is too big {segment_count} maximum {MAX_DATA_SEGMENTS}"
            )));
        }
        if let Some(data_count) = self.module.data_count
            && segment_count != data_count
        {
            return Err(self.malformed(format!(
                "Data section's count {segment_count} is different from Data Count section's count {data_count}"
            )));
        }
        self.module.data.reserve(self.capacity_for(segment_count));
        for segment_number in 0..segment_count {
            let flag =
                self.var_u32(|| format!("can't get {segment_number}th Data segment's flag"))?;
            let memory = match flag {
                0 => Some(0),
                1 => None,
                2 => Some(
                    self.var_u32(|| format!("can't get {segment_number}th Data segment's index"))?,
                ),
                _ => {
                    return Err(
                        self.malformed(format!("unknown {segment_number}th Data segment's flag"))
                    );
                }
            };
            let mode = match memory {
                Some(memory) => {
                    if memory as usize >= self.module.memories.len() {
                        return Err(self.malformed(format!(
                            "{segment_number}th Data segment has index {memory} which exceeds the number of Memories {}",
                            self.module.memories.len()
                        )));
                    }
                    let offset = self.parse_i32_init_expr(OFFSET_MESSAGE)?;
                    DataMode::Active { memory, offset }
                }
                None => DataMode::Passive,
            };
            let length = self.var_u32(|| {
                format!("can't get {segment_number}th Data segment's data byte length")
            })?;
            if length as usize > MAX_MODULE_SIZE {
                return Err(self.malformed(format!(
                    "{segment_number}th Data segment's data byte length is too big {length} maximum {MAX_MODULE_SIZE}"
                )));
            }
            if self.reader.remaining().len() < length as usize {
                return Err(self.malformed(format!(
                    "can't get data bytes from {segment_number}th Data segment"
                )));
            }
            let start = self.position();
            self.skip(length as usize);
            self.module.data.push(DataSegment {
                mode,
                bytes: start..start + length as usize,
            });
        }
        Ok(())
    }

    fn parse_data_count(&mut self) -> ParseResult<()> {
        let count = self.var_u32(|| "can't get Data Count section's count".into())?;
        if count as usize > MAX_DATA_SEGMENTS {
            return Err(self.malformed(format!(
                "Data Count section's count is too big {count} maximum {MAX_DATA_SEGMENTS}"
            )));
        }
        self.module.data_count = Some(count);
        Ok(())
    }

    // --- Custom sections ----------------------------------------------------

    fn parse_custom(&mut self) -> ParseResult<()> {
        let number = self.module.custom_sections.len() + 1;
        let name_len =
            self.var_u32(|| format!("can't get {number}th custom section's name length"))?;
        let name = self.consume_name(name_len, || {
            format!("nameLen get {number}th custom section's name of length {name_len}")
        })?;
        let payload_len = self.reader.remaining().len();
        let start = self.position();
        self.skip(payload_len);
        self.module.custom_sections.push(CustomSection {
            name,
            payload: start..start + payload_len,
        });
        Ok(())
    }
}
