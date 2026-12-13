// SPDX-License-Identifier: BSD-3-Clause

//! The set-like keys path of `Set.prototype.isDisjointFrom`.
//!
//! GetSetRecord reads and converts `size`, then checks `has` and `keys`, before
//! the receiver-size branch. When this Set is no larger, its internal keys are
//! checked through `other.has`; otherwise `other.keys` is iterated and closed
//! when a shared key is found.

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
function finiteKeys(log, value, missing) {
    let n = 0;
    return {
        next() { log.push("next"); if (n++ === 0) return {done: false, value: missing ? value + 1 : value}; return {done: true}; },
        return() { log.push("return"); return {}; }
    };
}
show("own-branch-false", () => {
    let log = [];
    let other = {size: 3, has(v) { log.push("has:" + v); return v === 2; }, keys() { throw new Error("keys"); }};
    return [new Set([2]).isDisjointFrom(other), log];
});
show("own-branch-true", () => {
    let log = [];
    let other = {size: 3, has(v) { log.push("has:" + v); return false; }, keys() { throw new Error("keys"); }};
    return [new Set([2]).isDisjointFrom(other), log];
});
show("proxy-has", () => {
    let log = [];
    let has = new Proxy(function (v) { log.push("has:" + v); return v === 2; }, {});
    let other = {size: 3, has, keys() { throw new Error("keys"); }};
    return [new Set([2]).isDisjointFrom(other), log];
});
show("has-throws", () => attempt(() => new Set([2]).isDisjointFrom({size: 3, has() { throw new RangeError("has"); }, keys() {}})));
show("keys-branch-close", () => {
    let log = [];
    let other = {size: 1, has() { throw new Error("has"); }, keys() { return finiteKeys(log, 2, false); }};
    return [new Set([1,2,3]).isDisjointFrom(other), log];
});
show("keys-branch-true", () => {
    let log = [];
    let other = {size: 0, has() { throw new Error("has"); }, keys() { return finiteKeys(log, 9, false); }};
    return [new Set([1,2,3]).isDisjointFrom(other), log];
});
show("keys-getter-mutates", () => {
    let set = new Set([1]);
    let log = [];
    return [set.isDisjointFrom({size: 1, has() { log.push("has"); return false; }, get keys() { log.push("keys-get"); set.clear(); return function () { throw new Error("keys-call"); }; }}), log];
});
show("set-own-has-override", () => {
    let log = [];
    let other = new Set([2]);
    Object.defineProperty(other, "has", {get() { log.push("has-get"); return function (v) { log.push("has:" + v); return true; }; }});
    return [new Set([1]).isDisjointFrom(other), log];
});
show("set-own-keys-override", () => {
    let log = [];
    let other = new Set([2]);
    Object.defineProperty(other, "keys", {get() { log.push("keys-get"); return function () { log.push("keys-call"); return finiteKeys(log, 2, false); }; }});
    return [new Set([1,2,3]).isDisjointFrom(other), log];
});
show("map-own-size", () => {
    let log = [];
    let other = new Map([[2, "x"]]);
    Object.defineProperty(other, "size", {get() { log.push("size-get"); return 3; }});
    return [new Set([1]).isDisjointFrom(other), log];
});
show("proto-has-getter", () => {
    let saved = Object.getOwnPropertyDescriptor(Set.prototype, "has");
    let log = [];
    Object.defineProperty(Set.prototype, "has", {get() { log.push("has-get"); return function (v) { log.push("has:" + v); return false; }; }, configurable: true});
    try { return [new Set([1]).isDisjointFrom(new Set([2])), log]; }
    finally { Object.defineProperty(Set.prototype, "has", saved); }
});
function runLive(label, mutate) {
    let set = new Set([1, 2, 3, 4]);
    let log = [];
    let first = true;
    let other = {
        size: 4,
        has(key) { log.push("has:" + key); if (first) { first = false; mutate(set); } return false; },
        keys() { throw new Error("keys"); }
    };
    let result = set.isDisjointFrom(other);
    return [label, result, log, Array.from(set)];
}
show("live-delete-upcoming", () => runLive("delete-upcoming", s => s.delete(2)));
show("live-delete-current", () => runLive("delete-current", s => s.delete(1)));
show("live-append", () => runLive("append", s => s.add(5)));
show("live-delete-reinsert", () => runLive("delete-reinsert", s => { s.delete(2); s.add(2); }));
show("live-reinsert-visited", () => runLive("reinsert-visited", s => { s.delete(1); s.add(1); }));
show("live-clear-add", () => runLive("clear-add", s => { s.clear(); s.add(9); }));
show("live-delete-all-add", () => runLive("delete-all-add", s => { s.delete(1); s.delete(2); s.delete(3); s.delete(4); s.add(9); }));
show("next-protected", () => { let proto=Object.getPrototypeOf(new Set().keys()); let saved=proto.next; proto.next=function(){throw new Error("replaced")}; try { return new Set([1,2]).isDisjointFrom({size:3,has(v){return v===9},keys(){throw new Error("keys")}}); } finally { proto.next=saved; } });
show("pristine-set", () => [new Set([1]).isDisjointFrom(new Set([2])), new Set([1]).isDisjointFrom(new Set([1]))]);
show("pristine-map", () => [new Set([1]).isDisjointFrom(new Map([[2, "x"]])), new Set([1]).isDisjointFrom(new Map([[1, "x"]]))]);
"#;

const EXPECTED: &str = r#"own-branch-false:[false,["has:2"]]
own-branch-true:[true,["has:2"]]
proxy-has:[false,["has:2"]]
has-throws:"RangeError:has"
keys-branch-close:[false,["next","return"]]
keys-branch-true:[true,["next","next"]]
keys-getter-mutates:[true,["keys-get"]]
set-own-has-override:[false,["has-get","has:1"]]
set-own-keys-override:[false,["keys-get","keys-call","next","return"]]
map-own-size:[true,["size-get"]]
proto-has-getter:[true,["has-get","has:1"]]
live-delete-upcoming:["delete-upcoming",true,["has:1","has:3","has:4"],[1,3,4]]
live-delete-current:["delete-current",true,["has:1","has:2","has:3","has:4"],[2,3,4]]
live-append:["append",true,["has:1","has:2","has:3","has:4","has:5"],[1,2,3,4,5]]
live-delete-reinsert:["delete-reinsert",true,["has:1","has:3","has:4","has:2"],[1,3,4,2]]
live-reinsert-visited:["reinsert-visited",true,["has:1","has:2","has:3","has:4","has:1"],[2,3,4,1]]
live-clear-add:["clear-add",true,["has:1","has:9"],[9]]
live-delete-all-add:["delete-all-add",true,["has:1","has:9"],[9]]
next-protected:true
pristine-set:[true,false]
pristine-map:[true,false]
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
fn set_disjoint_setlike_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed set disjoint", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn set_disjoint_setlike_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("set disjoint set-like", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_disjoint_iterator_close_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/set-prototype-isDisjointFrom-iterator-close.js");
    assert!(
        path.is_file(),
        "pinned iterator-close stress test is missing"
    );
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_same_output(
        "set-prototype-isDisjointFrom-iterator-close.js",
        &expected,
        &actual,
    );
}
