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
//! links function imports only (see Host functions below). An imported
//! table, memory or global is refused either way, and so is an imported
//! function whose type mentions a reference. Everything [`crate::wasm_validate`]
//! does not model (SIMD, atomics, exceptions, tail calls, GC, typed function
//! references), fail
//! [`Instance::new`] with [`InstantiateError::Unsupported`] before anything
//! runs; no function is ever executed partially.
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
//! the limit is refused. A call stack deeper than [`Limits::max_call_depth`]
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
//! A host function returns exactly its declared result types. The engine
//! coerces what a JavaScript function returns (`undefined` to `0`, a string
//! to a number) and throws a `TypeError` for a `BigInt` where a number is
//! wanted; this crate reports [`HostErrorKind::BadResults`] instead. A host
//! failure carries a message, not a JavaScript value, and a host function
//! cannot call back into the instance.

use std::collections::HashMap;
use std::fmt;

use crate::wasm_module::{
    self, ConstExpr, DataMode, ElementMode, ExternalKind, FuncType, GlobalType, ImportDesc,
    RefType, ValueType,
};
use crate::wasm_validate::{self, ValidateError};

mod compile;
mod host;
mod interp;
mod numeric;

#[cfg(test)]
mod builder;
#[cfg(test)]
mod differential;
#[cfg(test)]
mod host_differential;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod programs;
#[cfg(test)]
mod table_differential;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
mod tests;

pub use host::{Caller, HostError, HostErrorKind, HostFunction, Imports, LinkError, LinkErrorKind};

use host::{Linked, Linker};
use interp::{MAX_PAGES, PAGE_SIZE, State, Stop};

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

/// The slot of a null reference; the slot of a reference to function `f` (or
/// of the `externref` with handle `h`) is `f + 1` (`h + 1`), so the zeroed
/// slot of a fresh local is a null one.
pub(crate) const NULL_REF: u64 = 0;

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
}

impl fmt::Display for InstantiateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstantiateError::Invalid(error) => write!(f, "{error}"),
            InstantiateError::Unsupported(what) => write!(f, "unsupported by the executor: {what}"),
            InstantiateError::Limit(what) => write!(f, "over a limit: {what}"),
            InstantiateError::Segment(message) => f.write_str(message),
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

/// An instantiated module.
pub struct Instance {
    funcs: Vec<compile::Func>,
    linked: Linked,
    state: State,
    types: Vec<FuncType>,
    function_types: Vec<u32>,
    global_types: Vec<GlobalType>,
    table_types: Vec<RefType>,
    exports: Vec<ExportEntry>,
    export_index: HashMap<String, usize>,
    fuel: u64,
}

fn unsupported(what: &str) -> InstantiateError {
    InstantiateError::Unsupported(what.to_string())
}

fn inconsistent(what: &str) -> InstantiateError {
    InstantiateError::Inconsistent(what.to_string())
}

/// The bits of a constant expression.
fn evaluate(expr: ConstExpr, globals: &[u64], functions: usize) -> Result<u64, InstantiateError> {
    match expr {
        ConstExpr::I32(v) => Ok(u64::from(v as u32)),
        ConstExpr::I64(v) => Ok(v as u64),
        ConstExpr::F32(bits) => Ok(u64::from(bits)),
        ConstExpr::F64(bits) => Ok(bits),
        ConstExpr::GlobalGet(index) => globals
            .get(index as usize)
            .copied()
            .ok_or_else(|| inconsistent("constant expression names an unknown global")),
        ConstExpr::RefNull(_) => Ok(NULL_REF),
        ConstExpr::RefFunc(index) if (index as usize) < functions => Ok(function_reference(index)),
        ConstExpr::RefFunc(_) => Err(inconsistent("ref.func of an unknown function")),
    }
}

/// Links every function import of `module` against `imports`.
fn link_imports(
    module: &wasm_module::Module<'_>,
    imports: Imports,
    canonical: &[u32],
    numeric_only: &[bool],
) -> Result<Linked, InstantiateError> {
    let mut linker = Linker::new(imports);
    let mut slots = Vec::new();
    let mut type_ids = Vec::new();
    for (position, import) in module.imports.iter().enumerate() {
        let type_index = match import.desc {
            ImportDesc::Func(type_index) => type_index as usize,
            ImportDesc::Table(_) => return Err(unsupported("table imports")),
            ImportDesc::Memory(_) => return Err(unsupported("memory imports")),
            ImportDesc::Global(_) => return Err(unsupported("global imports")),
        };
        let ty = module
            .types
            .get(type_index)
            .ok_or_else(|| inconsistent("import type"))?;
        if !numeric_only.get(type_index).copied().unwrap_or(false) {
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
            canonical
                .get(type_index)
                .copied()
                .ok_or_else(|| inconsistent("import type id"))?,
        );
    }
    Ok(Linked {
        hosts: linker.hosts,
        slots,
        type_ids,
    })
}

impl Instance {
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

    /// Instantiates `bytes`, linking its function imports against `imports`,
    /// with the default [`Limits`].
    pub fn with_imports(bytes: &[u8], imports: Imports) -> Result<Instance, InstantiateError> {
        Instance::with_imports_and_limits(bytes, imports, Limits::default())
    }

    /// Instantiates `bytes`, linking its function imports against `imports`.
    ///
    /// The imports are linked in the module's order, before anything else, so
    /// the first one that cannot be linked is the one reported. Only function
    /// imports are supported; a module that imports a table, a memory or a
    /// global is refused as unsupported, and so is an imported function whose
    /// type mentions a reference type. Entries of `imports` that the module
    /// does not import are ignored.
    pub fn with_imports_and_limits(
        bytes: &[u8],
        imports: Imports,
        limits: Limits,
    ) -> Result<Instance, InstantiateError> {
        Instance::build(bytes, Some(imports), limits)
    }

    fn build(
        bytes: &[u8],
        imports: Option<Imports>,
        limits: Limits,
    ) -> Result<Instance, InstantiateError> {
        let module = wasm_module::parse(bytes).map_err(|error| match error.kind {
            wasm_module::ErrorKind::Unsupported => unsupported(&error.to_string()),
            wasm_module::ErrorKind::Malformed => {
                InstantiateError::Invalid(ValidateError::Module(error))
            }
        })?;
        wasm_validate::validate_bodies(&module, bytes).map_err(|error| match error.kind {
            wasm_validate::ErrorKind::Unsupported => unsupported(&error.to_string()),
            _ => InstantiateError::Invalid(ValidateError::Function(error)),
        })?;

        if imports.is_none() && !module.imports.is_empty() {
            return Err(unsupported("imports: the module must be import-free"));
        }
        if module.memories.len() > 1 {
            return Err(unsupported("more than one memory"));
        }

        // Types: canonical ids for call_indirect, and which are numeric only.
        let mut ids: HashMap<(&[ValueType], &[ValueType]), u32> = HashMap::new();
        let mut canonical = Vec::with_capacity(module.types.len());
        for (index, ty) in module.types.iter().enumerate() {
            let next = u32::try_from(index).map_err(|_| inconsistent("type count"))?;
            let id = *ids
                .entry((ty.params.as_slice(), ty.results.as_slice()))
                .or_insert(next);
            canonical.push(id);
        }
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

        let linked = match imports {
            Some(imports) => link_imports(&module, imports, &canonical, &numeric_only)?,
            None => Linked::none(),
        };

        let env = compile::Env {
            module: &module,
            canonical: &canonical,
        };
        let mut funcs = Vec::with_capacity(module.function_bodies.len());
        for index in 0..module.function_bodies.len() {
            funcs.push(compile::compile(&env, bytes, index)?);
        }

        let mut state = State::new(limits.max_call_depth, limits.max_stack_slots);
        state.fuel = limits.fuel;

        // Globals, in order, so that an initialiser can read an earlier one.
        let function_count = linked.slots.len() + funcs.len();
        let mut global_types = Vec::with_capacity(module.globals.len());
        for global in &module.globals {
            let init = global
                .init
                .ok_or_else(|| inconsistent("global without an initialiser"))?;
            let value = evaluate(init, &state.globals, function_count)?;
            state.globals.push(value);
            global_types.push(global.ty);
        }

        // Memory.
        if let Some(limits_of_memory) = module.memories.first() {
            if limits_of_memory.initial > limits.max_memory_pages {
                return Err(InstantiateError::Limit(format!(
                    "memory of {} pages exceeds the limit of {}",
                    limits_of_memory.initial, limits.max_memory_pages
                )));
            }
            let size = (limits_of_memory.initial as usize)
                .checked_mul(PAGE_SIZE)
                .ok_or_else(|| InstantiateError::Limit("memory size overflows".to_string()))?;
            state
                .memory
                .try_reserve_exact(size)
                .map_err(|_| InstantiateError::Limit("memory allocation failed".to_string()))?;
            state.memory.resize(size, 0);
            let declared = limits_of_memory
                .maximum
                .map_or(MAX_PAGES, |maximum| maximum as usize);
            state.max_pages = declared.min(limits.max_memory_pages as usize);
        }

        // Tables.
        for table in &module.tables {
            if table.limits.initial > limits.max_table_entries {
                return Err(InstantiateError::Limit(format!(
                    "table of {} entries exceeds the limit of {}",
                    table.limits.initial, limits.max_table_entries
                )));
            }
            let mut entries: Vec<u64> = Vec::new();
            entries
                .try_reserve_exact(table.limits.initial as usize)
                .map_err(|_| InstantiateError::Limit("table allocation failed".to_string()))?;
            entries.resize(table.limits.initial as usize, NULL_REF);
            state.tables.push(entries);
            let declared = table
                .limits
                .maximum
                .map_or(i32::MAX as u32, |maximum| maximum.min(i32::MAX as u32));
            state
                .table_max
                .push(declared.min(limits.max_table_entries) as usize);
        }

        // Element segments, then data segments, each checked as it is applied.
        // A segment's items are evaluated first, in order; an active segment
        // is then copied into its table and, like a declarative one, dropped.
        for segment in &module.elements {
            let items = segment
                .items
                .iter()
                .map(|&item| evaluate(item, &state.globals, function_count))
                .collect::<Result<Vec<u64>, InstantiateError>>()?;
            match segment.mode {
                ElementMode::Passive => state.elems.push(items),
                ElementMode::Declarative => state.elems.push(Vec::new()),
                ElementMode::Active { table, offset } => {
                    let offset =
                        u64::from(evaluate(offset, &state.globals, function_count)? as u32);
                    let entries = state
                        .tables
                        .get_mut(table as usize)
                        .ok_or_else(|| inconsistent("element segment table"))?;
                    let end = offset + items.len() as u64;
                    if end > entries.len() as u64 {
                        return Err(InstantiateError::Segment(
                            "Element is trying to set an out of bounds table index".to_string(),
                        ));
                    }
                    entries
                        .get_mut(offset as usize..end as usize)
                        .ok_or_else(|| inconsistent("element segment bounds"))?
                        .copy_from_slice(&items);
                    state.elems.push(Vec::new());
                }
            }
        }
        for segment in &module.data {
            let contents = bytes
                .get(segment.bytes.clone())
                .ok_or_else(|| inconsistent("data segment outside the module"))?;
            match segment.mode {
                DataMode::Passive => state.data.push(contents.to_vec()),
                DataMode::Active { offset, .. } => {
                    let offset =
                        u64::from(evaluate(offset, &state.globals, function_count)? as u32);
                    let memory = state.memory.len() as u64;
                    let length = contents.len() as u64;
                    let describe = |reason: &str| {
                        InstantiateError::Segment(format!(
                            "Invalid data segment initialization: segment of {length} bytes memory of {memory} bytes, at offset {offset}, {reason}"
                        ))
                    };
                    if memory < length {
                        return Err(describe("segment is too big"));
                    }
                    if offset > memory - length {
                        return Err(describe("segment writes outside of memory"));
                    }
                    let target = state
                        .memory
                        .get_mut(offset as usize..(offset + length) as usize)
                        .ok_or_else(|| inconsistent("data segment bounds"))?;
                    target.copy_from_slice(contents);
                    state.data.push(Vec::new());
                }
            }
        }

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

        let mut instance = Instance {
            funcs,
            linked,
            state,
            types: module.types.clone(),
            function_types: module.function_types.clone(),
            global_types,
            table_types: module.tables.iter().map(|table| table.element).collect(),
            exports,
            export_index,
            fuel: limits.fuel,
        };
        if let Some(start) = module.start {
            instance
                .invoke(start as usize, &[])
                .map_err(|stop| match stop {
                    Stop::Trap(trap) => InstantiateError::Start(trap),
                    Stop::Host(error) => InstantiateError::Host(error),
                })?;
        }
        Ok(instance)
    }

    /// Runs function `index` of the function index space, imports first.
    fn invoke(&mut self, index: usize, args: &[u64]) -> Result<Vec<u64>, Stop> {
        self.state.fuel = self.fuel;
        interp::run(&self.funcs, &mut self.linked, &mut self.state, index, args)
    }

    fn entry(&self, name: &str) -> Option<&ExportEntry> {
        self.export_index
            .get(name)
            .and_then(|&index| self.exports.get(index))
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
        let index = entry.index as usize;
        let ty = self
            .function_types
            .get(index)
            .and_then(|&type_index| self.types.get(type_index as usize))
            .ok_or(CallError::Trap(Trap::Inconsistent))?;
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
                && index as usize >= self.function_types.len()
            {
                return Err(CallError::BadFunctionReference(index));
            }
        }
        let result_types = ty.results.clone();
        let slots: Vec<u64> = args.iter().map(|arg| arg.bits()).collect();
        let results = self.invoke(index, &slots).map_err(|stop| match stop {
            Stop::Trap(trap) => CallError::Trap(trap),
            Stop::Host(error) => CallError::Host(error),
        })?;
        if results.len() != result_types.len() {
            return Err(CallError::Trap(Trap::Inconsistent));
        }
        result_types
            .iter()
            .zip(results)
            .map(|(&ty, bits)| {
                Value::from_bits(ty, bits).ok_or(CallError::Trap(Trap::Inconsistent))
            })
            .collect()
    }

    /// The current value of the exported global `name`.
    pub fn global(&self, name: &str) -> Option<Value> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Global {
            return None;
        }
        let ty = self.global_types.get(entry.index as usize)?;
        let bits = *self.state.globals.get(entry.index as usize)?;
        Value::from_bits(ty.value, bits)
    }

    /// The number of entries of the exported table `name`.
    pub fn table_size(&self, name: &str) -> Option<usize> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Table {
            return None;
        }
        self.state.tables.get(entry.index as usize).map(Vec::len)
    }

    /// The entry `index` of the exported table `name`.
    pub fn table_get(&self, name: &str, index: usize) -> Option<Value> {
        let entry = self.entry(name)?;
        if entry.kind != ExternalKind::Table {
            return None;
        }
        let bits = *self.state.tables.get(entry.index as usize)?.get(index)?;
        let element = *self.table_types.get(entry.index as usize)?;
        Value::from_bits(ValueType::Ref(element), bits)
    }

    /// The bytes of the exported memory `name`.
    pub fn memory(&self, name: &str) -> Option<&[u8]> {
        let entry = self.entry(name)?;
        (entry.kind == ExternalKind::Memory).then_some(self.state.memory.as_slice())
    }
}
