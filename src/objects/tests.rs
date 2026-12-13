// SPDX-License-Identifier: BSD-3-Clause
//! Unit tests for the ordinary object model: chains, inherited reads and
//! writes, deletion, enumeration, extensibility, callback re-entry and garbage
//! collection reachability. Live comparison with the native shell is in
//! `differential.rs`.

use super::*;
use crate::handles::{Scope, Strong, Weak};
use crate::property::Property;
use std::cell::RefCell;

/// What a callback saw: `this` and its arguments.
type Seen = (Value, Vec<Value>);

pub(super) fn key(name: &str) -> PropertyKey {
    PropertyKey::from(name)
}

pub(super) fn num(n: i32) -> Value {
    Value::int32(n)
}

pub(super) fn data(value: Value) -> Descriptor<Value> {
    Descriptor::data(Some(value), Some(true), Some(true), Some(true))
}

pub(super) fn accessor(get: Option<Value>, set: Option<Value>) -> Descriptor<Value> {
    Descriptor::accessor(get, set, Some(true), Some(true))
}

pub(super) fn callback(
    f: impl Fn(&ObjectSpace, &Call<'_>) -> Result<Value, ObjError> + 'static,
) -> Callback {
    Rc::new(f)
}

pub(super) fn function(space: &ObjectSpace, scope: &Scope<'_, Object>, body: Callback) -> Value {
    let value = space.new_function(body, vec![]).unwrap();
    scope.root(value).unwrap().value()
}

pub(super) fn object(
    space: &ObjectSpace,
    scope: &Scope<'_, Object>,
    proto: Option<Value>,
) -> Value {
    let value = space.new_object(proto).unwrap();
    scope.root(value).unwrap().value()
}

pub(super) fn put(space: &ObjectSpace, target: Value, name: &str, value: Value) {
    space
        .define_own_property(target, &key(name), &data(value))
        .unwrap();
}

pub(super) fn get(space: &ObjectSpace, target: Value, name: &str) -> Value {
    space.get(target, &key(name), target).unwrap()
}

pub(super) fn names(keys: &[PropertyKey]) -> Vec<String> {
    keys.iter()
        .map(|key| match key {
            PropertyKey::String(units) => String::from_utf16_lossy(units),
            PropertyKey::Symbol(id) => format!("@{}", id.get()),
        })
        .collect()
}

pub(super) fn alive(space: &ObjectSpace, value: Value) -> bool {
    space.vm().is_live(value).unwrap()
}

pub(super) fn collect(space: &ObjectSpace) -> crate::heap::Collection {
    let report = space.vm().collect().unwrap();
    space.vm().verify().unwrap();
    report
}

#[test]
fn reads_walk_the_prototype_chain_and_shadow() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let root = object(&space, &scope, None);
    let middle = object(&space, &scope, Some(root));
    let leaf = object(&space, &scope, Some(middle));
    put(&space, root, "a", num(1));
    put(&space, root, "b", num(2));
    put(&space, middle, "b", num(20));

    assert_eq!(get(&space, leaf, "a"), num(1));
    assert_eq!(get(&space, leaf, "b"), num(20));
    assert_eq!(get(&space, leaf, "missing"), Value::UNDEFINED);
    assert!(space.has_property(leaf, &key("a")).unwrap());
    assert!(!space.has_own_property(leaf, &key("a")).unwrap());
    assert!(!space.has_property(leaf, &key("zzz")).unwrap());
    assert_eq!(space.get_prototype_of(leaf).unwrap(), Some(middle));
    assert_eq!(space.get_prototype_of(root).unwrap(), None);
    assert_eq!(
        space.get(num(1), &key("a"), num(1)),
        Err(ObjError::NotAnObject)
    );
}

#[test]
fn inherited_writes_create_own_properties_unless_blocked() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let proto = object(&space, &scope, None);
    let child = object(&space, &scope, Some(proto));
    put(&space, proto, "shared", num(1));
    let readonly = Descriptor::data(Some(num(5)), Some(false), Some(true), Some(true));
    space
        .define_own_property(proto, &key("locked"), &readonly)
        .unwrap();

    // A write through the child shadows rather than mutating the prototype.
    assert!(space.set(child, &key("shared"), num(2), child).unwrap());
    assert_eq!(get(&space, child, "shared"), num(2));
    assert_eq!(get(&space, proto, "shared"), num(1));
    assert!(space.has_own_property(child, &key("shared")).unwrap());

    // An inherited read-only property blocks the write entirely.
    assert!(!space.set(child, &key("locked"), num(9), child).unwrap());
    assert!(!space.has_own_property(child, &key("locked")).unwrap());

    // A brand new key lands on the receiver, not on the object searched.
    let other = object(&space, &scope, None);
    assert!(space.set(child, &key("fresh"), num(3), other).unwrap());
    assert_eq!(
        space.get_own_property(other, &key("fresh")).unwrap(),
        Some(Property::data(num(3), true, true, true))
    );
    assert!(!space.has_property(child, &key("fresh")).unwrap());

    // A scalar receiver, an accessor on the receiver and a read-only own property all refuse.
    assert!(!space.set(child, &key("x"), num(1), num(7)).unwrap());
    let getter = function(&space, &scope, callback(|_, _| Ok(num(0))));
    space
        .define_own_property(other, &key("acc"), &accessor(Some(getter), None))
        .unwrap();
    assert!(!space.set(child, &key("acc"), num(1), other).unwrap());
    space
        .define_own_property(
            other,
            &key("ro"),
            &Descriptor::data(Some(num(1)), Some(false), Some(true), Some(true)),
        )
        .unwrap();
    assert!(!space.set(child, &key("ro"), num(2), other).unwrap());
    assert_eq!(get(&space, other, "ro"), num(1));

    // Updating an existing own data property keeps its attributes and position.
    assert!(space.set(other, &key("fresh"), num(4), other).unwrap());
    assert_eq!(
        names(&space.own_keys(other).unwrap()),
        ["fresh", "acc", "ro"]
    );
}

#[test]
fn accessors_receive_the_original_receiver() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let seen: Rc<RefCell<Vec<Seen>>> = Rc::default();
    let log = Rc::clone(&seen);
    let getter = function(
        &space,
        &scope,
        callback({
            let log = Rc::clone(&log);
            move |_, call| {
                log.borrow_mut().push((call.this, call.args.to_vec()));
                Ok(num(11))
            }
        }),
    );
    let setter = function(
        &space,
        &scope,
        callback(move |_, call| {
            log.borrow_mut().push((call.this, call.args.to_vec()));
            Ok(Value::UNDEFINED)
        }),
    );
    let proto = object(&space, &scope, None);
    let child = object(&space, &scope, Some(proto));
    space
        .define_own_property(proto, &key("p"), &accessor(Some(getter), Some(setter)))
        .unwrap();

    assert_eq!(get(&space, child, "p"), num(11));
    assert!(space.set(child, &key("p"), num(5), child).unwrap());
    // A scalar receiver reaches a getter unchanged (strict-mode `this`).
    assert_eq!(space.get(child, &key("p"), num(3)).unwrap(), num(11));
    assert!(
        !space.has_own_property(child, &key("p")).unwrap(),
        "a setter never creates a property"
    );
    assert_eq!(
        *seen.borrow(),
        vec![(child, vec![]), (child, vec![num(5)]), (num(3), vec![])]
    );

    // Getter-only: set is refused. Setter-only: get is undefined.
    let only_get = object(&space, &scope, None);
    space
        .define_own_property(only_get, &key("g"), &accessor(Some(getter), None))
        .unwrap();
    assert!(!space.set(only_get, &key("g"), num(1), only_get).unwrap());
    let only_set = object(&space, &scope, None);
    space
        .define_own_property(only_set, &key("s"), &accessor(None, Some(setter)))
        .unwrap();
    assert_eq!(get(&space, only_set, "s"), Value::UNDEFINED);
}

#[test]
fn prototype_cycles_are_rejected() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let a = object(&space, &scope, None);
    let b = object(&space, &scope, Some(a));
    let c = object(&space, &scope, Some(b));

    assert!(!space.set_prototype_of(a, Some(a)).unwrap(), "self cycle");
    assert!(
        !space.set_prototype_of(a, Some(b)).unwrap(),
        "two-step cycle"
    );
    assert!(
        !space.set_prototype_of(a, Some(c)).unwrap(),
        "three-step cycle"
    );
    assert!(!space.set_prototype_of(b, Some(c)).unwrap());
    assert_eq!(
        space.get_prototype_of(a).unwrap(),
        None,
        "a rejected change leaves no trace"
    );
    assert_eq!(space.get_prototype_of(b).unwrap(), Some(a));

    // Re-parenting without a cycle works, and so does clearing.
    assert!(space.set_prototype_of(c, Some(a)).unwrap());
    assert!(
        !space.set_prototype_of(a, Some(b)).unwrap(),
        "b still reaches a directly"
    );
    assert!(space.set_prototype_of(b, None).unwrap());
    assert!(
        space.set_prototype_of(a, Some(b)).unwrap(),
        "a -> b -> null"
    );
    assert!(
        !space.set_prototype_of(b, Some(c)).unwrap(),
        "b -> c -> a -> b"
    );
    assert!(space.set_prototype_of(a, None).unwrap());
    assert_eq!(space.get_prototype_of(a).unwrap(), None);

    assert_eq!(
        space.set_prototype_of(a, Some(num(1))),
        Err(ObjError::NotAnObject)
    );
    assert_eq!(
        space.set_prototype_of(num(1), None),
        Err(ObjError::NotAnObject)
    );
}

#[test]
fn deletion_follows_configurability_and_order() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let proto = object(&space, &scope, None);
    let target = object(&space, &scope, Some(proto));
    put(&space, proto, "inherited", num(1));
    for (index, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
        put(&space, target, name, num(index as i32));
    }
    let sealed = Descriptor::data(Some(num(9)), Some(true), Some(true), Some(false));
    space
        .define_own_property(target, &key("sealed"), &sealed)
        .unwrap();

    assert!(space.delete(target, &key("b")).unwrap());
    assert!(
        space.delete(target, &key("nothing")).unwrap(),
        "absent keys delete cleanly"
    );
    assert!(!space.delete(target, &key("sealed")).unwrap());
    assert!(space.has_own_property(target, &key("sealed")).unwrap());
    assert!(space.delete(target, &key("inherited")).unwrap());
    assert_eq!(
        get(&space, target, "inherited"),
        num(1),
        "deleting never touches the prototype"
    );

    // Re-adding a deleted key appends it.
    put(&space, target, "b", num(7));
    assert_eq!(
        names(&space.own_keys(target).unwrap()),
        ["a", "c", "d", "sealed", "b"]
    );
    assert_eq!(space.delete(num(1), &key("a")), Err(ObjError::NotAnObject));
}

#[test]
fn many_deletions_keep_insertion_order() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    for index in 0..500 {
        put(&space, target, &format!("k{index}"), num(index));
    }
    for index in (0..500).filter(|index| index % 3 != 0) {
        assert!(space.delete(target, &key(&format!("k{index}"))).unwrap());
    }
    let expected: Vec<String> = (0..500)
        .filter(|i| i % 3 == 0)
        .map(|i| format!("k{i}"))
        .collect();
    assert_eq!(names(&space.own_keys(target).unwrap()), expected);
    assert_eq!(get(&space, target, "k201"), num(201));
    assert_eq!(get(&space, target, "k200"), Value::UNDEFINED);
    put(&space, target, "late", num(1));
    assert_eq!(
        names(&space.own_keys(target).unwrap()).last().unwrap(),
        "late"
    );
    space
        .vm()
        .read(target, |o| assert_eq!(o.props.len(), expected.len() + 1))
        .unwrap();
}

#[test]
fn key_enumeration_orders_and_filters() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let symbol = space.new_symbol();
    let proto = object(&space, &scope, None);
    let target = object(&space, &scope, Some(proto));
    for name in ["b", "10", "a", "2", "01", "1"] {
        put(&space, target, name, num(0));
    }
    space
        .define_own_property(target, &PropertyKey::symbol(symbol), &data(num(0)))
        .unwrap();
    let hidden = Descriptor::data(Some(num(0)), Some(true), Some(false), Some(true));
    space
        .define_own_property(target, &key("hidden"), &hidden)
        .unwrap();

    assert_eq!(
        names(&space.own_keys(target).unwrap()),
        ["1", "2", "10", "b", "a", "01", "hidden", "@0"]
    );
    assert_eq!(
        names(&space.keys(target).unwrap()),
        ["1", "2", "10", "b", "a", "01"]
    );

    // for-in: own keys first, then inherited; a closer key hides a farther one even if hidden.
    put(&space, proto, "p", num(0));
    put(&space, proto, "a", num(0));
    space
        .define_own_property(proto, &key("hidden"), &data(num(0)))
        .unwrap();
    space
        .define_own_property(proto, &key("3"), &data(num(0)))
        .unwrap();
    assert_eq!(
        names(&space.for_in_keys(target).unwrap()),
        ["1", "2", "10", "b", "a", "01", "3", "p"]
    );
}

#[test]
fn prevent_extensions_freezes_the_shape_only() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let proto = object(&space, &scope, None);
    let other = object(&space, &scope, None);
    let target = object(&space, &scope, Some(proto));
    put(&space, target, "a", num(1));
    assert!(space.is_extensible(target).unwrap());
    assert!(space.prevent_extensions(target).unwrap());
    assert!(space.prevent_extensions(target).unwrap(), "idempotent");
    assert!(!space.is_extensible(target).unwrap());

    assert_eq!(
        space.define_own_property(target, &key("new"), &data(num(1))),
        Err(ObjError::Define(DefineError::NotExtensible))
    );
    assert!(
        !space
            .create_data_property(target, &key("new"), num(1))
            .unwrap()
    );
    assert!(!space.set(target, &key("new"), num(1), target).unwrap());
    assert!(!space.set(proto, &key("viaProto"), num(1), target).unwrap());

    // Existing properties still change and delete; the prototype is frozen to its current value.
    assert!(space.set(target, &key("a"), num(2), target).unwrap());
    assert_eq!(get(&space, target, "a"), num(2));
    assert!(
        space.set_prototype_of(target, Some(proto)).unwrap(),
        "same prototype is allowed"
    );
    assert!(!space.set_prototype_of(target, Some(other)).unwrap());
    assert!(!space.set_prototype_of(target, None).unwrap());
    assert_eq!(space.get_prototype_of(target).unwrap(), Some(proto));
    assert!(space.delete(target, &key("a")).unwrap());
    assert!(!space.has_own_property(target, &key("a")).unwrap());
    // Objects that inherit from it are unaffected.
    assert!(space.is_extensible(proto).unwrap());
}

#[test]
fn definitions_validate_descriptors_and_values() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    let not_a_function = object(&space, &scope, None);
    assert_eq!(
        space.define_own_property(target, &key("g"), &accessor(Some(not_a_function), None)),
        Err(ObjError::Descriptor(DescriptorError::GetterNotCallable))
    );
    assert_eq!(
        space.define_own_property(target, &key("s"), &accessor(None, Some(num(1)))),
        Err(ObjError::Descriptor(DescriptorError::SetterNotCallable))
    );
    assert!(!space.has_own_property(target, &key("g")).unwrap());
    space
        .define_own_property(
            target,
            &key("u"),
            &accessor(Some(Value::UNDEFINED), Some(Value::UNDEFINED)),
        )
        .unwrap();

    let frozen = Descriptor::data(Some(num(1)), Some(false), Some(false), Some(false));
    space
        .define_own_property(target, &key("f"), &frozen)
        .unwrap();
    assert_eq!(
        space.define_own_property(target, &key("f"), &data(num(2))),
        Err(ObjError::Define(DefineError::ChangeConfigurable))
    );
    let same = Descriptor::data(Some(num(1)), None, None, None);
    space.define_own_property(target, &key("f"), &same).unwrap();
    let nan = Descriptor::data(
        Some(Value::number(f64::NAN)),
        Some(false),
        Some(false),
        Some(false),
    );
    space.define_own_property(target, &key("n"), &nan).unwrap();
    space.define_own_property(target, &key("n"), &nan).unwrap();
    let zero = Descriptor::data(Some(num(0)), Some(false), Some(false), Some(false));
    let minus_zero = Descriptor::data(Some(Value::number(-0.0)), None, None, None);
    space.define_own_property(target, &key("z"), &zero).unwrap();
    assert_eq!(
        space.define_own_property(target, &key("z"), &minus_zero),
        Err(ObjError::Define(DefineError::ChangeReadonlyValue))
    );
}

#[test]
fn same_value_matches_the_specification() {
    let (nan, other_nan) = (
        Value::number(f64::NAN),
        Value::number(f64::from_bits(0xfff8_0000_0000_0001)),
    );
    assert!(same_value(&nan, &other_nan));
    assert!(same_value(&Value::number(-0.0), &Value::number(-0.0)));
    assert!(!same_value(&Value::number(0.0), &Value::number(-0.0)));
    assert!(same_value(&Value::number(1.5), &Value::number(1.5)));
    assert!(!same_value(&num(1), &Value::number(1.5)));
    assert!(same_value(&Value::UNDEFINED, &Value::UNDEFINED));
    assert!(!same_value(&Value::NULL, &Value::UNDEFINED));
    assert!(!same_value(&num(0), &Value::FALSE));
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let (a, b) = (object(&space, &scope, None), object(&space, &scope, None));
    assert!(same_value(&a, &a) && !same_value(&a, &b) && !same_value(&a, &num(1)));
}

#[test]
fn callbacks_can_reenter_without_borrows() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    put(&space, target, "x", num(10));

    // The getter reads, writes, defines and deletes on the very object being read, and collects.
    let getter = function(
        &space,
        &scope,
        callback(|space, call| {
            let this = call.this;
            let before = space.get(this, &key("x"), this)?;
            space.set(this, &key("x"), num(11), this)?;
            space.create_data_property(this, &key("made"), num(1))?;
            space.delete(this, &key("self"))?;
            space.vm().collect()?;
            let after = space.get(this, &key("x"), this)?;
            Ok(num(before.bits().map_or(0, |b| b.as_i32().unwrap()) * 100
                + after.bits().map_or(0, |b| b.as_i32().unwrap())))
        }),
    );
    space
        .define_own_property(target, &key("self"), &accessor(Some(getter), None))
        .unwrap();
    assert_eq!(get(&space, target, "self"), num(1011));
    assert_eq!(get(&space, target, "x"), num(11));
    assert_eq!(get(&space, target, "made"), num(1));
    assert!(
        !space.has_own_property(target, &key("self")).unwrap(),
        "the getter deleted itself"
    );

    // A setter that re-enters [[Set]] and changes the prototype of its receiver.
    let proto = object(&space, &scope, None);
    let setter = space
        .new_function(
            callback(|space, call| {
                space.set(call.this, &key("echo"), call.args[0], call.this)?;
                space.set_prototype_of(call.this, Some(call.captures[0]))?;
                Ok(Value::UNDEFINED)
            }),
            vec![proto],
        )
        .unwrap();
    scope.root(setter).unwrap();
    let receiver = object(&space, &scope, None);
    space
        .define_own_property(receiver, &key("w"), &accessor(None, Some(setter)))
        .unwrap();
    assert!(space.set(receiver, &key("w"), num(8), receiver).unwrap());
    assert_eq!(get(&space, receiver, "echo"), num(8));
    assert_eq!(space.get_prototype_of(receiver).unwrap(), Some(proto));
}

#[test]
fn a_getter_that_changes_the_chain_affects_only_later_reads() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let proto = object(&space, &scope, None);
    let target = object(&space, &scope, Some(proto));
    put(&space, proto, "tail", num(5));
    let getter = function(
        &space,
        &scope,
        callback(|space, call| {
            space.set_prototype_of(call.this, None)?;
            Ok(num(1))
        }),
    );
    space
        .define_own_property(proto, &key("g"), &accessor(Some(getter), None))
        .unwrap();
    assert_eq!(get(&space, target, "g"), num(1));
    assert_eq!(
        get(&space, target, "tail"),
        Value::UNDEFINED,
        "the chain was cut by the callback"
    );
    assert_eq!(get(&space, proto, "tail"), num(5));
}

#[test]
fn exceptions_unwind_and_stay_rooted() {
    let space = ObjectSpace::new();
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    let thrower = function(
        &space,
        &scope,
        callback(|space, _| {
            let error = space.new_object(None)?;
            Err(space.throw(error))
        }),
    );
    let calm = function(&space, &scope, callback(|_, _| Ok(num(1))));
    space
        .define_own_property(target, &key("boom"), &accessor(Some(thrower), None))
        .unwrap();
    space
        .define_own_property(target, &key("calm"), &accessor(Some(calm), None))
        .unwrap();

    let Err(ObjError::Thrown(token)) = space.get(target, &key("boom"), target) else {
        panic!("the getter must throw");
    };
    assert!(space.vm().has_exception().unwrap());
    // Collection keeps the pending exception's object alive.
    let thrown = space.vm().exception().unwrap().unwrap();
    assert_eq!(collect(&space).freed_cells, 0);
    assert!(alive(&space, thrown));
    // Calls return early while it is pending.
    assert!(matches!(
        space.get(target, &key("calm"), target),
        Err(ObjError::Thrown(_))
    ));
    let caught = space.vm().catch(token).unwrap();
    assert_eq!(caught.get(), Some(thrown));
    assert_eq!(get(&space, target, "calm"), num(1));
    drop(caught);
    assert_eq!(collect(&space).freed_cells, 1);
}

#[test]
fn runaway_recursion_fails_cleanly() {
    let space = ObjectSpace::with_max_call_depth(16);
    let scope = space.vm().scope().unwrap();
    let target = object(&space, &scope, None);
    let depth_seen = Rc::new(StdCell::new(0_usize));
    let getter = function(
        &space,
        &scope,
        callback({
            let depth_seen = Rc::clone(&depth_seen);
            move |space, call| {
                depth_seen.set(depth_seen.get().max(space.vm().depth()));
                space.get(call.this, &key("loop"), call.this)
            }
        }),
    );
    space
        .define_own_property(target, &key("loop"), &accessor(Some(getter), None))
        .unwrap();
    assert_eq!(
        space.get(target, &key("loop"), target),
        Err(ObjError::StackOverflow)
    );
    assert_eq!(depth_seen.get(), 16);
    assert_eq!(space.vm().depth(), 0);
    assert!(!space.vm().has_exception().unwrap());
    // The space is still usable afterwards.
    put(&space, target, "ok", num(1));
    assert_eq!(get(&space, target, "ok"), num(1));
    assert_eq!(
        space.call(num(1), Value::UNDEFINED, &[]),
        Err(ObjError::NotCallable)
    );
    assert_eq!(
        space.call(target, Value::UNDEFINED, &[]),
        Err(ObjError::NotCallable)
    );
}

#[test]
fn reachability_follows_prototypes_and_properties() {
    let space = ObjectSpace::new();
    let (root_value, proto, value_a, value_b, doomed, keep);
    {
        let scope = space.vm().scope().unwrap();
        proto = object(&space, &scope, None);
        let child = object(&space, &scope, Some(proto));
        value_a = object(&space, &scope, None);
        value_b = object(&space, &scope, None);
        doomed = object(&space, &scope, None);
        keep = object(&space, &scope, None);
        put(&space, proto, "p", value_a);
        put(&space, child, "own", value_b);
        let _ = (doomed, keep);
        root_value = child;
    }
    // Only the child is held: everything it reaches stays, the rest goes.
    let strong = Strong::new(space.vm(), Some(root_value)).unwrap();
    let weak_doomed = Weak::new(space.vm(), doomed).unwrap();
    let report = collect(&space);
    assert_eq!(report.freed_cells, 2, "doomed and keep were unreferenced");
    assert!(weak_doomed.get().unwrap().is_none());
    for reachable in [root_value, proto, value_a, value_b] {
        assert!(alive(&space, reachable));
    }
    assert_eq!(get(&space, root_value, "p"), value_a);

    // Deleting a property releases its value; replacing one releases the old value.
    assert!(space.delete(root_value, &key("own")).unwrap());
    let report = collect(&space);
    assert_eq!(report.freed_cells, 1);
    assert!(!alive(&space, value_b));
    let replacement = space.new_object(None).unwrap();
    assert!(space.set(proto, &key("p"), replacement, proto).unwrap());
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(!alive(&space, value_a) && alive(&space, replacement));

    // Cutting the prototype link releases the whole chain behind it.
    assert!(space.set_prototype_of(root_value, None).unwrap());
    assert_eq!(collect(&space).freed_cells, 2);
    assert!(!alive(&space, proto) && !alive(&space, replacement));
    assert_eq!(
        space.get_prototype_of(proto),
        Err(ObjError::Vm(VmError::Stale))
    );
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 1);
    assert_eq!(space.vm().stats().unwrap().heap_cells, 0);
}

#[test]
fn accessor_functions_and_captures_stay_reachable() {
    let space = ObjectSpace::new();
    let (target, captured, getter_ref, setter_ref);
    {
        let scope = space.vm().scope().unwrap();
        target = object(&space, &scope, None);
        captured = object(&space, &scope, None);
        let body: Callback = callback(|_, call| Ok(call.captures[0]));
        getter_ref = space
            .new_function(Rc::clone(&body), vec![captured])
            .unwrap();
        setter_ref = space.new_function(body, vec![]).unwrap();
        space
            .define_own_property(
                target,
                &key("a"),
                &accessor(Some(getter_ref), Some(setter_ref)),
            )
            .unwrap();
    }
    let strong = Strong::new(space.vm(), Some(target)).unwrap();
    assert_eq!(
        collect(&space).freed_cells,
        0,
        "accessor pair and captures hang off the target"
    );
    assert_eq!(
        get(&space, target, "a"),
        captured,
        "the getter still reaches its capture"
    );

    // Replacing the accessor with a data property frees both functions and their capture.
    assert_eq!(
        space.define_own_property(target, &key("a"), &data(num(1))),
        Ok(())
    );
    assert_eq!(collect(&space).freed_cells, 3);
    for gone in [getter_ref, setter_ref, captured] {
        assert!(!alive(&space, gone));
    }
    drop(strong);
}

#[test]
fn cycles_through_properties_are_collected() {
    let space = ObjectSpace::new();
    let (a, b);
    {
        let scope = space.vm().scope().unwrap();
        a = object(&space, &scope, None);
        b = object(&space, &scope, Some(a));
        put(&space, a, "b", b);
        put(&space, b, "a", a);
        put(&space, b, "self", b);
    }
    let weak = Weak::new(space.vm(), a).unwrap();
    let strong = Strong::new(space.vm(), Some(b)).unwrap();
    assert_eq!(collect(&space).freed_cells, 0);
    assert!(weak.get().unwrap().is_some());
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 2);
    assert!(weak.get().unwrap().is_none());
    assert_eq!(
        space.get(b, &key("a"), b),
        Err(ObjError::Vm(VmError::Stale))
    );
}

#[test]
fn an_edge_source_keeps_its_values_alive_and_cycles_through_it_are_collected() {
    let space = ObjectSpace::new();
    // What the source reports, as an embedder's side table would.
    let held: std::rc::Rc<std::cell::RefCell<Vec<Value>>> = std::rc::Rc::default();
    let (holder, value);
    {
        let scope = space.vm().scope().unwrap();
        holder = object(&space, &scope, None);
        value = object(&space, &scope, None);
        // The value refers back to the holder: a cycle only the source closes.
        put(&space, value, "holder", holder);
        held.borrow_mut().push(value);
        let reported = std::rc::Rc::clone(&held);
        space
            .set_edge_source(
                holder,
                std::rc::Rc::new(move |visit| {
                    for value in reported.borrow().iter() {
                        visit(*value);
                    }
                }),
            )
            .unwrap();
    }
    let weak_holder = Weak::new(space.vm(), holder).unwrap();
    let weak_value = Weak::new(space.vm(), value).unwrap();
    let strong = Strong::new(space.vm(), Some(holder)).unwrap();
    assert_eq!(collect(&space).freed_cells, 0);
    assert!(alive(&space, value), "a live holder keeps what it reports");
    // The report is read at each collection: what it stops reporting goes.
    held.borrow_mut().clear();
    assert_eq!(collect(&space).freed_cells, 1);
    assert!(weak_value.get().unwrap().is_none());
    assert!(weak_holder.get().unwrap().is_some());
    // Cycle again, then let go of the holder: both are collected together.
    let again;
    {
        let scope = space.vm().scope().unwrap();
        again = object(&space, &scope, None);
        put(&space, again, "holder", holder);
        held.borrow_mut().push(again);
    }
    assert_eq!(collect(&space).freed_cells, 0);
    drop(strong);
    assert_eq!(collect(&space).freed_cells, 2);
    assert!(weak_holder.get().unwrap().is_none());
}

#[test]
fn values_from_elsewhere_and_dead_values_are_refused() {
    let (space, other) = (ObjectSpace::new(), ObjectSpace::new());
    let scope = space.vm().scope().unwrap();
    let other_scope = other.vm().scope().unwrap();
    let mine = object(&space, &scope, None);
    let theirs = object(&other, &other_scope, None);
    assert_eq!(
        space.new_object(Some(theirs)),
        Err(ObjError::Vm(VmError::WrongVm))
    );
    assert_eq!(
        space.set_prototype_of(mine, Some(theirs)),
        Err(ObjError::Vm(VmError::WrongVm))
    );
    assert_eq!(
        space.define_own_property(mine, &key("x"), &data(theirs)),
        Err(ObjError::Vm(VmError::WrongVm))
    );
    assert_eq!(
        space.get(theirs, &key("x"), theirs),
        Err(ObjError::Vm(VmError::WrongVm))
    );

    let dead = space.new_object(None).unwrap();
    collect(&space);
    assert_eq!(
        space.new_object(Some(dead)),
        Err(ObjError::Vm(VmError::Stale))
    );
    assert_eq!(
        space.define_own_property(mine, &key("x"), &data(dead)),
        Err(ObjError::Vm(VmError::Stale))
    );
    assert_eq!(
        space
            .new_function(callback(|_, _| Ok(Value::UNDEFINED)), vec![dead])
            .err(),
        Some(ObjError::Vm(VmError::Stale))
    );
    assert!(!space.has_own_property(mine, &key("x")).unwrap());
}
