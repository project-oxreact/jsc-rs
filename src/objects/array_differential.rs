// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests for array exotic objects: the same scenarios run through
//! [`ObjectSpace`] and the native `jsc` shell, and the observable results are
//! compared line by line. See `differential.rs` for how to run them.

use super::differential::{
    PRELUDE, Scenario, flag, keys_of, reflect_define, reflect_set, run_native, show,
};
use super::tests::{
    accessor, alive, callback, collect, data, function, get, key, num, object, put,
};
use super::*;
use crate::handles::{Scope, Strong};
use crate::property::Property;

/// A new array with no prototype. `Array.prototype` has no enumerable or
/// indexed properties, so a script array behaves the same for these scenarios.
pub(super) fn array(space: &ObjectSpace, scope: &Scope<'_, Object>, length: u32) -> Value {
    let value = space.new_array(None, length).unwrap();
    scope.root(value).unwrap().value()
}

pub(super) fn index(n: u32) -> PropertyKey {
    PropertyKey::from(n.to_string())
}

pub(super) fn length_of(space: &ObjectSpace, array: Value) -> String {
    space.array_length(array).unwrap().unwrap().to_string()
}

/// `JSON.stringify(Object.getOwnPropertyDescriptor(o, k))` for data properties.
pub(super) fn describe(space: &ObjectSpace, target: Value, name: &PropertyKey) -> String {
    match space.get_own_property(target, name).unwrap() {
        Some(Property::Data {
            value,
            writable,
            enumerable,
            configurable,
        }) => format!(
            "{{\"value\":{},\"writable\":{writable},\"enumerable\":{enumerable},\"configurable\":{configurable}}}",
            show(value)
        ),
        Some(Property::Accessor { .. }) => "accessor".into(),
        None => "undefined".into(),
    }
}

pub(super) fn seal(space: &ObjectSpace, target: Value, at: u32) {
    space
        .define_own_property(target, &index(at), &Descriptor::generic(None, Some(false)))
        .unwrap();
}

fn define_length(space: &ObjectSpace, target: Value, descriptor: &Descriptor<Value>) -> String {
    reflect_define(space, target, "length", descriptor)
}

pub(super) fn value_only(value: Value) -> Descriptor<Value> {
    Descriptor::data(Some(value), None, None, None)
}

pub(super) fn fill(space: &ObjectSpace, target: Value, count: i32) {
    for n in 0..count {
        put(space, target, &n.to_string(), num(n));
    }
}

const SCENARIOS: &[Scenario] = &[
    (
        "arr-basic",
        "var a = []; a[0] = 10; a[3] = undefined;
         var r = [a.length, own(a, 1), own(a, 3), a[1], keysOf(a)];
         r.push(Reflect.set(a, 6, 1), a.length, Reflect.set(a, 0, 11), a[0], a.length,
                JSON.stringify(Object.getOwnPropertyDescriptor(a, 'length')));
         return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            put(space, a, "0", num(10));
            put(space, a, "3", Value::UNDEFINED);
            let mut r = vec![
                length_of(space, a),
                flag(space.has_own_property(a, &index(1)).unwrap()),
                flag(space.has_own_property(a, &index(3)).unwrap()),
                show(get(space, a, "1")),
                keys_of(&space.own_keys(a).unwrap()),
            ];
            r.push(reflect_set(space, a, "6", num(1), a));
            r.push(length_of(space, a));
            r.push(reflect_set(space, a, "0", num(11), a));
            r.push(show(get(space, a, "0")));
            r.push(length_of(space, a));
            r.push(describe(space, a, &key("length")));
            r.join(",")
        },
    ),
    (
        "arr-maxindex",
        "var a = []; a[4294967294] = 1; var r = [a.length];
         a[4294967295] = 2; a['01'] = 3; a['-0'] = 4; a['1.5'] = 5;
         r.push(a.length, keysOf(a)); Reflect.set(a, 'length', 0); r.push(keysOf(a));
         return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            put(space, a, "4294967294", num(1));
            let mut r = vec![length_of(space, a)];
            for name in ["4294967295", "01", "-0", "1.5"] {
                put(space, a, name, num(2));
            }
            r.push(length_of(space, a));
            r.push(keys_of(&space.own_keys(a).unwrap()));
            reflect_set(space, a, "length", num(0), a);
            r.push(keys_of(&space.own_keys(a).unwrap()));
            r.join(",")
        },
    ),
    (
        "arr-shrink",
        "var a = [0, 1, 2, 3, 4, 5]; a.extra = 99;
         return j([Reflect.set(a, 'length', 3), a.length, keysOf(a), a.extra,
                   Reflect.set(a, 'length', 5), a.length, own(a, 4), Reflect.set(a, 'length', 5),
                   Reflect.set(a, 'length', null), a.length, Reflect.set(a, 'length', true), a.length]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 6);
            put(space, a, "extra", num(99));
            let mut r = vec![reflect_set(space, a, "length", num(3), a)];
            r.push(length_of(space, a));
            r.push(keys_of(&space.own_keys(a).unwrap()));
            r.push(show(get(space, a, "extra")));
            r.push(reflect_set(space, a, "length", num(5), a));
            r.push(length_of(space, a));
            r.push(flag(space.has_own_property(a, &index(4)).unwrap()));
            r.push(reflect_set(space, a, "length", num(5), a));
            r.push(reflect_set(space, a, "length", Value::NULL, a));
            r.push(length_of(space, a));
            r.push(reflect_set(space, a, "length", Value::TRUE, a));
            r.push(length_of(space, a));
            r.join(",")
        },
    ),
    (
        "arr-badlen",
        "var a = [1, 2], out = [];
         [-1, 1.5, NaN, 4294967296, Infinity, undefined].forEach(function (v) {
           var x, y;
           try { x = String(Reflect.defineProperty(a, 'length', { value: v })); } catch (e) { x = e.name; }
           try { y = String(Reflect.set(a, 'length', v)); } catch (e) { y = e.name; }
           out.push(x + '/' + y);
         });
         out.push(a.length);
         return out.join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 2);
            let mut out: Vec<String> = [
                num(-1),
                Value::number(1.5),
                Value::number(f64::NAN),
                Value::number(4_294_967_296.0),
                Value::number(f64::INFINITY),
                Value::UNDEFINED,
            ]
            .into_iter()
            .map(|bad| {
                format!(
                    "{}/{}",
                    define_length(space, a, &value_only(bad)),
                    reflect_set(space, a, "length", bad, a)
                )
            })
            .collect();
            out.push(length_of(space, a));
            out.join(",")
        },
    ),
    (
        "arr-partial",
        "var a = [0, 1, 2, 3, 4]; Object.defineProperty(a, 2, { configurable: false });
         var r = [Reflect.set(a, 'length', 0), a.length, keysOf(a),
                  Reflect.defineProperty(a, 'length', { value: 0 }), a.length,
                  Reflect.defineProperty(a, 'length', { value: 0, writable: false }), a.length,
                  JSON.stringify(Object.getOwnPropertyDescriptor(a, 'length')), Reflect.set(a, 'length', 0)];
         var b = [0, 1, 2, 3, 4]; Object.defineProperty(b, 1, { configurable: false });
         r.push(Reflect.set(b, 'length', 3), b.length, Reflect.set(b, 'length', 2), b.length,
                Reflect.set(b, 'length', 1), b.length);
         return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 5);
            seal(space, a, 2);
            let mut r = vec![reflect_set(space, a, "length", num(0), a)];
            r.push(length_of(space, a));
            r.push(keys_of(&space.own_keys(a).unwrap()));
            r.push(define_length(space, a, &value_only(num(0))));
            r.push(length_of(space, a));
            r.push(define_length(
                space,
                a,
                &Descriptor::data(Some(num(0)), Some(false), None, None),
            ));
            r.push(length_of(space, a));
            r.push(describe(space, a, &key("length")));
            r.push(reflect_set(space, a, "length", num(0), a));
            let b = array(space, &scope, 0);
            fill(space, b, 5);
            seal(space, b, 1);
            for target in [3, 2, 1] {
                r.push(reflect_set(space, b, "length", num(target), b));
                r.push(length_of(space, b));
            }
            r.join(",")
        },
    ),
    (
        "arr-readonly-length",
        "var c = [1]; Object.defineProperty(c, 'length', { writable: false });
         return j([Reflect.defineProperty(c, 'length', { value: 1 }), Reflect.defineProperty(c, 'length', { value: 2 }),
                   Reflect.defineProperty(c, 'length', { writable: true }), Reflect.defineProperty(c, 5, { value: 1 }),
                   Reflect.set(c, 3, 1), Reflect.set(c, 0, 9), c[0], c.length, Reflect.deleteProperty(c, 0), c.length,
                   own(c, 0), Reflect.set(c, 'length', 1), Reflect.set(c, 'length', 0)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let c = array(space, &scope, 0);
            fill(space, c, 1);
            space
                .define_own_property(c, &key("length"), &Descriptor::data(None, Some(false), None, None))
                .unwrap();
            [
                define_length(space, c, &value_only(num(1))),
                define_length(space, c, &value_only(num(2))),
                define_length(space, c, &Descriptor::data(None, Some(true), None, None)),
                reflect_define(space, c, "5", &value_only(num(1))),
                reflect_set(space, c, "3", num(1), c),
                reflect_set(space, c, "0", num(9), c),
                show(get(space, c, "0")),
                length_of(space, c),
                flag(space.delete(c, &index(0)).unwrap()),
                length_of(space, c),
                flag(space.has_own_property(c, &index(0)).unwrap()),
                reflect_set(space, c, "length", num(1), c),
                reflect_set(space, c, "length", num(0), c),
            ]
            .join(",")
        },
    ),
    (
        "arr-length-desc",
        "var a = [1, 2, 3];
         function t(d) { try { return String(Reflect.defineProperty(a, 'length', d)); } catch (e) { return e.name; } }
         var g = function () {};
         return j([t({ configurable: true }), t({ value: 3, enumerable: true }), t({ get: g }),
                   t({ get: g, configurable: true }), t({ get: g, enumerable: true }),
                   t({ value: 3, writable: true, enumerable: false, configurable: false }),
                   Reflect.deleteProperty(a, 'length'), a.length, t({ value: -1, configurable: true }), t({}),
                   JSON.stringify(Object.getOwnPropertyDescriptor(a, 'length'))]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 3);
            let g = function(space, &scope, callback(|_, _| Ok(Value::UNDEFINED)));
            [
                define_length(space, a, &Descriptor::data(None, None, None, Some(true))),
                define_length(space, a, &Descriptor::data(Some(num(3)), None, Some(true), None)),
                define_length(space, a, &Descriptor::accessor(Some(g), None, None, None)),
                define_length(space, a, &Descriptor::accessor(Some(g), None, None, Some(true))),
                define_length(space, a, &Descriptor::accessor(Some(g), None, Some(true), None)),
                define_length(
                    space,
                    a,
                    &Descriptor::data(Some(num(3)), Some(true), Some(false), Some(false)),
                ),
                flag(space.delete(a, &key("length")).unwrap()),
                length_of(space, a),
                define_length(
                    space,
                    a,
                    &Descriptor::data(Some(num(-1)), None, None, Some(true)),
                ),
                define_length(space, a, &Descriptor::empty()),
                describe(space, a, &key("length")),
            ]
            .join(",")
        },
    ),
    (
        "arr-elements",
        "var a = []; Reflect.defineProperty(a, 0, { value: 1, writable: false, enumerable: false, configurable: false });
         return j([JSON.stringify(Object.getOwnPropertyDescriptor(a, 0)), Reflect.defineProperty(a, 0, { value: 1 }),
                   Reflect.defineProperty(a, 0, data(2)), Reflect.defineProperty(a, 0, { value: 2 }),
                   Reflect.set(a, 0, 3), Reflect.deleteProperty(a, 0), a[0], a.length,
                   Reflect.defineProperty(a, 9, { value: 5 }), JSON.stringify(Object.getOwnPropertyDescriptor(a, 9)),
                   a.length, keysOf(a), Object.keys(a).length]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            let frozen = Descriptor::data(Some(num(1)), Some(false), Some(false), Some(false));
            space.define_own_property(a, &index(0), &frozen).unwrap();
            [
                describe(space, a, &index(0)),
                reflect_define(space, a, "0", &value_only(num(1))),
                reflect_define(space, a, "0", &data(num(2))),
                reflect_define(space, a, "0", &value_only(num(2))),
                reflect_set(space, a, "0", num(3), a),
                flag(space.delete(a, &index(0)).unwrap()),
                show(get(space, a, "0")),
                length_of(space, a),
                reflect_define(space, a, "9", &value_only(num(5))),
                describe(space, a, &index(9)),
                length_of(space, a),
                keys_of(&space.own_keys(a).unwrap()),
                space.keys(a).unwrap().len().to_string(),
            ]
            .join(",")
        },
    ),
    (
        "arr-accessor",
        "var a = [], stored = 0;
         var g = function () { return stored; }, s = function (v) { stored = v; }, o = function () { return -1; };
         Reflect.defineProperty(a, 2, { get: g, set: s, enumerable: true, configurable: false });
         return j([a.length, a[2], Reflect.set(a, 2, 7), a[2], a.length, Reflect.deleteProperty(a, 2),
                   Reflect.defineProperty(a, 2, { get: o, set: s, enumerable: true, configurable: true }),
                   Reflect.defineProperty(a, 2, { get: o }), Reflect.defineProperty(a, 2, { value: 1 }),
                   Reflect.defineProperty(a, 2, { get: g, set: s }), Object.keys(a).join('+')]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            let stored = Rc::new(StdCell::new(0));
            let g = function(space, &scope, callback({
                let stored = Rc::clone(&stored);
                move |_, _| Ok(num(stored.get()))
            }));
            let s = function(space, &scope, callback({
                let stored = Rc::clone(&stored);
                move |_, call| {
                    stored.set(call.args[0].bits().unwrap().as_i32().unwrap());
                    Ok(Value::UNDEFINED)
                }
            }));
            let o = function(space, &scope, callback(|_, _| Ok(num(-1))));
            space
                .define_own_property(
                    a,
                    &index(2),
                    &Descriptor::accessor(Some(g), Some(s), Some(true), Some(false)),
                )
                .unwrap();
            [
                length_of(space, a),
                show(get(space, a, "2")),
                reflect_set(space, a, "2", num(7), a),
                show(get(space, a, "2")),
                length_of(space, a),
                flag(space.delete(a, &index(2)).unwrap()),
                reflect_define(space, a, "2", &accessor(Some(o), Some(s))),
                reflect_define(space, a, "2", &Descriptor::accessor(Some(o), None, None, None)),
                reflect_define(space, a, "2", &value_only(num(1))),
                reflect_define(space, a, "2", &Descriptor::accessor(Some(g), Some(s), None, None)),
                keys_of(&space.keys(a).unwrap()).replace(',', "+"),
            ]
            .join(",")
        },
    ),
    (
        "arr-extensible",
        "var a = [0, 1, 2]; Reflect.preventExtensions(a);
         return j([Reflect.set(a, 3, 3), Reflect.defineProperty(a, 5, { value: 1 }), Reflect.set(a, 'name', 3),
                   Reflect.set(a, 0, 7), Reflect.defineProperty(a, 'length', { value: 10 }), a.length,
                   Reflect.set(a, 'length', 1), keysOf(a)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 3);
            space.prevent_extensions(a).unwrap();
            [
                reflect_set(space, a, "3", num(3), a),
                reflect_define(space, a, "5", &value_only(num(1))),
                reflect_set(space, a, "name", num(3), a),
                reflect_set(space, a, "0", num(7), a),
                define_length(space, a, &value_only(num(10))),
                length_of(space, a),
                reflect_set(space, a, "length", num(1), a),
                keys_of(&space.own_keys(a).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "arr-proto",
        "var proto = Object.create(null); proto[1] = 100;
         Reflect.defineProperty(proto, 2, { value: 200, writable: false, enumerable: true, configurable: true });
         var a = new Array(4); Object.setPrototypeOf(a, proto);
         var pa = new Array(5), b = []; Object.setPrototypeOf(b, pa);
         return j([a[1], 1 in a, own(a, 1), Reflect.set(a, 1, 1), proto[1], Reflect.set(a, 2, 1), own(a, 2),
                   a.length, b[3], b.length, pa.length]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            put(space, proto, "1", num(100));
            let locked = Descriptor::data(Some(num(200)), Some(false), Some(true), Some(true));
            space.define_own_property(proto, &index(2), &locked).unwrap();
            let a = space.new_array(Some(proto), 4).unwrap();
            scope.root(a).unwrap();
            let pa = array(space, &scope, 5);
            let b = space.new_array(Some(pa), 0).unwrap();
            scope.root(b).unwrap();
            [
                show(get(space, a, "1")),
                flag(space.has_property(a, &index(1)).unwrap()),
                flag(space.has_own_property(a, &index(1)).unwrap()),
                reflect_set(space, a, "1", num(1), a),
                show(get(space, proto, "1")),
                reflect_set(space, a, "2", num(1), a),
                flag(space.has_own_property(a, &index(2)).unwrap()),
                length_of(space, a),
                show(get(space, b, "3")),
                length_of(space, b),
                length_of(space, pa),
            ]
            .join(",")
        },
    ),
    (
        "arr-order",
        "var proto = Object.create(null), a = []; Object.setPrototypeOf(a, proto);
         a.foo = 0; a[Symbol()] = 0; a[10] = 0; a.bar = 0; a[2] = 0; proto.inherited = 0;
         var seen = []; for (var k in a) seen.push(k);
         var r = [keysOf(a), Object.keys(a).join('+'), seen.join('+')];
         delete a.foo; r.push(keysOf(a)); return j(r);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            let a = space.new_array(Some(proto), 0).unwrap();
            scope.root(a).unwrap();
            put(space, a, "foo", num(0));
            let symbol = PropertyKey::symbol(space.new_symbol());
            space.define_own_property(a, &symbol, &data(num(0))).unwrap();
            put(space, a, "10", num(0));
            put(space, a, "bar", num(0));
            put(space, a, "2", num(0));
            put(space, proto, "inherited", num(0));
            let mut r = vec![
                keys_of(&space.own_keys(a).unwrap()),
                keys_of(&space.keys(a).unwrap()).replace(',', "+"),
                keys_of(&space.for_in_keys(a).unwrap()).replace(',', "+"),
            ];
            space.delete(a, &key("foo")).unwrap();
            r.push(keys_of(&space.own_keys(a).unwrap()));
            r.join(",")
        },
    ),
    (
        "arr-reentry",
        "var a = [0, 1, 2, 3];
         Reflect.defineProperty(a, 3, { get: function () {
           Reflect.set(this, 'length', 1); fullGC(); var remaining = this.length;
           Reflect.defineProperty(this, 8, data(8)); return remaining * 100 + this.length; }, configurable: true });
         Reflect.set(a, 'length', 4);
         return j([a[3], a.length, keysOf(a)]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = array(space, &scope, 0);
            fill(space, a, 4);
            let getter = function(
                space,
                &scope,
                callback(|space, call| {
                    space.set(call.this, &key("length"), num(1), call.this)?;
                    space.vm().collect()?;
                    let remaining = i32::try_from(space.array_length(call.this)?.unwrap()).unwrap();
                    space.create_data_property(call.this, &index(8), num(8))?;
                    let after = i32::try_from(space.array_length(call.this)?.unwrap()).unwrap();
                    Ok(num(remaining * 100 + after))
                }),
            );
            space
                .define_own_property(a, &index(3), &accessor(Some(getter), None))
                .unwrap();
            reflect_set(space, a, "length", num(4), a);
            [
                show(get(space, a, "3")),
                length_of(space, a),
                keys_of(&space.own_keys(a).unwrap()),
            ]
            .join(",")
        },
    ),
];

const GC_SCRIPT: &str = "
var arr, wf, wl, wg, wc;
(function () {
  var first = {}, last = {}, captured = {};
  var getter = function () { return captured; };
  arr = [];
  arr[0] = first; arr[100000] = last;
  Reflect.defineProperty(arr, 5, { get: getter, configurable: true });
  wf = new WeakRef(first); wl = new WeakRef(last); wg = new WeakRef(getter); wc = new WeakRef(captured);
})();
var st = function (w) { return w.deref() === undefined ? 'dead' : 'alive'; };
setTimeout(function () {
  fullGC();
  print('agc1=first:' + st(wf) + ',last:' + st(wl) + ',getter:' + st(wg) + ',captured:' + st(wc));
  setTimeout(function () {
    delete arr[0]; fullGC();
    print('agc2=first:' + st(wf) + ',last:' + st(wl));
    setTimeout(function () {
      Reflect.set(arr, 100000, {}); fullGC();
      print('agc3=last:' + st(wl));
      setTimeout(function () {
        Reflect.set(arr, 'length', 2); fullGC();
        print('agc4=getter:' + st(wg) + ',captured:' + st(wc) + ',length:' + arr.length);
      }, 0);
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
            .define_own_property(
                target,
                &index(5),
                &Descriptor::accessor(Some(getter), None, None, Some(true)),
            )
            .unwrap();
    }
    let _hold = Strong::new(space.vm(), Some(target)).unwrap();
    let mut lines = Vec::new();
    collect(&space);
    lines.push(format!(
        "agc1=first:{},last:{},getter:{},captured:{}",
        liveness(&space, first),
        liveness(&space, last),
        liveness(&space, getter),
        liveness(&space, captured)
    ));
    assert!(space.delete(target, &index(0)).unwrap());
    collect(&space);
    lines.push(format!(
        "agc2=first:{},last:{}",
        liveness(&space, first),
        liveness(&space, last)
    ));
    let replacement = space.new_object(None).unwrap();
    assert!(
        space
            .set(target, &index(100_000), replacement, target)
            .unwrap()
    );
    collect(&space);
    lines.push(format!("agc3=last:{}", liveness(&space, last)));
    assert!(space.set(target, &key("length"), num(2), target).unwrap());
    collect(&space);
    lines.push(format!(
        "agc4=getter:{},captured:{},length:{}",
        liveness(&space, getter),
        liveness(&space, captured),
        length_of(&space, target)
    ));
    lines
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn array_exotic_semantics_match_native_jsc() {
    let space = ObjectSpace::new();
    let mut script = String::from(PRELUDE);
    let mut expected = Vec::new();
    for (name, body, run) in SCENARIOS {
        script.push_str(&format!(
            "print('{name}=' + (function () {{ {body} }})());\n"
        ));
        expected.push(format!("{name}={}", run(&space)));
    }
    script.push_str(GC_SCRIPT);
    expected.extend(gc_lines());

    let actual = run_native("arrays", &script);
    let actual: Vec<&str> = actual.lines().collect();
    assert_eq!(
        actual, expected,
        "native jsc (left) and ObjectSpace (right) disagree"
    );
}
