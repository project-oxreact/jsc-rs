// SPDX-License-Identifier: BSD-3-Clause
//! Host functions: what a module can import and how it is linked.
//!
//! A host function is a Rust closure with a declared WebAssembly signature.
//! [`Imports`] maps `(module, name)` pairs to host functions, and
//! [`Instance::with_imports`](super::Instance::with_imports) links every
//! function import of a module against it, in the module's order, before
//! anything else happens to the instance.
//!
//! The closure runs while the instance is executing, so it has no access to
//! the instance: it cannot call back into it, and the instance's other state
//! is out of reach. What it can reach is the linear memory, through
//! [`Caller`], and whatever state it captured itself (`FnMut`, so it can
//! count and remember), which includes any [`Memory`] or [`Global`] handle
//! the instance also uses: those are shared, not copied.
//!
//! [`Imports`] also carries the memory, the `externref` tables and the numeric
//! globals a module imports (see [`shared`](super::shared)).
//!
//! Every value that crosses is checked against the declared signature. The
//! arguments are always of the declared parameter types. A closure that
//! returns the wrong number of values, or a value of the wrong type, fails the
//! call with a [`HostErrorKind::BadResults`] error; unlike the JavaScript API
//! there is no coercion.

use std::collections::HashMap;
use std::fmt;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::wasm_module::{GlobalType, Limits, RefType, TableType, ValueType};

use super::interp::PAGE_SIZE;
use super::shared::{Global, Memory, Table};
use super::{NULL_REF, Trap, Value};

/// Why a host function failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostErrorKind {
    /// The host function returned an error of its own.
    Failed,
    /// The host function returned results that do not match its signature.
    BadResults,
}

/// A failure of a host function. It ends the call that reached the host
/// function; the instance stays usable, and what ran before it stays done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostError {
    kind: HostErrorKind,
    message: String,
    trap: Option<Trap>,
}

impl HostError {
    /// A failure with a message of the host's choosing.
    pub fn new(message: impl Into<String>) -> HostError {
        HostError {
            kind: HostErrorKind::Failed,
            message: message.into(),
            trap: None,
        }
    }

    /// A failure that is a trap of the code the host function ran, such as a
    /// host function that calls another instance. The calling instance stops
    /// with that same trap, as if its own code had raised it, rather than with
    /// a host failure.
    pub fn from_trap(trap: Trap) -> HostError {
        HostError {
            kind: HostErrorKind::Failed,
            message: trap.message().to_string(),
            trap: Some(trap),
        }
    }

    pub(super) fn bad_results(message: String) -> HostError {
        HostError {
            kind: HostErrorKind::BadResults,
            message,
            trap: None,
        }
    }

    /// The trap this failure stands for, if it was made by
    /// [`from_trap`](HostError::from_trap).
    pub fn trap(&self) -> Option<Trap> {
        self.trap
    }

    /// Whether the host failed or returned the wrong results.
    pub fn kind(&self) -> HostErrorKind {
        self.kind
    }

    /// The message.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HostError {}

/// What a running host function can reach of the instance that called it.
pub struct Caller<'a> {
    pub(super) memory: &'a Memory,
    pub(super) fuel: &'a mut u64,
}

impl Caller<'_> {
    /// The fuel the calling instance has left. A host function that runs
    /// other WebAssembly code runs it on this budget, so the whole call stays
    /// bounded by the one limit.
    pub fn fuel(&self) -> u64 {
        *self.fuel
    }

    /// Sets the fuel the calling instance has left, after the host function
    /// spent some of it elsewhere. It can only be lowered.
    pub fn set_fuel(&mut self, fuel: u64) {
        *self.fuel = (*self.fuel).min(fuel);
    }

    /// The instance's linear memory (an empty one when the module has none),
    /// whichever way the instance got it: it is the same object as the
    /// handle the host gave it, if it imported the memory.
    pub fn memory(&self) -> &Memory {
        self.memory
    }
}

type Closure = dyn FnMut(&mut Caller<'_>, &[Value]) -> Result<Vec<Value>, HostError>;
type SharedClosure = dyn Fn(&mut Caller<'_>, &[Value]) -> Result<Vec<Value>, HostError>;

/// How a host function runs.
#[derive(Clone)]
enum Callee {
    /// A slot managed by the embedding VM. No closure or VM value crosses
    /// the boundary into the instruction loop.
    Suspend(u32),
    /// A closure with state of its own, which cannot be entered while it
    /// runs.
    Mutable(Rc<RefCell<Box<Closure>>>),
    /// A closure that keeps no state in itself and so can be entered again
    /// while it runs: the host function of a function that runs another
    /// instance, which may call back into the one that called it.
    Shared(Rc<SharedClosure>),
}

/// An identity a host gives a host function, so that it can find the function
/// again: the executor only compares it.
pub type Origin = (usize, u32);

/// A function the host provides to a module.
#[derive(Clone)]
pub struct HostFunction {
    pub(super) params: Vec<ValueType>,
    pub(super) results: Vec<ValueType>,
    call: Callee,
    pub(super) origin: Option<Origin>,
    pub(super) signature: Option<super::Signature>,
}

impl HostFunction {
    pub(crate) fn suspending(params: &[ValueType], results: &[ValueType], slot: u32) -> Self {
        Self {
            params: params.to_vec(),
            results: results.to_vec(),
            call: Callee::Suspend(slot),
            signature: None,
            origin: None,
        }
    }

    pub(crate) fn typed(mut self, signature: &super::Signature) -> Self {
        self.signature = Some(signature.clone());
        self
    }
    pub(super) fn vm_slot(&self) -> Option<u32> {
        match self.call {
            Callee::Suspend(slot) => Some(slot),
            _ => None,
        }
    }

    /// A host function of the given signature. The closure gets the arguments
    /// (of the types in `params`) and must return values of the types in
    /// `results`, or an error.
    pub fn new(
        params: &[ValueType],
        results: &[ValueType],
        call: impl FnMut(&mut Caller<'_>, &[Value]) -> Result<Vec<Value>, HostError> + 'static,
    ) -> HostFunction {
        HostFunction {
            params: params.to_vec(),
            results: results.to_vec(),
            call: Callee::Mutable(Rc::new(RefCell::new(Box::new(call)))),
            signature: None,
            origin: None,
        }
    }

    /// A host function whose closure keeps no state of its own, and which
    /// may be entered again while it runs (a call into an instance that
    /// calls back into the one that called it). Nested entries are bounded
    /// by [`MAX_HOST_DEPTH`](super::MAX_HOST_DEPTH).
    pub fn shared(
        params: &[ValueType],
        results: &[ValueType],
        call: impl Fn(&mut Caller<'_>, &[Value]) -> Result<Vec<Value>, HostError> + 'static,
    ) -> HostFunction {
        HostFunction {
            params: params.to_vec(),
            results: results.to_vec(),
            call: Callee::Shared(Rc::new(call)),
            signature: None,
            origin: None,
        }
    }

    /// Gives the function an identity, which
    /// [`Instance::function_of`](super::Instance::function_of) finds it by.
    pub fn with_origin(mut self, origin: Origin) -> HostFunction {
        self.origin = Some(origin);
        self
    }

    pub(super) fn invoke(
        &self,
        caller: &mut Caller<'_>,
        args: &[Value],
    ) -> Result<Vec<Value>, HostError> {
        match &self.call {
            Callee::Suspend(_) => Err(HostError::new("import requires a VM activation")),
            Callee::Shared(call) => call(caller, args),
            Callee::Mutable(call) => {
                let mut call = call
                    .try_borrow_mut()
                    .map_err(|_| HostError::new("the host function is already running"))?;
                (call)(caller, args)
            }
        }
    }
}

impl fmt::Debug for HostFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HostFunction")
            .field("params", &self.params)
            .field("results", &self.results)
            .finish_non_exhaustive()
    }
}

/// What a host provides under one name.
#[derive(Debug)]
enum Entry {
    Function(HostFunction),
    Global(GlobalSource),
    Memory(Memory),
    Table(Table),
}

/// A global import is satisfied by a global object, or, for an immutable
/// import, by a plain value.
#[derive(Debug)]
enum GlobalSource {
    Object(Global),
    Value(Value),
    /// A `funcref` global object, with the function it holds: the module
    /// gets a copy that holds the function as one of its own foreign
    /// functions.
    Function(Global, Option<HostFunction>),
    /// A function as the plain value of an immutable `funcref` import.
    Plain(HostFunction),
}

/// What the host provides to a module, by module and import name.
#[derive(Debug, Default)]
pub struct Imports {
    // Each JS lookup is independent, including repeated module/name pairs.
    pub(crate) vm_functions: HashMap<usize, HostFunction>,
    pub(crate) vm_tags: bool,
    pub(crate) vm_tables: bool,
    vm_entries: HashMap<usize, Entry>,
    modules: HashMap<String, HashMap<String, Entry>>,
}

impl Imports {
    /// A JS binding must be checked before the next getter runs. Keep its
    /// entry by declaration position, since a second read may differ.
    pub(crate) fn stage(
        &mut self,
        position: usize,
        import: &crate::wasm_module::Import<'_>,
    ) -> Result<(), LinkError> {
        use crate::wasm_module::ImportDesc;
        let (module, name) = (import.module, import.name);
        let mut linker = Linker::new(std::mem::take(self));
        match import.desc {
            ImportDesc::Memory(ty) => {
                linker.link_memory(module, name, ty)?;
            }
            ImportDesc::Global(ty) => {
                // A preview without identities: the instantiation checks them.
                linker.link_global(module, name, ty, None)?;
            }
            ImportDesc::Table(ty) => {
                linker.link_table(module, name, ty)?;
            }
            _ => {}
        }
        if let Some(entry) = linker
            .imports
            .modules
            .get_mut(module)
            .and_then(|entries| entries.remove(name))
        {
            linker.imports.vm_entries.insert(position, entry);
        }
        *self = linker.imports;
        Ok(())
    }

    /// No imports.
    pub fn new() -> Imports {
        Imports::default()
    }

    /// Declares that `module` exists, with no functions yet. Importing a
    /// function the module does not have is then a missing function rather
    /// than a missing module, as with an empty imports object in JavaScript.
    pub fn module(&mut self, module: &str) -> &mut Imports {
        self.modules.entry(module.to_string()).or_default();
        self
    }

    fn entry(&mut self, module: &str, name: &str, entry: Entry) -> &mut Imports {
        self.modules
            .entry(module.to_string())
            .or_default()
            .insert(name.to_string(), entry);
        self
    }

    /// Provides `function` as `module.name`, replacing any earlier entry.
    pub fn function(&mut self, module: &str, name: &str, function: HostFunction) -> &mut Imports {
        self.entry(module, name, Entry::Function(function))
    }

    /// Provides `global` as `module.name`: the module shares it, so each sees
    /// the other's changes. It satisfies an import of the same type and
    /// mutability.
    pub fn global(&mut self, module: &str, name: &str, global: &Global) -> &mut Imports {
        self.entry(
            module,
            name,
            Entry::Global(GlobalSource::Object(global.clone())),
        )
    }

    /// Provides the plain `value` as `module.name`, which satisfies an
    /// immutable import of its type; the module gets its own copy. (A
    /// JavaScript number or `BigInt` does the same.) For a reference type the
    /// value is `externref` (any handle) or the null `funcref`.
    pub fn global_value(&mut self, module: &str, name: &str, value: Value) -> &mut Imports {
        self.entry(module, name, Entry::Global(GlobalSource::Value(value)))
    }

    /// Provides the `funcref` `global` as `module.name`, which holds
    /// `function` (or null): it satisfies an import of the same type and
    /// mutability like [`Imports::global`], but the cell of a `funcref`
    /// global means nothing to another instance, so an immutable import gets
    /// a copy that holds `function` as a function of its own (see
    /// [`Instance::add_function`](super::Instance::add_function)), and an
    /// import of a mutable one is refused as unsupported.
    pub fn global_funcref(
        &mut self,
        module: &str,
        name: &str,
        global: &Global,
        function: Option<HostFunction>,
    ) -> &mut Imports {
        self.entry(
            module,
            name,
            Entry::Global(GlobalSource::Function(global.clone(), function)),
        )
    }

    /// Provides `function` as the plain value of `module.name`, which
    /// satisfies an immutable `funcref` import: the module's copy holds it as
    /// a function of its own.
    pub fn global_function(
        &mut self,
        module: &str,
        name: &str,
        function: HostFunction,
    ) -> &mut Imports {
        self.entry(module, name, Entry::Global(GlobalSource::Plain(function)))
    }

    /// Provides `memory` as `module.name`: the module shares it.
    pub fn memory(&mut self, module: &str, name: &str, memory: &Memory) -> &mut Imports {
        self.entry(module, name, Entry::Memory(memory.clone()))
    }

    /// Provides `table` as `module.name`: the module shares it. Only an
    /// `externref` table can be imported, because a `funcref` entry is an
    /// index into one instance's functions; instantiation refuses a module
    /// that imports a `funcref` table (after the checks that a mismatch of
    /// the type fails first).
    pub fn table(&mut self, module: &str, name: &str, table: &Table) -> &mut Imports {
        self.entry(module, name, Entry::Table(table.clone()))
    }

    pub(super) fn has_module(&self, module: &str) -> bool {
        self.modules.contains_key(module)
    }

    /// Takes the host function `module.name`; anything else under that name
    /// stays.
    pub(super) fn take_function(&mut self, module: &str, name: &str) -> Option<HostFunction> {
        let entries = self.modules.get_mut(module)?;
        match entries.remove(name)? {
            Entry::Function(function) => Some(function),
            other => {
                entries.insert(name.to_string(), other);
                None
            }
        }
    }

    fn get(&self, module: &str, name: &str) -> Option<&Entry> {
        self.modules.get(module)?.get(name)
    }
}

/// What kind of link failure it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkErrorKind {
    /// The module imports from a module the host did not declare. The engine
    /// reports this as a `TypeError`.
    MissingModule,
    /// The host declared the module but not the function. The engine reports
    /// this as a `LinkError`.
    MissingFunction,
    /// The host function's signature is not the one the module imports. The
    /// engine has no such failure, because JavaScript functions have no
    /// signature.
    Signature,
    /// A global import is not satisfied. The engine reports this as a
    /// `LinkError`.
    Global,
    /// A memory import is not satisfied. The engine reports this as a
    /// `LinkError`.
    Memory,
    /// A table import is not satisfied. The engine reports this as a
    /// `LinkError`.
    Table,
}

/// An import that could not be linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError {
    /// What went wrong.
    pub kind: LinkErrorKind,
    /// The text of the engine's message, or for a signature mismatch (and a
    /// plain value of the wrong numeric type) this crate's own.
    pub message: String,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LinkError {}

/// The host functions of an instance, as the executor reaches them.
pub(super) struct Linked {
    /// Each distinct host function, once, even when imported twice.
    pub hosts: Vec<HostFunction>,
    /// For each imported function (by function index), its host function.
    pub slots: Vec<usize>,
    /// For each imported function, the canonical id of its type.
    pub type_ids: Vec<u32>,
    /// The cells of the imported globals, in import order.
    pub globals: Vec<Rc<Cell<u64>>>,
    /// The high halves of the imported `v128` globals, in step with `globals`.
    pub global_highs: Vec<Option<Rc<Cell<u64>>>>,
    /// The cells of the imported `funcref` globals that hold a function of
    /// another instance, with the function: each cell is given the function's
    /// index once the instance's own functions are counted.
    pub func_globals: Vec<(Rc<Cell<u64>>, HostFunction)>,
    /// The imported memories, in import order.
    pub memories: Vec<Memory>,
    /// The imported tables, in import order.
    pub tables: Vec<Table>,
    /// The functions of other instances that the instance's tables came to
    /// hold, which are past its own functions in its function index space.
    pub foreign: RefCell<Foreign>,
    /// The canonical id of each signature the module declares, for the type
    /// of a function that is not one of its own.
    pub signatures: super::Signatures,
}

/// The functions of other instances an instance's tables hold, each once.
#[derive(Default)]
pub(super) struct Foreign {
    pub epoch: u64,
    /// Each function and the canonical id of its type in the instance that
    /// holds it (no id of the instance's own when it has no such type).
    pub entries: Vec<(HostFunction, u32)>,
    /// The entry of each function that has an origin.
    pub origins: HashMap<Origin, u32>,
}

impl Linked {
    /// Imported function tables use the index space of their creator.
    pub(super) fn vm_table(&self, index: u32) -> bool {
        self.tables
            .get(index as usize)
            .is_some_and(|t| t.element() == RefType::FuncRef)
    }

    pub(super) fn none() -> Linked {
        Linked {
            hosts: Vec::new(),
            slots: Vec::new(),
            type_ids: Vec::new(),
            globals: Vec::new(),
            global_highs: Vec::new(),
            func_globals: Vec::new(),
            memories: Vec::new(),
            tables: Vec::new(),
            foreign: RefCell::new(Foreign::default()),
            signatures: Default::default(),
        }
    }
}

fn describe(params: &[ValueType], results: &[ValueType]) -> String {
    let list = |types: &[ValueType]| {
        types
            .iter()
            .map(|ty| format!("{ty:?}").to_lowercase())
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!("({}) -> ({})", list(params), list(results))
}

/// Links function imports one at a time against an [`Imports`].
pub(super) struct Linker {
    imports: Imports,
    linked: HashMap<(String, String), usize>,
    /// The host functions taken so far, each once.
    pub hosts: Vec<HostFunction>,
}

impl Linker {
    /// Restore a JS binding by declaration position. Only these imports
    /// have a VM cell to translate mutable function references.
    pub(super) fn select(&mut self, position: usize, module: &str, name: &str) -> bool {
        if let Some(entry) = self.imports.vm_entries.remove(&position) {
            self.imports.entry(module, name, entry);
            true
        } else {
            false
        }
    }

    pub(super) fn vm_tables(&self) -> bool {
        self.imports.vm_tables
    }

    pub(super) fn vm_tags(&self) -> bool {
        self.imports.vm_tags
    }
    pub(super) fn vm_function(&self, position: usize) -> bool {
        self.imports.vm_functions.contains_key(&position)
    }

    pub(super) fn new(imports: Imports) -> Linker {
        Linker {
            imports,
            linked: HashMap::new(),
            hosts: Vec::new(),
        }
    }

    /// Links the function import `module.name` of type `params -> results`,
    /// which is import number `position`, and returns the slot of its host
    /// function in [`hosts`](Linker::hosts).
    pub(super) fn link(
        &mut self,
        position: usize,
        module: &str,
        name: &str,
        (params, results): (&[ValueType], &[ValueType]),
    ) -> Result<usize, LinkError> {
        let key = (module.to_string(), name.to_string());
        let slot = if let Some(function) = self.imports.vm_functions.remove(&position) {
            self.hosts.push(function);
            self.hosts.len() - 1
        } else {
            match self.linked.get(&key) {
                Some(&slot) => slot,
                None => {
                    if !self.imports.has_module(module) {
                        return Err(LinkError {
                            kind: LinkErrorKind::MissingModule,
                            message: format!("import {module}:{name} must be an object"),
                        });
                    }
                    let Some(function) = self.imports.take_function(module, name) else {
                        return Err(LinkError {
                            kind: LinkErrorKind::MissingFunction,
                            message: format!("import function {module}:{name} must be callable"),
                        });
                    };
                    self.hosts.push(function);
                    self.linked.insert(key, self.hosts.len() - 1);
                    self.hosts.len() - 1
                }
            }
        };
        match self.hosts.get(slot) {
            Some(host) if host.params == params && host.results == results => Ok(slot),
            Some(host) => Err(LinkError {
                kind: LinkErrorKind::Signature,
                message: format!(
                    "import #{position} {module}:{name}: the module imports {} but the host function is {}",
                    describe(params, results),
                    describe(&host.params, &host.results)
                ),
            }),
            None => Err(LinkError {
                kind: LinkErrorKind::Signature,
                message: format!("import #{position} {module}:{name}: no host function"),
            }),
        }
    }
}

fn global_error(module: &str, name: &str, what: &str) -> LinkError {
    LinkError {
        kind: LinkErrorKind::Global,
        message: format!("imported global {module}:{name} {what}"),
    }
}

fn memory_error(module: &str, name: &str, what: &str) -> LinkError {
    LinkError {
        kind: LinkErrorKind::Memory,
        message: format!("Memory import {module}:{name} {what}"),
    }
}

fn table_error(module: &str, name: &str, what: &str) -> LinkError {
    LinkError {
        kind: LinkErrorKind::Table,
        message: format!("Table import {module}:{name} {what}"),
    }
}

impl Linker {
    fn module_exists(&self, module: &str, name: &str) -> Result<(), LinkError> {
        if self.imports.has_module(module) {
            return Ok(());
        }
        Err(LinkError {
            kind: LinkErrorKind::MissingModule,
            message: format!("import {module}:{name} must be an object"),
        })
    }

    /// The high half of the `v128` global the import `module.name` names, for
    /// [`Linker::link_global`] to go with.
    pub(super) fn vector_high(&self, module: &str, name: &str) -> Option<Rc<Cell<u64>>> {
        match self.imports.get(module, name) {
            Some(Entry::Global(GlobalSource::Object(global))) => global.high().cloned(),
            _ => None,
        }
    }

    /// Links the global import `module.name` of type `ty` and returns the
    /// cell that holds it, and the function an immutable `funcref` import
    /// holds, which the instance has to give an index. The checks and their
    /// order are the engine's.
    pub(super) fn link_global(
        &self,
        module: &str,
        name: &str,
        ty: GlobalType,
        // The declared type, with type identities, where they are known.
        declared: Option<crate::wasm_module::ValType>,
    ) -> Result<(Rc<Cell<u64>>, Option<HostFunction>), LinkError> {
        self.module_exists(module, name)?;
        let vector = ty.precise == crate::wasm_module::ValType::V128;
        // The slot type does not tell one struct reference from another, or a
        // `v128` from the `i64` halves that hold it.
        let fits = |global: &Global| {
            use crate::wasm_module::{ValType, types};
            if global.is_vector() != vector {
                return false;
            }
            let Some(declared) = declared else {
                return true;
            };
            let actual = global
                .exact()
                .unwrap_or_else(|| ValType::from_value(global.ty()));
            if ty.mutable {
                actual == declared
            } else {
                types::global_matches(actual, declared)
            }
        };
        let entry = self.imports.get(module, name);
        let funcref = ty.value == ValueType::Ref(RefType::FuncRef);
        if ty.mutable {
            let (global, function) = match entry {
                Some(Entry::Global(GlobalSource::Object(global))) => (global, None),
                Some(Entry::Global(GlobalSource::Function(global, function))) => {
                    (global, function.clone())
                }
                _ => {
                    return Err(global_error(
                        module,
                        name,
                        "must be a WebAssembly.Global object since it is mutable",
                    ));
                }
            };
            if global.ty() != ty.value || !fits(global) {
                return Err(global_error(module, name, "must be a same type"));
            }
            if !global.is_mutable() {
                return Err(global_error(module, name, "must be a same mutability"));
            }
            return Ok((Rc::clone(global.cell()), function));
        }
        match entry {
            Some(Entry::Global(GlobalSource::Object(global))) => {
                if global.ty() != ty.value || !fits(global) {
                    return Err(global_error(module, name, "must be a same type"));
                }
                if global.is_mutable() {
                    return Err(global_error(module, name, "must be a same mutability"));
                }
                Ok((Rc::clone(global.cell()), None))
            }
            Some(Entry::Global(GlobalSource::Function(global, function))) => {
                if global.ty() != ty.value || vector || !fits(global) {
                    return Err(global_error(module, name, "must be a same type"));
                }
                if global.is_mutable() {
                    return Err(global_error(module, name, "must be a same mutability"));
                }
                Ok((Rc::new(Cell::new(NULL_REF)), function.clone()))
            }
            Some(Entry::Global(GlobalSource::Plain(function))) if funcref => {
                Ok((Rc::new(Cell::new(NULL_REF)), Some(function.clone())))
            }
            // Only a `WebAssembly.Global` gives an exception reference.
            _ if ty.precise.is_exception() => Err(global_error(module, name, "cannot be exnref")),
            Some(Entry::Global(GlobalSource::Value(value)))
                if matches!(ty.value, ValueType::Ref(_)) =>
            {
                if value.ty() != ty.value {
                    return Err(global_error(module, name, "must be a same type"));
                }
                Ok((Rc::new(Cell::new(value.bits())), None))
            }
            // A value that is not of the struct, array, `eq` or `i31` type
            // was left unbound.
            _ if matches!(ty.precise, crate::wasm_module::ValType::Gc(..)) => Err(global_error(
                module,
                name,
                "Argument value did not match the reference type",
            )),
            _ if funcref => Err(global_error(
                module,
                name,
                "must be a wasm exported function or null",
            )),
            // No value is a vector; a number is told so.
            Some(Entry::Global(GlobalSource::Value(value))) if vector && is_number(*value) => {
                Err(global_error(module, name, "cannot be v128"))
            }
            _ if vector => Err(global_error(module, name, "must be a number")),
            Some(Entry::Global(GlobalSource::Value(value))) => {
                let wants_bigint = ty.value == ValueType::I64;
                let is_bigint = matches!(value, Value::I64(_));
                if wants_bigint && !is_bigint {
                    return Err(global_error(module, name, "must be a BigInt"));
                }
                if !wants_bigint && (is_bigint || !is_number(*value)) {
                    return Err(global_error(module, name, "must be a number"));
                }
                if value.ty() != ty.value {
                    return Err(global_error(module, name, "must be a same type"));
                }
                Ok((Rc::new(Cell::new(value.bits())), None))
            }
            _ if ty.value == ValueType::I64 => Err(global_error(module, name, "must be a BigInt")),
            _ => Err(global_error(module, name, "must be a number")),
        }
    }

    /// Links the memory import `module.name` that declares `declared`.
    pub(super) fn link_memory(
        &self,
        module: &str,
        name: &str,
        declared: Limits,
    ) -> Result<Memory, LinkError> {
        self.module_exists(module, name)?;
        let Some(Entry::Memory(memory)) = self.imports.get(module, name) else {
            return Err(memory_error(
                module,
                name,
                "is not an instance of WebAssembly.Memory",
            ));
        };
        if memory.len() < (declared.initial as usize).saturating_mul(PAGE_SIZE) {
            return Err(memory_error(
                module,
                name,
                "provided a 'size' that is smaller than the module's declared 'initial' import memory size",
            ));
        }
        if let Some(declared_maximum) = declared.maximum {
            match memory.maximum() {
                None => {
                    return Err(memory_error(
                        module,
                        name,
                        "did not have a 'maximum' but the module requires that it does",
                    ));
                }
                Some(maximum) if maximum > declared_maximum => {
                    return Err(memory_error(
                        module,
                        name,
                        "provided a 'maximum' that is larger than the module's declared 'maximum' import memory size",
                    ));
                }
                Some(_) => {}
            }
        }
        if memory.is_64 != declared.is_64 {
            return Err(memory_error(
                module,
                name,
                "provided an 'address' that is different from the module's declared 'address' import memory attribute",
            ));
        }
        if memory.is_shared() != declared.shared {
            return Err(memory_error(
                module,
                name,
                "provided a 'shared' that is different from the module's declared 'shared' import memory attribute",
            ));
        }
        Ok(memory.clone())
    }

    /// Links the table import `module.name` that declares `declared`, with
    /// the engine's checks in its order: that it is a table, that it is big
    /// enough, that its maximum fits the declared one, and that the element
    /// type is the same.
    pub(super) fn link_table(
        &self,
        module: &str,
        name: &str,
        declared: TableType,
    ) -> Result<Table, LinkError> {
        self.module_exists(module, name)?;
        let Some(Entry::Table(table)) = self.imports.get(module, name) else {
            return Err(table_error(
                module,
                name,
                "is not an instance of WebAssembly.Table",
            ));
        };
        if table.len() < declared.limits.initial {
            return Err(table_error(
                module,
                name,
                "provided an 'initial' that is too small",
            ));
        }
        if let Some(declared_maximum) = declared.limits.maximum {
            match table.maximum() {
                None => {
                    return Err(table_error(
                        module,
                        name,
                        "does not have a 'maximum' but the module requires that it does",
                    ));
                }
                Some(maximum) if maximum > declared_maximum => {
                    return Err(LinkError {
                        kind: LinkErrorKind::Table,
                        message: format!(
                            "Imported Table {module}:{name} 'maximum' is larger than the module's expected 'maximum'"
                        ),
                    });
                }
                Some(_) => {}
            }
        }
        if table.element() != declared.element {
            return Err(table_error(module, name, "provided a 'type' that is wrong"));
        }
        if table.is_64 != declared.limits.is_64 {
            return Err(table_error(
                module,
                name,
                "provided an 'address' that is different from the module's declared 'address' import table attribute",
            ));
        }
        Ok(table.clone())
    }
}

fn is_number(value: Value) -> bool {
    matches!(value, Value::I32(_) | Value::F32(_) | Value::F64(_))
}
