// SPDX-License-Identifier: BSD-3-Clause

//! Set-like arguments for `Set.prototype.union`.
//!
//! GetSetRecord observes `size`, `has` and `keys`; the receiver is copied after
//! `keys().next` is read but before iteration, then the keys iterator is
//! drained into the copy with abrupt completion closing it.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + JSON.stringify(f())); } catch (e) { print(label + ":" + e.name + ":" + e.message); } }
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("order", () => {
    let log = [];
    let n = 0;
    let other = {
        get size() { log.push("size"); return 2; },
        get has() { log.push("has"); return function () { log.push("has-call"); }; },
        get keys() { log.push("keys"); return function () {
            log.push("keys-call");
            return { get next() { log.push("next-get"); return function () { log.push("next-call"); return { get done() { log.push("done"); return n >= 2; }, get value() { log.push("value"); return ["a", "b"][n++]; } }; }; } };
        }; }
    };
    let result = new Set([1, 2]).union(other);
    return [Array.from(result), log];
});
show("clone-after-keys", () => {
    let set = new Set([1, 2]);
    let other = {size: 2, has() {}, keys() { set.delete(1); set.add(3); return {next() { return {done: true}; }}; }};
    return Array.from(set.union(other));
});
show("clone-after-next-get", () => {
    let set = new Set([1, 2]);
    let log = [];
    let other = {size: 2, has() {}, keys() { return {get next() { set.clear(); set.add(4); log.push("next-get"); return function () { return {done: true}; }; }}; }};
    return [Array.from(set.union(other)), log];
});
show("mutation-during-iteration", () => {
    let set = new Set([1, 2, 3]);
    let n = 0;
    let other = {size: 1, has() {}, keys() { return {next() { if (n++ === 0) { set.delete(1); set.add(4); return {done: false, value: 5}; } return {done: true}; }}; }};
    return Array.from(set.union(other));
});
show("has-not-called", () => {
    let log = [];
    let other = {size: 1, get has() { log.push("has-get"); return function () { log.push("has-call"); }; }, keys() { log.push("keys"); return {next() { log.push("next"); return {done: true}; }}; }};
    return [Array.from(new Set([1]).union(other)), log];
});
show("size-nan", () => attempt(() => new Set([1]).union({size: NaN, has() {}, keys() {}})));
show("size-negative", () => attempt(() => new Set([1]).union({size: -1, has() {}, keys() {}})));
show("has-not-callable", () => attempt(() => new Set([1]).union({size: 1, has: 1, keys() {}})));
show("keys-not-callable", () => attempt(() => new Set([1]).union({size: 1, has() {}, keys: 1})));
show("keys-throws", () => attempt(() => new Set([1]).union({size: 1, has() {}, keys() { throw new RangeError("keys"); }})));
show("next-not-callable", () => attempt(() => new Set([1]).union({size: 1, has() {}, keys() { return {}; }})));
show("keys-result-primitive", () => attempt(() => new Set([1]).union({size: 1, has() {}, keys() { return 42; }})));
show("next-result-primitive", () => attempt(() => new Set([1]).union({size: 1, has() {}, keys() { return {next() { return 42; }}; }})));
show("next-throws", () => attempt(() => new Set([1]).union({size: 1, has() {}, keys() { return {next() { throw new RangeError("next"); }}; }})));
show("value-throws", () => attempt(() => new Set([1]).union({size: 1, has() {}, keys() { return {next() { return {done: false, get value() { throw new RangeError("value"); }}; }}; }})));
show("set-own-keys-override", () => {
    let log = [];
    let other = new Set([2]);
    let n = 0;
    Object.defineProperty(other, "keys", {get() { log.push("keys-get"); return function () { log.push("keys-call"); return {next() { if (n++ === 0) return {done: false, value: 9}; return {done: true}; }}; }; }});
    return [Array.from(new Set([1]).union(other)), log];
});
show("map-own-size", () => {
    let log = [];
    let other = new Map([[2, "x"]]);
    Object.defineProperty(other, "size", {get() { log.push("size-get"); return 3; }});
    return [Array.from(new Set([1]).union(other)), log];
});
show("proto-keys", () => {
    let saved = Object.getOwnPropertyDescriptor(Set.prototype, "keys");
    let log = [];
    let n = 0;
    Object.defineProperty(Set.prototype, "keys", {value: function() { log.push("keys-call"); return {next() { if (n++ === 0) return {done: false, value: 9}; return {done: true}; }}; }, writable: true, configurable: true});
    try { return [Array.from(new Set([1]).union(new Set([2]))), log]; }
    finally { Object.defineProperty(Set.prototype, "keys", saved); }
});
show("pristine-set", () => Array.from(new Set([1, 2]).union(new Set([2, 3]))));
show("pristine-map", () => Array.from(new Set([1, 2]).union(new Map([[2, "x"], [4, "y"]]))));
"#;

const EXPECTED: &str = r#"order:[[1,2,"a","b"],["size","has","keys","keys-call","next-get","next-call","done","value","next-call","done","value","next-call","done"]]
clone-after-keys:[2,3]
clone-after-next-get:[[4],["next-get"]]
mutation-during-iteration:[1,2,3,5]
has-not-called:[[1],["has-get","keys","next"]]
size-nan:"TypeError:Set operation expects first argument to have non-NaN 'size' property"
size-negative:"RangeError:Set operation expects first argument to have non-negative 'size' property"
has-not-callable:"TypeError:Set.prototype.union expects other.has to be callable"
keys-not-callable:"TypeError:Set.prototype.union expects other.keys to be callable"
keys-throws:"RangeError:keys"
next-not-callable:"TypeError:Type error"
keys-result-primitive:"TypeError:Type error"
next-result-primitive:"TypeError:Iterator result interface is not an object."
next-throws:"RangeError:next"
value-throws:"RangeError:value"
set-own-keys-override:[[1,9],["keys-get","keys-call"]]
map-own-size:[[1,2],["size-get"]]
proto-keys:[[1,9],["keys-call"]]
pristine-set:[1,2,3]
pristine-map:[1,2,4]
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
fn set_union_setlike_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed set union", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn set_union_setlike_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("set union set-like", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_union_tests_match_native() {
    let (native, lib) = native_shell();
    for name in [
        "set-prototype-union.js",
        "set-prototype-union-generic-object.js",
        "set-prototype-union-iterator-effects.js",
        "set-prototype-union-keys-next-effects.js",
        "set-prototype-union-accessor-order.js",
    ] {
        let path = pinned_file(name);
        assert!(path.is_file(), "missing pinned {name}");
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_same_output(name, &expected, &actual);
    }
}
