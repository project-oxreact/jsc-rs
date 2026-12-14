// SPDX-License-Identifier: BSD-3-Clause
//! Promise intrinsics are first-class objects. No user code runs while
//! manipulating heap slots. Reactions are dispatched by the VM stack.

use super::*;
use crate::jobs::PromiseStatus;
use crate::objects::promise::{Combinator, Function, Reaction, Slot, State};
use crate::property::Descriptor;

impl ObjectRef {
    pub(crate) fn module_evaluation(&self) -> Result<crate::modules::Evaluation, Error> {
        use crate::modules::Evaluation;
        let realm = &self.0.realm;
        let (status, result) = realm.with_promise(&R::Object(self.clone()), |state| {
            (state.status, state.result)
        })?;
        Ok(match status {
            PromiseStatus::Pending => Evaluation::Pending,
            PromiseStatus::Rejected => Evaluation::Rejected(realm.load(result)?),
            PromiseStatus::Fulfilled => Evaluation::Fulfilled(realm.load(result)?),
        })
    }

    pub(in crate::interpreter) fn promise_function(&self) -> Option<Function> {
        self.0
            .realm
            .space
            .vm()
            .read(self.identity(), |o| match o.promise.as_deref() {
                Some(Slot::Function(f)) => Some(f.clone()),
                _ => None,
            })
            .ok()
            .flatten()
    }

    pub(super) fn is_promise_constructor(&self) -> bool {
        matches!(self.promise_function(), Some(Function::Constructor))
    }

    pub(crate) fn is_promise(&self) -> bool {
        self.0
            .realm
            .space
            .vm()
            .read(self.identity(), |o| {
                matches!(o.promise.as_deref(), Some(Slot::Promise(_)))
            })
            .unwrap_or(false)
    }
}

impl Runtime<'_> {
    pub(crate) fn promise_constructor(&self) -> Result<R, Error> {
        self.realm.load(self.realm.prototypes()?.promise)
    }

    pub(crate) fn shell_function(&self, print: bool) -> Result<R, Error> {
        let roots = self.realm.prototypes()?;
        self.realm
            .load(if print { roots.print } else { roots.drain })
    }
}

impl Realm {
    fn promise_property(
        &self,
        owner: Value,
        key: &str,
        value: Value,
        writable: bool,
        configurable: bool,
    ) -> Result<(), ObjError> {
        self.space.define_own_property(
            owner,
            &key.into(),
            &Descriptor::data(Some(value), Some(writable), Some(false), Some(configurable)),
        )
    }

    pub(super) fn promise_function(
        self: &Rc<Self>,
        proto: Value,
        function: Function,
        name: &str,
        length: i32,
    ) -> Result<Value, ObjError> {
        let id = self.space.new_object(Some(proto))?;
        self.register_owner(id);
        self.space
            .vm()
            .write(id, |o| o.promise = Some(Box::new(Slot::Function(function))))?;
        self.promise_property(id, "length", Value::int32(length), false, true)?;
        self.promise_property(id, "name", self.prototype_string(name)?, false, true)?;
        Ok(id)
    }

    pub(super) fn promise_intrinsics(
        self: &Rc<Self>,
        object: Value,
        global: Value,
        function: Value,
    ) -> Result<[Value; 4], ObjError> {
        let prototype = self.space.new_object(Some(object))?;
        let constructor = self.promise_function(function, Function::Constructor, "Promise", 1)?;
        self.promise_property(global, "Promise", constructor, true, true)?;
        self.promise_property(constructor, "prototype", prototype, false, false)?;
        self.promise_property(prototype, "constructor", constructor, true, true)?;
        self.define_tag(prototype, "Promise")?;
        // The getter is also a first-class function when borrowed through
        // getOwnPropertyDescriptor. Its receiver may be a subclass.
        let getter = self
            .space
            .new_function(Rc::new(|_, call| Ok(call.this)), vec![])?;
        self.space.set_prototype_of(getter, Some(function))?;
        self.collection_functions
            .borrow_mut()
            .insert(getter, iteration::IDENTITY);
        self.promise_property(
            getter,
            "name",
            self.prototype_string("get [Symbol.species]")?,
            false,
            true,
        )?;
        self.promise_property(getter, "length", Value::int32(0), false, true)?;
        self.space.define_own_property(
            constructor,
            &self.well_known_key(WellKnown::Species)?,
            &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
        )?;
        for (owner, name, kind, length) in [
            (constructor, "all", Function::Combine(Combinator::All), 1),
            (constructor, "race", Function::Combine(Combinator::Race), 1),
            (
                constructor,
                "allSettled",
                Function::Combine(Combinator::AllSettled),
                1,
            ),
            (constructor, "any", Function::Combine(Combinator::Any), 1),
            (constructor, "withResolvers", Function::WithResolvers, 0),
            (constructor, "try", Function::Try, 1),
            (constructor, "resolve", Function::Resolve, 1),
            (constructor, "reject", Function::Reject, 1),
            (prototype, "then", Function::Then, 2),
            (prototype, "catch", Function::Catch, 1),
            (prototype, "finally", Function::Finally, 1),
        ] {
            let f = self.promise_function(function, kind, name, length)?;
            self.promise_property(owner, name, f, true, true)?;
        }
        let drain = self.promise_function(function, Function::Drain, "drainMicrotasks", 0)?;
        let print = self.promise_function(function, Function::Print, "print", 1)?;
        Ok([constructor, prototype, drain, print])
    }

    // JSC has a shorter job sequence for finally on an unmodified
    // intrinsic promise. Inspect descriptors without running a getter.
    pub(in crate::interpreter) fn plain_promise(
        self: &Rc<Self>,
        source: &R,
    ) -> Result<bool, Error> {
        let Ok(object) = source.object() else {
            return Ok(false);
        };
        if !object.is_promise() {
            return Ok(false);
        }
        let roots = self.prototypes()?;
        let id = object.identity();
        let proto = roots.promise_prototype;
        let own = |object, key| {
            self.space
                .get_own_property(object, &key)
                .map_err(|_| Error::Heap)
        };
        if self.space.get_prototype_of(id).map_err(|_| Error::Heap)? != Some(proto)
            || own(id, "constructor".into())?.is_some()
            || own(id, "then".into())?.is_some()
            || own(proto, "constructor".into())?.and_then(|p| p.value().copied())
                != Some(roots.promise)
        {
            return Ok(false);
        }
        let Some(then) = own(proto, "then".into())?.and_then(|p| p.value().copied()) else {
            return Ok(false);
        };
        let key = self
            .well_known_key(WellKnown::Species)
            .map_err(|_| Error::Heap)?;
        let Some(getter) = own(roots.promise, key)?.and_then(|p| p.getter().copied()) else {
            return Ok(false);
        };
        Ok(matches!(
            self.load(then)?
                .object()
                .ok()
                .and_then(|o| o.promise_function()),
            Some(Function::Then)
        ) && matches!(
            self.collection_functions.borrow().get(&getter),
            Some((_, CollectionFunction::Identity))
        ))
    }

    pub(in crate::interpreter) fn new_promise(self: &Rc<Self>) -> Result<R, Error> {
        self.allocate_promise(self.prototypes()?.promise_prototype)
    }

    // Script class constructors have a data prototype. Super construction
    // forwards the most derived new.target, including through multiple bases.
    pub(in crate::interpreter) fn construct_promise(
        self: &Rc<Self>,
        target: &R,
    ) -> Result<R, Error> {
        let Ok(object) = target.object() else {
            return self.new_promise();
        };
        if object.is_promise_constructor() {
            // Species can select the intrinsic Promise of a different global.
            let owner = self.intrinsic_global(object).ok_or(Error::Heap)?;
            let prototype = self.globals.roots.borrow()[owner].promise_prototype;
            return self.allocate_promise(prototype);
        }
        let read = self.read_property(target, &R::text("prototype"))?;
        self.promise_from_prototype(read, target)
    }

    /// The pending read of `prototype` when `new_target` answers it by running
    /// script, or fails it: the caller's frame has to see either.
    pub(in crate::interpreter) fn promise_prototype_read(
        self: &Rc<Self>,
        new_target: &R,
    ) -> Option<Result<R, Error>> {
        let object = new_target.object().ok()?;
        if object.is_promise_constructor() {
            return None;
        }
        let read = self.read_property(new_target, &R::text("prototype"));
        read.is_err().then_some(read)
    }

    pub(in crate::interpreter) fn promise_from_prototype(
        self: &Rc<Self>,
        prototype: R,
        new_target: &R,
    ) -> Result<R, Error> {
        match prototype {
            R::Object(proto) => self.allocate_promise(proto.identity()),
            _ => self.allocate_promise(self.constructor_roots(new_target)?.promise_prototype),
        }
    }

    fn allocate_promise(self: &Rc<Self>, prototype: Value) -> Result<R, Error> {
        let p = self.create_with_prototype(prototype)?;
        self.register_owner(p.object()?.identity());
        self.space
            .vm()
            .write(p.object()?.identity(), |o| {
                o.promise = Some(Box::new(Slot::Promise(State::default())))
            })
            .map_err(|_| Error::Heap)?;
        Ok(p)
    }

    fn allocate_settled_promise(
        self: &Rc<Self>,
        prototype: Value,
        owner: usize,
        rejected: bool,
        result: R,
    ) -> Result<R, Error> {
        let p = self.create_with_prototype(prototype)?;
        let id = p.object()?.identity();
        let stored = self.store(result)?;
        let previous = self.current_global();
        if previous != owner {
            self.enter_global(owner);
        }
        self.register_owner(id);
        if previous != owner {
            self.enter_global(previous);
        }
        self.space
            .vm()
            .write(id, |o| {
                o.promise = Some(Box::new(Slot::Promise(State {
                    status: if rejected {
                        PromiseStatus::Rejected
                    } else {
                        PromiseStatus::Fulfilled
                    },
                    result: stored,
                    reactions: std::collections::VecDeque::new(),
                    unhandled: rejected,
                })));
            })
            .map_err(|_| Error::Heap)?;
        Ok(p)
    }

    fn same_intrinsic_promise(
        &self,
        source: &ObjectRef,
        constructor: &ObjectRef,
    ) -> Result<bool, Error> {
        if !source.is_promise() {
            return Ok(false);
        }
        let Some(owner) = self.intrinsic_global(constructor) else {
            return Ok(false);
        };
        let proto = self.globals.roots.borrow()[owner].promise_prototype;
        let id = source.identity();
        if self.space.get_prototype_of(id).map_err(|_| Error::Heap)? != Some(proto)
            || self
                .space
                .get_own_property(id, &"constructor".into())
                .map_err(|_| Error::Heap)?
                .is_some()
        {
            return Ok(false);
        }
        Ok(self
            .space
            .get_own_property(proto, &"constructor".into())
            .map_err(|_| Error::Heap)?
            .and_then(|prop| prop.value().copied())
            == Some(constructor.identity()))
    }

    /// Fast path for intrinsic `Promise.resolve(x)` when `this` is an intrinsic
    /// `Promise` constructor and `x` is either a primitive (no observable `then`
    /// lookup possible) or an unmodified intrinsic `Promise` of the same realm.
    pub(in crate::interpreter) fn try_fast_promise_resolve(
        self: &Rc<Self>,
        receiver: &R,
        args: &[R],
    ) -> Result<Option<R>, Error> {
        let Ok(constructor) = receiver.object() else {
            return Ok(None);
        };
        if !constructor.is_promise_constructor() {
            return Ok(None);
        }
        let first = args.first();
        match first {
            None => {
                let owner = self.intrinsic_global(constructor).ok_or(Error::Heap)?;
                let prototype = self.globals.roots.borrow()[owner].promise_prototype;
                self.allocate_settled_promise(prototype, owner, false, Word::UNDEFINED.into())
                    .map(Some)
            }
            Some(R::Scalar(_) | R::String(_) | R::Rope(_) | R::BigInt(_) | R::Symbol(_)) => {
                let owner = self.intrinsic_global(constructor).ok_or(Error::Heap)?;
                let prototype = self.globals.roots.borrow()[owner].promise_prototype;
                self.allocate_settled_promise(prototype, owner, false, first.unwrap().clone())
                    .map(Some)
            }
            Some(R::Object(source)) if self.same_intrinsic_promise(source, constructor)? => {
                Ok(Some(first.unwrap().clone()))
            }
            Some(_) => Ok(None),
        }
    }

    /// Fast path for intrinsic `Promise.reject(r)` when `this` is an intrinsic
    /// `Promise` constructor. `Promise.reject` never inspects `r.then`.
    pub(in crate::interpreter) fn try_fast_promise_reject(
        self: &Rc<Self>,
        receiver: &R,
        args: &[R],
    ) -> Result<Option<R>, Error> {
        let Ok(constructor) = receiver.object() else {
            return Ok(None);
        };
        if !constructor.is_promise_constructor() {
            return Ok(None);
        }
        let owner = self.intrinsic_global(constructor).ok_or(Error::Heap)?;
        let prototype = self.globals.roots.borrow()[owner].promise_prototype;
        let reason = args
            .first()
            .cloned()
            .unwrap_or_else(|| Word::UNDEFINED.into());
        self.allocate_settled_promise(prototype, owner, true, reason)
            .map(Some)
    }

    pub(in crate::interpreter) fn promise_callback(
        self: &Rc<Self>,
        function: Function,
    ) -> Result<R, Error> {
        let length = match function {
            Function::CapabilityExecutor(_) => 2,
            Function::Restore { .. } => 0,
            _ => 1,
        };
        let id = self
            .promise_function(self.prototypes()?.function_prototype, function, "", length)
            .map_err(|_| Error::Heap)?;
        self.load(id)
    }

    pub(in crate::interpreter) fn resolvers(
        self: &Rc<Self>,
        promise: &R,
        called: &Rc<Cell<bool>>,
    ) -> Result<[R; 2], Error> {
        let promise = promise.object()?.identity();
        let make = |reject| {
            self.promise_callback(Function::Resolver {
                promise,
                called: called.clone(),
                reject,
            })
        };
        Ok([make(false)?, make(true)?])
    }

    pub(in crate::interpreter) fn promise_value(self: &Rc<Self>, value: Value) -> Result<R, Error> {
        self.load(value)
    }

    pub(in crate::interpreter) fn promise_result(
        self: &Rc<Self>,
        value: R,
    ) -> Result<Value, Error> {
        self.store(value)
    }

    fn with_promise<T>(&self, p: &R, f: impl FnOnce(&mut State) -> T) -> Result<T, Error> {
        self.space
            .vm()
            .write(p.object()?.identity(), |o| match o.promise.as_deref_mut() {
                Some(Slot::Promise(state)) => Ok(f(state)),
                _ => Err(Error::Heap),
            })
            .map_err(|_| Error::Heap)?
    }

    /// Inspect direct pending awaiters without invoking any JS. In
    /// particular, a then handler attached later cannot hide an awaiter.
    pub(in crate::interpreter) fn direct_awaiters(
        &self,
        promise: &R,
        mut visit: impl FnMut(usize),
    ) -> Result<(), Error> {
        self.with_promise(promise, |state| {
            if state.status == PromiseStatus::Pending {
                for reaction in &state.reactions {
                    if let Reaction::Await(frame) = reaction {
                        visit(*frame);
                    }
                }
            }
        })
    }

    /// The most recent pending await already roots its suspended frame.
    /// Reading this edge must not dequeue a reaction or invoke a thenable.
    pub(in crate::interpreter) fn awaiting_frame(
        self: &Rc<Self>,
        promise: &R,
    ) -> Result<Option<usize>, Error> {
        let context = |state: &mut State| {
            if state.status != PromiseStatus::Pending {
                return (None, None);
            }
            match state.reactions.back() {
                Some(Reaction::Await(frame)) => (Some(*frame), None),
                Some(Reaction::Then {
                    combinator: true,
                    fulfilled,
                    ..
                }) => (None, Some(*fulfilled)),
                _ => (None, None),
            }
        };
        let (parent, handler) = self.with_promise(promise, context)?;
        let Some(handler) = handler else {
            return Ok(parent);
        };

        // One combinator may intervene between a producer and its awaiter.
        // Only inspect internal slots, never call a custom resolving function.
        let function = |id| -> Result<Option<Function>, Error> {
            Ok(self
                .load(id)?
                .object()
                .ok()
                .and_then(ObjectRef::promise_function))
        };
        let resolver = match function(handler)? {
            Some(Function::Element { group, .. }) => function(group.pair[0])?,
            resolver => resolver,
        };
        let Some(Function::Resolver { promise, .. }) = resolver else {
            return Ok(None);
        };
        Ok(self.with_promise(&self.load(promise)?, context)?.0)
    }

    pub(in crate::interpreter) fn attach(
        &self,
        p: &R,
        reaction: Reaction,
    ) -> Result<(bool, bool), Error> {
        self.with_promise(p, |state| {
            state.reactions.push_back(reaction);
            (
                state.status != PromiseStatus::Pending,
                std::mem::take(&mut state.unhandled),
            )
        })
    }

    pub(in crate::interpreter) fn is_unhandled(&self, p: &R) -> Result<bool, Error> {
        self.with_promise(p, |state| state.unhandled)
    }

    pub(in crate::interpreter) fn settle(
        self: &Rc<Self>,
        p: &R,
        rejected: bool,
        result: R,
    ) -> Result<(usize, bool), Error> {
        let result = self.store(result)?;
        self.with_promise(p, |state| {
            if state.status != PromiseStatus::Pending {
                return (0, false);
            }
            state.status = if rejected {
                PromiseStatus::Rejected
            } else {
                PromiseStatus::Fulfilled
            };
            state.result = result;
            state.unhandled = rejected && state.reactions.is_empty();
            (state.reactions.len(), state.unhandled)
        })
    }

    pub(in crate::interpreter) fn take_reaction(
        self: &Rc<Self>,
        p: &R,
    ) -> Result<(Reaction, bool, R), Error> {
        let (reaction, rejected, value) = self.with_promise(p, |state| {
            (
                state.reactions.pop_front(),
                state.status == PromiseStatus::Rejected,
                state.result,
            )
        })?;
        Ok((reaction.ok_or(Error::Heap)?, rejected, self.load(value)?))
    }
}

impl ObjectRef {
    pub(in crate::interpreter) fn implicit_iterator(&self) -> Result<bool, Error> {
        Ok((self.is_arguments() || self.is_typed_array())
            && !self.has(
                self.0
                    .realm
                    .well_known_key(WellKnown::Iterator)
                    .map_err(|_| Error::Heap)?,
            )?)
    }

    // An array value can be a script getter. Split the live iterator step
    // before Get so that the job dispatcher can run the getter on the VM.
    // The cursor has already advanced if the getter re-enters the iterator.
    pub(in crate::interpreter) fn array_iteration_read(
        &self,
    ) -> Result<Option<(R, u32, bool)>, Error> {
        use crate::objects::IterationKind;
        let realm = &self.0.realm;
        let Some((mode, Some(target), index)) = realm
            .space
            .array_iterator_state(self.identity())
            .map_err(|_| Error::Heap)?
        else {
            return Ok(None);
        };
        let source = realm.load(target)?;
        if !source.object()?.is_array()? || index >= source.object()?.array_length()? {
            return Ok(None);
        }
        realm
            .space
            .array_iterator_update(self.identity(), index + 1, Some(target))
            .map_err(|_| Error::Heap)?;
        let item = if mode == IterationKind::Keys {
            Word::from_u32(index).into()
        } else {
            source
        };
        Ok(Some((item, index, mode == IterationKind::Entries)))
    }
}

impl ObjectRef {
    /// Create the intrinsic promise capability without reading a replaceable
    /// global Promise binding or evaluating an embedder-provided script.
    pub(crate) fn deferred_promise(&self) -> Result<[R; 3], Error> {
        let realm = &self.0.realm;
        let promise = realm.new_promise()?;
        let [resolve, reject] = realm.resolvers(&promise, &Rc::new(Cell::new(false)))?;
        Ok([promise, resolve, reject])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_graph_releases_suspended_cycles_and_preserves_external_snapshots() {
        for cancel in [false, true] {
            let files = std::collections::HashMap::from([(
                "main",
                r#"
                const cycle={}; cycle.self=cycle;
                const make=()=>cycle;
                Promise.reject(cycle);
                const value=await globalThis.gate;
                print(make()===value)
            "#,
            )]);
            let vm = crate::modules::link("main", &files)
                .unwrap()
                .compile_async()
                .unwrap()
                .into_evaluation(100_000, 32)
                .unwrap();
            vm.install_promise("gate").unwrap();
            let tick = vm.resume(2).unwrap();
            let rejected = tick.rejections[0].promise.object().unwrap();
            let realm = Rc::downgrade(&rejected.0.realm);
            vm.collect_garbage().unwrap();
            vm.resolve("gate", crate::modules::HostValue::Undefined)
                .unwrap();
            if cancel {
                assert!(vm.cancel().unwrap());
            }
            drop(vm);
            assert!(realm.upgrade().is_some());
            let snapshot = tick.rejections[0].reason.object().unwrap();
            assert_eq!(
                snapshot.own_data(&"self".into()).unwrap(),
                tick.rejections[0].reason
            );
            drop(tick);
            assert!(realm.upgrade().is_none());
        }
    }
}
