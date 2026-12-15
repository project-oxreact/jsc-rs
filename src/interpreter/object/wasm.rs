// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The argument checks, their order and their messages, the import checks and
// the conversion of arguments for an exported function below are adapted from
// WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/wasm/js/JSWebAssembly.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyModuleConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyInstanceConstructor.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyHelpers.h
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyInstance.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyModuleRecord.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyFunction.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyMemoryConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyMemoryPrototype.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyMemory.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyGlobalConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyGlobalPrototype.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyGlobal.cpp
//   Source/JavaScriptCore/wasm/WasmGlobal.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyTableConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyTablePrototype.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyTable.cpp
//   Source/JavaScriptCore/wasm/WasmTable.cpp
//
// They are covered by:
//
// Copyright (C) 2016-2021 Apple Inc. All rights reserved.
// Copyright (C) 2016-2022 Apple Inc. All rights reserved.
// Copyright (C) 2016-2024 Apple Inc. All rights reserved.
// Copyright (C) 2019-2021 Apple Inc. All rights reserved.
// Copyright (C) 2019-2023 Apple Inc. All rights reserved.
// Copyright (C) 2017-2024 Apple Inc. All rights reserved.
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

//! The synchronous part of the `WebAssembly` namespace: `validate`,
//! `new WebAssembly.Module`, `new WebAssembly.Instance`, `new WebAssembly.Memory`,
//! `new WebAssembly.Global`, `new WebAssembly.Table`, `WebAssembly.Module.imports`, `exports` and
//! `customSections`, and the exported functions, memories, tables and globals of an instance, over
//! [`crate::wasm_exec`].
//!
//! Like a typed array, each of these is an ordinary object cell with its
//! internal slot in a side table keyed by the cell's handle, pruned when a
//! collection finds the cell dead.
//!
//! * A **module** cell holds a copy of the validated bytes.
//! * An **instance** cell holds the running [`wasm_exec::Instance`]. The
//!   `exports` object it answers with is a frozen object without a prototype,
//!   as in the engine, and a hidden edge keeps it alive with the instance.
//! * An **exported function** is a cell whose slot names the instance and the
//!   function index. It is a `Function` of the realm: its prototype is
//!   `Function.prototype` (so `instanceof Function` holds), `typeof` says
//!   `"function"`, and it has the engine's own `length` (the parameter count)
//!   and `name` (the function index as a string), in that order, read-only and
//!   configurable, and no `prototype`, so it is not a constructor. It is
//!   callable from a script through a variable that holds it
//!   (`const f = instance.exports.f; f(1)`) or as `instance.exports.f(1)`. A
//!   hidden edge keeps the instance cell alive for as long as the function is,
//!   and the instance finds the function objects it has made again by index
//!   (see `wasm_function_holder`), so one function has one cell however it is
//!   reached (by any of its export names, or out of a table that holds it) and
//!   `===` works as it does there. `Function.prototype.toString` uses the
//!   original function index even when the name is deleted or replaced.
//!   Accesses to `caller` and `arguments` are refused.
//! * A **memory** cell holds a [`wasm_exec::Memory`] handle, the same shared
//!   store the instances that use the memory run over. Ordinary fixed
//!   buffers detach on every growth. Fixed shared buffers keep the old
//!   extent, and growable shared buffers follow the memory's size. Shared
//!   wrappers are frozen and keep the memory's reservation alive.
//!   A memory an instance exports has one cell however many names export it,
//!   and a memory a script imports keeps its own cell, so `exports.m === m`.
//!   `grow`, the `buffer` getter, `toFixedLengthBuffer` and `toResizableBuffer`
//!   are properties of `WebAssembly.Memory.prototype`, function objects with the
//!   engine's names, lengths and attributes (see the `namespace` module). Each
//!   brands its receiver first, so `grow.call({})` and a getter read through an
//!   object that merely inherits from the prototype throw the engine's
//!   `TypeError`, in the realm the function belongs to.
//! * A **global** cell holds a [`wasm_exec::Global`] handle, the same shared cell an
//!   instance that imports or exports the global runs over, so a mutable global is
//!   one variable for scripts and instances alike. `value` is an accessor of
//!   `WebAssembly.Global.prototype`, and `valueOf` a method of it (see the
//!   `namespace` module): the getter reads a Number (a BigInt for `i64`) for a
//!   number type, and the setter writes by `ToInt32`, `ToBigInt64`, `ToFloat32` or
//!   `ToNumber`, throwing the engine's `TypeError` for a receiver that is no global
//!   and for an immutable global before it converts anything. The setter runs a
//!   value that is an object in a frame of its own (`BuiltinFrame::WasmGlobalSet`),
//!   so the value's conversion hooks run after those checks and in the script's
//!   frames.
//!   An `externref` global holds any script value (`undefined` is the default and
//!   `null` the null reference): the realm's pool keeps the value behind a handle
//!   (see the `table` module), so reading gives the stored value itself and wasm
//!   code moves the handle between globals and tables. A `funcref` (or `anyfunc`)
//!   global holds `null` (the default) or an exported function, and reads give back
//!   that function object; any other value is the engine's `TypeError` ("Argument
//!   value did not match the reference type"). One the script made holds a handle on
//!   the function object, as a table the script made does; one an instance exports
//!   holds an index of the instance's functions, so that its code runs on it, and a
//!   function of another instance written to it gets the next index past the
//!   instance's own (see the `globals` module). Because the cell of a `funcref`
//!   global means nothing to another instance, an immutable `funcref` import is a
//!   copy that holds the function (the object it was given, if it is a global
//!   object, is still the one exported again). A mutable import translates
//!   each access through the original global object. A
//!   global converts to a primitive as its `valueOf` says, so `g + 1`, `g < 2`,
//!   `-g`, `Number(g)` and the like read the value, while `String(g)` and
//!   template literals give `[object WebAssembly.Global]`. While the global's
//!   `valueOf`, `toString` and `@@toPrimitive` are the engine's (found nowhere
//!   but where the engine put them, on the object or along its prototype chain)
//!   the conversion reads the value directly; once the script replaced one, the
//!   conversions the compiler lowers into frames call what they find, as for any
//!   object. An exported global is the
//!   script's own object when the script imported it (a mutable one, or an
//!   immutable one given as an object), one object for a mutable global however many
//!   names export it, and one object per name for an immutable global that was
//!   defined or copied from a number, as in the engine.
//! * A **table** cell holds a handle on the executor's table, which the instances
//!   that import it share and which an instance that exports its own table gives
//!   out: the `length` getter and `get`, `set` and `grow`, properties of
//!   `WebAssembly.Table.prototype` (see the `namespace` module), act on the table
//!   the receiver holds, and brand it first, in the engine's words.
//!   An imported table is exported again as the same object, and one table is one
//!   object however many names export it. The values of an `externref` table are
//!   kept by the realm (see the `table` module). A table of functions the script
//!   made holds exported functions of any instance the same way, and the table of
//!   functions an instance exports holds that instance's functions, read back as
//!   the function objects the instance exports, or new ones for the functions no
//!   export names; each function is one object however it is reached. Both take
//!   null.
//! * **`Module.imports`, `exports` and `customSections`** read the module's
//!   bytes again, with the decoder the executor uses. `imports` and `exports`
//!   return a new array of new objects, `{ module, name, kind }` and
//!   `{ name, kind }` in the order of the module, with the kinds `function`,
//!   `table`, `memory` and `global`; the shell the engine is checked against
//!   has no type reflection, so there is no `type` member. `customSections`
//!   returns a new array with one new `ArrayBuffer` holding a copy of the
//!   payload of every custom section, in any position of the module, whose
//!   name is the argument's string. The names are UTF-8, so a string with a
//!   lone surrogate matches none. The checks come in the engine's order: too
//!   few arguments, an argument that is no `WebAssembly.Module`, then the
//!   conversion of the name. Each call costs fuel by the size of the module it
//!   reads and of what it makes, from the same [`FUEL`] as running wasm code,
//!   and every copied payload reserves its bytes from the buffer budget.
//!
//! # Promises
//!
//! `WebAssembly.compile` and `WebAssembly.instantiate` return intrinsic
//! promises and do their work as tasks of the script's event loop (see
//! [`deferred`]). What the engine does in the call is done in the call: the
//! checks of the arguments reject the promise at once, the bytes are copied
//! (later writes to the buffer change nothing), and a module that is given to
//! `instantiate` is linked, so its link errors reject at once, with the
//! call quoted as the engine quotes it. Validating bytes, linking the imports
//! of a module that was made from them, applying the segments and running the
//! start function happen in the task, with no call to quote, and resolve or
//! reject the promise there. Each task runs after the microtasks that are
//! queued have drained, and the microtasks it queues drain before the next
//! task; tasks run in the order they were made, where the engine's compile
//! threads finish in any order. The values and messages are those of the
//! synchronous interface, which shares the code.
//!
//! # Bounds
//!
//! A module is at most [`MAX_MODULE_BYTES`]. Module and instance cells
//! reserve their bytes. Local memories pay for allocated pages as they grow.
//! Shared memories reserve their maximum up front because other agents can
//! grow them. Imports retain the original owner's buffer budget (see
//! [`super::typed`]), so wasm memory counts against the same
//! [`super::typed::MAX_LIVE_BYTES`] as `ArrayBuffer` storage. Calls are bounded by
//! the executor's call depth and operand stack, and all wasm work in a realm
//! by one [`FUEL`] budget that ends the script like its instruction budget does.
//!
//! # Limits and unsupported cases
//!
//! Allocation limits produce catchable errors or a failed Wasm grow.
//! Paths without a runtime implementation can still return `Error::Unsupported`.
//! * Modules over the size bound.
//! * More struct and array references live at once, or a longer array, than
//!   the realm's handle pool and the executor hold.
//! * Tables: growth past the
//!   room reserved for the table (the most a table
//!   without a maximum has is [`MAX_TABLE_ENTRIES`] entries, though one may be
//!   made with up to what the buffer budget holds), and more than a fixed
//!   number of distinct values held by tables at once. `grow` of a table by
//!   `table.grow` inside an instance fails with `-1` past the same room, where
//!   the engine allows ten million entries.
//! * Globals: more than a fixed number of distinct values held by globals
//!   and tables at once, and a script getter on a descriptor. A global whose `valueOf`, `toString`, `@@toPrimitive` or tag the
//!   script replaced, on the object or on a prototype, is refused where a
//!   conversion would have to run it without a frame (an operator other than
//!   `+`, an argument of a string method, a constructor, or a method of the
//!   memories and tables), and an `i64` global is refused as an argument of
//!   builtins that read their numbers without BigInt forms.
//! * Function imports with unsupported signatures. Ordinary JS imports use
//!   one wrapper per binding. The VM calls the target with undefined this and
//!   converts the result before resuming the suspended Wasm instruction
//!   stream. An exported Wasm function runs on the fuel of the call that
//!   reached it, a trap of it is the importer's trap, and a signature other
//!   than the one imported is the engine's `LinkError`. The importer keeps
//!   the function, and so its instance and what that reserved, and hands out
//!   the same object when it exports or tabulates the import again. An
//!   instance that is running is entered again, in an activation of its own
//!   over its shared state, when a function it called (through an import or
//!   a table) calls it back; the host calls running at once are bounded
//!   ([`wasm_exec::MAX_HOST_DEPTH`]), past which the call is the engine's
//!   `RangeError` for a stack overflow. Non-callable values link as the
//!   engine links them (a `LinkError`), and so do mutable globals given anything but a
//!   `WebAssembly.Global`. A memory import takes a `WebAssembly.Memory` and shares
//!   it; a table import takes a `WebAssembly.Table` of the module's element type
//!   and shares it; a global import takes a
//!   `WebAssembly.Global` of its type and mutability and shares it; an
//!   immutable numeric global also takes a Number (a BigInt for `i64`), which
//!   the instance copies. Anything else is the engine's `LinkError`.
//! * The SIMD instructions, relaxed ones included, work on `v128` operands, in
//!   the interpreter only, as are `v128` locals, globals and block types. A
//!   function with a `v128` in its signature, and a `v128` global, can be
//!   used by WebAssembly and not by script, as in the engine. Function references cross instance
//!   boundaries using the destination instance's function indices. An
//!   `i64` parameter given a number is the engine's `TypeError`.
//! * Memories: `address: 'i64'` memories, memories of more than
//!   [`MAX_PAGES`] pages or that would have to grow past it,
//!   `toResizableBuffer` of a shared memory whose maximum is past it,
//!   and an argument of `grow` whose conversion would run the script's own
//!   `valueOf`. The errors for the other argument checks are the engine's.
//! * Compile options that name `builtins` or `importedStringConstants`, and
//!   options that are a proxy or have a getter for either, where the engine
//!   reads them: for `new WebAssembly.Module`, `compile`, an `instantiate` of
//!   bytes, and a `validate` of bytes that are a module. The engine reads
//!   `importedStringConstants` and then `builtins`, so a getter could run, throw
//!   or detach the buffer there. It does not read them for an `instantiate` of
//!   a module or a `validate` of bytes that are not one, and neither does this
//!   engine: those calls run with any options object.
//! * `WebAssembly.Module.customSections` with a name that is a `Date`, which the
//!   engine cannot convert on its own. A name with a script's own `toString` or
//!   `valueOf` converts as any argument does, in the frame of the function.
//!   The three functions are properties of the `Module` constructor like any
//!   other (see the `namespace` module): a call by name reads the property and
//!   calls what it finds, so a replaced, deleted or inherited function, an
//!   alias, a borrowed call and `call`, `apply`, `Reflect` and spread all run
//!   the function they name, in the realm that owns it. The module is checked
//!   before the conversion of the name, as the engine does.
//! * Anything of the interface not named above:
//!   `promising`, `Suspending`, `SuspendError`, `compileStreaming` and
//!   `instantiateStreaming`. Reading one of those names, or a member of a
//!   prototype that this engine has no value for, is refused, not answered as
//!   missing. So is a list of the own properties of the namespace that
//!   `Object.keys`, `values`, `entries`, `getOwnPropertyNames`,
//!   `getOwnPropertyDescriptors` and `Reflect.ownKeys` make, which would leave
//!   those names out. `for`-`in` over the namespace and `hasOwnProperty` of
//!   one of those names are not refused and answer with what this engine
//!   has. `compile` and `instantiate` refuse more than [`MAX_MODULE_BYTES`]
//!   of bytes, and more requests waiting at once than the realm bounds. A
//!   buffer that is detached, or a view that is detached or out of bounds,
//!   is not refused: the engine's `TypeError` is thrown by `validate` and
//!   `new WebAssembly.Module` and rejects the promise of `compile` and
//!   `instantiate`, before any later argument is read. A realm
//!   the engine makes without a shell (not `createGlobalObject`) has no
//!   `WebAssembly`.
//!
//! Errors carry the engine's names: `CompileError`, `LinkError` and
//! `RuntimeError`, with its messages, including the call's source quoted the
//! way it does where it does.

mod gc;
pub(super) use gc::gc_object;
mod builtins;
mod calls;
mod construct;
mod exceptions;
use exceptions::TagData;
mod jspi;
mod linking;
mod names;
pub(in crate::interpreter) use calls::WasmStep;
pub(in crate::interpreter) use linking::WasmWork;
use linking::{Destination, Plan};
mod deferred;
mod esm;
mod reflection;
pub(crate) use esm::shape as wasm_module_shape;
mod globals;
mod namespace;
mod table;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tier_tests;

pub(in crate::interpreter) use deferred::DeferredWasm;
use namespace::CellKind;
pub(in crate::interpreter::object) use namespace::Roots;
pub(crate) use namespace::WasmFunction;

use super::typed::{MAX_BUFFER_BYTES, OUT_OF_BOUNDS_VIEW, SHARED_NAMES, Slot as TypedSlot};
use super::*;
use crate::buffers::{self, ArrayBuffer, ElementType};
use crate::property::{Descriptor, SymbolId};
use crate::wasm::Feature;
use crate::wasm_exec::{
    self, CallError, HostFunction, Imports, InstantiateError, Limits, LinkErrorKind, Prepared, Trap,
};
use crate::wasm_module::{self, ExternalKind, ImportDesc, RefType, ValueType};
use crate::wasm_validate::{self, ValidateError};
use std::cell::{Cell, RefCell};
use table::{ExternPool, MISMATCH, TableData};

/// The largest module a script can create, in bytes.
pub(crate) const MAX_MODULE_BYTES: usize = 1 << 20;
/// The most pages an instance can grow its memory to.
pub(crate) const MAX_PAGES: u32 = (MAX_BUFFER_BYTES / 65536) as u32;
/// The work all wasm code of a realm may do: calls and backward branches.
pub(crate) const FUEL: u64 = 100_000_000;
/// The most table entries an instance may have.
const MAX_TABLE_ENTRIES: u32 = 100_000;
/// The most pages a memory may declare, which the engine's 32-bit memories
/// all fit in.
const WASM_MAX_DECLARABLE_PAGES: u32 = 65536;

const NOT_A_BUFFER: &str = "first argument must be an ArrayBufferView or an ArrayBuffer";

/// What a cell is. Everything in it is shared, so a clone is cheap.
#[derive(Clone)]
pub(super) enum Slot {
    /// The `WebAssembly` object of a global.
    Namespace,
    /// The `exports` object of an instance.
    Exports,
    Module(Rc<ModuleData>),
    Tag(Rc<TagData>),
    Exception(Rc<TagData>),
    Instance(Rc<InstanceData>),
    Function(Rc<FunctionData>),
    Memory(Rc<MemoryData>),
    Global(Rc<GlobalData>),
    Table(Rc<TableData>),
    /// A struct or array.
    Gc(Rc<wasm_exec::gc::Object>),
    /// A `WebAssembly.Suspending` object, which holds its function.
    Suspending,
}

/// A `WebAssembly.Global`: a handle on the executor's global, which the
/// instances that import or export it share.
pub(super) struct GlobalData {
    global: wasm_exec::Global,
    /// The instance whose function indices a `funcref` global holds, when the
    /// instance made the global (or copied it from an import). A `funcref`
    /// global the script made holds handles of the realm's pool, like a table
    /// the script made, and has none.
    owner: Option<Rc<InstanceData>>,
}

/// A `WebAssembly.Memory`: a handle on the executor's memory, which the
/// instances that use it and the `buffer` of the object share.
pub(super) struct MemoryData {
    memory: wasm_exec::Memory,
    /// The bytes this object reserved from the realm: all of them for a
    /// memory the script made, none for the memory of an instance, which the
    /// instance reserved and which the object keeps alive.
    reserved: usize,
    /// The exposed mode and its invalidation key. Only ordinary memory
    /// advances the key on a successful zero-page growth.
    buffer_generation: Cell<Option<(bool, u64)>>,
}

pub(super) struct ModuleData {
    plan: Plan,
    bytes: Vec<u8>,
    reserved: usize,
    /// What the engine provides of the imports.
    options: builtins::CompileOptions,
}

/// What a module is rebuilt from in another agent.
#[derive(Clone)]
pub(super) struct ModuleClone {
    bytes: std::sync::Arc<[u8]>,
    options: builtins::CompileOptions,
}

pub(super) struct InstanceData {
    tags: Vec<Rc<TagData>>,
    global: usize,
    instance: RefCell<wasm_exec::Instance>,
    reserved: usize,
    /// Which instance of the process this is, for the tier report.
    number: u64,
    /// The names its stack trace lines show.
    names: Rc<names::Names>,
}

impl Drop for InstanceData {
    fn drop(&mut self) {
        #[cfg(test)]
        tests::LIVE_INSTANCES.with(|live| live.set(live.get() - 1));
        if let Ok(instance) = self.instance.try_borrow() {
            #[cfg(test)]
            tier_tests::record(&instance);
            crate::wasm::tier::record(self.number, &instance);
        }
    }
}

impl FunctionData {
    /// This function as a host function of another instance: it runs here, on
    /// the fuel its caller has left, and a trap of it is the caller's trap.
    /// It holds its instance, so the code lives as long as the import does.
    fn origin(&self) -> wasm_exec::Origin {
        (Rc::as_ptr(&self.instance) as usize, self.index)
    }

    fn host_function(&self) -> HostFunction {
        // The importing cell keeps this function and its instance alive.
        // Dispatch by index in the VM so the callee can itself suspend.
        HostFunction::suspending(&self.params, &self.results, self.index)
            .with_origin(self.origin())
            .typed(&self.signature)
    }
}

pub(crate) struct FunctionData {
    signature: wasm_exec::Signature,
    wrapper: bool,
    instance: Rc<InstanceData>,
    /// The function's place in the instance's function index space, which its
    /// `name` shows and a call goes by: exported or not, a function is the
    /// same object each time it is asked for.
    index: u32,
    params: Vec<ValueType>,
    results: Vec<ValueType>,
}

const EDGE_EXPORTS: usize = 0;
const EDGE_MEMORY: usize = 1;
const EDGE_FUNCTIONS: usize = 2;
const EDGE_TAGS: usize = 3;
const EDGE_GLOBALS: usize = 4;
const EDGE_TABLES: usize = 5;

#[derive(Default)]
pub(super) struct WasmStore {
    slots: RefCell<HashMap<Value, Slot>>,
    // Conservative after collection. Ordinary stores can skip checking for
    // inherited Wasm structs and arrays until the first one is created.
    may_have_gc_objects: Cell<bool>,
    // Weak by identity. Execution traps, stack overflow and out of memory
    // errors bypass Wasm catch handlers, including after JS catches, mutates
    // and rethrows the original object.
    traps: RefCell<std::collections::HashSet<Value>>,
    /// The private keys of the hidden edges, by position: an instance holds its
    /// `exports` at [`EDGE_EXPORTS`], the memory it imports at
    /// [`EDGE_MEMORY`], the object that holds its function objects at
    /// [`EDGE_FUNCTIONS`] and the tables it imports from [`EDGE_TABLES`] on; a
    /// function holds its instance at 0; a memory holds its instance (if it is
    /// the instance's) at 0 and its current `buffer` at 1; a table holds its
    /// instance (if it is the instance's) at 0.
    edges: RefCell<Vec<SymbolId>>,
    /// The values behind the handles of `externref` table entries, and the
    /// entries of the tables of functions the script made.
    externs: ExternPool,
    /// The fuel the realm's wasm code has left, once any has run.
    fuel: Cell<Option<u64>>,
    active: Cell<usize>,
    suspended: Cell<(usize, usize)>,
    /// The promising calls whose frames are on the stack.
    promising: Cell<usize>,
    pending: RefCell<Option<WasmWork>>,
    /// The start functions of imported modules whose exports are still being
    /// initialized, by the instance.
    module_starts: RefCell<Vec<(Value, WasmWork)>>,
    /// What the construction being run has read, and what it has to wait for.
    fields: RefCell<construct::Fields>,
    wanted: RefCell<Option<construct::Want>>,
    /// The request of `compile` or `instantiate` that the call being made
    /// leaves for the event loop, which takes it when the call returns.
    deferred: RefCell<Option<Box<DeferredWasm>>>,
    /// The requests that have been made and have yet to run.
    deferred_count: Cell<usize>,
}

impl Drop for WasmStore {
    /// The functions of other instances that instances hold hold those
    /// instances in turn, which may hold the first: let go of them when the
    /// realm goes, as when a collection finds the instances dead.
    fn drop(&mut self) {
        for slot in self.slots.get_mut().values() {
            if let Slot::Instance(instance) = slot
                && let Ok(running) = instance.instance.try_borrow()
            {
                running.release_functions();
            }
        }
    }
}

impl WasmStore {
    fn get(&self, id: Value) -> Option<Slot> {
        self.slots.borrow().get(&id).cloned()
    }

    /// Has no WebAssembly handler catch the error object `id`.
    pub(super) fn bypass_handlers(&self, id: Value) {
        self.traps.borrow_mut().insert(id);
    }

    pub(super) fn may_have_gc_objects(&self) -> bool {
        self.may_have_gc_objects.get()
    }

    /// Whether the cell `id` is a struct or array.
    pub(super) fn is_gc_object(&self, id: Value) -> bool {
        matches!(self.slots.borrow().get(&id), Some(Slot::Gc(_)))
    }

    fn is_empty(&self) -> bool {
        self.slots.borrow().is_empty()
    }

    pub(super) fn contains(&self, id: Value) -> bool {
        let slots = self.slots.borrow();
        !slots.is_empty() && slots.contains_key(&id)
    }

    fn insert(&self, id: Value, slot: Slot) {
        if matches!(slot, Slot::Gc(_)) {
            self.may_have_gc_objects.set(true);
        }
        self.slots.borrow_mut().insert(id, slot);
    }

    /// Drops the slots of dead cells and gives their reservations back.
    pub(super) fn retain_live(&self, realm: &Realm) {
        let mut freed = 0usize;
        let vm = realm.space.vm();
        self.traps
            .borrow_mut()
            .retain(|id| vm.is_live(*id).unwrap_or(true));
        self.slots.borrow_mut().retain(|id, slot| {
            let live = vm.is_live(*id).unwrap_or(true);
            if !live {
                match slot {
                    Slot::Module(module) => freed += module.reserved,
                    Slot::Instance(instance) => {
                        freed += instance.reserved;
                        // The functions of other instances its tables held
                        // hold those instances, which may hold this one.
                        if let Ok(running) = instance.instance.try_borrow() {
                            running.release_functions();
                        }
                    }
                    Slot::Memory(memory) => freed += memory.reserved,
                    Slot::Table(table) => freed += table.reserved,
                    Slot::Gc(object) => freed += gc::reserved(object),
                    Slot::Tag(_)
                    | Slot::Exception(_)
                    | Slot::Namespace
                    | Slot::Exports
                    | Slot::Function(_)
                    | Slot::Global(_)
                    | Slot::Suspending => {}
                }
            }
            live
        });
        realm.unreserve(freed);
        // Handles whose tables died are free again.
        realm.extern_sweep();
    }

    fn fuel(&self) -> u64 {
        #[cfg(test)]
        if let Some(fuel) = tier_tests::FUEL_LIMIT.get() {
            return self.fuel.get().unwrap_or(fuel);
        }
        self.fuel.get().unwrap_or(FUEL)
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The text of a message and the call it came from, as the engine's default
/// source appender writes them.
fn with_source(message: &str, site: Site<'_>) -> String {
    // A call that no script expression made, such as the work of a promise,
    // has no source to quote.
    if site.text.is_empty() {
        return message.to_owned();
    }
    format!(
        "{message} (evaluating '{}')",
        String::from_utf16_lossy(site.text)
    )
}

impl Realm {
    fn wasm_edge_key(&self, index: usize) -> PropertyKey {
        let mut edges = self.wasm.edges.borrow_mut();
        while edges.len() <= index {
            edges.push(self.space.new_symbol());
        }
        PropertyKey::Symbol(edges[index])
    }

    /// A rooted cell with `slot`, and `proto` as its prototype.
    fn new_wasm_cell(
        self: &Rc<Self>,
        slot: Option<Slot>,
        proto: Option<Value>,
    ) -> Result<ObjectRef, Error> {
        self.collect()?;
        let id = self.space.new_object(proto).map_err(|_| Error::Heap)?;
        if let Some(slot) = slot {
            self.wasm.insert(id, slot);
        }
        self.root(id)
    }

    /// Makes `from` keep `to` alive, in the edge at `index`. Holding again
    /// replaces what was held.
    fn hold_at(&self, from: &ObjectRef, to: &ObjectRef, index: usize) -> Result<(), Error> {
        let hidden = Descriptor::data(Some(to.0.id), Some(false), Some(false), Some(true));
        self.space
            .define_own_property(from.0.id, &self.wasm_edge_key(index), &hidden)
            .map_err(|_| Error::Heap)?;
        Ok(())
    }

    fn hold(&self, from: &ObjectRef, to: &ObjectRef) -> Result<(), Error> {
        self.hold_at(from, to, 0)
    }

    /// What `from` holds in the edge at `index`, if it holds anything.
    fn held_at(self: &Rc<Self>, from: Value, index: usize) -> Result<Option<R>, Error> {
        let property = self
            .space
            .get_own_property(from, &self.wasm_edge_key(index))
            .map_err(|_| Error::Heap)?;
        match property.as_ref().and_then(|p| p.value()) {
            Some(id) => self.load(*id).map(Some),
            None => Ok(None),
        }
    }

    fn held(self: &Rc<Self>, from: Value) -> Result<R, Error> {
        self.held_at(from, 0)?.ok_or(Error::Heap)
    }

    /// Whether `cell` is an exported function of an instance, which is
    /// callable, as the serializers of values must know.
    pub(super) fn is_wasm_function_cell(&self, cell: Value) -> bool {
        !self.wasm.is_empty() && matches!(self.wasm.get(cell), Some(Slot::Function(_)))
    }

    /// The hidden object that keeps the function objects of an instance, a
    /// property for each index of the function index space, made when first
    /// needed. A function object that a script holds is found here again, so
    /// a function is one object however it is reached: by its export or from
    /// a table.
    fn wasm_function_holder(
        self: &Rc<Self>,
        instance_cell: &ObjectRef,
    ) -> Result<ObjectRef, Error> {
        if let Some(R::Object(holder)) = self.held_at(instance_cell.0.id, EDGE_FUNCTIONS)? {
            return Ok(holder);
        }
        let holder = self.new_wasm_cell(None, None)?;
        self.hold_at(instance_cell, &holder, EDGE_FUNCTIONS)?;
        Ok(holder)
    }

    /// Records `cell` as the object of function `index` of an instance.
    fn wasm_register_function(
        self: &Rc<Self>,
        instance_cell: &ObjectRef,
        index: u32,
        cell: &ObjectRef,
    ) -> Result<(), Error> {
        let holder = self.wasm_function_holder(instance_cell)?;
        let property = Descriptor::data(Some(cell.0.id), Some(false), Some(false), Some(true));
        self.space
            .define_own_property(holder.0.id, &index.to_string().into(), &property)
            .map_err(|_| Error::Heap)?;
        Ok(())
    }

    /// The object of function `index` of an instance, exported or not: the
    /// one made before if it is still held, else a new one.
    fn wasm_function_cell(
        self: &Rc<Self>,
        data: &Rc<InstanceData>,
        instance_cell: &ObjectRef,
        index: u32,
    ) -> Result<ObjectRef, Error> {
        let holder = self.wasm_function_holder(instance_cell)?;
        let known = self
            .space
            .get_own_property(holder.0.id, &index.to_string().into())
            .map_err(|_| Error::Heap)?;
        if let Some(id) = known.as_ref().and_then(|property| property.value())
            && let R::Object(cell) = self.load(*id)?
        {
            return Ok(cell);
        }
        let cell = self.new_wasm_function(data, instance_cell, index)?;
        self.wasm_register_function(instance_cell, index, &cell)?;
        Ok(cell)
    }

    /// A new function object for function `index` of an instance: a function
    /// of the realm (`Function.prototype` is its prototype) with the own
    /// `length` and `name` the engine gives it, in that order, read-only and
    /// configurable like any function's, and no `prototype`, so it is not a
    /// constructor. The name is the index, as a string.
    fn new_wasm_function(
        self: &Rc<Self>,
        data: &Rc<InstanceData>,
        instance_cell: &ObjectRef,
        index: u32,
    ) -> Result<ObjectRef, Error> {
        self.wasm_function_object(data, instance_cell, index, None)
    }

    fn wasm_function_object(
        self: &Rc<Self>,
        data: &Rc<InstanceData>,
        instance_cell: &ObjectRef,
        index: u32,
        target: Option<&ObjectRef>,
    ) -> Result<ObjectRef, Error> {
        let (params, results, signature) = {
            let guard = data.instance.try_borrow().map_err(|_| Error::Heap)?;
            let ty = guard.function_type_at(index).ok_or(Error::Heap)?;
            (
                ty.params.clone(),
                ty.results.clone(),
                guard.contract(index).ok_or(Error::Heap)?,
            )
        };
        let length = params.len() as f64;
        let function = Rc::new(FunctionData {
            signature,
            wrapper: target.is_some(),
            instance: Rc::clone(data),
            index,
            params,
            results,
        });
        let proto = self.prototypes()?.function_prototype;
        let cell = self.new_wasm_cell(Some(Slot::Function(function)), Some(proto))?;
        self.hold(&cell, instance_cell)?;
        // The name is a new string cell: nothing may collect between making
        // it and defining it.
        let name = if let Some(target) = target {
            self.hold_at(&cell, target, 1)?;
            String::new()
        } else {
            index.to_string()
        };
        let name = self.store(R::text(&name))?;
        for (key, value) in [("length", Value::number(length)), ("name", name)] {
            self.space
                .define_own_property(
                    cell.0.id,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
                )
                .map_err(|_| Error::Heap)?;
        }
        Ok(cell)
    }
}

/// What the members of `WebAssembly.Memory.prototype` throw for a receiver
/// that is no memory, in the engine's words.
const NOT_A_MEMORY: &str =
    "WebAssembly.Memory.prototype.buffer getter called with non WebAssembly.Memory |this| value";

/// What the members of `WebAssembly.Global.prototype` and the getter of
/// `WebAssembly.Instance.prototype` throw for a receiver that is no such
/// object, in the engine's words.
const NOT_A_GLOBAL: &str = "expected |this| value to be an instance of WebAssembly.Global";
const NOT_AN_INSTANCE: &str = "expected |this| value to be an instance of WebAssembly.Instance";

/// The members of `Object.prototype` that converting an object to a primitive
/// looks for.
fn is_conversion_name(name: &str) -> bool {
    matches!(name, "toString" | "toLocaleString" | "valueOf")
}

fn unsupported_read() -> Error {
    Error::Unsupported {
        offset: 0,
        opcode: "op_get_by_val",
    }
}

impl ObjectRef {
    fn wasm_slot(&self) -> Option<Slot> {
        let store = &self.0.realm.wasm;
        if store.is_empty() {
            None
        } else {
            store.get(self.0.id)
        }
    }

    /// Whether this is a `WebAssembly.Module`, `WebAssembly.Instance`, a
    /// `WebAssembly.Memory` or an exported function.
    pub(crate) fn is_wasm(&self) -> bool {
        self.wasm_slot().is_some()
    }

    /// Whether this is a module, instance, memory, table or global.
    pub(crate) fn is_wasm_cell(&self) -> bool {
        matches!(
            self.wasm_slot(),
            Some(
                Slot::Tag(_)
                    | Slot::Exception(_)
                    | Slot::Module(_)
                    | Slot::Instance(_)
                    | Slot::Memory(_)
                    | Slot::Table(_)
                    | Slot::Global(_)
            )
        )
    }

    /// Whether this is an exported function of an instance.
    pub(crate) fn is_wasm_function(&self) -> bool {
        matches!(self.wasm_slot(), Some(Slot::Function(_)))
    }

    /// Whether this is a `WebAssembly.Memory`.
    pub(crate) fn is_wasm_memory(&self) -> bool {
        matches!(self.wasm_slot(), Some(Slot::Memory(_)))
    }

    /// Whether `name` is one of the members of `Object.prototype` that this
    /// engine has no function value for. `constructor` is a plain property
    /// of the prototypes of the constructors, where the global has them.
    fn wasm_shared_name(&self, name: &str) -> bool {
        // Object query and legacy accessor methods now live on the real
        // prototype. Follow the chain for reads, shadowing, and deletion.
        SHARED_NAMES.contains(&name)
            && ObjectPrototypeMethod::from_name(name).is_none()
            && !(name == "constructor"
                && self
                    .0
                    .realm
                    .prototypes()
                    .is_ok_and(|roots| roots.wasm.is_some()))
    }

    /// Whether the script (or the engine) gave the object a property of its
    /// own named `key`, as opposed to the ones it answers itself.
    fn wasm_is_own(&self, key: &PropertyKey) -> Result<bool, Error> {
        self.0
            .realm
            .space
            .get_own_property(self.0.id, key)
            .map(|property| property.is_some())
            .map_err(|_| Error::Heap)
    }

    /// A read the object answers itself. A memory, a table or a global
    /// refuses the members of `Object.prototype` that have no function value
    /// here, unless the script defined a property of that name. The members
    /// of the prototypes of the cells are properties of those prototypes.
    pub(super) fn wasm_get(&self, key: &[u16]) -> Result<Option<R>, Error> {
        let Some(slot) = self.wasm_slot() else {
            return Ok(None);
        };
        let name = String::from_utf16(key).ok();
        if let Slot::Memory(_) | Slot::Table(_) | Slot::Global(_) = &slot {
            // The members of the prototype are properties of it. What
            // remains is the members of `Object.prototype` without a
            // function value here.
            let Some(name) = name.as_deref() else {
                return Ok(None);
            };
            // `__proto__` is an accessor of `Object.prototype`.
            if !self.wasm_shared_name(name)
                || is_conversion_name(name)
                || name == "__proto__"
                || self.wasm_is_own(&PropertyKey::string(key))?
            {
                return Ok(None);
            }
            return Err(unsupported_read());
        }
        Ok(None)
    }

    /// A mode switch creates a fresh wrapper. Old shared wrappers keep
    /// aliasing the memory even after the cache points to another wrapper;
    /// a memory that is not shared has one live wrapper, and the old one is
    /// detached.
    fn wasm_memory_buffer(&self, memory: &MemoryData, requested: Option<bool>) -> Result<R, Error> {
        let realm = &self.0.realm;
        let handle = &memory.memory;
        let shared = handle.is_shared();
        let growable = requested.unwrap_or_else(|| {
            memory
                .buffer_generation
                .get()
                .is_some_and(|(growable, _)| growable)
        });
        let key = if growable {
            0
        } else if shared {
            u64::from(handle.pages())
        } else {
            handle.generation()
        };
        if memory.buffer_generation.get() == Some((growable, key))
            && let Some(buffer) = realm.held_at(self.0.id, 1)?
        {
            return Ok(buffer);
        }
        if !shared
            && let Some(old) = realm.held_at(self.0.id, 1)?
            && let Some(TypedSlot::Buffer { buffer, .. }) = old.object()?.typed_slot()
        {
            buffer.detach();
        }
        let max = if growable {
            Some(handle.maximum().ok_or(Error::Heap)? as usize * 65536)
        } else {
            None
        };
        let buffer = realm.new_buffer_object(ArrayBuffer::memory_view(handle, max), 0)?;
        if shared || growable {
            // A live view can be the only reference to an old wrapper, and a
            // resizable one can still grow the memory. The traced edge keeps
            // the original allocation charged exactly once.
            realm.hold(&buffer, self)?;
        }
        if shared {
            realm
                .space
                .freeze(buffer.identity())
                .map_err(|_| Error::Heap)?;
        }
        realm.hold_at(self, &buffer, 1)?;
        memory.buffer_generation.set(Some((growable, key)));
        Ok(R::Object(buffer))
    }

    /// `[[HasProperty]]` for the names a cell answers itself.
    pub(super) fn wasm_has(&self, key: &PropertyKey) -> Option<bool> {
        let slot = self.wasm_slot()?;
        let name = String::from_utf16(key.as_string()?).ok()?;
        let name = name.as_str();
        match slot {
            // A conversion of the object finds `toString` and `valueOf` where
            // every object does, in `Object.prototype` or the prototype of the
            // cells, and not on the object.
            Slot::Memory(_) | Slot::Table(_) | Slot::Global(_) => {
                (self.wasm_shared_name(name) && !is_conversion_name(name)).then_some(true)
            }
            _ => None,
        }
    }

    /// How the object converts to a string.
    pub(super) fn wasm_display(&self) -> Option<String> {
        Some(match self.wasm_slot()? {
            Slot::Tag(_) => "[object WebAssembly.Tag]".to_owned(),
            Slot::Exception(_) => "[object WebAssembly.Exception]".to_owned(),
            Slot::Module(_) => "[object WebAssembly.Module]".to_owned(),
            Slot::Instance(_) => "[object WebAssembly.Instance]".to_owned(),
            Slot::Memory(_) => "[object WebAssembly.Memory]".to_owned(),
            Slot::Global(_) => "[object WebAssembly.Global]".to_owned(),
            Slot::Table(_) => "[object WebAssembly.Table]".to_owned(),
            // An object without a prototype has no string conversion.
            Slot::Namespace | Slot::Exports | Slot::Gc(_) | Slot::Suspending => return None,
            Slot::Function(function) if function.wrapper => {
                "function () {\n    [native code]\n}".to_string()
            }
            Slot::Function(function) => {
                format!("function {}() {{\n    [native code]\n}}", function.index)
            }
        })
    }

    fn wasm_function(&self) -> Option<Rc<FunctionData>> {
        match self.wasm_slot()? {
            Slot::Function(function) => Some(function),
            _ => None,
        }
    }

    fn wasm_global_data(&self) -> Option<Rc<GlobalData>> {
        match self.wasm_slot()? {
            Slot::Global(global) => Some(global),
            _ => None,
        }
    }

    /// Whether this is a `WebAssembly.Global`.
    pub(crate) fn is_wasm_global(&self) -> bool {
        matches!(self.wasm_slot(), Some(Slot::Global(_)))
    }

    /// `ToPrimitive` of a `WebAssembly.Global`: the value its `valueOf`
    /// returns, which the default and the number hint both reach before
    /// `toString`. `None` for any other object. A global whose `valueOf`,
    /// `toString` or `@@toPrimitive` the script replaced, on the object or
    /// along its prototype chain, is refused, since the call cannot be made
    /// here.
    pub(crate) fn wasm_primitive(&self) -> Result<Option<R>, Error> {
        let Some(value) = self.wasm_value_of()? else {
            return Ok(None);
        };
        // `valueOf` returns the value, and an object is no primitive:
        // conversion goes on to `toString`.
        if matches!(value, R::Object(_)) {
            return Ok(Some(R::text("[object WebAssembly.Global]")));
        }
        Ok(Some(value))
    }

    /// What `valueOf` of a `WebAssembly.Global` returns: the value itself,
    /// an object if an `externref` holds one. `None` for any other object.
    pub(crate) fn wasm_value_of(&self) -> Result<Option<R>, Error> {
        let Some(global) = self.wasm_global_data() else {
            return Ok(None);
        };
        self.wasm_global_untouched(true)?;
        self.0.realm.global_js(self, &global).map(Some)
    }

    /// The string form of a `WebAssembly.Global`, with the same refusal.
    pub(crate) fn wasm_global_text(&self) -> Result<Option<R>, Error> {
        if !self.is_wasm_global() {
            return Ok(None);
        }
        self.wasm_global_untouched(false)?;
        Ok(Some(R::text("[object WebAssembly.Global]")))
    }

    /// Refuses a conversion that would run a method the script put in the
    /// place of the engine's, or give the text another tag. See
    /// [`ObjectRef::wasm_global_intact`].
    fn wasm_global_untouched(&self, value_of: bool) -> Result<(), Error> {
        if self.wasm_global_intact(value_of)? {
            return Ok(());
        }
        Err(Error::Unsupported {
            offset: 0,
            opcode: "to_primitive",
        })
    }

    /// Whether the conversion methods of this global are the engine's, so
    /// that a conversion needs no call of script code: `valueOf` (when the
    /// conversion reads it) must still be the engine's function wherever the
    /// chain finds it, with no custom conversion hooks and the original tag.
    pub(crate) fn wasm_global_intact(&self, value_of: bool) -> Result<bool, Error> {
        /// What the chain must find for a key.
        #[derive(Clone, Copy)]
        enum Want {
            Nothing,
            ValueOf,
            Tag,
        }
        let realm = &self.0.realm;
        let space = &realm.space;
        let key_of = |kind: WellKnown| realm.well_known_key(kind).map_err(|_| Error::Heap);
        let own = self.own_keys()?;
        if own.iter().any(|key| key.as_string().is_none()) {
            return Ok(false);
        }
        if self.has_custom_to_string()? {
            return Ok(false);
        }
        let mut keys = vec![
            (key_of(WellKnown::ToPrimitive)?, Want::Nothing),
            (key_of(WellKnown::ToStringTag)?, Want::Tag),
        ];
        if value_of {
            keys.push((PropertyKey::from("valueOf"), Want::ValueOf));
        }
        for (key, want) in keys {
            let mut cursor = Some(self.0.id);
            let mut found = None;
            while let Some(step) = cursor {
                match space
                    .get_own_property(step, &key)
                    .map_err(|_| Error::Heap)?
                {
                    Some(property) => {
                        found = Some(property);
                        break;
                    }
                    None => cursor = space.get_prototype_of(step).map_err(|_| Error::Heap)?,
                }
            }
            let intact = match (found, want) {
                (None, Want::Nothing) => true,
                (Some(Property::Data { value, .. }), Want::ValueOf) => {
                    realm.is_wasm_host(value, WasmFunction::GlobalValueOf)
                }
                (Some(Property::Data { value, .. }), Want::Tag) => {
                    let tag = realm.load(value)?;
                    tag.is_string_like()
                        && tag
                            .try_string_units(64)?
                            .iter()
                            .copied()
                            .eq("WebAssembly.Global".encode_utf16())
                }
                _ => false,
            };
            if !intact {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn wasm_memory_data(&self) -> Option<Rc<MemoryData>> {
        match self.wasm_slot()? {
            Slot::Memory(memory) => Some(memory),
            _ => None,
        }
    }
}

/// An import that is a function exported by a WebAssembly instance.
struct ImportedFunction {
    /// The import's place in the module's imports.
    position: usize,
    /// Its place in the importing instance's function index space.
    index: u32,
    module: String,
    name: String,
    /// The function object: the importing instance keeps it, and finds it
    /// again where it exports or tabulates the import, so the function is the
    /// same object on both sides.
    cell: ObjectRef,
}

/// What the call of an import is told, one import at a time.
#[derive(Default)]
struct Offered {
    /// Ordinary callable targets, kept on hidden edges of their wrappers.
    scripts: Vec<(u32, ObjectRef)>,
    tags: Vec<ObjectRef>,
    /// The exported WebAssembly functions the import object gave the module's
    /// function imports, which run in their own instances.
    functions: Vec<ImportedFunction>,
    /// The `WebAssembly.Memory` the import object gave the module's memory
    /// import: the instance keeps it alive and exports it under its own
    /// identity.
    memories: Vec<ObjectRef>,
    /// The `WebAssembly.Global` objects the import object gave the module's
    /// global imports, with the index of each in the global index space. An
    /// immutable one the instance exports again is the same object, and so is
    /// a mutable one, which the instance shares.
    globals: Vec<(u32, ObjectRef)>,
    /// The exported functions that immutable `funcref` global imports hold,
    /// each with its object: the instance gives them indices of its own, and
    /// hands out the same objects for them.
    held_functions: Vec<(Rc<FunctionData>, ObjectRef)>,
    /// The `WebAssembly.Table` objects the import object gave the module's
    /// table imports: the instance keeps them alive and exports them again
    /// under their own identity.
    tables: Vec<ObjectRef>,
}

#[derive(Default)]
struct Bindings {
    imports: Imports,
    offered: Offered,
    global_index: u32,
    function_index: u32,
}

/// An instance whose imports are linked and whose segments and start
/// function are still to come.
struct Linking {
    prepared: Prepared,
    offered: Offered,
    /// What the instance reserves, which it keeps once it is made.
    reserved: usize,
}

impl Runtime<'_> {
    fn wasm_error(&self, name: &'static str, message: &str, site: Site<'_>) -> Error {
        self.throw(name, &with_source(message, site), site)
    }

    /// The error of a call that cannot be run here.
    fn wasm_refuse(&self, site: Site<'_>) -> Error {
        self.unsupported(site)
    }

    /// The bytes of a `BufferSource`, copied, or the engine's `TypeError`: a
    /// value that is no buffer or view, a buffer that was detached, and a view
    /// of one that was detached or shrank below it all throw before anything
    /// else of the call is read.
    fn wasm_source(&self, value: &R, site: Site<'_>) -> Result<Vec<u8>, Error> {
        let not_a_buffer = || self.wasm_error("TypeError", NOT_A_BUFFER, site);
        let out_of_bounds = || self.throw_type_error(OUT_OF_BOUNDS_VIEW, site);
        let R::Object(object) = value else {
            return Err(not_a_buffer());
        };
        let (buffer, offset, length) = match object.typed_slot() {
            Some(TypedSlot::Buffer { buffer, .. }) => {
                if buffer.is_detached() {
                    return Err(out_of_bounds());
                }
                let length = buffer.byte_length();
                (buffer, 0, length)
            }
            Some(TypedSlot::View(view)) => {
                if view.is_detached() || view.is_out_of_bounds() {
                    return Err(out_of_bounds());
                }
                (view.buffer(), view.byte_offset(), view.byte_length())
            }
            Some(TypedSlot::DataView(view)) => match (view.byte_offset(), view.byte_length()) {
                (Ok(offset), Ok(length)) => (view.buffer(), offset, length),
                _ => return Err(out_of_bounds()),
            },
            Some(TypedSlot::Sort { .. }) | None => return Err(not_a_buffer()),
        };
        let bytes = buffers::TypedArray::new(&buffer, ElementType::Uint8, offset, Some(length))
            .map_err(|_| self.wasm_refuse(site))?;
        let mut copy = Vec::new();
        copy.try_reserve_exact(length)
            .map_err(|_| self.throw_range_error("Out of memory", site))?;
        for index in 0..length {
            match bytes.get(index as u64) {
                Some(buffers::Value::Number(byte)) => copy.push(byte as u8),
                _ => return Err(self.wasm_refuse(site)),
            }
        }
        Ok(copy)
    }

    /// The optional second argument of `validate` and `Module`: `undefined` or
    /// an object that names none of the options this engine cannot run.
    fn wasm_options(
        &self,
        args: &[R],
        what: &str,
        site: Site<'_>,
    ) -> Result<builtins::CompileOptions, Error> {
        self.wasm_options_at(args, 1, "second", what, site)
    }

    /// The options at position `index`, which the engine's message calls
    /// `ordinal`: checked, then read.
    fn wasm_options_at(
        &self,
        args: &[R],
        index: usize,
        ordinal: &str,
        what: &str,
        site: Site<'_>,
    ) -> Result<builtins::CompileOptions, Error> {
        let options = self.wasm_options_object(args, index, ordinal, what, site)?;
        self.wasm_options_read(options.as_ref(), site)
    }

    /// The options at position `index` as an object, or `None` for
    /// `undefined`, and the engine's `TypeError` for anything else. The call
    /// makes this check where the engine does, whether or not it goes on to
    /// read the options.
    fn wasm_options_object(
        &self,
        args: &[R],
        index: usize,
        ordinal: &str,
        what: &str,
        site: Site<'_>,
    ) -> Result<Option<ObjectRef>, Error> {
        match args.get(index) {
            None => Ok(None),
            Some(options) if options.as_scalar().is_some_and(Word::is_undefined) => Ok(None),
            Some(R::Object(object)) => Ok(Some(object.clone())),
            Some(_) => Err(self.wasm_error(
                "TypeError",
                &format!("{ordinal} argument to WebAssembly.{what} must be undefined or an Object"),
                site,
            )),
        }
    }

    /// Validates `bytes`: `Ok(None)` if the module is valid, the engine's
    /// message if not, and `Unsupported` if the executor cannot say.
    fn wasm_check(&self, bytes: &[u8], site: Site<'_>) -> Result<Option<String>, Error> {
        match wasm_validate::validate(bytes) {
            Ok(()) => Ok(None),
            Err(ValidateError::Module(error))
                if error.kind == wasm_module::ErrorKind::Unsupported =>
            {
                Err(self.wasm_refuse(site))
            }
            Err(ValidateError::Function(error))
                if error.kind == wasm_validate::ErrorKind::Unsupported =>
            {
                Err(self.wasm_refuse(site))
            }
            Err(error) => Ok(Some(error.to_string())),
        }
    }

    /// `WebAssembly.validate(bytes, options)`.
    pub(crate) fn wasm_validate(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if construct {
            return Err(self.wasm_error("TypeError", "function is not a constructor", site));
        }
        let options = matches!(args.get(1), Some(R::Object(_)));
        let first = args.first().unwrap_or(&UNDEFINED);
        let bytes = self.wasm_kept_source(first, options, site)?;
        let options = self.wasm_options_object(args, 1, "second", "validate", site)?;
        // The options are only read for bytes that are a module.
        let mut valid = self.wasm_check(&bytes, site)?.is_none();
        if valid {
            let options = self.wasm_options_read(options.as_ref(), site)?;
            let parsed = wasm_module::parse(&bytes).map_err(|_| Error::Heap)?;
            valid = options.check(&parsed).is_none();
        }
        Ok(Word::from_bool(valid).into())
    }

    fn requires_new_wasm(&self, name: &str, construct: bool, site: Site<'_>) -> Result<(), Error> {
        if construct {
            return Ok(());
        }
        Err(self.throw_type_error(
            &format!("calling {name} constructor without new is invalid"),
            site,
        ))
    }

    /// `new WebAssembly.Module(bytes, options)`.
    pub(crate) fn construct_wasm_module(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.requires_new_wasm("WebAssembly.Module", construct, site)?;
        let options = matches!(args.get(1), Some(R::Object(_)));
        let first = args.first().unwrap_or(&UNDEFINED);
        let bytes = self.wasm_kept_source(first, options, site)?;
        let options = self.wasm_options(args, "Module", site)?;
        Ok(R::Object(self.wasm_compile_module(bytes, options, site)?))
    }

    /// The cell of a module of valid `bytes`, which it reserves.
    fn wasm_new_module(
        &self,
        bytes: Vec<u8>,
        options: builtins::CompileOptions,
        site: Site<'_>,
    ) -> Result<ObjectRef, Error> {
        if bytes.len() > MAX_MODULE_BYTES {
            return Err(self.wasm_out_of_memory(site));
        }
        let realm = self.realm();
        if !realm.reserve(bytes.len())? {
            return Err(self.wasm_out_of_memory(site));
        }
        let reserved = bytes.len();
        let plan = Plan::new(&bytes, &options).inspect_err(|_| realm.unreserve(reserved))?;
        let slot = Slot::Module(Rc::new(ModuleData {
            plan,
            bytes,
            reserved,
            options,
        }));
        let roots = realm.prototypes()?;
        realm
            .new_wasm_cell(Some(slot), Some(roots.wasm_prototype(CellKind::Module)))
            .inspect_err(|_| realm.unreserve(reserved))
    }

    /// Takes `units` from the realm's wasm fuel for work that is not wasm code,
    /// and ends the script like running out of it there does.
    fn wasm_charge(&self, units: u64, site: Site<'_>) -> Result<(), Error> {
        let store = &self.realm().wasm;
        let left = store.fuel();
        if units > left {
            store.fuel.set(Some(0));
            return Err(Error::BudgetExceeded(site.offset));
        }
        store.fuel.set(Some(left - units));
        Ok(())
    }

    /// The module of `WebAssembly.Module.<what>(module)`'s argument, or the
    /// engine's `TypeError`. Reading it is charged by size, since each call
    /// parses it again.
    fn wasm_reflect(
        &self,
        argument: Option<&R>,
        what: &str,
        site: Site<'_>,
    ) -> Result<Rc<ModuleData>, Error> {
        let found = self.wasm_module_argument(argument, what, site)?;
        self.wasm_charge(1024 + found.bytes.len() as u64 / 8, site)?;
        Ok(found)
    }

    /// The module that is the argument of `WebAssembly.Module.<what>`, or the
    /// engine's `TypeError`.
    fn wasm_module_argument(
        &self,
        argument: Option<&R>,
        what: &str,
        site: Site<'_>,
    ) -> Result<Rc<ModuleData>, Error> {
        let found = match argument {
            Some(R::Object(object)) => match object.wasm_slot() {
                Some(Slot::Module(found)) => Some(found),
                _ => None,
            },
            _ => None,
        };
        let Some(found) = found else {
            return Err(self.throw_type_error(
                &format!("WebAssembly.Module.{what} called with non WebAssembly.Module argument"),
                site,
            ));
        };
        Ok(found)
    }

    /// What `value` sends to another agent, if it is a module.
    pub(super) fn wasm_module_clone(&self, value: &R) -> Option<ModuleClone> {
        let R::Object(object) = value else {
            return None;
        };
        match object.wasm_slot() {
            Some(Slot::Module(module)) => Some(ModuleClone {
                bytes: module.bytes.as_slice().into(),
                options: module.options.clone(),
            }),
            _ => None,
        }
    }

    /// What `value` sends to another agent, if it is a shared memory: the
    /// handle on its bytes, and what the receiver reserves for them (all they
    /// can grow to, as the memory's own realm did).
    pub(super) fn wasm_memory_clone(&self, value: &R) -> Option<(wasm_exec::SharedMemory, usize)> {
        let R::Object(object) = value else {
            return None;
        };
        let Some(Slot::Memory(data)) = object.wasm_slot() else {
            return None;
        };
        let handle = data.memory.shared_handle()?;
        let pages = handle
            .maximum()
            .map_or(MAX_PAGES, |pages| pages.min(MAX_PAGES));
        Some((handle, pages as usize * 65536))
    }

    /// A `WebAssembly.Memory` of this realm over the bytes another agent
    /// shared.
    pub(super) fn wasm_memory_from_shared(
        &self,
        handle: &wasm_exec::SharedMemory,
        reserved: usize,
        offset: usize,
    ) -> Result<R, Error> {
        let site = Site { offset, text: &[] };
        let realm = self.realm();
        if !realm.reserve(reserved)? {
            return Err(self.wasm_out_of_memory(site));
        }
        let slot = Slot::Memory(Rc::new(MemoryData {
            memory: wasm_exec::Memory::from_shared(handle),
            reserved,
            buffer_generation: Cell::new(None),
        }));
        let roots = realm.prototypes()?;
        let cell = realm
            .new_wasm_cell(Some(slot), Some(roots.wasm_prototype(CellKind::Memory)))
            .inspect_err(|_| realm.unreserve(reserved))?;
        Ok(R::Object(cell))
    }

    pub(super) fn wasm_module_from_clone(
        &self,
        module: ModuleClone,
        offset: usize,
    ) -> Result<R, Error> {
        let site = Site { offset, text: &[] };
        self.wasm_new_module(module.bytes.to_vec(), module.options, site)
            .map(R::Object)
    }

    /// The checks of `WebAssembly.Module.customSections` that come before the
    /// name is converted, so that the conversion (which may run script)
    /// follows them as it does in the engine. The result is the name to
    /// convert: a WebAssembly object names itself by its tag, which no
    /// script code is needed for, unless the script gave it a conversion of
    /// its own (which is refused).
    pub(crate) fn wasm_module_check(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        self.wasm_module_argument(args.first(), "customSections", site)?;
        let name = args.get(1).cloned().unwrap_or(UNDEFINED);
        match &name {
            R::Object(object) if object.wasm_display().is_some() && !object.is_wasm_function() => {
                let given = object.own_keys()?.iter().any(|key| {
                    key.as_string().is_some_and(|name| {
                        name == units("valueOf").as_slice() || name == units("toString").as_slice()
                    })
                });
                if given || object.has_to_primitive()? {
                    return Err(self.wasm_refuse(site));
                }
                Ok(R::text(&object.wasm_display().unwrap_or_default()))
            }
            _ => Ok(name),
        }
    }

    /// The parse of a module's bytes, which validated when it was made.
    fn wasm_parsed<'m>(
        &self,
        module: &'m ModuleData,
        site: Site<'_>,
    ) -> Result<wasm_module::Module<'m>, Error> {
        wasm_module::parse(&module.bytes).map_err(|_| self.wasm_refuse(site))
    }

    /// An object whose own properties are the given strings, in order.
    fn wasm_descriptor(&self, fields: &[(&str, &str)], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let object = realm.create(None)?;
        let id = object.object()?.0.id;
        for (name, text) in fields {
            self.wasm_charge(4 + text.len() as u64, site)?;
            let value = realm.store(R::text(text))?;
            if !matches!(
                realm
                    .space
                    .create_data_property(id, &PropertyKey::from(*name), value),
                Ok(true)
            ) {
                return Err(Error::Heap);
            }
        }
        Ok(object)
    }

    /// `WebAssembly.Module.imports(module)`.
    pub(crate) fn wasm_module_imports(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let module = self.wasm_reflect(args.first(), "imports", site)?;
        let parsed = self.wasm_parsed(&module, site)?;
        let mut items = Vec::with_capacity(parsed.imports.len());
        for import in &parsed.imports {
            if module
                .options
                .provides(import.module, import.name)
                .is_some()
            {
                continue;
            }
            let kind = match import.desc {
                ImportDesc::Func(_) => "function",
                ImportDesc::Table(_) => "table",
                ImportDesc::Memory(_) => "memory",
                ImportDesc::Global(_) => "global",
                ImportDesc::Tag(_) => "tag",
            };
            let item = self.wasm_descriptor(
                &[
                    ("module", import.module),
                    ("name", import.name),
                    ("kind", kind),
                ],
                site,
            )?;
            if Feature::JsTypes.enabled() {
                self.wasm_module_type(&item, &parsed, import.desc, true, site)?;
            }
            items.push(item);
        }
        self.array(items)
    }

    /// `WebAssembly.Module.exports(module)`.
    pub(crate) fn wasm_module_exports(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let module = self.wasm_reflect(args.first(), "exports", site)?;
        let parsed = self.wasm_parsed(&module, site)?;
        let mut items = Vec::with_capacity(parsed.exports.len());
        for export in &parsed.exports {
            let kind = match export.kind {
                ExternalKind::Func => "function",
                ExternalKind::Table => "table",
                ExternalKind::Memory => "memory",
                ExternalKind::Global => "global",
                ExternalKind::Tag => "tag",
            };
            let item = self.wasm_descriptor(&[("name", export.name), ("kind", kind)], site)?;
            if Feature::JsTypes.enabled() {
                let i = export.index as usize;
                let desc = match export.kind {
                    ExternalKind::Func => ImportDesc::Func(parsed.function_types[i]),
                    ExternalKind::Table => ImportDesc::Table(parsed.tables[i]),
                    ExternalKind::Memory => ImportDesc::Memory(parsed.memories[i]),
                    ExternalKind::Global => ImportDesc::Global(parsed.globals[i].ty),
                    ExternalKind::Tag => ImportDesc::Tag(parsed.tag_types[i]),
                };
                self.wasm_module_type(&item, &parsed, desc, false, site)?;
            }
            items.push(item);
        }
        self.array(items)
    }

    /// `WebAssembly.Module.customSections(module, name)`: a fresh `ArrayBuffer`
    /// with a copy of the payload of each custom section of that name.
    pub(crate) fn wasm_module_custom_sections(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        if args.len() < 2 {
            return Err(self.throw_type_error("Not enough arguments", site));
        }
        let module = self.wasm_reflect(args.first(), "customSections", site)?;
        let parsed = self.wasm_parsed(&module, site)?;
        // `ToString` of the name, where it needs no script code.
        let text = match &args[1] {
            // The tag of a WebAssembly object, as long as the script gave it
            // no conversion of its own.
            R::Object(object) if object.wasm_display().is_some() => {
                let given = object.own_keys()?.iter().any(|key| {
                    key.as_string().is_some_and(|name| {
                        name == units("valueOf").as_slice() || name == units("toString").as_slice()
                    })
                });
                if given || object.has_to_primitive()? {
                    return Err(self.wasm_refuse(site));
                }
                R::text(&object.wasm_display().unwrap_or_default())
            }
            other => other
                .intrinsic_string()?
                .ok_or_else(|| self.wasm_refuse(site))?,
        };
        let units = self.wasm_text_units(&text, crate::interpreter::HOST_STRING_LIMIT, site)?;
        // The names are UTF-8: a name with a lone surrogate is none of them.
        let wanted = String::from_utf16(&units).ok();
        let realm = self.realm();
        let mut items = Vec::new();
        for section in &parsed.custom_sections {
            if wanted.as_deref() != Some(section.name) {
                continue;
            }
            let payload = &module.bytes[section.payload.clone()];
            self.wasm_charge(16 + payload.len() as u64, site)?;
            if !realm.reserve(payload.len())? {
                return Err(self.wasm_out_of_memory(site));
            }
            let reserved = payload.len();
            let buffer = ArrayBuffer::new(reserved);
            let bytes = buffers::TypedArray::new(&buffer, ElementType::Uint8, 0, Some(reserved))
                .map_err(|_| {
                    realm.unreserve(reserved);
                    self.wasm_refuse(site)
                })?;
            bytes.write_raw_bytes(0, payload).map_err(|_| {
                realm.unreserve(reserved);
                self.wasm_refuse(site)
            })?;
            items.push(R::Object(realm.new_buffer_object(buffer, reserved)?));
        }
        self.array(items)
    }

    /// The calls of `WebAssembly.Module`'s functions are not constructors.
    fn wasm_not_constructor(&self, construct: bool, site: Site<'_>) -> Result<(), Error> {
        if construct {
            return Err(self.wasm_error("TypeError", "function is not a constructor", site));
        }
        Ok(())
    }

    /// `toNonWrappingUint32`: a page count or a delta.
    fn wasm_u32(&self, value: &R, site: Site<'_>) -> Result<u32, Error> {
        let number = typed_number(value)?;
        if number.is_finite() {
            let whole = number.trunc();
            if (0.0..=f64::from(u32::MAX)).contains(&whole) {
                return Ok(whole as u32);
            }
        }
        Err(self.throw_type_error(
            "Expect an integer argument in the range: [0, 2^32 - 1]",
            site,
        ))
    }

    /// A size or an index of a memory or table: a Number that fits `u32`,
    /// or, for 64-bit addresses, anything `ToBigInt` takes that fits `u64`.
    /// An object has been made primitive by the caller.
    fn wasm_address(&self, value: &R, wide: bool, site: Site<'_>) -> Result<u64, Error> {
        if !wide {
            return self.wasm_u32(value, site).map(u64::from);
        }
        let big = crate::interpreter::bigint::to_bigint(value).map_err(|error| match error {
            Error::BigIntSyntax(message) => self.wasm_error("SyntaxError", message, site),
            other => self.wasm_thrown(other, site),
        })?;
        big.to_u64().ok_or_else(|| {
            self.throw_type_error(
                "Expect an integer argument in the range: [0, 2^64 - 1]",
                site,
            )
        })
    }

    /// The engine's error for an allocation that fails.
    pub(super) fn wasm_out_of_memory(&self, site: Site<'_>) -> Error {
        self.throw_range_error("Out of memory", site)
    }

    /// The text of `value`, if it has at most `limit` units; a string over
    /// the bound is out of memory, an error script can catch, as it is for
    /// the engine.
    pub(super) fn wasm_text_units<'v>(
        &self,
        value: &'v R,
        limit: usize,
        site: Site<'_>,
    ) -> Result<std::borrow::Cow<'v, [u16]>, Error> {
        value.try_string_units(limit).map_err(|error| match error {
            Error::StringLimit => self.wasm_out_of_memory(site),
            other => other,
        })
    }

    /// `new WebAssembly.Memory(descriptor)`.
    pub(crate) fn construct_wasm_memory(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.requires_new_wasm("WebAssembly.Memory", construct, site)?;
        let R::Object(descriptor) = args.first().unwrap_or(&UNDEFINED) else {
            return Err(self.throw_type_error(
                "WebAssembly.Memory expects its first argument to be an object",
                site,
            ));
        };
        let field = |name: &'static str| self.wasm_field(descriptor, name);
        let is_undefined = |value: &R| value.as_scalar().is_some_and(Word::is_undefined);
        // The engine reads the fields in this order, so a getter sees it.
        let mut wide = false;
        let address = field("address")?;
        if !is_undefined(&address) {
            let address = self.wasm_textual("address text", &address)?;
            match self.wasm_table_text(&address, site)?.as_deref() {
                Some("i32") => {}
                Some("i64") if Feature::Memory64.enabled() => wide = true,
                Some("i64") => {
                    return Err(self.throw_type_error(
                        "WebAssembly.Memory 'address' of 'i64' requires Memory64 to be enabled",
                        site,
                    ));
                }
                _ => {
                    return Err(self.throw_type_error(
                        "WebAssembly.Memory 'address' must be a string of value 'i32' or 'i64'",
                        site,
                    ));
                }
            }
        }
        let initial = field("initial")?;
        let minimum = field("minimum")?;
        if !is_undefined(&initial) && !is_undefined(&minimum) {
            return Err(self.throw_type_error(
                "WebAssembly.Memory 'initial' and 'minimum' options are specified at the same time",
                site,
            ));
        }
        let size = if is_undefined(&initial) {
            minimum
        } else {
            initial
        };
        let size = self.wasm_numeric("size", &size)?;
        self.memory_initial(descriptor, &size, wide, site)
    }

    fn memory_initial(
        &self,
        descriptor: &ObjectRef,
        size: &R,
        wide: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let initial = self.wasm_address(size, wide, site)?;
        if initial > declarable_pages(wide) {
            return Err(self
                .throw_range_error("WebAssembly.Memory 'initial' page count is too large", site));
        }
        let maximum = self.wasm_field(descriptor, "maximum")?;
        let maximum = match maximum.as_scalar().is_some_and(Word::is_undefined) {
            true => maximum,
            false => self.wasm_numeric("limit", &maximum)?,
        };
        self.memory_maximum(descriptor, initial, &maximum, wide, site)
    }

    fn memory_maximum(
        &self,
        descriptor: &ObjectRef,
        initial: u64,
        maximum: &R,
        wide: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let mut declared_maximum = None;
        if !maximum.as_scalar().is_some_and(Word::is_undefined) {
            let value = self.wasm_address(maximum, wide, site)?;
            if value > declarable_pages(wide) {
                return Err(self.throw_range_error(
                    "WebAssembly.Memory 'maximum' page count is too large",
                    site,
                ));
            }
            if initial > value {
                return Err(self.throw_range_error(
                    "'maximum' page count must be greater than or equal to the 'initial' page count",
                    site,
                ));
            }
            declared_maximum = Some(value);
        }
        let shared = self.wasm_field(descriptor, "shared")?.truthy();
        if shared && declared_maximum.is_none() {
            return Err(self.throw_type_error(
                "'maximum' page count must be defined if 'shared' is true",
                site,
            ));
        }
        let reflected_maximum = declared_maximum;
        let declared_maximum =
            declared_maximum.map(|m| m.min(u64::from(WASM_MAX_DECLARABLE_PAGES)) as u32);
        if initial > u64::from(MAX_PAGES) {
            return Err(self.wasm_out_of_memory(site));
        }
        let initial = initial as u32;
        let pages = if shared {
            declared_maximum.unwrap_or(MAX_PAGES).min(MAX_PAGES)
        } else {
            initial
        };
        let reserved = pages as usize * 65536;
        let realm = self.realm();
        if !realm.reserve(reserved)? {
            return Err(self.wasm_out_of_memory(site));
        }
        let allocation = match (shared, declared_maximum) {
            (true, Some(max)) => wasm_exec::Memory::new_shared(initial, max),
            _ => wasm_exec::Memory::new(initial, declared_maximum),
        };
        let Ok(mut memory) = allocation else {
            realm.unreserve(reserved);
            return Err(self.wasm_out_of_memory(site));
        };
        memory.is_64 = wide;
        memory.reflected_maximum = reflected_maximum;
        memory.track_growth(
            &realm.typed.reserved,
            super::typed::MAX_LIVE_BYTES,
            MAX_PAGES,
        );
        let slot = Slot::Memory(Rc::new(MemoryData {
            memory,
            reserved,
            buffer_generation: Cell::new(None),
        }));
        let roots = realm.prototypes()?;
        let cell = realm
            .new_wasm_cell(Some(slot), Some(roots.wasm_prototype(CellKind::Memory)))
            .inspect_err(|_| realm.unreserve(reserved))?;
        Ok(R::Object(cell))
    }

    /// The text of the `value` field of a global's descriptor, or `None` for
    /// an object whose string form is not one of the type names.
    fn wasm_type_text(&self, value: &R) -> Result<Option<String>, Error> {
        let text = match value {
            R::Object(object) => match value.intrinsic_string()? {
                Some(text) => text,
                None if !object.has_custom_to_string()? && !object.has_custom_value_of()? => {
                    return Ok(None);
                }
                None => {
                    return Err(Error::Unsupported {
                        offset: 0,
                        opcode: "to_string",
                    });
                }
            },
            _ => value
                .intrinsic_string()?
                .unwrap_or_else(|| value.to_js_string()),
        };
        // No name of a type is as long as that: the text is none of them.
        let units = match text.try_string_units(256) {
            Err(Error::StringLimit) => return Ok(Some("?".to_owned())),
            other => other?,
        };
        Ok(Some(String::from_utf16_lossy(&units)))
    }

    /// `new WebAssembly.Global(descriptor, value)`.
    pub(crate) fn construct_wasm_global(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let result = self.construct_wasm_global_inner(args, construct, site);
        self.realm().extern_settle();
        result
    }

    fn construct_wasm_global_inner(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.requires_new_wasm("WebAssembly.Global", construct, site)?;
        let R::Object(descriptor) = args.first().unwrap_or(&UNDEFINED) else {
            return Err(self.throw_type_error(
                "WebAssembly.Global expects its first argument to be an object",
                site,
            ));
        };
        // The engine reads `mutable` first, then `value`.
        let mutable = self.wasm_field(descriptor, "mutable")?.truthy();
        let kind = self.wasm_field(descriptor, "value")?;
        let kind = self.wasm_textual("type text", &kind)?;
        let ty = match self.wasm_type_text(&kind)?.as_deref() {
            Some("i32") => ValueType::I32,
            Some("i64") => ValueType::I64,
            Some("f32") => ValueType::F32,
            Some("f64") => ValueType::F64,
            Some("anyfunc" | "funcref") => ValueType::Ref(RefType::FuncRef),
            Some("externref") => ValueType::Ref(RefType::ExternRef),
            _ => {
                return Err(self.throw_type_error(
                    "WebAssembly.Global expects its 'value' field to be the string 'i32', 'i64', 'f32', 'f64', 'anyfunc', 'funcref', or 'externref'",
                    site,
                ));
            }
        };
        let mut initial = args.get(1).unwrap_or(&UNDEFINED).clone();
        if !matches!(ty, ValueType::Ref(_)) {
            initial = self.wasm_numeric("initial value", &initial)?;
        }
        let initial = &initial;
        let missing = initial.as_scalar().is_some_and(Word::is_undefined);
        let realm = self.realm();
        let value = match ty {
            ValueType::Ref(element) => {
                // An absent value is `undefined` for an `externref`, which is
                // a value of its own, and `null` for a `funcref`.
                let given = match (element, missing) {
                    (RefType::FuncRef, true) => R::Scalar(Word::NULL),
                    _ => initial.clone(),
                };
                match realm.global_reference(None, element, &given) {
                    Ok(Some(value)) => value,
                    Ok(None) => return Err(self.throw_type_error(MISMATCH, site)),
                    // No more handles to give.
                    Err(Error::Unsupported {
                        opcode: "wasm_global",
                        ..
                    }) => return Err(self.wasm_out_of_memory(site)),
                    Err(error) => return Err(error),
                }
            }
            _ if missing => match ty {
                ValueType::I32 => wasm_exec::Value::I32(0),
                ValueType::I64 => wasm_exec::Value::I64(0),
                ValueType::F32 => wasm_exec::Value::F32(0.0),
                _ => wasm_exec::Value::F64(0.0),
            },
            _ => global_argument(initial, ty)?,
        };
        self.wasm_global_cell(value, mutable)
    }

    fn wasm_global_cell(&self, value: wasm_exec::Value, mutable: bool) -> Result<R, Error> {
        let realm = self.realm();
        let ty = value.ty();
        let global = wasm_exec::Global::new(value, mutable);
        let roots = realm.prototypes()?;
        let edges = realm.wasm.externs.global_edges(global.clone());
        let is_reference = matches!(ty, ValueType::Ref(_));
        let slot = Slot::Global(Rc::new(GlobalData {
            global,
            owner: None,
        }));
        let cell = realm.new_wasm_cell(Some(slot), Some(roots.wasm_prototype(CellKind::Global)))?;
        if is_reference {
            realm
                .space
                .set_edge_source(cell.0.id, edges)
                .map_err(|_| Error::Heap)?;
        }
        Ok(R::Object(cell))
    }

    /// The members of `WebAssembly.Memory.prototype`, called with `this` as
    /// the receiver. Every one of them brands the receiver first, in the
    /// engine's words, whichever member it is.
    pub(crate) fn wasm_memory_function(
        &self,
        function: WasmFunction,
        this: &R,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let Some(receiver) = this.object().ok().filter(|object| object.is_wasm_memory()) else {
            return Err(self.throw_type_error(NOT_A_MEMORY, site));
        };
        match function {
            WasmFunction::MemoryGrow => self.wasm_memory_grow(receiver, args, site),
            WasmFunction::MemoryBuffer | WasmFunction::MemoryToFixedLengthBuffer => {
                let memory = receiver.wasm_memory_data().ok_or(Error::Heap)?;
                let requested =
                    matches!(function, WasmFunction::MemoryToFixedLengthBuffer).then_some(false);
                receiver.wasm_memory_buffer(&memory, requested)
            }
            WasmFunction::MemoryToResizableBuffer => {
                let memory = receiver.wasm_memory_data().ok_or(Error::Heap)?;
                if memory.memory.maximum().is_none() {
                    return Err(self.throw_type_error(
                        "WebAssembly.Memory.prototype.toResizableBuffer requires a memory with a maximum",
                        site,
                    ));
                }
                // A shared memory reserves its whole maximum, so this engine
                // bounds it.
                if memory.memory.is_shared()
                    && memory
                        .memory
                        .maximum()
                        .is_some_and(|pages| pages > MAX_PAGES)
                {
                    return Err(self.wasm_out_of_memory(site));
                }
                receiver.wasm_memory_buffer(&memory, Some(true))
            }
            _ => Err(self.wasm_refuse(site)),
        }
    }

    /// The members of `WebAssembly.Global.prototype`, called with `this` as
    /// the receiver. Each brands the receiver first, in the engine's words.
    /// The setter checks that the global is mutable before it converts the
    /// value, and the conversion of an object is the frame's (see
    /// `BuiltinFrame::WasmGlobalSet`), so a value that is still an object
    /// here has no hook to run.
    pub(crate) fn wasm_global_function(
        &self,
        function: WasmFunction,
        this: &R,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let Some(receiver) = this.object().ok().filter(|object| object.is_wasm_global()) else {
            return Err(self.throw_type_error(NOT_A_GLOBAL, site));
        };
        let data = receiver.wasm_global_data().ok_or(Error::Heap)?;
        let realm = self.realm();
        if matches!(
            function,
            WasmFunction::GlobalSetValue | WasmFunction::GlobalSetCheck
        ) && !data.global.is_mutable()
        {
            return Err(self.throw_type_error(IMMUTABLE_GLOBAL, site));
        }
        let ty = data.global.ty();
        if data.global.is_vector() {
            return Err(self.throw_type_error(
                match function {
                    WasmFunction::GlobalSetValue | WasmFunction::GlobalSetCheck => {
                        "Cannot set value of v128 global"
                    }
                    _ => "Cannot get value of v128 global",
                },
                site,
            ));
        }
        if data
            .global
            .exact()
            .is_some_and(wasm_module::ValType::is_exception)
        {
            return Err(self.throw_type_error(
                match function {
                    WasmFunction::GlobalSetValue | WasmFunction::GlobalSetCheck => {
                        "Cannot set value of exnref global"
                    }
                    _ => "Cannot get value of exnref global",
                },
                site,
            ));
        }
        match function {
            WasmFunction::GlobalSetCheck => Ok(Word::from_u32(match ty {
                ValueType::Ref(_) => 0,
                ValueType::I64 => 2,
                _ => 1,
            })
            .into()),
            WasmFunction::GlobalSetValue => {
                let value = args.first().unwrap_or(&UNDEFINED);
                if !realm.wasm_admits(data.global.exact(), value) {
                    return Err(self.throw_type_error(MISMATCH, site));
                }
                let outcome = match ty {
                    ValueType::Ref(element) => realm.global_reference(
                        data.owner.as_ref().map(|owner| (owner, receiver)),
                        element,
                        value,
                    ),
                    ty => global_argument(value, ty)
                        .map_err(|error| self.wasm_thrown(error, site))
                        .map(Some),
                };
                // The handle a write made is in the global now, which keeps
                // it, or the write failed.
                let result = outcome.and_then(|converted| match converted {
                    Some(converted) => data.global.set(converted).map_err(|_| Error::Heap),
                    None => Err(self.throw_type_error(MISMATCH, site)),
                });
                realm.extern_settle();
                result?;
                Ok(UNDEFINED)
            }
            _ => realm.global_js(receiver, &data),
        }
    }

    /// `get exports` of `WebAssembly.Instance.prototype`.
    pub(crate) fn wasm_instance_function(
        &self,
        this: &R,
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.wasm_not_constructor(construct, site)?;
        let Some(receiver) = this
            .object()
            .ok()
            .filter(|object| matches!(object.wasm_slot(), Some(Slot::Instance(_))))
        else {
            return Err(self.throw_type_error(NOT_AN_INSTANCE, site));
        };
        self.realm()
            .held_at(receiver.0.id, EDGE_EXPORTS)?
            .ok_or(Error::Heap)
    }

    /// A failure of a conversion as the exception the engine throws.
    fn wasm_thrown(&self, error: Error, site: Site<'_>) -> Error {
        match error {
            Error::BigIntType(message) | Error::SymbolType(message) => {
                self.throw_type_error(message, site)
            }
            Error::BigIntRange(message) => self.throw_range_error(message, site),
            other => other,
        }
    }

    /// `memory.grow(delta)`: `args` follows the receiver.
    pub(crate) fn wasm_memory_grow(
        &self,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(memory) = receiver.wasm_memory_data() else {
            return Err(self.throw_type_error(NOT_A_MEMORY, site));
        };
        let wide = memory.memory.is_64;
        let delta = self.wasm_numeric("delta", args.first().unwrap_or(&UNDEFINED))?;
        let delta = self.wasm_address(&delta, wide, site)?;
        if delta > declarable_pages(wide) {
            return Err(self.throw_range_error(
                "WebAssembly.Memory.grow expects the delta to be a valid page count",
                site,
            ));
        }
        let pages = u64::from(memory.memory.pages());
        let wanted = pages + delta;
        let ceiling = u64::from(memory.memory.maximum().unwrap_or(WASM_MAX_DECLARABLE_PAGES));
        if wanted > declarable_pages(wide) {
            return Err(self.throw_range_error(
                "WebAssembly.Memory.grow expects the grown size to be a valid page count",
                site,
            ));
        }
        // The engine says it is out of memory past the largest buffer it has,
        // before it looks at the maximum.
        if wanted > ENGINE_BUFFER_PAGES {
            return Err(self.wasm_out_of_memory(site));
        }
        if delta > 0 && wanted > ceiling {
            return Err(self.throw_range_error(
                "WebAssembly.Memory.grow would exceed the memory's declared maximum size",
                site,
            ));
        }
        // The engine could grow it; this one holds at most `MAX_PAGES`.
        if wanted > u64::from(MAX_PAGES) {
            return Err(self.wasm_out_of_memory(site));
        }
        let Some(old) = memory.memory.grow(delta as u32) else {
            return Err(self.wasm_out_of_memory(site));
        };
        Ok(address_value(old.into(), wide))
    }

    /// The numbers a value can be for an import of `ty`, as the engine
    /// converts them: the value, or nothing if it is not a number.
    fn wasm_import_number(value: &R, ty: ValueType) -> Option<wasm_exec::Value> {
        let number = value.as_scalar()?.as_number()?;
        Some(match ty {
            ValueType::I32 => wasm_exec::Value::I32(crate::numeric::to_int32(number)),
            ValueType::F32 => wasm_exec::Value::F32(number as f32),
            ValueType::F64 => wasm_exec::Value::F64(number),
            _ => return None,
        })
    }

    /// The BigInt a script gave for an `i64` global, wrapped to 64 bits.
    fn wasm_import_bigint(value: &R) -> Option<wasm_exec::Value> {
        let R::BigInt(big) = value else {
            return None;
        };
        let wrapped = crate::interpreter::bigint::as_int_n(64, big, true).ok()?;
        Some(wasm_exec::Value::I64(wrapped.to_i64()?))
    }

    /// Process one Get before starting another, even with duplicate names.
    fn wasm_bind(
        &self,
        plan: &linking::Plan,
        bindings: &mut Bindings,
        position: usize,
        import: wasm_module::Import<'_>,
        value: R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let Bindings {
            imports,
            offered,
            function_index,
            global_index,
        } = bindings;
        imports.module(import.module);
        match import.desc {
            ImportDesc::Tag(_) => {
                imports.vm_tags = true;
                offered.tags.push(value.object()?.clone());
            }
            ImportDesc::Func(type_index) => {
                let index = *function_index;
                *function_index += 1;
                let function = value.object()?.clone();
                let ty = plan.types.get(type_index as usize).ok_or(Error::Heap)?;
                let mut target = function.clone();
                if let Some(data) = function.wasm_function() {
                    if !data.wrapper {
                        imports.vm_functions.insert(position, data.host_function());
                        offered.functions.push(ImportedFunction {
                            position,
                            index,
                            module: import.module.to_owned(),
                            name: import.name.to_owned(),
                            cell: function,
                        });
                        return Ok(());
                    }
                    target = self
                        .realm()
                        .held_at(function.0.id, 1)?
                        .ok_or(Error::Heap)?
                        .object()?
                        .clone();
                }
                imports.vm_functions.insert(
                    position,
                    HostFunction::suspending(&ty.params, &ty.results, index)
                        .typed(&plan.signatures.get(type_index).ok_or(Error::Heap)?),
                );
                offered.scripts.push((index, target));
            }
            ImportDesc::Global(ty) => {
                let index = *global_index;
                *global_index += 1;
                if let R::Object(object) = &value
                    && let Some(global) = object.wasm_global_data()
                {
                    // The executor checks its type and mutability, in the
                    // engine's order and with its messages.
                    let funcref = ValueType::Ref(RefType::FuncRef);
                    if ty.value == funcref
                        && global.global.ty() == funcref
                        && !ty.mutable
                        && !global.global.is_mutable()
                    {
                        // The cell of a `funcref` global means nothing to
                        // another instance: the module copies the function.
                        if let Some((function, cell)) =
                            self.realm().global_function(object, &global)?
                        {
                            let host = function.host_function();
                            offered.held_functions.push((function, cell));
                            imports.global_funcref(
                                import.module,
                                import.name,
                                &global.global,
                                Some(host),
                            );
                        } else {
                            imports.global_funcref(
                                import.module,
                                import.name,
                                &global.global,
                                None,
                            );
                        }
                    } else {
                        imports.global(import.module, import.name, &global.global);
                    }
                    offered.globals.push((index, object.clone()));
                } else if !ty.mutable
                    && !ty.precise.is_exception()
                    && let ValueType::Ref(element) = ty.value
                {
                    // A plain value of an immutable reference import: any
                    // value for an `externref`, null or an exported
                    // function for a `funcref`.
                    let realm = self.realm();
                    let exact = wasm_module::types::rename(ty.precise, |i| plan.signatures.id(i));
                    let exact =
                        (exact != wasm_module::ValType::from_value(ty.value)).then_some(exact);
                    match (element, &value) {
                        // Not of the declared type: left unbound.
                        _ if !realm.wasm_admits(exact, &value) => {}
                        (RefType::ExternRef, _) => {
                            let handle = if value.as_scalar().is_some_and(Word::is_null) {
                                None
                            } else {
                                Some(
                                    realm
                                        .extern_alloc(value.clone())?
                                        .ok_or_else(|| self.wasm_out_of_memory(site))?,
                                )
                            };
                            imports.global_value(
                                import.module,
                                import.name,
                                wasm_exec::Value::ExternRef(handle),
                            );
                        }
                        (RefType::FuncRef, _) if value.as_scalar().is_some_and(Word::is_null) => {
                            imports.global_value(
                                import.module,
                                import.name,
                                wasm_exec::Value::FuncRef(None),
                            );
                        }
                        (RefType::FuncRef, R::Object(function)) => {
                            if let Some(data) = function.wasm_function() {
                                let host = data.host_function();
                                offered.held_functions.push((data, function.clone()));
                                imports.global_function(import.module, import.name, host);
                            }
                        }
                        _ => {}
                    }
                } else if ty.precise == wasm_module::ValType::V128 {
                    // The executor refuses the import: a number is told that
                    // it cannot be a vector.
                    if let Some(number) = Self::wasm_import_number(&value, ValueType::F64) {
                        imports.global_value(import.module, import.name, number);
                    }
                } else if !ty.mutable
                    && let Some(number) = Self::wasm_import_number(&value, ty.value).or_else(|| {
                        Self::wasm_import_bigint(&value).filter(|_| ty.value == ValueType::I64)
                    })
                {
                    imports.global_value(import.module, import.name, number);
                }
            }
            ImportDesc::Memory(_) => {
                // Anything else is the engine's LinkError, from the executor.
                if let R::Object(object) = &value
                    && let Some(memory) = object.wasm_memory_data()
                {
                    imports.memory(import.module, import.name, &memory.memory);
                    offered.memories.push(object.clone());
                }
            }
            ImportDesc::Table(_) => {
                // Anything else is the engine's LinkError, from the executor.
                if let R::Object(object) = &value
                    && let Some(table) = object.wasm_table_data()
                {
                    imports.vm_tables = true;
                    imports.table(import.module, import.name, &table.table);
                    offered.tables.push(object.clone());
                }
            }
        }
        imports.stage(position, &import).map_err(|error| {
            self.wasm_instantiate_error(InstantiateError::Link(error), offered, site)
        })?;
        // Size and maximum errors precede element-type errors. Complete
        // the precise check before evaluating the next import getter.
        if let ImportDesc::Table(declared) = import.desc {
            let data = offered
                .tables
                .last()
                .and_then(ObjectRef::wasm_table_data)
                .ok_or(Error::Heap)?;
            if !data
                .table
                .matches_element(declared.element_type, &plan.signatures)
            {
                return Err(self.wasm_error(
                    "LinkError",
                    &format!(
                        "Table import {}:{} provided a 'type' that is wrong",
                        import.module, import.name
                    ),
                    site,
                ));
            }
        }
        Ok(())
    }

    /// The exception for a trap, which is a `RangeError` for stack overflow.
    fn wasm_trap(&self, trap: Trap, site: Site<'_>) -> Error {
        match trap {
            Trap::OutOfFuel => Error::BudgetExceeded(site.offset),
            Trap::OutOfMemory => self.wasm_out_of_memory(site),
            Trap::Inconsistent => self.wasm_refuse(site),
            trap if trap.is_range_error() => self.throw_range_error(trap.message(), site),
            trap => self.wasm_trap_message(trap.message(), site),
        }
    }

    /// A `RuntimeError` that no Wasm handler catches.
    fn wasm_trap_message(&self, message: &str, site: Site<'_>) -> Error {
        let error = self.wasm_error("RuntimeError", message, site);
        if let Error::Thrown {
            value: R::Object(object),
            ..
        } = &error
        {
            self.realm()
                .wasm
                .traps
                .borrow_mut()
                .insert(object.identity());
        }
        error
    }

    /// `new WebAssembly.Instance(module, importObject)`.
    pub(crate) fn construct_wasm_instance(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.requires_new_wasm("WebAssembly.Instance", construct, site)?;
        let module = match args.first() {
            Some(R::Object(object)) => match object.wasm_slot() {
                Some(Slot::Module(module)) => Some(module),
                _ => None,
            },
            _ => None,
        };
        let Some(module) = module else {
            return Err(self.wasm_error(
                "TypeError",
                "first argument to WebAssembly.Instance must be a WebAssembly.Module",
                site,
            ));
        };
        let import_object = match args.get(1) {
            None => None,
            Some(value) if value.as_scalar().is_some_and(Word::is_undefined) => None,
            Some(R::Object(object)) => Some(object),
            Some(_) => {
                return Err(self.wasm_error(
                    "TypeError",
                    "second argument to WebAssembly.Instance must be undefined or an Object",
                    site,
                ));
            }
        };
        let result =
            self.wasm_read_imports(module, import_object.cloned(), Destination::Sync, site);
        // What the call made for the plain values of its imports is held by
        // the instance, or not wanted.
        self.realm().extern_settle();
        result
    }

    /// Links the imports of `module` to what `import_object` offers and makes
    /// what the instance will have: the half of instantiation that an error
    /// of is reported at once.
    fn wasm_link(
        &self,
        module: &ModuleData,
        bindings: Bindings,
        site: Site<'_>,
    ) -> Result<Linking, Error> {
        let parsed = wasm_module::parse(&module.bytes).map_err(|_| self.wasm_refuse(site))?;
        let Bindings {
            imports, offered, ..
        } = bindings;
        // Only shared memories need to reserve room for future growth.
        // An imported memory is the importer's, and reserved by it.
        let memory_bytes = parsed
            .memories
            .iter()
            .skip(parsed.imported_memory_count)
            .map(|limits| {
                let pages = if limits.shared {
                    limits.maximum.unwrap_or(MAX_PAGES).min(MAX_PAGES)
                } else {
                    limits.initial
                };
                (pages as usize).saturating_mul(65536)
            });
        // Each memory, the room of the tables and the translated code are
        // separate requests, as no single one may pass the size of a buffer.
        let table_bytes = parsed
            .tables
            .iter()
            .skip(parsed.imported_table_count)
            .map(|table| table::table_room(table.limits.initial, table.limits.maximum) as usize * 8)
            .fold(0usize, usize::saturating_add);
        let realm = self.realm();
        let mut reserved = 0;
        for bytes in memory_bytes.chain([table_bytes, module.bytes.len()]) {
            if !realm
                .reserve(bytes)
                .inspect_err(|_| realm.unreserve(reserved))?
            {
                realm.unreserve(reserved);
                return Err(self.wasm_out_of_memory(site));
            }
            reserved += bytes;
        }
        match self.wasm_prepare(module, imports, &offered, site) {
            Ok(prepared) => {
                prepared.track_growth(
                    &realm.typed.reserved,
                    super::typed::MAX_LIVE_BYTES,
                    MAX_PAGES,
                );
                Ok(Linking {
                    prepared,
                    offered,
                    reserved,
                })
            }
            Err(error) => {
                realm.unreserve(reserved);
                Err(error)
            }
        }
    }

    /// Applies the segments of a linked instance, runs its start function and
    /// makes its cells.
    fn wasm_complete(
        &self,
        module: &ModuleData,
        linking: Linking,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Linking {
            prepared,
            offered,
            reserved,
        } = linking;
        let realm = self.realm();
        let parsed = wasm_module::parse(&module.bytes).map_err(|_| {
            realm.unreserve(reserved);
            self.wasm_refuse(site)
        })?;
        let (instance, segments) = prepared.allocate(&parsed, realm.wasm.fuel());
        let result = self.wasm_finish(instance, reserved, &offered, &module.plan, site);
        if result.is_err() {
            realm.unreserve(reserved);
        }
        let result = result?;
        let instance = result.object()?;
        let Some(Slot::Instance(data)) = instance.wasm_slot() else {
            return Err(Error::Heap);
        };
        let applied = segments.apply(
            &parsed,
            &module.bytes,
            |error| self.wasm_instantiate_error(error, &offered, site),
            |table, items| {
                let cell = offered.tables.get(table as usize).ok_or(Error::Heap)?;
                self.translate_table_entries(&data, instance, None, Some(cell), items, site)
            },
            &mut |layout, slots, functions| {
                self.gc_allocate(&data, instance, layout, slots, &functions, site)
                    .map(|handle| u64::from(handle) + 1)
            },
        );
        realm.extern_settle();
        applied?;
        if let Some(index) = parsed.start {
            let work = calls::Invocation::start(realm, result.clone(), index, site)?;
            realm.wasm.pending.replace(Some(WasmWork::Call(work)));
        }
        Ok(result)
    }

    fn wasm_prepare(
        &self,
        module: &ModuleData,
        imports: Imports,
        offered: &Offered,
        site: Site<'_>,
    ) -> Result<Prepared, Error> {
        let realm = self.realm();
        let limits = Limits {
            max_memory_pages: MAX_PAGES,
            max_table_entries: MAX_TABLE_ENTRIES,
            fuel: realm.wasm.fuel(),
            ..Limits::default()
        };
        wasm_exec::Instance::prepare_vm(
            &module.bytes,
            imports,
            limits,
            module.plan.signatures.clone(),
            realm.wasm.externs.heap(),
        )
        .map_err(|error| self.wasm_instantiate_error(error, offered, site))
    }

    fn wasm_instantiate_error(
        &self,
        error: InstantiateError,
        offered: &Offered,
        site: Site<'_>,
    ) -> Error {
        match error {
            InstantiateError::Link(error) => {
                // A function of another signature, as the engine words it.
                if error.kind == LinkErrorKind::Signature
                    && let Some(function) = offered.functions.iter().find(|function| {
                        error.message.starts_with(&format!(
                            "import #{} {}:{}: ",
                            function.position, function.module, function.name
                        ))
                    })
                {
                    return self.wasm_error(
                        "LinkError",
                        &format!(
                            "imported function {}:{} signature doesn't match the provided WebAssembly function's signature",
                            function.module, function.name
                        ),
                        site,
                    );
                }
                let name = match error.kind {
                    LinkErrorKind::MissingModule => "TypeError",
                    _ => "LinkError",
                };
                self.wasm_error(name, &error.message, site)
            }
            InstantiateError::Segment(message) | InstantiateError::Allocation(message) => {
                self.wasm_error("RuntimeError", &message, site)
            }
            InstantiateError::Start(trap) => self.wasm_trap(trap, site),
            InstantiateError::Invalid(error) => {
                self.wasm_error("CompileError", &error.to_string(), site)
            }
            // What this engine cannot hold is out of memory, as it is when
            // the pinned engine cannot allocate it.
            InstantiateError::Limit(_) => self.wasm_out_of_memory(site),
            _ => self.wasm_refuse(site),
        }
    }

    /// The cells of a fresh instance: the instance, its functions and its
    /// `exports` object.
    fn wasm_finish(
        &self,
        instance: wasm_exec::Instance,
        reserved: usize,
        offered: &Offered,
        plan: &Plan,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let exports: Vec<(String, ExternalKind)> = instance
            .exports()
            .map(|(name, kind)| (name.to_owned(), kind))
            .collect();
        // Globals of reference types have no object here.
        if exports.iter().any(|(name, kind)| match kind {
            ExternalKind::Tag | ExternalKind::Func | ExternalKind::Memory | ExternalKind::Table => {
                false
            }
            ExternalKind::Global => instance.exported_global(name).is_none(),
        }) {
            return Err(self.wasm_refuse(site));
        }
        let realm = self.realm();
        let roots = realm.prototypes()?;
        let mut tags = offered.tags.clone();
        for &index in plan.tags.iter().skip(tags.len()) {
            let signature = plan.signatures.get(index).ok_or(Error::Heap)?;
            tags.push(self.tag_cell(signature.params().to_vec(), Some(signature))?);
        }
        let tag_data = tags
            .iter()
            .map(|cell| cell.tag().ok_or(Error::Heap))
            .collect::<Result<Vec<_>, _>>()?;
        #[cfg(test)]
        tests::LIVE_INSTANCES.with(|live| live.set(live.get() + 1));
        let data = Rc::new(InstanceData {
            tags: tag_data,
            global: realm.current_global(),
            instance: RefCell::new(instance),
            reserved,
            number: crate::wasm::tier::next_instance(),
            names: Rc::clone(&plan.names),
        });
        let instance_cell = realm.new_wasm_cell(
            Some(Slot::Instance(Rc::clone(&data))),
            Some(roots.wasm_prototype(CellKind::Instance)),
        )?;
        // What its tables and globals hold lives as long as it does.
        realm
            .space
            .set_edge_source(
                instance_cell.0.id,
                realm.wasm.externs.instance_edges(Rc::clone(&data)),
            )
            .map_err(|_| Error::Heap)?;
        let exports_cell = realm.new_wasm_cell(Some(Slot::Exports), None)?;
        if !tags.is_empty() {
            let array = self.array(tags.iter().cloned().map(R::Object).collect())?;
            realm.hold_at(&instance_cell, array.object()?, EDGE_TAGS)?;
        }
        if !offered.memories.is_empty() {
            let holder = realm.new_wasm_cell(None, None)?;
            realm.hold_at(&instance_cell, &holder, EDGE_MEMORY)?;
            for (position, memory) in offered.memories.iter().enumerate() {
                realm.hold_at(&holder, memory, position)?;
            }
        }
        // A mutable function global belongs to its original index space,
        // even if the consumer never exports it. Keep its cell as a GC edge.
        let mut holder = None;
        for (index, cell) in &offered.globals {
            let global = cell.wasm_global_data().ok_or(Error::Heap)?;
            if global.global.is_mutable() && global.global.ty() == ValueType::Ref(RefType::FuncRef)
            {
                let globals = match &holder {
                    Some(holder) => holder,
                    None => {
                        let object = realm.new_wasm_cell(None, None)?;
                        realm.hold_at(&instance_cell, &object, EDGE_GLOBALS)?;
                        holder.insert(object)
                    }
                };
                realm.hold_at(globals, cell, *index as usize)?;
            }
        }
        // The tables it imports stay alive with it, as the room they reserved
        // goes when their objects do.
        for (position, table) in offered.tables.iter().enumerate() {
            realm.hold_at(&instance_cell, table, EDGE_TABLES + position)?;
        }
        // The functions it imports from instances: it keeps them alive with
        // their instances, and they are what its exports and tables hand out
        // for them.
        for (index, target) in &offered.scripts {
            let cell = realm.wasm_function_object(&data, &instance_cell, *index, Some(target))?;
            realm.wasm_register_function(&instance_cell, *index, &cell)?;
        }
        for function in &offered.functions {
            realm.wasm_register_function(&instance_cell, function.index, &function.cell)?;
        }
        // The functions that `funcref` globals it imports hold are among its
        // own, past its functions, and it hands out the objects it was given.
        for (function, cell) in &offered.held_functions {
            let index = data
                .instance
                .borrow()
                .function_of(function.origin())
                .ok_or(Error::Heap)?;
            realm.wasm_register_function(&instance_cell, index, cell)?;
        }
        // The object of each memory: the script's own for one it imported.
        let mut memory_cells: Vec<Option<ObjectRef>> =
            offered.memories.iter().cloned().map(Some).collect();
        let mut global_cells: Vec<ObjectRef> = Vec::new();
        let mut table_cells: Vec<ObjectRef> = Vec::new();
        for (name, kind) in &exports {
            if *kind == ExternalKind::Tag {
                let index = data
                    .instance
                    .borrow()
                    .exported_tag_index(name)
                    .ok_or(Error::Heap)?;
                let tag = tags.get(index as usize).ok_or(Error::Heap)?;
                realm
                    .space
                    .define_own_property(
                        exports_cell.0.id,
                        &name.to_string().into(),
                        &Descriptor::data(
                            Some(tag.identity()),
                            Some(false),
                            Some(true),
                            Some(false),
                        ),
                    )
                    .map_err(|_| Error::Heap)?;
                continue;
            }
            if *kind == ExternalKind::Table {
                let handle = data
                    .instance
                    .borrow()
                    .exported_table(name)
                    .ok_or(Error::Heap)?;
                let same = |cell: &&ObjectRef| {
                    cell.wasm_table_data()
                        .is_some_and(|known| known.table.same(&handle))
                };
                // One object for a table, however many names export it: the
                // script's own if it imported the table.
                let cell = match offered.tables.iter().chain(&table_cells).find(same) {
                    Some(cell) => cell.clone(),
                    None => {
                        let slot = Slot::Table(Rc::new(TableData {
                            table: handle.clone(),
                            reserved: 0,
                            // The entries of a table of functions are this
                            // instance's.
                            owner: (handle.element() == RefType::FuncRef).then(|| Rc::clone(&data)),
                        }));
                        let cell = realm.new_wasm_cell(
                            Some(slot),
                            Some(roots.wasm_prototype(CellKind::Table)),
                        )?;
                        realm
                            .space
                            .set_edge_source(
                                cell.0.id,
                                realm.wasm.externs.table_edges(handle.clone()),
                            )
                            .map_err(|_| Error::Heap)?;
                        // The instance owns the reservation; this keeps it.
                        realm.hold(&cell, &instance_cell)?;
                        table_cells.push(cell.clone());
                        cell
                    }
                };
                let property =
                    Descriptor::data(Some(cell.0.id), Some(false), Some(true), Some(false));
                realm
                    .space
                    .define_own_property(exports_cell.0.id, &name.to_string().into(), &property)
                    .map_err(|_| Error::Heap)?;
                continue;
            }
            if *kind == ExternalKind::Global {
                let (handle, index) = {
                    let running = data.instance.borrow();
                    (
                        running.exported_global(name).ok_or(Error::Heap)?,
                        running.exported_global_index(name).ok_or(Error::Heap)?,
                    )
                };
                let same = |cell: &&ObjectRef| {
                    cell.wasm_global_data()
                        .is_some_and(|known| known.global.same(&handle))
                };
                // The object the script imported is the one exported again. A
                // mutable global has one object, whatever names export it; an
                // immutable one that no object was imported for gets one per
                // export, as it does in the engine.
                let cell = match offered.globals.iter().find(|(known, _)| *known == index) {
                    Some((_, cell)) => cell.clone(),
                    None => match global_cells.iter().find(same) {
                        Some(cell) if handle.is_mutable() => cell.clone(),
                        _ => {
                            // A `funcref` global holds indices of this
                            // instance's functions.
                            let funcref = handle.ty() == ValueType::Ref(RefType::FuncRef);
                            let slot = Slot::Global(Rc::new(GlobalData {
                                global: handle.clone(),
                                owner: funcref.then(|| Rc::clone(&data)),
                            }));
                            let cell = realm.new_wasm_cell(
                                Some(slot),
                                Some(roots.wasm_prototype(CellKind::Global)),
                            )?;
                            if matches!(handle.ty(), ValueType::Ref(_)) {
                                realm
                                    .space
                                    .set_edge_source(
                                        cell.0.id,
                                        realm.wasm.externs.global_edges(handle.clone()),
                                    )
                                    .map_err(|_| Error::Heap)?;
                            }
                            if funcref {
                                realm.hold(&cell, &instance_cell)?;
                            }
                            global_cells.push(cell.clone());
                            cell
                        }
                    },
                };
                let property =
                    Descriptor::data(Some(cell.0.id), Some(false), Some(true), Some(false));
                realm
                    .space
                    .define_own_property(exports_cell.0.id, &name.to_string().into(), &property)
                    .map_err(|_| Error::Heap)?;
                continue;
            }
            if *kind == ExternalKind::Memory {
                // One object for a memory, however many names export it.
                let (memory, index) = {
                    let running = data.instance.borrow();
                    (
                        running.exported_memory(name).ok_or(Error::Heap)?,
                        running.exported_memory_index(name).ok_or(Error::Heap)? as usize,
                    )
                };
                if index >= memory_cells.len() {
                    memory_cells.resize(index + 1, None);
                }
                let cell = match &memory_cells[index] {
                    Some(cell) => cell.clone(),
                    None => {
                        let slot = Slot::Memory(Rc::new(MemoryData {
                            memory,
                            reserved: 0,
                            buffer_generation: Cell::new(None),
                        }));
                        let cell = realm.new_wasm_cell(
                            Some(slot),
                            Some(roots.wasm_prototype(CellKind::Memory)),
                        )?;
                        // The instance owns the reservation; this keeps it.
                        realm.hold(&cell, &instance_cell)?;
                        memory_cells[index] = Some(cell.clone());
                        cell
                    }
                };
                let property =
                    Descriptor::data(Some(cell.0.id), Some(false), Some(true), Some(false));
                realm
                    .space
                    .define_own_property(exports_cell.0.id, &name.to_string().into(), &property)
                    .map_err(|_| Error::Heap)?;
                continue;
            }
            let index = data
                .instance
                .borrow()
                .function_index(name)
                .ok_or(Error::Heap)?;
            let function = realm.wasm_function_cell(&data, &instance_cell, index)?;
            let property =
                Descriptor::data(Some(function.0.id), Some(false), Some(true), Some(false));
            realm
                .space
                .define_own_property(exports_cell.0.id, &name.to_string().into(), &property)
                .map_err(|_| Error::Heap)?;
        }
        realm
            .space
            .prevent_extensions(exports_cell.0.id)
            .map_err(|_| Error::Heap)?;
        realm.hold_at(&instance_cell, &exports_cell, EDGE_EXPORTS)?;
        Ok(R::Object(instance_cell))
    }
}

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

/// `ToNumber` for an argument. Only conversions that run no script code are
/// available.
fn typed_number(value: &R) -> Result<f64, Error> {
    super::typed::element_number(value)
}

/// The most pages a memory of these addresses may declare.
fn declarable_pages(wide: bool) -> u64 {
    if wide {
        wasm_module::MAX_MEMORY64_PAGES
    } else {
        u64::from(WASM_MAX_DECLARABLE_PAGES)
    }
}

/// A size or an index as the script sees it: a BigInt if addresses are 64-bit.
fn address_value(value: u64, wide: bool) -> R {
    if wide {
        crate::interpreter::bigint::make(crate::bigint::BigInt::from_u64(value))
    } else {
        Word::from_number_purified(value as f64).into()
    }
}

/// The pages of the largest buffer the engine has.
const ENGINE_BUFFER_PAGES: u64 = 1 << 18;

/// The message of the engine's `TypeError` for a write to an immutable global.
const IMMUTABLE_GLOBAL: &str =
    "WebAssembly.Global.prototype.value attempts to modify immutable global value";

/// A wasm number as the script sees it: a Number, or a BigInt for `i64`.
fn js_value(value: wasm_exec::Value) -> R {
    match value {
        wasm_exec::Value::I32(v) => Word::from_number_purified(f64::from(v)).into(),
        wasm_exec::Value::I64(v) => {
            crate::interpreter::bigint::make(crate::bigint::BigInt::from_i64(v))
        }
        wasm_exec::Value::F32(v) => Word::from_number_purified(f64::from(v)).into(),
        wasm_exec::Value::F64(v) => Word::from_number_purified(v).into(),
        _ => UNDEFINED,
    }
}

/// `ToWebAssemblyValue` for a number type: `ToInt32`, `ToBigInt64`, `ToFloat32`
/// or `ToNumber`, as the engine converts an argument or the value of a global.
fn global_argument(value: &R, ty: ValueType) -> Result<wasm_exec::Value, Error> {
    match ty {
        ValueType::I32 => Ok(wasm_exec::Value::I32(crate::numeric::to_int32(
            typed_number(value)?,
        ))),
        ValueType::F32 => Ok(wasm_exec::Value::F32(typed_number(value)? as f32)),
        ValueType::F64 => Ok(wasm_exec::Value::F64(typed_number(value)?)),
        ValueType::I64 => {
            use crate::interpreter::bigint::{as_int_n, to_bigint};
            let n = as_int_n(64, &to_bigint(value)?, true)?;
            Ok(wasm_exec::Value::I64(n.to_i64().ok_or(Error::Property)?))
        }
        _ => Err(Error::Property),
    }
}
