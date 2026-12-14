// SPDX-License-Identifier: BSD-3-Clause
//! Only the evaluator thread touches VM cells. C operations resolve the
//! receiver in the group first and wait for its owner without holding locks.

use super::*;
use crate::compiler::Persistent;
use crate::embedding::context::OpaqueJSContextGroup;

fn bind(session: &mut Persistent, id: usize, value: RuntimeValue) {
    if let RuntimeValue::Object(cell) | RuntimeValue::Symbol(cell) = &value {
        session.handles.ids.insert(cell.identity(), id);
        session.root_handle(id, value);
    }
}

impl OpaqueJSContext {
    fn bind_global(&self, session: &mut Persistent) -> Result<usize, Failure> {
        let id = self.global_object().ok_or(Failure::Execution)?;
        if !session.handles.roots.contains_key(&id) {
            let global = session.global_this().map_err(|_| Failure::Execution)?;
            bind(session, id, global);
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
            bind(session, id, value);
        }
        Ok(root)
    }

    pub(in crate::embedding) fn import(
        &self,
        session: &mut Persistent,
        id: usize,
    ) -> Result<RuntimeValue, Failure> {
        if self.global.get() == Some(&id) {
            self.bind_global(session)?;
        }
        if let Some(value) = session.handles.roots.get(&id) {
            return Ok(value.as_ref().clone());
        }
        let value = match self.decode(id).ok_or(Failure::Unsupported)? {
            Value::Null => ValueBits::NULL.into(),
            Value::Undefined => ValueBits::UNDEFINED.into(),
            Value::Boolean(b) => ValueBits::from_bool(b).into(),
            Value::Number(n) => ValueBits::from_number_purified(n).into(),
            Value::String(s) => RuntimeValue::String(s),
            Value::BigInt(n) => RuntimeValue::BigInt(n),
            Value::Symbol(description) => {
                let RuntimeValue::Object(global) =
                    session.global_this().map_err(|_| Failure::Execution)?
                else {
                    return Err(Failure::Execution);
                };
                global
                    .embedding_symbol(description.as_deref().map(Into::into))
                    .map_err(|_| Failure::Execution)?
            }
            value @ Value::Object(_)
                if matches!(self.call_target(id), Some(function::Target::Callback(_))) =>
            {
                let name = &value.function().ok_or(Failure::Unsupported)?.original_name;
                let host = session.handles.next_host;
                session.handles.next_host = host.checked_add(1).ok_or(Failure::Execution)?;
                let callback = session
                    .embedded_function(host, name, 0., false)
                    .map_err(|_| Failure::Execution)?;
                session.handles.hosts.insert(host, id);
                callback
            }
            _ => return Err(Failure::Unsupported),
        };
        bind(session, id, value.clone());
        Ok(value)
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
        evaluator.call(move |session| {
            let session = session.as_mut().ok_or(Failure::Execution)?;
            let RuntimeValue::Object(object) = ctx.import(session, id)? else {
                return Err(Failure::Unsupported);
            };
            action(&ctx, session, object)
        })?
    }

    pub(super) fn live_get(
        &self,
        owner: usize,
        id: usize,
        key: Vec<u16>,
    ) -> Result<usize, Failure> {
        self.on_object(owner, id, move |ctx, session, object| {
            let value = object.get(&key).map_err(|_| Failure::Unsupported)?;
            ctx.export(session, value)
        })
    }

    pub(super) fn live_has(&self, owner: usize, id: usize, key: Vec<u16>) -> Result<bool, Failure> {
        self.on_object(owner, id, move |_, _, object| {
            object
                .has(PropertyKey::String(key))
                .map_err(|_| Failure::Unsupported)
        })
    }

    pub(super) fn live_set(
        &self,
        owner: usize,
        id: usize,
        key: Vec<u16>,
        input: usize,
        flags: u32,
    ) -> Result<(), Failure> {
        if key.len() > MAX_UNITS || flags & !14 != 0 {
            return Err(Failure::Unsupported);
        }
        self.on_object(owner, id, move |ctx, session, object| {
            let value = ctx.import(session, input)?;
            let attrs = (flags != 0).then_some((flags & 2 == 0, flags & 4 == 0, flags & 8 == 0));
            object
                .embedding_put(PropertyKey::String(key), value, attrs)
                .map_err(|_| Failure::Execution)
        })
    }

    pub(super) fn live_delete(
        &self,
        owner: usize,
        id: usize,
        key: Vec<u16>,
    ) -> Result<bool, Failure> {
        self.on_object(owner, id, move |_, _, object| {
            object
                .embedding_delete(PropertyKey::String(key))
                .map_err(|_| Failure::Unsupported)
        })
    }
}

impl OpaqueJSContext {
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
        // Serialize with protect/unprotect. No script or host call runs in
        // this section. Detached C containers are not traced by the VM.
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let mut keep = HashSet::from([global]);
        for (&id, entry) in values.iter() {
            if entry.protections != 0 {
                keep.insert(id);
            }
            if let Some((_, props)) = mutation::data(Some(entry)) {
                if props.live_owner == Some(self.id) {
                    continue;
                }
                keep.extend(props.prototype);
                keep.extend(
                    props
                        .lookup
                        .values()
                        .chain(props.symbols.values())
                        .map(|s| s.id),
                );
                if let Some(private) = &props.private {
                    keep.extend(private.entries.values().copied());
                }
            }
        }
        session.handles.roots.retain(|id, _| keep.contains(id));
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
        // A callback can also be registered in a sibling VM, and detached
        // objects have an independent lifetime in the existing C store.
        dead.retain(|id| {
            mutation::data(values.get(id)).is_some_and(|(_, p)| p.live_owner == Some(self.id))
                || matches!(values.get(id).map(|e| &e.value), Some(Value::Symbol(_)))
        });
        for id in &dead {
            if let Some(entry) = values.remove(id)
                && let Some((_, props)) = mutation::data(Some(&entry))
            {
                for other in props.links.keys() {
                    if let Some(peer) = mutation::edit(&mut values, *other) {
                        peer.links.remove(id);
                    }
                }
            }
        }
        self.unregister_objects(&dead);
        result.map_err(|_| Failure::Execution)
    }
}

#[cfg(test)]
mod tests;
