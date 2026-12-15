// SPDX-License-Identifier: BSD-3-Clause
//! WebAssembly modules imported as ES modules.
//!
//! The linker sees a module record with one import for each name the module
//! takes from another module and one lexical export for each of its exports.
//! When the module is evaluated the compiled body links an instance from the
//! values of those imports, initializes the export bindings and then runs the
//! start function, the order of `WebAssemblyModuleRecord` in the pinned engine.
//! The builtin sets and string constants are those of the engine's
//! `esmIntegrationDefaults`.

use super::builtins::CompileOptions;
use super::*;
use crate::compiler::WasmModuleStep;

/// What the linker needs to know of a module.
pub(crate) struct Shape {
    /// The requested modules, in the order of their first import.
    pub(crate) requests: Vec<String>,
    /// The request and the name of each import linked from a module.
    pub(crate) imports: Vec<(usize, String)>,
    pub(crate) exports: Vec<String>,
}

fn reserved(name: &str) -> bool {
    name.starts_with("wasm:") || name.starts_with("wasm-js:")
}

/// Checks the bytes of a module that is imported, giving the class and the
/// message of the error it is rejected with.
pub(crate) fn shape(bytes: &[u8]) -> Result<Shape, (&'static str, String)> {
    let compile = |message: String| ("CompileError", message);
    if bytes.len() > MAX_MODULE_BYTES {
        return Err(compile("Out of memory".to_owned()));
    }
    wasm_validate::validate(bytes).map_err(|error| compile(error.to_string()))?;
    let parsed = wasm_module::parse(bytes).map_err(|error| compile(error.to_string()))?;
    let options = CompileOptions::esm();
    if let Some(message) = options.check(&parsed) {
        return Err(compile(message));
    }
    let mut shape = Shape {
        requests: Vec::new(),
        imports: Vec::new(),
        exports: Vec::new(),
    };
    let mut requests = std::collections::HashMap::new();
    for import in &parsed.imports {
        if options.provides(import.module, import.name).is_some() {
            continue;
        }
        if import.module.starts_with("wasm-js:") {
            let message = format!("Import module '{}' is reserved", import.module);
            return Err(("LinkError", message));
        }
        if reserved(import.name) {
            let message = format!("Import name '{}' is reserved", import.name);
            return Err(("LinkError", message));
        }
        let request = *requests.entry(import.module).or_insert_with(|| {
            shape.requests.push(import.module.to_owned());
            shape.requests.len() - 1
        });
        shape.imports.push((request, import.name.to_owned()));
    }
    for export in &parsed.exports {
        if reserved(export.name) {
            let message = format!("Export name '{}' is reserved", export.name);
            return Err(("LinkError", message));
        }
        shape.exports.push(export.name.to_owned());
    }
    Ok(shape)
}

impl Runtime<'_> {
    /// One step of the evaluation of an imported module. See
    /// [`WasmModuleStep`] for the arguments of each.
    pub(crate) fn wasm_module_step(
        &self,
        step: WasmModuleStep,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        match step {
            WasmModuleStep::Read => {
                let cell = args.first().ok_or(Error::Heap)?.object()?;
                // As the engine falls back to the exports of a module for an
                // export that has no script value.
                for name in ["value", EXPORT_OBJECT] {
                    if let Some(value) = self.wasm_own(cell, name)? {
                        return Ok(value);
                    }
                }
                Ok(UNDEFINED)
            }
            WasmModuleStep::Link => self.wasm_module_link(args, site),
            WasmModuleStep::Bind => self.wasm_module_bind(args, site),
            WasmModuleStep::Start => {
                let realm = self.realm();
                let at = args
                    .first()
                    .and_then(|value| value.object().ok())
                    .ok_or(Error::Heap)?
                    .identity();
                let mut starts = realm.wasm.module_starts.borrow_mut();
                if let Some(index) = starts.iter().position(|(known, _)| *known == at) {
                    let (_, work) = starts.swap_remove(index);
                    realm.wasm.pending.replace(Some(work));
                }
                Ok(UNDEFINED)
            }
        }
    }

    /// The instance of the bytes in `args[0]`, one byte a code unit, with the
    /// values of its linked imports in the arguments after it.
    fn wasm_module_link(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let (bytes, values) = args.split_first().ok_or(Error::Heap)?;
        let length = bytes.string_len().ok_or(Error::Heap)?;
        self.wasm_charge(length as u64, site)?;
        let bytes: Vec<u8> = self
            .wasm_text_units(bytes, MAX_MODULE_BYTES, site)?
            .iter()
            .map(|&unit| unit as u8)
            .collect();
        let module = self.wasm_compile_module(bytes, CompileOptions::esm(), site)?;
        let Some(Slot::Module(data)) = module.wasm_slot() else {
            return Err(Error::Heap);
        };
        let instance = self.wasm_link_supplied(data, values.to_vec(), site);
        realm.extern_settle();
        let instance = instance?;
        // The start function runs once the exports are initialized.
        if let Some(work) = realm.wasm.pending.take() {
            let at = instance.object()?.identity();
            realm.wasm.module_starts.borrow_mut().push((at, work));
        }
        Ok(instance)
    }

    /// Initializes the binding cell `args[2]` with the export `args[1]` of the
    /// instance `args[0]`, or answers `false` for an export that has no script
    /// value, which leaves the binding uninitialized.
    fn wasm_module_bind(&self, args: &[R], _site: Site<'_>) -> Result<R, Error> {
        let [instance, name, cell] = args else {
            return Err(Error::Heap);
        };
        let realm = self.realm();
        let instance = instance.object()?;
        let cell = cell.object()?;
        let exports = realm
            .held_at(instance.identity(), EDGE_EXPORTS)?
            .ok_or(Error::Heap)?;
        let name = name.to_js_string().to_string();
        let exported = self
            .wasm_own(exports.object()?, &name)?
            .ok_or(Error::Heap)?;
        let mut value = exported.clone();
        let mut live = false;
        if let Ok(object) = exported.object()
            && let Some(Slot::Global(global)) = object.wasm_slot()
        {
            let exception = global
                .global
                .exact()
                .is_some_and(wasm_module::ValType::is_exception);
            if global.global.is_vector() || exception {
                self.wasm_define(&R::Object(cell.clone()), EXPORT_OBJECT, &exported)?;
                return Ok(Word::FALSE.into());
            }
            // A mutable global is bound as its object, which a namespace
            // reads through; an immutable one as its value.
            if global.global.is_mutable() {
                live = true;
                realm.install_live_bindings();
            } else {
                value = realm.global_js(object, &global)?;
            }
        }
        self.wasm_define(&R::Object(cell.clone()), "value", &value)?;
        if live {
            self.wasm_define(
                &R::Object(cell.clone()),
                crate::objects::LIVE_BINDING,
                &Word::TRUE.into(),
            )?;
        }
        Ok(Word::TRUE.into())
    }
}

/// The property of a binding cell that holds the object of an export that has
/// no script value.
const EXPORT_OBJECT: &str = "export";

impl Runtime<'_> {
    /// An own data property of an object no script has changed.
    fn wasm_own(&self, object: &ObjectRef, name: &str) -> Result<Option<R>, Error> {
        let realm = self.realm();
        let property = realm
            .space
            .get_own_property(object.identity(), &name.into())
            .map_err(|_| Error::Heap)?;
        match property {
            Some(crate::property::Property::Data { value, .. }) => realm.load(value).map(Some),
            _ => Ok(None),
        }
    }

    /// Defines an ordinary data property on an object no script has seen.
    pub(super) fn wasm_define(&self, object: &R, name: &str, value: &R) -> Result<(), Error> {
        let realm = self.realm();
        let handle = realm.store(value.clone())?;
        let descriptor = Descriptor::data(Some(handle), Some(true), Some(true), Some(true));
        realm
            .space
            .define_own_property(object.object()?.identity(), &name.into(), &descriptor)
            .map_err(|_| Error::Heap)?;
        Ok(())
    }
}

impl Realm {
    /// Lets the namespaces of imported modules read their mutable globals.
    fn install_live_bindings(self: &Rc<Self>) {
        let realm = Rc::downgrade(self);
        self.space.set_live_bindings(Box::new(move |handle| {
            let realm = realm.upgrade()?;
            let R::Object(object) = realm.load(handle).ok()? else {
                return None;
            };
            let Some(Slot::Global(global)) = object.wasm_slot() else {
                return None;
            };
            let value = realm.global_js(&object, &global).ok()?;
            realm.store(value).ok()
        }));
    }
}
