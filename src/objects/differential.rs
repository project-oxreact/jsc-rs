// SPDX-License-Identifier: BSD-3-Clause
//! Differential tests: the same scenarios run through [`ObjectSpace`] and the
//! native `jsc` shell, and the observable results are compared line by line.
//!
//! These need a native shell and therefore only run on request:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!     cargo test objects::differential -- --ignored
//! ```
//!
//! They fail loudly if `NATIVE_JSC` is unset or wrong, and the shell is killed
//! if it does not finish within [`TIMEOUT`].

use super::tests::{
    accessor, alive, callback, collect, data, function, get, key, num, object, put,
};
use super::*;
use crate::handles::Strong;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(super) const TIMEOUT: Duration = Duration::from_secs(60);

fn native_jsc() -> PathBuf {
    shell_from(std::env::var_os("NATIVE_JSC"))
}

fn shell_from(value: Option<std::ffi::OsString>) -> PathBuf {
    let path = value
        .map(PathBuf::from)
        .expect("set NATIVE_JSC to the native jsc shell");
    assert!(
        path.is_file(),
        "NATIVE_JSC does not point to a file: {}",
        path.display()
    );
    path
}

/// Runs `script` in the native shell and returns its stdout. Panics if the shell
/// fails or runs longer than [`TIMEOUT`].
pub(super) fn run_native(name: &str, script: &str) -> String {
    let dir = std::env::temp_dir();
    let stem = format!("jsc-rs-objects-{}-{name}", std::process::id());
    let (source, stdout_path, stderr_path) = (
        dir.join(format!("{stem}.js")),
        dir.join(format!("{stem}.out")),
        dir.join(format!("{stem}.err")),
    );
    std::fs::write(&source, script).expect("write jsc script");
    let mut command = Command::new(native_jsc());
    command
        .arg(&source)
        .stdin(Stdio::null())
        .stdout(Stdio::from(std::fs::File::create(&stdout_path).unwrap()))
        .stderr(Stdio::from(std::fs::File::create(&stderr_path).unwrap()));
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        command.env("LD_LIBRARY_PATH", PathBuf::from(release).join("lib"));
    }
    let mut child = command.spawn().expect("spawn native jsc");
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().expect("poll native jsc") {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let stdout = std::fs::read_to_string(&stdout_path).unwrap_or_default();
    let stderr = std::fs::read_to_string(&stderr_path).unwrap_or_default();
    for path in [&source, &stdout_path, &stderr_path] {
        let _ = std::fs::remove_file(path);
    }
    let status = status
        .unwrap_or_else(|| panic!("native jsc timed out after {TIMEOUT:?}\nstdout:\n{stdout}"));
    assert!(
        status.success(),
        "native jsc {name} failed with {status}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    stdout
}

pub(super) const PRELUDE: &str = "\
var own = function (o, k) { return Object.prototype.hasOwnProperty.call(o, k); };
var data = function (v) { return { value: v, writable: true, enumerable: true, configurable: true }; };
var j = function (a) {
  return a.map(function (v) { return v === undefined ? 'undefined' : String(v); }).join(',');
};
var keysOf = function (o) {
  return Reflect.ownKeys(o).map(function (k) { return typeof k === 'symbol' ? '@' : k; }).join(',');
};
";

pub(super) fn show(value: Value) -> String {
    if value == Value::UNDEFINED {
        "undefined".into()
    } else if value == Value::TRUE {
        "true".into()
    } else if value == Value::FALSE {
        "false".into()
    } else if value == Value::NULL {
        "null".into()
    } else if let Some(number) = value.bits().and_then(|bits| bits.as_number()) {
        if number.fract() == 0.0 && number.abs() < 1e15 {
            format!("{}", number as i64)
        } else {
            number.to_string()
        }
    } else {
        "object".into()
    }
}

pub(super) fn flag(value: bool) -> String {
    value.to_string()
}

pub(super) fn keys_of(keys: &[PropertyKey]) -> String {
    keys.iter()
        .map(|key| match key {
            PropertyKey::String(units) => String::from_utf16_lossy(units),
            PropertyKey::Symbol(_) => "@".into(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// `Reflect.defineProperty`: rejection is `false`, a bad descriptor throws.
pub(super) fn reflect_define(
    space: &ObjectSpace,
    target: Value,
    name: &str,
    descriptor: &Descriptor<Value>,
) -> String {
    match space.define_own_property(target, &key(name), descriptor) {
        Ok(()) => "true".into(),
        Err(error) if error.is_rejection() => "false".into(),
        Err(ObjError::Array(error)) => error.js_name().into(),
        Err(ObjError::Descriptor(_)) => "TypeError".into(),
        Err(other) => panic!("unexpected {other}"),
    }
}

pub(super) fn reflect_set(
    space: &ObjectSpace,
    target: Value,
    name: &str,
    value: Value,
    receiver: Value,
) -> String {
    match space.set(target, &key(name), value, receiver) {
        Ok(done) => flag(done),
        Err(ObjError::Array(error)) => error.js_name().into(),
        Err(other) => panic!("unexpected {other}"),
    }
}

pub(super) fn set_proto(space: &ObjectSpace, target: Value, proto: Option<Value>) -> String {
    flag(space.set_prototype_of(target, proto).unwrap())
}

pub(super) type Scenario = (&'static str, &'static str, fn(&ObjectSpace) -> String);

const SCENARIOS: &[Scenario] = &[
    (
        "inherit",
        "var root = Object.create(null), mid = Object.create(root), leaf = Object.create(mid);
         root.a = 1; root.b = 2; mid.b = 20;
         return j([leaf.a, leaf.b, leaf.zz, 'a' in leaf, own(leaf, 'a')]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let root = object(space, &scope, None);
            let mid = object(space, &scope, Some(root));
            let leaf = object(space, &scope, Some(mid));
            put(space, root, "a", num(1));
            put(space, root, "b", num(2));
            put(space, mid, "b", num(20));
            [
                show(get(space, leaf, "a")),
                show(get(space, leaf, "b")),
                show(get(space, leaf, "zz")),
                flag(space.has_property(leaf, &key("a")).unwrap()),
                flag(space.has_own_property(leaf, &key("a")).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "write",
        "var proto = Object.create(null), child = Object.create(proto), other = Object.create(null);
         proto.shared = 1;
         Reflect.defineProperty(proto, 'locked', { value: 5, writable: false, enumerable: true, configurable: true });
         return [Reflect.set(child, 'shared', 2), Reflect.set(child, 'locked', 9), child.shared, proto.shared,
                 own(child, 'locked'), Reflect.set(child, 'fresh', 3, other), own(other, 'fresh'),
                 'fresh' in child, Reflect.set(child, 'x', 1, 7)].join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            let child = object(space, &scope, Some(proto));
            let other = object(space, &scope, None);
            put(space, proto, "shared", num(1));
            let locked = Descriptor::data(Some(num(5)), Some(false), Some(true), Some(true));
            space.define_own_property(proto, &key("locked"), &locked).unwrap();
            [
                reflect_set(space, child, "shared", num(2), child),
                reflect_set(space, child, "locked", num(9), child),
                show(get(space, child, "shared")),
                show(get(space, proto, "shared")),
                flag(space.has_own_property(child, &key("locked")).unwrap()),
                reflect_set(space, child, "fresh", num(3), other),
                flag(space.has_own_property(other, &key("fresh")).unwrap()),
                flag(space.has_property(child, &key("fresh")).unwrap()),
                reflect_set(space, child, "x", num(1), num(7)),
            ]
            .join(",")
        },
    ),
    (
        "receiver",
        "var proto = Object.create(null), child = Object.create(proto), other = Object.create(null);
         Reflect.defineProperty(proto, 'p', {
           get: function () { return this === child ? 1 : 0; },
           set: function (v) { this.flag = this === child ? v : -1; },
           enumerable: true, configurable: true });
         return [child.p, Reflect.set(child, 'p', 5), child.flag, own(child, 'p'),
                 Reflect.get(proto, 'p', other), Reflect.get(proto, 'p', child)].join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            let child = object(space, &scope, Some(proto));
            let other = object(space, &scope, None);
            let getter = space
                .new_function(
                    callback(|_, call| Ok(num(i32::from(call.this == call.captures[0])))),
                    vec![child],
                )
                .unwrap();
            let setter = space
                .new_function(
                    callback(|space, call| {
                        let stored = if call.this == call.captures[0] { call.args[0] } else { num(-1) };
                        space.set(call.this, &key("flag"), stored, call.this)?;
                        Ok(Value::UNDEFINED)
                    }),
                    vec![child],
                )
                .unwrap();
            scope.root(getter).unwrap();
            scope.root(setter).unwrap();
            space
                .define_own_property(proto, &key("p"), &accessor(Some(getter), Some(setter)))
                .unwrap();
            [
                show(get(space, child, "p")),
                reflect_set(space, child, "p", num(5), child),
                show(get(space, child, "flag")),
                flag(space.has_own_property(child, &key("p")).unwrap()),
                show(space.get(proto, &key("p"), other).unwrap()),
                show(space.get(proto, &key("p"), child).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "cycle",
        "var a = Object.create(null), b = Object.create(a), c = Object.create(b);
         var r = [Reflect.setPrototypeOf(a, a), Reflect.setPrototypeOf(a, b), Reflect.setPrototypeOf(a, c),
                  Reflect.setPrototypeOf(b, c), Reflect.setPrototypeOf(c, a), Reflect.setPrototypeOf(a, b),
                  Reflect.setPrototypeOf(b, null), Reflect.setPrototypeOf(a, b), Reflect.setPrototypeOf(b, c),
                  Reflect.setPrototypeOf(a, null), Reflect.getPrototypeOf(a) === null];
         return r.join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let a = object(space, &scope, None);
            let b = object(space, &scope, Some(a));
            let c = object(space, &scope, Some(b));
            let mut r: Vec<String> = [
                (a, Some(a)),
                (a, Some(b)),
                (a, Some(c)),
                (b, Some(c)),
                (c, Some(a)),
                (a, Some(b)),
                (b, None),
                (a, Some(b)),
                (b, Some(c)),
                (a, None),
            ]
            .into_iter()
            .map(|(target, proto)| set_proto(space, target, proto))
            .collect();
            r.push(flag(space.get_prototype_of(a).unwrap().is_none()));
            r.join(",")
        },
    ),
    (
        "delete",
        "var t = Object.create(null);
         t.a = 0; t.b = 1; t.c = 2; t.d = 3;
         Reflect.defineProperty(t, 'sealed', { value: 9, writable: true, enumerable: true, configurable: false });
         var r = [Reflect.deleteProperty(t, 'b'), Reflect.deleteProperty(t, 'nothing'), Reflect.deleteProperty(t, 'sealed')];
         t.b = 7;
         return r.join() + '|' + keysOf(t);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let t = object(space, &scope, None);
            for (index, name) in ["a", "b", "c", "d"].into_iter().enumerate() {
                put(space, t, name, num(i32::try_from(index).unwrap()));
            }
            let sealed = Descriptor::data(Some(num(9)), Some(true), Some(true), Some(false));
            space.define_own_property(t, &key("sealed"), &sealed).unwrap();
            let r = [
                flag(space.delete(t, &key("b")).unwrap()),
                flag(space.delete(t, &key("nothing")).unwrap()),
                flag(space.delete(t, &key("sealed")).unwrap()),
            ];
            put(space, t, "b", num(7));
            format!("{}|{}", r.join(","), keys_of(&space.own_keys(t).unwrap()))
        },
    ),
    (
        "keys",
        "var proto = Object.create(null), t = Object.create(proto);
         ['b', '10', 'a', '2', '01', '1'].forEach(function (k) { t[k] = 0; });
         t[Symbol()] = 0;
         Reflect.defineProperty(t, 'hidden', { value: 0, writable: true, enumerable: false, configurable: true });
         proto.p = 0; proto.a = 0; proto['3'] = 0;
         Reflect.defineProperty(proto, 'hidden', data(0));
         var seen = []; for (var k in t) seen.push(k);
         return keysOf(t) + '|' + Object.keys(t).join() + '|' + seen.join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            let t = object(space, &scope, Some(proto));
            for name in ["b", "10", "a", "2", "01", "1"] {
                put(space, t, name, num(0));
            }
            let symbol = PropertyKey::symbol(space.new_symbol());
            space.define_own_property(t, &symbol, &data(num(0))).unwrap();
            let hidden = Descriptor::data(Some(num(0)), Some(true), Some(false), Some(true));
            space.define_own_property(t, &key("hidden"), &hidden).unwrap();
            for name in ["p", "a", "3"] {
                put(space, proto, name, num(0));
            }
            put(space, proto, "hidden", num(0));
            format!(
                "{}|{}|{}",
                keys_of(&space.own_keys(t).unwrap()),
                keys_of(&space.keys(t).unwrap()),
                keys_of(&space.for_in_keys(t).unwrap())
            )
        },
    ),
    (
        "extensible",
        "var proto = Object.create(null), other = Object.create(null), t = Object.create(proto);
         t.a = 1; Reflect.preventExtensions(t);
         return [Reflect.defineProperty(t, 'n', data(1)), Reflect.set(t, 'n', 1), Reflect.set(proto, 'viaProto', 1, t),
                 Reflect.set(t, 'a', 2), t.a, Reflect.setPrototypeOf(t, proto), Reflect.setPrototypeOf(t, other),
                 Reflect.setPrototypeOf(t, null), Reflect.deleteProperty(t, 'a'), own(t, 'a'),
                 Reflect.isExtensible(t), Reflect.isExtensible(proto), Reflect.preventExtensions(t)].join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            let other = object(space, &scope, None);
            let t = object(space, &scope, Some(proto));
            put(space, t, "a", num(1));
            space.prevent_extensions(t).unwrap();
            [
                reflect_define(space, t, "n", &data(num(1))),
                reflect_set(space, t, "n", num(1), t),
                reflect_set(space, proto, "viaProto", num(1), t),
                reflect_set(space, t, "a", num(2), t),
                show(get(space, t, "a")),
                set_proto(space, t, Some(proto)),
                set_proto(space, t, Some(other)),
                set_proto(space, t, None),
                flag(space.delete(t, &key("a")).unwrap()),
                flag(space.has_own_property(t, &key("a")).unwrap()),
                flag(space.is_extensible(t).unwrap()),
                flag(space.is_extensible(proto).unwrap()),
                flag(space.prevent_extensions(t).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "define",
        "var t = Object.create(null);
         Reflect.defineProperty(t, 'f', { value: 1, writable: false, enumerable: false, configurable: false });
         Reflect.defineProperty(t, 'n', { value: NaN, writable: false, enumerable: false, configurable: false });
         Reflect.defineProperty(t, 'z', { value: 0, writable: false, enumerable: false, configurable: false });
         var thrown; try { Reflect.defineProperty(t, 'g', { get: {} }); thrown = 'no'; }
         catch (e) { thrown = e instanceof TypeError ? 'TypeError' : 'other'; }
         return [Reflect.defineProperty(t, 'f', { value: 2 }), Reflect.defineProperty(t, 'f', { value: 1 }),
                 Reflect.defineProperty(t, 'n', { value: NaN }), Reflect.defineProperty(t, 'z', { value: -0 }),
                 Reflect.defineProperty(t, 'f', { enumerable: true }), thrown, own(t, 'g')].join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let t = object(space, &scope, None);
            let frozen = |value: Value| Descriptor::data(Some(value), Some(false), Some(false), Some(false));
            space.define_own_property(t, &key("f"), &frozen(num(1))).unwrap();
            space.define_own_property(t, &key("n"), &frozen(Value::number(f64::NAN))).unwrap();
            space.define_own_property(t, &key("z"), &frozen(num(0))).unwrap();
            let not_callable = object(space, &scope, None);
            [
                reflect_define(space, t, "f", &Descriptor::data(Some(num(2)), None, None, None)),
                reflect_define(space, t, "f", &Descriptor::data(Some(num(1)), None, None, None)),
                reflect_define(space, t, "n", &Descriptor::data(Some(Value::number(f64::NAN)), None, None, None)),
                reflect_define(space, t, "z", &Descriptor::data(Some(Value::number(-0.0)), None, None, None)),
                reflect_define(space, t, "f", &Descriptor::data(None, None, Some(true), None)),
                reflect_define(space, t, "g", &accessor(Some(not_callable), None)),
                flag(space.has_own_property(t, &key("g")).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "reentry",
        "var t = Object.create(null); t.x = 10;
         Reflect.defineProperty(t, 'self', { get: function () {
           var before = this.x; this.x = 11; Reflect.defineProperty(this, 'made', data(1));
           delete this.self; fullGC(); var after = this.x; return before * 100 + after; },
           enumerable: true, configurable: true });
         return [t.self, t.x, t.made, own(t, 'self')].join();",
        |space| {
            let scope = space.vm().scope().unwrap();
            let t = object(space, &scope, None);
            put(space, t, "x", num(10));
            let getter = function(
                space,
                &scope,
                callback(|space, call| {
                    let this = call.this;
                    let before = show(space.get(this, &key("x"), this)?).parse::<i32>().unwrap();
                    space.set(this, &key("x"), num(11), this)?;
                    space.create_data_property(this, &key("made"), num(1))?;
                    space.delete(this, &key("self"))?;
                    space.vm().collect()?;
                    let after = show(space.get(this, &key("x"), this)?).parse::<i32>().unwrap();
                    Ok(num(before * 100 + after))
                }),
            );
            space
                .define_own_property(t, &key("self"), &accessor(Some(getter), None))
                .unwrap();
            [
                show(get(space, t, "self")),
                show(get(space, t, "x")),
                show(get(space, t, "made")),
                flag(space.has_own_property(t, &key("self")).unwrap()),
            ]
            .join(",")
        },
    ),
    (
        "chaincut",
        "var proto = Object.create(null), t = Object.create(proto); proto.tail = 5;
         Reflect.defineProperty(proto, 'g', { get: function () { Reflect.setPrototypeOf(this, null); return 1; }, configurable: true });
         return j([t.g, t.tail, proto.tail]);",
        |space| {
            let scope = space.vm().scope().unwrap();
            let proto = object(space, &scope, None);
            let t = object(space, &scope, Some(proto));
            put(space, proto, "tail", num(5));
            let getter = function(
                space,
                &scope,
                callback(|space, call| {
                    space.set_prototype_of(call.this, None)?;
                    Ok(num(1))
                }),
            );
            space.define_own_property(proto, &key("g"), &accessor(Some(getter), None)).unwrap();
            [
                show(get(space, t, "g")),
                show(get(space, t, "tail")),
                show(get(space, proto, "tail")),
            ]
            .join(",")
        },
    ),
    (
        "exception",
        "var t = Object.create(null);
         Reflect.defineProperty(t, 'boom', { get: function () { throw {}; }, configurable: true });
         Reflect.defineProperty(t, 'calm', { get: function () { return 1; }, configurable: true });
         var r; try { t.boom; r = 'no'; } catch (e) { r = 'threw'; }
         return r + ',' + t.calm;",
        |space| {
            let scope = space.vm().scope().unwrap();
            let t = object(space, &scope, None);
            let thrower = function(
                space,
                &scope,
                callback(|space, _| {
                    let error = space.new_object(None)?;
                    Err(space.throw(error))
                }),
            );
            let calm = function(space, &scope, callback(|_, _| Ok(num(1))));
            space.define_own_property(t, &key("boom"), &accessor(Some(thrower), None)).unwrap();
            space.define_own_property(t, &key("calm"), &accessor(Some(calm), None)).unwrap();
            let outcome = match space.get(t, &key("boom"), t) {
                Err(ObjError::Thrown(token)) => {
                    drop(space.vm().catch(token).unwrap());
                    "threw"
                }
                other => panic!("the getter must throw, got {other:?}"),
            };
            format!("{outcome},{}", show(get(space, t, "calm")))
        },
    ),
];

const GC_SCRIPT: &str = "
var child, wp, wv, wo, wf;
(function () {
  var proto = {}, value = {}, orphan = {}, fn = function () {};
  child = Object.create(proto); child.own = value;
  Reflect.defineProperty(child, 'acc', { get: fn, configurable: true });
  wp = new WeakRef(proto); wv = new WeakRef(value); wo = new WeakRef(orphan); wf = new WeakRef(fn);
})();
var st = function (w) { return w.deref() === undefined ? 'dead' : 'alive'; };
setTimeout(function () {
  fullGC();
  print('gc1=proto:' + st(wp) + ',value:' + st(wv) + ',orphan:' + st(wo) + ',getter:' + st(wf));
  setTimeout(function () {
    delete child.own; Reflect.defineProperty(child, 'acc', { value: 1 }); fullGC();
    print('gc2=value:' + st(wv) + ',getter:' + st(wf) + ',proto:' + st(wp));
    setTimeout(function () {
      Reflect.setPrototypeOf(child, null); fullGC();
      print('gc3=proto:' + st(wp));
    }, 0);
  }, 0);
}, 0);
";

fn liveness(space: &ObjectSpace, value: Value) -> &'static str {
    if alive(space, value) { "alive" } else { "dead" }
}

/// The Rust side of [`GC_SCRIPT`]: real collections on a real [`ObjectSpace`].
fn gc_lines() -> Vec<String> {
    let space = ObjectSpace::new();
    let (child, proto, value, orphan, getter);
    {
        let scope = space.vm().scope().unwrap();
        proto = object(&space, &scope, None);
        value = object(&space, &scope, None);
        orphan = object(&space, &scope, None);
        getter = function(&space, &scope, callback(|_, _| Ok(Value::UNDEFINED)));
        child = object(&space, &scope, Some(proto));
        put(&space, child, "own", value);
        space
            .define_own_property(child, &key("acc"), &accessor(Some(getter), None))
            .unwrap();
    }
    let _hold = Strong::new(space.vm(), Some(child)).unwrap();
    let mut lines = Vec::new();
    collect(&space);
    lines.push(format!(
        "gc1=proto:{},value:{},orphan:{},getter:{}",
        liveness(&space, proto),
        liveness(&space, value),
        liveness(&space, orphan),
        liveness(&space, getter)
    ));
    assert!(space.delete(child, &key("own")).unwrap());
    space
        .define_own_property(child, &key("acc"), &data(num(1)))
        .unwrap();
    collect(&space);
    lines.push(format!(
        "gc2=value:{},getter:{},proto:{}",
        liveness(&space, value),
        liveness(&space, getter),
        liveness(&space, proto)
    ));
    assert!(space.set_prototype_of(child, None).unwrap());
    collect(&space);
    lines.push(format!("gc3=proto:{}", liveness(&space, proto)));
    lines
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn ordinary_object_semantics_match_native_jsc() {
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

    let actual = run_native("semantics", &script);
    let actual: Vec<&str> = actual.lines().collect();
    assert_eq!(
        actual, expected,
        "native jsc (left) and ObjectSpace (right) disagree"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn runaway_callback_recursion_is_a_range_error_natively_and_an_error_here() {
    // jsc reports unbounded accessor recursion as a RangeError rather than
    // crashing; ObjectSpace reports StackOverflow instead of overflowing.
    let output = run_native(
        "recursion",
        "var t = Object.create(null);
         Reflect.defineProperty(t, 'loop', { get: function () { return this.loop; }, configurable: true });
         try { t.loop; print('no error'); } catch (e) { print(e instanceof RangeError ? 'RangeError' : 'other'); }",
    );
    assert_eq!(output.trim(), "RangeError");

    let space = ObjectSpace::with_max_call_depth(32);
    let scope = space.vm().scope().unwrap();
    let t = object(&space, &scope, None);
    let getter = function(
        &space,
        &scope,
        callback(|space, call| space.get(call.this, &key("loop"), call.this)),
    );
    space
        .define_own_property(t, &key("loop"), &accessor(Some(getter), None))
        .unwrap();
    assert_eq!(space.get(t, &key("loop"), t), Err(ObjError::StackOverflow));
}

#[test]
#[should_panic(expected = "set NATIVE_JSC")]
fn an_unset_shell_is_an_error_not_a_skip() {
    shell_from(None);
}

#[test]
#[should_panic(expected = "does not point to a file")]
fn a_missing_shell_is_an_error_not_a_skip() {
    shell_from(Some(
        std::env::temp_dir()
            .join("jsc-rs-objects-no-such-shell")
            .into(),
    ));
}
