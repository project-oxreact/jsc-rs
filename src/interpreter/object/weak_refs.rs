// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Prototype layout and diagnostics
// adapted from JavaScriptCore runtime and jsc.cpp. See
// ../WEAK-REF-LICENSES and the repository's COPYING.LIB.

use super::*;
use crate::property::Descriptor;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WeakClass {
    Ref,
    Registry,
}

impl WeakClass {
    fn name(self) -> &'static str {
        match self {
            Self::Ref => "WeakRef",
            Self::Registry => "FinalizationRegistry",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WeakOp {
    Validate(WeakClass),
    Construct(WeakClass),
    Deref,
    Register,
    Unregister,
    Release,
    Count { dead: bool },
}

impl WeakOp {
    pub(super) fn length(self) -> u32 {
        match self {
            Self::Deref | Self::Release | Self::Count { .. } => 0,
            Self::Register => 2,
            _ => 1,
        }
    }
}

pub(super) fn weak_key(key: &R) -> Option<Value> {
    match key {
        R::Object(o) => Some(o.identity()),
        R::Symbol(s) if s.symbol_key().is_none() => Some(s.identity()),
        _ => None,
    }
}

impl Realm {
    pub(super) fn install_weak_reference(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function: Value,
        kind: WeakClass,
    ) -> Result<Value, ObjError> {
        let name = kind.name();
        let constructor =
            self.dynamic_intrinsic(function, name, HostConstructor::WeakReference(kind))?;
        let proto = self.space.new_object(Some(object))?;
        let define = |owner, key: &str, value, mutable| {
            self.space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        define(global, name, constructor, true)?;
        define(constructor, "prototype", proto, false)?;
        let methods: &[(&str, WeakOp)] = match kind {
            WeakClass::Ref => &[("deref", WeakOp::Deref)],
            WeakClass::Registry => &[
                ("register", WeakOp::Register),
                ("unregister", WeakOp::Unregister),
            ],
        };
        for &(key, op) in methods {
            let f = self.dynamic_intrinsic(
                function,
                key,
                HostConstructor::Builtin(BuiltinFrame::WeakReference(op)),
            )?;
            define(proto, key, f, true)?;
        }
        define(proto, "constructor", constructor, true)?;
        self.define_tag(proto, name)?;
        Ok(proto)
    }

    // One counted root per target across all globals, independent of whether
    // any particular WeakRef survives to the end of the checkpoint.
    fn keep_object(&self, target: Value) -> Result<(), Error> {
        let mut kept = self.kept_objects.borrow_mut();
        if !kept.contains(&target) {
            self.space.vm().protect(target).map_err(|_| Error::Heap)?;
            kept.insert(target);
        }
        Ok(())
    }

    pub(in crate::interpreter) fn clear_kept_objects(&self) -> Result<(), Error> {
        for value in self.kept_objects.borrow_mut().drain() {
            self.space.vm().unprotect(value).map_err(|_| Error::Heap)?;
        }
        Ok(())
    }
}

impl Runtime<'_> {
    pub(in crate::interpreter) fn weak_call_error(&self, kind: WeakClass, site: Site<'_>) -> Error {
        self.throw_type_error(
            &format!("calling {} constructor without new is invalid", kind.name()),
            site,
        )
    }

    pub(crate) fn weak_reference(
        &self,
        op: WeakOp,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = self.realm();
        match op {
            WeakOp::Release => realm.clear_kept_objects()?,
            WeakOp::Count { dead } => {
                let counts = match &args[0] {
                    R::Object(receiver) => realm
                        .space
                        .registry_counts(receiver.identity())
                        .map_err(|_| Error::Heap)?,
                    _ => None,
                };
                let (live, pending) = counts.ok_or_else(|| {
                    self.throw_type_error("first argument is not a finalizationRegistry", site)
                })?;
                return Ok(Word::from_u32(if dead { pending } else { live } as u32).into());
            }
            WeakOp::Validate(WeakClass::Ref) => {
                if weak_key(&args[0]).is_none() {
                    return Err(self.throw_type_error(
                        "First argument to WeakRef should be an object or a non-registered symbol",
                        site,
                    ));
                }
            }
            WeakOp::Validate(WeakClass::Registry) => {
                if !matches!(&args[0],R::Object(o) if o.is_callable()?) {
                    return Err(self.throw_type_error(
                        "First argument to FinalizationRegistry should be a function",
                        site,
                    ));
                }
            }
            WeakOp::Construct(kind) => {
                realm.collect()?;
                let proto = match &args[2] {
                    R::Object(o) if o.is_proxy() => return Err(super::proxy::unsupported()),
                    R::Object(o) => o.identity(),
                    _ => match kind {
                        WeakClass::Ref => realm.constructor_roots(&args[1])?.weak_ref,
                        WeakClass::Registry => realm.constructor_roots(&args[1])?.registry,
                    },
                };
                let id = match kind {
                    WeakClass::Registry => {
                        let callback = args[0].object()?.identity();
                        let id = realm
                            .space
                            .new_registry(proto, callback)
                            .map_err(|_| Error::Heap)?;
                        realm.finalizers.borrow_mut().known.push(id);
                        id
                    }
                    WeakClass::Ref => {
                        let target = weak_key(&args[0]).ok_or(Error::Heap)?;
                        let id = realm
                            .space
                            .new_weak_ref(proto, target.handle().ok_or(Error::Heap)?)
                            .map_err(|_| Error::Heap)?;
                        realm.keep_object(target)?;
                        id
                    }
                };
                return realm.load(id);
            }
            WeakOp::Register | WeakOp::Unregister => return self.registration(op, args, site),
            WeakOp::Deref => {
                let R::Object(receiver) = &args[0] else {
                    return Err(
                        self.throw_type_error("Called WeakRef function on non-object", site)
                    );
                };
                let target = realm
                    .space
                    .weak_ref_target(receiver.identity())
                    .map_err(|_| Error::Heap)?
                    .ok_or_else(|| {
                        self.throw_type_error(
                            "Called WeakRef function on a non-WeakRef object",
                            site,
                        )
                    })?;
                if target.is_cell() {
                    realm.keep_object(target)?;
                }
                return realm.load(target);
            }
        }
        Ok(Word::UNDEFINED.into())
    }
}

// Tickets are weak heap identities. A second collection can cancel work
// for a dead registry before the host task starts. No script, allocations
// of JS values or calls back into the VM occur during object pruning.
#[derive(Default)]
pub(super) struct Finalizers {
    known: Vec<Value>,
    pending: std::collections::VecDeque<Value>,
    dirty: bool,
    ready_serial: Option<u64>,
}

impl Finalizers {
    pub(super) fn visit_scheduled(
        &self,
        space: &ObjectSpace,
        mut visit: impl FnMut(Value),
    ) -> Result<(), Error> {
        if self.dirty {
            for &id in &self.known {
                let (_, dead) = space
                    .registry_counts(id)
                    .map_err(|_| Error::Heap)?
                    .ok_or(Error::Heap)?;
                if dead != 0 {
                    visit(id);
                }
            }
        } else {
            self.pending.iter().copied().for_each(visit);
        }
        Ok(())
    }

    pub(super) fn prune(&mut self, space: &ObjectSpace, wait_serial: u64) {
        self.known
            .retain(|id| space.vm().is_live(*id).unwrap_or(true));
        self.pending.clear();
        self.dirty = !self.known.is_empty();
        let any_dead = self.known.iter().any(|&id| {
            space
                .registry_counts(id)
                .ok()
                .flatten()
                .is_some_and(|(_, dead)| dead != 0)
        });
        if any_dead {
            self.ready_serial.get_or_insert(wait_serial);
        } else {
            self.ready_serial = None;
        }
    }
}

impl Realm {
    pub(in crate::interpreter) fn has_registry(&self) -> Result<bool, Error> {
        let mut state = self.finalizers.borrow_mut();
        if state.dirty {
            let mut pending = std::collections::VecDeque::new();
            state.visit_scheduled(&self.space, |id| pending.push_back(id))?;
            state.pending = pending;
            state.dirty = false;
        }
        if state.pending.is_empty() {
            state.ready_serial = None;
            return Ok(false);
        }
        Ok(true)
    }

    pub(in crate::interpreter) fn registry_ready_serial(&self) -> Result<Option<u64>, Error> {
        if !self.has_registry()? {
            return Ok(None);
        }
        Ok(Some(self.finalizers.borrow().ready_serial.unwrap_or(0)))
    }

    pub(in crate::interpreter) fn next_registry(self: &Rc<Self>) -> Result<Option<R>, Error> {
        if !self.has_registry()? {
            return Ok(None);
        }
        let mut state = self.finalizers.borrow_mut();
        let next = state.pending.pop_front();
        if state.pending.is_empty() {
            state.ready_serial = None;
        }
        drop(state);
        next.map(|id| self.load(id)).transpose()
    }

    pub(in crate::interpreter) fn take_finalizer(
        self: &Rc<Self>,
        registry: &R,
    ) -> Result<Option<(R, R)>, Error> {
        let id = registry.object()?.identity();
        self.space
            .take_finalizer(id)
            .map_err(|_| Error::Heap)?
            .map(|(function, held)| Ok((self.load(function)?, self.load(held)?)))
            .transpose()
    }
}

impl Runtime<'_> {
    fn registration(&self, op: WeakOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let R::Object(receiver) = &args[0] else {
            return Err(
                self.throw_type_error("Called FinalizationRegistry function on non-object", site)
            );
        };
        let id = receiver.identity();
        if realm
            .space
            .registry_counts(id)
            .map_err(|_| Error::Heap)?
            .is_none()
        {
            return Err(self.throw_type_error(
                "Called FinalizationRegistry function on a non-FinalizationRegistry object",
                site,
            ));
        }
        let token = |value: &R, name: &str| {
            weak_key(value).and_then(Value::handle).ok_or_else(|| {
                let message=format!("{name} requires an object or a non-registered symbol as the unregistration token");
                self.throw_type_error(&message,site)
            })
        };
        if op == WeakOp::Unregister {
            let removed = realm
                .space
                .unregister_finalizer(id, token(&args[1], "unregister")?)
                .map_err(|_| Error::Heap)?;
            return Ok(Word::from_bool(removed).into());
        }
        let Some(target) = weak_key(&args[1]) else {
            return Err(self.throw_type_error(
                "register requires an object or a non-registered symbol as the target",
                site,
            ));
        };
        if weak_key(&args[2]) == Some(target) {
            return Err(self.throw_type_error("register expects the target object and the holdings parameter are not the same. Otherwise, the target can never be collected",site));
        }
        let token = if args[3].as_scalar() == Some(Word::UNDEFINED) {
            None
        } else {
            Some(token(&args[3], "register")?)
        };
        let held = realm.store(args[2].clone())?;
        if !realm
            .space
            .register_finalizer(id, target.handle().ok_or(Error::Heap)?, held, token)
            .map_err(|_| Error::Heap)?
        {
            return Err(Error::Unsupported {
                offset: site.offset,
                opcode: "finalization registry capacity",
            });
        }
        Ok(Word::UNDEFINED.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::CollectionScope;

    #[test]
    fn pressure_without_heap_collection_preserves_weakly_observable_frames() {
        let realm = Rc::<Realm>::default();
        let proto = realm.prototypes().unwrap().weak_ref;
        let target = realm.create(None).unwrap();
        let id = target.object().unwrap().identity();
        let weak = realm
            .space
            .new_weak_ref(proto, id.handle().unwrap())
            .unwrap();
        let reference = realm.load(weak).unwrap();
        realm
            .generators
            .borrow_mut()
            .insert(id, GeneratorState::Suspended(7));
        drop(target);

        let mut frames = Vec::new();
        let mut pressure = ClosureTrace::between_collections(&realm).unwrap();
        pressure.register(&reference);
        pressure.follow(&mut frames).unwrap();
        assert_eq!(frames, [7]);

        frames.clear();
        let mut gc = ClosureTrace::new(&realm);
        gc.register(&reference);
        gc.follow(&mut frames).unwrap();
        assert!(frames.is_empty());
        Runtime::new(&realm)
            .collect_garbage(CollectionScope::Full)
            .unwrap();
        assert_eq!(
            realm.space.weak_ref_target(weak).unwrap(),
            Some(Value::UNDEFINED)
        );
    }

    #[test]
    fn leases_with_finalization_and_weak_ref_return_to_baseline() {
        let space = ObjectSpace::new();
        let vm = space.vm();
        let anchor = space.new_object(None).unwrap();
        let anchor_lease = vm.acquire_lease(anchor).unwrap();
        let cb = space.new_object(None).unwrap();
        let registry = space.new_registry(anchor, cb).unwrap();
        let registry_lease = vm.acquire_lease(registry).unwrap();
        vm.collect().unwrap();
        let baseline = vm.telemetry().unwrap().live_cells;
        assert_eq!(baseline, 3);

        let target = space.new_object(None).unwrap();
        let holding = space.new_object(None).unwrap();
        let token = space.new_object(None).unwrap();
        let weak_ref = space
            .new_weak_ref(anchor, target.handle().unwrap())
            .unwrap();
        let weak_lease = vm.acquire_lease(weak_ref).unwrap();
        let target_lease = vm.acquire_lease(target).unwrap();
        assert!(
            space
                .register_finalizer(registry, target.handle().unwrap(), holding, token.handle())
                .unwrap()
        );

        // Eden collects dead token without cancelling live registration.
        vm.collect_scope(CollectionScope::Eden).unwrap();
        assert!(!vm.is_live(token).unwrap());
        assert!(vm.is_live(target).unwrap());
        assert_eq!(space.weak_ref_target(weak_ref).unwrap(), Some(target));
        assert_eq!(space.registry_counts(registry).unwrap(), Some((1, 0)));

        // Release target lease -> full GC clears WeakRef and queues holding.
        vm.release_lease(target_lease).unwrap();
        vm.collect().unwrap();
        assert!(!vm.is_live(target).unwrap());
        assert_eq!(
            space.weak_ref_target(weak_ref).unwrap(),
            Some(Value::UNDEFINED)
        );
        assert_eq!(space.registry_counts(registry).unwrap(), Some((0, 1)));
        assert_eq!(space.take_finalizer(registry).unwrap(), Some((cb, holding)));

        // Releasing weak_ref lease + full GC returns to exact baseline.
        vm.release_lease(weak_lease).unwrap();
        let after = vm.collect().unwrap();
        assert_eq!(after.live_cells, baseline);
        assert_eq!(after.stale_edges, 0);
        vm.verify().unwrap();

        vm.release_lease(registry_lease).unwrap();
        vm.release_lease(anchor_lease).unwrap();
        assert_eq!(vm.collect().unwrap().live_cells, 0);
        vm.verify().unwrap();
    }
}
