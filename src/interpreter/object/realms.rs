// SPDX-License-Identifier: BSD-3-Clause
//! All globals in one execution use the same object space and symbol registry.
//! The heap protects their intrinsic graphs until the execution is released.
//! Store handles here so a global referring to itself never owns the VM.
use super::*;
use crate::property::Descriptor;
use prototypes::Prototypes;

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);
const MAX_GLOBALS: usize = 32;
const GLOBAL_COST: usize = 256;

#[derive(Default)]
pub(super) struct Globals {
    pub(super) loadable: Cell<bool>,
    pub(super) shell: Cell<bool>,
    /// A long-lived embedding realm: global script lexicals, no shell globals.
    pub(super) session: Cell<bool>,
    /// An embedder named its source, so errors record where they were made.
    pub(super) located: Cell<bool>,
    // What scripts see in place of the global object, for a global object
    // with a C class. The embedder keeps the cell alive.
    pub(super) view: Cell<Option<Value>>,
    current: Cell<usize>,
    suspended: RefCell<Vec<LocalState>>,
    pub(super) initializing: Cell<bool>,
    pub(super) roots: RefCell<Vec<Prototypes>>,
    /// Built-in namespace objects whose installed members are class storage,
    /// not script-added properties. The optional key set is the baseline; a
    /// value without one, such as the global object, never reports custom
    /// properties in the pinned shell.
    namespaces: RefCell<HashMap<Value, Option<std::collections::HashSet<PropertyKey>>>>,
    owners: RefCell<HashMap<Value, usize>>,
    object_globals: RefCell<HashMap<Value, usize>>,
}

impl Globals {
    pub(super) fn register_namespace(
        &self,
        value: Value,
        keys: Option<std::collections::HashSet<PropertyKey>>,
    ) {
        self.namespaces.borrow_mut().insert(value, keys);
    }

    pub(super) fn namespace_keys(
        &self,
        value: Value,
    ) -> Option<Option<std::collections::HashSet<PropertyKey>>> {
        self.namespaces.borrow().get(&value).cloned()
    }
}

#[derive(Default)]
struct LocalState {
    regexp: regex_legacy::LegacyRegExpState,
    random: Option<weak_random::WeakRandom>,
}

impl Realm {
    pub(in crate::interpreter) fn enable_shell(&self, shell: bool, loadable: bool) {
        self.globals.loadable.set(loadable);
        self.globals.shell.set(shell);
    }

    /// Keep global lexical declarations across scripts without exposing any
    /// shell global. Call before the realm's first use.
    pub(in crate::interpreter) fn enable_session(&self) {
        self.globals.session.set(true);
    }

    pub(in crate::interpreter) fn locate_errors(&self) {
        self.globals.located.set(true);
    }

    pub(in crate::interpreter) fn traces_errors(&self) -> bool {
        self.globals.shell.get() || self.globals.located.get()
    }

    pub(super) fn install_shell_globals(
        self: &Rc<Self>,
        roots: &mut Prototypes,
    ) -> Result<(), ObjError> {
        let json = self.space.new_object(Some(roots.object))?;
        self.define_tag(json, "JSON")?;
        let define = |object, name: &str, value| {
            self.space.define_own_property(
                object,
                &name.into(),
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )
        };
        define(roots.global, "JSON", json)?;
        for (name, frame) in [
            ("parse", BuiltinFrame::JsonParse),
            ("stringify", BuiltinFrame::JsonStringify),
            ("isRawJSON", BuiltinFrame::IsRawJson),
            ("rawJSON", BuiltinFrame::RawJson),
        ] {
            let method = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::Builtin(frame),
            )?;
            define(json, name, method)?;
        }
        let json_keys = self.space.own_keys(json)?;
        self.globals
            .register_namespace(json, Some(json_keys.into_iter().collect()));
        let install = |name| {
            let method = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::Builtin(BuiltinFrame::Global(name)),
            )?;
            define(roots.global, name, method)
        };
        for name in [
            "encodeURI",
            "encodeURIComponent",
            "decodeURI",
            "decodeURIComponent",
            "escape",
            "unescape",
        ] {
            install(name)?;
        }
        // Dynamic code in an embedding still has ECMAScript globals.
        // Only the shell gets test controls and host services.
        self.install_constructors(roots)?;
        self.install_builtin_methods(roots)?;
        if self.globals.shell.get() {
            let dollar = self.space.new_object(Some(roots.object))?;
            define(roots.global, "$", dollar)?;
            define(roots.global, "$262", dollar)?;
            let agent = self.space.new_object(Some(roots.object))?;
            self.space.define_own_property(
                dollar,
                &"agent".into(),
                &Descriptor::data(Some(agent), Some(true), Some(true), Some(true)),
            )?;
            for &method in AgentMethod::ALL {
                let function = self.dynamic_intrinsic(
                    roots.function_prototype,
                    method.name(),
                    HostConstructor::Builtin(BuiltinFrame::Agent(method)),
                )?;
                define(agent, method.name(), function)?;
            }
            for (owner, name, op) in [
                (roots.global, "releaseWeakRefs", WeakOp::Release),
                (dollar, "clearKeptObjects", WeakOp::Release),
                (
                    roots.global,
                    "finalizationRegistryLiveCount",
                    WeakOp::Count { dead: false },
                ),
                (
                    roots.global,
                    "finalizationRegistryDeadCount",
                    WeakOp::Count { dead: true },
                ),
            ] {
                let f = self.dynamic_intrinsic(
                    roots.function_prototype,
                    name,
                    HostConstructor::Builtin(BuiltinFrame::WeakReference(op)),
                )?;
                define(owner, name, f)?;
            }
            self.space.define_own_property(
                dollar,
                &"global".into(),
                &Descriptor::data(Some(roots.global), Some(true), Some(true), Some(true)),
            )?;
            let create_realm = self.dynamic_intrinsic(
                roots.function_prototype,
                "createRealm",
                HostConstructor::CreateRealm,
            )?;
            self.space.define_own_property(
                dollar,
                &"createRealm".into(),
                &Descriptor::data(Some(create_realm), Some(true), Some(true), Some(true)),
            )?;
            let global_object_for = self.dynamic_intrinsic(
                roots.function_prototype,
                "globalObjectFor",
                HostConstructor::Builtin(BuiltinFrame::DollarGlobalObjectFor),
            )?;
            self.space.define_own_property(
                dollar,
                &"globalObjectFor".into(),
                &Descriptor::data(Some(global_object_for), Some(true), Some(true), Some(true)),
            )?;
            let gc = self.dynamic_intrinsic(
                roots.function_prototype,
                "gc",
                HostConstructor::Builtin(BuiltinFrame::Global("gc")),
            )?;
            define(dollar, "gc", gc)?;
            let detach = self.dynamic_intrinsic(
                roots.function_prototype,
                "detachArrayBuffer",
                HostConstructor::Builtin(BuiltinFrame::Global("transferArrayBuffer")),
            )?;
            // Pinned jsc.cpp adds this method with PropertyAttribute::None.
            self.space.define_own_property(
                dollar,
                &"detachArrayBuffer".into(),
                &Descriptor::data(Some(detach), Some(true), Some(true), Some(true)),
            )?;
            let eval_script = self.dynamic_intrinsic(
                roots.function_prototype,
                "evalScript",
                HostConstructor::Builtin(BuiltinFrame::DollarEvalScript),
            )?;
            self.space.define_own_property(
                dollar,
                &"evalScript".into(),
                &Descriptor::data(Some(eval_script), Some(true), Some(true), Some(true)),
            )?;
            define(roots.global, "testLoopCount", Value::int32(10_000))?;
            define(roots.global, "wasmTestLoopCount", Value::int32(10_000))?;
            for name in [
                "gc",
                "fullGC",
                "edenGC",
                "describe",
                "isRope",
                "is8BitString",
                "hasCustomProperties",
                "gcHeapSize",
                "getRandomSeed",
                "setRandomSeed",
                "callerSourceOrigin",
                "jscStack",
                "createHeapBigInt",
                "isHeapBigInt",
                "transferArrayBuffer",
                "noInline",
                "neverInlineFunction",
                "noDFG",
                "noFTL",
                "noOSRExitFuzzing",
                "optimizeNextInvocation",
                "OSRExit",
                "predictInt32",
                "numberOfDFGCompiles",
                "isFinalTier",
                "ensureArrayStorage",
                "isInt32",
                "isPureNaN",
                "fiatInt52",
                "version",
                "is32BitPlatform",
                "platformSupportsSamplingProfiler",
                "reoptimizationRetryCount",
                "totalCompileTime",
            ] {
                install(name)?;
            }
            roots.buffers = Some(self.install_buffers(roots)?);
            self.install_atomics(roots)?;
            if crate::wasm::Feature::WebAssembly.enabled() {
                roots.wasm = Some(self.install_wasm_namespace(roots)?);
            }
            // Script-goal evaluation keeps global lexical declarations even
            // when the shell has no file loader.
            roots.script_lexicals = Some(self.space.new_object(None)?);
            if self.globals.loadable.get() {
                let load = self.dynamic_intrinsic(
                    roots.function_prototype,
                    "load",
                    HostConstructor::Load,
                )?;
                define(roots.global, "load", load)?;
            }
            for (name, frame) in [
                ("runString", BuiltinFrame::RunString),
                (
                    "checkModuleSyntax",
                    BuiltinFrame::CheckSourceSyntax(crate::parser::ParseGoal::Module),
                ),
                (
                    "checkScriptSyntax",
                    BuiltinFrame::CheckSourceSyntax(crate::parser::ParseGoal::Script),
                ),
            ] {
                let method = self.dynamic_intrinsic(
                    roots.function_prototype,
                    name,
                    HostConstructor::Builtin(frame),
                )?;
                define(roots.global, name, method)?;
            }
            let name = "createGlobalObject";
            let function = self.dynamic_intrinsic(
                roots.function_prototype,
                name,
                HostConstructor::CreateGlobalObject,
            )?;
            // `setTimeout` is a function of each shell global, owned by it
            // like `print`: a second realm has its own, with its own identity.
            let timeout = self.promise_function(
                roots.function_prototype,
                crate::objects::promise::Function::SetTimeout,
                "setTimeout",
                2,
            )?;
            let quit = self.promise_function(
                roots.function_prototype,
                crate::objects::promise::Function::Quit,
                "quit",
                0,
            )?;
            for (key, value) in [
                (name, function),
                ("quit", quit),
                ("print", roots.print),
                ("drainMicrotasks", roots.drain),
                ("setTimeout", timeout),
            ] {
                self.space.define_own_property(
                    roots.global,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
                )?;
            }
        } else if self.globals.session.get() {
            roots.buffers = Some(self.install_buffers(roots)?);
            self.install_atomics(roots)?;
            roots.script_lexicals = Some(self.space.new_object(None)?);
        }
        Ok(())
    }

    // Direct calls can be statically lowered. Property reads through a
    // different global need actual function objects with stable identities.
    fn install_constructors(self: &Rc<Self>, roots: &Prototypes) -> Result<(), ObjError> {
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        define(roots.global, "Symbol", roots.symbol, true)?;
        Ok(())
    }

    pub(super) fn build_global(self: &Rc<Self>) -> Result<Prototypes, Error> {
        self.globals.initializing.set(true);
        let result = self.init_prototypes();
        self.globals.initializing.set(false);
        let roots = result.map_err(|_| Error::Heap)?;
        self.globals.register_namespace(roots.global, None);
        let mut all = self.globals.roots.borrow_mut();
        let index = all.len();
        all.push(roots);
        self.globals
            .suspended
            .borrow_mut()
            .push(LocalState::default());
        let mut owners = self.globals.owners.borrow_mut();
        for &value in self
            .host_constructors
            .borrow()
            .keys()
            .chain(self.collection_functions.borrow().keys())
        {
            if let std::collections::hash_map::Entry::Vacant(entry) = owners.entry(value) {
                entry.insert(index);
                // Only named functions should inherit Function.prototype's
                // empty name and length defaults.
                let named = self.host_constructors.borrow().contains_key(&value)
                    || matches!(
                        self.collection_functions.borrow().get(&value),
                        Some((
                            _,
                            CollectionFunction::NumberStatic(_)
                                | CollectionFunction::BigIntStatic(_)
                                | CollectionFunction::PrimitivePrototype(_)
                        ))
                    );
                // A named callable already installed in a non-shell realm
                // needs the same Function.prototype methods as in the shell.
                if value != roots.function_prototype
                    && named
                    && self
                        .space
                        .get_prototype_of(value)
                        .map_err(|_| Error::Heap)?
                        == Some(roots.object)
                {
                    self.space
                        .set_prototype_of(value, Some(roots.function_prototype))
                        .map_err(|_| Error::Heap)?;
                }
            }
        }
        // No script has run in the new realm yet. Snapshot only its
        // initial native labels, never re-read a previous realm's names.
        for (&id, &owner) in owners.iter() {
            if owner == index {
                self.capture_native_name(id)?;
            }
        }
        Ok(roots)
    }

    pub(super) fn register_owner(&self, id: Value) {
        let global = if self.globals.initializing.get() {
            self.globals.roots.borrow().len()
        } else {
            self.current_global()
        };
        self.globals.owners.borrow_mut().insert(id, global);
    }

    pub(super) fn prune_owners(&self, deaths: Option<&[crate::heap::Handle]>) {
        self.prune_table(&self.globals.owners, deaths);
        self.prune_table(&self.globals.object_globals, deaths);
    }

    /// Records the shell global that an object first appeared in. Only the
    /// shell exposes `globalObjectFor`, so embeddings never pay for this map,
    /// and objects created in the default global `0` stay implicit until a
    /// secondary global is entered.
    pub(super) fn register_object_global(&self, id: Value) {
        if !self.globals.shell.get() {
            return;
        }
        let global = self.current_global();
        if global == 0 {
            return;
        }
        self.globals
            .object_globals
            .borrow_mut()
            .entry(id)
            .or_insert(global);
    }

    fn global_root(self: &Rc<Self>, index: usize) -> Result<R, Error> {
        let global = self
            .globals
            .roots
            .borrow()
            .get(index)
            .ok_or(Error::Heap)?
            .global;
        self.load(global)
    }

    fn global_index_for_root(&self, id: Value) -> Option<usize> {
        self.globals
            .roots
            .borrow()
            .iter()
            .position(|roots| roots.roots().any(|root| root == id))
    }

    /// `$.globalObjectFor(value)`: the global of the object's realm, following
    /// a bound target as JavaScriptCore does. Primitives have no global.
    pub(in crate::interpreter) fn global_object_for(
        self: &Rc<Self>,
        value: &R,
    ) -> Result<R, Error> {
        let R::Object(object) = value else {
            return Ok(UNDEFINED);
        };
        let mut object = object.clone();
        while let Some(target) = object.bound_target() {
            object = self.load(target)?.object()?.clone();
        }
        if object.is_proxy() {
            let index = self
                .globals
                .object_globals
                .borrow()
                .get(&object.identity())
                .copied()
                .unwrap_or(0);
            return self.global_root(index);
        }
        if let Some(info) = object.callback_info() {
            return self.global_root(info.global);
        }
        let mut id = Some(object.identity());
        while let Some(current) = id {
            if let Some(index) = self.global_index_for_root(current) {
                return self.global_root(index);
            }
            id = self
                .space
                .get_prototype_of(current)
                .map_err(|_| Error::Heap)?;
        }
        let index = self
            .globals
            .object_globals
            .borrow()
            .get(&object.identity())
            .copied();
        if let Some(index) = index {
            return self.global_root(index);
        }
        if let Some(index) = self.intrinsic_global(&object) {
            return self.global_root(index);
        }
        self.global_root(0)
    }

    pub(in crate::interpreter) fn current_global(&self) -> usize {
        self.globals.current.get()
    }

    pub(in crate::interpreter) fn intrinsic_global(&self, object: &ObjectRef) -> Option<usize> {
        self.intrinsic_global_cell(object.identity())
    }

    pub(in crate::interpreter) fn intrinsic_global_cell(&self, id: Value) -> Option<usize> {
        self.globals.owners.borrow().get(&id).copied()
    }

    // The interpreter enters the callee before allocating its receiver,
    // arguments or promise. Each resume selects the saved activation again.
    pub(in crate::interpreter) fn enter_global(&self, index: usize) {
        let previous = self.globals.current.replace(index);
        if previous == index {
            return;
        }
        self.prototypes
            .set(Some(self.globals.roots.borrow()[index]));
        let mut states = self.globals.suspended.borrow_mut();
        states[previous] = LocalState {
            regexp: self.legacy_regexp.take(),
            random: self.weak_random.take(),
        };
        let next = std::mem::take(&mut states[index]);
        self.legacy_regexp.replace(next.regexp);
        self.weak_random.set(next.random);
    }

    // When new.target.prototype is not an object, GetPrototypeFromConstructor
    // falls back to the intrinsic in new.target's realm, even under Reflect.
    pub(super) fn constructor_roots(self: &Rc<Self>, target: &R) -> Result<Prototypes, Error> {
        let mut object = target.object()?.clone();
        // GetFunctionRealm follows transparent wrappers without re-reading prototype.
        loop {
            let next = if let Some(target) = object.bound_target() {
                target
            } else if object.is_proxy() {
                match self.space.live_proxy(object.identity()) {
                    Ok(slots) => slots.target,
                    Err(ObjError::TypeError(_)) => {
                        self.refuse("TypeError", "Cannot get function realm from revoked Proxy");
                        return Err(Error::Property);
                    }
                    Err(_) => return Err(Error::Heap),
                }
            } else {
                break;
            };
            object = self.root(next)?;
        }
        let owner = object
            .callback_info()
            .map(|c| c.global)
            .or_else(|| self.intrinsic_global(&object))
            .ok_or(Error::Unsupported {
                offset: 0,
                opcode: "constructor realm",
            })?;
        Ok(self.globals.roots.borrow()[owner])
    }

    pub(in crate::interpreter) fn create_global(
        self: &Rc<Self>,
        budget: &mut usize,
        offset: usize,
    ) -> Result<R, Error> {
        if !self.globals.shell.get() || self.globals.roots.borrow().len() >= MAX_GLOBALS {
            return Err(Error::Unsupported {
                offset,
                opcode: "shell global limit",
            });
        }
        *budget = budget
            .checked_sub(GLOBAL_COST)
            .ok_or(Error::BudgetExceeded(offset))?;
        self.collect()?;
        self.load(self.build_global()?.global)
    }

    /// The array belongs to the fresh global. Its elements keep their
    /// original identities, including callbacks and objects from other globals.
    pub(in crate::interpreter) fn run_string_global(
        self: &Rc<Self>,
        extra: &[R],
        budget: &mut usize,
        offset: usize,
    ) -> Result<R, Error> {
        *budget = budget
            .checked_sub(extra.len())
            .ok_or(Error::BudgetExceeded(offset))?;
        let caller = self.current_global();
        let index = self.globals.roots.borrow().len();
        let global = self.create_global(budget, offset)?;
        self.enter_global(index);
        let arguments = Runtime::new(self).array(extra.to_vec());
        self.enter_global(caller);
        if !self
            .space
            .create_data_property(
                global.object()?.identity(),
                &"arguments".into(),
                arguments?.object()?.identity(),
            )
            .map_err(|_| Error::Heap)?
        {
            return Err(Error::Heap);
        }
        Ok(global)
    }

    /// `$.createRealm()`: a new global and the dollar object that belongs to it.
    pub(in crate::interpreter) fn create_realm(
        self: &Rc<Self>,
        budget: &mut usize,
        offset: usize,
    ) -> Result<R, Error> {
        let global = self.create_global(budget, offset)?;
        let R::Object(object) = global else {
            return Err(Error::Heap);
        };
        object.get(&"$".encode_utf16().collect::<Vec<_>>())
    }

    /// The internal script-goal evaluator for this realm's global named by
    /// `value`. Scripts may replace the global `eval` property, so evalScript
    /// uses its own intrinsic. `None` when `value` is not one of the globals.
    pub(super) fn eval_script_function_for_global(&self, value: &R) -> Option<Value> {
        let R::Object(object) = value else {
            return None;
        };
        let id = object.identity();
        self.globals
            .roots
            .borrow()
            .iter()
            .find(|roots| roots.global == id)
            .map(|roots| roots.eval_script_function())
    }
}
