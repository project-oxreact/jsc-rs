// SPDX-License-Identifier: BSD-3-Clause
//! `Object.defineProperties` through proxies. The own-key snapshot keeps
//! string and symbol identity and order, each key asks the property-list
//! descriptor once before its value is read, non-enumerable keys are skipped,
//! and definitions on a proxy target go through its defineProperty trap one
//! key at a time. Thrown traps end the call at the point they occur.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + String(f())); } catch (e) { print(label + ":" + e.name + "|" + e.message); } }

show("upstream-order", function () {
    var log = [];
    var target = new Proxy({}, { defineProperty(t, key) { log.push(typeof key + ":" + String(key)); return true; } });
    var s1 = Symbol(), s2 = Symbol.for("during");
    var keys = [1, "before", s1, "during", s2, Symbol.iterator, 2, "after", 3, true, {}, false];
    var descs = {};
    for (var k of keys)
        descs[k] = { configurable: true, value: 0 };
    Object.defineProperties(target, descs);
    return log.join(",");
});

show("property-proxy", function () {
    var counts = { own: 0, desc: 0, get: 0, define: 0 };
    var s = Symbol("s");
    var keys = ["a", "b", s];
    var props = new Proxy({ a: { value: 1 }, b: { value: 2 } }, {
        ownKeys() { counts.own++; return keys; },
        getOwnPropertyDescriptor(t, k) {
            counts.desc++;
            return k === s ? { enumerable: true, configurable: true } : { enumerable: k !== "b", configurable: true, value: 0 };
        },
        get(t, k) { counts.get++; return k === s ? { value: 3 } : t[k]; }
    });
    var log = [];
    var target = new Proxy({}, { defineProperty(t, k) { counts.define++; log.push(typeof k + ":" + String(k)); return true; } });
    Object.defineProperties(target, props);
    return [counts.own, counts.desc, counts.get, counts.define, log.join(",")].join("|");
});

show("symbol-identity", function () {
    var s1 = Symbol("one"), s2 = Symbol.for("two");
    var seen = [], defined = [];
    var props = new Proxy({}, {
        ownKeys() { return [s2, "x", s1]; },
        getOwnPropertyDescriptor() { return { enumerable: true, configurable: true }; },
        get(t, k) { seen.push(k === s1 ? "s1" : k === s2 ? "s2" : k); return { value: 1 }; }
    });
    var target = new Proxy({}, { defineProperty(t, k) { defined.push(k === s1 ? "s1" : k === s2 ? "s2" : k); return true; } });
    Object.defineProperties(target, props);
    return seen.join(",") + "|" + defined.join(",");
});

show("non-enumerable", function () {
    var gets = [], defined = [];
    var props = new Proxy({}, {
        ownKeys() { return ["x", "y"]; },
        getOwnPropertyDescriptor(t, k) { return { enumerable: k === "y", configurable: true }; },
        get(t, k) { gets.push(k); return { value: 1 }; }
    });
    var target = new Proxy({}, { defineProperty(t, k) { defined.push(k); return true; } });
    Object.defineProperties(target, props);
    return gets.join(",") + "|" + defined.join(",");
});

show("mutation-between-keys", function () {
    var source = { a: { value: 1 }, b: { value: 2 }, c: { value: 3 } };
    var props = new Proxy(source, {
        ownKeys(t) { return Reflect.ownKeys(t); },
        getOwnPropertyDescriptor(t, k) { return Reflect.getOwnPropertyDescriptor(t, k); },
        get(t, k) { if (k === "a") delete t.c; return t[k]; }
    });
    var defined = [];
    var target = new Proxy({}, { defineProperty(t, k) { defined.push(k); return true; } });
    Object.defineProperties(target, props);
    return defined.join(",");
});

show("ownkeys-throw", function () {
    var props = new Proxy({}, { ownKeys() { throw new SyntaxError("own"); } });
    Object.defineProperties({}, props);
});
show("descriptor-throw", function () {
    var props = new Proxy({}, { ownKeys() { return ["a"]; }, getOwnPropertyDescriptor() { throw new RangeError("desc"); } });
    Object.defineProperties({}, props);
});
show("get-throw", function () {
    var props = new Proxy({}, {
        ownKeys() { return ["a"]; },
        getOwnPropertyDescriptor() { return { enumerable: true, configurable: true }; },
        get() { throw new EvalError("get"); }
    });
    Object.defineProperties({}, props);
});
show("define-throw", function () {
    var target = new Proxy({}, { defineProperty() { throw new URIError("def"); } });
    Object.defineProperties(target, { a: { value: 1 } });
});
show("define-false", function () {
    var target = new Proxy({}, { defineProperty() { return false; } });
    Object.defineProperties(target, { a: { value: 1 } });
    return "ok";
});

show("nested-properties", function () {
    var s = Symbol("n");
    var inner = new Proxy({}, {
        ownKeys() { return ["a", s]; },
        getOwnPropertyDescriptor() { return { enumerable: true, configurable: true }; },
        get(t, k) { return { value: 1 }; }
    });
    var outer = new Proxy(inner, {});
    var log = [];
    var target = new Proxy({}, { defineProperty(t, k) { log.push(String(k)); return true; } });
    Object.defineProperties(target, outer);
    return log.join(",");
});
show("nested-target", function () {
    var inner = new Proxy({}, { defineProperty() { return true; } });
    var outer = new Proxy(inner, {});
    Object.defineProperties(outer, { a: { value: 1 }, b: { value: 2 } });
    return "ok";
});
show("revoked-properties", function () {
    var r = Proxy.revocable({}, {}); r.revoke();
    Object.defineProperties({}, r.proxy);
});
show("revoked-target", function () {
    var r = Proxy.revocable({}, {}); r.revoke();
    Object.defineProperties(r.proxy, { a: { value: 1 } });
});
"#;

const EXPECTED: &str = "\
upstream-order:string:1,string:2,string:3,string:before,string:during,string:after,string:true,string:[object Object],string:false,symbol:Symbol(),symbol:Symbol(during),symbol:Symbol(Symbol.iterator)
property-proxy:1|3|2|2|string:a,symbol:Symbol(s)
symbol-identity:s2,x,s1|s2,x,s1
non-enumerable:y|y
mutation-between-keys:a,b
ownkeys-throw:SyntaxError|own
descriptor-throw:RangeError|desc
get-throw:EvalError|get
define-throw:URIError|def
define-false:TypeError|Proxy's 'defineProperty' trap returned falsy value for property 'a'
nested-properties:a,Symbol(n)
nested-target:ok
revoked-properties:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
revoked-target:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
";

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&std::path::Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run defineProperties shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn proxy_define_properties_preserves_keys_and_traps() {
    let output = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("rust proxy defineProperties", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn proxy_define_properties_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, SCRIPT);
    assert_success("native proxy defineProperties", &expected);
    assert_success("rust proxy defineProperties", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_symbol_enumeration_order_matches_native() {
    let path = PathBuf::from(std::env::var_os("WEBKIT_SOURCE").expect("set WEBKIT_SOURCE"))
        .join("JSTests/stress/symbol-enumeration-order.js");
    assert!(path.is_file(), "missing {}", path.display());
    let text = std::fs::read_to_string(&path).expect("read pinned symbol enumeration test");
    let source = format!("var testLoopCount = 4;\n{text}");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, &source);
    assert_success("native pinned symbol enumeration", &expected);
    assert_success("rust pinned symbol enumeration", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
