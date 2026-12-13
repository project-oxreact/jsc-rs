// SPDX-License-Identifier: BSD-3-Clause
//! Owner barriers exercised through the same object operations as the VM.
use super::tests::{accessor, alive, collect, data, key, object, put};
use super::*;
use crate::heap::CollectionScope;

fn eden(space: &ObjectSpace) -> crate::heap::Collection {
    let report = space.vm().collect_scope(CollectionScope::Eden).unwrap();
    space.vm().verify().unwrap();
    report
}

#[test]
fn old_object_stores_preserve_young_edges_without_invoking_accessors() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let owner = object(&space, &scope, None);
    let array = space.new_array(None, 0).unwrap();
    scope.root(array).unwrap();
    let revoker = object(&space, &scope, None);
    collect(&space);
    assert_eq!(eden(&space).traced_cells, 0);
    let fresh = || space.new_object(None).unwrap();
    let [
        proto,
        name,
        private,
        element,
        symbol,
        capture,
        target,
        handler,
    ] = std::array::from_fn(|_| fresh());
    space.set_prototype_of(owner, Some(proto)).unwrap();
    space.put_private_field(owner, name, private, true).unwrap();
    let getter = space
        .new_function(Rc::new(|_, _| panic!("GC ran script")), vec![capture])
        .unwrap();
    space
        .define_own_property(owner, &key("a"), &accessor(Some(getter), None))
        .unwrap();
    let h = symbol.handle().unwrap();
    let sym = SymbolId::for_cell(h.index(), h.generation()).unwrap();
    space
        .define_own_property(owner, &PropertyKey::symbol(sym), &data(Value::NULL))
        .unwrap();
    put(&space, array, "2", element);
    put(&space, array, "100000", element);
    let proxy = space.new_proxy(target, handler).unwrap();
    space.install_revoker(revoker, proxy).unwrap();
    let report = eden(&space);
    assert_eq!((report.remembered_scans, report.conservative_scans), (3, 0));
    for v in [
        proto, name, private, element, symbol, capture, target, handler, proxy, getter,
    ] {
        assert!(alive(&space, v));
    }
    assert_eq!(eden(&space).traced_cells, 0);
    drop(scope);
    assert_eq!(collect(&space).live_cells, 0);
}

#[test]
fn changing_external_edges_and_shared_executor_slots_remain_conservative() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let external = object(&space, &scope, None);
    let executor = object(&space, &scope, None);
    let slot = Rc::new(StdCell::new(Value::NULL));
    let pair = Rc::new(StdCell::new([Value::NULL; 2]));
    collect(&space);
    let read = slot.clone();
    space
        .set_edge_source(external, Rc::new(move |visit| visit(read.get())))
        .unwrap();
    space
        .vm()
        .write(executor, |o| {
            o.promise = Some(Box::new(promise::Slot::Function(
                promise::Function::CapabilityExecutor(pair.clone()),
            )))
        })
        .unwrap();
    assert_eq!(eden(&space).remembered_scans, 2);
    for _ in 0..3 {
        let [a, b, c] = std::array::from_fn(|_| space.new_object(None).unwrap());
        slot.set(a);
        pair.set([b, c]);
        let r = eden(&space);
        assert_eq!(
            (r.conservative_scans, r.remembered_scans, r.promoted_cells),
            (2, 0, 3)
        );
        for v in [a, b, c] {
            assert!(alive(&space, v))
        }
    }
    slot.set(Value::NULL);
    pair.set([Value::NULL; 2]);
    assert_eq!(collect(&space).live_cells, 2);
}

#[test]
fn old_tables_and_ephemeron_chains_include_only_mutated_owners() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let map = space.new_collection(None, CollectionKind::Map).unwrap();
    let weak = space
        .new_weak_collection(None, CollectionKind::Map)
        .unwrap();
    let set = space.new_collection(None, CollectionKind::Set).unwrap();
    for v in [map, weak, set] {
        scope.root(v).unwrap();
    }
    collect(&space);
    let [a, b, c, dead, other] = std::array::from_fn(|_| space.new_object(None).unwrap());
    let key = CollectionKey::Cell(a.handle().unwrap());
    space.collection_set(map, key.clone(), a, a).unwrap();
    space.collection_set(set, key.clone(), a, a).unwrap();
    for (k, v) in [(b, c), (a, b), (dead, other), (other, dead)] {
        space
            .weak_collection_set(weak, k.handle().unwrap(), v)
            .unwrap();
    }
    let r = eden(&space);
    assert_eq!(
        (r.remembered_scans, r.ephemeron_marks, r.freed_cells),
        (3, 2, 2)
    );
    assert!(alive(&space, c));
    assert_eq!(space.collection_get(map, &key).unwrap(), Some(a));
    assert_eq!(
        space
            .weak_collection_get(weak, b.handle().unwrap())
            .unwrap(),
        Some(c)
    );
    assert!(space.collection_has(set, &key).unwrap());
    assert_eq!(eden(&space).traced_cells, 0);
    space.collection_clear(map).unwrap();
    space.collection_delete(set, &key).unwrap();
    assert_eq!(collect(&space).live_cells, 3);
    assert!(space.collection_set(map, key, a, c).is_err());
}

#[test]
fn weak_holding_is_queued_once_and_survives_until_taken() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let new = || space.new_object(None).unwrap();
    let callback = space
        .new_function(Rc::new(|_, _| panic!("script during GC")), vec![])
        .unwrap();
    let registry = space.new_registry(new(), callback).unwrap();
    scope.root(registry).unwrap();
    collect(&space);
    let target = new();
    let weak = space.new_weak_ref(new(), target.handle().unwrap()).unwrap();
    scope.root(weak).unwrap();
    let holding = new();
    space
        .register_finalizer(registry, target.handle().unwrap(), holding, new().handle())
        .unwrap();
    assert_eq!(eden(&space).remembered_scans, 1);
    assert_eq!(space.weak_ref_target(weak).unwrap(), Some(Value::UNDEFINED));
    assert_eq!(eden(&space).traced_cells, 0);
    assert_eq!(space.registry_counts(registry).unwrap(), Some((0, 1)));
    assert_eq!(
        space.take_finalizer(registry).unwrap(),
        Some((callback, holding))
    );
    assert_eq!(space.take_finalizer(registry).unwrap(), None);
    collect(&space);
    assert!(!alive(&space, holding));
}
