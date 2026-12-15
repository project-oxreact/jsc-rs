// SPDX-License-Identifier: BSD-3-Clause
//! Only the evaluator thread touches VM cells. C operations resolve the
//! receiver in the group first and wait for its owner without holding locks.

use super::*;
mod global;
mod import;
mod primitive;
mod properties;
use crate::compiler::Persistent;
use crate::embedding::context::OpaqueJSContextGroup;
pub(in crate::embedding::context) use primitive::{Operation, Started};
pub(super) use properties::OwnedKey;
use properties::symbol_key;

impl OpaqueJSContext {
    fn bind(&self, session: &mut Persistent, id: usize, value: RuntimeValue) {
        if matches!(value, RuntimeValue::Symbol(_)) {
            self.bind_symbol(id);
        }
        if let RuntimeValue::Object(cell) | RuntimeValue::Symbol(cell) = &value {
            session.handles.ids.insert(cell.identity(), id);
            session.root_handle(id, value);
        }
    }

    fn bind_global(&self, session: &mut Persistent) -> Result<usize, Failure> {
        let id = self.global_object().ok_or(Failure::Execution)?;
        if !session.handles.roots.contains_key(&id) {
            let global = session.global_this().map_err(|_| Failure::Execution)?;
            let RuntimeValue::Object(ref object) = global else {
                return Err(Failure::Execution);
            };
            let [base, array, function] = object
                .embedding_defaults()
                .map_err(|_| Failure::Execution)?;
            let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
            for (token, cell) in [
                (self.prototypes.object, base),
                (self.prototypes.array, array),
                (self.prototypes.function, function),
            ] {
                if token != self.prototypes.function {
                    mutation::edit(&mut values, token)
                        .ok_or(Failure::Execution)?
                        .live_owner = Some(self.id);
                }
                self.bind(session, token, RuntimeValue::Object(cell));
            }
            self.bind(session, id, global);
        }
        Ok(id)
    }

    pub(in crate::embedding) fn export(
        &self,
        session: &mut Persistent,
        value: RuntimeValue,
    ) -> Result<usize, Failure> {
        let (RuntimeValue::Object(cell) | RuntimeValue::Symbol(cell)) = &value else {
            return self.store_result(value);
        };
        self.bind_global(session)?;
        if let Some(host) = cell.embedded_id() {
            return self.host_id(session, host).ok_or(Failure::Unsupported);
        }
        if let Some(id) = session.handles.ids.get(&cell.identity()) {
            return Ok(*id);
        }
        let mut graph = Snapshot::new(self.prototypes);
        graph.live = Some((self.id, &session.handles.ids));
        let root = graph.value(value)?;
        graph.visit()?;
        let bindings = std::mem::take(&mut graph.bindings);
        self.publish(graph, root)?;
        for (id, value) in bindings {
            if self.prototypes.shared(id) {
                let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
                mutation::edit(&mut values, id)
                    .ok_or(Failure::Execution)?
                    .live_owner = Some(self.id);
            }
            self.bind(session, id, value);
        }
        self.sweep_if_needed(session, [root])?;
        Ok(root)
    }

    // Both exports and C writes can grow the table without an explicit GC.
    // Sweep after a full graph's worth of growth above the last live set.
    // Pin the current API operands or result, including their closure traces.
    fn sweep_if_needed<const N: usize>(
        &self,
        session: &mut Persistent,
        pins: [usize; N],
    ) -> Result<(), Failure> {
        let count = session.handles.roots.len();
        if count >= MAX_OBJECTS
            && !session.is_suspended()
            && self
                .last_live_count()
                .is_some_and(|n| count.saturating_sub(n) >= MAX_OBJECTS)
        {
            let _pins = pins.map(|id| session.handles.roots.get(&id).cloned());
            self.collect_live(session)?;
        }
        Ok(())
    }

    pub(in crate::embedding) fn host_id(&self, session: &Persistent, id: u32) -> Option<usize> {
        session.handles.hosts.get(&id).copied()
    }

    pub(in crate::embedding) fn is_live_function(&self, id: usize) -> bool {
        self.values.lock().is_ok_and(|values| {
            mutation::data(values.get(&id)).is_some_and(|(_, p)| p.script_function)
        })
    }

    pub(super) fn live_owner(&self, id: usize) -> Option<usize> {
        let values = self.values.lock().ok()?;
        mutation::data(values.get(&id))?.1.live_owner
    }

    pub(super) fn new_live_builtin(
        &self,
        create: impl FnOnce(ObjectRef) -> Result<RuntimeValue, crate::interpreter::Error>
        + Send
        + 'static,
    ) -> Result<usize, Failure> {
        let id = self.global_object().ok_or(Failure::Execution)?;
        self.on_object(self.id, id, move |ctx, session, global| {
            let value = create(global).map_err(|_| Failure::Execution)?;
            ctx.export(session, value)
        })
    }

    /// The wrapper object of a primitive, which is a real object of the realm.
    pub(super) fn box_live(&self, value: usize) -> Result<usize, Failure> {
        let id = self.global_object().ok_or(Failure::Execution)?;
        self.on_object(self.id, id, move |ctx, session, global| {
            let value = ctx.import(session, value)?;
            let wrapper = global
                .embedding_box(&value)
                .map_err(|_| Failure::Execution)?;
            ctx.export(session, wrapper)
        })
    }

    // Error graphs are validated and charged before promotion. From
    // the first public operation onwards the VM owns the instance and slots.
    pub(super) fn promote_builtin(&self, id: usize) -> Result<usize, Failure> {
        self.on_object(self.id, id, move |_, _, _| Ok(id))
    }

    /// Store the property which defining a class's name on its non-extensible
    /// `instance` made, which a script cannot add from the class's handler.
    pub(in crate::embedding) fn hold_class_property(
        &self,
        instance: usize,
        name: Arc<[u16]>,
        value: usize,
        (writable, configurable): (bool, bool),
    ) -> Result<(), Failure> {
        self.on_object(self.id, instance, move |ctx, session, object| {
            let value = ctx.import(session, value)?;
            let key = PropertyKey::string(name.as_ref());
            object
                .embedding_hold_class_property(key, value, writable, configurable)
                .map_err(|_| Failure::Execution)
        })
    }

    /// Record that the class of `instance` answers for `name`.
    pub(in crate::embedding) fn note_class_claimed(
        &self,
        instance: usize,
        name: Arc<[u16]>,
    ) -> Result<(), Failure> {
        self.on_object(self.id, instance, move |_, _, object| {
            object
                .embedding_note_claimed(PropertyKey::string(name.as_ref()))
                .map_err(|_| Failure::Execution)
        })
    }

    fn on_object<T: Send + 'static>(
        &self,
        owner: usize,
        id: usize,
        action: impl FnOnce(&Self, &mut Persistent, ObjectRef) -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let context = OpaqueJSContextGroup::realm(owner)
            .filter(|c| c.group_id == self.group_id)
            .ok_or(Failure::Unsupported)?;
        let evaluator = context
            .evaluator
            .get_or_init(crate::embedding::evaluator::Evaluator::spawn)
            .as_ref()
            .ok_or(Failure::Execution)?;
        let ctx = context.clone();
        // Behind a proxy, operate on the plain object. The class part of an
        // operation has already run on the caller's thread.
        let id = self.proxy_target(id).unwrap_or(id);
        evaluator.call(move |session| {
            let session = session.as_mut().ok_or(Failure::Execution)?;
            let RuntimeValue::Object(object) = ctx.import(session, id)? else {
                return Err(Failure::Unsupported);
            };
            action(&ctx, session, object)
        })?
    }

    /// Drop only the embedding's temporary roots. The VM traces script
    /// reachability, including captured lexical environments and queued jobs.
    /// A suspended caller can still be using any of the handles it received.
    pub(in crate::embedding) fn collect_live(
        &self,
        session: &mut Persistent,
    ) -> Result<usize, Failure> {
        if session.is_suspended() || session.handles.roots.is_empty() {
            return session.collect(&[]).map_err(|_| Failure::Execution);
        }
        let global = self.bind_global(session)?;
        let RuntimeValue::Object(realm) = session.global_this().map_err(|_| Failure::Execution)?
        else {
            return Err(Failure::Execution);
        };
        // Declare before the heap guard so the final storage releases
        // (including reentrant external deallocators) happen after unlock,
        // even on early returns or unwinding.
        let mut retired = Vec::new();
        // Serialize with protect/unprotect. No script or host call runs in
        // this section. Detached C containers are not traced by the VM.
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        self.local_function
            .store(0, std::sync::atomic::Ordering::Release);
        let mut keep = HashSet::from([global]);
        // Instances reuse these for the life of their context.
        keep.extend(values.class_prototypes.values().copied());
        keep.extend(values.class_hooks.values().copied());
        for (&id, entry) in values.iter() {
            if entry.protections != 0
                || matches!(&entry.value, Value::Symbol(s) if Arc::strong_count(s)>1)
            {
                keep.insert(id);
            }
            if let Some((_, props)) = mutation::data(Some(entry)) {
                // Private properties are C edges even on a realm object.
                if let Some(private) = &props.private {
                    keep.extend(private.entries.values().copied());
                    // A global class's callbacks keep their object.
                    if props.global {
                        keep.extend(private.target);
                    }
                }
                if let Some(owner) = props.live_owner {
                    if owner == self.id && values.peer_leases.contains_key(&id) {
                        keep.insert(id);
                    }
                    // Only cross-realm C object edges are outside both
                    // heaps. Each VM traces its own symbol cells.
                    if owner != self.id {
                        keep.extend(
                            props
                                .lookup
                                .values()
                                .chain(props.symbols.values())
                                .filter_map(|s| {
                                    mutation::data(values.get(&s.id))
                                        .filter(|(_, p)| {
                                            p.typed.is_none() && p.live_owner == Some(self.id)
                                        })
                                        .map(|_| s.id)
                                }),
                        );
                    }
                    continue;
                }
                // A C-created view may be the only remaining owner of a
                // buffer exported from JavaScript. Until promotion there
                // is no hidden VM edge for the collector to trace.
                if let Some(typed::Typed::View(view)) = props.typed {
                    keep.insert(view.buffer);
                }
                keep.extend(props.prototype);
                keep.extend(props.symbols.keys().copied());
                keep.extend(
                    props
                        .lookup
                        .values()
                        .chain(props.symbols.values())
                        .map(|s| s.id),
                );
            }
        }
        session
            .handles
            .roots
            .retain(|id, value| keep.contains(id) || std::rc::Rc::strong_count(value) > 1);
        let result = session.collect(&[]);
        // A cell can survive through JS even when it has no C protections.
        // Reacquire by full heap/slot/generation, never by slot alone.
        let mut dead = HashSet::new();
        let mut retained = Vec::new();
        for (&cell, &id) in &session.handles.ids {
            if !session.handles.roots.contains_key(&id) {
                match realm.live_cell(cell).map_err(|_| Failure::Execution)? {
                    Some(value) => retained.push((id, value)),
                    None => {
                        dead.insert(id);
                    }
                }
            }
        }
        for (id, value) in retained {
            session.root_handle(id, value);
        }
        session.handles.ids.retain(|_, id| !dead.contains(id));
        session.handles.hosts.retain(|_, id| !dead.contains(id));
        // A peer wrapper can die before the original object. Drop only
        // that wrapper's lease. The owning VM retires the group token.
        for id in &dead {
            if mutation::data(values.get(id))
                .is_some_and(|(_, p)| p.live_owner.is_some_and(|owner| owner != self.id))
                && let Some(count) = values.peer_leases.get_mut(id)
            {
                *count -= 1;
                if *count == 0 {
                    values.peer_leases.remove(id);
                }
            }
        }
        // Detached objects have an independent lifetime in the C store.
        // The group also tracks symbol bindings held by sibling VMs.
        dead.retain(|id| {
            mutation::data(values.get(id)).is_some_and(|(_, p)| p.live_owner == Some(self.id))
                || matches!(values.get(id).map(|e| &e.value), Some(Value::Symbol(_)))
        });
        let finalizers = self.retire_objects(&mut dead, session.handles.roots.len());
        for id in &dead {
            if let Some(entry) = values.remove(id)
                && let Some((_, props)) = mutation::data(Some(&entry))
            {
                if let Some(t) = &props.typed {
                    values.typed_objects -= 1;
                    if let typed::Typed::Buffer(storage) = t {
                        values.buffer_bytes -= storage.capacity.div_ceil(8).max(1) * 8;
                        retired.push(storage.clone());
                    }
                }
                for other in props.links.keys() {
                    if let Some(peer) = mutation::edit(&mut values, *other) {
                        peer.links.remove(id);
                    }
                }
            }
        }
        drop(values);
        drop(retired);
        crate::embedding::ffi::Finalizer::run_all(finalizers);
        result.map_err(|_| Failure::Execution)
    }
}

#[cfg(test)]
mod tests;
