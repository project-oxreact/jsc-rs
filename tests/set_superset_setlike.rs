// SPDX-License-Identifier: BSD-3-Clause

//! The set-like keys path of `Set.prototype.isSupersetOf`.
//!
//! GetSetRecord reads and converts `size`, then checks `has` and `keys`, before
//! the receiver-size early return. Generic keys iteration uses VM calls so
//! getters, callbacks, early return and iterator closing stay observable.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("order", () => {
    let log = [];
    let keysIter = {next() { log.push("next"); return {done: false, value: 9}; }, return() { log.push("return"); return {}; }};
    let other = {get size() { log.push("size"); return 1; }, get has() { log.push("has"); return function () { log.push("has-call"); }; }, get keys() { log.push("keys"); return function () { log.push("keys-call"); return keysIter; }; }};
    let result = new Set([1,2]).isSupersetOf(other);
    return [result, log];
});
show("early-size", () => {
    let log = [];
    let other = {get size() { log.push("size"); return 3; }, get has() { log.push("has"); return function () {}; }, get keys() { log.push("keys"); return function () { log.push("keys-call"); return {}; }; }};
    let result = new Set([1]).isSupersetOf(other);
    return [result, log];
});
show("close-missing", () => {
    let log = [];
    let keysIter = {next() { log.push("next"); return {done: false, value: 9}; }, return() { log.push("return"); return {get value() { log.push("value-get"); }, get done() { log.push("done-get"); }}; }};
    let other = {size: 1, has() { return function () {}; }, keys() { return keysIter; }};
    let result = new Set([1,2]).isSupersetOf(other);
    return [result, log];
});
show("done-no-close", () => {
    let log = [];
    let keysIter = {next() { log.push("next"); return {done: true}; }, return() { log.push("return"); return {}; }};
    let other = {size: 0, has() { return function () {}; }, keys() { return keysIter; }};
    let result = new Set([1,2]).isSupersetOf(other);
    return [result, log];
});
show("size-throws", () => attempt(() => new Set([1]).isSupersetOf({get size() { throw new RangeError("size"); }})));
show("size-nan", () => attempt(() => new Set([1]).isSupersetOf({size: NaN, has() {}, keys() {}})));
show("size-negative", () => attempt(() => new Set([1]).isSupersetOf({size: -1, has() {}, keys() {}})));
show("size-infinity", () => new Set([1,2]).isSupersetOf({size: Infinity, has() {}, keys() { throw new Error("keys"); }}));
show("has-not-callable", () => { let log=[]; let other={size:1, get has(){log.push("has"); return 1}, get keys(){log.push("keys"); return function(){}}}; return [attempt(() => new Set([1]).isSupersetOf(other)), log]; });
show("keys-not-callable", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys: 1})));
show("keys-throws", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { throw new RangeError("keys"); }})));
show("next-not-callable", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { return {}; }})));
show("next-throws", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { return {next() { throw new RangeError("next"); }}; }})));
show("done-throws", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { return {next() { return {get done() { throw new RangeError("done"); }}; }}; }})));
show("value-throws", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { return {next() { return {done: false, get value() { throw new RangeError("value"); }}; }}; }})));
show("return-getter-throws", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { return {next() { return {done: false, value: 9}; }, get return() { throw new RangeError("return-get"); }}; }})));
show("return-call-throws", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { return {next() { return {done: false, value: 9}; }, return() { throw new RangeError("return-call"); }}; }})));
show("return-primitive", () => attempt(() => new Set([1]).isSupersetOf({size: 1, has() {}, keys() { return {next() { return {done: false, value: 9}; }, return() { return 1; }}; }})));
show("receiver-changed", () => {
    let set = new Set([1]);
    return set.isSupersetOf({
        size: 1, has() {},
        get keys() { set.clear(); return () => { throw new Error("unexpected call"); }; }
    });
});
function finiteKeys(log, value, missing) {
    let n = 0;
    return {
        next() { log.push("next"); if (n++ === 0) return {done: false, value: missing ? value + 1 : value}; return {done: true}; },
        return() { log.push("return"); return {}; }
    };
}
show("set-own-size", () => { let o = new Set([1]); Object.defineProperty(o, "size", {get() { return 2; }}); return new Set([1]).isSupersetOf(o); });
show("set-own-size-throws", () => { let o = new Set([1]); Object.defineProperty(o, "size", {get() { throw new RangeError("own-size"); }}); return attempt(() => new Set([1]).isSupersetOf(o)); });
show("set-own-has", () => { let log = []; let o = new Set([1]); Object.defineProperty(o, "has", {get() { log.push("has-get"); return function () {}; }}); return [attempt(() => new Set([1]).isSupersetOf(o)), log]; });
show("set-own-has-throws", () => { let o = new Set([1]); Object.defineProperty(o, "has", {get() { throw new RangeError("own-has"); }}); return attempt(() => new Set([1]).isSupersetOf(o)); });
show("set-own-keys", () => { let log = []; let o = new Set([1]); Object.defineProperty(o, "keys", {get() { log.push("keys-get"); return function () { log.push("keys-call"); return finiteKeys(log, 1, true); }; }}); return [new Set([1]).isSupersetOf(o), log]; });
show("set-own-keys-throws", () => { let o = new Set([1]); Object.defineProperty(o, "keys", {get() { throw new RangeError("own-keys"); }}); return attempt(() => new Set([1]).isSupersetOf(o)); });
show("set-own-size-and-keys", () => { let log = []; let o = new Set([1]); Object.defineProperty(o, "size", {get() { log.push("size-get"); return 2; }}); Object.defineProperty(o, "keys", {get() { log.push("keys-get"); return function () { log.push("keys-call"); return finiteKeys(log, 1, false); }; }}); return [new Set([1]).isSupersetOf(o), log]; });
show("set-proto-size-throws", () => { let saved = Object.getOwnPropertyDescriptor(Set.prototype, "size"); Object.defineProperty(Set.prototype, "size", {get() { throw new RangeError("proto-size"); }, configurable: true}); try { return attempt(() => new Set([1]).isSupersetOf(new Set([1]))); } finally { Object.defineProperty(Set.prototype, "size", saved); } });
show("set-proto-has-getter", () => { let saved = Object.getOwnPropertyDescriptor(Set.prototype, "has"); let log = []; Object.defineProperty(Set.prototype, "has", {get() { log.push("has-get"); return function () {}; }, configurable: true}); try { return [new Set([1]).isSupersetOf(new Set([1])), log]; } finally { Object.defineProperty(Set.prototype, "has", saved); } });
show("set-proto-keys", () => { let saved = Object.getOwnPropertyDescriptor(Set.prototype, "keys"); let log = []; Object.defineProperty(Set.prototype, "keys", {value: function () { log.push("keys-call"); return finiteKeys(log, 1, false); }, writable: true, configurable: true}); try { return [new Set([1]).isSupersetOf(new Set([1])), log]; } finally { Object.defineProperty(Set.prototype, "keys", saved); } });
show("map-own-size", () => { let o = new Map([[1, "x"]]); Object.defineProperty(o, "size", {get() { return 2; }}); return new Set([1]).isSupersetOf(o); });
show("map-own-has", () => { let log = []; let o = new Map([[1, "x"]]); Object.defineProperty(o, "has", {get() { log.push("has-get"); return function () {}; }}); return [attempt(() => new Set([1]).isSupersetOf(o)), log]; });
show("map-own-keys", () => { let log = []; let o = new Map([[1, "x"]]); Object.defineProperty(o, "keys", {get() { log.push("keys-get"); return function () { log.push("keys-call"); return finiteKeys(log, 1, true); }; }}); return [new Set([1]).isSupersetOf(o), log]; });
show("set-own-other", () => { let o = new Set([1]); o.extra = 1; return new Set([1]).isSupersetOf(o); });
show("callable-proxy-has", () => { let log = []; let o = new Set([1]); let p = new Proxy(function () { log.push("has-call"); }, {apply() { throw new Error("has-proxy"); }}); Object.defineProperty(o, "has", {value: p}); Object.defineProperty(o, "keys", {value: function () { return finiteKeys(log, 1, false); }}); return [new Set([1]).isSupersetOf(o), log]; });
show("set-like-value", () => { let o={size:2,has(){throw 1},keys(){let n=0;return {next(){return n++===0?{done:false,value:o}:{done:true}},return(){return {}}}}}; return new Set([o,1]).isSupersetOf(o); });
"#;

const EXPECTED: &str = r#"order:[false,["size","has","keys","keys-call","next","return"]]
early-size:[false,["size","has","keys"]]
close-missing:[false,["next","return"]]
done-no-close:[true,["next"]]
size-throws:"RangeError:size"
size-nan:"TypeError:Set operation expects first argument to have non-NaN 'size' property"
size-negative:"RangeError:Set operation expects first argument to have non-negative 'size' property"
size-infinity:false
has-not-callable:["TypeError:Set.prototype.isSupersetOf expects other.has to be callable",["has"]]
keys-not-callable:"TypeError:Set.prototype.isSupersetOf expects other.keys to be callable"
keys-throws:"RangeError:keys"
next-not-callable:"TypeError:Set.prototype.isSupersetOf expects other.keys().next to be callable"
next-throws:"RangeError:next"
done-throws:"RangeError:done"
value-throws:"RangeError:value"
return-getter-throws:"RangeError:return-get"
return-call-throws:"RangeError:return-call"
return-primitive:"TypeError:Iterator result interface is not an object."
receiver-changed:false
set-own-size:true
set-own-size-throws:true
set-own-has:[true,["has-get"]]
set-own-has-throws:"RangeError:own-has"
set-own-keys:[false,["keys-get","keys-call","next","return"]]
set-own-keys-throws:"RangeError:own-keys"
set-own-size-and-keys:[false,["size-get","keys-get"]]
set-proto-size-throws:true
set-proto-has-getter:[true,["has-get"]]
set-proto-keys:[true,["keys-call","next","next"]]
map-own-size:false
map-own-has:[true,["has-get"]]
map-own-keys:[false,["keys-get","keys-call","next","return"]]
set-own-other:true
callable-proxy-has:[true,["next","next"]]
set-like-value:true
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

#[test]
fn set_superset_setlike_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed set superset", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn set_superset_setlike_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("set superset set-like", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_superset_iterator_close_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/set-prototype-isSupersetOf-iterator-close.js");
    assert!(
        path.is_file(),
        "pinned iterator-close stress test is missing"
    );
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_same_output(
        "set-prototype-isSupersetOf-iterator-close.js",
        &expected,
        &actual,
    );
}
