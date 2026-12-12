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
//
// They are covered by:
//
// Copyright (C) 2016-2021 Apple Inc. All rights reserved.
// Copyright (C) 2016-2022 Apple Inc. All rights reserved.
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

//! The synchronous part of the `WebAssembly` namespace: `validate`,
//! `new WebAssembly.Module`, `new WebAssembly.Instance` and the exported
//! functions of an instance, over [`crate::wasm_exec`].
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
//!   export. It is callable from a script through a variable that holds it
//!   (`const f = instance.exports.f; f(1)`) or as `instance.exports.f(1)`,
//!   `typeof` says `"function"`, and it has the engine's `name` (the function
//!   index) and `length` (the parameter count). A hidden edge keeps the
//!   instance cell alive for as long as the function is. One function has
//!   one cell however many names export it, so `===` works as it does there.
//!
//! # Bounds
//!
//! A module is at most [`MAX_MODULE_BYTES`]. Module and instance cells
//! reserve their bytes, and an instance the most memory it may grow to
//! ([`MAX_PAGES`] pages at most), from the realm's buffer budget (see
//! [`super::typed`]), so wasm memory counts against the same
//! [`super::typed::MAX_LIVE_BYTES`] as `ArrayBuffer` storage. Calls are bounded by
//! the executor's call depth and operand stack, and all wasm work in a realm
//! by one [`FUEL`] budget that ends the script like its instruction budget does.
//!
//! # What is refused
//!
//! What cannot run is refused with `Error::Unsupported`, not run differently:
//! * Modules over the size bound, and modules the executor does not model
//!   (SIMD, atomics, exceptions, tail calls, a second memory, and the like).
//! * Exports that are not functions: this realm has no `WebAssembly.Memory`,
//!   `Table` or `Global` objects to hand out.
//! * Imports of functions, since a script function cannot be called from
//!   inside a running wasm call. Non-callable values link as the engine links
//!   them (a `LinkError`), and so do memories and tables, which no script can
//!   supply, and mutable globals. Immutable numeric globals take numbers.
//! * `v128` and reference types in the signature of an exported function:
//!   the call is refused when it is made, after any `TypeError` the engine
//!   throws for the arguments before them. An `i64` parameter given a number
//!   is the engine's `TypeError`.
//! * Compile options that name `builtins` or `importedStringConstants`.
//! * Arguments whose conversion would run script code (an object with a
//!   `valueOf`).
//! * Anything of the interface not named above: `compile`, `instantiate` and
//!   the promises they return, `Memory`, `Table`, `Global`, `Tag`, `Exception`,
//!   the error constructors, `Module.exports` and `Module.imports`.
//!
//! Errors carry the engine's names: `CompileError`, `LinkError` and
//! `RuntimeError`, with its messages, including the call's source quoted the
//! way it does where it does.

use super::typed::{MAX_BUFFER_BYTES, Slot as TypedSlot};
use super::*;
use crate::buffers::{self, ElementType};
use crate::property::{Descriptor, SymbolId};
use crate::wasm_exec::{self, CallError, Imports, InstantiateError, Limits, LinkErrorKind, Trap};
use crate::wasm_module::{self, ExternalKind, ImportDesc, ValueType};
use crate::wasm_validate::{self, ValidateError};
use std::cell::{Cell, RefCell};

/// The largest module a script can create, in bytes.
pub(crate) const MAX_MODULE_BYTES: usize = 1 << 20;
/// The most pages an instance can grow its memory to.
pub(crate) const MAX_PAGES: u32 = (MAX_BUFFER_BYTES / 65536) as u32;
/// The work all wasm code of a realm may do: calls and backward branches.
pub(crate) const FUEL: u64 = 100_000_000;
/// The most table entries an instance may have.
const MAX_TABLE_ENTRIES: u32 = 100_000;

const NOT_A_BUFFER: &str = "first argument must be an ArrayBufferView or an ArrayBuffer";

/// What a cell is. Everything in it is shared, so a clone is cheap.
#[derive(Clone)]
pub(super) enum Slot {
    /// The `exports` object of an instance.
    Exports,
    Module(Rc<ModuleData>),
    Instance(Rc<InstanceData>),
    Function(Rc<FunctionData>),
}

pub(super) struct ModuleData {
    bytes: Vec<u8>,
    reserved: usize,
}

pub(super) struct InstanceData {
    instance: RefCell<wasm_exec::Instance>,
    reserved: usize,
}

pub(crate) struct FunctionData {
    instance: Rc<InstanceData>,
    export: String,
    index: u32,
    params: Vec<ValueType>,
    results: Vec<ValueType>,
}

#[derive(Default)]
pub(super) struct WasmStore {
    slots: RefCell<HashMap<Value, Slot>>,
    edge: Cell<Option<SymbolId>>,
    /// The fuel the realm's wasm code has left, once any has run.
    fuel: Cell<Option<u64>>,
}

impl WasmStore {
    fn get(&self, id: Value) -> Option<Slot> {
        self.slots.borrow().get(&id).cloned()
    }

    fn is_empty(&self) -> bool {
        self.slots.borrow().is_empty()
    }

    fn insert(&self, id: Value, slot: Slot) {
        self.slots.borrow_mut().insert(id, slot);
    }

    /// Drops the slots of dead cells and gives their reservations back.
    pub(super) fn retain_live(&self, realm: &Realm) {
        let mut freed = 0usize;
        let vm = realm.space.vm();
        self.slots.borrow_mut().retain(|id, slot| {
            let live = vm.is_live(*id).unwrap_or(true);
            if !live {
                match slot {
                    Slot::Module(module) => freed += module.reserved,
                    Slot::Instance(instance) => freed += instance.reserved,
                    Slot::Exports | Slot::Function(_) => {}
                }
            }
            live
        });
        realm.unreserve(freed);
    }

    fn fuel(&self) -> u64 {
        self.fuel.get().unwrap_or(FUEL)
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The text of a message and the call it came from, as the engine's default
/// source appender writes them.
fn with_source(message: &str, site: Site<'_>) -> String {
    format!(
        "{message} (evaluating '{}')",
        String::from_utf16_lossy(site.text)
    )
}

impl Realm {
    fn wasm_edge_key(&self) -> PropertyKey {
        let symbol = self.wasm.edge.get().unwrap_or_else(|| {
            let symbol = self.space.new_symbol();
            self.wasm.edge.set(Some(symbol));
            symbol
        });
        PropertyKey::Symbol(symbol)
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

    /// Makes `to` keep `from` alive.
    fn hold(&self, from: &ObjectRef, to: &ObjectRef) -> Result<(), Error> {
        let hidden = Descriptor::data(Some(to.0.id), Some(false), Some(false), Some(false));
        self.space
            .define_own_property(from.0.id, &self.wasm_edge_key(), &hidden)
            .map_err(|_| Error::Heap)?;
        Ok(())
    }

    fn held(self: &Rc<Self>, from: Value) -> Result<R, Error> {
        let property = self
            .space
            .get_own_property(from, &self.wasm_edge_key())
            .map_err(|_| Error::Heap)?;
        let id = property
            .as_ref()
            .and_then(|p| p.value())
            .ok_or(Error::Heap)?;
        self.load(*id)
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

    /// Whether this is a `WebAssembly.Module`, `WebAssembly.Instance` or an
    /// exported function.
    pub(crate) fn is_wasm(&self) -> bool {
        self.wasm_slot().is_some()
    }

    /// Whether this is an exported function of an instance.
    pub(crate) fn is_wasm_function(&self) -> bool {
        matches!(self.wasm_slot(), Some(Slot::Function(_)))
    }

    /// A read the object answers itself: `exports` of an instance and `name`
    /// and `length` of an exported function.
    pub(super) fn wasm_get(&self, key: &[u16]) -> Result<Option<R>, Error> {
        let Some(slot) = self.wasm_slot() else {
            return Ok(None);
        };
        let name = String::from_utf16(key).ok();
        Ok(match (&slot, name.as_deref()) {
            (Slot::Instance(_), Some("exports")) => Some(self.0.realm.held(self.0.id)?),
            (Slot::Function(function), Some("name")) => Some(R::text(&function.index.to_string())),
            (Slot::Function(function), Some("length")) => {
                Some(Word::from_number_purified(function.params.len() as f64).into())
            }
            _ => None,
        })
    }

    /// How the object converts to a string.
    pub(super) fn wasm_display(&self) -> Option<String> {
        Some(match self.wasm_slot()? {
            Slot::Module(_) => "[object WebAssembly.Module]".to_owned(),
            Slot::Instance(_) => "[object WebAssembly.Instance]".to_owned(),
            Slot::Exports => return None,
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
}

/// What the call of an import is told, one import at a time.
struct Offered {
    /// Function imports whose value is a function the script could call:
    /// they cannot be linked, so a link failure at one is `Unsupported`.
    callable: Vec<(String, String)>,
}

impl Runtime<'_> {
    fn wasm_error(&self, name: &'static str, message: &str, site: Site<'_>) -> Error {
        self.throw(name, &with_source(message, site), site)
    }

    /// The error of a call that cannot be run here.
    fn wasm_refuse(&self, site: Site<'_>) -> Error {
        self.unsupported(site)
    }

    /// The bytes of a `BufferSource`, or the engine's `TypeError`.
    fn wasm_source(&self, value: &R, site: Site<'_>) -> Result<Vec<u8>, Error> {
        let not_a_buffer = || self.wasm_error("TypeError", NOT_A_BUFFER, site);
        let R::Object(object) = value else {
            return Err(not_a_buffer());
        };
        let (buffer, offset, length) = match object.typed_slot() {
            Some(TypedSlot::Buffer { buffer, .. }) => {
                if buffer.is_detached() {
                    return Err(self.wasm_refuse(site));
                }
                let length = buffer.byte_length();
                (buffer, 0, length)
            }
            Some(TypedSlot::View(view)) => {
                if view.is_detached() || view.is_out_of_bounds() {
                    return Err(self.wasm_refuse(site));
                }
                (view.buffer(), view.byte_offset(), view.byte_length())
            }
            Some(TypedSlot::DataView(view)) => match (view.byte_offset(), view.byte_length()) {
                (Ok(offset), Ok(length)) => (view.buffer(), offset, length),
                _ => return Err(self.wasm_refuse(site)),
            },
            None => return Err(not_a_buffer()),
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
    fn wasm_options(&self, args: &[R], what: &str, site: Site<'_>) -> Result<(), Error> {
        let Some(options) = args.get(1) else {
            return Ok(());
        };
        if options.as_scalar().is_some_and(Word::is_undefined) {
            return Ok(());
        }
        let R::Object(object) = options else {
            return Err(self.wasm_error(
                "TypeError",
                &format!("second argument to WebAssembly.{what} must be undefined or an Object"),
                site,
            ));
        };
        for name in ["builtins", "importedStringConstants"] {
            let value = object.get(&units(name))?;
            if !value.as_scalar().is_some_and(Word::is_undefined) {
                return Err(self.wasm_refuse(site));
            }
        }
        Ok(())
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
        let bytes = self.wasm_source(args.first().unwrap_or(&UNDEFINED), site)?;
        self.wasm_options(args, "validate", site)?;
        let valid = self.wasm_check(&bytes, site)?.is_none();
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
        let bytes = self.wasm_source(args.first().unwrap_or(&UNDEFINED), site)?;
        self.wasm_options(args, "Module", site)?;
        if let Some(message) = self.wasm_check(&bytes, site)? {
            return Err(self.wasm_error("CompileError", &message, site));
        }
        if bytes.len() > MAX_MODULE_BYTES {
            return Err(self.wasm_refuse(site));
        }
        let realm = self.realm();
        if !realm.reserve(bytes.len())? {
            return Err(self.wasm_refuse(site));
        }
        let reserved = bytes.len();
        let slot = Slot::Module(Rc::new(ModuleData { bytes, reserved }));
        let roots = realm.prototypes()?;
        let cell = realm
            .new_wasm_cell(Some(slot), Some(roots.object))
            .inspect_err(|_| realm.unreserve(reserved))?;
        Ok(R::Object(cell))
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

    /// What the script's import object offers the module's imports.
    fn wasm_imports(
        &self,
        module: &wasm_module::Module<'_>,
        object: Option<&ObjectRef>,
    ) -> Result<(Imports, Offered), Error> {
        let mut imports = Imports::new();
        let mut offered = Offered {
            callable: Vec::new(),
        };
        let Some(object) = object else {
            return Ok((imports, offered));
        };
        for import in &module.imports {
            let R::Object(provided) = object.get(&units(import.module))? else {
                continue;
            };
            imports.module(import.module);
            let value = provided.get(&units(import.name))?;
            match import.desc {
                ImportDesc::Func(_) => {
                    if let R::Object(function) = &value
                        && function.is_callback()
                    {
                        offered
                            .callable
                            .push((import.module.to_owned(), import.name.to_owned()));
                    }
                }
                ImportDesc::Global(ty) if !ty.mutable => {
                    if let Some(number) = Self::wasm_import_number(&value, ty.value) {
                        imports.global_value(import.module, import.name, number);
                    }
                }
                _ => {}
            }
        }
        Ok((imports, offered))
    }

    /// The exception for a trap, which is a `RangeError` for stack overflow.
    fn wasm_trap(&self, trap: Trap, site: Site<'_>) -> Error {
        match trap {
            Trap::OutOfFuel => Error::BudgetExceeded(site.offset),
            Trap::Inconsistent => self.wasm_refuse(site),
            trap if trap.is_range_error() => self.throw_range_error(trap.message(), site),
            trap => self.wasm_error("RuntimeError", trap.message(), site),
        }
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
        let parsed = wasm_module::parse(&module.bytes).map_err(|_| self.wasm_refuse(site))?;
        if !parsed.imports.is_empty() && import_object.is_none() {
            return Err(self.throw_type_error(
                "can't make WebAssembly.Instance because there is no imports Object and the WebAssembly.Module requires imports",
                site,
            ));
        }
        let (imports, offered) = self.wasm_imports(&parsed, import_object)?;
        // What the memory may grow to is reserved up front.
        let memory_pages = parsed.memories.first().map_or(0, |limits| {
            limits.maximum.unwrap_or(MAX_PAGES).min(MAX_PAGES)
        });
        // The memory and the translated code are separate requests, as no
        // single one may pass the size of a buffer.
        let memory_bytes = memory_pages as usize * 65536;
        let realm = self.realm();
        if !realm.reserve(memory_bytes)? {
            return Err(self.wasm_refuse(site));
        }
        if !realm
            .reserve(module.bytes.len())
            .inspect_err(|_| realm.unreserve(memory_bytes))?
        {
            realm.unreserve(memory_bytes);
            return Err(self.wasm_refuse(site));
        }
        let reserved = memory_bytes + module.bytes.len();
        let outcome =
            self.wasm_instantiate(&module, &parsed, imports, &offered, import_object, site);
        let instance = match outcome {
            Ok(instance) => instance,
            Err(error) => {
                realm.unreserve(reserved);
                return Err(error);
            }
        };
        let result = self.wasm_finish(instance, reserved, site);
        if result.is_err() {
            realm.unreserve(reserved);
        }
        result
    }

    fn wasm_instantiate(
        &self,
        module: &ModuleData,
        parsed: &wasm_module::Module<'_>,
        imports: Imports,
        offered: &Offered,
        import_object: Option<&ObjectRef>,
        site: Site<'_>,
    ) -> Result<wasm_exec::Instance, Error> {
        let realm = self.realm();
        let limits = Limits {
            max_memory_pages: MAX_PAGES,
            max_table_entries: MAX_TABLE_ENTRIES,
            fuel: realm.wasm.fuel(),
            ..Limits::default()
        };
        let instance =
            match wasm_exec::Instance::with_imports_and_limits(&module.bytes, imports, limits) {
                Ok(instance) => instance,
                Err(error) => {
                    return Err(self.wasm_instantiate_error(
                        error,
                        parsed,
                        offered,
                        import_object,
                        site,
                    ));
                }
            };
        realm.wasm.fuel.set(Some(instance.fuel_left()));
        Ok(instance)
    }

    fn wasm_instantiate_error(
        &self,
        error: InstantiateError,
        parsed: &wasm_module::Module<'_>,
        offered: &Offered,
        import_object: Option<&ObjectRef>,
        site: Site<'_>,
    ) -> Error {
        match error {
            InstantiateError::Link(error) => {
                let callable = offered.callable.iter().any(|(module, name)| {
                    error.message == format!("import function {module}:{name} must be callable")
                });
                if callable {
                    return self.wasm_refuse(site);
                }
                let name = match error.kind {
                    LinkErrorKind::MissingModule => "TypeError",
                    _ => "LinkError",
                };
                self.wasm_error(name, &error.message, site)
            }
            InstantiateError::Segment(message) => self.wasm_error("RuntimeError", &message, site),
            InstantiateError::Start(trap) => self.wasm_trap(trap, site),
            InstantiateError::Unsupported(what) if what.contains("table imports") => {
                self.wasm_table_import(parsed, import_object, site)
            }
            InstantiateError::Invalid(error) => {
                self.wasm_error("CompileError", &error.to_string(), site)
            }
            _ => self.wasm_refuse(site),
        }
    }

    /// The failure of the first imported table: no script can provide one.
    /// The engine checks that the import object has the module first.
    fn wasm_table_import(
        &self,
        parsed: &wasm_module::Module<'_>,
        import_object: Option<&ObjectRef>,
        site: Site<'_>,
    ) -> Error {
        for import in &parsed.imports {
            let provided = match import_object.map(|object| object.get(&units(import.module))) {
                Some(Ok(R::Object(_))) => true,
                Some(Err(error)) => return error,
                _ => false,
            };
            if !provided {
                return self.wasm_error(
                    "TypeError",
                    &format!("import {}:{} must be an object", import.module, import.name),
                    site,
                );
            }
            if matches!(import.desc, ImportDesc::Table(_)) {
                return self.wasm_error(
                    "LinkError",
                    &format!(
                        "Table import {}:{} is not an instance of WebAssembly.Table",
                        import.module, import.name
                    ),
                    site,
                );
            }
        }
        self.wasm_refuse(site)
    }

    /// The cells of a fresh instance: the instance, its functions and its
    /// `exports` object.
    fn wasm_finish(
        &self,
        instance: wasm_exec::Instance,
        reserved: usize,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let exports: Vec<(String, ExternalKind)> = instance
            .exports()
            .map(|(name, kind)| (name.to_owned(), kind))
            .collect();
        if exports.iter().any(|(_, kind)| *kind != ExternalKind::Func) {
            return Err(self.wasm_refuse(site));
        }
        let realm = self.realm();
        let roots = realm.prototypes()?;
        let data = Rc::new(InstanceData {
            instance: RefCell::new(instance),
            reserved,
        });
        let instance_cell =
            realm.new_wasm_cell(Some(Slot::Instance(Rc::clone(&data))), Some(roots.object))?;
        let exports_cell = realm.new_wasm_cell(Some(Slot::Exports), None)?;
        let mut by_index: Vec<(u32, ObjectRef)> = Vec::new();
        for (name, _) in &exports {
            let (index, params, results) = {
                let guard = data.instance.borrow();
                let index = guard.function_index(name).ok_or(Error::Heap)?;
                let ty = guard.function_type(name).ok_or(Error::Heap)?;
                (index, ty.params.clone(), ty.results.clone())
            };
            let function = match by_index.iter().find(|(known, _)| *known == index) {
                Some((_, cell)) => cell.clone(),
                None => {
                    let function = Rc::new(FunctionData {
                        instance: Rc::clone(&data),
                        export: name.clone(),
                        index,
                        params,
                        results,
                    });
                    let cell =
                        realm.new_wasm_cell(Some(Slot::Function(function)), Some(roots.object))?;
                    realm.hold(&cell, &instance_cell)?;
                    by_index.push((index, cell.clone()));
                    cell
                }
            };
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
        realm.hold(&instance_cell, &exports_cell)?;
        Ok(R::Object(instance_cell))
    }

    /// Converts an argument for a parameter of type `ty`, as the engine does
    /// before it enters the function.
    fn wasm_argument(
        &self,
        value: &R,
        ty: ValueType,
        site: Site<'_>,
    ) -> Result<wasm_exec::Value, Error> {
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
            _ => Err(self.wasm_refuse(site)),
        }
    }

    /// Calls an exported function.
    pub(crate) fn call_wasm_function(
        &self,
        function: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(function) = function.wasm_function() else {
            return Err(self.wasm_refuse(site));
        };
        let mut values = Vec::with_capacity(function.params.len());
        for (position, &ty) in function.params.iter().enumerate() {
            let value = args.get(position).unwrap_or(&UNDEFINED);
            values.push(self.wasm_argument(value, ty, site)?);
        }
        if function.results.iter().any(|ty| {
            !matches!(
                ty,
                ValueType::I32 | ValueType::I64 | ValueType::F32 | ValueType::F64
            )
        }) {
            return Err(self.wasm_refuse(site));
        }
        let realm = self.realm();
        let Ok(mut instance) = function.instance.instance.try_borrow_mut() else {
            return Err(self.wasm_refuse(site));
        };
        instance.set_fuel(realm.wasm.fuel());
        let outcome = instance.call(&function.export, &values);
        realm.wasm.fuel.set(Some(instance.fuel_left()));
        drop(instance);
        let results = match outcome {
            Ok(results) => results,
            Err(CallError::Trap(trap)) => return Err(self.wasm_trap(trap, site)),
            Err(_) => return Err(self.wasm_refuse(site)),
        };
        let numbers: Vec<R> = results
            .into_iter()
            .map(|value| match value {
                wasm_exec::Value::I32(v) => Word::from_number_purified(f64::from(v)).into(),
                wasm_exec::Value::I64(v) => {
                    crate::interpreter::bigint::make(crate::bigint::BigInt::from_i64(v))
                }
                wasm_exec::Value::F32(v) => Word::from_number_purified(f64::from(v)).into(),
                wasm_exec::Value::F64(v) => Word::from_number_purified(v).into(),
                _ => UNDEFINED,
            })
            .collect();
        match numbers.len() {
            0 => Ok(UNDEFINED),
            1 => Ok(numbers.into_iter().next().unwrap_or(UNDEFINED)),
            _ => self.array(numbers),
        }
    }
}

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

/// `ToNumber` for an argument. Only conversions that run no script code are
/// available.
fn typed_number(value: &R) -> Result<f64, Error> {
    super::typed::element_number(value)
}
