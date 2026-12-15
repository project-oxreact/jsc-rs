// SPDX-License-Identifier: BSD-3-Clause
//! Linking for ECMAScript modules in a virtual source map.
//! Module requests are resolved only against caller-supplied source text.
//! A linked graph can be compiled once and executed repeatedly. Each execution
//! uses a fresh realm and returns the entry namespace after draining jobs.
//!
//! ```
//! use jsc_rs::{interpreter::RuntimeValue, modules};
//! use std::collections::HashMap;
//!
//! let sources = HashMap::from([
//!     ("app/main.js", "import {n, step} from './state.js'; step(); export {n}"),
//!     ("app/state.js", "export let n = 41; export function step() { n++ }"),
//! ]);
//! let graph = modules::link("app/main.js", &sources).unwrap();
//! let program = graph.compile().unwrap();
//! let RuntimeValue::Object(exports) = program.execute_value(10_000).unwrap() else {
//!     panic!("expected the entry namespace");
//! };
//! assert_eq!(exports.get(&[b'n' as u16]).unwrap().to_string(), "42");
//! ```
//!
//! [Graph::compile] rejects top-level `await` in the static graph. Use
//! [Graph::compile_async] for either kind of graph. It shares one instruction
//! budget across instantiation, dependency scheduling, bodies and Promise jobs.
//!
//! ```
//! use jsc_rs::modules::{self, Evaluation};
//! use std::collections::HashMap;
//!
//! let sources = HashMap::from([
//!     ("main", "export {value} from './dep'"),
//!     ("dep", "export const value = await Promise.resolve(42)"),
//! ]);
//! let graph = modules::link("main", &sources).unwrap();
//! assert!(graph.is_async());
//! let state = graph.compile_async().unwrap().execute(10_000).unwrap();
//! assert!(matches!(state, Evaluation::Fulfilled(_)));
//! ```
//!
//! # Dynamic requests
//!
//! `import(specifier)` returns a fresh intrinsic Promise. A module or its
//! direct eval resolves dot-relative paths from the defining module. Other
//! names address virtual keys directly. There is no file, package, network
//! or native loader. A script without a module loader rejects with TypeError.
//! Ordinary scripts can opt in with [crate::compiler::compile_with_modules]
//! or [crate::embedding::compile_with_modules]. Their virtual caller ID
//! anchors relative imports without registering the script as a module.
//! Import arguments are evaluated synchronously. Conversion exceptions reject
//! the promise, as do invalid IDs (TypeError), missing sources (Error), and
//! parse or binding failures (SyntaxError). Engine limits and unsupported
//! bytecode remain execution errors.
//!
//! ```
//! use jsc_rs::{interpreter::RuntimeValue, modules::{self, Evaluation}};
//! use std::collections::HashMap;
//!
//! let sources = HashMap::from([
//!     ("app/main", "const m = await import('./lazy'); export const answer = m.x"),
//!     ("app/lazy", "export const x = await 42"),
//! ]);
//! let graph = modules::link("app/main", &sources).unwrap();
//! assert_eq!(graph.evaluation_order().collect::<Vec<_>>(), ["app/main"]);
//! let Evaluation::Fulfilled(RuntimeValue::Object(ns)) =
//!     graph.compile_async().unwrap().execute(10_000).unwrap()
//! else { panic!("expected a fulfilled entry") };
//! let key: Vec<_> = "answer".encode_utf16().collect();
//! assert_eq!(ns.get(&key).unwrap().to_string(), "42");
//! ```
//!
//! A static graph with import calls or potential direct eval retains a
//! snapshot of the supplied map, limited to 1,024 entries and 4 MiB of
//! source. The initial graph queries describe only static dependencies.
//! The VM starts queued requests in FIFO batches after runnable Promise jobs
//! drain. It links new dependencies on demand and shares their evaluation,
//! namespace and live bindings for that execution. Top-level await in a
//! dynamically imported module is supported with either compilation API.
//! Loading shares the execution budget and dynamic code limits with eval.
//!
//! [AsyncGraph::into_evaluation] keeps pending frames between host turns.
//! The shell helper
//! `drainMicrotasks()` cannot reenter an active batch of module bodies.
//! Each module has its own extensible, null-prototype `import.meta` object.
//! Its writable, enumerable and configurable `filename` and `url` properties
//! both start as the normalized virtual ID. They expose no host location.
//! Mutating them does not change the module ID used for resolution.
//! JSON and text imports each expose a single default binding. CSS, binary
//! WebAssembly requests fail explicitly at link time. Deferred namespace
//! imports evaluate synchronous code on first observation. Dynamic import options
//! follow the same type policy. `import.defer` joins the asynchronous
//! prerequisites before publishing a distinct namespace. Conversion uses
//! the interpreter's existing subset of object hooks and string conversions.
//! Source text and module identifiers must be representable in UTF-8.
//! Linking bounds the reachable graph to 1,024 modules, 4 MiB of source,
//! 16,384 requests and 4 KiB per ID. Re-export propagation and materialized
//! bindings also have work and size limits. Execution uses the interpreter's
//! instruction budget, including initialization and calls across modules.

mod attributes;
mod evaluation;
mod schedule;
mod wasm;
pub(crate) use attributes::{DEFAULT, ModuleType};
pub use evaluation::{
    AsyncGraph, Evaluation, HostValue, PendingEvaluation, RejectionEvent, RejectionKind, Turn,
    TurnError, Waiting,
};
pub(crate) use evaluation::{
    DeferredMap, Instance, LoadError, LoadedCode, Loader, ModuleBody, ModulePlan, Registry,
};

use crate::parser::{self, ExportSource, ImportName};
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::sync::Arc;

#[derive(Debug)]
pub enum Error {
    AsyncRequired {
        module: String,
    },
    Compile {
        module: String,
        error: crate::compiler::Error,
    },
    MissingModule {
        specifier: String,
        referrer: Option<String>,
    },
    UnsupportedRequest {
        module: String,
        specifier: String,
        span: parser::Span,
    },
    InvalidSpecifier(String),
    Json {
        module: String,
        message: String,
    },
    Parse {
        module: String,
        error: parser::ParseError,
    },
    /// A WebAssembly module that cannot be imported, with the class of the
    /// error it is rejected with.
    Wasm {
        module: String,
        class: &'static str,
        message: String,
    },
    MissingExport {
        module: String,
        name: String,
    },
    AmbiguousExport {
        module: String,
        name: String,
    },
    Limit,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AsyncRequired { module } => {
                write!(f, "module {module:?} requires asynchronous evaluation")
            }
            Self::Compile { module, error } => write!(f, "cannot compile {module:?} ({error:?})"),
            Self::Json { module, message } => write!(f, "cannot parse {module:?} ({message})"),
            Self::Parse { module, error } => write!(f, "cannot parse {module:?} ({error})"),
            Self::Wasm {
                module,
                class,
                message,
            } => write!(f, "{class}: {message} (in module {module:?})"),
            Self::MissingModule {
                specifier,
                referrer: Some(from),
            } => write!(f, "cannot resolve {specifier:?} from {from:?}"),
            Self::MissingModule {
                specifier,
                referrer: None,
            } => write!(f, "missing entry module {specifier:?}"),
            Self::UnsupportedRequest {
                module,
                specifier,
                span,
            } => write!(
                f,
                "unsupported module request {specifier:?} from {module:?} at {}:{}",
                span.start.line,
                span.start.column + 1
            ),
            Self::InvalidSpecifier(specifier) => {
                write!(f, "invalid virtual module ID {specifier:?}")
            }
            Self::MissingExport { module, name } => {
                write!(f, "module {module:?} has no export {name:?}")
            }
            Self::AmbiguousExport { module, name } => {
                write!(f, "ambiguous export {name:?} in module {module:?}")
            }
            Self::Limit => f.write_str("module graph limit exceeded"),
        }
    }
}

impl std::error::Error for Error {}

/// A fully resolved graph. Its entry point has index zero.
#[derive(Debug)]
pub struct Graph {
    pub(crate) sources: Option<Sources>,
    pub(crate) units: Vec<Unit>,
    pub(crate) order: Vec<usize>,
}

#[derive(Debug)]
pub(crate) struct Unit {
    pub kind: ModuleType,
    pub deferred: bool,
    /// A WebAssembly module, whose source is one byte a code unit.
    pub binary: bool,
    pub key: String,
    pub id: String,
    pub source: Vec<u16>,
    pub syntax: Arc<parser::Module>,
    pub(crate) dependencies: Vec<usize>,
    pub(crate) requested: Option<Vec<usize>>,
    pub async_dependencies: Vec<usize>,
    pub cycle_root: usize,
    pub imports: HashMap<String, Target>,
    pub exports: Vec<(String, Target)>,
}

impl Unit {
    // Direct eval can introduce an import expression into this lexical
    // context even when there is no import call in the original text.
    pub(crate) fn needs_loader(&self) -> bool {
        use parser::ExprKind;
        let program = &self.syntax.program;
        program.expressions.iter().any(|expr| match expr.kind {
            ExprKind::DynamicImport(_) => true,
            ExprKind::Call {
                callee,
                optional: false,
                ..
            } => matches!(&program.expr(callee).kind, ExprKind::Identifier(name) if name == "eval"),
            _ => false,
        })
    }

    // Keep only the declarations needed to resolve future graphs. In
    // particular, star exports still need the original binding identities.
    pub(crate) fn linkage(&self) -> Arc<parser::Module> {
        let syntax = &self.syntax;
        Arc::new(parser::Module {
            program: Default::default(),
            top_level_await: syntax.top_level_await,
            requests: syntax.requests.clone(),
            request_info: syntax.request_info.clone(),
            imports: syntax.imports.clone(),
            exports: syntax.exports.clone(),
            star_exports: syntax.star_exports.clone(),
        })
    }
}

/// Re-exports name the original binding, including through import aliases.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Target {
    Local(usize, String),
    Namespace(usize, bool),
}

impl Graph {
    /// Whether the entry or any reachable dependency contains top-level await.
    pub fn is_async(&self) -> bool {
        self.units[0].is_async()
    }

    /// Linked identifiers in dependency-first instantiation order, including
    /// deferred units whose bodies may never be requested. In an async graph
    /// a suspended predecessor can finish after an independent successor.
    pub fn evaluation_order(&self) -> impl Iterator<Item = &str> {
        self.order.iter().map(|&i| self.units[i].id.as_str())
    }

    /// Unambiguous exported names in UTF-16 code unit order.
    pub fn export_names(&self) -> impl Iterator<Item = &str> {
        self.units[0].exports.iter().map(|(name, _)| name.as_str())
    }

    /// Decoded source in evaluation order, for diagnostics and tooling.
    pub fn sources(&self) -> impl Iterator<Item = (&str, &[u16])> {
        self.order.iter().map(|&i| {
            let unit = &self.units[i];
            (unit.id.as_str(), unit.source.as_slice())
        })
    }
}

// Virtual IDs use slash-separated components. Only dot-relative requests
// depend on the referrer. Bare keys have no extension or package probing.
pub(crate) fn resolve(referrer: Option<&str>, specifier: &str) -> Result<String, Error> {
    if specifier.len() > 4096 {
        return Err(Error::Limit);
    }
    let relative = specifier.starts_with("./") || specifier.starts_with("../");
    let base = if relative {
        referrer
            .and_then(|s| s.rsplit_once('/'))
            .map(|(dir, _)| dir)
    } else {
        None
    };
    let absolute = base.is_some_and(|dir| dir.starts_with('/') || dir.is_empty())
        || specifier.starts_with('/');
    let mut parts = Vec::new();
    for part in base
        .into_iter()
        .chain([specifier])
        .flat_map(|s| s.split('/'))
    {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(Error::InvalidSpecifier(specifier.into()));
                }
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() || specifier.ends_with('/') {
        return Err(Error::InvalidSpecifier(specifier.into()));
    }
    let mut id = parts.join("/");
    if absolute {
        id.insert(0, '/')
    }
    if id.len() > 4096 {
        return Err(Error::Limit);
    }
    Ok(id)
}

/// Parse and link only modules reachable from `entry`. Source map keys are
/// normalized virtual IDs. For example `dir/main.js` can request `./dep.js`
/// or `../shared.js`. Bare names address the map directly.
pub fn link<K, V>(entry: &str, sources: &HashMap<K, V>) -> Result<Graph, Error>
where
    K: Eq + Hash + Borrow<str>,
    V: AsRef<str>,
{
    let mut unlimited = usize::MAX;
    let mut graph = link_static(
        (ModuleType::JavaScript, entry),
        sources,
        &Registry::default(),
        &mut unlimited,
    )
    .map_err(|e| match e {
        LoadError::Link(error) => error,
        LoadError::Budget => Error::Limit,
        LoadError::Cached(_) => unreachable!("empty registry"),
    })?;
    // Unrequested sources stay text until the loader runs.
    if graph.units.iter().any(Unit::needs_loader) {
        graph.sources = Some(own_sources(sources)?);
    }
    Ok(graph)
}

pub(crate) type Sources = Arc<HashMap<String, String>>;

// A script can import keys constructed at runtime. Snapshot the same
// bounded input as a module graph, leaving all parsing to the first job.
pub(crate) fn own_sources<K, V>(sources: &HashMap<K, V>) -> Result<Sources, Error>
where
    K: Eq + Hash + Borrow<str>,
    V: AsRef<str>,
{
    if sources.len() > 1024 {
        return Err(Error::Limit);
    }
    let mut bytes = 4 * 1024 * 1024usize;
    let mut owned = HashMap::new();
    for (key, text) in sources {
        let id = key.borrow();
        if id.len() > 4096 {
            return Err(Error::Limit);
        }
        let text = text.as_ref();
        bytes = bytes.checked_sub(text.len()).ok_or(Error::Limit)?;
        owned.insert(id.to_owned(), text.to_owned());
    }
    Ok(Arc::new(owned))
}

pub(crate) fn link_static<K, V>(
    entry: (ModuleType, &str),
    sources: &HashMap<K, V>,
    registry: &Registry,
    budget: &mut usize,
) -> Result<Graph, LoadError>
where
    K: Eq + Hash + Borrow<str>,
    V: AsRef<str>,
{
    let mut units = Vec::new();
    let mut ids = HashMap::new();
    let mut pending = vec![((entry.0, resolve(None, entry.1)?), None)];
    ids.insert(pending[0].0.clone(), 0);
    let mut remaining_source = 4 * 1024 * 1024usize;
    let mut remaining_requests = 16384usize;
    while units.len() < pending.len() {
        let ((kind, id), referrer) = &pending[units.len()];
        let key = kind.key(id);
        let text = sources
            .get(id.as_str())
            .ok_or_else(|| Error::MissingModule {
                specifier: id.clone(),
                referrer: referrer.clone(),
            })?
            .as_ref();
        remaining_source = remaining_source
            .checked_sub(text.len())
            .ok_or(Error::Limit)?;
        if let Some(reason) = registry.syntax_errors.get(&key) {
            return Err(LoadError::Cached(reason.clone()));
        }
        // As the engine's shell does, a WebAssembly module is known by its
        // first bytes, given here as the code units of the same values.
        let binary = *kind == ModuleType::JavaScript && text.starts_with("\0asm");
        let (source, syntax) = if let Some(old) = registry.instances.get(&key) {
            let record = &old.linkage;
            let cost = 1 + record.requests.len() + record.imports.len() + record.exports.len();
            *budget = budget.checked_sub(cost).ok_or(LoadError::Budget)?;
            (Vec::new(), record.clone())
        } else {
            *budget = budget
                .checked_sub(text.len() + 1)
                .ok_or(LoadError::Budget)?;
            let source: Vec<_> = text.encode_utf16().collect();
            let syntax = match binary {
                true => wasm::record(id, &source)?,
                false => kind.parse(id, &source)?,
            };
            (source, Arc::new(syntax))
        };
        let id = id.clone();
        let kind = *kind;
        remaining_requests = remaining_requests
            .checked_sub(syntax.requests.len())
            .ok_or(Error::Limit)?;
        let mut dependencies = Vec::with_capacity(syntax.requests.len());
        for (request, info) in syntax.requests.iter().zip(&syntax.request_info) {
            let Some(request_type) = ModuleType::request(info) else {
                return Err(Error::UnsupportedRequest {
                    module: id.clone(),
                    specifier: request.clone(),
                    span: info.span,
                }
                .into());
            };
            let key = (request_type, resolve(Some(&id), request)?);
            // Explicit virtual bindings are valid, even for a bare name.
            // Otherwise use the shell's error for a bare Wasm import before
            // queuing it as if it were a missing relative file.
            if binary
                && !request.starts_with('/')
                && !request.starts_with("./")
                && !request.starts_with("../")
                && !sources.contains_key(key.1.as_str())
            {
                return Err(Error::Wasm {
                    module: id.clone(),
                    class: "TypeError",
                    message: format!(r#"Module specifier, '{request}' is not absolute and does not start with "./" or "../". Referenced from: {id}"#),
                }.into());
            }
            if pending.len() >= 1024 && !ids.contains_key(&key) {
                return Err(Error::Limit.into());
            }
            let target = ids.entry(key.clone()).or_insert_with(|| {
                let index = pending.len();
                pending.push((key, Some(id.clone())));
                index
            });
            dependencies.push(*target);
        }
        units.push(Unit {
            key,
            kind,
            binary,
            deferred: false,
            id,
            source,
            syntax,
            dependencies,
            requested: None,
            async_dependencies: Vec::new(),
            cycle_root: units.len(),
            imports: HashMap::new(),
            exports: Vec::new(),
        });
    }
    resolve_bindings(&mut units)?;
    schedule::defer(&mut units)?;
    let mut order = postorder(&units);
    schedule::prepare(&mut units, &order);
    // The VM uses the final body as the entry. Move it only after SCC
    // discovery, which requires the original DFS finishing order.
    order.retain(|&i| i != 0);
    order.push(0);
    Ok(Graph {
        units,
        order,
        sources: None,
    })
}

// Mark on entry, append on exit. Back edges never recurse through Rust.
fn postorder(units: &[Unit]) -> Vec<usize> {
    let mut seen = vec![false; units.len()];
    let mut order = Vec::with_capacity(units.len());
    // Disconnected deferred subgraphs still need instantiation. The entry
    // remains last, as required by the evaluation checkpoint.
    for start in 0..units.len() {
        if std::mem::replace(&mut seen[start], true) {
            continue;
        }
        let mut stack = vec![(start, 0)];
        while let Some((module, next)) = stack.last_mut() {
            if let Some(&dependency) = units[*module].dependencies.get(*next) {
                *next += 1;
                if !std::mem::replace(&mut seen[dependency], true) {
                    stack.push((dependency, 0))
                }
            } else {
                order.push(*module);
                stack.pop();
            }
        }
    }
    order
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resolution<'a> {
    Local(usize, &'a str),
    Namespace(usize, bool),
    Ambiguous,
}

type Exports<'a> = HashMap<&'a str, Resolution<'a>>;

// Propagate terminal bindings backwards along named and star re-exports.
// Each name progresses at most twice, from absent to unique to ambiguous.
// A path that loops without reaching a terminal never creates a binding.
fn propagate(units: &[Unit]) -> Result<Vec<Exports<'_>>, Error> {
    let mut explicit = vec![HashSet::new(); units.len()];
    let mut aliases: HashMap<(usize, &str), Vec<(usize, &str)>> = HashMap::new();
    let mut stars = vec![Vec::new(); units.len()];
    let mut queue = VecDeque::new();
    let mut tables = vec![Exports::new(); units.len()];
    for (index, unit) in units.iter().enumerate() {
        let imports: HashMap<_, _> = unit
            .syntax
            .imports
            .iter()
            .map(|i| (i.local.as_str(), i))
            .collect();
        for &request in &unit.syntax.star_exports {
            stars[unit.dependencies[request]].push(index);
        }
        for export in &unit.syntax.exports {
            let name = export.name.as_str();
            explicit[index].insert(name);
            let (request, imported) = match &export.source {
                ExportSource::Local(local) => {
                    let Some(i) = imports.get(local.as_str()) else {
                        queue.push_back((index, name, Resolution::Local(index, local)));
                        continue;
                    };
                    (i.request, &i.imported)
                }
                ExportSource::ReExport { request, imported } => (*request, imported),
            };
            let dep = unit.dependencies[request];
            match imported {
                ImportName::Namespace => queue.push_back((
                    index,
                    name,
                    Resolution::Namespace(dep, unit.syntax.request_info[request].deferred),
                )),
                ImportName::Name(key) => aliases.entry((dep, key)).or_default().push((index, name)),
            }
        }
    }
    let mut work = 1usize << 20;
    while let Some((index, name, value)) = queue.pop_front() {
        let resolution = match tables[index].get(name) {
            Some(old) if *old == value || *old == Resolution::Ambiguous => continue,
            Some(_) => Resolution::Ambiguous,
            None => value,
        };
        tables[index].insert(name, resolution);
        let named = aliases.get(&(index, name)).map_or(&[][..], Vec::as_slice);
        work = work
            .checked_sub(stars[index].len() + named.len() + 1)
            .ok_or(Error::Limit)?;
        for &(to, alias) in named {
            queue.push_back((to, alias, resolution));
        }
        if name != "default" {
            for &to in &stars[index] {
                if !explicit[to].contains(name) {
                    queue.push_back((to, name, resolution));
                }
            }
        }
    }
    Ok(tables)
}

fn resolve_bindings(units: &mut [Unit]) -> Result<(), Error> {
    let tables = propagate(units)?;
    let mut remaining = 8 * 1024 * 1024usize;
    let mut linked = Vec::new();
    for (index, unit) in units.iter().enumerate() {
        let require = |module: usize, name: &str| match tables[module].get(name) {
            Some(Resolution::Ambiguous) => Err(Error::AmbiguousExport {
                module: units[module].id.clone(),
                name: name.into(),
            }),
            Some(target) => Ok(*target),
            None => Err(Error::MissingExport {
                module: units[module].id.clone(),
                name: name.into(),
            }),
        };
        let mut materialize = |name: &str, target: Resolution<'_>| {
            let len = match target {
                Resolution::Local(_, local) => local.len(),
                _ => 0,
            };
            remaining = remaining
                .checked_sub(32 + name.len() + len)
                .ok_or(Error::Limit)?;
            let target = match target {
                Resolution::Local(id, local) => Target::Local(id, local.into()),
                Resolution::Namespace(id, deferred) => Target::Namespace(id, deferred),
                Resolution::Ambiguous => unreachable!(),
            };
            Ok((name.to_owned(), target))
        };
        let mut imports = HashMap::new();
        for import in &unit.syntax.imports {
            let dep = unit.dependencies[import.request];
            let target = match &import.imported {
                ImportName::Namespace => {
                    Resolution::Namespace(dep, unit.syntax.request_info[import.request].deferred)
                }
                ImportName::Name(name) => require(dep, name)?,
            };
            let (name, target) = materialize(&import.local, target)?;
            imports.insert(name, target);
        }
        for export in &unit.syntax.exports {
            require(index, &export.name)?;
        }
        let mut exports = Vec::new();
        for (&name, &resolution) in &tables[index] {
            if resolution != Resolution::Ambiguous {
                exports.push(materialize(name, resolution)?);
            }
        }
        exports.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
        linked.push((imports, exports));
    }
    for (unit, (imports, exports)) in units.iter_mut().zip(linked) {
        unit.imports = imports;
        unit.exports = exports;
    }
    Ok(())
}
