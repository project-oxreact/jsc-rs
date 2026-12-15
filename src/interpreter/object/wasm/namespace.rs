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
//! `new WebAssembly.Module(...)` and the rest) keep their direct paths, except
//! the three functions of `WebAssembly.Module`, which are only ever called as
//! the function objects they are. This module makes the functions values: the
//! namespace object of the global, its constructors with their prototype
//! objects, `validate`, `compile`, `instantiate` and those three functions. Each is a
//! function object of the realm that owns it, so a call through
//! `call`, `apply`, spread or `Reflect` runs in that realm, and its results,
//! promises and exceptions are made there.
//!
//! The modules, instances, memories, tables and globals the constructors make
//! take the prototype of their constructor (or of `new.target`), so
//! `instanceof` and `constructor` work. The prototypes of memories and tables
//! hold the engine's members as properties, in its order: methods are function
//! objects, `buffer` and `length` are accessors whose getters the interpreter
//! runs with the object the property was read from.

use super::builtins::StringBuiltin;
use super::*;
use crate::interpreter::object::prototypes::Prototypes;
use crate::wasm::Feature;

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
    Tag,
    TagCheck,
    Exception,
    ExceptionIs,
    ExceptionGetArg,
    ExceptionStack,
    GetJSTag,
    ModuleImports,
    ModuleExports,
    ModuleCustomSections,
    /// The argument checks of `Module.customSections` that come before the
    /// name is converted, which only the frame of that function runs.
    ModuleCheck,
    /// `WebAssembly.Memory.prototype.grow`.
    MemoryMode,
    MemoryType,
    TableType,
    GlobalType,
    TagType,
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
    /// The `get exports` accessor of `WebAssembly.Instance.prototype`.
    InstanceExports,
    /// A `wasm:js-string` builtin, which only an import reaches.
    String(StringBuiltin),
    /// `WebAssembly.promising`.
    Promising,
    /// A function `promising` made.
    Promised,
    /// `new WebAssembly.Suspending`.
    Suspending,
    /// The function of the import binding of a `Suspending` object.
    SuspendingCall,
}

impl WasmFunction {
    /// The function's own `length`, which the engine gives these.
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::String(builtin) => builtin.params(),
            Self::Promising | Self::SuspendingCall => 0,
            Self::Exception
            | Self::ExceptionGetArg
            | Self::ModuleCustomSections
            | Self::ModuleCheck => 2,
            Self::MemoryType | Self::TableType | Self::GlobalType | Self::TagType => 0,
            Self::GetJSTag
            | Self::ExceptionStack
            | Self::MemoryBuffer
            | Self::MemoryToFixedLengthBuffer
            | Self::MemoryToResizableBuffer
            | Self::TableLength
            | Self::GlobalValueOf
            | Self::GlobalGetValue
            | Self::InstanceExports => 0,
            _ => 1,
        }
    }

    /// Whether this is the function of an accessor property, which the
    /// interpreter runs when the property is read or written.
    pub(crate) fn is_accessor(self) -> bool {
        matches!(
            self,
            Self::GetJSTag
                | Self::ExceptionStack
                | Self::MemoryBuffer
                | Self::TableLength
                | Self::GlobalGetValue
                | Self::GlobalSetValue
                | Self::InstanceExports
        )
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::String(builtin) => builtin.name(),
            Self::Promising => "promising",
            Self::Promised => "WebAssembly.promising",
            Self::Suspending => "WebAssembly.Suspending",
            Self::SuspendingCall => "WebAssembly.Suspending",
            Self::Validate => "validate",
            Self::Compile => "compile",
            Self::Instantiate => "instantiate",
            Self::Module => "Module",
            Self::Instance => "Instance",
            Self::Memory => "Memory",
            Self::Table => "Table",
            Self::Global => "Global",
            Self::Tag | Self::TagCheck => "Tag",
            Self::Exception => "Exception",
            Self::ExceptionIs => "is",
            Self::ExceptionGetArg => "getArg",
            Self::ExceptionStack => "get stack",
            Self::GetJSTag => "get JSTag",
            Self::ModuleImports => "imports",
            Self::ModuleExports => "exports",
            Self::ModuleCustomSections | Self::ModuleCheck => "customSections",
            Self::MemoryType | Self::TableType | Self::GlobalType | Self::TagType => "type",
            Self::MemoryMode => "WebAssemblyMemoryMode",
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
            Self::InstanceExports => "get exports",
        }
    }

    /// Whether `new` can call it, which is what `IsConstructor` says of the
    /// function object.
    pub(crate) fn is_constructor(self) -> bool {
        matches!(
            self,
            Self::Module
                | Self::Instance
                | Self::Memory
                | Self::Table
                | Self::Global
                | Self::Tag
                | Self::Exception
                | Self::Suspending
        )
    }
}

/// The functions that have objects of their own, in the order of
/// [`Roots::functions`].
const FUNCTIONS: [WasmFunction; 10] = [
    WasmFunction::Validate,
    WasmFunction::Compile,
    WasmFunction::Instantiate,
    WasmFunction::Module,
    WasmFunction::Instance,
    WasmFunction::Memory,
    WasmFunction::Table,
    WasmFunction::Global,
    WasmFunction::Tag,
    WasmFunction::Exception,
];

/// The objects every global with the namespace keeps: the prototype each kind
/// of cell has.
#[derive(Clone, Copy)]
pub(in crate::interpreter::object) struct Roots {
    /// The namespace object and the function objects it started with, which
    /// the direct paths of the compiler check are still where they were. The
    /// functions of `Module` are not among them: they have no direct path.
    namespace: Value,
    functions: [Value; FUNCTIONS.len()],
    /// The builtins, in [`StringBuiltin::ALL`]'s order.
    pub(super) strings: [Value; StringBuiltin::ALL.len()],
    pub(in crate::interpreter::object) module: Value,
    pub(in crate::interpreter::object) instance: Value,
    pub(in crate::interpreter::object) memory: Value,
    pub(in crate::interpreter::object) table: Value,
    pub(in crate::interpreter::object) global: Value,
    tag: Value,
    exception: Value,
    pub(super) suspending: Value,
    pub(super) js_tag: Value,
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
            self.tag,
            self.exception,
            self.suspending,
            self.js_tag,
        ]
        .into_iter()
        .chain(self.functions)
        .chain(self.strings)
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
    Tag,
    Exception,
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
            CellKind::Tag => roots.tag,
            CellKind::Exception => roots.exception,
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
        // tag of what it makes, in the engine's order.
        let prototype = |constructor: Value, tag: &str, object: Value| {
            space.define_own_property(
                constructor,
                &"prototype".into(),
                &Descriptor::data(Some(object), Some(false), Some(false), Some(false)),
            )?;
            define(object, "constructor", constructor, false)?;
            self.define_tag(object, tag)?;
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
            space.new_object(Some(roots.object))?,
        )?;
        let instance = function(WasmFunction::Instance)?;
        let instance_object = space.new_object(Some(roots.object))?;
        accessor(
            instance_object,
            "exports",
            function(WasmFunction::InstanceExports)?,
            None,
        )?;
        let instance_prototype = prototype(instance, "WebAssembly.Instance", instance_object)?;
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
            let method = function(kind)?;
            if Feature::MemoryToBufferApis.enabled() {
                define(memory_object, kind.name(), method, true)?;
            }
        }
        let memory_prototype = prototype(memory, "WebAssembly.Memory", memory_object)?;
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
        let table_prototype = prototype(table, "WebAssembly.Table", table_object)?;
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
        let global_prototype = prototype(global, "WebAssembly.Global", global_object)?;

        let tag = function(WasmFunction::Tag)?;
        let tag_object = space.new_object(Some(roots.object))?;
        let tag_prototype = prototype(tag, "WebAssembly.Tag", tag_object)?;
        if Feature::JsTypes.enabled() {
            for (object, kind) in [
                (memory_object, WasmFunction::MemoryType),
                (table_object, WasmFunction::TableType),
                (global_object, WasmFunction::GlobalType),
                (tag_object, WasmFunction::TagType),
            ] {
                define(object, "type", function(kind)?, true)?;
            }
        }
        let js_tag = space.new_object(Some(tag_prototype))?;
        self.wasm.insert(
            js_tag,
            Slot::Tag(Rc::new(TagData {
                signature: None,
                params: vec![ValueType::Ref(RefType::ExternRef)],
                declared: vec![crate::wasm_module::ValType::ExternRef],
                js: true,
            })),
        );
        let exception = function(WasmFunction::Exception)?;
        let exception_object = space.new_object(Some(roots.object))?;
        for kind in [WasmFunction::ExceptionGetArg, WasmFunction::ExceptionIs] {
            define(exception_object, kind.name(), function(kind)?, true)?;
        }
        accessor(
            exception_object,
            "stack",
            function(WasmFunction::ExceptionStack)?,
            None,
        )?;
        let exception_prototype = prototype(exception, "WebAssembly.Exception", exception_object)?;
        // The order of the engine's own listing.
        let wasm_error = |index: usize| roots.error_constructors[ERROR_NAMES.len() + index];
        define(namespace, "CompileError", wasm_error(0), false)?;
        define(namespace, "Exception", exception, false)?;
        define(namespace, "Global", global, false)?;
        define(namespace, "Instance", instance, false)?;
        define(namespace, "LinkError", wasm_error(1), false)?;
        define(namespace, "Memory", memory, false)?;
        define(namespace, "Module", module, false)?;
        define(namespace, "RuntimeError", wasm_error(2), false)?;
        define(namespace, "Table", table, false)?;
        define(namespace, "Tag", tag, false)?;
        for kind in [
            WasmFunction::Compile,
            WasmFunction::Instantiate,
            WasmFunction::Validate,
        ] {
            define(namespace, kind.name(), function(kind)?, true)?;
        }
        accessor(namespace, "JSTag", function(WasmFunction::GetJSTag)?, None)?;
        // A prototype with no tag, as the engine's.
        let suspending_prototype = space.new_object(Some(roots.object))?;
        let suspending = function(WasmFunction::Suspending)?;
        space.define_own_property(
            suspending,
            &"prototype".into(),
            &Descriptor::data(
                Some(suspending_prototype),
                Some(false),
                Some(false),
                Some(false),
            ),
        )?;
        define(suspending_prototype, "constructor", suspending, false)?;
        let promising = function(WasmFunction::Promising)?;
        if Feature::PromiseIntegration.enabled() {
            define(namespace, "promising", promising, true)?;
            define(namespace, "Suspending", suspending, false)?;
            define(namespace, "SuspendError", wasm_error(3), false)?;
        }
        space.define_own_property(
            roots.global,
            &"WebAssembly".into(),
            &Descriptor::data(Some(namespace), Some(true), Some(false), Some(true)),
        )?;
        define(
            roots.global,
            "WebAssemblyMemoryMode",
            make(WasmFunction::MemoryMode)?,
            false,
        )?;
        let namespace_keys = space.own_keys(namespace)?;
        self.globals
            .register_namespace(namespace, Some(namespace_keys.into_iter().collect()));
        let mut functions = [Value::NULL; FUNCTIONS.len()];
        for (slot, kind) in functions.iter_mut().zip(FUNCTIONS) {
            *slot = made
                .iter()
                .find(|(known, _)| *known == kind)
                .map(|(_, value)| *value)
                .ok_or(ObjError::NotAnObject)?;
        }
        let mut strings = [Value::NULL; StringBuiltin::ALL.len()];
        for (slot, builtin) in strings.iter_mut().zip(StringBuiltin::ALL) {
            *slot = make(WasmFunction::String(builtin))?;
        }
        Ok(Roots {
            namespace,
            functions,
            strings,
            module: module_prototype,
            instance: instance_prototype,
            memory: memory_prototype,
            table: table_prototype,
            global: global_prototype,
            tag: tag_prototype,
            suspending: suspending_prototype,
            js_tag,
            exception: exception_prototype,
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
        holds(wasm.namespace, function.name(), original(function))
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
        // A `prototype` of `new.target` that is an accessor, or is behind a
        // proxy, is read by the frame before the constructor runs.
        if construct
            && function.is_constructor()
            && function != WasmFunction::Suspending
            && let Some(target @ R::Object(_)) = new_target
            && matches!(
                self.realm().read_property(target, &R::text("prototype")),
                Err(Error::Accessor(_))
            )
        {
            return Ok(self.wasm_construct_from(function, this, args, target));
        }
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
            WasmFunction::Tag if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Tag))?,
            WasmFunction::Exception if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Exception))?,
            WasmFunction::Global if construct => self
                .realm()
                .derived_prototype(new_target, |p| p.wasm_prototype(CellKind::Global))?,
            _ => None,
        };
        let value = match function {
            WasmFunction::Validate
            | WasmFunction::Compile
            | WasmFunction::Instantiate
            | WasmFunction::Module => {
                self.wasm_waiting_call(function, this, args, construct, site)?
            }
            WasmFunction::String(builtin) => {
                self.wasm_not_constructor(construct, site)?;
                self.wasm_string_builtin(builtin, args, site)?
            }
            WasmFunction::Instance => self.construct_wasm_instance(args, construct, site)?,
            WasmFunction::Memory | WasmFunction::Table | WasmFunction::Global => {
                self.wasm_waiting_call(function, this, args, construct, site)?
            }
            WasmFunction::TagCheck => {
                self.tag_type(this, site)?;
                this.clone()
            }
            WasmFunction::GetJSTag => self
                .realm()
                .load(self.realm().prototypes()?.wasm.ok_or(Error::Heap)?.js_tag)?,
            WasmFunction::Tag
            | WasmFunction::Exception
            | WasmFunction::ExceptionIs
            | WasmFunction::ExceptionStack
            | WasmFunction::ExceptionGetArg => {
                self.wasm_exception_api(function, this, args, construct, site)?
            }
            WasmFunction::MemoryType
            | WasmFunction::TableType
            | WasmFunction::GlobalType
            | WasmFunction::TagType => {
                self.wasm_type_descriptor(function, this, construct, site)?
            }
            WasmFunction::MemoryMode => {
                self.wasm_not_constructor(construct, site)?;
                match args.first().and_then(|v| v.object().ok()).and_then(ObjectRef::wasm_slot) {
                    // Rust checks ranges explicitly and never installs signal handlers.
                    Some(Slot::Memory(_) | Slot::Instance(_)) => R::text("BoundsChecking"),
                    _ => return Err(self.throw_type_error("WebAssemblyMemoryMode expects either a WebAssembly.Memory or WebAssembly.Instance", site)),
                }
            }
            WasmFunction::ModuleImports => self.wasm_module_imports(args, construct, site)?,
            WasmFunction::ModuleExports => self.wasm_module_exports(args, construct, site)?,
            WasmFunction::ModuleCustomSections => {
                self.wasm_module_custom_sections(args, construct, site)?
            }
            WasmFunction::ModuleCheck => self.wasm_module_check(args, construct, site)?,
            WasmFunction::MemoryGrow
            | WasmFunction::MemoryBuffer
            | WasmFunction::MemoryToFixedLengthBuffer
            | WasmFunction::MemoryToResizableBuffer
            | WasmFunction::TableLength
            | WasmFunction::TableGrow
            | WasmFunction::TableGet
            | WasmFunction::TableSet => {
                self.wasm_waiting_call(function, this, args, construct, site)?
            }
            WasmFunction::GlobalValueOf
            | WasmFunction::GlobalGetValue
            | WasmFunction::GlobalSetValue
            | WasmFunction::GlobalSetCheck => {
                self.wasm_global_function(function, this, args, construct, site)?
            }
            WasmFunction::InstanceExports => self.wasm_instance_function(this, construct, site)?,
            WasmFunction::Promising
            | WasmFunction::Promised
            | WasmFunction::Suspending
            | WasmFunction::SuspendingCall => {
                self.wasm_promise_function(function, this, args, construct, site)?
            }
        };
        self.wasm_derive(derived, &value)?;
        Ok(value)
    }

    /// Gives what a constructor made, or is still making, the prototype
    /// `new.target` names.
    pub(super) fn wasm_derive(&self, derived: Option<ObjectRef>, value: &R) -> Result<(), Error> {
        let mut pending = self.realm().wasm.pending.borrow_mut();
        if let Some(WasmWork::Exception(work)) = pending.as_mut() {
            work.prototype = derived;
        } else if let Some(WasmWork::Construct(work)) = pending.as_mut() {
            work.prototype = derived;
        } else if let Some(WasmWork::Imports(reads)) = pending.as_mut() {
            reads.prototype = derived;
        } else if let (Some(prototype), R::Object(cell)) = (derived, value) {
            self.realm()
                .space
                .set_prototype_of(cell.0.id, Some(prototype.identity()))
                .map_err(|_| Error::Heap)?;
        }
        Ok(())
    }

    /// The intrinsic prototype of what `function` constructs, for a
    /// `new.target` whose `prototype` is no object.
    pub(super) fn wasm_default_prototype(
        &self,
        function: WasmFunction,
        target: &R,
    ) -> Result<ObjectRef, Error> {
        let kind = match function {
            WasmFunction::Module => CellKind::Module,
            WasmFunction::Instance => CellKind::Instance,
            WasmFunction::Memory => CellKind::Memory,
            WasmFunction::Table => CellKind::Table,
            WasmFunction::Tag => CellKind::Tag,
            WasmFunction::Exception => CellKind::Exception,
            _ => CellKind::Global,
        };
        let realm = self.realm();
        realm.root(realm.constructor_roots(target)?.wasm_prototype(kind))
    }
}
