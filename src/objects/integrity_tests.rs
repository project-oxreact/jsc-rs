// SPDX-License-Identifier: BSD-3-Clause
//! Tests for integrity levels, `Object.assign` and enumerable own property
//! collection. Live comparison with the native shell is in
//! `integrity_differential.rs`.

use super::tests::{
    accessor, alive, callback, collect, data, function, get, key, names, num, object, put,
};
use super::*;
use crate::handles::{Scope, Strong, Weak};
use std::cell::RefCell;

const READONLY: &str = "Attempted to assign to readonly property.";
const NOT_EXTENSIBLE: &str = "Attempting to define property on object that is not extensible.";

fn array(space: &ObjectSpace, scope: &Scope<'_, Object>, length: u32) -> Value {
    let value = space.new_array(None, length).unwrap();
    scope.root(value).unwrap().value()
}

fn index(n: u32) -> PropertyKey {
    PropertyKey::from(n.to_string())
}

fn fill(space: &ObjectSpace, target: Value, count: i32) {
    for n in 0..count {
        put(space, target, &n.to_string(), num(n));
    }
}

fn type_error(message: &'static str) -> Result<Value, ObjError> {
    Err(ObjError::TypeError(message))
}

fn non_enumerable(value: Value) -> Descriptor<Value> {
    Descriptor::data(Some(value), Some(true), Some(false), Some(true))
}

#[test]
fn freeze_makes_data_read_only_and_every_property_permanent() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let proto = object(&space, &scope, None);
    let target = object(&space, &scope, Some(proto));
    let getter = function(&space, &scope, callback(|_, _| Ok(num(5))));
    put(&space, target, "a", num(1));
    space
        .define_own_property(target, &key("g"), &accessor(Some(getter), None))
        .unwrap();
    space
        .define_own_property(target, &key("hidden"), &non_enumerable(num(2)))
        .unwrap();
    assert!(!space.is_frozen(target).unwrap());
    assert!(!space.is_sealed(target).unwrap());

    assert_eq!(space.freeze(target), Ok(target));
    assert!(space.is_frozen(target).unwrap() && space.is_sealed(target).unwrap());
    assert!(!space.is_extensible(target).unwrap());
    assert_eq!(
        space.get_own_property(target, &key("a")).unwrap(),
        Some(Property::data(num(1), false, true, false))
    );
    assert_eq!(
        space.get_own_property(target, &key("hidden")).unwrap(),
        Some(Property::data(num(2), false, false, false))
    );
    assert_eq!(
        space.get_own_property(target, &key("g")).unwrap(),
        Some(Property::Accessor {
            get: getter,
            set: Value::UNDEFINED,
            enumerable: true,
            configurable: false
        })
    );
    // Nothing about it can change any more.
    assert!(!space.set(target, &key("a"), num(2), target).unwrap());
    assert!(!space.set(target, &key("new"), num(2), target).unwrap());
    assert!(!space.delete(target, &key("a")).unwrap());
    assert!(!space.set_prototype_of(target, None).unwrap());
    assert_eq!(get(&space, target, "g"), num(5));
    assert_eq!(
        space.define_own_property(target, &key("a"), &data(num(1))),
        Err(ObjError::Define(DefineError::ChangeConfigurable))
    );
    // Freezing again changes nothing, and the prototype is not touched.
    space.freeze(target).unwrap();
    assert!(!space.is_frozen(proto).unwrap());
    assert!(space.is_extensible(proto).unwrap());
}

#[test]
fn seal_keeps_writability_and_is_weaker_than_freeze() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    put(&space, target, "a", num(1));
    assert_eq!(space.seal(target), Ok(target));
    assert!(space.is_sealed(target).unwrap());
    assert!(
        !space.is_frozen(target).unwrap(),
        "a writable property remains"
    );
    assert_eq!(
        space.get_own_property(target, &key("a")).unwrap(),
        Some(Property::data(num(1), true, true, false))
    );
    assert!(space.set(target, &key("a"), num(2), target).unwrap());
    assert!(!space.delete(target, &key("a")).unwrap());
    assert!(!space.set(target, &key("b"), num(2), target).unwrap());
    // Freezing a sealed object finishes the job.
    space.freeze(target).unwrap();
    assert!(space.is_frozen(target).unwrap());
}

#[test]
fn the_tests_follow_the_specification_for_edge_cases() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    // An empty non-extensible object is both frozen and sealed.
    let empty = object(&space, &scope, None);
    assert!(!space.is_frozen(empty).unwrap(), "still extensible");
    space.prevent_extensions(empty).unwrap();
    assert!(space.is_frozen(empty).unwrap() && space.is_sealed(empty).unwrap());
    // Non-extensible with a configurable property: neither.
    let loose = object(&space, &scope, None);
    put(&space, loose, "a", num(1));
    space.prevent_extensions(loose).unwrap();
    assert!(!space.is_sealed(loose).unwrap() && !space.is_frozen(loose).unwrap());
    // A sealed accessor-only object is frozen: accessors have no writable.
    let getter = function(&space, &scope, callback(|_, _| Ok(num(1))));
    let accessors = object(&space, &scope, None);
    space
        .define_own_property(accessors, &key("g"), &accessor(Some(getter), None))
        .unwrap();
    space.seal(accessors).unwrap();
    assert!(space.is_frozen(accessors).unwrap());
    // Primitives pass through and count as frozen and sealed.
    for primitive in [num(7), Value::UNDEFINED, Value::NULL, Value::TRUE] {
        assert_eq!(space.freeze(primitive), Ok(primitive));
        assert_eq!(space.seal(primitive), Ok(primitive));
        assert!(space.is_frozen(primitive).unwrap() && space.is_sealed(primitive).unwrap());
    }
    // Stale and foreign objects are refused rather than reported as frozen.
    let dead = space.new_object(None).unwrap();
    collect(&space);
    assert_eq!(space.freeze(dead), Err(ObjError::Vm(VmError::Stale)));
    assert_eq!(space.is_frozen(dead), Err(ObjError::Vm(VmError::Stale)));
}

#[test]
fn freezing_an_array_freezes_elements_and_length() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    fill(&space, a, 2);
    put(&space, a, "name", num(9));
    space.freeze(a).unwrap();
    assert!(space.is_frozen(a).unwrap());
    assert_eq!(
        space.get_own_property(a, &index(0)).unwrap(),
        Some(Property::data(num(0), false, true, false))
    );
    assert_eq!(
        space.get_own_property(a, &key("length")).unwrap(),
        Some(Property::data(num(2), false, false, false))
    );
    assert!(!space.set(a, &index(0), num(5), a).unwrap());
    assert!(!space.set(a, &index(2), num(5), a).unwrap());
    assert!(!space.set(a, &key("length"), num(0), a).unwrap());
    assert!(!space.delete(a, &index(1)).unwrap());
    assert_eq!(space.array_length(a).unwrap(), Some(2));
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["0", "1", "length", "name"]
    );
    // A length that was already non-writable freezes the same way.
    let b = array(&space, &scope, 3);
    space
        .define_own_property(
            b,
            &key("length"),
            &Descriptor::data(None, Some(false), None, None),
        )
        .unwrap();
    space.freeze(b).unwrap();
    assert!(space.is_frozen(b).unwrap());
}

#[test]
fn sealing_an_array_keeps_length_writable_but_blocks_deletion() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    fill(&space, a, 3);
    space.seal(a).unwrap();
    assert!(space.is_sealed(a).unwrap() && !space.is_frozen(a).unwrap());
    assert_eq!(
        space.get_own_property(a, &key("length")).unwrap(),
        Some(Property::data(num(3), true, false, false))
    );
    // Growing is impossible (not extensible) but length may be rewritten up;
    // shrinking stops at the sealed top element.
    assert!(space.set(a, &key("length"), num(5), a).unwrap());
    assert_eq!(space.array_length(a).unwrap(), Some(5));
    assert!(!space.set(a, &key("length"), num(0), a).unwrap());
    assert_eq!(space.array_length(a).unwrap(), Some(3));
    assert!(space.set(a, &index(1), num(7), a).unwrap());
    assert!(!space.set(a, &index(3), num(7), a).unwrap());
}

#[test]
fn a_huge_sparse_array_freezes_without_visiting_holes() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = space.new_array(None, u32::MAX).unwrap();
    scope.root(a).unwrap();
    put(&space, a, "7", num(1));
    put(&space, a, "4000000000", num(2));
    space.freeze(a).unwrap();
    assert!(space.is_frozen(a).unwrap());
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["7", "4000000000", "length"]
    );
}

#[test]
fn integrity_levels_keep_everything_they_reference_alive() {
    let space = ObjectSpace::new();
    let (target, value, getter, captured);
    {
        let scope = space.vm().scope().unwrap();
        target = object(&space, &scope, None);
        value = object(&space, &scope, None);
        captured = object(&space, &scope, None);
        getter = space
            .new_function(callback(|_, call| Ok(call.captures[0])), vec![captured])
            .unwrap();
        scope.root(getter).unwrap();
        put(&space, target, "v", value);
        space
            .define_own_property(target, &key("g"), &accessor(Some(getter), None))
            .unwrap();
        space.freeze(target).unwrap();
    }
    let strong = Strong::new(space.vm(), Some(target)).unwrap();
    assert_eq!(collect(&space).freed_cells, 0);
    for reachable in [value, getter, captured] {
        assert!(alive(&space, reachable));
    }
    assert_eq!(get(&space, target, "g"), captured);
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 4);
}

#[test]
fn enumeration_lists_enumerable_string_keys_in_order() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    for name in ["b", "2", "a", "1"] {
        put(&space, target, name, num(name.len() as i32));
    }
    let symbol = PropertyKey::symbol(space.new_symbol());
    space
        .define_own_property(target, &symbol, &data(num(0)))
        .unwrap();
    space
        .define_own_property(target, &key("hidden"), &non_enumerable(num(0)))
        .unwrap();

    assert_eq!(
        names(&space.enumerable_own_keys(target).unwrap()),
        ["1", "2", "b", "a"]
    );
    assert_eq!(
        space.enumerable_own_values(target).unwrap(),
        [num(1), num(1), num(1), num(1)]
    );
    assert_eq!(
        names(
            &space
                .enumerable_own_entries(target)
                .unwrap()
                .into_iter()
                .map(|(key, _)| key)
                .collect::<Vec<_>>()
        ),
        ["1", "2", "b", "a"]
    );
    // Arrays list present indices only, then named properties.
    let a = array(&space, &scope, 5);
    put(&space, a, "3", num(30));
    put(&space, a, "1", num(10));
    put(&space, a, "x", num(99));
    assert_eq!(
        names(&space.enumerable_own_keys(a).unwrap()),
        ["1", "3", "x"]
    );
    assert_eq!(
        space.enumerable_own_values(a).unwrap(),
        [num(10), num(30), num(99)]
    );
    // Primitives have no properties; null and undefined are TypeErrors.
    assert_eq!(space.enumerable_own_keys(num(5)), Ok(vec![]));
    assert_eq!(space.enumerable_own_values(Value::TRUE), Ok(vec![]));
    assert_eq!(
        space.enumerable_own_values(Value::NULL),
        Err(ObjError::TypeError(
            "Object.values requires that input parameter not be null or undefined"
        ))
    );
    assert!(matches!(
        space.enumerable_own_entries(Value::UNDEFINED),
        Err(ObjError::TypeError(m)) if m.starts_with("Object.entries")
    ));
    assert!(matches!(
        space.enumerable_own_keys(Value::UNDEFINED),
        Err(ObjError::TypeError(m)) if m.starts_with("Object.keys")
    ));
}

#[test]
fn getters_that_reshape_the_object_affect_only_later_properties() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    // `first` deletes `second`, hides `third` and adds `fresh`.
    let target = object(&space, &scope, None);
    let first = function(
        &space,
        &scope,
        callback(|space, call| {
            space.delete(call.this, &key("second"))?;
            space.define_own_property(
                call.this,
                &key("third"),
                &Descriptor::data(None, None, Some(false), None),
            )?;
            put(space, call.this, "fresh", num(0));
            Ok(num(1))
        }),
    );
    space
        .define_own_property(target, &key("first"), &accessor(Some(first), None))
        .unwrap();
    put(&space, target, "second", num(2));
    put(&space, target, "third", num(3));
    put(&space, target, "fourth", num(4));

    let entries = space.enumerable_own_entries(target).unwrap();
    assert_eq!(
        entries
            .iter()
            .map(|(k, v)| (names(std::slice::from_ref(k))[0].clone(), *v))
            .collect::<Vec<_>>(),
        [
            ("first".to_string(), num(1)),
            ("fourth".to_string(), num(4))
        ]
    );
    // The snapshot of keys did not include `fresh`, so keys taken before the
    // getter ran are what `enumerable_own_keys` reports.
    assert!(space.has_own_property(target, &key("fresh")).unwrap());
}

#[test]
fn values_gathered_so_far_survive_a_collection_in_a_later_getter() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    let make = function(&space, &scope, callback(|space, _| space.new_object(None)));
    let seen: Rc<RefCell<Vec<bool>>> = Rc::default();
    let first_value: Rc<StdCell<Option<Value>>> = Rc::default();
    let probe = function(
        &space,
        &scope,
        callback({
            let (seen, first_value) = (Rc::clone(&seen), Rc::clone(&first_value));
            move |space, call| {
                space.vm().collect()?;
                seen.borrow_mut()
                    .push(space.vm().is_live(first_value.get().unwrap())?);
                Ok(call.this)
            }
        }),
    );
    // `a` records its result, `b` makes another object, `c` collects and checks `a`'s.
    let wrapped = function(
        &space,
        &scope,
        callback({
            let first_value = Rc::clone(&first_value);
            move |space, _| {
                let created = space.new_object(None)?;
                first_value.set(Some(created));
                Ok(created)
            }
        }),
    );
    space
        .define_own_property(target, &key("a"), &accessor(Some(wrapped), None))
        .unwrap();
    space
        .define_own_property(target, &key("b"), &accessor(Some(make), None))
        .unwrap();
    space
        .define_own_property(target, &key("c"), &accessor(Some(probe), None))
        .unwrap();
    let values = space.enumerable_own_values(target).unwrap();
    assert_eq!(values.len(), 3);
    assert_eq!(
        *seen.borrow(),
        [true],
        "the first value was still rooted when c ran"
    );
    // Once the call is over nothing roots the values, as documented.
    collect(&space);
    assert!(!alive(&space, values[0]));
}

#[test]
fn a_throwing_getter_aborts_collection_and_stays_pending() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    put(&space, target, "a", num(1));
    let boom = function(
        &space,
        &scope,
        callback(|space, _| {
            let error = space.new_object(None)?;
            Err(space.throw(error))
        }),
    );
    space
        .define_own_property(target, &key("b"), &accessor(Some(boom), None))
        .unwrap();
    put(&space, target, "c", num(3));
    for result in [
        space.enumerable_own_values(target).map(|_| ()),
        space.enumerable_own_entries(target).map(|_| ()),
    ] {
        let Err(ObjError::Thrown(token)) = result else {
            panic!("the getter must throw");
        };
        drop(space.vm().catch(token).unwrap());
    }
    // Keys never run getters.
    assert_eq!(
        names(&space.enumerable_own_keys(target).unwrap()),
        ["a", "b", "c"]
    );
}

#[test]
fn assign_copies_enumerable_own_properties_in_order() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let symbol = PropertyKey::symbol(space.new_symbol());
    let source = object(&space, &scope, None);
    for name in ["b", "2", "a", "1"] {
        put(&space, source, name, num(1));
    }
    space
        .define_own_property(source, &symbol, &data(num(7)))
        .unwrap();
    space
        .define_own_property(source, &key("hidden"), &non_enumerable(num(0)))
        .unwrap();
    let inherited = object(&space, &scope, None);
    put(&space, inherited, "inherited", num(1));
    let child = object(&space, &scope, Some(inherited));
    put(&space, child, "own", num(2));

    let target = object(&space, &scope, None);
    assert_eq!(
        space.assign(
            target,
            &[
                Value::UNDEFINED,
                source,
                Value::NULL,
                num(5),
                child,
                Value::TRUE
            ]
        ),
        Ok(target)
    );
    assert_eq!(
        names(&space.own_keys(target).unwrap()),
        ["1", "2", "b", "a", "own", "@0"],
        "order, symbols last, no hidden or inherited keys"
    );
    assert_eq!(space.get(target, &symbol, target), Ok(num(7)));
    // No sources is fine; later sources win; the target keeps its own extras.
    put(&space, target, "keep", num(1));
    let late = object(&space, &scope, None);
    put(&space, late, "a", num(100));
    space.assign(target, &[late]).unwrap();
    assert_eq!(get(&space, target, "a"), num(100));
    assert_eq!(space.assign(target, &[]), Ok(target));
    assert_eq!(get(&space, target, "keep"), num(1));
}

#[test]
fn assign_reads_getters_and_calls_setters_with_the_target() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let source = object(&space, &scope, None);
    let reader = function(
        &space,
        &scope,
        callback({
            let log = Rc::clone(&log);
            move |space, call| {
                log.borrow_mut().push("get a".into());
                // Deletes `b` and hides `d` before they are reached.
                space.delete(call.this, &key("b"))?;
                space.define_own_property(
                    call.this,
                    &key("d"),
                    &Descriptor::data(None, None, Some(false), None),
                )?;
                Ok(num(1))
            }
        }),
    );
    space
        .define_own_property(source, &key("a"), &accessor(Some(reader), None))
        .unwrap();
    for name in ["b", "c", "d", "e"] {
        put(&space, source, name, num(0));
    }
    let target_proto = object(&space, &scope, None);
    let setter = function(
        &space,
        &scope,
        callback({
            let log = Rc::clone(&log);
            move |space, call| {
                log.borrow_mut()
                    .push(format!("set c={}", show_int(call.args[0])));
                assert!(
                    space.has_own_property(call.this, &key("a"))?,
                    "a was written first"
                );
                Ok(Value::UNDEFINED)
            }
        }),
    );
    space
        .define_own_property(target_proto, &key("c"), &accessor(None, Some(setter)))
        .unwrap();
    let target = object(&space, &scope, Some(target_proto));

    space.assign(target, &[source]).unwrap();
    assert_eq!(*log.borrow(), ["get a", "set c=0"]);
    assert_eq!(names(&space.own_keys(target).unwrap()), ["a", "e"]);
}

fn show_int(value: Value) -> i32 {
    value.bits().unwrap().as_i32().unwrap()
}

#[test]
fn copy_data_properties_copies_enumerable_own_keys_in_order() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let source = object(&space, &scope, None);
    for name in ["b", "2", "a", "1"] {
        put(&space, source, name, num(1));
    }
    let symbol = PropertyKey::symbol(space.new_symbol());
    space
        .define_own_property(source, &symbol, &data(num(7)))
        .unwrap();
    space
        .define_own_property(source, &key("hidden"), &non_enumerable(num(0)))
        .unwrap();
    let inherited = object(&space, &scope, None);
    put(&space, inherited, "inherited", num(1));
    let child = object(&space, &scope, Some(inherited));
    put(&space, child, "own", num(2));

    let proto = object(&space, &scope, None);
    let target = object(&space, &scope, Some(proto));
    space.copy_data_properties(target, source).unwrap();
    space.copy_data_properties(target, child).unwrap();
    assert_eq!(
        names(&space.own_keys(target).unwrap()),
        ["1", "2", "b", "a", "own", "@0"],
        "order, symbols last, no hidden or inherited keys"
    );
    assert_eq!(space.get(target, &symbol, target), Ok(num(7)));

    // An own `__proto__` in the source is data, not a prototype change.
    let proto_source = object(&space, &scope, None);
    space
        .define_own_property(proto_source, &PropertyKey::from("__proto__"), &data(num(9)))
        .unwrap();
    space.copy_data_properties(target, proto_source).unwrap();
    assert_eq!(space.get_prototype_of(target).unwrap(), Some(proto));
    assert_eq!(get(&space, target, "__proto__"), num(9));
    assert!(space.has_own_property(target, &key("__proto__")).unwrap());
}

#[test]
fn copy_data_properties_reads_getters_in_order_and_handles_abrupt_completion() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let source = object(&space, &scope, None);
    let getter = |name: &'static str| {
        function(
            &space,
            &scope,
            callback({
                let log = Rc::clone(&log);
                move |space, call| {
                    log.borrow_mut().push(name.into());
                    if name == "b" {
                        space.delete(call.this, &key("c"))?;
                    }
                    Ok(num(if name == "a" { 1 } else { 2 }))
                }
            }),
        )
    };
    space
        .define_own_property(source, &key("b"), &accessor(Some(getter("b")), None))
        .unwrap();
    put(&space, source, "c", num(3));
    space
        .define_own_property(source, &key("a"), &accessor(Some(getter("a")), None))
        .unwrap();
    let target = object(&space, &scope, None);
    space.copy_data_properties(target, source).unwrap();
    assert_eq!(*log.borrow(), ["b", "a"]);
    assert_eq!(get(&space, target, "b"), num(2));
    assert_eq!(get(&space, target, "a"), num(1));
    assert!(!space.has_own_property(target, &key("c")).unwrap());

    let boom = function(
        &space,
        &scope,
        callback(|space, _| {
            let error = space.new_object(None)?;
            Err(space.throw(error))
        }),
    );
    let throwing = object(&space, &scope, None);
    put(&space, throwing, "first", num(1));
    space
        .define_own_property(throwing, &key("second"), &accessor(Some(boom), None))
        .unwrap();
    put(&space, throwing, "third", num(3));
    let sink = object(&space, &scope, None);
    let Err(ObjError::Thrown(token)) = space.copy_data_properties(sink, throwing) else {
        panic!("the getter must throw");
    };
    drop(space.vm().catch(token).unwrap());
    assert_eq!(names(&space.own_keys(sink).unwrap()), ["first"]);
}

#[test]
fn assign_refusals_are_type_errors_with_jsc_messages() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let source = object(&space, &scope, None);
    put(&space, source, "x", num(2));

    let read_only = object(&space, &scope, None);
    space
        .define_own_property(
            read_only,
            &key("x"),
            &Descriptor::data(Some(num(1)), Some(false), Some(true), Some(true)),
        )
        .unwrap();
    assert_eq!(space.assign(read_only, &[source]), type_error(READONLY));

    let getter = function(&space, &scope, callback(|_, _| Ok(num(1))));
    let getter_only = object(&space, &scope, None);
    space
        .define_own_property(getter_only, &key("x"), &accessor(Some(getter), None))
        .unwrap();
    assert_eq!(space.assign(getter_only, &[source]), type_error(READONLY));

    let frozen = object(&space, &scope, None);
    space.freeze(frozen).unwrap();
    assert_eq!(space.assign(frozen, &[source]), type_error(NOT_EXTENSIBLE));

    // JavaScriptCore's indexed path reports a plain readonly target.
    let noext = object(&space, &scope, None);
    space.prevent_extensions(noext).unwrap();
    let indexed = object(&space, &scope, None);
    put(&space, indexed, "0", num(1));
    assert_eq!(space.assign(noext, &[indexed]), type_error(READONLY));

    // Writing the value it already has is still refused when it is read-only.
    let same = object(&space, &scope, None);
    space.freeze(same).unwrap();
    assert_eq!(
        space.assign(same, &[same]),
        Ok(same),
        "no properties, nothing to refuse"
    );
    let frozen_with = object(&space, &scope, None);
    put(&space, frozen_with, "x", num(2));
    space.freeze(frozen_with).unwrap();
    assert_eq!(space.assign(frozen_with, &[source]), type_error(READONLY));
}

#[test]
fn assign_to_arrays_reports_jsc_s_array_messages() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let with = |name: &str, value: Value| {
        let source = object(&space, &scope, None);
        put(&space, source, name, value);
        source
    };
    let a = array(&space, &scope, 0);
    fill(&space, a, 1);
    space
        .define_own_property(
            a,
            &key("length"),
            &Descriptor::data(None, Some(false), None, None),
        )
        .unwrap();
    assert_eq!(space.assign(a, &[with("5", num(1))]), type_error(READONLY));
    assert_eq!(
        space.assign(a, &[with("length", num(0))]),
        type_error("Array length is not writable")
    );
    assert_eq!(
        space.assign(a, &[with("0", num(9))]),
        Ok(a),
        "existing elements are writable"
    );
    assert_eq!(get(&space, a, "0"), num(9));

    let closed = array(&space, &scope, 0);
    fill(&space, closed, 1);
    space.prevent_extensions(closed).unwrap();
    assert_eq!(
        space.assign(closed, &[with("3", num(1))]),
        type_error(READONLY),
        "an array index is refused as read-only"
    );
    assert_eq!(
        space.assign(closed, &[with("name", num(1))]),
        type_error(NOT_EXTENSIBLE),
        "a named property is refused as not extensible"
    );

    // Truncating past a non-configurable element deletes what it can and fails.
    let sealed = array(&space, &scope, 0);
    fill(&space, sealed, 3);
    space
        .define_own_property(sealed, &index(1), &Descriptor::generic(None, Some(false)))
        .unwrap();
    assert_eq!(
        space.assign(sealed, &[with("length", num(0))]),
        type_error("Unable to delete property.")
    );
    assert_eq!(space.array_length(sealed).unwrap(), Some(2));

    // An invalid length is a RangeError, not a TypeError.
    let plain = array(&space, &scope, 2);
    assert_eq!(
        space.assign(plain, &[with("length", num(-1))]),
        Err(ObjError::Array(ArrayError::InvalidLength))
    );
    // Holes are not copied; an index beyond the target's length extends it.
    let holes = array(&space, &scope, 4);
    put(&space, holes, "2", num(2));
    let into = array(&space, &scope, 0);
    space.assign(into, &[holes]).unwrap();
    assert_eq!(names(&space.own_keys(into).unwrap()), ["2", "length"]);
    assert_eq!(space.array_length(into).unwrap(), Some(3));
    // An index and a longer length together: the later key wins (index 5, then length 2).
    let long = object(&space, &scope, None);
    put(&space, long, "5", num(1));
    put(&space, long, "length", num(2));
    let target = array(&space, &scope, 0);
    space.assign(target, &[long]).unwrap();
    assert_eq!(space.array_length(target).unwrap(), Some(2));
    assert_eq!(names(&space.own_keys(target).unwrap()), ["length"]);
}

#[test]
fn assign_keeps_earlier_writes_when_a_later_one_fails() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let source = object(&space, &scope, None);
    for name in ["a", "b", "c"] {
        put(&space, source, name, num(1));
    }
    let target = object(&space, &scope, None);
    space
        .define_own_property(
            target,
            &key("b"),
            &Descriptor::data(Some(num(0)), Some(false), Some(true), Some(true)),
        )
        .unwrap();
    assert_eq!(space.assign(target, &[source]), type_error(READONLY));
    assert_eq!(get(&space, target, "a"), num(1));
    assert_eq!(get(&space, target, "b"), num(0));
    assert!(
        !space.has_own_property(target, &key("c")).unwrap(),
        "later keys are not attempted"
    );

    // A throwing getter and a throwing setter leave the exception pending.
    let boom = function(
        &space,
        &scope,
        callback(|space, _| {
            let error = space.new_object(None)?;
            Err(space.throw(error))
        }),
    );
    let throwing_source = object(&space, &scope, None);
    put(&space, throwing_source, "first", num(1));
    space
        .define_own_property(throwing_source, &key("second"), &accessor(Some(boom), None))
        .unwrap();
    put(&space, throwing_source, "third", num(3));
    let sink = object(&space, &scope, None);
    let Err(ObjError::Thrown(token)) = space.assign(sink, &[throwing_source]) else {
        panic!("the getter must throw");
    };
    assert!(space.vm().has_exception().unwrap());
    drop(space.vm().catch(token).unwrap());
    assert_eq!(names(&space.own_keys(sink).unwrap()), ["first"]);

    let throwing_target = object(&space, &scope, None);
    space
        .define_own_property(throwing_target, &key("b"), &accessor(None, Some(boom)))
        .unwrap();
    let Err(ObjError::Thrown(token)) = space.assign(throwing_target, &[source]) else {
        panic!("the setter must throw");
    };
    drop(space.vm().catch(token).unwrap());
    assert_eq!(names(&space.own_keys(throwing_target).unwrap()), ["b", "a"]);
}

#[test]
fn assign_rejects_bad_targets_and_dead_sources() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    let message = "Object.assign requires that input parameter not be null or undefined";
    assert_eq!(
        space.assign(Value::UNDEFINED, &[target]),
        type_error(message)
    );
    assert_eq!(space.assign(Value::NULL, &[]), type_error(message));
    assert_eq!(space.assign(num(5), &[target]), Err(ObjError::NotAnObject));
    let dead = space.new_object(None).unwrap();
    collect(&space);
    assert_eq!(
        space.assign(target, &[dead]),
        Err(ObjError::Vm(VmError::Stale))
    );
    assert_eq!(space.assign(dead, &[]), Err(ObjError::Vm(VmError::Stale)));
}

#[test]
fn assigned_values_stay_alive_through_collections_in_getters_and_setters() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let source = object(&space, &scope, None);
    // Every getter returns a fresh object after collecting, so earlier results
    // exist only in the target (or in assign's own roots) when the next one runs.
    let fresh = function(
        &space,
        &scope,
        callback(|space, _| {
            space.vm().collect()?;
            space.new_object(None)
        }),
    );
    for name in ["a", "b", "c"] {
        space
            .define_own_property(source, &key(name), &accessor(Some(fresh), None))
            .unwrap();
    }
    // Not rooted by the test: `assign` roots it, and afterwards only `strong` does.
    let target = space.new_object(None).unwrap();
    let setter = function(
        &space,
        &scope,
        callback(|space, call| {
            space.vm().collect()?;
            assert!(
                space.vm().is_live(call.args[0])?,
                "the value being set is rooted"
            );
            Ok(Value::UNDEFINED)
        }),
    );
    space
        .define_own_property(target, &key("b"), &accessor(None, Some(setter)))
        .unwrap();
    space.assign(target, &[source]).unwrap();
    let a = get(&space, target, "a");
    let c = get(&space, target, "c");
    assert!(alive(&space, a) && alive(&space, c));
    assert!(
        matches!(
            space.get_own_property(target, &key("b")).unwrap(),
            Some(Property::Accessor { .. })
        ),
        "b went to the setter and stayed an accessor"
    );
    // After the call only the target roots them.
    let strong = Strong::new(space.vm(), Some(target)).unwrap();
    let weak_a = Weak::new(space.vm(), a).unwrap();
    collect(&space);
    assert!(weak_a.get().unwrap().is_some());
    drop(strong);
    collect(&space);
    assert!(weak_a.get().unwrap().is_none());
}

#[test]
fn set_or_throw_reports_jsc_messages_for_strict_writes() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let frozen = plain(&space, &scope, &[("x", 1)]);
    space.freeze(frozen).unwrap();
    let write = |target, name: &str| space.set_or_throw(target, &key(name), num(2), target);
    assert_eq!(write(frozen, "x"), Err(ObjError::TypeError(READONLY)));
    assert_eq!(write(frozen, "y"), Err(ObjError::TypeError(NOT_EXTENSIBLE)));
    let open = object(&space, &scope, None);
    assert_eq!(write(open, "y"), Ok(()));
    assert_eq!(get(&space, open, "y"), num(2));
    let a = array(&space, &scope, 0);
    fill(&space, a, 2);
    space.freeze(a).unwrap();
    assert_eq!(
        write(a, "length"),
        Err(ObjError::TypeError("Array length is not writable"))
    );
    assert_eq!(write(a, "0"), Err(ObjError::TypeError(READONLY)));
    // An invalid length is a range error whatever the strictness.
    let b = array(&space, &scope, 1);
    assert_eq!(
        space.set_or_throw(b, &key("length"), num(-1), b),
        Err(ObjError::Array(ArrayError::InvalidLength))
    );
}

/// A strict assignment that cannot add an index reports the read-only message of the indexed
/// assignment path of JavaScriptCore, and one that cannot add a name the not-extensible one.
#[test]
fn assign_or_throw_reports_read_only_for_an_index_it_cannot_add() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let closed = plain(&space, &scope, &[("x", 1)]);
    space.prevent_extensions(closed).unwrap();
    let write = |target, name: &str| space.assign_or_throw(target, &key(name), num(2), target);
    assert_eq!(write(closed, "3"), Err(ObjError::TypeError(READONLY)));
    assert_eq!(write(closed, "y"), Err(ObjError::TypeError(NOT_EXTENSIBLE)));
    assert_eq!(write(closed, "x"), Ok(()));
    assert_eq!(
        space.set_or_throw(closed, &key("3"), num(2), closed),
        Err(ObjError::TypeError(NOT_EXTENSIBLE))
    );
}

fn plain(space: &ObjectSpace, scope: &Scope<'_, Object>, pairs: &[(&str, i32)]) -> Value {
    let value = object(space, scope, None);
    for (name, n) in pairs {
        put(space, value, name, num(*n));
    }
    value
}
