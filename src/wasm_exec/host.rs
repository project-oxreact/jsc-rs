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
//! count and remember). It cannot grow the memory.
//!
//! Every value that crosses is checked against the declared signature. The
//! arguments are always of the declared parameter types. A closure that
//! returns the wrong number of values, or a value of the wrong type, fails the
//! call with a [`HostErrorKind::BadResults`] error; unlike the JavaScript API
//! there is no coercion.

use std::collections::HashMap;
use std::fmt;

use crate::wasm_module::ValueType;

use super::Value;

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
}

impl HostError {
    /// A failure with a message of the host's choosing.
    pub fn new(message: impl Into<String>) -> HostError {
        HostError {
            kind: HostErrorKind::Failed,
            message: message.into(),
        }
    }

    pub(super) fn bad_results(message: String) -> HostError {
        HostError {
            kind: HostErrorKind::BadResults,
            message,
        }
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
    pub(super) memory: &'a mut [u8],
}

impl Caller<'_> {
    /// The instance's linear memory; empty when it has none.
    pub fn memory(&self) -> &[u8] {
        self.memory
    }

    /// The instance's linear memory, for writing.
    pub fn memory_mut(&mut self) -> &mut [u8] {
        self.memory
    }
}

type Closure = dyn FnMut(&mut Caller<'_>, &[Value]) -> Result<Vec<Value>, HostError>;

/// A function the host provides to a module.
pub struct HostFunction {
    pub(super) params: Vec<ValueType>,
    pub(super) results: Vec<ValueType>,
    pub(super) call: Box<Closure>,
}

impl HostFunction {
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
            call: Box::new(call),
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

/// The host functions available to a module, by module and import name.
#[derive(Debug, Default)]
pub struct Imports {
    modules: HashMap<String, HashMap<String, HostFunction>>,
}

impl Imports {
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

    /// Provides `function` as `module.name`, replacing any earlier one.
    pub fn function(&mut self, module: &str, name: &str, function: HostFunction) -> &mut Imports {
        self.modules
            .entry(module.to_string())
            .or_default()
            .insert(name.to_string(), function);
        self
    }

    pub(super) fn has_module(&self, module: &str) -> bool {
        self.modules.contains_key(module)
    }

    pub(super) fn take(&mut self, module: &str, name: &str) -> Option<HostFunction> {
        self.modules.get_mut(module)?.remove(name)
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
}

/// A function import that could not be linked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkError {
    /// What went wrong.
    pub kind: LinkErrorKind,
    /// The text of the engine's message, or for a signature mismatch this
    /// crate's own.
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
}

impl Linked {
    pub(super) fn none() -> Linked {
        Linked {
            hosts: Vec::new(),
            slots: Vec::new(),
            type_ids: Vec::new(),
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
        let slot = match self.linked.get(&key) {
            Some(&slot) => slot,
            None => {
                if !self.imports.has_module(module) {
                    return Err(LinkError {
                        kind: LinkErrorKind::MissingModule,
                        message: format!("import {module}:{name} must be an object"),
                    });
                }
                let Some(function) = self.imports.take(module, name) else {
                    return Err(LinkError {
                        kind: LinkErrorKind::MissingFunction,
                        message: format!("import function {module}:{name} must be callable"),
                    });
                };
                self.hosts.push(function);
                self.linked.insert(key, self.hosts.len() - 1);
                self.hosts.len() - 1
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
