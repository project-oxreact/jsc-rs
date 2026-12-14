// SPDX-License-Identifier: BSD-3-Clause
//! Weak collections use cell identities. The interpreter handles the
//! distinction between objects, eligible symbols and other primitives.

use super::{collection::Collection, *};
use std::collections::HashMap;

pub(super) struct WeakTable {
    pub(super) kind: CollectionKind,
    pub(super) entries: HashMap<Handle, Value>,
}

impl Object {
    pub(crate) fn weak_ref_target(&self) -> Option<Value> {
        match self.collection.as_deref() {
            Some(Collection::WeakRef(slot)) => Some(slot.map_or(Value::UNDEFINED, Value::Cell)),
            _ => None,
        }
    }

    // Shared with the interpreter's lexical environment reachability walk.
    // Neither keys nor conditional values belong in visit_values.
    pub(crate) fn visit_ephemerons(&self, mut visit: impl FnMut(Handle, Handle)) {
        if let Some(Collection::Weak(table)) = self.collection.as_deref()
            && table.kind == CollectionKind::Map
        {
            for (&key, &value) in &table.entries {
                if let Value::Cell(handle) = value {
                    visit(key, handle);
                }
            }
        }
    }
}

impl ObjectSpace {
    pub(crate) fn new_weak_ref(&self, proto: Value, target: Handle) -> Result<Value, ObjError> {
        self.require_live(Value::Cell(target))?;
        let cell = self.alloc(Some(proto), None, None)?;
        self.vm.write(cell, |object| {
            object.collection = Some(Box::new(Collection::WeakRef(Some(target))));
        })?;
        Ok(cell)
    }

    // None means an incompatible receiver. A cleared reference retains its brand.
    pub(crate) fn weak_ref_target(&self, cell: Value) -> Result<Option<Value>, ObjError> {
        Ok(self.vm.read(cell, Object::weak_ref_target)?)
    }

    /// Make an empty weak collection. Like other allocations it is unrooted.
    pub fn new_weak_collection(
        &self,
        proto: Option<Value>,
        kind: CollectionKind,
    ) -> Result<Value, ObjError> {
        let cell = self.alloc(proto, None, None)?;
        self.vm.write(cell, |object| {
            object.collection = Some(Box::new(Collection::Weak(WeakTable {
                kind,
                entries: HashMap::new(),
            })))
        })?;
        Ok(cell)
    }

    /// Inspect the internal brand without looking at any properties.
    pub fn weak_collection_kind(&self, cell: Value) -> Result<Option<CollectionKind>, ObjError> {
        if !cell.is_cell() {
            return Ok(None);
        }
        Ok(self
            .vm
            .read(cell, |object| match object.collection.as_deref() {
                Some(Collection::Weak(table)) => Some(table.kind),
                _ => None,
            })?)
    }

    fn with_weak_table<T>(
        &self,
        cell: Value,
        op: impl FnOnce(&mut WeakTable) -> T,
    ) -> Result<T, ObjError> {
        if !cell.is_cell() {
            return Err(ObjError::NotAnObject);
        }
        self.vm
            .write(cell, |object| match object.collection.as_deref_mut() {
                Some(Collection::Weak(table)) => Some(op(table)),
                _ => None,
            })?
            .ok_or(ObjError::NotAnObject)
    }

    /// Insert or replace an entry. Sets store no associated value.
    /// Return false on hitting the same capacity bound as strong collections.
    pub fn weak_collection_set(
        &self,
        cell: Value,
        key: Handle,
        value: Value,
    ) -> Result<bool, ObjError> {
        self.require_live(Value::Cell(key))?;
        self.require_live(value)?;
        self.with_weak_table(cell, |table| {
            if table.entries.len() >= MAX_COLLECTION_ENTRIES && !table.entries.contains_key(&key) {
                return false;
            }
            let value = if table.kind == CollectionKind::Map {
                value
            } else {
                Value::UNDEFINED
            };
            table.entries.insert(key, value);
            true
        })
    }

    /// A present WeakSet entry returns Some(undefined), distinct from a miss.
    pub fn weak_collection_get(&self, cell: Value, key: Handle) -> Result<Option<Value>, ObjError> {
        if !cell.is_cell() {
            return Err(ObjError::NotAnObject);
        }
        self.vm
            .read(cell, |object| match object.collection.as_deref() {
                Some(Collection::Weak(table)) => Some(table.entries.get(&key).copied()),
                _ => None,
            })?
            .ok_or(ObjError::NotAnObject)
    }

    /// Remove an entry, returning whether it existed.
    pub fn weak_collection_delete(&self, cell: Value, key: Handle) -> Result<bool, ObjError> {
        self.with_weak_table(cell, |table| table.entries.remove(&key).is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::CollectionScope;
    use crate::objects::tests::{alive, collect, put};

    #[test]
    fn weak_ref_clears_a_cycle_without_resurrecting_reused_slots() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let proto = space.new_object(None).unwrap();
        let target = space.new_object(None).unwrap();
        let weak = space.new_weak_ref(proto, target.handle().unwrap()).unwrap();
        scope.root(weak).unwrap();
        put(&space, target, "self", target);
        put(&space, target, "ref", weak);
        {
            let keep = space.vm().scope().unwrap();
            keep.root(target).unwrap();
            collect(&space);
            assert_eq!(space.weak_ref_target(weak).unwrap(), Some(target));
        }
        collect(&space);
        assert!(!alive(&space, target));
        let other = space.new_object(None).unwrap();
        assert_eq!(space.weak_ref_target(other).unwrap(), None);
        assert_eq!(space.weak_ref_target(weak).unwrap(), Some(Value::UNDEFINED));
    }

    fn insert(space: &ObjectSpace, table: Value, key: Value, value: Value) {
        assert!(
            space
                .weak_collection_set(table, key.handle().unwrap(), value)
                .unwrap()
        );
    }
    fn len(space: &ObjectSpace, table: Value) -> usize {
        space.with_weak_table(table, |t| t.entries.len()).unwrap()
    }

    #[test]
    fn live_key_unlocks_a_chain_but_values_cannot_rescue_their_keys() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let map = space
            .new_weak_collection(None, CollectionKind::Map)
            .unwrap();
        scope.root(map).unwrap();
        let a = space.new_object(None).unwrap();
        let b = space.new_object(None).unwrap();
        let c = space.new_object(None).unwrap();
        put(&space, c, "back", a);
        insert(&space, map, b, c);
        insert(&space, map, a, b);
        {
            let keys = space.vm().scope().unwrap();
            keys.root(a).unwrap();
            let report = collect(&space);
            assert_eq!(report.ephemeron_marks, 2);
            assert!(alive(&space, b) && alive(&space, c));
            assert_eq!(len(&space, map), 2);
        }
        assert_eq!(collect(&space).stale_edges, 0);
        assert_eq!(len(&space, map), 0);
        for target in [a, b, c] {
            assert!(!alive(&space, target));
        }
    }

    #[test]
    fn weak_set_and_scalar_entries_are_pruned_even_in_eden() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let set = space
            .new_weak_collection(None, CollectionKind::Set)
            .unwrap();
        let map = space
            .new_weak_collection(None, CollectionKind::Map)
            .unwrap();
        scope.root(set).unwrap();
        scope.root(map).unwrap();
        collect(&space);
        let key = space.new_object(None).unwrap();
        insert(&space, set, key, key);
        insert(&space, map, key, Value::int32(4));
        assert_eq!(space.collection_kind(set), Ok(None));
        assert_eq!(
            space.weak_collection_get(set, key.handle().unwrap()),
            Ok(Some(Value::UNDEFINED))
        );
        space.vm().collect_scope(CollectionScope::Eden).unwrap();
        assert!(!alive(&space, key));
        for table in [set, map] {
            assert_eq!(len(&space, table), 0);
        }
        assert!(
            space
                .weak_collection_set(map, key.handle().unwrap(), Value::NULL)
                .is_err()
        );
    }

    #[test]
    fn tenured_key_protects_a_young_value_through_eden_only() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let map = space
            .new_weak_collection(None, CollectionKind::Map)
            .unwrap();
        scope.root(map).unwrap();
        let key = space.new_object(None).unwrap();
        {
            let keys = space.vm().scope().unwrap();
            keys.root(key).unwrap();
            collect(&space);
        }
        let value = space.new_object(None).unwrap();
        insert(&space, map, key, value);
        let report = space.vm().collect_scope(CollectionScope::Eden).unwrap();
        assert_eq!(report.ephemeron_marks, 1);
        assert!(alive(&space, key) && alive(&space, value));
        assert_eq!(len(&space, map), 1);
        collect(&space);
        assert!(!alive(&space, key) && !alive(&space, value));
        assert_eq!(len(&space, map), 0);
    }

    #[test]
    fn replacement_deletion_and_table_death_release_values() {
        let space = ObjectSpace::new();
        let scope = space.vm().scope().unwrap();
        let key = space.new_object(None).unwrap();
        scope.root(key).unwrap();
        let map = space
            .new_weak_collection(None, CollectionKind::Map)
            .unwrap();
        let a = space.new_object(None).unwrap();
        let b = space.new_object(None).unwrap();
        let c;
        {
            let tables = space.vm().scope().unwrap();
            tables.root(map).unwrap();
            insert(&space, map, key, a);
            insert(&space, map, key, b);
            collect(&space);
            assert!(!alive(&space, a) && alive(&space, b));
            assert_eq!(
                space.weak_collection_delete(map, key.handle().unwrap()),
                Ok(true)
            );
            assert_eq!(
                space.weak_collection_delete(map, key.handle().unwrap()),
                Ok(false)
            );
            c = space.new_object(None).unwrap();
            insert(&space, map, key, c);
        }
        collect(&space);
        assert!(alive(&space, key));
        for v in [map, b, c] {
            assert!(!alive(&space, v));
        }
    }

    #[test]
    fn weak_ref_clearing_telemetry_tracks_forced_gc_weakmap_and_survivors_without_duplication() {
        let space = ObjectSpace::new();
        {
            let scope = space.vm().scope().unwrap();
            let proto = space.new_object(None).unwrap();
            scope.root(proto).unwrap();
            let map = space
                .new_weak_collection(Some(proto), CollectionKind::Map)
                .unwrap();
            scope.root(map).unwrap();

            // 1. Live WeakMap key keeps value alive -> WeakRef to that value must survive.
            let live_key = space.new_object(None).unwrap();
            let live_val = space.new_object(None).unwrap();
            scope.root(live_key).unwrap();
            insert(&space, map, live_key, live_val);
            let live_val_ref = space
                .new_weak_ref(proto, live_val.handle().unwrap())
                .unwrap();
            scope.root(live_val_ref).unwrap();

            // Forced Eden + Full GC keep live_val alive via ephemeron; 0 weak refs cleared.
            let eden_r = space.vm().collect_scope(CollectionScope::Eden).unwrap();
            assert_eq!((eden_r.weaks_cleared, eden_r.weak_refs_cleared), (0, 0));
            let full_r = collect(&space);
            assert_eq!((full_r.weaks_cleared, full_r.weak_refs_cleared), (0, 0));
            assert!(full_r.ephemeron_marks >= 1);
            assert_eq!(space.weak_ref_target(live_val_ref).unwrap(), Some(live_val));

            // 2. WeakMap key + value dropped together with a Heap Weak handle on the key
            //    and an object-layer WeakRef on the value -> separate, non-duplicated counts.
            let dead_key = space.new_object(None).unwrap();
            let dead_val = space.new_object(None).unwrap();
            insert(&space, map, dead_key, dead_val);
            let heap_weak_key = crate::handles::Weak::new(space.vm(), dead_key).unwrap();
            let dead_val_ref = space
                .new_weak_ref(proto, dead_val.handle().unwrap())
                .unwrap();
            scope.root(dead_val_ref).unwrap();

            let clear_full = collect(&space);
            assert_eq!(clear_full.weaks_cleared, 1);
            assert_eq!(clear_full.weak_refs_cleared, 1);
            assert_eq!(heap_weak_key.get().unwrap(), None);
            assert_eq!(
                space.weak_ref_target(dead_val_ref).unwrap(),
                Some(Value::UNDEFINED)
            );
            assert_eq!(space.weak_ref_target(live_val_ref).unwrap(), Some(live_val));
            assert_eq!(len(&space, map), 1);

            // Second forced Full GC must not double-count already-cleared weak refs.
            let repeat_full = collect(&space);
            assert_eq!(
                (repeat_full.weaks_cleared, repeat_full.weak_refs_cleared),
                (0, 0)
            );

            // 3. Two distinct young WeakRefs targeting the same dead young cell clear on Eden GC.
            let young_target = space.new_object(None).unwrap();
            let young_ref_1 = space
                .new_weak_ref(proto, young_target.handle().unwrap())
                .unwrap();
            let young_ref_2 = space
                .new_weak_ref(proto, young_target.handle().unwrap())
                .unwrap();
            scope.root(young_ref_1).unwrap();
            scope.root(young_ref_2).unwrap();

            let clear_eden = space.vm().collect_scope(CollectionScope::Eden).unwrap();
            assert_eq!(clear_eden.weaks_cleared, 0);
            assert_eq!(clear_eden.weak_refs_cleared, 2);
            assert_eq!(
                space.weak_ref_target(young_ref_1).unwrap(),
                Some(Value::UNDEFINED)
            );
            assert_eq!(
                space.weak_ref_target(young_ref_2).unwrap(),
                Some(Value::UNDEFINED)
            );

            // Following Eden + Full GCs add zero duplicate weak_refs_cleared.
            assert_eq!(
                space
                    .vm()
                    .collect_scope(CollectionScope::Eden)
                    .unwrap()
                    .weak_refs_cleared,
                0
            );
            assert_eq!(collect(&space).weak_refs_cleared, 0);
            assert_eq!(space.weak_ref_target(live_val_ref).unwrap(), Some(live_val));

            let t = space.vm().telemetry().unwrap();
            assert_eq!(t.total_weaks_cleared, 1);
            assert_eq!(t.total_weak_refs_cleared, 3);
            drop(heap_weak_key);
        }

        // Releasing all roots reclaims every object cleanly (no retained roots).
        let final_r = collect(&space);
        assert_eq!(final_r.live_cells, 0);
        assert_eq!(space.vm().stats().unwrap().heap_roots, 0);
        let final_t = space.vm().telemetry().unwrap();
        assert_eq!(final_t.total_weaks_cleared, 1);
        assert_eq!(final_t.total_weak_refs_cleared, 3);
    }
}
