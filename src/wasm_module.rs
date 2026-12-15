// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// all under Source/JavaScriptCore/wasm/:
//   WasmStreamingParser.cpp  (module framing, code section function table)
//   WasmStreamingParser.h    (state names and header constants)
//   WasmSections.h           (section ids, ordering numbers and names)
//   WasmLimits.h             (count and size limits)
//   WasmFormat.h and PageCount.h (memory page limit)
//
// Notice of WasmStreamingParser.cpp:
//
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
// Notice of WasmStreamingParser.h:
//
// Copyright (C) 2018 Yusuke Suzuki <yusukesuzuki@slowstart.org>.
// Copyright (C) 2023-2025 Apple Inc. All rights reserved.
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
// Notice of WasmSections.h:
//
// Copyright (C) 2016 Apple Inc. All rights reserved.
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
// Notice of WasmLimits.h:
//
// Copyright (C) 2017 Apple Inc. All rights reserved.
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
//! WebAssembly module framing and section parsing.
//!
//! This is the structural half of `WebAssembly.validate`: it checks the module
//! header, section order and framing, and parses every section of the MVP
//! module format (plus reference types, multi-value and bulk-memory segment
//! forms) into a [`Module`] that borrows from the input. It follows
//! `JSC::Wasm::StreamingParser` (framing and the code section's function
//! table) and `JSC::Wasm::SectionParser` (section contents), fed by the byte
//! primitives in [`crate::wasm::Reader`].
//!
//! # What is and is not checked
//!
//! * Checked, with the same failure offsets and (mostly) messages as
//!   JavaScriptCore: header, section ids, order and duplicates, section sizes,
//!   every section's contents and count limits, UTF-8 names, duplicate export
//!   names, index-space bounds for types, functions, tables, memories,
//!   globals, start function signature, element and data segment forms,
//!   constant expressions, the data count section, the code section's function
//!   count and framing, and function and data counts at the end of the module.
//! * **Not checked:** function bodies. The code section is framed (each body's
//!   byte range is recorded) but never decoded, so a module this parser
//!   accepts may still be rejected by `WebAssembly.validate`. Name, branch hint
//!   and source mapping custom sections are not interpreted.
//!
//! Function signatures may use the typed function references `(ref $t)` and
//! `(ref null $t)`; the heap type must name an earlier function type, and
//! structurally identical function types share one canonical index (the
//! engine's canonical RTT). [`Module::type_signatures`] keeps the precise
//! types beside the coarse [`FuncType`]s.
//!
//! Tables and element segments carry their precise reference type too, so a
//! typed function table can be declared and used with `call_indirect`.
//!
//! * **Unsupported forms** are reported as [`ErrorKind::Unsupported`], never as
//!   success: GC types (`rec`, `sub`, `struct`, `array`), GC heap types,
//!   exception tables, typed and non-null references in globals, `v128`, 64-bit memories
//!   and tables, more than one memory, extended constant
//!   expressions, `v128`/GC constants. JavaScriptCore accepts these, so an `Unsupported`
//!   result carries no claim about validity.
//!
//! Allocation is proportional to the input: declared counts are never trusted
//! for pre-allocation beyond the bytes that remain, names and data are
//! borrowed from the input, and function bodies are byte ranges.
//!
//! The native engine's messages are reproduced where practical, so
//! [`Error`]'s `Display` for a [`ErrorKind::Malformed`] error normally equals
//! the text of the engine's `CompileError`.

mod section_parser;
pub mod types;

use types::Heap;
pub use types::{Composite, Field, GcHeap, Storage, TypeDef};

#[cfg(test)]
mod differential;
#[cfg(test)]
mod tests;

use core::fmt;
use core::ops::Range;

use crate::wasm::leb_decoder::decode_uint32;

/// Maximum number of types in the type section (`maxTypes`).
pub const MAX_TYPES: usize = 1_000_000;
/// Maximum number of functions in the function section (`maxFunctions`).
pub const MAX_FUNCTIONS: usize = 1_000_000;
/// Maximum number of imports (`maxImports`).
pub const MAX_IMPORTS: usize = 1_000_000;
/// Maximum number of exports (`maxExports`).
pub const MAX_EXPORTS: usize = 1_000_000;
/// Maximum number of globals declared in the global section (`maxGlobals`).
pub const MAX_GLOBALS: usize = 1_000_000;
/// Maximum number of data segments (`maxDataSegments`).
pub const MAX_DATA_SEGMENTS: usize = 100_000;
/// Maximum number of tables (`maxTables`).
pub const MAX_TABLES: usize = 100_000;
/// Maximum size of a module in bytes (`maxModuleSize`).
pub const MAX_MODULE_SIZE: usize = 1024 * 1024 * 1024;
/// Maximum size of one function body in bytes (`maxFunctionSize`).
pub const MAX_FUNCTION_SIZE: usize = 7_654_321;
/// Maximum number of parameters of a function type (`maxFunctionParams`).
pub const MAX_FUNCTION_PARAMS: usize = 1000;
/// Maximum number of results of a function type (`maxFunctionReturns`).
pub const MAX_FUNCTION_RETURNS: usize = 1000;
/// Maximum number of elements in an element segment or the element section
/// (`maxTableEntries`).
pub const MAX_TABLE_ENTRIES: usize = 10_000_000;
/// Maximum number of 64 KiB pages of a 32-bit memory
/// (`PageCount::maxMemory32PageCount`).
pub const MAX_MEMORY32_PAGES: u32 = 64 * 1024;

/// Maximum number of 64 KiB pages a 64-bit memory may declare
/// (`PageCount::maxPageCount`).
pub const MAX_MEMORY64_PAGES: u64 = 1 << 48;

/// Maximum number of memories of a module (`maxMemories`).
pub const MAX_MEMORIES: usize = 100;

/// The size of the module header: magic and version.
const MODULE_HEADER_SIZE: usize = 8;
/// The only version number this parser accepts.
const EXPECTED_VERSION_NUMBER: u32 = 1;

/// How an input was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The module is not well formed or fails a structural check that
    /// JavaScriptCore performs. `WebAssembly.validate` returns `false` for it.
    Malformed,
    /// The module uses a form that this parser does not implement. The engine
    /// may accept it; nothing is claimed about its validity.
    Unsupported,
    /// A constant expression does not type-check.
    Invalid,
}

/// A rejected module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// Whether the input is malformed or merely unsupported.
    pub kind: ErrorKind,
    /// Byte offset into the module that the failure is reported at, matching
    /// the offset in JavaScriptCore's message for malformed modules.
    pub offset: usize,
    /// Description of the failure, in the engine's wording where it has one.
    pub message: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            ErrorKind::Malformed => write!(
                f,
                "WebAssembly.Module doesn't parse at byte {}: {}",
                self.offset, self.message
            ),
            ErrorKind::Unsupported => write!(
                f,
                "unsupported WebAssembly feature at byte {}: {}",
                self.offset, self.message
            ),
            ErrorKind::Invalid => {
                write!(f, "WebAssembly.Module doesn't validate: {}", self.message)
            }
        }
    }
}

impl std::error::Error for Error {}

pub(crate) type ParseResult<T> = Result<T, Error>;

pub(crate) fn error(kind: ErrorKind, offset: usize, message: impl Into<String>) -> Error {
    Error {
        kind,
        offset,
        message: message.into(),
    }
}

/// A section id (`JSC::Wasm::Section`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    /// Marks the start of the module; not a real section.
    Begin,
    /// Function signatures (1).
    Type,
    /// Imports (2).
    Import,
    /// Function declarations (3).
    Function,
    /// Tables (4).
    Table,
    /// Memories (5).
    Memory,
    /// Globals (6).
    Global,
    /// Exports (7).
    Export,
    /// Start function (8).
    Start,
    /// Element segments (9).
    Element,
    /// Function bodies (10).
    Code,
    /// Data segments (11).
    Data,
    /// Data segment count (12).
    DataCount,
    /// Exception tags (13).
    Exception,
    /// A custom section (0).
    Custom,
}

impl Section {
    /// Decodes a section id byte (`decodeSection`); `None` for unknown ids.
    pub const fn from_id(id: u8) -> Option<Section> {
        Some(match id {
            0 => Section::Custom,
            1 => Section::Type,
            2 => Section::Import,
            3 => Section::Function,
            4 => Section::Table,
            5 => Section::Memory,
            6 => Section::Global,
            7 => Section::Export,
            8 => Section::Start,
            9 => Section::Element,
            10 => Section::Code,
            11 => Section::Data,
            12 => Section::DataCount,
            13 => Section::Exception,
            _ => return None,
        })
    }

    /// The position of the section in the required order (`orderingNumber`).
    /// The exception section sits between memory and global, and the data
    /// count section between element and code.
    pub(crate) const fn ordering(self) -> u32 {
        match self {
            Section::Begin => 0,
            Section::Type => 1,
            Section::Import => 2,
            Section::Function => 3,
            Section::Table => 4,
            Section::Memory => 5,
            Section::Exception => 6,
            Section::Global => 7,
            Section::Export => 8,
            Section::Start => 9,
            Section::Element => 10,
            Section::DataCount => 11,
            Section::Code => 12,
            Section::Data => 13,
            Section::Custom => 14,
        }
    }

    /// The name the engine prints for the section (`makeString(Section)`).
    pub const fn name(self) -> &'static str {
        match self {
            Section::Begin => "Begin",
            Section::Type => "Type",
            Section::Import => "Import",
            Section::Function => "Function",
            Section::Table => "Table",
            Section::Memory => "Memory",
            Section::Global => "Global",
            Section::Export => "Export",
            Section::Start => "Start",
            Section::Element => "Element",
            Section::Code => "Code",
            Section::Data => "Data",
            Section::DataCount => "DataCount",
            Section::Exception => "Exception",
            Section::Custom => "Custom",
        }
    }
}

/// A reference type supported by this parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RefType {
    /// `funcref`.
    FuncRef,
    /// `externref`.
    ExternRef,
}

/// A value type supported by this parser.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueType {
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `f32`.
    F32,
    /// `f64`.
    F64,
    /// A nullable reference.
    Ref(RefType),
}

/// A value type as the body validator and the section parser type it,
/// including typed function references that [`ValueType`] cannot represent.
///
/// The engine's `Type` keeps the nullability in its kind (`Ref` or `RefNull`)
/// and the heap type in its index; this mirrors that split.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValType {
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `f32`.
    F32,
    /// `f64`.
    F64,
    /// `(ref null func)`.
    FuncRef,
    /// `(ref null extern)`.
    ExternRef,
    /// `(ref $t)`, a non-null function reference to a canonical type index.
    NonNullFuncRef(u32),
    /// `(ref null $t)`.
    NullableFuncRef(u32),
    /// `(ref func)`.
    NonNullAbstractFuncRef,
    /// `(ref extern)`.
    NonNullExternRef,
    /// A nullable exception reference.
    ExnRef,
    /// A non-null exception reference, as delivered by catch_ref.
    NonNullExnRef,
    /// The null-only bottom of the exception hierarchy.
    NoExnRef,
    /// `v128`. A signature holds it as two slots; no reference has it.
    V128,
    /// A reference of the garbage collection hierarchy, nullable or not.
    Gc(bool, GcHeap),
}

impl ValType {
    /// Exception handles use opaque slots internal to Wasm.
    pub fn is_exception(self) -> bool {
        matches!(self.heap(), Some((_, Heap::Exn | Heap::NoExn)))
    }

    /// The type of a coarse [`ValueType`].
    pub fn from_value(value: ValueType) -> ValType {
        match value {
            ValueType::I32 => ValType::I32,
            ValueType::I64 => ValType::I64,
            ValueType::F32 => ValType::F32,
            ValueType::F64 => ValType::F64,
            ValueType::Ref(RefType::FuncRef) => ValType::FuncRef,
            ValueType::Ref(RefType::ExternRef) => ValType::ExternRef,
        }
    }

    /// The type of a coarse reference type.
    pub fn from_ref(reference: RefType) -> ValType {
        ValType::from_value(ValueType::Ref(reference))
    }

    /// The reference type to `heap`.
    pub(crate) fn reference(nullable: bool, heap: Heap) -> ValType {
        match (heap, nullable) {
            (Heap::Func, true) => ValType::FuncRef,
            (Heap::Func, false) => ValType::NonNullAbstractFuncRef,
            (Heap::FuncType(index), true) => ValType::NullableFuncRef(index),
            (Heap::FuncType(index), false) => ValType::NonNullFuncRef(index),
            (Heap::Extern, true) => ValType::ExternRef,
            (Heap::Extern, false) => ValType::NonNullExternRef,
            (Heap::Exn, true) => ValType::ExnRef,
            (Heap::Exn, false) => ValType::NonNullExnRef,
            (Heap::NoExn, true) => ValType::NoExnRef,
            (Heap::NoExn, false) => ValType::Gc(false, GcHeap::NoExn),
            (Heap::Gc(heap), nullable) => ValType::Gc(nullable, heap),
        }
    }

    /// A reference type's nullability and heap type.
    pub(crate) fn heap(self) -> Option<(bool, Heap)> {
        Some(match self {
            ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64 | ValType::V128 => {
                return None;
            }
            ValType::FuncRef => (true, Heap::Func),
            ValType::NonNullAbstractFuncRef => (false, Heap::Func),
            ValType::NullableFuncRef(index) => (true, Heap::FuncType(index)),
            ValType::NonNullFuncRef(index) => (false, Heap::FuncType(index)),
            ValType::ExternRef => (true, Heap::Extern),
            ValType::NonNullExternRef => (false, Heap::Extern),
            ValType::ExnRef => (true, Heap::Exn),
            ValType::NonNullExnRef => (false, Heap::Exn),
            ValType::NoExnRef => (true, Heap::NoExn),
            ValType::Gc(nullable, GcHeap::NoExn) => (nullable, Heap::NoExn),
            ValType::Gc(nullable, heap) => (nullable, Heap::Gc(heap)),
        })
    }

    /// The coarse type used by consumers that predate typed references: every
    /// function reference is a `funcref`, and every other reference has the
    /// slot encoding of an `externref`. `v128` has no coarse type.
    pub fn coarse(self) -> Option<ValueType> {
        Some(match self {
            ValType::V128 => return None,
            ValType::I32 => ValueType::I32,
            ValType::I64 => ValueType::I64,
            ValType::F32 => ValueType::F32,
            ValType::F64 => ValueType::F64,
            _ if self.is_func() => ValueType::Ref(RefType::FuncRef),
            _ => ValueType::Ref(RefType::ExternRef),
        })
    }

    /// Whether this is a reference type.
    pub fn is_ref(self) -> bool {
        self.heap().is_some()
    }

    /// Whether this is a nullable reference.
    pub fn is_nullable(self) -> bool {
        self.heap().is_some_and(|(nullable, _)| nullable)
    }

    /// Whether this is a reference in the function hierarchy.
    pub fn is_func(self) -> bool {
        matches!(
            self.heap(),
            Some((_, Heap::Func | Heap::FuncType(_) | Heap::Gc(GcHeap::NoFunc)))
        )
    }

    /// The engine's `isDefaultableType`: nullable references and numbers are
    /// defaultable, non-null references are not.
    pub fn is_defaultable(self) -> bool {
        !self.is_ref() || self.is_nullable()
    }

    /// Whether a value of type `self` may be used where `other` is expected,
    /// in the module that defines `types`.
    pub fn is_subtype_of(self, other: ValType, types: &[TypeDef]) -> bool {
        match (self.heap(), other.heap()) {
            (Some((nullable, sub)), Some((accepts_null, sup))) => {
                (accepts_null || !nullable) && types::heap_matches(sub, sup, types)
            }
            _ => self == other,
        }
    }

    /// The type as the function-body validator prints it
    /// (`typeToStringModuleRelative`).
    pub fn describe(self) -> String {
        let Some((nullable, heap)) = self.heap() else {
            return self.kind().into();
        };
        let heap = match heap {
            Heap::Func => "func".into(),
            Heap::FuncType(index) => format!("<func:{index}>"),
            Heap::Extern => "extern".into(),
            Heap::Exn => "exn".into(),
            Heap::NoExn => "noexnref".into(),
            Heap::Gc(gc) => match gc {
                GcHeap::Any => "any".into(),
                GcHeap::Eq => "eq".into(),
                GcHeap::I31 => "i31".into(),
                GcHeap::Struct => "struct".into(),
                GcHeap::Array => "array".into(),
                GcHeap::None => "none".into(),
                GcHeap::NoFunc => "nofunc".into(),
                GcHeap::NoExtern => "noextern".into(),
                GcHeap::NoExn => "noexnref".into(),
                GcHeap::StructType(index) => format!("<struct:{index}>"),
                GcHeap::ArrayType(index) => format!("<array:{index}>"),
            },
        };
        format!("(ref {}{heap})", if nullable { "null " } else { "" })
    }

    /// The type's `TypeKind`, as the engine prints it.
    pub fn kind(self) -> &'static str {
        match self {
            ValType::I32 => "I32",
            ValType::I64 => "I64",
            ValType::F32 => "F32",
            ValType::F64 => "F64",
            ValType::V128 => "V128",
            _ if self.is_nullable() => "RefNull",
            _ => "Ref",
        }
    }
}

/// A function type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuncType {
    /// Parameter types.
    pub params: Vec<ValueType>,
    /// Result types.
    pub results: Vec<ValueType>,
}

/// The precise parameter and result types of a function type, including typed
/// function references. One entry per [`FuncType`] in [`Module::type_signatures`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FuncTypePrecise {
    /// Parameter types.
    pub params: Vec<ValType>,
    /// Result types.
    pub results: Vec<ValType>,
}

/// Size limits of a table or memory, in elements or 64 KiB pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Initial size.
    pub initial: u32,
    /// Maximum size, if declared.
    pub maximum: Option<u32>,
    /// Shared linear memories require a maximum. Tables are never shared.
    pub shared: bool,
    /// Addressed by `i64` (Memory64). Both sizes above then stop at
    /// `u32::MAX`, which no memory or table of this engine can reach.
    pub is_64: bool,
}

/// A table type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableType {
    /// Explicit fill expression for a defined table, before active segments.
    pub init: Option<ConstExpr>,
    /// Element type, widened to `funcref`/`externref` for consumers that
    /// predate typed references.
    pub element: RefType,
    /// Precise element type, including typed function references.
    pub element_type: ValType,
    /// Size limits.
    pub limits: Limits,
}

/// A global type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalType {
    /// Value type, widened for consumers that predate typed references.
    pub value: ValueType,
    /// The declared value type.
    pub precise: ValType,
    /// Whether the global is mutable.
    pub mutable: bool,
}

/// What an import brings in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportDesc {
    /// A function of the given type index.
    Func(u32),
    /// A table.
    Table(TableType),
    /// A memory (size limits in pages).
    Memory(Limits),
    /// A global.
    Global(GlobalType),
    /// Exception tag with a void function signature.
    Tag(u32),
}

/// An import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import<'a> {
    /// Module name.
    pub module: &'a str,
    /// Field name.
    pub name: &'a str,
    /// What is imported.
    pub desc: ImportDesc,
}

/// The kind of an exported definition (`ExternalKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalKind {
    /// A function.
    Func,
    /// A table.
    Table,
    /// A memory.
    Memory,
    /// A global.
    Global,
    /// An exception tag.
    Tag,
}

/// An export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export<'a> {
    /// Export name; unique within the module.
    pub name: &'a str,
    /// Kind of definition.
    pub kind: ExternalKind,
    /// Index in the matching index space.
    pub index: u32,
}

/// A constant expression: the single-instruction forms of the MVP and
/// reference types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstExpr {
    /// `i32.const`.
    I32(i32),
    /// `i64.const`.
    I64(i64),
    /// `f32.const`, as raw bits.
    F32(u32),
    /// `f64.const`, as raw bits.
    F64(u64),
    /// `global.get` of an earlier immutable global.
    GlobalGet(u32),
    /// `ref.null` of a reference type.
    RefNull(RefType),
    /// `ref.func`.
    RefFunc(u32),
    /// Instructions that need a stack, in [`Module::const_exprs`].
    Extended(u32),
}

/// A global in the global index space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Global {
    /// Its type.
    pub ty: GlobalType,
    /// Its initialiser; `None` for an imported global.
    pub init: Option<ConstExpr>,
}

/// How an element segment is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementMode {
    /// Copied into a table at instantiation.
    Active {
        /// Target table.
        table: u32,
        /// Offset into the table.
        offset: ConstExpr,
    },
    /// Available to `table.init`.
    Passive,
    /// Only declares its functions for `ref.func`.
    Declarative,
}

/// An element segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementSegment {
    /// Use of the segment.
    pub mode: ElementMode,
    /// Element type, widened to `funcref`/`externref` for consumers that
    /// predate typed references. Function-index forms are `(ref func)`.
    pub element: RefType,
    /// Precise element type, including typed function references.
    pub element_type: ValType,
    /// Items; function-index forms are normalised to `ConstExpr::RefFunc`.
    pub items: Vec<ConstExpr>,
}

/// An instruction of an extended constant expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstOp {
    I32(i32),
    I64(i64),
    F32(u32),
    F64(u64),
    /// The low and high halves of a `v128.const`.
    V128(u64, u64),
    GlobalGet(u32),
    RefNull(RefType),
    RefFunc(u32),
    I32Add,
    I32Sub,
    I32Mul,
    I64Add,
    I64Sub,
    I64Mul,
    /// The struct and array instructions name a canonical type index.
    StructNew(u32),
    StructNewDefault(u32),
    ArrayNew(u32),
    ArrayNewDefault(u32),
    ArrayNewFixed(u32, u32),
    RefI31,
}

/// How a data segment is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataMode {
    /// Copied into a memory at instantiation.
    Active {
        /// Target memory.
        memory: u32,
        /// Offset into the memory.
        offset: ConstExpr,
    },
    /// Available to `memory.init`.
    Passive,
}

/// A data segment. The bytes stay in the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataSegment {
    /// Use of the segment.
    pub mode: DataMode,
    /// Range of the segment's bytes in the module.
    pub bytes: Range<usize>,
}

/// A custom section. The payload stays in the input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomSection<'a> {
    /// Section name.
    pub name: &'a str,
    /// Range of the payload (after the name) in the module.
    pub payload: Range<usize>,
}

/// Where a section sits in the module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionInfo {
    /// Which section.
    pub section: Section,
    /// Offset of the section id byte.
    pub offset: usize,
    /// Range of the section's payload, after the size field.
    pub payload: Range<usize>,
}

/// A parsed module. All offsets and ranges are byte positions in the input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Module<'a> {
    /// Sections in the order they appear.
    pub sections: Vec<SectionInfo>,
    /// Function types, with typed references widened to their coarse types.
    pub types: Vec<FuncType>,
    /// The precise parameter and result types of each of [`types`](Self::types),
    /// same order and length.
    pub type_signatures: Vec<FuncTypePrecise>,
    /// Maps each type index to the first type index with the same precise
    /// structure, the engine's canonical RTT.
    pub canonical_types: Vec<u32>,
    /// What each type index defines, same order and length.
    pub type_defs: Vec<TypeDef>,
    /// The process-wide identity of each type: equal for two types, of any
    /// modules, exactly when their recursion groups are.
    pub type_ids: Vec<u32>,
    /// Imports in order.
    pub imports: Vec<Import<'a>>,
    /// Type index of every function in the function index space: imported
    /// functions first, then the function section's.
    pub function_types: Vec<u32>,
    /// How many of [`function_types`](Self::function_types) are imported.
    pub imported_function_count: usize,
    /// Signature indices of all exception tags in tag index order.
    pub tag_types: Vec<u32>,
    /// Size of the imported prefix of the tag space.
    pub imported_tag_count: usize,
    /// Byte range of each internal function's body (locals and code, without
    /// the size prefix).
    pub function_bodies: Vec<Range<usize>>,
    /// All tables, imported first.
    pub tables: Vec<TableType>,
    /// How many of [`tables`](Self::tables) are imported.
    pub imported_table_count: usize,
    /// All memories, imported first. At most one is supported.
    pub memories: Vec<Limits>,
    /// How many of [`memories`](Self::memories) are imported.
    pub imported_memory_count: usize,
    /// All globals, imported first.
    pub globals: Vec<Global>,
    /// How many of [`globals`](Self::globals) are imported.
    pub imported_global_count: usize,
    /// Exports in order.
    pub exports: Vec<Export<'a>>,
    /// The start function, if any.
    pub start: Option<u32>,
    /// Element segments.
    pub elements: Vec<ElementSegment>,
    /// The extended constant expressions of the module.
    pub const_exprs: Vec<Vec<ConstOp>>,
    /// Where in the input each allocating instruction of an extended constant
    /// expression ends, by expression and then in order. An error that the
    /// allocation fails with names that byte.
    pub const_allocations: Vec<Vec<usize>>,
    /// Declared data segment count, if a data count section is present.
    pub data_count: Option<u32>,
    /// Data segments.
    pub data: Vec<DataSegment>,
    /// Custom sections in order.
    pub custom_sections: Vec<CustomSection<'a>>,
}

impl Module<'_> {
    /// The heap type a reference to type `index` has.
    pub(crate) fn heap_type(&self, index: u32) -> Option<Heap> {
        let ty = self.type_defs.get(index as usize)?;
        let index = *self.canonical_types.get(index as usize)?;
        Some(match ty.composite {
            Composite::Func => Heap::FuncType(index),
            Composite::Struct(_) => Heap::Gc(GcHeap::StructType(index)),
            Composite::Array(_) => Heap::Gc(GcHeap::ArrayType(index)),
        })
    }

    /// Whether type `index` is a function type.
    pub(crate) fn is_func_type(&self, index: u32) -> bool {
        self.type_defs
            .get(index as usize)
            .is_some_and(TypeDef::is_func)
    }
}

/// Parses and structurally validates a module. See the module documentation
/// for what is and is not checked.
pub fn parse(bytes: &[u8]) -> Result<Module<'_>, Error> {
    parse_with(bytes, true)
}

/// Parses every complete section of a module prefix without the checks that
/// need the whole module (the function and data segment counts). The streaming
/// parser uses it to validate a section as soon as its payload arrives.
pub(crate) fn parse_prefix(bytes: &[u8]) -> Result<Module<'_>, Error> {
    parse_with(bytes, false)
}

fn parse_with(bytes: &[u8], finalize: bool) -> Result<Module<'_>, Error> {
    if bytes.len() > MAX_MODULE_SIZE {
        return Err(error(
            ErrorKind::Malformed,
            0,
            format!("module size is too large, maximum {MAX_MODULE_SIZE}"),
        ));
    }
    parse_header(bytes)?;

    let mut module = Module::default();
    let mut offset = MODULE_HEADER_SIZE;
    let mut previous_known = Section::Begin;
    // Number of functions the code section declared; zero without one.
    let mut code_function_count = 0u32;
    while offset < bytes.len() {
        // Section id. The engine reads it as a `uint7`.
        let section_offset = offset;
        let id = bytes[offset];
        if id >= 0x80 {
            return Err(error(
                ErrorKind::Malformed,
                offset,
                "can't get section byte",
            ));
        }
        let Some(section) = Section::from_id(id) else {
            return Err(error(ErrorKind::Malformed, offset, "invalid section"));
        };
        if previous_known.ordering() >= section.ordering() {
            return Err(error(
                ErrorKind::Malformed,
                offset,
                format!(
                    "invalid section order, {} followed by {}",
                    previous_known.name(),
                    section.name()
                ),
            ));
        }
        if section != Section::Custom {
            previous_known = section;
        }
        offset += 1;

        // Section size.
        let mut cursor = offset;
        let Some(section_length) = decode_uint32(bytes, &mut cursor) else {
            return Err(error(
                ErrorKind::Malformed,
                offset,
                format!("can't get {} section's length", section.name()),
            ));
        };
        let section_length = section_length as usize;
        offset = cursor;

        if section == Section::Code {
            let code = parse_code_section(bytes, offset, section_length, &module)?;
            code_function_count = u32::try_from(code.bodies.len()).unwrap_or(u32::MAX);
            module.sections.push(SectionInfo {
                section,
                offset: section_offset,
                payload: offset..code.end.max(offset),
            });
            module.function_bodies = code.bodies;
            offset = code.end;
            continue;
        }

        if bytes.len() - offset < section_length {
            return Err(error(
                ErrorKind::Malformed,
                offset,
                format!(
                    "{} section of size {} would overflow Module's size",
                    section.name(),
                    section_length
                ),
            ));
        }
        let payload = offset..offset + section_length;
        let consumed = section_parser::parse_section(&mut module, bytes, section, payload.clone())?;
        if consumed != section_length {
            return Err(error(
                ErrorKind::Malformed,
                offset,
                format!("parsing ended before the end of {} section", section.name()),
            ));
        }
        module.sections.push(SectionInfo {
            section,
            offset: section_offset,
            payload,
        });
        offset += section_length;
    }

    // `StreamingParser::finalize`: checks that need the whole module.
    if finalize {
        let end = bytes.len();
        if module.function_bodies.len()
            != module.function_types.len() - module.imported_function_count
        {
            return Err(error(
                ErrorKind::Malformed,
                end,
                format!(
                    "Number of functions parsed ({}) does not match the number of declared functions ({})",
                    code_function_count,
                    module.function_types.len() - module.imported_function_count
                ),
            ));
        }
        if let Some(data_count) = module.data_count
            && module.data.len() != data_count as usize
        {
            return Err(error(
                ErrorKind::Malformed,
                end,
                format!(
                    "Data section's count {} is different from Data Count section's count {}",
                    module.data.len(),
                    data_count
                ),
            ));
        }
    }
    Ok(module)
}

/// Checks the magic number and version (`parseModuleHeader`).
fn parse_header(bytes: &[u8]) -> ParseResult<()> {
    let Some(header) = bytes.first_chunk::<MODULE_HEADER_SIZE>() else {
        return Err(error(
            ErrorKind::Malformed,
            0,
            format!("expected a module of at least {MODULE_HEADER_SIZE} bytes"),
        ));
    };
    if header[..4] != *b"\0asm" {
        return Err(error(
            ErrorKind::Malformed,
            0,
            "module doesn't start with '\\0asm'",
        ));
    }
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if version != EXPECTED_VERSION_NUMBER {
        return Err(error(
            ErrorKind::Malformed,
            0,
            format!("unexpected version number {version} expected {EXPECTED_VERSION_NUMBER}"),
        ));
    }
    Ok(())
}

struct CodeSection {
    bodies: Vec<Range<usize>>,
    /// Offset just past the last function body.
    end: usize,
}

/// Frames the code section the way the streaming parser does: the function
/// count and sizes are read straight from the module, not from a section
/// slice, and only the end of the last body is compared with the declared
/// section size. `offset` is the start of the section payload.
fn parse_code_section(
    bytes: &[u8],
    offset: usize,
    section_length: usize,
    module: &Module<'_>,
) -> ParseResult<CodeSection> {
    let code_offset = offset;
    let mut cursor = offset;
    let Some(function_count) = decode_uint32(bytes, &mut cursor) else {
        return Err(error(
            ErrorKind::Malformed,
            offset,
            "can't get Code section's count",
        ));
    };
    let declared = module.function_types.len() - module.imported_function_count;
    if function_count == u32::MAX {
        return Err(error(
            ErrorKind::Malformed,
            offset,
            format!("Code section's count is too big {function_count}"),
        ));
    }
    if function_count as usize != declared {
        return Err(error(
            ErrorKind::Malformed,
            offset,
            format!(
                "Code section count {function_count} exceeds the declared number of functions {declared}"
            ),
        ));
    }
    let mut bodies = Vec::with_capacity((function_count as usize).min(bytes.len() - cursor));
    if function_count == 0 {
        if code_offset.checked_add(section_length) != Some(cursor) {
            return Err(error(
                ErrorKind::Malformed,
                offset,
                "parsing ended before the end of Code section",
            ));
        }
        return Ok(CodeSection {
            bodies,
            end: cursor,
        });
    }
    let mut position = cursor;
    for index in 0..function_count {
        let mut after_size = position;
        let Some(function_size) = decode_uint32(bytes, &mut after_size) else {
            return Err(error(
                ErrorKind::Malformed,
                position,
                format!("can't get {index}th Code function's size"),
            ));
        };
        let function_size = function_size as usize;
        if function_size > MAX_FUNCTION_SIZE {
            return Err(error(
                ErrorKind::Malformed,
                position,
                format!("Code function's size {function_size} is too big"),
            ));
        }
        if bytes.len() - after_size < function_size {
            return Err(error(
                ErrorKind::Malformed,
                after_size,
                format!("Code function's size {function_size} exceeds the module's remaining size"),
            ));
        }
        let end = after_size + function_size;
        bodies.push(after_size..end);
        if index + 1 == function_count {
            if code_offset.checked_add(section_length) != Some(end) {
                return Err(error(
                    ErrorKind::Malformed,
                    after_size,
                    "parsing ended before the end of Code section",
                ));
            }
            return Ok(CodeSection { bodies, end });
        }
        position = end;
    }
    unreachable!("the loop returns at the last function")
}
