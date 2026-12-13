// SPDX-License-Identifier: BSD-3-Clause

//! `Map.prototype.getOrInsertComputed` as a first-class function: aliases,
//! `call`, `apply`, `Reflect.apply`, bound receivers and bound callbacks.
//!
//! The compiler may lower a direct call, but the same function object must work
//! when it is borrowed, bound or passed along. The callback runs only for a
//! missing key, sees the normalized key, and may reenter or mutate the map;
//! insertion order is the one the map had when the call completed. Receiver
//! errors quote the call for the primitive receivers that JavaScriptCore does
//! not treat as cells, and use the operation wording for the others.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + JSON.stringify(f())); } catch (e) { print(label + ":" + e.name + ":" + e.message); } }
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
let upsert = Map.prototype.getOrInsertComputed;
show("borrowedCall", function () { let m = new Map(); return [upsert.call(m, "a", function (k) { return k + "!"; }), Array.from(m)]; });
show("apply", function () { let m = new Map(); return [upsert.apply(m, ["a", function (k) { return k + "!"; }]), Array.from(m)]; });
show("reflectApply", function () { let m = new Map(); return [Reflect.apply(upsert, m, ["a", function (k) { return k + "!"; }]), Array.from(m)]; });
show("bound", function () { let m = new Map(); let f = upsert.bind(m, "a"); return [f(function (k) { return k + "!"; }), Array.from(m)]; });
show("boundThenReflect", function () { let m = new Map(); let f = upsert.bind(m); return [Reflect.apply(f, null, ["a", function (k) { return k + "!"; }]), Array.from(m)]; });
show("optionalAlias", function () { let m = new Map(); return [upsert?.call(m, "a", function (k) { return k + "!"; }), Array.from(m)]; });
show("spread", function () { let m = new Map(); let args = ["a", function (k) { return k + "!"; }]; return [upsert.call(m, ...args), Array.from(m)]; });
show("boundCallback", function () { let m = new Map(); let thisArg = { tag: "t" }; let cb = function (k) { return this.tag + k; }.bind(thisArg); return [upsert.call(m, "a", cb), Array.from(m)]; });
show("proxyCallback", function () { let m = new Map(); let cb = new Proxy(function (k) { return k + "!"; }, { apply: function (t, th, a) { return Reflect.apply(t, th, a); } }); return [m.getOrInsertComputed("a", cb), Array.from(m)]; });
show("reentrant", function () { let a = new Map(); let b = new Map(); let r = a.getOrInsertComputed("a", function (k) { return b.getOrInsertComputed("b", function (j) { return j + k; }); }); return [r, Array.from(a), Array.from(b)]; });
show("sameKeyDuringCallback", function () { let m = new Map(); let r = m.getOrInsertComputed("a", function (k) { m.set(k, 9); return 7; }); return [r, Array.from(m)]; });
show("deleteDuringCallback", function () { let m = new Map([["x", 1]]); let r = m.getOrInsertComputed("a", function (k) { m.delete(k); return 2; }); return [r, Array.from(m)]; });
show("ordering", function () { let m = new Map([["a", 1]]); upsert.call(m, "b", function () { return 2; }); upsert.call(m, "a", function () { return 3; }); upsert.call(m, "c", function () { return 4; }); return Array.from(m); });
show("keys", function () { let m = new Map(); let obj = {}; let sym = Symbol("s"); let seen = []; let keys = [obj, sym, 2n, NaN, -0]; for (let i = 0; i < keys.length; i++) { m.getOrInsertComputed(keys[i], function (k) { seen.push(i, k === obj, k === sym, typeof k, typeof k === "number" ? String(1 / k) : "-"); return i; }); } return [seen, m.size, m.has(obj), m.has(sym), m.has(2n), m.has(NaN), m.has(0), m.has(-0)]; });
show("missingArgs", function () { return attempt(function () { return upsert.call(new Map()); }); });
show("badCallback", function () { return [attempt(function () { return upsert.call(new Map(), "a"); }), attempt(function () { return upsert.call(new Map(), "a", null); })]; });
show("receiverNull", function () { return attempt(function () { return upsert.call(null, "a", function (k) { return k; }); }); });
show("receiverUndefined", function () { return attempt(function () { return upsert.call(undefined, "a", function (k) { return k; }); }); });
show("receiverNumber", function () { return attempt(function () { return upsert.call(5, "a", function (k) { return k; }); }); });
show("receiverMinusZero", function () { return attempt(function () { return upsert.call(-0, "a", function (k) { return k; }); }); });
show("receiverBoolean", function () { return attempt(function () { return upsert.call(true, "a", function (k) { return k; }); }); });
show("receiverString", function () { return attempt(function () { return upsert.call("ab", "a", function (k) { return k; }); }); });
show("receiverSymbol", function () { return attempt(function () { return upsert.call(Symbol("s"), "a", function (k) { return k; }); }); });
show("receiverBigInt", function () { return attempt(function () { return upsert.call(1n, "a", function (k) { return k; }); }); });
show("receiverObject", function () { return attempt(function () { return upsert.call({}, "a", function (k) { return k; }); }); });
show("receiverSet", function () { return attempt(function () { return upsert.call(new Set(), "a", function (k) { return k; }); }); });
show("reflectReceiver", function () { return attempt(function () { return Reflect.apply(upsert, null, ["a", function (k) { return k; }]); }); });
show("boundReceiver", function () { let f = upsert.bind(null, "a"); return attempt(function () { return f(function (k) { return k; }); }); });
show("badCallbackOrder", function () { return attempt(function () { return upsert.call(null, "a", 1); }); });
show("callbackThrows", function () { let m = new Map([["a", 1]]); let e = attempt(function () { m.getOrInsertComputed("b", function () { throw new RangeError("stop"); }); }); return [e, Array.from(m)]; });
show("existingKeySkipsCallback", function () { let m = new Map([["a", 1]]); return [m.getOrInsertComputed("a", function () { throw new Error("no"); }), Array.from(m)]; });
show("replacedPrototype", function () { let saved = Map.prototype.getOrInsertComputed; try { Map.prototype.getOrInsertComputed = function () { return "replaced"; }; let m = new Map(); return [m.getOrInsertComputed("a", function () { return 1; }), upsert.call(m, "a", function () { return 1; }), Array.from(m)]; } finally { Map.prototype.getOrInsertComputed = saved; } });
"#;

const EXPECTED: &str = r#"borrowedCall:["a!",[["a","a!"]]]
apply:["a!",[["a","a!"]]]
reflectApply:["a!",[["a","a!"]]]
bound:["a!",[["a","a!"]]]
boundThenReflect:["a!",[["a","a!"]]]
optionalAlias:["a!",[["a","a!"]]]
spread:["a!",[["a","a!"]]]
boundCallback:["ta",[["a","ta"]]]
proxyCallback:["a!",[["a","a!"]]]
reentrant:["ba",[["a","ba"]],[["b","ba"]]]
sameKeyDuringCallback:[7,[["a",7]]]
deleteDuringCallback:[2,[["x",1],["a",2]]]
ordering:[["a",1],["b",2],["c",4]]
keys:[[0,true,false,"object","-",1,false,true,"symbol","-",2,false,false,"bigint","-",3,false,false,"number","NaN",4,false,false,"number","Infinity"],5,true,true,true,true,true,true]
missingArgs:"TypeError:Map.prototype.getOrInsertComputed requires the callback argument to be callable."
badCallback:["TypeError:Map.prototype.getOrInsertComputed requires the callback argument to be callable.","TypeError:Map.prototype.getOrInsertComputed requires the callback argument to be callable."]
receiverNull:"TypeError:null is not an object (evaluating 'upsert.call(null, \"a\", function (k) { return k; })')"
receiverUndefined:"TypeError:undefined is not an object (evaluating 'upsert.call(undefined, \"a\", function (k) { return k; })')"
receiverNumber:"TypeError:5 is not an object (evaluating 'upsert.call(5, \"a\", function (k) { return k; })')"
receiverMinusZero:"TypeError:0 is not an object (evaluating 'upsert.call(-0, \"a\", function (k) { return k; })')"
receiverBoolean:"TypeError:true is not an object (evaluating 'upsert.call(true, \"a\", function (k) { return k; })')"
receiverString:"TypeError:Map operation called on non-Map object"
receiverSymbol:"TypeError:Map operation called on non-Map object"
receiverBigInt:"TypeError:Map operation called on non-Map object"
receiverObject:"TypeError:Map operation called on non-Map object"
receiverSet:"TypeError:Map operation called on non-Map object"
reflectReceiver:"TypeError:null is not an object (evaluating 'Reflect.apply(upsert, null, [\"a\", function (k) { return k; }])')"
boundReceiver:"TypeError:null is not an object (evaluating 'f(function (k) { return k; })')"
badCallbackOrder:"TypeError:null is not an object (evaluating 'upsert.call(null, \"a\", 1)')"
callbackThrows:["RangeError:stop",[["a",1]]]
existingKeySkipsCallback:[1,[["a",1]]]
replacedPrototype:["replaced",1,[["a",1]]]
"#;

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run JavaScript shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run JavaScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_same_output(label: &str, expected: &Output, actual: &Output) {
    assert_success(&format!("native {label}"), expected);
    assert_success(&format!("rust {label}"), actual);
    assert_eq!(
        String::from_utf8(actual.stdout.clone()).unwrap(),
        String::from_utf8(expected.stdout.clone()).unwrap(),
        "{label}"
    );
}

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn pinned_file(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

#[test]
fn map_upsert_indirect_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed map upsert indirect", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn map_upsert_indirect_uses_the_instruction_budget() {
    for source in [
        r#"
            let map = new Map();
            function again(key) { return map.getOrInsertComputed(key + 1, again); }
            map.getOrInsertComputed("a", again);
        "#,
        r#"
            let map = new Map();
            let upsert = Map.prototype.getOrInsertComputed;
            function again(key) { return upsert.call(map, key + 1, again); }
            upsert.call(map, "a", again);
        "#,
    ] {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(
            matches!(code.execute_value(500), Err(Error::BudgetExceeded(_))),
            "{source}"
        );
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn map_upsert_indirect_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("map upsert indirect", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_map_get_or_insert_computed_matches_native() {
    let (native, lib) = native_shell();
    let path = pinned_file("map-getOrInsertComputed.js");
    assert!(path.is_file(), "missing pinned map-getOrInsertComputed.js");
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_same_output("map-getOrInsertComputed.js", &expected, &actual);
}
