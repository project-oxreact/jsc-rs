// SPDX-License-Identifier: BSD-3-Clause
//! A function value identifies a code block and a stable lexical parent
//! in the current execution's activation table.
use super::*;
use crate::interpreter::stack::{FunctionKind, Link};

#[derive(Clone, Copy)]
pub(in crate::interpreter) struct Callback {
    pub index: usize,
    pub(super) global: usize,
    pub parent: Link,
    pub(super) class_member: bool,
    pub(in crate::interpreter) constructible: bool,
    /// A sloppy ordinary function, which alone has `caller` and `arguments`.
    pub(super) legacy_reflection: bool,
}

use super::function_source::Source;

impl Realm {
    pub(in crate::interpreter) fn callback(
        self: &Rc<Self>,
        index: usize,
        parent: Link,
        kind: &FunctionKind,
        strict: bool,
        info: Option<&crate::interpreter::FunctionInfo>,
        source: impl FnOnce() -> Rc<[u16]>,
    ) -> Result<R, Error> {
        let value = if let FunctionKind::Accessor { length, .. } = kind {
            self.accessor_function(*length)?
        } else {
            self.create(None)?
        };
        if let Some(info) = info
            && !matches!(kind, FunctionKind::FieldInitializer(_))
        {
            self.function_sources
                .borrow_mut()
                .entry(index)
                .or_insert_with(|| Source {
                    text: source(),
                    span: info.span.clone(),
                });
        }
        let properties = match kind {
            FunctionKind::Async { name, length, .. }
            | FunctionKind::Generator { name, length, .. } => Some((name, length)),
            FunctionKind::Ordinary | FunctionKind::Callable | FunctionKind::ClassMethod => {
                info.map(|f| (&f.name, &f.length))
            }
            _ => None,
        };
        if let Some((name, length)) = properties {
            for (key, property) in [
                ("length", Word::from_u32(*length).into()),
                ("name", R::text(name.as_deref().unwrap_or_default())),
            ] {
                self.define_data(
                    &value,
                    R::text(key),
                    property,
                    crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
                    0,
                )?;
            }
        }
        let id = value.object()?.identity();
        let prototype = if let FunctionKind::Generator { is_async, .. } = kind {
            self.install_generator_prototype(id, *is_async)?;
            if *is_async {
                self.prototypes()?.async_generator_function
            } else {
                self.prototypes()?.generator_function
            }
        } else if matches!(kind, FunctionKind::Async { .. }) {
            self.prototypes()?.async_function
        } else {
            self.prototypes()?.function_prototype
        };
        self.space
            .set_prototype_of(id, Some(prototype))
            .map_err(|_| Error::Heap)?;
        // Class declarations define their own read-only prototype in bytecode.
        if matches!(kind, FunctionKind::Ordinary) {
            self.install_prototype(id)?;
        }
        self.callbacks.borrow_mut().insert(
            id,
            Callback {
                index,
                global: self.current_global(),
                parent,
                class_member: kind.is_class_member(),
                constructible: kind.constructible(),
                legacy_reflection: !strict && matches!(kind, FunctionKind::Ordinary),
            },
        );
        Ok(value)
    }
}

impl ObjectRef {
    pub(crate) fn is_callback(&self) -> bool {
        self.is_bound()
            || self.0.realm.callbacks.borrow().contains_key(&self.0.id)
            || self.collection_function().is_some()
            || (self.host_constructor().is_some() && !self.is_uncallable_embedded())
            || self.proxy_callable(false)
            || self.generator_method().is_some()
            || self.is_revoker()
            || self.is_wasm_function()
            || self.promise_function().is_some()
    }

    /// Whether the shell's `setTimeout` takes the object for a callback: what
    /// the native shell takes for a `JSFunction`. That is a script function,
    /// a bound function and a native function, but not a proxy, and not
    /// the constructors the native engine builds as internal functions, such as
    /// `Array`, `Object`, `Date`, `Symbol` and the constructors of collections,
    /// errors, typed arrays and WebAssembly objects, or `Function.prototype`.
    /// `Number`, `String`, `Boolean` and `Promise` are ordinary functions.
    pub(crate) fn is_js_function(&self) -> bool {
        use super::wasm::WasmFunction as Wasm;
        if self.is_proxy() || !self.is_callable().unwrap_or(false) {
            return false;
        }
        match self.host_constructor() {
            Some(HostConstructor::Wasm(function)) => !matches!(
                function,
                Wasm::Module
                    | Wasm::Instance
                    | Wasm::Memory
                    | Wasm::Table
                    | Wasm::Global
                    | Wasm::Tag
                    | Wasm::Exception
            ),
            Some(
                HostConstructor::Number
                | HostConstructor::Boolean
                | HostConstructor::String
                | HostConstructor::Eval
                | HostConstructor::EvalScript
                | HostConstructor::IsView
                | HostConstructor::CreateGlobalObject
                | HostConstructor::CreateRealm
                | HostConstructor::ProxyRevocable
                | HostConstructor::Builtin(_),
            ) => true,
            Some(_) => false,
            None => !matches!(
                self.collection_function(),
                Some((_, CollectionFunction::Symbol(SymbolMethod::Create)))
            ),
        }
    }

    /// Whether the object is callable in this model, including native functions
    /// represented only by an object-space callback.
    pub(crate) fn is_callable(&self) -> Result<bool, Error> {
        if self.is_callback() {
            return Ok(true);
        }
        if self.is_uncallable_embedded() {
            return Ok(false);
        }
        self.0
            .realm
            .space
            .is_callable(self.0.id)
            .map_err(|_| Error::Heap)
    }

    pub(in crate::interpreter) fn collection_function(
        &self,
    ) -> Option<(CollectionKind, CollectionFunction)> {
        self.0
            .realm
            .collection_functions
            .borrow()
            .get(&self.0.id)
            .copied()
    }

    /// Whether this function is the realm's shared default for `method`, not a
    /// script override installed on the typed array prototype.
    pub(crate) fn is_default_typed_method(&self, method: TypedMethod) -> bool {
        matches!(
            self.collection_function(),
            Some((_, CollectionFunction::TypedMethod(found))) if found == method
        )
    }

    pub(in crate::interpreter) fn callback_info(&self) -> Option<Callback> {
        self.0.realm.callbacks.borrow().get(&self.0.id).copied()
    }

    /// Inspect whether this object is an ordinary, un-wrapped JS closure belonging
    /// to `realm` that can be activated directly without a `ForwardBound` wrapper.
    pub(in crate::interpreter) fn direct_script_callback(
        &self,
        realm: &Rc<Realm>,
    ) -> Option<Callback> {
        if !self.belongs_to(realm)
            || self.is_bound()
            || self.is_proxy()
            || self.embedded_id().is_some()
            || self.promise_function().is_some()
            || self.host_constructor().is_some()
            || self.is_wasm_function()
            || self.generator_method().is_some()
            || self.is_revoker()
            || self.collection_function().is_some()
        {
            return None;
        }
        self.callback_info()
    }

    /// Inspect whether this object is an ordinary, un-wrapped JS script closure
    /// eligible for guarded Baseline call chaining, returning
    /// `(callee_index, parent_frame, parent_version, identity)`.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn chainable_script_callback(&self) -> Option<(usize, usize, usize, Value)> {
        if self.is_bound()
            || self.is_proxy()
            || self.promise_function().is_some()
            || self.host_constructor().is_some()
            || self.is_wasm_function()
            || self.generator_method().is_some()
            || self.is_revoker()
            || self.collection_function().is_some()
        {
            return None;
        }
        let info = self.callback_info()?;
        Some((
            info.index,
            info.parent.frame,
            info.parent.version,
            self.identity(),
        ))
    }
}

/// Trace from the realm and live registers only. Protected handles from
/// dormant frames must not make the frames themselves roots of this walk.
pub(in crate::interpreter) struct ClosureTrace<'a> {
    realm: &'a Realm,
    seen: std::collections::HashSet<Value>,
    pending: Vec<Value>,
    preserve_weak_frames: bool,
    waiting: HashMap<Value, Vec<Value>>,
}

impl<'a> ClosureTrace<'a> {
    pub(in crate::interpreter) fn new(realm: &'a Realm) -> Self {
        let mut trace = Self {
            realm,
            seen: Default::default(),
            pending: Vec::new(),
            preserve_weak_frames: false,
            waiting: HashMap::new(),
        };
        for roots in realm.globals.roots.borrow().iter() {
            for root in roots.roots() {
                trace.mark(root);
            }
        }
        for &kept in realm.kept_objects.borrow().iter() {
            trace.mark(kept);
        }
        if let Some(symbols) = realm.well_known.get() {
            for symbol in symbols {
                trace.mark(symbol);
            }
        }
        trace
    }

    // A register-pressure sweep alone cannot clear a WeakRef or cancel
    // a queued registry. Keep lexical parents usable until the heap can
    // actually prune weak slots. No counted heap root is added here.
    pub(in crate::interpreter) fn between_collections(realm: &'a Realm) -> Result<Self, Error> {
        let mut trace = Self::new(realm);
        trace.preserve_weak_frames = true;
        realm
            .finalizers
            .borrow()
            .visit_scheduled(&realm.space, |id| trace.mark(id))?;
        Ok(trace)
    }

    fn mark(&mut self, value: Value) {
        if value.is_cell() && self.seen.insert(value) {
            self.pending.push(value);
        }
    }

    pub(in crate::interpreter) fn register(&mut self, value: &R) {
        if let R::Object(obj) | R::Symbol(obj) = value {
            self.mark(obj.identity());
            // Replacement tokens live only in builtin registers. Their
            // pending exec results may be the sole paths to lexical frames
            // captured by getters, proxies or methods on those results.
            if let Some(job) = &obj.0.replacement {
                job.borrow().trace_results(|id| self.mark(id));
            }
        }
    }

    pub(in crate::interpreter) fn follow(&mut self, frames: &mut Vec<usize>) -> Result<(), Error> {
        let realm = self.realm;
        let functions = realm.callbacks.borrow();
        while let Some(value) = self.pending.pop() {
            // Keys can be discovered in a later register or lexical frame.
            // Drain released values iteratively, even across chains of maps.
            if let Some(dependents) = self.waiting.remove(&value) {
                for dependent in dependents {
                    self.mark(dependent);
                }
            }
            if let Some(GeneratorState::Suspended(id)) = realm.generators.borrow().get(&value) {
                frames.push(*id);
            }
            if let Some(callback) = functions.get(&value) {
                frames.push(callback.parent.frame);
            }
            realm
                .space
                .vm()
                .read(value, |object| {
                    use crate::objects::promise::{Reaction, Slot};
                    object.visit_values(&mut |edge| self.mark(edge));
                    if self.preserve_weak_frames
                        && let Some(target) = object.weak_ref_target()
                    {
                        self.mark(target);
                    }
                    object.visit_symbol_keys(|symbol| {
                        if let Some(cell) = realm.symbols.cell(symbol) {
                            self.mark(cell);
                        }
                    });
                    object.visit_ephemerons(|key, dependent| {
                        let key = Value::Cell(key);
                        if self.seen.contains(&key) {
                            self.mark(Value::Cell(dependent));
                        } else {
                            self.waiting
                                .entry(key)
                                .or_default()
                                .push(Value::Cell(dependent));
                        }
                    });
                    if let Some(Slot::Promise(state)) = object.promise.as_deref() {
                        for reaction in &state.reactions {
                            if let Reaction::Await(frame) = reaction {
                                frames.push(*frame);
                            }
                        }
                    }
                })
                .map_err(|_| Error::Heap)?;
        }
        Ok(())
    }
}

impl Realm {
    /// Function.prototype.apply treats null and undefined as an empty list.
    /// All other lists read length once and indexed properties in order,
    /// including inherited values at holes. Iterators do not participate.
    pub(in crate::interpreter) fn apply_arguments(
        self: &Rc<Self>,
        list: R,
        offset: usize,
        budget: &mut usize,
    ) -> Result<Vec<R>, Error> {
        let object = match list {
            R::Scalar(word) if word.is_undefined_or_null() => return Ok(Vec::new()),
            R::Object(object) => object,
            _ => return Err(Error::Thrown {
                offset,
                value: self.exception(
                    "TypeError",
                    R::text(
                        "second argument to Function.prototype.apply must be an Array-like object",
                    ),
                )?,
            }),
        };
        let length = object.get(&"length".encode_utf16().collect::<Vec<_>>())?;
        let count =
            Runtime::new(self).argument_count(&length, Site { offset, text: &[] })? as usize;
        *budget = budget
            .checked_sub(count)
            .ok_or(Error::BudgetExceeded(offset))?;
        let mut values = Vec::with_capacity(count);
        for i in 0..count {
            values.push(object.get(&i.to_string().encode_utf16().collect::<Vec<_>>())?);
        }
        Ok(values)
    }

    /// Side-effect-free extraction of dense varargs arguments for Baseline
    /// `op_call_varargs` / `op_construct_varargs` (`jit/JITCall.cpp`).
    ///
    /// Matches [`Self::apply_arguments`] without invoking getters, proxies, or
    /// prototype-chain lookups. Returns `Ok(None)` whenever the list is holey,
    /// has accessor elements, is non-Array/exotic, exceeds `MAX_ARGUMENTS`, or
    /// exceeds `remaining_budget`, so the VM executes the varargs instruction
    /// at exact `pc` without repeating any prior argument or spread evaluation.
    #[cfg(feature = "baseline-jit")]
    pub(in crate::interpreter) fn try_guarded_varargs_arguments(
        self: &Rc<Self>,
        list: &R,
        remaining_budget: usize,
    ) -> Result<Option<Vec<R>>, Error> {
        match list {
            R::Scalar(word) if word.is_undefined_or_null() => {
                if remaining_budget == 0 {
                    return Ok(None);
                }
                Ok(Some(Vec::new()))
            }
            R::Object(_) => {
                let Some(object) = self.ordinary_array_object(list) else {
                    return Ok(None);
                };
                let id = object.identity();
                let Some(len) = self.space.array_length(id).map_err(|_| Error::Heap)? else {
                    return Ok(None);
                };
                let count = len as usize;
                if count > crate::interpreter::MAX_ARGUMENTS
                    || remaining_budget < 1usize.saturating_add(count)
                {
                    return Ok(None);
                }
                if !self
                    .space
                    .array_has_only_data(id)
                    .map_err(|_| Error::Heap)?
                    || self
                        .space
                        .array_present_count(id)
                        .map_err(|_| Error::Heap)?
                        != Some(count)
                {
                    return Ok(None);
                }
                let mut values = Vec::with_capacity(count);
                for index in 0..len {
                    values.push(object.array_get(index)?);
                }
                Ok(Some(values))
            }
            _ => Ok(None),
        }
    }
}

impl Runtime<'_> {
    // Both apply and Reflect.construct use LengthOfArrayLike. Saturating
    // conversion maps NaN and negative lengths to zero and truncates fractions.
    pub(crate) fn argument_count(&self, length: &R, site: Site<'_>) -> Result<u32, Error> {
        if matches!(length, R::Object(_)) {
            return Err(Error::Unsupported {
                offset: site.offset,
                opcode: "op_call_varargs",
            });
        }
        let count = length.try_to_number()? as usize;
        if count > crate::interpreter::MAX_ARGUMENTS {
            return Err(self.throw_range_error("Maximum call stack size exceeded.", site));
        }
        Ok(count as u32)
    }
}
