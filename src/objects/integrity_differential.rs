// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests for integrity levels, `Object.assign` and enumerable own
//! property collection: the same scenarios run through [`ObjectSpace`] and the
//! native `jsc` shell, and the observable results are compared line by line.
//! See `differential.rs` for how to run them.

use super::array_differential::{array, describe, fill, index, length_of, seal};
use super::differential::{
    PRELUDE, Scenario, flag, keys_of, reflect_set, run_native, set_proto, show,
};
use super::tests::{accessor, alive, callback, collect, function, get, key, num, object, put};
use super::*;
use crate::handles::{Scope, Strong};
use std::cell::RefCell;

/// `t(f)` in the script: `ok`, or the error as `TypeError: message` / its name.
const HEADER: &str = "
var t = function (f) {
  try { f(); return 'ok'; }
  catch (e) { return e.name === 'TypeError' ? 'TypeError: ' + e.message : e.name; }
};
var keyed = function (o) { return Object.keys(o).join('+'); };
";

/// The Rust counterpart of `t`.
fn outcome<T>(result: Result<T, ObjError>) -> String {
    match result {
        Ok(_) => "ok".into(),
        Err(ObjError::TypeError(message)) => format!("TypeError: {message}"),
        Err(ObjError::Array(error)) => error.js_name().into(),
        Err(other) => panic!("unexpected {other}"),
    }
}

fn joined(keys: &[PropertyKey], separator: &str) -> String {
    keys_of(keys).replace(',', separator)
}

fn accessor_kind(space: &ObjectSpace, target: Value, name: &str) -> String {
    match space.get_own_property(target, &key(name)).unwrap() {
        Some(Property::Accessor { get, .. }) => {
            if space.is_callable(get).unwrap() {
                "function".into()
            } else {
                "undefined".into()
            }
        }
        _ => "data".into(),
    }
}

fn plain(space: &ObjectSpace, scope: &Scope<'_, Object>, pairs: &[(&str, i32)]) -> Value {
    let value = object(space, scope, None);
    for (name, n) in pairs {
        put(space, value, name, num(*n));
    }
    value
}

fn data_with(
    value: i32,
    writable: bool,
    enumerable: bool,
    configurable: bool,
) -> Descriptor<Value> {
    Descriptor::data(
        Some(num(value)),
        Some(writable),
        Some(enumerable),
        Some(configurable),
    )
}

const SCENARIOS: &[Scenario] = &[
    (
        "freeze-plain",
        "var proto = {}, o = Object.create(proto); o.a = 1;
         Object.defineProperty(o, 'g', { get: function () { return 5; }, enumerable: true, configurable: true });
         Object.defineProperty(o, 'h', { value: 2, writable: true, enumerable: false, configurable: true });
         return j([Object.isFrozen(o), Object.isSealed(o), Object.freeze(o) === o, Object.isFrozen(o),
                   Object.isSealed(o), Object.isExtensible(o),
                   JSON.stringify(Object.getOwnPropertyDescriptor(o, 'a')),
                   JSON.stringify(Object.getOwnPropertyDescriptor(o, 'h')),
                   typeof Object.getOwnPropertyDescriptor(o, 'g').get, Object.getOwnPropertyDescriptor(o, 'g').configurable,
                   Reflect.set(o, 'a', 2), Reflect.set(o, 'n', 1), Reflect.deleteProperty(o, 'a'),
                   Reflect.setPrototypeOf(o, null), o.g, Object.isFrozen(proto), Object.isExtensible(proto)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            let o = object(space, &scope, Some(proto));
            put(space, o, "a", num(1));
            let g = function(space, &scope, callback(|_, _| Ok(num(5))));
            space.define_own_property(o, &key("g"), &accessor(Some(g), None)).unwrap();
            space.define_own_property(o, &key("h"), &data_with(2, true, false, true)).unwrap();
            let mut r = vec![
                flag(space.is_frozen(o).unwrap()),
                flag(space.is_sealed(o).unwrap()),
                flag(space.freeze(o).unwrap() == o),
                flag(space.is_frozen(o).unwrap()),
                flag(space.is_sealed(o).unwrap()),
                flag(space.is_extensible(o).unwrap()),
                describe(space, o, &key("a")),
                describe(space, o, &key("h")),
                accessor_kind(space, o, "g"),
                flag(space.get_own_property(o, &key("g")).unwrap().unwrap().configurable()),
            ];
            r.push(reflect_set(space, o, "a", num(2), o));
            r.push(reflect_set(space, o, "n", num(1), o));
            r.push(flag(space.delete(o, &key("a")).unwrap()));
            r.push(set_proto(space, o, None));
            r.push(show(get(space, o, "g")));
            r.push(flag(space.is_frozen(proto).unwrap()));
            r.push(flag(space.is_extensible(proto).unwrap()));
            r.join(",")
        },
    ),
    (
        "seal-plain",
        "var o = { a: 1 };
         return j([Object.seal(o) === o, Object.isSealed(o), Object.isFrozen(o),
                   JSON.stringify(Object.getOwnPropertyDescriptor(o, 'a')), Reflect.set(o, 'a', 2), o.a,
                   Reflect.deleteProperty(o, 'a'), Reflect.set(o, 'b', 1), Object.freeze(o) === o, Object.isFrozen(o)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let o = plain(space, &scope, &[("a", 1)]);
            [
                flag(space.seal(o).unwrap() == o),
                flag(space.is_sealed(o).unwrap()),
                flag(space.is_frozen(o).unwrap()),
                describe(space, o, &key("a")),
                reflect_set(space, o, "a", num(2), o),
                show(get(space, o, "a")),
                flag(space.delete(o, &key("a")).unwrap()),
                reflect_set(space, o, "b", num(1), o),
                flag(space.freeze(o).unwrap() == o),
                flag(space.is_frozen(o).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "integrity-edges",
        "var e = {}; var r = [Object.isFrozen(e), Object.isSealed(e)]; Object.preventExtensions(e);
         r.push(Object.isFrozen(e), Object.isSealed(e));
         var l = Object.preventExtensions({ a: 1 }); r.push(Object.isSealed(l), Object.isFrozen(l));
         var g = Object.seal({ get a() { return 1; } }); r.push(Object.isFrozen(g));
         r.push(Object.freeze(5), Object.isFrozen(5), Object.isSealed(undefined), Object.seal(undefined),
                Object.freeze(null), Object.isFrozen(true), Object.isSealed(null));
         return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let e = object(space, &scope, None);
            let mut r = vec![
                flag(space.is_frozen(e).unwrap()),
                flag(space.is_sealed(e).unwrap()),
            ];
            space.prevent_extensions(e).unwrap();
            r.push(flag(space.is_frozen(e).unwrap()));
            r.push(flag(space.is_sealed(e).unwrap()));
            let l = plain(space, &scope, &[("a", 1)]);
            space.prevent_extensions(l).unwrap();
            r.push(flag(space.is_sealed(l).unwrap()));
            r.push(flag(space.is_frozen(l).unwrap()));
            let getter = function(space, &scope, callback(|_, _| Ok(num(1))));
            let g = object(space, &scope, None);
            space.define_own_property(g, &key("a"), &accessor(Some(getter), None)).unwrap();
            space.seal(g).unwrap();
            r.push(flag(space.is_frozen(g).unwrap()));
            r.push(show(space.freeze(num(5)).unwrap()));
            r.push(flag(space.is_frozen(num(5)).unwrap()));
            r.push(flag(space.is_sealed(Value::UNDEFINED).unwrap()));
            r.push(show(space.seal(Value::UNDEFINED).unwrap()));
            r.push(show(space.freeze(Value::NULL).unwrap()));
            r.push(flag(space.is_frozen(Value::TRUE).unwrap()));
            r.push(flag(space.is_sealed(Value::NULL).unwrap()));
            r.join(",")
        },
    ),
    (
        "freeze-array",
        "var a = [0, 1]; a.name = 9;
         var r = [Object.isFrozen(a), Object.freeze(a) === a, Object.isFrozen(a),
                  JSON.stringify(Object.getOwnPropertyDescriptor(a, 'length')),
                  JSON.stringify(Object.getOwnPropertyDescriptor(a, 0)),
                  Reflect.set(a, 0, 5), Reflect.set(a, 2, 5), Reflect.set(a, 'length', 0),
                  Reflect.deleteProperty(a, 1), a.length, keysOf(a)];
         var b = [1]; Object.defineProperty(b, 'length', { writable: false }); Object.freeze(b);
         r.push(Object.isFrozen(b));
         return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 2);
            put(space, a, "name", num(9));
            let mut r = vec![
                flag(space.is_frozen(a).unwrap()),
                flag(space.freeze(a).unwrap() == a),
                flag(space.is_frozen(a).unwrap()),
                describe(space, a, &key("length")),
                describe(space, a, &index(0)),
                reflect_set(space, a, "0", num(5), a),
                reflect_set(space, a, "2", num(5), a),
                reflect_set(space, a, "length", num(0), a),
                flag(space.delete(a, &index(1)).unwrap()),
                length_of(space, a),
                keys_of(&space.own_keys(a).unwrap()),
            ];
            let b = array(space, &scope, 0);
            fill(space, b, 1);
            space
                .define_own_property(b, &key("length"), &Descriptor::data(None, Some(false), None, None))
                .unwrap();
            space.freeze(b).unwrap();
            r.push(flag(space.is_frozen(b).unwrap()));
            r.join(",")
        },
    ),
    (
        "seal-array",
        "var a = [0, 1, 2]; Object.seal(a);
         return j([Object.isSealed(a), Object.isFrozen(a), JSON.stringify(Object.getOwnPropertyDescriptor(a, 'length')),
                   Reflect.set(a, 'length', 5), a.length, Reflect.set(a, 'length', 0), a.length,
                   Reflect.set(a, 1, 7), a[1], Reflect.set(a, 3, 7)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 3);
            space.seal(a).unwrap();
            [
                flag(space.is_sealed(a).unwrap()),
                flag(space.is_frozen(a).unwrap()),
                describe(space, a, &key("length")),
                reflect_set(space, a, "length", num(5), a),
                length_of(space, a),
                reflect_set(space, a, "length", num(0), a),
                length_of(space, a),
                reflect_set(space, a, "1", num(7), a),
                show(get(space, a, "1")),
                reflect_set(space, a, "3", num(7), a),
            ]
            .join(",")
        },
    ),
    (
        "freeze-sparse",
        "var big = []; big[4294967294] = 1; Object.freeze(big);
         return j([Object.isFrozen(big), big.length, keysOf(big)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let big = array(space, &scope, 0);
            put(space, big, "4294967294", num(1));
            space.freeze(big).unwrap();
            [
                flag(space.is_frozen(big).unwrap()),
                length_of(space, big),
                keys_of(&space.own_keys(big).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "enumerate",
        "var s = Symbol(); var o = { b: 1, 2: 2, a: 3, 1: 4 }; o[s] = 5;
         Object.defineProperty(o, 'h', { value: 6, enumerable: false, configurable: true });
         var ar = [1, , 3]; ar.x = 9;
         return j([Object.keys(o).join('+'), Object.values(o).join('+'), Object.entries(o).join('|'),
                   Object.keys(ar).join('+'), Object.values(ar).join('+'), Object.entries(ar).join('|'),
                   Object.keys(5).length, Object.values(true).length, Object.entries(7).length]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let o = object(space, &scope, None);
            put(space, o, "b", num(1));
            put(space, o, "2", num(2));
            put(space, o, "a", num(3));
            put(space, o, "1", num(4));
            let symbol = PropertyKey::symbol(space.new_symbol());
            space.define_own_property(o, &symbol, &super::tests::data(num(5))).unwrap();
            space.define_own_property(o, &key("h"), &data_with(6, true, false, true)).unwrap();
            let ar = array(space, &scope, 3);
            put(space, ar, "0", num(1));
            put(space, ar, "2", num(3));
            put(space, ar, "x", num(9));
            let values = |target| {
                space
                    .enumerable_own_values(target)
                    .unwrap()
                    .into_iter()
                    .map(show)
                    .collect::<Vec<_>>()
                    .join("+")
            };
            let entries = |target| {
                space
                    .enumerable_own_entries(target)
                    .unwrap()
                    .into_iter()
                    .map(|(k, v)| format!("{},{}", keys_of(&[k]), show(v)))
                    .collect::<Vec<_>>()
                    .join("|")
            };
            [
                joined(&space.enumerable_own_keys(o).unwrap(), "+"),
                values(o),
                entries(o),
                joined(&space.enumerable_own_keys(ar).unwrap(), "+"),
                values(ar),
                entries(ar),
                space.enumerable_own_keys(num(5)).unwrap().len().to_string(),
                space.enumerable_own_values(Value::TRUE).unwrap().len().to_string(),
                space.enumerable_own_entries(num(7)).unwrap().len().to_string(),
            ]
            .join(",")
        },
    ),
    (
        "nullish",
        "return [function () { Object.values(null); }, function () { Object.entries(undefined); },
                 function () { Object.assign(undefined, {}); }, function () { Object.assign(null); }].map(t).join('|');",
        |space| {
            let scope = space.vm().scope().unwrap();
            let some = object(space, &scope, None);
            [
                outcome(space.enumerable_own_values(Value::NULL)),
                outcome(space.enumerable_own_entries(Value::UNDEFINED)),
                outcome(space.assign(Value::UNDEFINED, &[some])),
                outcome(space.assign(Value::NULL, &[])),
            ]
            .join("|")
        },
    ),
    (
        "enumerate-reentry",
        "var make = function () {
           return { get a() { delete this.b; Object.defineProperty(this, 'c', { enumerable: false }); this.z = 1; return 1; },
                    b: 2, c: 3, d: 4 };
         };
         var o = make();
         return j([Object.values(o).join('+'), Object.keys(o).join('+'), Object.entries(make()).join('|'), Object.keys(make()).join('+')]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let getter = function(
                space,
                &scope,
                callback(|space, call| {
                    space.delete(call.this, &key("b"))?;
                    space.define_own_property(
                        call.this,
                        &key("c"),
                        &Descriptor::data(None, None, Some(false), None),
                    )?;
                    space.create_data_property(call.this, &key("z"), num(1))?;
                    Ok(num(1))
                }),
            );
            let make = |space: &ObjectSpace| {
                let o = object(space, &scope, None);
                space.define_own_property(o, &key("a"), &accessor(Some(getter), None)).unwrap();
                put(space, o, "b", num(2));
                put(space, o, "c", num(3));
                put(space, o, "d", num(4));
                o
            };
            let o = make(space);
            let values = space
                .enumerable_own_values(o)
                .unwrap()
                .into_iter()
                .map(show)
                .collect::<Vec<_>>()
                .join("+");
            let keys = joined(&space.enumerable_own_keys(o).unwrap(), "+");
            let entries = space
                .enumerable_own_entries(make(space))
                .unwrap()
                .into_iter()
                .map(|(k, v)| format!("{},{}", keys_of(&[k]), show(v)))
                .collect::<Vec<_>>()
                .join("|");
            let fresh_keys = joined(&space.enumerable_own_keys(make(space)).unwrap(), "+");
            [values, keys, entries, fresh_keys].join(",")
        },
    ),
    (
        "assign-basic",
        "var s = Symbol(); var src = { b: 1, 2: 2, a: 3, 1: 4 }; src[s] = 7;
         Object.defineProperty(src, 'h', { value: 0, enumerable: false, configurable: true });
         var child = Object.create({ inherited: 1 }); child.own = 2;
         var target = {};
         var same = Object.assign(target, undefined, src, null, 5, child, true) === target;
         var none = Object.assign(target) === target;
         return j([same, none, keysOf(target), target[s], Object.assign({ a: 1 }, { a: 2 }, { a: 3 }).a]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let src = object(space, &scope, None);
            put(space, src, "b", num(1));
            put(space, src, "2", num(2));
            put(space, src, "a", num(3));
            put(space, src, "1", num(4));
            let symbol = PropertyKey::symbol(space.new_symbol());
            space.define_own_property(src, &symbol, &super::tests::data(num(7))).unwrap();
            space.define_own_property(src, &key("h"), &data_with(0, true, false, true)).unwrap();
            let inherited = plain(space, &scope, &[("inherited", 1)]);
            let child = object(space, &scope, Some(inherited));
            put(space, child, "own", num(2));
            let target = object(space, &scope, None);
            let same = space
                .assign(target, &[Value::UNDEFINED, src, Value::NULL, num(5), child, Value::TRUE])
                .unwrap()
                == target;
            let none = space.assign(target, &[]).unwrap() == target;
            let last = plain(space, &scope, &[("a", 1)]);
            let (two, three) = (plain(space, &scope, &[("a", 2)]), plain(space, &scope, &[("a", 3)]));
            space.assign(last, &[two, three]).unwrap();
            [
                flag(same),
                flag(none),
                keys_of(&space.own_keys(target).unwrap()),
                show(space.get(target, &symbol, target).unwrap()),
                show(get(space, last, "a")),
            ]
            .join(",")
        },
    ),
    (
        "assign-reentry",
        "var log = [];
         var src = { get a() { log.push('get a'); delete this.b; Object.defineProperty(this, 'd', { enumerable: false }); return 1; },
                     b: 0, c: 0, d: 0, e: 0 };
         var proto = { set c(v) { log.push('set c=' + v); log.push(Object.prototype.hasOwnProperty.call(this, 'a')); } };
         var target = Object.create(proto); Object.assign(target, src);
         return j([log.join('+'), keysOf(target)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let log: Rc<RefCell<Vec<String>>> = Rc::default();
            let reader = function(
                space,
                &scope,
                callback({
                    let log = Rc::clone(&log);
                    move |space, call| {
                        log.borrow_mut().push("get a".into());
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
            let src = object(space, &scope, None);
            space.define_own_property(src, &key("a"), &accessor(Some(reader), None)).unwrap();
            for name in ["b", "c", "d", "e"] {
                put(space, src, name, num(0));
            }
            let setter = function(
                space,
                &scope,
                callback({
                    let log = Rc::clone(&log);
                    move |space, call| {
                        let mut log = log.borrow_mut();
                        log.push(format!("set c={}", show(call.args[0])));
                        log.push(flag(space.has_own_property(call.this, &key("a"))?));
                        Ok(Value::UNDEFINED)
                    }
                }),
            );
            let proto = object(space, &scope, None);
            space.define_own_property(proto, &key("c"), &accessor(None, Some(setter))).unwrap();
            let target = object(space, &scope, Some(proto));
            space.assign(target, &[src]).unwrap();
            let log = log.borrow().join("+");
            format!("{log},{}", keys_of(&space.own_keys(target).unwrap()))
        },
    ),
    (
        "assign-errors",
        "var ro = Object.defineProperty({}, 'x', { value: 1, writable: false, enumerable: true, configurable: true });
         var go = Object.defineProperty({}, 'x', { get: function () { return 1; }, configurable: true });
         var fr = Object.freeze({ x: 2 }), fe = Object.freeze({}), ne = Object.preventExtensions({});
         var ra = [1]; Object.defineProperty(ra, 'length', { writable: false });
         var na = Object.preventExtensions([1]);
         var sa = [0, 1, 2]; Object.defineProperty(sa, 1, { configurable: false });
         var pa = [0, 1];
         var r = [t(function () { Object.assign(ro, { x: 2 }); }), t(function () { Object.assign(go, { x: 2 }); }),
                  t(function () { Object.assign(fr, { x: 2 }); }), t(function () { Object.assign(fe, { y: 1 }); }),
                  t(function () { Object.assign(ne, { y: 1 }); }), t(function () { Object.assign(ra, { 5: 1 }); }),
                  t(function () { Object.assign(ra, { length: 0 }); }), t(function () { Object.assign(ra, { 0: 9 }); }),
                  t(function () { Object.assign(na, { 3: 1 }); }), t(function () { Object.assign(na, { name: 1 }); }),
                  t(function () { Object.assign(sa, { length: 0 }); }), sa.length,
                  t(function () { Object.assign(pa, { length: -1 }); })];
         var partial = Object.defineProperty({}, 'b', { value: 0, writable: false, enumerable: true, configurable: true });
         r.push(t(function () { Object.assign(partial, { a: 1, b: 2, c: 3 }); }), keysOf(partial));
         var sink = {};
         try { Object.assign(sink, { a: 1, get b() { throw new RangeError('x'); }, c: 3 }); r.push('no'); }
         catch (e) { r.push(e.name, keysOf(sink)); }
         return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let with = |name: &str, n: i32| plain(space, &scope, &[(name, n)]);
            let read_only = object(space, &scope, None);
            space
                .define_own_property(read_only, &key("x"), &data_with(1, false, true, true))
                .unwrap();
            let getter = function(space, &scope, callback(|_, _| Ok(num(1))));
            let getter_only = object(space, &scope, None);
            space.define_own_property(getter_only, &key("x"), &accessor(Some(getter), None)).unwrap();
            let frozen = plain(space, &scope, &[("x", 2)]);
            space.freeze(frozen).unwrap();
            let frozen_empty = object(space, &scope, None);
            space.freeze(frozen_empty).unwrap();
            let closed = object(space, &scope, None);
            space.prevent_extensions(closed).unwrap();
            let readonly_length = array(space, &scope, 0);
            fill(space, readonly_length, 1);
            space
                .define_own_property(readonly_length, &key("length"), &Descriptor::data(None, Some(false), None, None))
                .unwrap();
            let closed_array = array(space, &scope, 0);
            fill(space, closed_array, 1);
            space.prevent_extensions(closed_array).unwrap();
            let sealed_middle = array(space, &scope, 0);
            fill(space, sealed_middle, 3);
            seal(space, sealed_middle, 1);
            let plain_array = array(space, &scope, 0);
            fill(space, plain_array, 2);
            let mut r = vec![
                outcome(space.assign(read_only, &[with("x", 2)])),
                outcome(space.assign(getter_only, &[with("x", 2)])),
                outcome(space.assign(frozen, &[with("x", 2)])),
                outcome(space.assign(frozen_empty, &[with("y", 1)])),
                outcome(space.assign(closed, &[with("y", 1)])),
                outcome(space.assign(readonly_length, &[with("5", 1)])),
                outcome(space.assign(readonly_length, &[with("length", 0)])),
                outcome(space.assign(readonly_length, &[with("0", 9)])),
                outcome(space.assign(closed_array, &[with("3", 1)])),
                outcome(space.assign(closed_array, &[with("name", 1)])),
                outcome(space.assign(sealed_middle, &[with("length", 0)])),
                length_of(space, sealed_middle),
                outcome(space.assign(plain_array, &[with("length", -1)])),
            ];
            let partial = object(space, &scope, None);
            space.define_own_property(partial, &key("b"), &data_with(0, false, true, true)).unwrap();
            let source = plain(space, &scope, &[("a", 1), ("b", 2), ("c", 3)]);
            r.push(outcome(space.assign(partial, &[source])));
            r.push(keys_of(&space.own_keys(partial).unwrap()));
            let thrower = function(
                space,
                &scope,
                callback(|space, _| {
                    let error = space.new_object(None)?;
                    Err(space.throw(error))
                }),
            );
            let throwing = plain(space, &scope, &[("a", 1)]);
            space.define_own_property(throwing, &key("b"), &accessor(Some(thrower), None)).unwrap();
            put(space, throwing, "c", num(3));
            let sink = object(space, &scope, None);
            match space.assign(sink, &[throwing]) {
                Err(ObjError::Thrown(token)) => {
                    drop(space.vm().catch(token).unwrap());
                    r.push("RangeError".into());
                    r.push(keys_of(&space.own_keys(sink).unwrap()));
                }
                other => panic!("the getter must throw, got {other:?}"),
            }
            r.join(",")
        },
    ),
    (
        "assign-array",
        "var arr = [0, 1, 2]; Object.assign(arr, { 5: 7, length: 2 });
         var r = [arr.length, keysOf(arr)];
         var into = Object.assign([], [1, , 3]); r.push(keysOf(into), into.length);
         var over = Object.assign([1, 2, 3], [9]); r.push(over.join('+'));
         return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let arr = array(space, &scope, 0);
            fill(space, arr, 3);
            let src = plain(space, &scope, &[("5", 7), ("length", 2)]);
            space.assign(arr, &[src]).unwrap();
            let mut r = vec![length_of(space, arr), keys_of(&space.own_keys(arr).unwrap())];
            let holes = array(space, &scope, 3);
            put(space, holes, "0", num(1));
            put(space, holes, "2", num(3));
            let into = array(space, &scope, 0);
            space.assign(into, &[holes]).unwrap();
            r.push(keys_of(&space.own_keys(into).unwrap()));
            r.push(length_of(space, into));
            let over = array(space, &scope, 0);
            fill(space, over, 0);
            for (n, v) in [(0, 1), (1, 2), (2, 3)] {
                put(space, over, &n.to_string(), num(v));
            }
            let nine = array(space, &scope, 0);
            put(space, nine, "0", num(9));
            space.assign(over, &[nine]).unwrap();
            r.push(
                (0..3)
                    .map(|n| show(get(space, over, &n.to_string())))
                    .collect::<Vec<_>>()
                    .join("+"),
            );
            r.join(",")
        },
    ),
];

const GC_SCRIPT: &str = "
var holder, wv, wg, wc, tgt, wk;
(function () {
  var value = {}, captured = {};
  var getter = function () { return captured; };
  var o = {}; o.v = value;
  Object.defineProperty(o, 'g', { get: getter, enumerable: true, configurable: true });
  Object.freeze(o); holder = o;
  wv = new WeakRef(value); wg = new WeakRef(getter); wc = new WeakRef(captured);
  tgt = Object.assign({}, { get k() { var c = {}; wk = new WeakRef(c); return c; } });
})();
var st = function (w) { return w.deref() === undefined ? 'dead' : 'alive'; };
setTimeout(function () {
  fullGC();
  print('igc1=value:' + st(wv) + ',getter:' + st(wg) + ',captured:' + st(wc) + ',assigned:' + st(wk));
  holder = undefined;
  setTimeout(function () {
    fullGC();
    print('igc2=value:' + st(wv) + ',getter:' + st(wg) + ',captured:' + st(wc) + ',assigned:' + st(wk));
    tgt = undefined;
    setTimeout(function () {
      fullGC();
      print('igc3=assigned:' + st(wk));
    }, 0);
  }, 0);
}, 0);
";

fn liveness(space: &ObjectSpace, value: Value) -> &'static str {
    if alive(space, value) { "alive" } else { "dead" }
}

/// The Rust side of [`GC_SCRIPT`].
fn gc_lines() -> Vec<String> {
    let space = ObjectSpace::new();
    let (frozen, value, getter, captured, target);
    let assigned: Rc<StdCell<Option<Value>>> = Rc::default();
    {
        let scope = space.vm().scope().unwrap();
        value = object(&space, &scope, None);
        captured = object(&space, &scope, None);
        getter = space
            .new_function(callback(|_, call| Ok(call.captures[0])), vec![captured])
            .unwrap();
        scope.root(getter).unwrap();
        frozen = object(&space, &scope, None);
        put(&space, frozen, "v", value);
        space
            .define_own_property(frozen, &key("g"), &accessor(Some(getter), None))
            .unwrap();
        space.freeze(frozen).unwrap();
        let producer = function(
            &space,
            &scope,
            callback({
                let assigned = Rc::clone(&assigned);
                move |space, _| {
                    let created = space.new_object(None)?;
                    assigned.set(Some(created));
                    Ok(created)
                }
            }),
        );
        let source = object(&space, &scope, None);
        space
            .define_own_property(source, &key("k"), &accessor(Some(producer), None))
            .unwrap();
        target = object(&space, &scope, None);
        space.assign(target, &[source]).unwrap();
    }
    let holder = Strong::new(space.vm(), Some(frozen)).unwrap();
    let target_root = Strong::new(space.vm(), Some(target)).unwrap();
    let assigned = assigned.get().unwrap();
    let line = |name: &str, with_frozen: bool| {
        let mut parts = Vec::new();
        if with_frozen {
            parts.push(format!("value:{}", liveness(&space, value)));
            parts.push(format!("getter:{}", liveness(&space, getter)));
            parts.push(format!("captured:{}", liveness(&space, captured)));
        }
        parts.push(format!("assigned:{}", liveness(&space, assigned)));
        format!("{name}={}", parts.join(","))
    };
    let mut lines = Vec::new();
    collect(&space);
    lines.push(line("igc1", true));
    drop(holder);
    collect(&space);
    lines.push(line("igc2", true));
    drop(target_root);
    collect(&space);
    lines.push(line("igc3", false));
    lines
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn integrity_assign_and_enumeration_match_native_jsc() {
    let space = ObjectSpace::new();
    let mut script = String::from(PRELUDE);
    script.push_str(HEADER);
    let mut expected = Vec::new();
    for (name, body, run) in SCENARIOS {
        script.push_str(&format!(
            "print('{name}=' + (function () {{ {body} }})());\n"
        ));
        expected.push(format!("{name}={}", run(&space)));
    }
    script.push_str(GC_SCRIPT);
    expected.extend(gc_lines());

    let actual = run_native("integrity", &script);
    let actual: Vec<&str> = actual.lines().collect();
    assert_eq!(
        actual, expected,
        "native jsc (left) and ObjectSpace (right) disagree"
    );
}
