// SPDX-License-Identifier: BSD-3-Clause
//! Tests for `Map` and `Set` storage: SameValueZero keys, what the tracer
//! keeps alive, and reclamation of dead cycles. The compiled-script behaviour
//! is compared with the native shell in `tests/collections_vm.rs`.

use super::tests::{alive, collect, num, object};
use super::*;
use crate::handles::{Scope, Strong};

fn cell(value: Value) -> CollectionKey {
    CollectionKey::Cell(value.handle().expect("a cell"))
}

fn text(units: &str) -> CollectionKey {
    CollectionKey::String(units.encode_utf16().collect::<Vec<_>>().into())
}

fn number(n: f64) -> CollectionKey {
    CollectionKey::number(n)
}

fn bigint(value: i64) -> CollectionKey {
    CollectionKey::BigInt(std::sync::Arc::new(crate::bigint::BigInt::from_i64(value)))
}

fn new(space: &ObjectSpace, scope: &Scope<'_, Object>, kind: CollectionKind) -> Value {
    let value = space.new_collection(None, kind).unwrap();
    scope.root(value).unwrap().value()
}

fn put(space: &ObjectSpace, map: Value, key: CollectionKey, key_value: Value, value: Value) {
    assert!(space.collection_set(map, key, key_value, value).unwrap());
}

#[test]
fn keys_use_same_value_zero_and_identity() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let map = new(&space, &scope, CollectionKind::Map);
    let (a, b) = (object(&space, &scope, None), object(&space, &scope, None));
    let one = Value::int32(1);
    put(&space, map, number(f64::NAN), Value::number(f64::NAN), one);
    put(&space, map, number(0.0), Value::int32(0), Value::int32(2));
    put(&space, map, text("1"), Value::UNDEFINED, Value::int32(3));
    put(&space, map, number(1.0), Value::int32(1), Value::int32(4));
    put(&space, map, bigint(1), Value::UNDEFINED, Value::int32(10));
    put(&space, map, cell(a), a, Value::int32(5));
    put(&space, map, cell(b), b, Value::int32(6));
    put(
        &space,
        map,
        CollectionKey::Undefined,
        Value::UNDEFINED,
        Value::int32(7),
    );
    put(
        &space,
        map,
        CollectionKey::Null,
        Value::NULL,
        Value::int32(8),
    );
    put(
        &space,
        map,
        CollectionKey::Boolean(true),
        Value::TRUE,
        Value::int32(9),
    );
    assert_eq!(space.collection_size(map), Ok(10));

    let get = |key: &CollectionKey| space.collection_get(map, key).unwrap();
    assert_eq!(get(&number(f64::NAN)), Some(one));
    assert_eq!(get(&number(-f64::NAN)), Some(one));
    assert_eq!(get(&number(-0.0)), Some(Value::int32(2)));
    assert_eq!(get(&number(0.0)), Some(Value::int32(2)));
    assert_eq!(get(&text("1")), Some(Value::int32(3)));
    assert_eq!(get(&number(1.0)), Some(Value::int32(4)));
    assert_eq!(get(&bigint(1)), Some(Value::int32(10)));
    assert_eq!(get(&cell(a)), Some(Value::int32(5)));
    assert_eq!(get(&cell(b)), Some(Value::int32(6)));
    assert_eq!(get(&CollectionKey::Undefined), Some(Value::int32(7)));
    assert_eq!(get(&CollectionKey::Null), Some(Value::int32(8)));
    assert_eq!(get(&CollectionKey::Boolean(true)), Some(Value::int32(9)));
    assert_eq!(get(&CollectionKey::Boolean(false)), None);
    assert_eq!(get(&text("")), None);
    assert_eq!(get(&number(2.0)), None);
    assert!(
        !space
            .collection_has(map, &cell(space.new_object(None).unwrap()))
            .unwrap()
    );
}

#[test]
fn string_keys_compare_by_code_units() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let map = new(&space, &scope, CollectionKind::Map);
    let lone = |unit: u16| CollectionKey::String(vec![unit].into());
    put(&space, map, lone(0xd800), Value::UNDEFINED, Value::int32(1));
    put(&space, map, lone(0xd801), Value::UNDEFINED, Value::int32(2));
    assert_eq!(space.collection_size(map), Ok(2));
    assert_eq!(
        space.collection_get(map, &lone(0xd800)),
        Ok(Some(Value::int32(1)))
    );
    assert_eq!(
        space.collection_get(map, &lone(0xd801)),
        Ok(Some(Value::int32(2)))
    );
    assert_eq!(space.collection_get(map, &lone(0xfffd)), Ok(None));
}

#[test]
fn updating_keeps_the_first_key_and_deleting_forgets_it() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let map = new(&space, &scope, CollectionKind::Map);
    let (first, second) = (Value::int32(1), Value::number(1.5));
    put(&space, map, number(1.0), first, Value::int32(10));
    put(&space, map, number(1.0), second, Value::int32(11));
    assert_eq!(space.collection_size(map), Ok(1));
    assert_eq!(
        space.collection_entries(map).unwrap(),
        vec![(first, Value::int32(11))]
    );
    assert_eq!(space.collection_delete(map, &number(1.0)), Ok(true));
    assert_eq!(space.collection_delete(map, &number(1.0)), Ok(false));
    assert_eq!(space.collection_get(map, &number(1.0)), Ok(None));
    put(&space, map, number(2.0), Value::int32(2), Value::int32(1));
    put(&space, map, number(1.0), first, Value::int32(3));
    // A deleted key re-added goes to the end.
    let keys: Vec<_> = space
        .collection_entries(map)
        .unwrap()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(keys, vec![Value::int32(2), first]);
    space.collection_clear(map).unwrap();
    assert_eq!(space.collection_size(map), Ok(0));
    assert_eq!(space.collection_entries(map), Ok(vec![]));
}

#[test]
fn only_collections_answer_collection_questions() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let plain = object(&space, &scope, None);
    let set = new(&space, &scope, CollectionKind::Set);
    assert_eq!(space.collection_kind(plain), Ok(None));
    assert_eq!(space.collection_kind(Value::int32(3)), Ok(None));
    assert_eq!(space.collection_kind(set), Ok(Some(CollectionKind::Set)));
    assert_eq!(space.collection_size(plain), Err(ObjError::NotAnObject));
    assert_eq!(
        space.collection_clear(Value::NULL),
        Err(ObjError::NotAnObject)
    );
    assert_eq!(
        space.collection_has(plain, &CollectionKey::Null),
        Err(ObjError::NotAnObject)
    );
}

#[test]
fn entries_keep_their_keys_and_values_alive_and_nothing_else() {
    let space = ObjectSpace::new();
    let (map, key, value, replaced, deleted_key, deleted_value, cleared);
    let strong;
    {
        let scope = space.vm().scope().unwrap();
        map = new(&space, &scope, CollectionKind::Map);
        [key, value, replaced, deleted_key, deleted_value, cleared] =
            std::array::from_fn(|_| object(&space, &scope, None));
        put(&space, map, cell(key), key, replaced);
        put(&space, map, cell(deleted_key), deleted_key, deleted_value);
        put(&space, map, text("s"), Value::UNDEFINED, cleared);
        strong = Strong::new(space.vm(), Some(map)).unwrap();
    }
    // Overwriting releases the old value but not the key.
    put(&space, map, cell(key), key, value);
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(!alive(&space, replaced));
    for kept in [map, key, value, deleted_key, deleted_value, cleared] {
        assert!(alive(&space, kept));
    }
    // Deleting an entry releases its key and its value.
    assert_eq!(space.collection_delete(map, &cell(deleted_key)), Ok(true));
    assert_eq!(collect(&space).freed_cells, 2);
    assert!(!alive(&space, deleted_key) && !alive(&space, deleted_value));
    assert!(alive(&space, key) && alive(&space, value) && alive(&space, cleared));
    // Clearing releases everything.
    space.collection_clear(map).unwrap();
    assert_eq!(collect(&space).freed_cells, 3);
    assert!(alive(&space, map));
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(!alive(&space, map));
}

#[test]
fn a_set_keeps_object_keys_alive() {
    let space = ObjectSpace::new();
    let (set, member);
    let strong;
    {
        let scope = space.vm().scope().unwrap();
        set = new(&space, &scope, CollectionKind::Set);
        member = object(&space, &scope, None);
        put(&space, set, cell(member), member, member);
        strong = Strong::new(space.vm(), Some(set)).unwrap();
    }
    assert_eq!(collect(&space).freed_cells, 0);
    assert!(alive(&space, member));
    assert_eq!(space.collection_has(set, &cell(member)), Ok(true));
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 2);
    assert!(!alive(&space, set) && !alive(&space, member));
}

#[test]
fn unreachable_cycles_are_reclaimed() {
    let space = ObjectSpace::new();
    let (selfish, set, left, right, held, through_property);
    let strong;
    {
        let scope = space.vm().scope().unwrap();
        selfish = new(&space, &scope, CollectionKind::Map);
        set = new(&space, &scope, CollectionKind::Set);
        left = new(&space, &scope, CollectionKind::Map);
        right = new(&space, &scope, CollectionKind::Map);
        held = new(&space, &scope, CollectionKind::Map);
        through_property = object(&space, &scope, None);
        // A map that is its own key and value.
        put(&space, selfish, cell(selfish), selfish, selfish);
        // A set that contains itself.
        put(&space, set, cell(set), set, set);
        // Two maps that hold each other, one as a key and one as a value.
        put(&space, left, cell(right), right, right);
        put(&space, right, text("left"), Value::UNDEFINED, left);
        // A map reached from an ordinary object that it reaches back.
        super::tests::put(&space, through_property, "map", held);
        put(
            &space,
            held,
            text("owner"),
            Value::UNDEFINED,
            through_property,
        );
        strong = Strong::new(space.vm(), Some(held)).unwrap();
    }
    // The map held by a root keeps its cycle; the rest is garbage.
    let report = collect(&space);
    assert_eq!(report.freed_cells, 4);
    for dead in [selfish, set, left, right] {
        assert!(!alive(&space, dead));
    }
    assert!(alive(&space, held) && alive(&space, through_property));
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 2);
    assert!(!alive(&space, held) && !alive(&space, through_property));
}

#[test]
fn a_rooted_cycle_survives_and_stays_consistent() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let map = new(&space, &scope, CollectionKind::Map);
    put(&space, map, cell(map), map, map);
    assert_eq!(collect(&space).freed_cells, 0);
    assert_eq!(space.collection_get(map, &cell(map)), Ok(Some(map)));
    assert_eq!(space.collection_delete(map, &cell(map)), Ok(true));
    assert_eq!(space.collection_size(map), Ok(0));
}

#[test]
fn a_collection_is_full_at_the_limit() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let set = new(&space, &scope, CollectionKind::Set);
    for n in 0..MAX_COLLECTION_ENTRIES {
        let key = Value::number(n as f64);
        assert!(
            space
                .collection_set(set, number(n as f64), key, key)
                .unwrap()
        );
    }
    assert_eq!(space.collection_size(set), Ok(MAX_COLLECTION_ENTRIES));
    let extra = number(-1.0);
    // A new key is refused and changes nothing; an existing key still updates.
    assert_eq!(
        space.collection_set(set, extra.clone(), Value::int32(-1), Value::int32(-1)),
        Ok(false)
    );
    assert_eq!(space.collection_has(set, &extra), Ok(false));
    assert_eq!(
        space.collection_set(set, number(5.0), Value::int32(5), Value::int32(5)),
        Ok(true)
    );
    // Deleting makes room again.
    assert_eq!(space.collection_delete(set, &number(7.0)), Ok(true));
    assert_eq!(
        space.collection_set(set, extra, Value::int32(-1), Value::int32(-1)),
        Ok(true)
    );
    assert_eq!(space.collection_size(set), Ok(MAX_COLLECTION_ENTRIES));
}

fn iterator(space: &ObjectSpace, target: Value, mode: IterationKind) -> Value {
    space.new_collection_iterator(None, target, mode).unwrap()
}

fn step(space: &ObjectSpace, iterator: Value) -> Option<(Value, Value)> {
    match space.collection_iterator_next(iterator).unwrap() {
        IterationStep::Done => None,
        IterationStep::Item { key, value, .. } => Some((key, value)),
    }
}

#[test]
fn an_array_iterator_keeps_its_array_alive_until_it_ends() {
    let space = ObjectSpace::new();
    let (array, held);
    let strong;
    {
        array = space.new_array(None, 0).unwrap();
        let array_strong = Strong::new(space.vm(), Some(array)).unwrap();
        held = space
            .new_array_iterator(None, array, IterationKind::Values)
            .unwrap();
        strong = Strong::new(space.vm(), Some(held)).unwrap();
        drop(array_strong);
    }
    assert_eq!(space.array_iterator(held), Ok(Some(IterationKind::Values)));
    assert_eq!(space.collection_iterator(held), Ok(None));
    assert_eq!(space.collection_kind(held), Ok(None));
    assert_eq!(
        space.array_iterator_state(held),
        Ok(Some((IterationKind::Values, Some(array), 0)))
    );
    // Only the iterator is rooted, so its target keeps the array alive.
    assert_eq!(collect(&space).freed_cells, 0);
    assert!(alive(&space, array));
    assert!(alive(&space, held));
    // Exhaustion releases the target and then the array can be reclaimed.
    space.array_iterator_update(held, 0, None).unwrap();
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(!alive(&space, array));
    assert!(alive(&space, held));
    assert_eq!(
        space.array_iterator_state(held),
        Ok(Some((IterationKind::Values, None, 0)))
    );
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 1);
}

#[test]
fn an_iterator_is_live_across_adds_deletes_and_clears() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let map = new(&space, &scope, CollectionKind::Map);
    for n in 1..=4 {
        put(&space, map, number(f64::from(n)), num(n), num(n * 10));
    }
    let it = scope
        .root(iterator(&space, map, IterationKind::Entries))
        .unwrap()
        .value();
    assert_eq!(step(&space, it), Some((num(1), num(10))));
    // An unvisited entry that is deleted is skipped; one added later is seen.
    assert_eq!(space.collection_delete(map, &number(2.0)), Ok(true));
    put(&space, map, number(5.0), num(5), num(50));
    assert_eq!(step(&space, it), Some((num(3), num(30))));
    // A visited entry that is deleted and added again is visited again, last.
    assert_eq!(space.collection_delete(map, &number(1.0)), Ok(true));
    put(&space, map, number(1.0), num(1), num(11));
    assert_eq!(step(&space, it), Some((num(4), num(40))));
    // After a clear the entries added since are visited.
    space.collection_clear(map).unwrap();
    put(&space, map, number(9.0), num(9), num(90));
    assert_eq!(step(&space, it), Some((num(9), num(90))));
    assert_eq!(step(&space, it), None);
    // Exhaustion is permanent.
    put(&space, map, number(10.0), num(10), num(100));
    assert_eq!(step(&space, it), None);
    // A new iterator starts over.
    let again = iterator(&space, map, IterationKind::Keys);
    assert_eq!(step(&space, again), Some((num(9), num(90))));
}

#[test]
fn iterators_report_what_they_walk() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let set = new(&space, &scope, CollectionKind::Set);
    let plain = object(&space, &scope, None);
    put(&space, set, text("a"), plain, plain);
    let it = iterator(&space, set, IterationKind::Values);
    assert_eq!(
        space.collection_iterator(it),
        Ok(Some((CollectionKind::Set, IterationKind::Values)))
    );
    // An iterator is not a collection, and a collection is not an iterator.
    assert_eq!(space.collection_kind(it), Ok(None));
    assert_eq!(space.collection_iterator(set), Ok(None));
    assert_eq!(space.collection_iterator(plain), Ok(None));
    assert_eq!(space.collection_iterator(Value::NULL), Ok(None));
    assert_eq!(space.collection_size(it), Err(ObjError::NotAnObject));
    assert_eq!(
        space.new_collection_iterator(None, plain, IterationKind::Keys),
        Err(ObjError::NotAnObject)
    );
    assert_eq!(
        space.new_collection_iterator(None, it, IterationKind::Keys),
        Err(ObjError::NotAnObject)
    );
    assert_eq!(
        space.collection_iterator_next(plain),
        Err(ObjError::NotAnObject)
    );
    // A set yields the key in both positions.
    assert_eq!(step(&space, it), Some((plain, plain)));
}

#[test]
fn an_iterator_keeps_its_collection_alive_until_it_ends() {
    let space = ObjectSpace::new();
    let (map, key, value, held);
    let strong;
    {
        let scope = space.vm().scope().unwrap();
        map = new(&space, &scope, CollectionKind::Map);
        [key, value] = std::array::from_fn(|_| object(&space, &scope, None));
        put(&space, map, cell(key), key, value);
        let it = iterator(&space, map, IterationKind::Entries);
        held = it;
        strong = Strong::new(space.vm(), Some(it)).unwrap();
    }
    // Only the iterator is rooted: it holds the map and the map its entries.
    assert_eq!(collect(&space).freed_cells, 0);
    for kept in [map, key, value, held] {
        assert!(alive(&space, kept));
    }
    assert_eq!(step(&space, held), Some((key, value)));
    assert_eq!(collect(&space).freed_cells, 0);
    // Reaching the end lets go of the collection and its contents.
    assert_eq!(step(&space, held), None);
    assert_eq!(collect(&space).freed_cells, 3);
    assert!(alive(&space, held));
    for gone in [map, key, value] {
        assert!(!alive(&space, gone));
    }
    assert_eq!(step(&space, held), None);
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 1);
}

#[test]
fn a_collection_and_its_own_iterator_are_reclaimed_together() {
    let space = ObjectSpace::new();
    let (map, set, it_map, it_set);
    {
        let scope = space.vm().scope().unwrap();
        map = new(&space, &scope, CollectionKind::Map);
        set = new(&space, &scope, CollectionKind::Set);
        it_map = iterator(&space, map, IterationKind::Values);
        it_set = iterator(&space, set, IterationKind::Keys);
        // The map holds an iterator over itself, the set one over the map.
        put(&space, map, text("self"), Value::UNDEFINED, it_map);
        put(&space, set, cell(map), map, map);
        put(&space, set, text("iter"), Value::UNDEFINED, it_set);
        // An iterator over the set is held by the map.
        let over_set = iterator(&space, set, IterationKind::Entries);
        put(&space, map, text("set"), Value::UNDEFINED, over_set);
    }
    let report = collect(&space);
    assert_eq!(report.freed_cells, 5);
    for gone in [map, set, it_map, it_set] {
        assert!(!alive(&space, gone));
    }
}

#[test]
fn an_exhausted_iterator_outlives_a_collection_that_is_gone() {
    let space = ObjectSpace::new();
    let it;
    let strong;
    {
        let scope = space.vm().scope().unwrap();
        let map = new(&space, &scope, CollectionKind::Map);
        put(&space, map, number(1.0), num(1), num(2));
        it = iterator(&space, map, IterationKind::Keys);
        strong = Strong::new(space.vm(), Some(it)).unwrap();
        assert_eq!(step(&space, it), Some((num(1), num(2))));
        assert_eq!(step(&space, it), None);
    }
    assert_eq!(collect(&space).freed_cells, 1);
    // The table's storage is gone with the cell; the iterator never reads it.
    assert_eq!(step(&space, it), None);
    drop(strong);
}
