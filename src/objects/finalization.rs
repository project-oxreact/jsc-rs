// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Cleanup grouping follows
// JavaScriptCore's JSFinalizationRegistry.cpp. See ../interpreter/WEAK-REF-LICENSES.

//! Only the callback and holdings form strong edges. Collector work ends at
//! moving holdings to ready lists. The VM takes one item before each call so
//! unregister and a reentrant collection can still change the remaining work.

use super::{collection::Collection, *};
use crate::heap::Liveness;
use std::collections::HashMap;

#[derive(Default)]
struct Group {
    live: Vec<(Handle, Value)>,
    ready: Vec<Value>,
}

impl Group {
    fn storage(&self) -> usize {
        self.live.capacity() * size_of::<(Handle, Value)>()
            + self.ready.capacity() * size_of::<Value>()
    }

    fn prune(&mut self, live: &Liveness<'_>) {
        self.live.retain(|&(target, holdings)| {
            if live.is_live(target) {
                true
            } else {
                self.ready.push(holdings);
                false
            }
        });
    }
}

pub(super) struct Registry {
    callback: Value,
    unkeyed: Group,
    tokens: HashMap<Handle, Group>,
    ready_tokens: Vec<Handle>,
    // Sum vector capacities incrementally so adding N token groups does
    // not require N scans. Refresh after pruning merges or drops groups.
    group_bytes: usize,
    count: usize,
    dead: usize,
}

impl Registry {
    pub(super) fn visit_values(&self, visit: &mut impl FnMut(Value)) {
        visit(self.callback);
        for group in self.tokens.values().chain([&self.unkeyed]) {
            for &(_, holding) in &group.live {
                visit(holding);
            }
            group.ready.iter().copied().for_each(&mut *visit);
        }
    }

    pub(super) fn estimated_size(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.tokens.capacity() * std::mem::size_of::<(Handle, Group)>()
            + self.ready_tokens.capacity() * std::mem::size_of::<Handle>()
            + self.group_bytes
    }

    pub(super) fn prune(&mut self, live: &Liveness<'_>) {
        self.unkeyed.prune(live);
        self.ready_tokens.clear();
        self.dead = self.unkeyed.ready.len();
        self.tokens.retain(|&token, group| {
            group.prune(live);
            self.dead += group.ready.len();
            if !live.is_live(token) {
                // Losing a token does not cancel its registrations.
                self.unkeyed.live.append(&mut group.live);
                self.unkeyed.ready.append(&mut group.ready);
                return false;
            }
            if !group.ready.is_empty() {
                self.ready_tokens.push(token);
            }
            true
        });
        self.group_bytes =
            self.unkeyed.storage() + self.tokens.values().map(Group::storage).sum::<usize>();
    }

    fn take(&mut self) -> Option<Value> {
        if let Some(value) = self.unkeyed.ready.pop() {
            return Some(value);
        }
        while let Some(&token) = self.ready_tokens.last() {
            if let Some(group) = self.tokens.get_mut(&token)
                && let Some(value) = group.ready.pop()
            {
                if group.ready.is_empty() {
                    self.ready_tokens.pop();
                    if group.live.is_empty() {
                        self.group_bytes -= group.storage();
                        self.tokens.remove(&token);
                    }
                }
                return Some(value);
            }
            // The callback may have unregistered the rest of this group.
            self.ready_tokens.pop();
        }
        None
    }
}

impl ObjectSpace {
    pub(crate) fn new_registry(&self, proto: Value, callback: Value) -> Result<Value, ObjError> {
        self.require_live(callback)?;
        let cell = self.alloc(Some(proto), None, None)?;
        let registry = Registry {
            callback,
            unkeyed: Group::default(),
            tokens: HashMap::new(),
            ready_tokens: Vec::new(),
            group_bytes: 0,
            count: 0,
            dead: 0,
        };
        self.vm.write(cell, |o| {
            o.collection = Some(Box::new(Collection::Registry(Box::new(registry))))
        })?;
        Ok(cell)
    }

    // Live and pending registrations, or None for an incompatible receiver.
    pub(crate) fn registry_counts(&self, cell: Value) -> Result<Option<(usize, usize)>, ObjError> {
        Ok(self.vm.read(cell, |o| match o.collection.as_deref() {
            Some(Collection::Registry(r)) => Some((r.count - r.dead, r.dead)),
            _ => None,
        })?)
    }

    fn with_registry<T>(
        &self,
        cell: Value,
        f: impl FnOnce(&mut Registry) -> T,
    ) -> Result<T, ObjError> {
        self.vm
            .write(cell, |o| match o.collection.as_deref_mut() {
                Some(Collection::Registry(r)) => Some(f(r)),
                _ => None,
            })?
            .ok_or(ObjError::NotAnObject)
    }

    pub(crate) fn register_finalizer(
        &self,
        cell: Value,
        target: Handle,
        holdings: Value,
        token: Option<Handle>,
    ) -> Result<bool, ObjError> {
        self.require_live(Value::Cell(target))?;
        self.require_live(holdings)?;
        if let Some(token) = token {
            self.require_live(Value::Cell(token))?;
        }
        self.with_registry(cell, |r| {
            if r.count >= MAX_COLLECTION_ENTRIES {
                return false;
            }
            let group = match token {
                Some(token) => r.tokens.entry(token).or_default(),
                None => &mut r.unkeyed,
            };
            let before = group.storage();
            group.live.push((target, holdings));
            r.group_bytes += group.storage() - before;
            r.count += 1;
            true
        })
    }

    pub(crate) fn unregister_finalizer(
        &self,
        cell: Value,
        token: Handle,
    ) -> Result<bool, ObjError> {
        self.with_registry(cell, |r| {
            let Some(group) = r.tokens.remove(&token) else {
                return false;
            };
            r.group_bytes -= group.storage();
            r.count -= group.live.len() + group.ready.len();
            r.dead -= group.ready.len();
            true
        })
    }

    pub(crate) fn take_finalizer(&self, cell: Value) -> Result<Option<(Value, Value)>, ObjError> {
        self.with_registry(cell, |r| {
            let value = r.take()?;
            r.count -= 1;
            r.dead -= 1;
            Some((r.callback, value))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::tests::{alive, collect, put};

    #[test]
    fn registry_keeps_only_callback_and_holdings_through_cleanup() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let object = || space.new_object(None).unwrap();
        let callback = object();
        let registry = space.new_registry(object(), callback).unwrap();
        scope.root(registry).unwrap();
        let key = object();
        let token = object();
        let held = object();
        put(&space, key, "self", key);
        put(&space, key, "token", token);
        put(&space, token, "target", key);
        space
            .register_finalizer(registry, key.handle().unwrap(), held, token.handle())
            .unwrap();
        {
            let active = space.vm().scope().unwrap();
            active.root(key).unwrap();
            collect(&space);
            assert_eq!(space.take_finalizer(registry).unwrap(), None);
        }
        collect(&space);
        assert!(!alive(&space, key) && !alive(&space, token));
        collect(&space);
        assert!(alive(&space, held) && alive(&space, callback));
        assert_eq!(
            space.take_finalizer(registry).unwrap(),
            Some((callback, held))
        );
        assert_eq!(space.take_finalizer(registry).unwrap(), None);
        collect(&space);
        assert!(!alive(&space, held) && alive(&space, callback));
    }

    #[test]
    fn dead_token_preserves_live_registration_and_unregister_cancels_ready_group() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let object = || space.new_object(None).unwrap();
        let callback = object();
        let registry = space.new_registry(object(), callback).unwrap();
        scope.root(registry).unwrap();
        let token = object();
        scope.root(token).unwrap();
        let lost = object();
        let key = object();
        let kept = object();
        {
            let active = space.vm().scope().unwrap();
            active.root(key).unwrap();
            space
                .register_finalizer(registry, key.handle().unwrap(), kept, lost.handle())
                .unwrap();
            for target in [key, object(), object()] {
                space
                    .register_finalizer(
                        registry,
                        target.handle().unwrap(),
                        object(),
                        token.handle(),
                    )
                    .unwrap();
            }
            collect(&space);
            assert!(!alive(&space, lost));
            assert_eq!(space.registry_counts(registry).unwrap(), Some((2, 2)));
            assert!(
                space
                    .unregister_finalizer(registry, token.handle().unwrap())
                    .unwrap()
            );
            assert_eq!(space.take_finalizer(registry).unwrap(), None);
        }
        collect(&space);
        assert_eq!(
            space.take_finalizer(registry).unwrap(),
            Some((callback, kept))
        );
        assert_eq!(space.take_finalizer(registry).unwrap(), None);
    }

    #[test]
    fn holding_edges_count_but_unreachable_registries_do_not() {
        let space = ObjectSpace::new();
        let object = || space.new_object(None).unwrap();
        let callback = object();
        let registry = space.new_registry(object(), callback).unwrap();
        let key = object();
        let held = object();
        put(&space, held, "target", key);
        put(&space, callback, "registry", registry);
        space
            .register_finalizer(registry, key.handle().unwrap(), held, None)
            .unwrap();
        {
            let active = space.vm().scope().unwrap();
            active.root(registry).unwrap();
            collect(&space);
            assert!(alive(&space, key));
            assert_eq!(space.take_finalizer(registry).unwrap(), None);
        }
        collect(&space);
        for value in [key, held, callback, registry] {
            assert!(!alive(&space, value));
        }
    }
}
