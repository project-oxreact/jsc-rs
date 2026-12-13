// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The shape of the namespace object (which members it has, their attributes,
// the `length` and `name` of its functions, and the prototype objects of its
// constructors) is adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/wasm/js/JSWebAssembly.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyModuleConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyModulePrototype.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyInstanceConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyInstancePrototype.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyMemoryConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyMemoryPrototype.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyTableConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyTablePrototype.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyGlobalConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyGlobalPrototype.cpp
//
// They are covered by:
//
// Copyright (C) 2016-2021 Apple Inc. All rights reserved.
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

//! The `WebAssembly` namespace as a real object of each global.
//!
//! The calls the compiler can resolve by name (`WebAssembly.validate(...)`,
//! `new WebAssembly.Module(...)` and the rest) keep their direct paths. This
//! module makes the same functions values: the namespace object of the global,
//! its constructors with their prototype objects, `validate`, `compile`,
//! `instantiate` and the three functions of `WebAssembly.Module`. Each is a
//! function object of the realm that owns it, so a call through
//! `call`, `apply`, spread or `Reflect` runs in that realm, and its results,
//! promises and exceptions are made there.
//!
//! The modules, instances, memories, tables and globals the constructors make
//! take the prototype of their constructor (or of `new.target`), so
//! `instanceof` and `constructor` work. The prototypes of memories and tables
//! hold the engine's members as properties, in its order: methods are function
//! objects, `buffer` and `length` are accessors whose getters the interpreter
//! runs with the object the property was read from. What the namespace and the
//! other prototypes have that this engine does not model is listed in
//! [`ABSENT`] and [`prototype_members`]: reading one is refused rather than
//! answered as missing.

use super::*;
use crate::interpreter::object::prototypes::Prototypes;

/// A function of the namespace, as a function object's behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WasmFunction {
    Validate,
    Compile,
    Instantiate,
    Module,
    Instance,
    Memory,
    Table,
    Global,
    ModuleImports,
    ModuleExports,
    ModuleCustomSections,
    /// The argument checks of `Module.customSections` that come before the
    /// name is converted, which only the frame of that function runs.
    ModuleCheck,
    /// `WebAssembly.Memory.prototype.grow`.
    MemoryGrow,
    /// The `get buffer` accessor of `WebAssembly.Memory.prototype`.
    MemoryBuffer,
    MemoryToFixedLengthBuffer,
    MemoryToResizableBuffer,
    /// The `get length` accessor of `WebAssembly.Table.prototype`.
    TableLength,
    TableGrow,
    TableGet,
    TableSet,
    /// `WebAssembly.Global.prototype.valueOf`.
    GlobalValueOf,
    /// The `get value` accessor of `WebAssembly.Global.prototype`.
    GlobalGetValue,
    /// The `set value` accessor of `WebAssembly.Global.prototype`.
    GlobalSetValue,
    /// The checks of the setter that come before the value is converted,
    /// which only the frame of the setter runs.
    GlobalSetCheck,
}

impl WasmFunction {
    /// The function's own `length`, which the engine gives these.
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::ModuleCustomSections | Self::ModuleCheck => 2,
            Self::MemoryBuffer
            | Self::MemoryToFixedLengthBuffer
            | Self::MemoryToResizableBuffer
            | Self::TableLength
            | Self::GlobalValueOf
            | Self::GlobalGetValue => 0,
            _ => 1,
        }
    }

    /// Whether this is the function of an accessor property, which the
    /// interpreter runs when the property is read or written.
    pub(crate) fn is_accessor(self) -> bool {
        matches!(
            self,
            Self::MemoryBuffer | Self::TableLength | Self::GlobalGetValue | Self::GlobalSetValue
        )
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Validate => "validate",
            Self::Compile => "compile",
            Self::Instantiate => "instantiate",
            Self::Module => "Module",
            Self::Instance => "Instance",
            Self::Memory => "Memory",
            Self::Table => "Table",
            Self::Global => "Global",
            Self::ModuleImports => "imports",
            Self::ModuleExports => "exports",
            Self::ModuleCustomSections | Self::ModuleCheck => "customSections",
            Self::MemoryGrow => "grow",
            Self::MemoryBuffer => "get buffer",
            Self::MemoryToFixedLengthBuffer => "toFixedLengthBuffer",
            Self::MemoryToResizableBuffer => "toResizableBuffer",
            Self::TableLength => "get length",
            Self::TableGrow => "grow",
            Self::TableGet => "get",
            Self::TableSet => "set",
            Self::GlobalValueOf => "valueOf",
            Self::GlobalGetValue => "get value",
            Self::GlobalSetValue | Self::GlobalSetCheck => "set value",
        }
    }

    /// Whether `new` can call it, which is what `IsConstructor` says of the
    /// function object.
    pub(crate) fn is_constructor(self) -> bool {
        matches!(
            self,
            Self::Module | Self::Instance | Self::Memory | Self::Table | Self::Global
        )
    }
}

/// The functions that have objects of their own, in the order of
/// [`Roots::functions`].
const FUNCTIONS: [WasmFunction; 11] = [
    WasmFunction::Validate,
    WasmFunction::Compile,
    WasmFunction::Instantiate,
    WasmFunction::Module,
    WasmFunction::Instance,
    WasmFunction::Memory,
    WasmFunction::Table,
    WasmFunction::Global,
    WasmFunction::ModuleImports,
    WasmFunction::ModuleExports,
    WasmFunction::ModuleCustomSections,
];

/// The names of the namespace in the engine that this engine has no value
/// for.
const ABSENT: [&str; 6] = [
    "Exception",
    "Tag",
    "JSTag",
    "promising",
    "Suspending",
    "SuspendError",
];

/// What the prototype of each constructor has beyond what this engine
/// installs: the names its instances answer themselves.
fn prototype_members(kind: Prototype) -> &'static [&'static str] {
    match kind {
        Prototype::Instance => &["exports"],
    }
}

/// A prototype object of the constructors that have members this engine
/// answers on the objects themselves.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::interpreter::object) enum Prototype {
    Instance,
}

/// The objects every global with the namespace keeps: the prototype each kind
/// of cell has.
#[derive(Clone, Copy)]
pub(in crate::interpreter::object) struct Roots {
    /// The namespace object and the function objects it started with, which
    /// the direct paths of the compiler check are still where they were.
    namespace: Value,
    functions: [Value; FUNCTIONS.len()],
    pub(in crate::interpreter::object) module: Value,
    pub(in crate::interpreter::object) instance: Value,
    pub(in crate::interpreter::object) memory: Value,
    pub(in crate::interpreter::object) table: Value,
    pub(in crate::interpreter::object) global: Value,
}

impl Roots {
    pub(in crate::interpreter::object) fn values(self) -> impl Iterator<Item = Value> {
        [
            self.namespace,
            self.module,
            self.instance,
            self.memory,
            self.table,
            self.global,
        ]
        .into_iter()
        .chain(self.functions)
    }
}

/// Which cell a prototype is for.
#[derive(Clone, Copy)]
pub(in crate::interpreter::object) enum CellKind {
    Module,
    Instance,
    Memory,
    Table,
    Global,
}

impl Prototypes {
    /// The prototype of a new cell of `kind`: the one of the constructors, or
    /// `Object.prototype` where the global has no namespace.
    pub(in crate::interpreter::object) fn wasm_prototype(&self, kind: CellKind) -> Value {
        let Some(roots) = self.wasm else {
            return self.object;
        };
        match kind {
            CellKind::Module => roots.module,
            CellKind::Instance => roots.instance,
            CellKind::Memory => roots.memory,
            CellKind::Table => roots.table,
            CellKind::Global => roots.global,
        }
    }
}

impl Realm {
    /// Makes the namespace object of a global and defines it as the global's
    /// `WebAssembly`.
    pub(in crate::interpreter::object) fn install_wasm_namespace(
        self: &Rc<Self>,
        roots: &Prototypes,
    ) -> Result<Roots, ObjError> {
        let space = &self.space;
        let define = |owner: Value, key: &str, value: Value, enumerable: bool| {
            space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(true), Some(enumerable), Some(true)),
            )
        };
        let make = |kind: WasmFunction| {
            self.dynamic_intrinsic(
                roots.function_prototype,
                kind.name(),
                HostConstructor::Wasm(kind),
            )
        };
        let namespace = space.new_object(Some(roots.object))?;
        self.define_tag(namespace, "WebAssembly")?;
        self.wasm.insert(namespace, Slot::Namespace);

        // A prototype object holds its members, then `constructor` and the
        // tag of what it makes, in the engine's order; `kind` says which Slot
        // answers for the members this engine does not install.
        let prototype = |constructor: Value, tag: &str, kind: Option<Prototype>, object: Value| {
            space.define_own_property(
                constructor,
                &"prototype".into(),
                &Descriptor::data(Some(object), Some(false), Some(false), Some(false)),
            )?;
            define(object, "constructor", constructor, false)?;
            self.define_tag(object, tag)?;
            if let Some(kind) = kind {
                self.wasm.insert(object, Slot::Prototype(kind));
            }
            Ok::<_, ObjError>(object)
        };
        // An accessor property of a prototype: function objects for the
        // getter and, for a global's `value`, the setter.
        let accessor = |owner: Value, key: &str, getter: Value, setter: Option<Value>| {
            space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::accessor(Some(getter), setter, Some(true), Some(true)),
            )
        };

        let mut made = Vec::new();
        let mut function = |kind: WasmFunction| {
            let value = make(kind)?;
            made.push((kind, value));
            Ok::<_, ObjError>(value)
        };
        let module = function(WasmFunction::Module)?;
        // The engine lists the functions of `Module` before its `length`.
        for key in ["length", "name"] {
            space.delete(module, &key.into())?;
        }
        for kind in [
            WasmFunction::ModuleCustomSections,
            WasmFunction::ModuleImports,
            WasmFunction::ModuleExports,
        ] {
            define(module, kind.name(), function(kind)?, true)?;
        }
        for (key, text) in [("length", None), ("name", Some("Module"))] {
            let value = match text {
                Some(text) => self
                    .store(R::text(text))
                    .map_err(|_| ObjError::NotAnObject)?,
                None => Value::number(1.0),
            };
            space.define_own_property(
                module,
                &key.into(),
                &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
            )?;
        }
        let module_prototype = prototype(
            module,
            "WebAssembly.Module",
            None,
            space.new_object(Some(roots.object))?,
        )?;
        let instance = function(WasmFunction::Instance)?;
        let instance_prototype = prototype(
            instance,
            "WebAssembly.Instance",
            Some(Prototype::Instance),
            space.new_object(Some(roots.object))?,
        )?;
        let memory = function(WasmFunction::Memory)?;
        let memory_object = space.new_object(Some(roots.object))?;
        define(
            memory_object,
            "grow",
            function(WasmFunction::MemoryGrow)?,
            true,
        )?;
        accessor(
            memory_object,
            "buffer",
            function(WasmFunction::MemoryBuffer)?,
            None,
        )?;
        for kind in [
            WasmFunction::MemoryToFixedLengthBuffer,
            WasmFunction::MemoryToResizableBuffer,
        ] {
            define(memory_object, kind.name(), function(kind)?, true)?;
        }
        let memory_prototype = prototype(memory, "WebAssembly.Memory", None, memory_object)?;
        let table = function(WasmFunction::Table)?;
        let table_object = space.new_object(Some(roots.object))?;
        accessor(
            table_object,
            "length",
            function(WasmFunction::TableLength)?,
            None,
        )?;
        for kind in [
            WasmFunction::TableGrow,
            WasmFunction::TableGet,
            WasmFunction::TableSet,
        ] {
            define(table_object, kind.name(), function(kind)?, true)?;
        }
        let table_prototype = prototype(table, "WebAssembly.Table", None, table_object)?;
        let global = function(WasmFunction::Global)?;
        let global_object = space.new_object(Some(roots.object))?;
        define(
            global_object,
            "valueOf",
            function(WasmFunction::GlobalValueOf)?,
            true,
        )?;
        let getter = function(WasmFunction::GlobalGetValue)?;
        let setter = function(WasmFunction::GlobalSetValue)?;
        accessor(global_object, "value", getter, Some(setter))?;
        let global_prototype = prototype(global, "WebAssembly.Global", None, global_object)?;

        // The order of the engine's own listing.
        let wasm_error = |index: usize| roots.error_constructors[ERROR_NAMES.len() + index];
        define(namespace, "CompileError", wasm_error(0), false)?;
        define(namespace, "Global", global, false)?;
        define(namespace, "Instance", instance, false)?;
        define(namespace, "LinkError", wasm_error(1), false)?;
        define(namespace, "Memory", memory, false)?;
        define(namespace, "Module", module, false)?;
        define(namespace, "RuntimeError", wasm_error(2), false)?;
        define(namespace, "Table", table, false)?;
        for kind in [
            WasmFunction::Compile,
            WasmFunction::Instantiate,
            WasmFunction::Validate,
        ] {
            define(namespace, kind.name(), function(kind)?, true)?;
        }
        space.define_own_property(
            roots.global,
            &"WebAssembly".into(),
            &Descriptor::data(Some(namespace), Some(true), Some(false), Some(true)),
        )?;
        let mut functions = [Value::NULL; FUNCTIONS.len()];
        for (slot, kind) in functions.iter_mut().zip(FUNCTIONS) {
            *slot = made
                .iter()
                .find(|(known, _)| *known == kind)
                .map(|(_, value)| *value)
                .ok_or(ObjError::NotAnObject)?;
        }
        Ok(Roots {
            namespace,
            functions,
            module: module_prototype,
            instance: instance_prototype,
            memory: memory_prototype,
            table: table_prototype,
            global: global_prototype,
        })
    }
}

impl Realm {
    /// Whether `value` is a function object that runs `function`, in this
    /// realm or another.
    pub(in crate::interpreter::object) fn is_wasm_host(
        &self,
        value: Value,
        function: WasmFunction,
    ) -> bool {
        matches!(
            self.host_constructors.borrow().get(&value),
            Some(HostConstructor::Wasm(found)) if *found == function
        )
    }

    /// Whether `WebAssembly.<function>` (or `WebAssembly.Module.<function>`)
    /// still names the function the namespace started with. A direct path
    /// runs the engine's function, so it is only taken while that is what a
    /// script reading the name would call.
    pub(in crate::interpreter) fn wasm_direct_intact(
        self: &Rc<Self>,
        function: WasmFunction,
    ) -> Result<bool, Error> {
        let roots = self.prototypes()?;
        let Some(wasm) = roots.wasm else {
            return Ok(true);
        };
        let function = match function {
            WasmFunction::ModuleCheck => WasmFunction::ModuleCustomSections,
            other => other,
        };
        let original = |kind: WasmFunction| {
            FUNCTIONS
                .iter()
                .position(|known| *known == kind)
                .map(|index| wasm.functions[index])
        };
        let holds = |owner: Value, name: &str, expected: Option<Value>| {
            let property = self
                .space
                .get_own_property(owner, &name.into())
                .map_err(|_| Error::Heap)?;
            Ok::<_, Error>(
                expected.is_some()
                    && property.as_ref().and_then(|property| property.value()) == expected.as_ref(),
            )
        };
        if !holds(roots.global, "WebAssembly", Some(wasm.namespace))? {
            return Ok(false);
        }
        match function {
            WasmFunction::ModuleImports
            | WasmFunction::ModuleExports
            | WasmFunction::ModuleCustomSections => {
                let module = original(WasmFunction::Module);
                Ok(holds(wasm.namespace, "Module", module)?
                    && holds(
                        module.ok_or(Error::Heap)?,
                        function.name(),
                        original(function),
                    )?)
            }
            other => holds(wasm.namespace, other.name(), original(other)),
        }
    }
}

impl ObjectRef {
    /// A read the namespace or one of the prototypes answers itself: the
    /// names the engine has there and this engine does not model are
    /// refused, unless the script defined a property of that name.
    pub(super) fn wasm_modelled_read(&self, slot: &Slot, name: &str) -> Result<bool, Error> {
        let listed = match slot {
            Slot::Namespace => ABSENT.contains(&name),
            Slot::Prototype(kind) => prototype_members(*kind).contains(&name),
            _ => false,
        };
        if !listed || self.wasm_is_own(&PropertyKey::from(name))? {
            return Ok(false);
        }
        Ok(true)
    }

    /// The names listed above, for `in`.
    pub(super) fn wasm_modelled_has(slot: &Slot, name: &str) -> bool {
        match slot {
            Slot::Namespace => ABSENT.contains(&name),
            Slot::Prototype(kind) => prototype_members(*kind).contains(&name),
            _ => false,
        }
    }

    /// Whether this is the namespace or a prototype whose list of own
    /// properties is shorter here than in the engine.
    pub(crate) fn wasm_is_partial(&self) -> bool {
        matches!(self.wasm_slot(), Some(Slot::Namespace | Slot::Prototype(_)))
    }
}

impl Runtime<'_> {
    /// Runs the function a direct path of the compiler named, unless the
    /// script has replaced what the name reads since: that function would run
    /// instead, which cannot happen here.
    pub(crate) fn wasm_direct(
        &self,
        function: WasmFunction,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if !self.realm().wasm_direct_intact(function)? {
            return Err(self.unsupported(site));
        }
        self.wasm_function(function, &UNDEFINED, args, construct, None, site)
    }

    /// Runs the function of the namespace `function`, called or constructed
    /// from a function object. `this` is the receiver of a call, which the
    /// functions of the prototypes brand; `new_target` is `new.target` when
    /// it names another constructor than the callee.
    pub(crate) fn wasm_function(
        &self,
        function: WasmFunction,
        this: &R,
        args: &[R],
        construct: bool,
        new_target: Option<&R>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let derived = match function {
            WasmFunction::Module if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Module))?,
            WasmFunction::Instance if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Instance))?,
            WasmFunction::Memory if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Memory))?,
            WasmFunction::Table if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Table))?,
            WasmFunction::Global if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Global))?,
            _ => None,
        };
        let value = match function {
            WasmFunction::Validate => self.wasm_validate(args, construct, site)?,
            WasmFunction::Compile => self.wasm_compile(args, construct, site)?,
            WasmFunction::Instantiate => self.wasm_instantiate_call(args, construct, site)?,
            WasmFunction::Module => self.construct_wasm_module(args, construct, site)?,
            WasmFunction::Instance => self.construct_wasm_instance(args, construct, site)?,
            WasmFunction::Memory => self.construct_wasm_memory(args, construct, site)?,
            WasmFunction::Table => self.construct_wasm_table(args, construct, site)?,
            WasmFunction::Global => self.construct_wasm_global(args, construct, site)?,
            WasmFunction::ModuleImports => self.wasm_module_imports(args, construct, site)?,
            WasmFunction::ModuleExports => self.wasm_module_exports(args, construct, site)?,
            WasmFunction::ModuleCustomSections => {
                self.wasm_module_custom_sections(args, construct, site)?
            }
            WasmFunction::ModuleCheck => self.wasm_module_check(args, construct, site)?,
            WasmFunction::MemoryGrow
            | WasmFunction::MemoryBuffer
            | WasmFunction::MemoryToFixedLengthBuffer
            | WasmFunction::MemoryToResizableBuffer => {
                self.wasm_memory_function(function, this, args, construct, site)?
            }
            WasmFunction::TableLength
            | WasmFunction::TableGrow
            | WasmFunction::TableGet
            | WasmFunction::TableSet => {
                self.wasm_table_function(function, this, args, construct, site)?
            }
            WasmFunction::GlobalValueOf
            | WasmFunction::GlobalGetValue
            | WasmFunction::GlobalSetValue
            | WasmFunction::GlobalSetCheck => {
                self.wasm_global_function(function, this, args, construct, site)?
            }
        };
        if let (Some(prototype), R::Object(cell)) = (derived, &value) {
            let realm = self.realm();
            realm
                .space
                .set_prototype_of(cell.0.id, Some(prototype.identity()))
                .map_err(|_| Error::Heap)?;
        }
        Ok(value)
    }
}
