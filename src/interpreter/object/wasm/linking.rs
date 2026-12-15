// SPDX-License-Identifier: BSD-3-Clause
//! Ordered import initialization. A validated module shares a lookup plan,
//! never the values returned by getters. A getter may recursively instantiate
//! the same module, throw, or replace any later property.

use super::builtins::{CompileOptions, Provided};
use super::calls::Invocation;
use super::names;
use super::*;
use crate::wasm_module::FuncType;

pub(super) struct Plan {
    pub(super) signatures: wasm_exec::Signatures,
    pub(super) types: Vec<FuncType>,
    pub(super) tags: Vec<u32>,
    pub(super) names: Rc<names::Names>,
    reads: Vec<Read>,
}

struct Read {
    module: String,
    name: String,
    desc: ImportDesc,
    /// What the engine gives in place of the import object.
    provided: Option<Provided>,
}

impl Plan {
    pub(super) fn new(bytes: &[u8], options: &CompileOptions) -> Result<Self, Error> {
        let module = wasm_module::parse(bytes).map_err(|_| Error::Heap)?;
        wasm_exec::check_boundary(&module, true).map_err(|_| Error::Unsupported {
            offset: 0,
            opcode: "wasm reference contract",
        })?;
        // Each tag acquires a distinct JS identity and a traced slot.
        if module.tag_types.len() > 4096 {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "wasm tag limit",
            });
        }
        // One signature can be referenced many times by a tiny module.
        // Bound the total parameter/result lists copied into VM wrappers
        // and tag cells, including functions exposed only through tables.
        let mut slots = 0usize;
        for &index in module.function_types.iter().chain(&module.tag_types) {
            let ty = module.types.get(index as usize).ok_or(Error::Heap)?;
            slots = slots.saturating_add(ty.params.len() + ty.results.len());
            if slots > Limits::default().max_stack_slots {
                return Err(Error::Unsupported {
                    offset: 0,
                    opcode: "wasm call metadata limit",
                });
            }
        }
        let signatures = wasm_exec::Signatures::new(&module);
        let names = Rc::new(names::Names::parse(bytes, &module));
        let reads = module
            .imports
            .into_iter()
            .map(|import| Read {
                provided: options.provides(import.module, import.name),
                module: import.module.to_owned(),
                name: import.name.to_owned(),
                desc: import.desc,
            })
            .collect();
        Ok(Self {
            signatures,
            types: module.types,
            tags: module.tag_types,
            names,
            reads,
        })
    }
}

pub(super) enum Destination {
    Sync,
    Deferred(R),
    Bytes(ObjectRef),
}

enum Phase {
    Initial,
    Module,
    Member,
}

pub(in crate::interpreter) struct Reads {
    realm: Rc<Realm>,
    global: usize,
    source: Rc<[u16]>,
    module: Rc<ModuleData>,
    /// The import object, which a module that imports only what the engine
    /// provides may be without.
    object: Option<ObjectRef>,
    /// The values of the imports that the engine does not provide, for a
    /// module that is imported, whose bindings are read before it is linked.
    supplied: Option<std::vec::IntoIter<R>>,
    values: Vec<R>,
    bindings: Bindings,
    pins: Vec<(u32, Value)>,
    phase: Phase,
    destination: Destination,
    pub(super) prototype: Option<ObjectRef>,
}

pub(in crate::interpreter) enum WasmWork {
    Call(Box<Invocation>),
    Imports(Box<Reads>),
    Construct(Box<construct::Construct>),
    Exception(Box<exceptions::ExceptionWork>),
}

impl Realm {
    pub(in crate::interpreter) fn take_wasm_work(&self) -> Option<WasmWork> {
        self.wasm.pending.take()
    }
}

impl WasmWork {
    pub(in crate::interpreter) fn new(
        realm: &Rc<Realm>,
        cell: &ObjectRef,
        args: Vec<R>,
    ) -> Result<Self, Error> {
        Invocation::new(realm, cell, args).map(Self::Call)
    }

    /// Makes a call the call of a promising function, which settles `promise`.
    pub(super) fn promise_result(&mut self, promise: R) {
        if let Self::Call(call) = self {
            call.promise_result(promise);
        }
    }

    /// The promise a call of a promising function settles.
    pub(in crate::interpreter) fn promise(&self) -> Option<R> {
        match self {
            Self::Call(call) => call.promise(),
            _ => None,
        }
    }

    /// The stack trace lines of the Wasm frames this frame runs, innermost
    /// first.
    pub(in crate::interpreter) fn stack_lines(&self) -> Result<Vec<String>, Error> {
        match self {
            Self::Call(call) => call.stack_lines(),
            _ => Ok(Vec::new()),
        }
    }

    pub(in crate::interpreter) fn global(&self) -> usize {
        match self {
            Self::Call(call) => call.global(),
            Self::Construct(c) => c.global,
            Self::Exception(e) => e.global,
            Self::Imports(work) => work.global,
        }
    }

    pub(in crate::interpreter) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        match self {
            Self::Call(call) => call.trace(trace),
            Self::Construct(c) => c.trace(trace),
            Self::Exception(e) => e.trace(trace),
            Self::Imports(work) => {
                if let Some(object) = &work.object {
                    trace.register(&R::Object(object.clone()));
                }
                for input in &work.values {
                    trace.register(input);
                }
                if let Some(proto) = &work.prototype {
                    trace.register(&R::Object(proto.clone()));
                }
                match &work.destination {
                    Destination::Deferred(promise) => trace.register(promise),
                    Destination::Bytes(module) => trace.register(&R::Object(module.clone())),
                    Destination::Sync => {}
                }
            }
        }
    }

    // Module-form instantiate performs observable Gets now, but still
    // returns a rejected promise for an abrupt completion in a child frame.
    pub(in crate::interpreter) fn rejection(&self) -> Option<(Rc<Realm>, R)> {
        if let Self::Construct(work) = self {
            return work.rejection();
        }
        if let Self::Imports(work) = self
            && let Destination::Deferred(promise) = &work.destination
        {
            return Some((Rc::clone(&work.realm), promise.clone()));
        }
        None
    }

    pub(in crate::interpreter) fn advance(
        &mut self,
        value: R,
        site: Site<'_>,
    ) -> Result<WasmStep, Error> {
        let work = match self {
            Self::Call(call) => return call.advance(value, site),
            Self::Construct(c) => {
                let step = c.advance(value, site)?;
                // Instantiating a module goes on to read its imports.
                if let Some(next) = c.realm().take_wasm_work() {
                    *self = next;
                    return self.advance(UNDEFINED, site);
                }
                return Ok(step);
            }
            Self::Exception(e) => return e.advance(value, site),
            Self::Imports(work) => work,
        };
        let result = work.advance(value, site);
        if let Some(next) = work.realm.take_wasm_work() {
            result?;
            let Self::Call(mut start) = next else {
                return Err(Error::Heap);
            };
            let result = start.advance(UNDEFINED, site);
            *self = Self::Call(start);
            return result;
        }
        result
    }
}

impl Drop for Reads {
    fn drop(&mut self) {
        self.realm.extern_unpin(&self.pins);
    }
}

impl Reads {
    /// Checks and binds the value of the next import.
    fn member(&mut self, mut value: R, offset: usize) -> Result<(), Error> {
        let (source, realm, module) = (
            Rc::clone(&self.source),
            Rc::clone(&self.realm),
            Rc::clone(&self.module),
        );
        let site = Site {
            offset,
            text: &source,
        };
        let runtime = Runtime::new(&realm);
        let plan = &module.plan;
        let read = plan.reads.get(self.values.len()).ok_or(Error::Heap)?;
        if let ImportDesc::Tag(index) = read.desc {
            let ty = plan.types.get(index as usize).ok_or(Error::Heap)?;
            let Some(tag) = value.object().ok().and_then(ObjectRef::tag) else {
                return Err(runtime.wasm_error(
                    "LinkError",
                    &format!(
                        "Tag import {}:{} is not an instance of WebAssembly.Tag",
                        read.module, read.name
                    ),
                    site,
                ));
            };
            let expected = plan.signatures.get(index).ok_or(Error::Heap)?;
            let same = match &tag.signature {
                Some(actual) => expected.matches(actual),
                None => {
                    tag.params == ty.params
                        && tag
                            .declared
                            .iter()
                            .enumerate()
                            .all(|(i, &ty)| expected.slot(false, i) == Some(ty))
                }
            };
            if !same {
                return Err(runtime.wasm_error("LinkError",&format!("imported Tag {}:{} signature doesn't match the imported WebAssembly Tag's signature",read.module,read.name),site));
            }
        }
        // Each binding of a `Suspending` object has its own function.
        if matches!(read.desc, ImportDesc::Func(_))
            && let Some(function) = runtime.wasm_suspending_import(&value)?
        {
            value = function;
        }
        if let ImportDesc::Func(index) = read.desc {
            let signature = plan.signatures.get(index).ok_or(Error::Heap)?;
            let callable = match &value {
                R::Object(o) if o.is_callable()? => o,
                _ => {
                    return Err(runtime.wasm_error(
                        "LinkError",
                        &format!(
                            "import function {}:{} must be callable",
                            read.module, read.name
                        ),
                        site,
                    ));
                }
            };
            if let Some(function) = callable.wasm_function()
                && !signature.matches(&function.signature)
            {
                return Err(runtime.wasm_error("LinkError",&format!("imported function {}:{} signature doesn't match the provided WebAssembly function's signature",read.module,read.name),site));
            }
        }
        let result = runtime.wasm_bind(
            plan,
            &mut self.bindings,
            self.values.len(),
            wasm_module::Import {
                module: &read.module,
                name: &read.name,
                desc: read.desc,
            },
            value.clone(),
            site,
        );
        self.pins.extend(self.realm.extern_pin());
        self.realm.extern_settle();
        result?;
        self.values.push(value);
        Ok(())
    }

    fn advance(&mut self, value: R, site: Site<'_>) -> Result<WasmStep, Error> {
        let (source, realm, module) = (
            Rc::clone(&self.source),
            Rc::clone(&self.realm),
            Rc::clone(&self.module),
        );
        let site = Site {
            offset: site.offset,
            text: &source,
        };
        let runtime = Runtime::new(&realm);
        let plan = &module.plan;
        let at = self.values.len();
        let get = |object: R, key: &str| {
            Ok(WasmStep::Run(
                BuiltinFrame::WasmGet,
                UNDEFINED,
                vec![object, R::text(key)],
            ))
        };
        match self.phase {
            Phase::Initial => {}
            Phase::Module => {
                let read = plan.reads.get(at).ok_or(Error::Heap)?;
                if !matches!(value, R::Object(_)) {
                    return Err(runtime.wasm_error(
                        "TypeError",
                        &format!("import {}:{} must be an object", read.module, read.name),
                        site,
                    ));
                }
                self.phase = Phase::Member;
                return get(value, &read.name);
            }
            Phase::Member => self.member(value, site.offset)?,
        }
        while let Some(next) = plan.reads.get(self.values.len()) {
            let Some(provided) = next.provided else {
                if let Some(supplied) = &mut self.supplied {
                    let value = supplied.next().ok_or(Error::Heap)?;
                    self.member(value, site.offset)?;
                    continue;
                }
                self.phase = Phase::Module;
                let object = self.object.clone().ok_or(Error::Heap)?;
                return get(R::Object(object), &next.module);
            };
            let value = runtime.wasm_provided(provided, &next.name)?;
            let result = runtime.wasm_bind(
                plan,
                &mut self.bindings,
                self.values.len(),
                wasm_module::Import {
                    module: &next.module,
                    name: &next.name,
                    desc: next.desc,
                },
                value.clone(),
                site,
            );
            self.pins.extend(self.realm.extern_pin());
            self.realm.extern_settle();
            result?;
            self.values.push(value);
        }
        let result = runtime.wasm_link_values(
            &module,
            std::mem::take(&mut self.bindings),
            &mut self.pins,
            &self.destination,
            site,
        );
        self.realm.extern_settle();
        let result = result?;
        if let Some(prototype) = &self.prototype {
            self.realm
                .space
                .set_prototype_of(result.object()?.identity(), Some(prototype.identity()))
                .map_err(|_| Error::Heap)?;
        }
        Ok(WasmStep::Done(result))
    }
}

impl Runtime<'_> {
    /// Links a module with the values of its imports that the engine does not
    /// provide, in import order, and no import object.
    pub(super) fn wasm_link_supplied(
        &self,
        module: Rc<ModuleData>,
        values: Vec<R>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if module.plan.reads.is_empty() {
            return self.wasm_read_imports(module, None, Destination::Sync, site);
        }
        let realm = self.realm();
        let mut reads = Reads {
            realm: Rc::clone(realm),
            global: realm.current_global(),
            source: site.text.into(),
            module,
            object: None,
            supplied: Some(values.into_iter()),
            values: vec![],
            bindings: Bindings::default(),
            pins: vec![],
            phase: Phase::Initial,
            destination: Destination::Sync,
            prototype: None,
        };
        match reads.advance(UNDEFINED, site)? {
            WasmStep::Done(instance) => Ok(instance),
            _ => Err(Error::Heap),
        }
    }

    pub(super) fn wasm_read_imports(
        &self,
        module: Rc<ModuleData>,
        object: Option<ObjectRef>,
        destination: Destination,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if module.plan.reads.is_empty() {
            return self.wasm_link_values(
                &module,
                Bindings::default(),
                &mut vec![],
                &destination,
                site,
            );
        }
        if object.is_none() && module.plan.reads.iter().any(|read| read.provided.is_none()) {
            return Err(self.throw_type_error(
                "can't make WebAssembly.Instance because there is no imports Object and the WebAssembly.Module requires imports",
                site,
            ));
        }
        let realm = self.realm();
        let reads = Reads {
            realm: Rc::clone(realm),
            global: realm.current_global(),
            source: site.text.into(),
            module,
            object,
            supplied: None,
            values: vec![],
            bindings: Bindings::default(),
            pins: vec![],
            phase: Phase::Initial,
            destination,
            prototype: None,
        };
        realm
            .wasm
            .pending
            .replace(Some(WasmWork::Imports(Box::new(reads))));
        Ok(UNDEFINED)
    }

    fn wasm_link_values(
        &self,
        module: &Rc<ModuleData>,
        bindings: Bindings,
        pins: &mut Vec<(u32, Value)>,
        destination: &Destination,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let linking = self.wasm_link(module, bindings, site)?;
        match destination {
            Destination::Deferred(promise) => self.wasm_queue_linked(
                promise.clone(),
                Rc::clone(module),
                linking,
                std::mem::take(pins),
                site,
            ),
            Destination::Sync => self.wasm_complete(module, linking, site),
            Destination::Bytes(cell) => {
                let instance = self.wasm_complete(module, linking, site)?;
                self.wasm_pair(cell, instance)
            }
        }
    }
}
