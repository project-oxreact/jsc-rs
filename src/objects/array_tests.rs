// SPDX-License-Identifier: BSD-3-Clause
//! Tests for array exotic objects. Live comparison with the native shell is in
//! `array_differential.rs`.

use super::tests::{
    accessor, alive, callback, collect, data, function, get, key, names, num, object, put,
};
use super::*;
use crate::handles::{Scope, Strong, Weak};

fn array(space: &ObjectSpace, scope: &Scope<'_, Object>, length: u32) -> Value {
    let value = space.new_array(None, length).unwrap();
    scope.root(value).unwrap().value()
}

fn len(space: &ObjectSpace, array: Value) -> u32 {
    space.array_length(array).unwrap().unwrap()
}

fn index(n: u32) -> PropertyKey {
    PropertyKey::from(n.to_string())
}

fn fixed(value: Value, writable: bool, enumerable: bool, configurable: bool) -> Descriptor<Value> {
    Descriptor::data(
        Some(value),
        Some(writable),
        Some(enumerable),
        Some(configurable),
    )
}

fn define_length(
    space: &ObjectSpace,
    target: Value,
    descriptor: &Descriptor<Value>,
) -> Result<(), ObjError> {
    space.define_own_property(target, &key("length"), descriptor)
}

fn value_only(value: Value) -> Descriptor<Value> {
    Descriptor::data(Some(value), None, None, None)
}

fn length_writable(space: &ObjectSpace, target: Value) -> bool {
    length_property(space, target).writable() == Some(true)
}

fn length_property(space: &ObjectSpace, target: Value) -> Property<Value> {
    space
        .get_own_property(target, &key("length"))
        .unwrap()
        .unwrap()
}

#[test]
fn elements_extend_the_length_and_holes_stay_holes() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    assert_eq!(
        space.array_length(object(&space, &scope, None)).unwrap(),
        None
    );
    assert_eq!(len(&space, a), 0);

    put(&space, a, "0", num(10));
    put(&space, a, "3", Value::UNDEFINED);
    assert_eq!(len(&space, a), 4);
    // A present `undefined` is an own property; the holes at 1 and 2 are not.
    assert!(space.has_own_property(a, &index(3)).unwrap());
    assert!(!space.has_own_property(a, &index(1)).unwrap());
    assert_eq!(get(&space, a, "1"), Value::UNDEFINED);
    assert_eq!(names(&space.own_keys(a).unwrap()), ["0", "3", "length"]);

    // [[Set]] on an index creates it and extends the length.
    assert!(space.set(a, &index(6), num(1), a).unwrap());
    assert_eq!(len(&space, a), 7);
    assert!(space.set(a, &index(0), num(11), a).unwrap());
    assert_eq!(get(&space, a, "0"), num(11));
    assert_eq!(len(&space, a), 7);

    // The length property reads as a data property.
    assert_eq!(
        length_property(&space, a),
        Property::data(num(7), true, false, false)
    );
    assert_eq!(get(&space, a, "length"), num(7));
}

#[test]
fn the_largest_index_and_non_indices_are_handled_exactly() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    put(&space, a, "4294967294", num(1));
    assert_eq!(len(&space, a), u32::MAX);
    assert_eq!(get(&space, a, "length"), Value::number(f64::from(u32::MAX)));
    // 2^32 - 1 is not an index: it is an ordinary string key and leaves the length alone.
    put(&space, a, "4294967295", num(2));
    put(&space, a, "01", num(3));
    put(&space, a, "-0", num(4));
    put(&space, a, "1.5", num(5));
    assert_eq!(len(&space, a), u32::MAX);
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["4294967294", "length", "4294967295", "01", "-0", "1.5"]
    );
    // Sparse storage keeps this cheap even at the maximum length.
    assert!(space.set(a, &key("length"), num(0), a).unwrap());
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["length", "4294967295", "01", "-0", "1.5"]
    );
}

#[test]
fn shrinking_length_deletes_from_the_top_and_growing_adds_holes() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    for n in 0..6 {
        put(&space, a, &n.to_string(), num(n));
    }
    put(&space, a, "extra", num(99));
    assert!(space.set(a, &key("length"), num(3), a).unwrap());
    assert_eq!(len(&space, a), 3);
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["0", "1", "2", "length", "extra"]
    );
    assert_eq!(
        get(&space, a, "extra"),
        num(99),
        "named properties are untouched"
    );

    assert!(space.set(a, &key("length"), num(5), a).unwrap());
    assert_eq!(len(&space, a), 5);
    assert!(
        !space.has_own_property(a, &index(4)).unwrap(),
        "growth makes holes, not undefined"
    );
    assert!(
        space.set(a, &key("length"), num(5), a).unwrap(),
        "same length is a no-op"
    );
    assert!(
        space.set(a, &key("length"), Value::NULL, a).unwrap(),
        "null converts to 0"
    );
    assert_eq!(len(&space, a), 0);
    assert!(
        space.set(a, &key("length"), Value::TRUE, a).unwrap(),
        "true converts to 1"
    );
    assert_eq!(len(&space, a), 1);
}

#[test]
fn invalid_lengths_are_range_errors() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 2);
    let range_error = || ObjError::Array(ArrayError::InvalidLength);
    for bad in [
        num(-1),
        Value::number(1.5),
        Value::number(f64::NAN),
        Value::number(4_294_967_296.0),
        Value::number(f64::INFINITY),
        Value::UNDEFINED,
    ] {
        assert_eq!(
            define_length(&space, a, &value_only(bad)),
            Err(range_error())
        );
        assert_eq!(space.set(a, &key("length"), bad, a), Err(range_error()));
    }
    assert_eq!(len(&space, a), 2);
    assert!(!range_error().is_rejection());
    // The maximum length is fine, and -0 is 0.
    define_length(&space, a, &value_only(Value::number(f64::from(u32::MAX)))).unwrap();
    assert_eq!(len(&space, a), u32::MAX);
    define_length(&space, a, &value_only(Value::number(-0.0))).unwrap();
    assert_eq!(len(&space, a), 0);
    // An object would need user-visible ToNumber, which this model refuses.
    let o = object(&space, &scope, None);
    assert_eq!(
        define_length(&space, a, &value_only(o)),
        Err(ObjError::ObjectToNumber)
    );
}

#[test]
fn partial_truncation_stops_above_a_non_configurable_element() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    for n in 0..5 {
        put(&space, a, &n.to_string(), num(n));
    }
    space
        .define_own_property(a, &index(2), &fixed(num(2), true, true, false))
        .unwrap();

    // Truncating to 0 deletes 4 and 3, then stops at the sealed index 2.
    assert!(!space.set(a, &key("length"), num(0), a).unwrap());
    assert_eq!(len(&space, a), 3);
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["0", "1", "2", "length"]
    );
    assert_eq!(
        define_length(&space, a, &value_only(num(0))),
        Err(ObjError::Array(ArrayError::ElementNotConfigurable))
    );
    assert!(length_writable(&space, a));

    // Asking for writable:false in the same call still takes effect.
    assert_eq!(
        define_length(
            &space,
            a,
            &Descriptor::data(Some(num(0)), Some(false), None, None)
        ),
        Err(ObjError::Array(ArrayError::ElementNotConfigurable))
    );
    assert_eq!(len(&space, a), 3);
    assert!(!length_writable(&space, a));
    // Truncation that stays above the sealed element succeeds on its own terms.
    let b = array(&space, &scope, 0);
    for n in 0..5 {
        put(&space, b, &n.to_string(), num(n));
    }
    space
        .define_own_property(b, &index(1), &fixed(num(1), true, true, false))
        .unwrap();
    assert!(space.set(b, &key("length"), num(2), b).unwrap());
    assert_eq!(len(&space, b), 2);
}

#[test]
fn a_non_writable_length_blocks_growth_but_not_existing_elements() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    put(&space, a, "0", num(1));
    define_length(&space, a, &Descriptor::data(None, Some(false), None, None)).unwrap();
    assert!(!length_writable(&space, a));

    assert!(!space.set(a, &index(1), num(2), a).unwrap());
    assert!(!space.create_data_property(a, &index(5), num(2)).unwrap());
    assert_eq!(
        space.define_own_property(a, &index(5), &data(num(2))),
        Err(ObjError::Array(ArrayError::LengthNotWritable))
    );
    assert!(
        space.set(a, &index(0), num(9), a).unwrap(),
        "existing elements stay writable"
    );
    assert_eq!(get(&space, a, "0"), num(9));
    assert!(!space.set(a, &key("length"), num(0), a).unwrap());
    assert_eq!(len(&space, a), 1);

    // Same value is accepted; a different one, or writable:true, is not.
    define_length(&space, a, &value_only(num(1))).unwrap();
    assert_eq!(
        define_length(&space, a, &value_only(num(2))),
        Err(ObjError::Array(ArrayError::LengthNotWritable))
    );
    assert_eq!(
        define_length(&space, a, &Descriptor::data(None, Some(true), None, None)),
        Err(ObjError::Array(ArrayError::LengthNotWritable))
    );
    // The length check comes before the ordinary rules, so a non-extensible
    // array with a non-writable length reports the length.
    space.prevent_extensions(a).unwrap();
    assert_eq!(
        space.define_own_property(a, &index(7), &data(num(2))),
        Err(ObjError::Array(ArrayError::LengthNotWritable))
    );
    assert_eq!(
        space.define_own_property(a, &key("name"), &data(num(2))),
        Err(ObjError::Define(DefineError::NotExtensible))
    );
    // Deleting is still allowed, and does not change the length.
    assert!(space.delete(a, &index(0)).unwrap());
    assert_eq!(len(&space, a), 1);
    assert!(!length_writable(&space, a));
}

#[test]
fn the_length_descriptor_rejects_incompatible_changes() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 3);
    let getter = function(&space, &scope, callback(|_, _| Ok(num(0))));
    assert_eq!(
        define_length(&space, a, &Descriptor::data(None, None, None, Some(true))),
        Err(ObjError::Array(ArrayError::LengthNotConfigurable))
    );
    assert_eq!(
        define_length(
            &space,
            a,
            &Descriptor::data(Some(num(3)), None, Some(true), None)
        ),
        Err(ObjError::Array(ArrayError::LengthNotEnumerable))
    );
    assert_eq!(
        define_length(&space, a, &accessor(Some(getter), None)),
        Err(ObjError::Array(ArrayError::LengthNotConfigurable))
    );
    assert_eq!(
        define_length(
            &space,
            a,
            &Descriptor::accessor(Some(getter), None, Some(false), Some(false))
        ),
        Err(ObjError::Define(DefineError::ChangeAccessMechanism))
    );
    // Restating the current attributes is fine.
    define_length(&space, a, &fixed(num(3), true, false, false)).unwrap();
    assert!(!space.delete(a, &key("length")).unwrap());
    assert_eq!(len(&space, a), 3);
    // A RangeError wins over the other checks.
    assert_eq!(
        define_length(
            &space,
            a,
            &Descriptor::data(Some(num(-1)), None, None, Some(true))
        ),
        Err(ObjError::Array(ArrayError::InvalidLength))
    );
    for rejection in [
        ObjError::Array(ArrayError::LengthNotWritable),
        ObjError::Define(DefineError::NotExtensible),
    ] {
        assert!(rejection.is_rejection());
    }
}

#[test]
fn element_definitions_follow_ordinary_descriptor_rules() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    space
        .define_own_property(a, &index(0), &fixed(num(1), false, false, false))
        .unwrap();
    assert_eq!(
        space.get_own_property(a, &index(0)).unwrap(),
        Some(Property::data(num(1), false, false, false))
    );
    // A frozen element accepts its own value and refuses anything else.
    space
        .define_own_property(
            a,
            &index(0),
            &Descriptor::data(Some(num(1)), None, None, None),
        )
        .unwrap();
    assert_eq!(
        space.define_own_property(a, &index(0), &data(num(2))),
        Err(ObjError::Define(DefineError::ChangeConfigurable))
    );
    assert_eq!(
        space.define_own_property(
            a,
            &index(0),
            &Descriptor::data(Some(num(2)), None, None, None)
        ),
        Err(ObjError::Define(DefineError::ChangeReadonlyValue))
    );
    assert!(!space.set(a, &index(0), num(3), a).unwrap());
    assert!(!space.delete(a, &index(0)).unwrap());
    assert_eq!(get(&space, a, "0"), num(1));
    assert_eq!(len(&space, a), 1);

    // A sparse array: generic attributes default to false on creation.
    space
        .define_own_property(
            a,
            &index(9),
            &Descriptor::data(Some(num(5)), None, None, None),
        )
        .unwrap();
    assert_eq!(
        space.get_own_property(a, &index(9)).unwrap(),
        Some(Property::data(num(5), false, false, false))
    );
    assert_eq!(len(&space, a), 10);
    // Non-enumerable elements are listed by ownKeys but not by keys.
    assert_eq!(names(&space.own_keys(a).unwrap()), ["0", "9", "length"]);
    assert!(space.keys(a).unwrap().is_empty());
}

#[test]
fn accessor_elements_get_set_and_resist_redefinition() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    let stored = Rc::new(StdCell::new(0));
    let getter = function(
        &space,
        &scope,
        callback({
            let stored = Rc::clone(&stored);
            move |_, call| {
                assert_eq!(
                    call.this,
                    call.captures.first().copied().unwrap_or(call.this)
                );
                Ok(num(stored.get()))
            }
        }),
    );
    let setter = function(
        &space,
        &scope,
        callback({
            let stored = Rc::clone(&stored);
            move |_, call| {
                stored.set(call.args[0].bits().unwrap().as_i32().unwrap());
                Ok(Value::UNDEFINED)
            }
        }),
    );
    let other = function(&space, &scope, callback(|_, _| Ok(num(-1))));
    space
        .define_own_property(
            a,
            &index(2),
            &Descriptor::accessor(Some(getter), Some(setter), Some(true), Some(false)),
        )
        .unwrap();
    assert_eq!(len(&space, a), 3);
    assert_eq!(get(&space, a, "2"), num(0));
    assert!(space.set(a, &index(2), num(7), a).unwrap());
    assert_eq!(get(&space, a, "2"), num(7));
    assert_eq!(len(&space, a), 3, "a setter never creates a data element");
    assert!(!space.delete(a, &index(2)).unwrap());
    assert_eq!(
        space.define_own_property(a, &index(2), &accessor(Some(other), Some(setter))),
        Err(ObjError::Define(DefineError::ChangeConfigurable))
    );
    assert_eq!(
        space.define_own_property(
            a,
            &index(2),
            &Descriptor::accessor(Some(other), None, None, None)
        ),
        Err(ObjError::Define(DefineError::ChangeGetter))
    );
    assert_eq!(
        space.define_own_property(
            a,
            &index(2),
            &Descriptor::data(Some(num(1)), None, None, None)
        ),
        Err(ObjError::Define(DefineError::ChangeAccessMechanism))
    );
    space
        .define_own_property(
            a,
            &index(2),
            &Descriptor::accessor(Some(getter), Some(setter), None, None),
        )
        .unwrap();
    assert_eq!(names(&space.keys(a).unwrap()), ["2"]);
}

#[test]
fn holes_read_through_to_the_prototype() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let proto = object(&space, &scope, None);
    let a = space.new_array(Some(proto), 4).unwrap();
    scope.root(a).unwrap();
    put(&space, proto, "1", num(100));
    space
        .define_own_property(proto, &index(2), &fixed(num(200), false, true, true))
        .unwrap();
    assert_eq!(get(&space, a, "1"), num(100));
    assert!(space.has_property(a, &index(1)).unwrap());
    assert!(!space.has_own_property(a, &index(1)).unwrap());
    // An inherited element shadows on write; an inherited read-only one blocks it.
    assert!(space.set(a, &index(1), num(1), a).unwrap());
    assert_eq!(get(&space, proto, "1"), num(100));
    assert!(!space.set(a, &index(2), num(1), a).unwrap());
    assert!(!space.has_own_property(a, &index(2)).unwrap());
    assert_eq!(len(&space, a), 4);
    // A hole in the prototype's own array is a hole all the way down.
    let proto_array = array(&space, &scope, 5);
    let b = space.new_array(Some(proto_array), 0).unwrap();
    scope.root(b).unwrap();
    assert_eq!(get(&space, b, "3"), Value::UNDEFINED);
    assert_eq!(get(&space, b, "length"), num(0));
    assert_eq!(get(&space, proto_array, "length"), num(5));
}

#[test]
fn key_order_puts_indices_then_length_then_names_then_symbols() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let symbol = PropertyKey::symbol(space.new_symbol());
    let proto = object(&space, &scope, None);
    let a = space.new_array(Some(proto), 0).unwrap();
    scope.root(a).unwrap();
    put(&space, a, "foo", num(0));
    space
        .define_own_property(a, &symbol, &data(num(0)))
        .unwrap();
    put(&space, a, "10", num(0));
    put(&space, a, "bar", num(0));
    put(&space, a, "2", num(0));
    put(&space, proto, "inherited", num(0));
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["2", "10", "length", "foo", "bar", "@0"]
    );
    assert_eq!(names(&space.keys(a).unwrap()), ["2", "10", "foo", "bar"]);
    assert_eq!(
        names(&space.for_in_keys(a).unwrap()),
        ["2", "10", "foo", "bar", "inherited"]
    );
    assert!(space.delete(a, &key("foo")).unwrap());
    assert_eq!(
        names(&space.own_keys(a).unwrap()),
        ["2", "10", "length", "bar", "@0"]
    );
}

#[test]
fn prevent_extensions_stops_new_elements_but_not_length_changes() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    for n in 0..3 {
        put(&space, a, &n.to_string(), num(n));
    }
    assert!(space.prevent_extensions(a).unwrap());
    assert!(!space.set(a, &index(3), num(3), a).unwrap());
    assert_eq!(
        space.define_own_property(a, &index(5), &data(num(1))),
        Err(ObjError::Define(DefineError::NotExtensible))
    );
    assert!(!space.set(a, &key("name"), num(3), a).unwrap());
    assert!(space.set(a, &index(0), num(7), a).unwrap());
    // `length` already exists, so it can still change in either direction.
    define_length(&space, a, &value_only(num(10))).unwrap();
    assert_eq!(len(&space, a), 10);
    assert!(space.set(a, &key("length"), num(1), a).unwrap());
    assert_eq!(names(&space.own_keys(a).unwrap()), ["0", "length"]);
}

#[test]
fn callbacks_may_reshape_the_array_while_it_is_being_accessed() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = array(&space, &scope, 0);
    for n in 0..4 {
        put(&space, a, &n.to_string(), num(n));
    }
    // The getter on index 3 shrinks the array under itself and collects.
    let getter = function(
        &space,
        &scope,
        callback(|space, call| {
            space.set(call.this, &key("length"), num(1), call.this)?;
            space.vm().collect()?;
            let remaining = space.array_length(call.this)?.unwrap();
            space.create_data_property(call.this, &index(8), num(8))?;
            Ok(num(i32::try_from(remaining).unwrap() * 100
                + i32::try_from(space.array_length(call.this)?.unwrap())
                    .unwrap()))
        }),
    );
    space
        .define_own_property(a, &index(3), &accessor(Some(getter), None))
        .unwrap();
    assert!(space.set(a, &key("length"), num(4), a).unwrap());
    assert_eq!(len(&space, a), 4);
    // A configurable accessor at 3 is deleted by the shrink inside the getter.
    assert_eq!(get(&space, a, "3"), num(109));
    assert_eq!(len(&space, a), 9);
    assert_eq!(names(&space.own_keys(a).unwrap()), ["0", "8", "length"]);

    // A setter that rewrites length while a set is in flight.
    let b = array(&space, &scope, 0);
    let setter = function(
        &space,
        &scope,
        callback(|space, call| {
            define_length(
                space,
                call.this,
                &Descriptor::data(Some(num(0)), Some(false), None, None),
            )?;
            Ok(Value::UNDEFINED)
        }),
    );
    space
        .define_own_property(b, &index(0), &accessor(None, Some(setter)))
        .unwrap();
    assert!(space.set(b, &index(0), num(1), b).unwrap());
    assert_eq!(len(&space, b), 0);
    assert!(!length_writable(&space, b));
}

#[test]
fn array_elements_keep_values_and_accessors_alive() {
    let space = ObjectSpace::new();
    let (target, first, last, getter, captured);
    {
        let scope = space.vm().scope().unwrap();
        target = array(&space, &scope, 0);
        first = object(&space, &scope, None);
        last = object(&space, &scope, None);
        captured = object(&space, &scope, None);
        getter = space
            .new_function(callback(|_, call| Ok(call.captures[0])), vec![captured])
            .unwrap();
        scope.root(getter).unwrap();
        put(&space, target, "0", first);
        put(&space, target, "100000", last);
        space
            .define_own_property(target, &index(5), &accessor(Some(getter), None))
            .unwrap();
        space
            .define_own_property(target, &key("named"), &data(num(1)))
            .unwrap();
    }
    let strong = Strong::new(space.vm(), Some(target)).unwrap();
    let weak_last = Weak::new(space.vm(), last).unwrap();
    assert_eq!(collect(&space).freed_cells, 0);
    for reachable in [first, last, getter, captured] {
        assert!(alive(&space, reachable));
    }
    assert_eq!(get(&space, target, "5"), captured);

    // Deleting an element releases only its value.
    assert!(space.delete(target, &index(0)).unwrap());
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(!alive(&space, first) && alive(&space, last));

    // Overwriting releases the old value.
    let replacement = space.new_object(None).unwrap();
    assert!(
        space
            .set(target, &index(100_000), replacement, target)
            .unwrap()
    );
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(weak_last.get().unwrap().is_none());
    assert!(alive(&space, replacement));

    // Truncating the length releases the accessor, its capture and the replacement.
    assert!(space.set(target, &key("length"), num(2), target).unwrap());
    assert_eq!(collect(&space).freed_cells, 3);
    for gone in [getter, captured, replacement] {
        assert!(!alive(&space, gone));
    }
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 1);
    assert_eq!(space.vm().stats().unwrap().heap_cells, 0);
}

#[test]
fn partial_truncation_keeps_the_elements_that_survive_alive() {
    let space = ObjectSpace::new();
    let (target, low, sealed, high);
    {
        let scope = space.vm().scope().unwrap();
        target = array(&space, &scope, 0);
        low = object(&space, &scope, None);
        sealed = object(&space, &scope, None);
        high = object(&space, &scope, None);
        put(&space, target, "0", low);
        space
            .define_own_property(target, &index(1), &fixed(sealed, true, true, false))
            .unwrap();
        put(&space, target, "2", high);
    }
    let _strong = Strong::new(space.vm(), Some(target)).unwrap();
    assert!(!space.set(target, &key("length"), num(0), target).unwrap());
    assert_eq!(len(&space, target), 2);
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(alive(&space, low) && alive(&space, sealed) && !alive(&space, high));
}

#[test]
fn arrays_that_reference_each_other_are_collected_as_a_cycle() {
    let space = ObjectSpace::new();
    let (a, b);
    {
        let scope = space.vm().scope().unwrap();
        a = array(&space, &scope, 0);
        b = array(&space, &scope, 0);
        put(&space, a, "0", b);
        put(&space, b, "0", a);
        put(&space, b, "1", b);
    }
    let weak = Weak::new(space.vm(), a).unwrap();
    assert_eq!(collect(&space).freed_cells, 2);
    assert!(weak.get().unwrap().is_none());
    assert_eq!(space.array_length(a), Err(ObjError::Vm(VmError::Stale)));
}

#[test]
fn a_huge_sparse_array_is_cheap_to_enumerate_and_truncate() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = space.new_array(None, u32::MAX).unwrap();
    scope.root(a).unwrap();
    assert_eq!(len(&space, a), u32::MAX);
    assert_eq!(names(&space.own_keys(a).unwrap()), ["length"]);
    put(&space, a, "4000000000", num(1));
    put(&space, a, "7", num(2));
    assert_eq!(names(&space.keys(a).unwrap()), ["7", "4000000000"]);
    assert!(space.set(a, &key("length"), num(8), a).unwrap());
    assert_eq!(names(&space.own_keys(a).unwrap()), ["7", "length"]);
    assert_eq!(
        space.new_array(None, 0).and_then(|v| space.array_length(v)),
        Ok(Some(0))
    );
}

#[test]
fn dense_concat_copy_normalizes_data_descriptors_and_preserves_holes() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let source = array(&space, &scope, 3);
    space
        .define_own_property(source, &index(0), &fixed(num(7), false, false, false))
        .unwrap();
    space
        .define_own_property(source, &index(2), &fixed(num(9), true, true, true))
        .unwrap();
    let target = scope
        .root(space.new_array_dense(None, 3).unwrap())
        .unwrap()
        .value();

    assert!(space.array_append_data_to(source, target, 0).unwrap());
    for (at, value) in [(0, 7), (2, 9)] {
        let property = space.get_own_property(target, &index(at)).unwrap().unwrap();
        assert_eq!(property.value(), Some(&num(value)));
        assert_eq!(
            (
                property.writable(),
                property.enumerable(),
                property.configurable()
            ),
            (Some(true), true, true)
        );
    }
    assert!(!space.has_own_property(target, &index(1)).unwrap());

    let with_accessor = array(&space, &scope, 1);
    let getter = function(&space, &scope, callback(|_, _| Ok(num(1))));
    space
        .define_own_property(with_accessor, &index(0), &accessor(Some(getter), None))
        .unwrap();
    let untouched = scope
        .root(space.new_array_dense(None, 1).unwrap())
        .unwrap()
        .value();
    assert!(
        !space
            .array_append_data_to(with_accessor, untouched, 0)
            .unwrap()
    );
    assert!(!space.has_own_property(untouched, &index(0)).unwrap());
}
