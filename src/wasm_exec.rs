// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// The trap and instantiation failure messages (and which condition raises
// which) are taken from WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b, from
// Source/JavaScriptCore/wasm/WasmExceptionType.h and from
// Source/JavaScriptCore/wasm/js/WebAssemblyModuleRecord.cpp (the order and
// wording of the segment initialisation failures). The conditions under which
// the table instructions trap, fail or return -1 (which bounds are checked,
// the 2^31 limit on a table operand, what a zero-length operation does) follow
// Source/JavaScriptCore/wasm/WasmOperationsInlines.h and
// Source/JavaScriptCore/wasm/WasmIPIntSlowPaths.cpp of the same revision. The
// executor around them is new Rust code under BSD-3-Clause.
//
// Notice of WasmExceptionType.h:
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
// Notice of WebAssemblyModuleRecord.cpp:
//
// Copyright (C) 2016-2021 Apple Inc. All rights reserved.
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
// Notice of WasmOperationsInlines.h:
//
// Copyright (C) 2023 Apple Inc. All rights reserved.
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
// Notice of WasmIPIntSlowPaths.cpp:
//
// Copyright (C) 2023-2024 Apple Inc. All rights reserved.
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

//! Standalone execution of validated WebAssembly modules.
//!
//! [`Instance::new`] parses a module with [`crate::wasm_module`], validates
//! every function body with [`crate::wasm_validate`], translates the bodies
//! into an internal instruction list, builds the module's memory, globals,
//! tables and data, runs the start function, and returns an [`Instance`]
//! whose exported functions can be called with typed arguments:
//!
//! ```
//! use jsc_rs::wasm_exec::{Instance, Value};
//!
//! // (module (func (export "add") (param i32 i32) (result i32)
//! //   local.get 0 local.get 1 i32.add))
//! let module = [
//!     0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f,
//!     0x01, 0x7f, 0x03, 0x02, 0x01, 0x00, 0x07, 0x07, 0x01, 0x03, 0x61, 0x64, 0x64, 0x00, 0x00,
//!     0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
//! ];
//! let mut instance = Instance::new(&module).unwrap();
//! let result = instance.call("add", &[Value::I32(2), Value::I32(40)]).unwrap();
//! assert_eq!(result, [Value::I32(42)]);
//! ```
//!
//! # What runs
//!
//! * the whole numeric instruction set on `i32`, `i64`, `f32` and `f64`,
//!   including the sign extensions and the saturating truncations, with the
//!   engine's traps for division, overflow and truncation;
//! * `block`, `loop`, `if`/`else`, `br`, `br_if`, `br_table`, `return`, block
//!   parameters and multiple results;
//! * locals, mutable and immutable globals, `select`, `drop`;
//! * direct calls and `call_indirect` through `funcref` tables;
//! * `funcref` and `externref` values as parameters, results, locals,
//!   globals and block values ([`Value::FuncRef`], [`Value::ExternRef`]),
//!   with `ref.null`, `ref.is_null` and (for `funcref`) `ref.func`;
//! * tables of either type and the instructions on them: `table.get`, `table.set`,
//!   `table.size`, `table.grow`, `table.fill`, `table.copy`, `table.init` and
//!   `elem.drop`; active segments are applied at instantiation, passive ones
//!   are kept for `table.init`, and both forms of items (function indices and
//!   constant expressions, with `ref.func`, `ref.null` and `global.get`) work;
//! * one linear memory with every load and store, `memory.size`,
//!   `memory.grow` and the bulk operations `memory.init`, `data.drop`,
//!   `memory.copy` and `memory.fill`; active data segments are applied at
//!   instantiation.
//!
//! # What is refused
//!
//! [`Instance::new`] takes only import-free modules; a module with imports is
//! refused unless it is instantiated with [`Instance::with_imports`], which
//! links function, global, memory and `externref` table imports (see Host
//! functions and Shared memory, tables and globals below). An imported
//! `funcref` table is refused either way, and so is an imported function
//! whose type mentions a reference, an imported mutable `funcref` global,
//! and a module that both imports and defines a memory. The Rust host API
//! rejects signatures and table elements that require precise reference
//! contracts. The JS VM supplies these contracts during preparation.
//! Direct, indirect and reference tail calls replace their current frame
//! and charge the target entry against the same fuel budget.
//!
//! # Host functions
//!
//! [`Instance::with_imports`] links the module's function imports against an
//! [`Imports`] of [`HostFunction`]s: Rust closures with a declared signature
//! that may keep state of their own, read and write the instance's memory
//! through [`Caller`], and fail with a [`HostError`]. A host function is
//! reachable by direct call, through `call_indirect`, as an export and as the
//! start function. Its arguments and results are typed and checked exactly;
//! it cannot re-enter the instance. A host failure ends the call as
//! [`CallError::Host`] (or [`InstantiateError::Host`] from the start
//! function) and leaves the instance usable, with everything done before it
//! kept. A host call costs one unit of fuel.
//!
//! ```
//! use jsc_rs::wasm_exec::{HostFunction, Imports, Instance, Value};
//! use jsc_rs::wasm_module::ValueType;
//!
//! // (module (import "env" "twice" (func (param i32) (result i32)))
//! //   (func (export "run") (param i32) (result i32)
//! //     local.get 0 call 0 i32.const 1 i32.add))
//! let module = [
//!     0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01,
//!     0x7f, 0x02, 0x0d, 0x01, 0x03, 0x65, 0x6e, 0x76, 0x05, 0x74, 0x77, 0x69, 0x63, 0x65, 0x00,
//!     0x00, 0x03, 0x02, 0x01, 0x00, 0x07, 0x07, 0x01, 0x03, 0x72, 0x75, 0x6e, 0x00, 0x01, 0x0a,
//!     0x0b, 0x01, 0x09, 0x00, 0x20, 0x00, 0x10, 0x00, 0x41, 0x01, 0x6a, 0x0b,
//! ];
//! let mut imports = Imports::new();
//! imports.function(
//!     "env",
//!     "twice",
//!     HostFunction::new(&[ValueType::I32], &[ValueType::I32], |_, args| match args {
//!         [Value::I32(v)] => Ok(vec![Value::I32(v * 2)]),
//!         _ => unreachable!("the arguments have the declared types"),
//!     }),
//! );
//! let mut instance = Instance::with_imports(&module, imports).unwrap();
//! assert_eq!(instance.call("run", &[Value::I32(20)]).unwrap(), [Value::I32(41)]);
//! ```
//!
//! Link failures use the engine's messages where it has them: a module the
//! imports lack is `import env:f must be an object` and a function they lack
//! is `import function env:f must be callable`. The signature check is this
//! crate's own, because JavaScript functions have no signature.
//!
//! # Shared memory, tables and globals
//!
//! A [`Memory`], a [`Table`] or a [`Global`] is a handle, like the
//! `WebAssembly.Memory`, `WebAssembly.Table` and `WebAssembly.Global` objects
//! of the JavaScript API: cloning it names the same object.
//! [`Imports::memory`], [`Imports::table`] and [`Imports::global`] hand one to a
//! module, which then uses it as its own, so the host and every instance that
//! holds it see each other's changes at once: during a call (a host function
//! sees what the wasm code before it wrote, and the code after it sees what
//! the host wrote or grew), between calls, and after an instantiation that
//! failed half way (the data segments and start function effects already
//! made stay made). [`Instance::exported_memory`],
//! [`Instance::exported_table`] and
//! [`Instance::exported_global`] give back the instance's own objects, which
//! another instance can import. The sharing is `Rc`, `RefCell` and `Cell`,
//! with no `unsafe`. Every access borrows for its own duration only, and the
//! methods of [`Memory`] copy bytes in and out rather than lend them, so the
//! borrows cannot overlap; if one ever did, the access would fail (the
//! executor traps with [`Trap::Inconsistent`]) rather than panic. The
//! handles are `!Send`, like the instance.
//!
//! The link checks and their order are the engine's, in the module's import
//! order, with its messages. An immutable global accepts a global object of
//! its type and mutability, or a plain value ([`Imports::global_value`]) which the
//! module copies; a mutable one accepts only a global object of its type
//! and mutability. The cell of an `externref` global is the host's handle
//! (see [`Value::ExternRef`]), so one is shared as a numeric global is, and
//! [`Global::visit_handle`] and [`Instance::visit_externrefs`] tell a host
//! which handles are in use. The cell of a `funcref` global of an instance is
//! an index into that instance's functions, which means nothing to another,
//! so an immutable `funcref` import is a copy that holds the function the
//! host gave ([`Imports::global_funcref`], [`Imports::global_function`]) as
//! one of the instance's own functions (see [`Instance::add_function`]), and
//! a mutable one, which would have to change in step with the instance that
//! made it, is refused as unsupported (after the engine's checks). A
//! `funcref` global the host makes ([`Global::new`]) holds the host's own
//! numbers, as a host table does, and an exported one is the instance's own
//! ([`Instance::exported_global_index`] says which global an export is, so a
//! host can find the import it is again). A memory import needs a memory at least as large (now, not
//! as first made) as the module's initial size and, if the module declares a
//! maximum, one that has a maximum no larger. A table import needs the same of
//! a table, and the same element type. A table is the entries of one type of
//! reference, and only an `externref` table is shared between instances: an
//! entry of a `funcref` table of an instance is an index into its functions
//! and means nothing to another, so a module that imports a `funcref` table is
//! refused as unsupported (after the engine's checks, so a type that does not
//! match is the link error first). [`Instance::exported_table`] gives either
//! kind: the host reads and writes an instance's `funcref` table with indices
//! of that instance's functions ([`Instance::function_type_at`] says what they
//! are and [`Instance::call_index`] runs one that no export names), and a
//! [`Table`] the host made keeps whatever numbers the host chooses in either
//! kind, for the host to give meaning (see [`Table::visit_handles`]). A [`Table`]
//! has a limit on the entries it may ever hold, which its host chooses when it
//! makes it (an instance's own tables get [`Limits::max_table_entries`]); the
//! module cannot grow it past that, nor past the table's maximum.
//!
//! ```
//! use jsc_rs::wasm_exec::{Imports, Instance, Memory, Value};
//!
//! // (module (import "env" "mem" (memory 1))
//! //   (func (export "store") (param i32 i32)
//! //     local.get 0 local.get 1 i32.store8))
//! let module = [
//!     0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, 0x01, 0x06, 0x01, 0x60, 0x02, 0x7f, 0x7f,
//!     0x00, 0x02, 0x0c, 0x01, 0x03, 0x65, 0x6e, 0x76, 0x03, 0x6d, 0x65, 0x6d, 0x02, 0x00, 0x01,
//!     0x03, 0x02, 0x01, 0x00, 0x07, 0x09, 0x01, 0x05, 0x73, 0x74, 0x6f, 0x72, 0x65, 0x00, 0x00,
//!     0x0a, 0x0b, 0x01, 0x09, 0x00, 0x20, 0x00, 0x20, 0x01, 0x3a, 0x00, 0x00, 0x0b,
//! ];
//! let memory = Memory::new(1, None).unwrap();
//! let mut imports = Imports::new();
//! imports.memory("env", "mem", &memory);
//! let mut instance = Instance::with_imports(&module, imports).unwrap();
//! instance.call("store", &[Value::I32(7), Value::I32(42)]).unwrap();
//! assert_eq!(memory.read(7, 1), Some(vec![42]));
//! ```
//!
//! # Bounds
//!
//! Nothing here recurses on the host stack and nothing allocates without a
//! bound. [`Limits`] caps the call depth, the operand stack, the memory
//! (default 1024 pages), the table sizes and, optionally, the work a call may
//! do ([`Limits::fuel`]). A call that goes past a cap traps; it does not
//! abort. The executor does not use `unsafe` and does not panic: a failed
//! internal consistency check (which a validated module cannot cause) is
//! reported as [`Trap::Inconsistent`] or [`InstantiateError::Inconsistent`].
//!
//! # Differences from the engine
//!
//! `memory.grow` past [`Limits::max_memory_pages`] returns `-1` where the
//! engine would keep growing, and a module whose memory starts larger than
//! the limit is refused. An imported memory is the host's allocation, so it
//! is not refused for being larger than the limit, and the limit bounds only
//! what the instance grows it to (the host's own [`Memory::grow`] is not
//! bound by it, and a memory shared by two instances is bound by each one's
//! limit when that one grows it). A call stack deeper than [`Limits::max_call_depth`]
//! traps with [`Trap::StackOverflow`]; the engine's depth depends on the
//! machine stack, and with host calls in the frames the number of host calls
//! made before the overflow differs too. Floating point results that are NaN
//! carry whatever payload the host produces.
//!
//! `table.grow` fails (returns `-1`) past [`Limits::max_table_entries`] where
//! the engine allows ten million entries, as `memory.grow` does for memory.
//! A `funcref` the executor hands out is an index into the function index
//! space of its instance ([`Value::FuncRef`]), where the engine has a
//! function object; an index the instance does not have is refused on entry
//! ([`CallError::BadFunctionReference`]). An `externref` is an opaque `u32`
//! handle ([`Value::ExternRef`]) where the engine has any JavaScript value;
//! the executor only stores it, copies it and tests it against null, so the
//! differential tests, which use numbers, compare it faithfully.
//!
//! The JavaScript API coerces a plain value given for an imported global (a
//! string, a fraction for an `i32`, a `BigInt` for a number) and this crate
//! does not: a plain value must have the global's own type, and the engine's
//! "must be a number" and "must be a BigInt" messages are given only for the
//! wrong class (a number for `i64`, a `BigInt` for the others); a value of
//! another numeric type is "must be a same type", which is this crate's own.
//! Where the engine reports a `TypeError` for a missing module and a
//! `LinkError` for everything else, [`LinkErrorKind`] says which. Memories of
//! 64-bit address type, atomic instructions, imported `funcref` tables and imported
//! mutable `funcref` globals are not supported, and neither is more than one
//! memory.
//!
//! A host function returns exactly its declared result types. The engine
//! coerces what a JavaScript function returns (`undefined` to `0`, a string
//! to a number) and throws a `TypeError` for a `BigInt` where a number is
//! wanted; this crate reports [`HostErrorKind::BadResults`] instead. A host
//! failure carries a message, not a JavaScript value, and a host function
//! cannot call back into the instance.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use crate::wasm_module::types;
use crate::wasm_module::{
    self, ConstExpr, ConstOp, DataMode, ElementMode, ExternalKind, FuncType, GlobalType,
    ImportDesc, RefType, ValueType,
};
use crate::wasm_validate::{self, ValidateError};

pub(crate) mod compile;
#[cfg(test)]
mod compiler_tests;
pub(crate) mod gc;
mod host;
mod signatures;
pub(crate) use signatures::{Signature, Signatures};
mod interp;
pub(crate) mod numeric;
mod shared;
mod simd;

#[cfg(test)]
mod builder;
#[cfg(test)]
mod data_import_differential;
#[cfg(test)]
mod data_import_tests;
#[cfg(test)]
mod differential;
#[cfg(test)]
mod foreign_tests;
#[cfg(test)]
mod host_differential;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod prepared_tests;
#[cfg(test)]
mod programs;
#[cfg(test)]
mod ref_global_tests;
#[cfg(test)]
mod shared_memory_tests;
#[cfg(test)]
mod table_differential;
#[cfg(test)]
mod table_import_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) mod tier_differential_tests;

pub use host::{
    Caller, HostError, HostErrorKind, HostFunction, Imports, LinkError, LinkErrorKind, Origin,
};
pub use interp::MAX_HOST_DEPTH;
pub(crate) use interp::{Raise, RefAccess};
pub use shared::{
    Global, GlobalError, Memory, MemoryBytes, MemoryBytesMut, MemoryError, SharedMemory, Table,
    TableError,
};

use host::{Linked, Linker};
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
pub(crate) mod transition;
use interp::{State, Stop};

/// Caps on what an instance may consume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The deepest call chain, counting the called function.
    pub max_call_depth: usize,
    /// The most 64-bit operand stack slots (parameters, locals and operands of
    /// every active frame together).
    pub max_stack_slots: usize,
    /// The most pages a memory may have, whatever it declares.
    pub max_memory_pages: u32,
    /// The most entries a table may have, whatever it declares.
    pub max_table_entries: u32,
    /// The work one call (or the start function) may do, counted in calls and
    /// backward branches. [`Trap::OutOfFuel`] ends a call that spends it.
    pub fuel: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_call_depth: 10_000,
            max_stack_slots: 1 << 20,
            max_memory_pages: 1024,
            max_table_entries: 1_000_000,
            fuel: u64::MAX,
        }
    }
}

/// The most entries a table with these limits may ever have: its own maximum
/// if that is below `cap`, else `cap`, and never fewer than it starts with. A
/// host that reserves room for a table asks for this much.
pub fn table_limit(initial: u32, maximum: Option<u32>, cap: u32) -> u32 {
    maximum.map_or(cap, |maximum| maximum.min(cap)).max(initial)
}

/// The slot of a null reference; the slot of a reference to function `f` (or
/// of the `externref` with handle `h`) is `f + 1` (`h + 1`), so the zeroed
/// slot of a fresh local is a null one.
pub(crate) const NULL_REF: u64 = 0;

pub(crate) const INVALID_JS_SIGNATURE: &str =
    "an exported wasm function cannot contain an invalid parameter or return value";
pub(crate) const NULL_HOST_RESULT: &str =
    "Host function incorrectly returned null for a nonnullable reference type";

/// The slot of a reference to function `index`.
pub(crate) fn function_reference(index: u32) -> u64 {
    u64::from(index) + 1
}

/// A value of a WebAssembly type this executor runs: the four numeric types,
/// `funcref` and `externref`.
///
/// `PartialEq` compares floating point values as numbers, so a NaN is not
/// equal to itself; compare [`Value::bits`] to compare exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// `i32`.
    I32(i32),
    /// `i64`.
    I64(i64),
    /// `f32`.
    F32(f32),
    /// `f64`.
    F64(f64),
    /// `funcref`: `None` is `ref.null func`, and `Some(index)` is a reference
    /// to the function at that index of the function index space of the
    /// instance it came from (imports first). It means nothing to another
    /// instance, and a call refuses an index the instance does not have.
    FuncRef(Option<u32>),
    /// `externref`: `None` is `ref.null extern`, and `Some(handle)` is an
    /// opaque value the embedder made up. The executor stores, copies and
    /// compares it against null and nothing else; a JavaScript embedder would
    /// put its own value there, and the differential tests use numbers.
    ExternRef(Option<u32>),
}

impl Value {
    /// The value's type.
    pub fn ty(self) -> ValueType {
        match self {
            Value::I32(_) => ValueType::I32,
            Value::I64(_) => ValueType::I64,
            Value::F32(_) => ValueType::F32,
            Value::F64(_) => ValueType::F64,
            Value::FuncRef(_) => ValueType::Ref(RefType::FuncRef),
            Value::ExternRef(_) => ValueType::Ref(RefType::ExternRef),
        }
    }

    /// The value's bits, zero-extended to 64.
    pub fn bits(self) -> u64 {
        match self {
            Value::I32(v) => u64::from(v as u32),
            Value::I64(v) => v as u64,
            Value::F32(v) => u64::from(v.to_bits()),
            Value::F64(v) => v.to_bits(),
            Value::FuncRef(None) => NULL_REF,
            Value::FuncRef(Some(index)) => function_reference(index),
            Value::ExternRef(None) => NULL_REF,
            Value::ExternRef(Some(handle)) => function_reference(handle),
        }
    }

    /// The value of type `ty` with the given bits (a reference's bits are its
    /// slot), or `None` for bits that are no reference.
    pub fn from_bits(ty: ValueType, bits: u64) -> Option<Value> {
        match ty {
            ValueType::I32 => Some(Value::I32(bits as u32 as i32)),
            ValueType::I64 => Some(Value::I64(bits as i64)),
            ValueType::F32 => Some(Value::F32(f32::from_bits(bits as u32))),
            ValueType::F64 => Some(Value::F64(f64::from_bits(bits))),
            ValueType::Ref(RefType::FuncRef) => match bits {
                NULL_REF => Some(Value::FuncRef(None)),
                slot => u32::try_from(slot - 1)
                    .ok()
                    .map(|index| Value::FuncRef(Some(index))),
            },
            ValueType::Ref(RefType::ExternRef) => match bits {
                NULL_REF => Some(Value::ExternRef(None)),
                slot => u32::try_from(slot - 1)
                    .ok()
                    .map(|handle| Value::ExternRef(Some(handle))),
            },
        }
    }
}

/// A runtime failure. The first group of messages is the engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trap {
    /// `unreachable` was executed.
    Unreachable,
    /// A null exception reference was thrown.
    NullException,
    /// A typed call targeted a null function reference.
    NullFunction,
    /// A null reference failed a non-null assertion.
    NullAssertion,
    /// A cast to a non-null heap type received null.
    NullCast,
    /// A function did not match the target heap type.
    CastFailure,
    /// A struct or array instruction received null.
    NullAccess,
    /// `i31.get_s` or `i31.get_u` of null.
    NullI31Get,
    /// `array.init_elem` of a null array.
    NullArrayInitElem,
    /// `array.init_data` of a null array.
    NullArrayInitData,
    OutOfBoundsArrayGet,
    OutOfBoundsArraySet,
    OutOfBoundsArrayFill,
    OutOfBoundsArrayCopy,
    OutOfBoundsArrayInitElem,
    OutOfBoundsArrayInitData,
    /// An array larger than the engine makes.
    BadArrayNew,
    BadArrayNewInitElem,
    BadArrayNewInitData,
    /// More fields or elements than the realm may hold.
    OutOfMemory,
    /// An atomic access to an address that is not a multiple of its width.
    UnalignedMemory,
    /// An integer division or remainder by zero.
    DivisionByZero,
    /// `i32.div_s` or `i64.div_s` of the minimum value by -1.
    IntegerOverflow,
    /// A float to integer truncation of a NaN or of a value out of range.
    OutOfBoundsTrunc,
    /// A memory access, or a bulk memory operation, outside the memory (or
    /// the data segment).
    OutOfBoundsMemory,
    /// A table access, or a bulk table operation, outside the table (or the
    /// element segment).
    OutOfBoundsTable,
    /// `call_indirect` with an index outside the table.
    OutOfBoundsCallIndirect,
    /// `call_indirect` of a null entry or of a function of another type.
    BadSignature,
    /// The call chain or the operand stack went past its [`Limits`].
    StackOverflow,
    /// The call spent its [`Limits::fuel`].
    OutOfFuel,
    /// The executor's own invariants failed. A validated module cannot cause
    /// this; it means a bug in the executor.
    Inconsistent,
}

impl Trap {
    /// The text of the engine's error for this trap.
    pub fn message(self) -> &'static str {
        match self {
            Trap::NullAssertion => "ref.as_non_null to a null reference",
            Trap::NullCast => "access to a null reference",
            Trap::CastFailure => "ref.cast failed to cast reference to target heap type",
            Trap::NullAccess => "access to a null reference",
            Trap::NullI31Get => "i31.get_<sx> to a null reference",
            Trap::NullArrayInitElem => "array.init_elem to a null reference",
            Trap::NullArrayInitData => "array.init_data to a null reference",
            Trap::OutOfBoundsArrayGet => "Out of bounds array.get",
            Trap::OutOfBoundsArraySet => "Out of bounds array.set",
            Trap::OutOfBoundsArrayFill => "Out of bounds array.fill",
            Trap::OutOfBoundsArrayCopy => "Out of bounds array.copy",
            Trap::OutOfBoundsArrayInitElem => "Out of bounds array.init_elem",
            Trap::OutOfBoundsArrayInitData => "Out of bounds array.init_data",
            Trap::BadArrayNew => "Failed to allocate new array",
            Trap::BadArrayNewInitElem => "Out of bounds or failed to allocate in array.new_elem",
            Trap::BadArrayNewInitData => "Out of bounds or failed to allocate in array.new_data",
            Trap::OutOfMemory => "Out of memory",
            Trap::UnalignedMemory => "Unaligned memory access",
            Trap::NullFunction => "call_ref to a null reference",
            Trap::NullException => "throw_ref on a null reference",
            Trap::Unreachable => "Unreachable code should not be executed",
            Trap::DivisionByZero => "Division by zero",
            Trap::IntegerOverflow => "Integer overflow",
            Trap::OutOfBoundsTrunc => "Out of bounds Trunc operation",
            Trap::OutOfBoundsMemory => "Out of bounds memory access",
            Trap::OutOfBoundsTable => "Out of bounds table access",
            Trap::OutOfBoundsCallIndirect => "Out of bounds call_indirect",
            Trap::BadSignature => "call_indirect to a signature that does not match",
            Trap::StackOverflow => "Maximum call stack size exceeded.",
            Trap::OutOfFuel => "Execution budget exhausted",
            Trap::Inconsistent => "Internal executor inconsistency",
        }
    }

    /// Whether the engine reports this trap as a `RangeError` rather than a
    /// `WebAssembly.RuntimeError`.
    pub fn is_range_error(self) -> bool {
        self == Trap::StackOverflow
    }
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Trap {}

/// Why a module could not be instantiated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstantiateError {
    /// The module is malformed or invalid.
    Invalid(ValidateError),
    /// The module uses something this executor refuses: imports, or a form
    /// the parser or validator does not model.
    Unsupported(String),
    /// A [`Limits`] cap is smaller than what the module declares.
    Limit(String),
    /// An element or data segment does not fit (the engine's message).
    Segment(String),
    /// The start function trapped.
    Start(Trap),
    /// An import could not be linked.
    Link(LinkError),
    /// The start function called a host function that failed.
    Host(HostError),
    /// The translator's own invariants failed; see [`Trap::Inconsistent`].
    Inconsistent(String),
    /// A constant expression could not allocate the object it makes.
    Allocation(String),
}

impl fmt::Display for InstantiateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstantiateError::Invalid(error) => write!(f, "{error}"),
            InstantiateError::Unsupported(what) => write!(f, "unsupported by the executor: {what}"),
            InstantiateError::Limit(what) => write!(f, "over a limit: {what}"),
            InstantiateError::Segment(message) | InstantiateError::Allocation(message) => {
                f.write_str(message)
            }
            InstantiateError::Start(trap) => write!(f, "start function trapped: {trap}"),
            InstantiateError::Link(error) => write!(f, "{error}"),
            InstantiateError::Host(error) => write!(f, "host function failed: {error}"),
            InstantiateError::Inconsistent(what) => write!(f, "internal inconsistency: {what}"),
        }
    }
}

impl std::error::Error for InstantiateError {}

/// Why a call failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The instance exports nothing by that name.
    NoSuchExport(String),
    /// The export is not a function.
    NotAFunction(String),
    /// The wrong number of arguments.
    ArgumentCount {
        /// The function's parameter count.
        expected: usize,
        /// How many were passed.
        found: usize,
    },
    /// A `funcref` argument naming a function the instance does not have.
    BadFunctionReference(u32),
    /// An argument of the wrong type.
    ArgumentType {
        /// Position of the argument.
        index: usize,
        /// The parameter's type.
        expected: ValueType,
        /// The argument's type.
        found: ValueType,
    },
    /// The function trapped. The instance stays usable; what the function
    /// wrote to memory and globals before trapping stays written.
    Trap(Trap),
    /// A host function failed, and with it the call. The instance stays
    /// usable, and everything done before the failure stays done.
    Host(HostError),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallError::NoSuchExport(name) => write!(f, "no export named {name:?}"),
            CallError::NotAFunction(name) => write!(f, "export {name:?} is not a function"),
            CallError::ArgumentCount { expected, found } => {
                write!(f, "expected {expected} arguments, found {found}")
            }
            CallError::ArgumentType {
                index,
                expected,
                found,
            } => write!(
                f,
                "argument {index} should be {expected:?} but is {found:?}"
            ),
            CallError::BadFunctionReference(index) => {
                write!(f, "the instance has no function {index}")
            }
            CallError::Trap(trap) => write!(f, "{trap}"),
            CallError::Host(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for CallError {}

struct ExportEntry {
    name: String,
    kind: ExternalKind,
    index: u32,
}

/// The most functions of other instances an instance's tables can hold.
pub const MAX_FOREIGN_FUNCTIONS: usize = 1 << 14;

/// An instantiated module.
pub struct Instance {
    funcs: Vec<compile::Func>,
    linked: Linked,
    state: State,
    types: Vec<FuncType>,
    function_types: Vec<u32>,
    global_types: Vec<GlobalType>,
    /// Which element segments hold references outside the function
    /// hierarchy, which are handles.
    reference_elements: Vec<bool>,
    /// The identity of each type index.
    type_ids: Vec<u32>,
    exports: Vec<ExportEntry>,
    export_index: HashMap<String, usize>,
    /// The fuel each call starts with unless the caller says.
    fuel: u64,
    /// The fuel the last call left.
    left: Cell<u64>,
    /// The functions that were running at the last trap, innermost first,
    /// for the stack of the error it becomes.
    trapped: std::cell::RefCell<Vec<u32>>,
}

// Coarse ValueType slots cannot by themselves enforce a reference contract.
// Check this before import getters in the VM and before linking Rust hosts.
pub(crate) fn check_boundary(
    module: &wasm_module::Module<'_>,
    vm: bool,
) -> Result<(), InstantiateError> {
    use wasm_module::ValType;
    let exposed: std::collections::HashSet<_> = module
        .function_types
        .iter()
        .chain(&module.tag_types)
        .copied()
        .collect();
    if module.type_signatures.iter().enumerate().any(|(i, sig)| {
        !vm && sig.params.iter().chain(&sig.results).any(|&v| {
            if v.is_exception() {
                exposed.contains(&(i as u32))
            } else {
                v.coarse()
                    .is_none_or(|coarse| ValType::from_value(coarse) != v)
            }
        })
    }) {
        return Err(unsupported("precise reference signatures"));
    }
    if module
        .tables
        .iter()
        .any(|t| t.element_type != ValType::from_ref(t.element) && !vm)
    {
        return Err(unsupported("precise reference tables"));
    }
    Ok(())
}

fn unsupported(what: &str) -> InstantiateError {
    InstantiateError::Unsupported(what.to_string())
}

fn inconsistent(what: &str) -> InstantiateError {
    InstantiateError::Inconsistent(what.to_string())
}

/// The index of the function with `origin` among the functions `linked`
/// imports and holds as foreign.
fn function_of(linked: &Linked, origin: Origin) -> Option<u32> {
    let imported = linked
        .slots
        .iter()
        .position(|&slot| linked.hosts.get(slot).and_then(|host| host.origin) == Some(origin));
    if let Some(index) = imported {
        return u32::try_from(index).ok();
    }
    let foreign = linked.foreign.try_borrow().ok()?;
    foreign.origins.get(&origin).copied()
}

/// Gives `function` the next index past the `own` functions of an instance
/// (or the one it has), as [`Instance::add_function`] does.
fn add_foreign(linked: &Linked, own: usize, function: HostFunction) -> Option<u32> {
    if let Some(origin) = function.origin
        && let Some(index) = function_of(linked, origin)
    {
        return Some(index);
    }
    let id = match &function.signature {
        Some(sig) => Some(sig.id()),
        None => linked
            .signatures
            .host_id(&function.params, &function.results),
    }
    .unwrap_or(u32::MAX);
    let mut foreign = linked.foreign.try_borrow_mut().ok()?;
    if foreign.entries.len() >= MAX_FOREIGN_FUNCTIONS {
        return None;
    }
    let index = u32::try_from(own + foreign.entries.len()).ok()?;
    if let Some(origin) = function.origin {
        foreign.origins.insert(origin, index);
    }
    foreign.entries.push((function, id));
    Some(index)
}

/// The most slots one struct or array of an instance may have.
const MAX_OBJECT_SLOTS: usize = 1 << 21;

/// Makes an object of a layout from its slots, of which those at the listed
/// positions are function references of the instance, and returns the
/// reference slot that names it.
type Allocate<'a, E> = dyn FnMut(Rc<gc::Layout>, Vec<u64>, Vec<usize>) -> Result<u64, E> + 'a;

fn no_allocation(_: Rc<gc::Layout>, _: Vec<u64>, _: Vec<usize>) -> Result<u64, InstantiateError> {
    Err(inconsistent("a constant expression allocates too early"))
}

/// Whether `expr` makes an object.
fn allocates(module: &wasm_module::Module<'_>, expr: ConstExpr) -> bool {
    let ConstExpr::Extended(index) = expr else {
        return false;
    };
    module.const_exprs.get(index as usize).is_some_and(|code| {
        code.iter().any(|op| {
            matches!(
                op,
                ConstOp::StructNew(_)
                    | ConstOp::StructNewDefault(_)
                    | ConstOp::ArrayNew(_)
                    | ConstOp::ArrayNewDefault(_)
                    | ConstOp::ArrayNewFixed(..)
            )
        })
    })
}

/// The bits of a constant expression. `fail` makes the caller's error.
fn evaluate<E>(
    module: &wasm_module::Module<'_>,
    expr: ConstExpr,
    globals: &[Rc<Cell<u64>>],
    highs: &[Option<Rc<Cell<u64>>>],
    functions: usize,
    fail: &dyn Fn(InstantiateError) -> E,
    allocate: &mut Allocate<'_, E>,
) -> Result<u64, E> {
    let global = |index: u32| {
        globals
            .get(index as usize)
            .map(|cell| cell.get())
            .ok_or_else(|| fail(inconsistent("constant expression names an unknown global")))
    };
    let function = |index: u32| {
        if (index as usize) < functions {
            Ok(function_reference(index))
        } else {
            Err(fail(inconsistent("ref.func of an unknown function")))
        }
    };
    Ok(match expr {
        ConstExpr::I32(v) => u64::from(v as u32),
        ConstExpr::I64(v) => v as u64,
        ConstExpr::F32(bits) => u64::from(bits),
        ConstExpr::F64(bits) => bits,
        ConstExpr::GlobalGet(index) => global(index)?,
        ConstExpr::RefNull(_) => NULL_REF,
        ConstExpr::RefFunc(index) => function(index)?,
        ConstExpr::Extended(index) => {
            let code = module
                .const_exprs
                .get(index as usize)
                .ok_or_else(|| fail(inconsistent("unknown constant expression")))?;
            let short = || fail(inconsistent("constant expression stack"));
            let mut stack: Vec<u64> = Vec::new();
            let mut allocations = module
                .const_allocations
                .get(index as usize)
                .into_iter()
                .flatten();
            for &op in code {
                let pop = |stack: &mut Vec<u64>| stack.pop().ok_or_else(short);
                match op {
                    ConstOp::I32(v) => stack.push(u64::from(v as u32)),
                    ConstOp::I64(v) => stack.push(v as u64),
                    ConstOp::F32(bits) => stack.push(u64::from(bits)),
                    ConstOp::F64(bits) => stack.push(bits),
                    ConstOp::V128(low, high) => stack.extend([low, high]),
                    ConstOp::GlobalGet(index) => {
                        stack.push(global(index)?);
                        // A vector takes two slots.
                        if let Some(Some(high)) = highs.get(index as usize) {
                            stack.push(high.get());
                        }
                    }
                    ConstOp::RefNull(_) => stack.push(NULL_REF),
                    ConstOp::RefFunc(index) => stack.push(function(index)?),
                    ConstOp::I32Add | ConstOp::I32Sub | ConstOp::I32Mul => {
                        let (b, a) = (pop(&mut stack)? as u32, pop(&mut stack)? as u32);
                        stack.push(u64::from(match op {
                            ConstOp::I32Add => a.wrapping_add(b),
                            ConstOp::I32Sub => a.wrapping_sub(b),
                            _ => a.wrapping_mul(b),
                        }));
                    }
                    ConstOp::I64Add | ConstOp::I64Sub | ConstOp::I64Mul => {
                        let (b, a) = (pop(&mut stack)?, pop(&mut stack)?);
                        stack.push(match op {
                            ConstOp::I64Add => a.wrapping_add(b),
                            ConstOp::I64Sub => a.wrapping_sub(b),
                            _ => a.wrapping_mul(b),
                        });
                    }
                    ConstOp::RefI31 => {
                        let value = pop(&mut stack)? as u32;
                        stack.push(gc::i31_slot(value));
                    }
                    ConstOp::StructNew(ty)
                    | ConstOp::StructNewDefault(ty)
                    | ConstOp::ArrayNew(ty)
                    | ConstOp::ArrayNewDefault(ty)
                    | ConstOp::ArrayNewFixed(ty, _) => {
                        let end = allocations.next().copied().unwrap_or(0);
                        let slot = const_object(module, ty, (op, end), &mut stack, fail, allocate)?;
                        stack.push(slot);
                    }
                }
            }
            stack.pop().ok_or_else(short)?
        }
    })
}

/// The object a `struct.new` or `array.new` of a constant expression makes
/// from the operands on `stack`.
fn const_object<E>(
    module: &wasm_module::Module<'_>,
    ty: u32,
    (op, end): (ConstOp, usize),
    stack: &mut Vec<u64>,
    fail: &dyn Fn(InstantiateError) -> E,
    allocate: &mut Allocate<'_, E>,
) -> Result<u64, E> {
    let layout = gc::Layout::of(module)
        .get(ty as usize)
        .and_then(Clone::clone)
        .ok_or_else(|| fail(inconsistent("constant struct or array type")))?;
    let take = |stack: &mut Vec<u64>, count: usize| {
        let at = stack
            .len()
            .checked_sub(count)
            .ok_or_else(|| fail(inconsistent("constant expression stack")))?;
        Ok::<_, E>(stack.split_off(at))
    };
    // `count` copies of one element.
    let repeat = |element: Vec<u64>, count: u32| {
        let length = (count as usize)
            .checked_mul(element.len())
            .filter(|&length| length <= MAX_OBJECT_SLOTS)
            .ok_or_else(|| {
                // Allocating is the one way an evaluation fails, and the
                // engine words it as its parser would.
                fail(InstantiateError::Allocation(format!(
                    "couldn't evaluate constant expression: WebAssembly.Module doesn't parse at byte {end}: Failed to allocate new array"
                )))
            })?;
        let mut slots = Vec::with_capacity(length);
        for _ in 0..count {
            slots.extend_from_slice(&element);
        }
        Ok::<_, E>(slots)
    };
    let mut slots = match op {
        ConstOp::StructNew(_) => take(stack, layout.width)?,
        ConstOp::StructNewDefault(_) => vec![NULL_REF; layout.width],
        ConstOp::ArrayNew(_) => {
            let count = take(stack, 1)?[0] as u32;
            repeat(take(stack, layout.width)?, count)?
        }
        ConstOp::ArrayNewDefault(_) => {
            let count = take(stack, 1)?[0] as u32;
            repeat(vec![NULL_REF; layout.width], count)?
        }
        ConstOp::ArrayNewFixed(_, count) => take(stack, count as usize * layout.width)?,
        _ => return Err(fail(inconsistent("not an allocation"))),
    };
    let packed = |slot: &mut u64, storage| match storage {
        wasm_module::Storage::I8 => *slot &= 0xff,
        wasm_module::Storage::I16 => *slot &= 0xffff,
        _ => {}
    };
    let mut functions = Vec::new();
    if layout.array {
        for slot in &mut slots {
            packed(slot, layout.storage[0]);
        }
        if layout.fields[0].1 == gc::Access::Func {
            functions.extend(0..slots.len());
        }
    } else {
        for (&(at, access), &storage) in layout.fields.iter().zip(&layout.storage) {
            packed(&mut slots[at as usize], storage);
            if access == gc::Access::Func {
                functions.push(at as usize);
            }
        }
    }
    allocate(layout, slots, functions)
}

/// The halves of a `v128` global's initialiser, which names a constant or
/// another global: no constant instruction computes a vector.
fn vector_constant(
    module: &wasm_module::Module<'_>,
    expr: ConstExpr,
    state: &interp::State,
) -> Result<(u64, u64), InstantiateError> {
    let op = match expr {
        ConstExpr::Extended(index) => module
            .const_exprs
            .get(index as usize)
            .and_then(|code| code.last())
            .copied(),
        ConstExpr::GlobalGet(index) => Some(ConstOp::GlobalGet(index)),
        _ => None,
    };
    match op {
        Some(ConstOp::V128(low, high)) => Some((low, high)),
        Some(ConstOp::GlobalGet(index)) => {
            let index = index as usize;
            let high = state.global_highs.get(index).and_then(Option::as_ref);
            state
                .globals
                .get(index)
                .zip(high)
                .map(|(low, high)| (low.get(), high.get()))
        }
        _ => None,
    }
    .ok_or_else(|| inconsistent("v128 constant expression"))
}

/// Links every import of `module` against `imports`, in the module's order.
fn link_imports(
    module: &wasm_module::Module<'_>,
    imports: Imports,
    ids: &[u32],
    numeric_only: &[bool],
) -> Result<Linked, InstantiateError> {
    let mut linker = Linker::new(imports);
    let mut slots = Vec::new();
    let mut type_ids = Vec::new();
    let mut globals = Vec::new();
    let mut global_highs = Vec::new();
    let mut func_globals = Vec::new();
    let mut memories = Vec::new();
    let mut tables = Vec::new();
    for (position, import) in module.imports.iter().enumerate() {
        let vm_binding = linker.select(position, import.module, import.name);
        let type_index = match import.desc {
            ImportDesc::Tag(_) if linker.vm_tags() => continue,
            ImportDesc::Tag(_) => return Err(unsupported("tag imports require JavaScript")),
            ImportDesc::Func(type_index) => type_index as usize,
            ImportDesc::Table(declared) => {
                let table = linker
                    .link_table(import.module, import.name, declared)
                    .map_err(InstantiateError::Link)?;
                if table.element() != RefType::ExternRef && !linker.vm_tables() {
                    return Err(unsupported("imported tables of funcref"));
                }
                tables.push(table);
                continue;
            }
            ImportDesc::Memory(declared) => {
                memories.push(
                    linker
                        .link_memory(import.module, import.name, declared)
                        .map_err(InstantiateError::Link)?,
                );
                continue;
            }
            ImportDesc::Global(ty) => {
                let declared = types::rename(ty.precise, |i| {
                    module.type_ids.get(i as usize).copied().unwrap_or(u32::MAX)
                });
                let high = linker.vector_high(import.module, import.name);
                let (cell, function) = linker
                    .link_global(import.module, import.name, ty, Some(declared))
                    .map_err(InstantiateError::Link)?;
                global_highs.push(high);
                // The cell of a `funcref` global is an index into the
                // functions of the instance that made it, which means
                // nothing here, and a mutable one would have to change in
                // step with the instance it was made by.
                if !vm_binding && ty.mutable && ty.value == ValueType::Ref(RefType::FuncRef) {
                    return Err(unsupported("imported mutable funcref globals"));
                }
                if let Some(function) = function {
                    func_globals.push((Rc::clone(&cell), function));
                }
                globals.push(cell);
                continue;
            }
        };
        let ty = module
            .types
            .get(type_index)
            .ok_or_else(|| inconsistent("import type"))?;
        if !numeric_only.get(type_index).copied().unwrap_or(false) && !linker.vm_function(position)
        {
            return Err(unsupported("imported functions with reference types"));
        }
        let slot = linker
            .link(
                position,
                import.module,
                import.name,
                (&ty.params, &ty.results),
            )
            .map_err(InstantiateError::Link)?;
        slots.push(slot);
        type_ids.push(
            ids.get(type_index)
                .copied()
                .ok_or_else(|| inconsistent("import type id"))?,
        );
    }
    Ok(Linked {
        hosts: linker.hosts,
        slots,
        type_ids,
        globals,
        global_highs,
        func_globals,
        memories,
        tables,
        foreign: Default::default(),
        signatures: Default::default(),
    })
}

impl Instance {
    /// Start in the interpreter and promote after this many successful
    /// entries and taken backedges. A zero threshold means first entry.
    /// With baseline-jit, eligible Linux x86-64 blocks promote to native code.
    pub fn enable_hot_b3(&mut self, threshold: u32) {
        if self.linked.signatures.has_open_types() {
            return;
        }
        crate::wasm_compiler::configure(
            &mut self.funcs,
            &self.linked.signatures,
            &self.linked.type_ids,
            threshold,
            &self.state.memory,
            (&self.state.tables, self.linked.tables.len()),
        );
    }

    /// Read the profile of a defined function by module function index.
    pub fn b3_profile(&self, index: u32) -> Option<crate::wasm_compiler::Profile> {
        self.funcs
            .get((index as usize).checked_sub(self.linked.type_ids.len())?)?
            .profile()
    }

    /// Retire compiled code. Suspended frames retain canonical values and
    /// will resume in the interpreter even if the function promotes again.
    pub fn invalidate_b3(&self) {
        for f in &self.funcs {
            f.invalidate();
        }
    }

    /// Opt into the B3 tier. Unsupported functions retain their complete interpreter body.
    pub fn enable_b3(&mut self) -> crate::wasm_compiler::Report {
        if self.linked.signatures.has_open_types() {
            return self.b3_report();
        }
        crate::wasm_compiler::install(
            &mut self.funcs,
            &self.linked.signatures,
            &self.linked.type_ids,
        )
    }

    /// Additionally map eligible B3 blocks as native Linux x86-64 leaves.
    /// Other blocks retain the portable evaluator or interpreter.
    #[cfg(feature = "baseline-jit")]
    pub fn enable_native_b3(&mut self) -> crate::wasm_compiler::Report {
        self.enable_b3();
        crate::wasm_compiler::emit_native(&mut self.funcs, &self.state.memory)
    }

    /// Installed functions and actual block entries since installation.
    pub fn b3_report(&self) -> crate::wasm_compiler::Report {
        crate::wasm_compiler::report(&self.funcs)
    }

    /// What the tier did with each function the module defines.
    pub fn b3_functions(&self) -> Vec<crate::wasm_compiler::FunctionReport> {
        self.b3_reports().collect()
    }

    /// [`b3_functions`](Instance::b3_functions), one row at a time.
    pub(crate) fn b3_reports(
        &self,
    ) -> impl Iterator<Item = crate::wasm_compiler::FunctionReport> + '_ {
        crate::wasm_compiler::functions(&self.funcs, self.linked.type_ids.len())
    }

    /// Instantiates an import-free `bytes` with the default [`Limits`]. A
    /// module that imports anything is refused as unsupported; use
    /// [`with_imports`](Instance::with_imports) to link it.
    pub fn new(bytes: &[u8]) -> Result<Instance, InstantiateError> {
        Instance::with_limits(bytes, Limits::default())
    }

    /// Instantiates an import-free `bytes`: parses, validates, translates,
    /// initialises and runs the start function.
    pub fn with_limits(bytes: &[u8], limits: Limits) -> Result<Instance, InstantiateError> {
        Instance::build(bytes, None, limits)
    }

    /// Instantiates `bytes`, linking its imports against `imports`, with the
    /// default [`Limits`].
    pub fn with_imports(bytes: &[u8], imports: Imports) -> Result<Instance, InstantiateError> {
        Instance::with_imports_and_limits(bytes, imports, Limits::default())
    }

    /// Instantiates `bytes`, linking its imports against `imports`.
    ///
    /// The imports are linked in the module's order, before anything else, so
    /// the first one that cannot be linked is the one reported. Functions,
    /// globals, `externref` tables and one linear memory can be imported; a
    /// module that imports a `funcref` table is refused as unsupported, and
    /// so is an imported function whose type mentions a reference type and an
    /// imported mutable `funcref` global. Entries of `imports` that the module
    /// does not import are ignored.
    ///
    /// An imported memory, table or global is the host's object, not a copy.
    /// What the instantiation did to it before it failed (data segments
    /// written, elements stored, globals set by the start function) stays
    /// done.
    pub fn with_imports_and_limits(
        bytes: &[u8],
        imports: Imports,
        limits: Limits,
    ) -> Result<Instance, InstantiateError> {
        Instance::build(bytes, Some(imports), limits)
    }

    /// Links the imports and makes the memory, tables and globals of the
    /// module, which is all of instantiation that cannot run the module's own
    /// code or write to what it imports: what an embedder reports at once.
    /// [`Prepared::finish`] does the rest.
    pub fn prepare(
        bytes: &[u8],
        imports: Imports,
        limits: Limits,
    ) -> Result<Prepared, InstantiateError> {
        let mut prepared = Instance::prepare_with(bytes, Some(imports), limits, None)?;
        prepared.source = Some(bytes.into());
        Ok(prepared)
    }

    fn build(
        bytes: &[u8],
        imports: Option<Imports>,
        limits: Limits,
    ) -> Result<Instance, InstantiateError> {
        let fuel = limits.fuel;
        Instance::prepare_with(bytes, imports, limits, None)?.finish(bytes, fuel)
    }

    pub(crate) fn prepare_vm(
        bytes: &[u8],
        imports: Imports,
        limits: Limits,
        signatures: Signatures,
        heap: gc::Heap,
    ) -> Result<Prepared, InstantiateError> {
        let mut prepared = Self::prepare_with(bytes, Some(imports), limits, Some(signatures))?;
        prepared.state.gc = heap;
        #[cfg(feature = "wasm-b3")]
        let prepared = {
            let mut prepared = prepared;
            // Keep cold JS-created modules interpreted. Entries and
            // successfully charged loop edges share the profile.
            if crate::wasm::tier::compiled_tier() {
                prepared.enable_hot_b3(8);
            }
            #[cfg(test)]
            if let Some(threshold) = tier_differential_tests::HOT_THRESHOLD.get() {
                prepared.enable_hot_b3(threshold);
            }
            prepared
        };
        Ok(prepared)
    }

    fn prepare_with(
        bytes: &[u8],
        imports: Option<Imports>,
        limits: Limits,
        vm: Option<Signatures>,
    ) -> Result<Prepared, InstantiateError> {
        let module = wasm_module::parse(bytes).map_err(|error| match error.kind {
            wasm_module::ErrorKind::Unsupported => unsupported(&error.to_string()),
            wasm_module::ErrorKind::Malformed | wasm_module::ErrorKind::Invalid => {
                InstantiateError::Invalid(ValidateError::Module(error))
            }
        })?;
        wasm_validate::validate_bodies(&module, bytes).map_err(|error| match error.kind {
            wasm_validate::ErrorKind::Unsupported => unsupported(&error.to_string()),
            _ => InstantiateError::Invalid(ValidateError::Function(error)),
        })?;

        check_boundary(&module, vm.is_some())?;
        if vm.as_ref().is_some_and(|plan| !plan.describes(&module)) {
            return Err(unsupported("call metadata does not describe this module"));
        }
        if imports.is_none() && !module.imports.is_empty() {
            return Err(unsupported("imports: the module must be import-free"));
        }
        let layouts = gc::Layout::of(&module);
        // Only the embedding can make and keep the objects.
        if vm.is_none() && layouts.iter().any(Option::is_some) {
            return Err(unsupported(
                "struct and array types need the JavaScript embedding",
            ));
        }

        // Calls compare process-wide type identities.
        let type_ids = &module.type_ids;
        let numeric_only: Vec<bool> = module
            .types
            .iter()
            .map(|ty| {
                ty.params
                    .iter()
                    .chain(&ty.results)
                    .all(|&value| compile::is_numeric(value))
            })
            .collect();

        let mut linked = match imports {
            Some(imports) => link_imports(&module, imports, type_ids, &numeric_only)?,
            None => Linked::none(),
        };
        let require_contract = vm.is_some();
        linked.signatures = vm.unwrap_or_else(|| Signatures::new(&module));
        for (table, expected) in linked.tables.iter().zip(&module.tables) {
            if !table.matches_element(expected.element_type, &linked.signatures) {
                return Err(unsupported("table import contract changed"));
            }
        }
        for (index, &slot) in linked.slots.iter().enumerate() {
            if require_contract && linked.hosts[slot].signature.is_none() {
                return Err(unsupported("missing function import contract"));
            }
            if let Some(sig) = &linked.hosts[slot].signature
                && !crate::wasm_module::types::is_subtype_id(sig.id(), linked.type_ids[index])
            {
                return Err(unsupported("function import contract changed"));
            }
        }
        let env = compile::Env {
            module: &module,
            ids: type_ids,
            layouts: &layouts,
        };
        let mut funcs = Vec::with_capacity(module.function_bodies.len());
        for index in 0..module.function_bodies.len() {
            funcs.push(compile::compile(&env, bytes, index)?);
        }

        let mut state = State::new(limits.max_call_depth, limits.max_stack_slots);
        state.fuel = limits.fuel;
        state.layouts = Rc::new(layouts);
        state.max_object_slots = MAX_OBJECT_SLOTS;

        // Globals, in order, so that an initialiser can read an earlier one.
        let function_count = linked.slots.len() + funcs.len();
        // An imported `funcref` global that holds a function of another
        // instance holds it as one of this instance's foreign functions.
        for (cell, function) in std::mem::take(&mut linked.func_globals) {
            let index = add_foreign(&linked, function_count, function)
                .ok_or_else(|| unsupported("more foreign functions than an instance may hold"))?;
            cell.set(function_reference(index));
        }
        // The imported ones come first and are the host's objects.
        state.globals.extend(linked.globals.iter().cloned());
        state.global_highs.clone_from(&linked.global_highs);
        let mut allocating = false;
        let mut global_types = Vec::with_capacity(module.globals.len());
        for (index, global) in module.globals.iter().enumerate() {
            global_types.push(global.ty);
            if index < module.imported_global_count {
                continue;
            }
            let init = global
                .init
                .ok_or_else(|| inconsistent("global without an initialiser"))?;
            if global.ty.precise == wasm_module::ValType::V128 {
                let (low, high) = vector_constant(&module, init, &state)?;
                state.globals.push(Rc::new(Cell::new(low)));
                state.global_highs.push(Some(Rc::new(Cell::new(high))));
                continue;
            }
            // One that makes an object gets its value with the segments, and
            // so does every global after it, which may read it.
            allocating |= allocates(&module, init);
            let value = if allocating {
                NULL_REF
            } else {
                evaluate(
                    &module,
                    init,
                    &state.globals,
                    &state.global_highs,
                    function_count,
                    &|error| error,
                    &mut no_allocation,
                )?
            };
            state.globals.push(Rc::new(Cell::new(value)));
            state.global_highs.push(None);
        }

        // Memories, imported ones first: the host's, then the module's own.
        state.page_limit = limits.max_memory_pages as usize;
        let mut memories = linked.memories.clone();
        for declared in module.memories.iter().skip(memories.len()) {
            if declared.initial > limits.max_memory_pages {
                return Err(InstantiateError::Limit(format!(
                    "memory of {} pages exceeds the limit of {}",
                    declared.initial, limits.max_memory_pages
                )));
            }
            // A maximum beyond what a memory can ever reach bounds nothing
            // here. Only a 64-bit memory can declare one.
            let maximum = declared
                .maximum
                .map(|m| m.min(wasm_module::MAX_MEMORY32_PAGES));
            let mut memory = if declared.shared {
                Memory::new_shared(
                    declared.initial,
                    maximum.ok_or_else(|| inconsistent("shared memory limits"))?,
                )
            } else {
                Memory::new(declared.initial, maximum)
            }
            .map_err(|error| InstantiateError::Limit(error.to_string()))?;
            memory.is_64 = declared.is_64;
            memories.push(memory);
        }
        let mut memories = memories.into_iter();
        if let Some(first) = memories.next() {
            state.memory = first;
        }
        state.others = memories.collect();

        // Tables, imported ones first: the host's, which are shared, then the
        // module's own.
        state.tables.extend(linked.tables.iter().cloned());
        for table in module.tables.iter().skip(module.imported_table_count) {
            if table.limits.initial > limits.max_table_entries {
                return Err(InstantiateError::Limit(format!(
                    "table of {} entries exceeds the limit of {}",
                    table.limits.initial, limits.max_table_entries
                )));
            }
            let contract = match table.element_type {
                wasm_module::ValType::NullableFuncRef(i)
                | wasm_module::ValType::NonNullFuncRef(i) => Some(
                    linked
                        .signatures
                        .get(i)
                        .ok_or_else(|| inconsistent("table signature"))?,
                ),
                ty if ty.is_ref() => None,
                _ => return Err(unsupported("non-defaultable table")),
            };
            let fill = match table.init {
                // Filled with the segments: any value that is not null will
                // do until then.
                Some(expr) if allocating || allocates(&module, expr) => gc::i31_slot(0),
                Some(expr) => evaluate(
                    &module,
                    expr,
                    &state.globals,
                    &state.global_highs,
                    function_count,
                    &|error| error,
                    &mut no_allocation,
                )?,
                None => NULL_REF,
            };
            let mut made = Table::declared(
                table,
                contract,
                table_limit(
                    table.limits.initial,
                    table.limits.maximum,
                    limits.max_table_entries,
                ),
                fill,
            )
            .map_err(|error| InstantiateError::Limit(error.to_string()))?;
            made.set_exact(types::rename(table.element_type, |i| {
                linked.signatures.id(i)
            }));
            state.tables.push(made);
        }

        Ok(Prepared {
            source: None,
            funcs,
            linked,
            state,
            global_types,
            function_count,
        })
    }
}

/// An instantiation that has linked its imports and made its memory, tables
/// and globals, and has yet to apply the segments and run the start function.
pub struct Prepared {
    source: Option<Box<[u8]>>,
    funcs: Vec<compile::Func>,
    linked: Linked,
    state: State,
    global_types: Vec<GlobalType>,
    function_count: usize,
}

impl Prepared {
    pub(crate) fn track_growth(
        &self,
        used: &std::rc::Rc<std::cell::Cell<usize>>,
        limit: usize,
        max_pages: u32,
    ) {
        // Imported memories are already charged to the realm that made them.
        for memory in std::iter::once(&self.state.memory)
            .chain(&self.state.others)
            .skip(self.linked.memories.len())
        {
            memory.track_growth(used, limit, max_pages);
        }
    }

    /// Start in the interpreter and promote after this many successful
    /// entries and taken backedges. A zero threshold means first entry.
    /// With baseline-jit, eligible Linux x86-64 blocks promote to native code.
    pub fn enable_hot_b3(&mut self, threshold: u32) {
        crate::wasm_compiler::configure(
            &mut self.funcs,
            &self.linked.signatures,
            &self.linked.type_ids,
            threshold,
            &self.state.memory,
            (&self.state.tables, self.linked.tables.len()),
        );
    }

    /// Read the profile of a defined function by module function index.
    pub fn b3_profile(&self, index: u32) -> Option<crate::wasm_compiler::Profile> {
        self.funcs
            .get((index as usize).checked_sub(self.linked.type_ids.len())?)?
            .profile()
    }

    /// Retire compiled code. Suspended frames retain canonical values and
    /// will resume in the interpreter even if the function promotes again.
    pub fn invalidate_b3(&self) {
        for f in &self.funcs {
            f.invalidate();
        }
    }

    /// Opt into the B3 tier. Unsupported functions retain their complete interpreter body.
    pub fn enable_b3(&mut self) -> crate::wasm_compiler::Report {
        crate::wasm_compiler::install(
            &mut self.funcs,
            &self.linked.signatures,
            &self.linked.type_ids,
        )
    }

    /// Additionally map eligible B3 blocks as native Linux x86-64 leaves.
    /// Other blocks retain the portable evaluator or interpreter.
    #[cfg(feature = "baseline-jit")]
    pub fn enable_native_b3(&mut self) -> crate::wasm_compiler::Report {
        self.enable_b3();
        crate::wasm_compiler::emit_native(&mut self.funcs, &self.state.memory)
    }

    /// Installed functions and actual block entries since installation.
    pub fn b3_report(&self) -> crate::wasm_compiler::Report {
        crate::wasm_compiler::report(&self.funcs)
    }

    /// What the tier did with each function the module defines.
    pub fn b3_functions(&self) -> Vec<crate::wasm_compiler::FunctionReport> {
        crate::wasm_compiler::functions(&self.funcs, self.linked.type_ids.len()).collect()
    }

    /// Applies the element and data segments and runs the start function,
    /// with `fuel` to run on, over the same `bytes` that were prepared.
    pub fn finish(self, bytes: &[u8], fuel: u64) -> Result<Instance, InstantiateError> {
        if self.source.as_deref().is_some_and(|source| source != bytes) {
            return Err(inconsistent("module changed"));
        }
        let module = wasm_module::parse(bytes).map_err(|_| inconsistent("module changed"))?;
        let (instance, segments) = self.allocate(&module, fuel);
        segments.apply(
            &module,
            bytes,
            |error| error,
            |_, _| Err(inconsistent("VM table")),
            &mut no_allocation,
        )?;
        if let Some(start) = module.start {
            instance
                .invoke(start as usize, &[], instance.fuel)
                .map_err(|stop| match stop {
                    Stop::Trap(trap) => InstantiateError::Start(trap),
                    Stop::Host(error) => InstantiateError::Host(error),
                })?;
        }
        Ok(instance)
    }

    /// Give the embedding VM the function index space before active
    /// segments publish any wrappers. No JS values enter the instance.
    pub(crate) fn allocate(
        self,
        module: &wasm_module::Module<'_>,
        fuel: u64,
    ) -> (Instance, Segments) {
        let Prepared {
            source: _,
            funcs,
            linked,
            mut state,
            global_types,
            function_count,
        } = self;
        state.fuel = fuel;
        let mut exports = Vec::with_capacity(module.exports.len());
        let mut export_index = HashMap::with_capacity(module.exports.len());
        for export in &module.exports {
            export_index.insert(export.name.to_string(), exports.len());
            exports.push(ExportEntry {
                name: export.name.to_string(),
                kind: export.kind,
                index: export.index,
            });
        }

        let segments = Segments {
            state: state.activation(fuel),
            function_count,
            imported: linked.tables.len(),
        };
        let instance = Instance {
            funcs,
            linked,
            state,
            types: module.types.clone(),
            function_types: module.function_types.clone(),
            global_types,
            reference_elements: module
                .elements
                .iter()
                .map(|segment| segment.element_type.is_ref() && !segment.element_type.is_func())
                .collect(),
            type_ids: module.type_ids.clone(),
            exports,
            export_index,
            fuel,
            left: Cell::new(fuel),
            trapped: Default::default(),
        };
        (instance, segments)
    }
}

/// A one-shot initializer. The activation shares storage with the new
/// instance, without borrowing its RefCell through wrapper allocation.
pub(crate) struct Segments {
    state: State,
    function_count: usize,
    imported: usize,
}

impl Segments {
    pub(crate) fn apply<E>(
        self,
        module: &wasm_module::Module<'_>,
        bytes: &[u8],
        fail: impl Fn(InstantiateError) -> E,
        mut translate: impl FnMut(u32, &mut [u64]) -> Result<(), E>,
        allocate: &mut Allocate<'_, E>,
    ) -> Result<(), E> {
        let state = &self.state;
        let function_count = self.function_count;
        // The globals and tables that had to wait for the objects they make.
        let mut allocating = false;
        for (index, global) in module.globals.iter().enumerate() {
            let Some(init) = global.init else {
                continue;
            };
            allocating |= allocates(module, init);
            if allocating && index >= module.imported_global_count {
                let value = evaluate(
                    module,
                    init,
                    &state.globals,
                    &state.global_highs,
                    function_count,
                    &fail,
                    allocate,
                )?;
                state
                    .globals
                    .get(index)
                    .ok_or_else(|| fail(inconsistent("global index")))?
                    .set(value);
            }
        }
        for (index, table) in module.tables.iter().enumerate() {
            if index < module.imported_table_count {
                continue;
            }
            if let Some(expr) = table.init
                && (allocating || allocates(module, expr))
            {
                let value = evaluate(
                    module,
                    expr,
                    &state.globals,
                    &state.global_highs,
                    function_count,
                    &fail,
                    allocate,
                )?;
                let target = state
                    .tables
                    .get(index)
                    .ok_or_else(|| fail(inconsistent("table index")))?;
                let mut entries = target
                    .lock()
                    .map_err(|_| fail(inconsistent("table is in use")))?;
                entries.entries.fill(value);
                let length = entries.entries.len();
                entries.changed(0, length);
            }
        }
        // Element segments, then data segments, each checked as it is applied.
        // A segment's items are evaluated first, in order; an active segment
        // is then copied into its table and, like a declarative one, dropped.
        for segment in &module.elements {
            let mut items = Vec::with_capacity(segment.items.len());
            for &item in &segment.items {
                items.push(evaluate(
                    module,
                    item,
                    &state.globals,
                    &state.global_highs,
                    function_count,
                    &fail,
                    allocate,
                )?);
            }
            match segment.mode {
                ElementMode::Passive => state.elems.borrow_mut().push(items),
                ElementMode::Declarative => state.elems.borrow_mut().push(Vec::new()),
                ElementMode::Active { table, offset } => {
                    let offset = evaluate(
                        module,
                        offset,
                        &state.globals,
                        &state.global_highs,
                        function_count,
                        &fail,
                        allocate,
                    )?;
                    let wide = module.tables.get(table as usize);
                    let offset = if wide.is_some_and(|t| t.limits.is_64) {
                        offset
                    } else {
                        u64::from(offset as u32)
                    };
                    let target = state
                        .tables
                        .get(table as usize)
                        .ok_or_else(|| fail(inconsistent("element segment table")))?;
                    let end = offset.saturating_add(items.len() as u64);
                    if end > u64::from(target.len()) {
                        return Err(fail(InstantiateError::Segment(
                            "Element is trying to set an out of bounds table index".to_string(),
                        )));
                    }
                    if (table as usize) < self.imported && target.element() == RefType::FuncRef {
                        translate(table, &mut items)?;
                    }
                    let mut entries = target
                        .lock()
                        .map_err(|_| fail(inconsistent("element segment table is in use")))?;
                    entries
                        .entries
                        .get_mut(offset as usize..end as usize)
                        .ok_or_else(|| fail(inconsistent("element segment bounds")))?
                        .copy_from_slice(&items);
                    entries.changed(offset as usize, items.len());
                    state.elems.borrow_mut().push(Vec::new());
                }
            }
        }
        for segment in &module.data {
            let contents = bytes
                .get(segment.bytes.clone())
                .ok_or_else(|| fail(inconsistent("data segment outside the module")))?;
            match segment.mode {
                DataMode::Passive => state.data.borrow_mut().push(contents.to_vec()),
                DataMode::Active {
                    memory: index,
                    offset,
                } => {
                    let offset = evaluate(
                        module,
                        offset,
                        &state.globals,
                        &state.global_highs,
                        function_count,
                        &fail,
                        allocate,
                    )?;
                    let wide = module.memories.get(index as usize);
                    let offset = if wide.is_some_and(|m| m.is_64) {
                        offset
                    } else {
                        u64::from(offset as u32)
                    };
                    let target = state
                        .memory_at(index)
                        .ok_or_else(|| fail(inconsistent("data segment memory")))?;
                    let memory = target.len() as u64;
                    let length = contents.len() as u64;
                    let describe = |reason: &str| {
                        InstantiateError::Segment(format!(
                            "Invalid data segment initialization: segment of {length} bytes memory of {memory} bytes, at offset {offset}, {reason}"
                        ))
                    };
                    if memory < length {
                        return Err(fail(describe("segment is too big")));
                    }
                    if offset > memory - length {
                        return Err(fail(describe("segment writes outside of memory")));
                    }
                    if !target.write(offset as usize, contents) {
                        return Err(fail(inconsistent("data segment bounds")));
                    }
                    state.data.borrow_mut().push(Vec::new());
                }
            }
        }

        Ok(())
    }
}

/// One turn of a VM-owned invocation. Resuming consumes the suspension.
/// Dropping it (e.g. on a throw) discards just this activation.
pub(crate) enum Turn {
    Returned(Vec<Value>),
    Import(Box<Suspension>),
}

pub(crate) struct Suspension {
    pub request: interp::Request,
    state: interp::State,
    results: Vec<ValueType>,
}

impl Suspension {
    pub(crate) fn publish_table(&self, start: u32, items: &[u64]) -> Result<(), Trap> {
        let table = self
            .state
            .tables
            .get(self.request.slot as usize)
            .ok_or(Trap::Inconsistent)?;
        let begin = start as usize;
        let end = begin.checked_add(items.len()).ok_or(Trap::Inconsistent)?;
        let mut data = table.lock()?;
        data.entries
            .get_mut(begin..end)
            .ok_or(Trap::Inconsistent)?
            .copy_from_slice(items);
        data.changed(begin, items.len());
        Ok(())
    }

    /// The slot of an imported table was read after yielding. Validate its
    /// current target before removing the saved arguments, without reissuing
    /// the call or charging it twice.
    pub(crate) fn indirect(
        &mut self,
        instance: &Instance,
        ty: u32,
        target: &Signature,
    ) -> Result<(), Trap> {
        if !Rc::ptr_eq(&self.state.data, &instance.state.data) {
            return Err(Trap::Inconsistent);
        }
        if !crate::wasm_module::types::is_subtype_id(target.id(), ty) {
            return Err(Trap::BadSignature);
        }
        let params = target.coarse(false);
        let stack = &mut self.state.stack;
        let base = stack
            .len()
            .checked_sub(params.len())
            .ok_or(Trap::Inconsistent)?;
        for (&bits, &param) in stack[base..].iter().zip(&params) {
            self.request
                .args
                .push(Value::from_bits(param, bits).ok_or(Trap::Inconsistent)?);
        }
        stack.truncate(base);
        self.request.results = target.coarse(true);
        Ok(())
    }

    pub(crate) fn usage(&self) -> (usize, usize) {
        (self.depth(), self.state.stack.len())
    }

    pub(crate) fn depth(&self) -> usize {
        self.state.depth()
    }

    /// The indices of the functions whose frames wait, innermost first.
    pub(crate) fn functions<'a>(&'a self, instance: &Instance) -> impl Iterator<Item = u32> + 'a {
        let imported = instance.linked.slots.len();
        self.state
            .defined_functions()
            .map(move |index| (imported + index) as u32)
    }

    pub(crate) fn catch(
        &mut self,
        instance: &Instance,
        matches: impl Fn(u32) -> bool,
    ) -> Result<Option<interp::Caught>, Trap> {
        if !Rc::ptr_eq(&self.state.data, &instance.state.data) {
            return Err(Trap::Inconsistent);
        }
        // What threw may have left another memory selected.
        self.state.deselect()?;
        self.state.catch(&instance.funcs, matches)
    }
    /// Untagged operands may include handles read from a table or global
    /// that JavaScript can overwrite before returning. Conservatively visit
    /// every slot that could encode a non-null handle outside mapped frames.
    pub(crate) fn possible_handles(&self) -> impl Iterator<Item = u32> + '_ {
        let (payload, reference): (&[u64], Option<u32>) = match &self.request.raise {
            Some(Raise::Tag(_, bits)) => (bits, None),
            Some(Raise::Reference(handle)) => (&[], Some(*handle)),
            _ => (&[], None),
        };
        // What an allocation or a write holds has left the operand stack.
        let (slots, object): (&[u64], Option<u32>) = match &self.request.access {
            Some(interp::RefAccess::Allocate { layout, slots, .. })
                if layout
                    .fields
                    .iter()
                    .any(|(_, access)| access.is_reference()) =>
            {
                (slots, None)
            }
            Some(interp::RefAccess::Write { object, .. }) => (&[], Some(object.handle.get())),
            _ => (&[], None),
        };
        self.state
            .roots()
            .chain(payload)
            .chain(slots)
            .filter_map(|bits| u32::try_from(bits.checked_sub(1)?).ok())
            .chain(reference)
            .chain(object)
    }
}

impl Instance {
    fn invoke(&self, index: usize, args: &[u64], fuel: u64) -> Result<(), Stop> {
        let mut state = self.state.activation(fuel);
        let outcome = interp::run(&self.funcs, &self.linked, &mut state, index, args);
        self.left.set(state.fuel);
        match outcome? {
            None => Ok(()),
            Some(_) => Err(Stop::Host(HostError::new("start requires a VM activation"))),
        }
    }

    pub(crate) fn exported_tag_index(&self, name: &str) -> Option<u32> {
        let entry = self.entry(name)?;
        (entry.kind == ExternalKind::Tag).then_some(entry.index)
    }

    fn entry(&self, name: &str) -> Option<&ExportEntry> {
        self.export_index
            .get(name)
            .and_then(|&index| self.exports.get(index))
    }

    /// The index in the function index space of the exported function `name`.
    pub fn function_index(&self, name: &str) -> Option<u32> {
        let entry = self.entry(name)?;
        (entry.kind == ExternalKind::Func).then_some(entry.index)
    }

    /// Sets the fuel each later call starts with, replacing
    /// [`Limits::fuel`].
    pub fn set_fuel(&mut self, fuel: u64) {
        self.fuel = fuel;
    }

    /// The fuel left when the last instantiation or call ended.
    pub fn fuel_left(&self) -> u64 {
        self.left.get()
    }

    /// The names and kinds of the exports, in the module's order.
    pub fn exports(&self) -> impl Iterator<Item = (&str, ExternalKind)> {
        self.exports
            .iter()
            .map(|entry| (entry.name.as_str(), entry.kind))
    }

    /// The type of the exported function `name`.
    pub fn function_type(&self, name: &str) -> Option<&FuncType> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Func {
            return None;
        }
        let type_index = *self.function_types.get(entry.index as usize)?;
        self.types.get(type_index as usize)
    }

    /// Calls the exported function `name`.
    ///
    /// The arguments must match the function's parameter types exactly. The
    /// results are in the order of the function's result types.
    pub fn call(&mut self, name: &str, args: &[Value]) -> Result<Vec<Value>, CallError> {
        let entry = self
            .entry(name)
            .ok_or_else(|| CallError::NoSuchExport(name.to_string()))?;
        if entry.kind != ExternalKind::Func {
            return Err(CallError::NotAFunction(name.to_string()));
        }
        self.call_index(entry.index, args)
    }

    /// How many functions the function index space holds: the module's own,
    /// imported or defined, and the functions of other instances its tables
    /// came to hold.
    fn function_count(&self) -> usize {
        let foreign = self
            .linked
            .foreign
            .try_borrow()
            .map_or(0, |foreign| foreign.entries.len());
        self.function_types.len() + foreign
    }

    /// The index in the function index space of the function a host gave an
    /// origin, if the instance imports it or a table of it holds it: its own
    /// functions have none.
    pub fn function_of(&self, origin: Origin) -> Option<u32> {
        function_of(&self.linked, origin)
    }

    /// Lets the instance's tables hold `function`, a function of another
    /// instance: it takes the next index past the instance's own functions
    /// (or the one it already has, if the origin is the same), which a
    /// `funcref` entry can name and `call_indirect` can call, if the
    /// function's signature is the type the call names. Returns the index,
    /// or `None` when the instance holds [`MAX_FOREIGN_FUNCTIONS`] already.
    pub fn add_function(&self, function: HostFunction) -> Option<u32> {
        add_foreign(&self.linked, self.function_types.len(), function)
    }

    /// Lets go of the functions of other instances its tables hold, which
    /// hold those instances, when the instance is dead, so that instances
    /// that hold each other this way are not kept alive by it. A table that
    /// names one traps if it is called afterwards.
    pub fn release_functions(&self) {
        if let Ok(mut foreign) = self.linked.foreign.try_borrow_mut() {
            // Reusing an ordinal after retirement must not revive the old
            // VM calling convention, even when the table itself did not change.
            foreign.epoch = foreign.epoch.saturating_add(1);
            foreign.entries.clear();
            foreign.origins.clear();
        }
    }

    /// The precise contract of an imported or defined function.
    pub(crate) fn contract(&self, index: u32) -> Option<Signature> {
        self.linked
            .signatures
            .get(*self.function_types.get(index as usize)?)
    }

    /// The coarse slot types for a function in the module index space.
    pub fn function_type_at(&self, index: u32) -> Option<&FuncType> {
        let type_index = *self.function_types.get(index as usize)?;
        self.types.get(type_index as usize)
    }

    /// Calls the function at `index` of the function index space, as
    /// [`Instance::call`] calls an exported one: a host that holds a function
    /// of a table, which no export names, calls it this way. An index past
    /// the functions is [`CallError::BadFunctionReference`].
    pub fn call_index(&mut self, index: u32, args: &[Value]) -> Result<Vec<Value>, CallError> {
        self.call_index_on(index, args, self.fuel).0
    }

    /// [`call_index`](Instance::call_index) on `fuel`, which it needs no
    /// exclusive access for: the call is an activation of its own, so a host
    /// function it calls may run this instance again, and a host that holds
    /// the instance behind a `RefCell` borrows it shared. Returns the fuel
    /// left with the outcome.
    pub fn call_index_on(
        &self,
        index: u32,
        args: &[Value],
        fuel: u64,
    ) -> (Result<Vec<Value>, CallError>, u64) {
        let outcome = self.begin(index, args, fuel).and_then(|turn| match turn {
            Turn::Returned(values) => Ok(values),
            Turn::Import(call) if call.request.raise.is_some() => Err(CallError::Host(
                HostError::new("exception delivery requires a VM activation".to_owned()),
            )),
            Turn::Import(call) => Err(CallError::Host(HostError::new(format!(
                "import {} requires a VM activation",
                call.request.slot
            )))),
        });
        (outcome, self.left.get())
    }

    pub(crate) fn begin(&self, index: u32, args: &[Value], fuel: u64) -> Result<Turn, CallError> {
        self.begin_bounded(index, args, fuel, (0, 0))
    }

    /// A JS callback or another instance can already have Wasm frames
    /// suspended below this activation. They still occupy stack space.
    pub(crate) fn begin_bounded(
        &self,
        index: u32,
        args: &[Value],
        fuel: u64,
        occupied: (usize, usize),
    ) -> Result<Turn, CallError> {
        self.left.set(fuel);
        let ty = self
            .function_type_at(index)
            .ok_or(CallError::BadFunctionReference(index))?;
        let index = index as usize;
        if ty.params.len() != args.len() {
            return Err(CallError::ArgumentCount {
                expected: ty.params.len(),
                found: args.len(),
            });
        }
        for (position, (&expected, arg)) in ty.params.iter().zip(args).enumerate() {
            if arg.ty() != expected {
                return Err(CallError::ArgumentType {
                    index: position,
                    expected,
                    found: arg.ty(),
                });
            }
        }
        for arg in args {
            if let Value::FuncRef(Some(index)) = *arg
                && index as usize >= self.function_count()
            {
                return Err(CallError::BadFunctionReference(index));
            }
        }
        let result_types = ty.results.clone();
        let slots: Vec<u64> = args.iter().map(|arg| arg.bits()).collect();
        let mut state = self.state.activation(fuel);
        state.max_depth = state.max_depth.saturating_sub(occupied.0);
        state.max_slots = state.max_slots.saturating_sub(occupied.1);
        if state.max_depth == 0 || slots.len() > state.max_slots {
            return Err(CallError::Trap(Trap::StackOverflow));
        }
        let outcome = interp::run(&self.funcs, &self.linked, &mut state, index, &slots);
        self.turn(state, result_types, outcome)
    }

    /// Takes the functions recorded at the last trap.
    pub(crate) fn take_trapped(&self) -> Vec<u32> {
        std::mem::take(&mut self.trapped.borrow_mut())
    }

    pub(crate) fn resume(
        &self,
        call: Suspension,
        values: &[Value],
        fuel: u64,
    ) -> Result<Turn, CallError> {
        let Suspension {
            mut state,
            results,
            request,
        } = call;
        if !Rc::ptr_eq(&state.data, &self.state.data) {
            return Err(CallError::Trap(Trap::Inconsistent));
        }
        // Reentry may have spent some of the original budget.
        state.fuel = state.fuel.min(fuel);
        let outcome = state
            .accept(values, &request.results)
            .and_then(|()| interp::drive(&self.funcs, &self.linked, &mut state));
        self.turn(state, results, outcome)
    }

    fn turn(
        &self,
        state: interp::State,
        result_types: Vec<ValueType>,
        outcome: Result<Option<interp::Request>, Stop>,
    ) -> Result<Turn, CallError> {
        self.left.set(state.fuel);
        if matches!(outcome, Err(Stop::Trap(_))) {
            let imported = self.linked.slots.len();
            let mut trapped = self.trapped.borrow_mut();
            trapped.clear();
            trapped.extend(state.unwound.iter().map(|&index| (imported + index) as u32));
        }
        if let Some(request) = outcome.map_err(|stop| match stop {
            Stop::Trap(t) => CallError::Trap(t),
            Stop::Host(h) => CallError::Host(h),
        })? {
            return Ok(Turn::Import(Box::new(Suspension {
                state,
                request,
                results: result_types,
            })));
        }
        let results = state.stack;
        if results.len() != result_types.len() {
            return Err(CallError::Trap(Trap::Inconsistent));
        }
        result_types
            .iter()
            .zip(results)
            .map(|(&ty, bits)| {
                Value::from_bits(ty, bits).ok_or(CallError::Trap(Trap::Inconsistent))
            })
            .collect::<Result<_, _>>()
            .map(Turn::Returned)
    }

    /// The current value of the exported global `name`.
    pub fn global(&self, name: &str) -> Option<Value> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Global {
            return None;
        }
        let ty = self.global_types.get(entry.index as usize)?;
        let bits = self.state.globals.get(entry.index as usize)?.get();
        if ty.precise == wasm_module::ValType::V128 {
            return None;
        }
        Value::from_bits(ty.value, bits)
    }

    /// The index in the global index space of the exported global `name`
    /// (imports first), which says which import an export is again.
    pub fn exported_global_index(&self, name: &str) -> Option<u32> {
        let entry = self.entry(name)?;
        (entry.kind == ExternalKind::Global).then_some(entry.index)
    }

    /// The exported global `name` as a shared object: the instance and the
    /// handle see each other's changes, and the handle can be imported by
    /// another module (if it is not a `funcref` one, whose cell is an index
    /// into this instance's functions). `None` if the name is not an exported
    /// global.
    pub fn exported_global(&self, name: &str) -> Option<Global> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Global {
            return None;
        }
        let ty = self.global_types.get(entry.index as usize)?;
        let cell = self.state.globals.get(entry.index as usize)?;
        let precise = types::rename(ty.precise, |i| {
            self.type_ids.get(i as usize).copied().unwrap_or(u32::MAX)
        });
        let exact = (precise != wasm_module::ValType::from_value(ty.value)).then_some(precise);
        let high = self.state.global_highs.get(entry.index as usize)?.clone();
        Some(
            Global::from_cell(ty.value, ty.mutable, Rc::clone(cell))
                .with_exact(exact)
                .with_high(high),
        )
    }

    /// The exported memory `name` as a shared object: the instance and the
    /// handle see each other's changes (and each other's growth), and the
    /// handle can be imported by another module.
    pub fn exported_memory(&self, name: &str) -> Option<Memory> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Memory {
            return None;
        }
        self.state.memory_at(entry.index).cloned()
    }

    /// The memory index the export `name` is of, if it is a memory.
    pub(crate) fn exported_memory_index(&self, name: &str) -> Option<u32> {
        let entry = self.entry(name)?;
        (entry.kind == ExternalKind::Memory).then_some(entry.index)
    }

    /// The number of entries of the exported table `name`.
    pub fn table_size(&self, name: &str) -> Option<usize> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Table {
            return None;
        }
        self.state
            .tables
            .get(entry.index as usize)
            .map(|table| table.len() as usize)
    }

    /// The entry `index` of the exported table `name`.
    pub fn table_get(&self, name: &str, index: usize) -> Option<Value> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Table {
            return None;
        }
        self.state
            .tables
            .get(entry.index as usize)?
            .get(u32::try_from(index).ok()?)
    }

    /// The exported table `name` as a shared object: the instance and the
    /// handle see each other's changes. The handle of an `externref` table
    /// can be imported by another module; a `funcref` one holds indices into
    /// this instance's functions (see [`Table`]), which only this instance's
    /// own functions, the functions of other instances it was given with
    /// [`add_function`](Instance::add_function), and null may be written
    /// into. `None` for a name that is
    /// not a table.
    pub fn exported_table(&self, name: &str) -> Option<Table> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Table {
            return None;
        }
        self.state.tables.get(entry.index as usize).cloned()
    }

    /// Calls `visit` with the handle of every non-null `externref` the
    /// instance holds: in its tables, imported or its own, and in its
    /// `externref` globals, with repeats (see [`Table::visit_handles`]). A host that keeps the values behind
    /// its handles uses this to find the ones still in use between calls:
    /// nothing else of the instance holds an `externref` once a call has
    /// returned (a passive element segment of `externref` items holds only
    /// nulls).
    /// Wakes up to `count` waiters on a shared memory's `address`.
    pub(crate) fn notify(&self, memory: u32, address: usize, count: u32) -> i32 {
        let waiters = self
            .state
            .memory_at(memory)
            .and_then(|m| m.waiters.as_ref());
        waiters.map_or(0, |waiters| {
            i32::try_from(waiters.notify(address, count as usize)).unwrap_or(i32::MAX)
        })
    }

    /// Queues the calling agent on a shared memory's `address`, if it holds
    /// `expected`.
    pub(crate) fn register_wait(
        &self,
        memory: u32,
        address: usize,
        expected: u64,
        wide: bool,
        zero: bool,
    ) -> Option<crate::buffers::Registration> {
        let memory = self.state.memory_at(memory)?;
        let bytes = if wide { 8 } else { 4 };
        memory
            .waiters
            .as_ref()?
            .register(address, expected, zero, None, || {
                let data = memory.bytes()?;
                let mut word = [0; 8];
                word[..bytes].copy_from_slice(data.get(address..address + bytes)?);
                Some(u64::from_le_bytes(word))
            })
    }

    pub fn visit_externrefs(&self, visit: &mut dyn FnMut(u32)) {
        for table in &self.state.tables {
            table.visit_handles(visit);
        }
        for (global, cell) in self.global_types.iter().zip(&self.state.globals) {
            if global.value != ValueType::Ref(RefType::ExternRef) {
                continue;
            }
            if let Some(Value::ExternRef(Some(handle))) = Value::from_bits(global.value, cell.get())
            {
                visit(handle);
            }
        }
        // Only while its code runs is this borrowed, which no script can be
        // doing then.
        if let Ok(segments) = self.state.elems.try_borrow() {
            for (items, &references) in segments.iter().zip(&self.reference_elements) {
                if references {
                    items
                        .iter()
                        .filter_map(|&bits| gc::handle(bits))
                        .for_each(&mut *visit);
                }
            }
        }
    }

    /// The bytes of the exported memory `name`. The guard must be dropped
    /// before anything else touches the memory.
    pub fn memory(&self, name: &str) -> Option<MemoryBytes<'_>> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Memory {
            return None;
        }
        self.state.memory.bytes()
    }
}
