// SPDX-License-Identifier: BSD-3-Clause

//! Set-like arguments for `Set.prototype.intersection`.
//!
//! GetSetRecord observes `size`, `has` and `keys`; the result is created before
//! the size branch. The receiver side uses live internal keys and `other.has`;
//! the keys side drains the user iterator, checks internal membership, and
//! deduplicates into the result.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + JSON.stringify(f())); } catch (e) { print(label + ":" + e.name + ":" + e.message); } }
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("own-branch", () => {
    let log = [];
    let other = {size: 3, has(v) { log.push("has:" + v); return v !== 2; }, keys() { log.push("keys"); throw new Error("keys"); }};
    let result = new Set([1, 2, 3]).intersection(other);
    return [Array.from(result), log];
});
show("own-live", () => {
    let set = new Set([1, 2, 3, 4]);
    let log = [];
    let first = true;
    let result = set.intersection({size: 4, has(v) { log.push("has:" + v); if (first) { first = false; set.delete(2); set.add(5); } return true; }, keys() { throw new Error("keys"); }});
    return [Array.from(result), log, Array.from(set)];
});
show("keys-branch", () => {
    let log = [];
    let values = [2, 2, 1, 3, 1];
    let i = 0;
    let other = {size: 1, has() { throw new Error("has"); }, keys() { log.push("keys"); return {next() { log.push("next"); if (i < values.length) return {done: false, value: values[i++]}; return {done: true}; }, return() { log.push("return"); return {}; }}; }};
    let result = new Set([1, 2, 3]).intersection(other);
    return [Array.from(result), log];
});
show("size-mutated-by-keys", () => {
    let set = new Set([1]);
    let other = {size: 1, has() { throw new Error("has"); }, get keys() { set.clear(); return function () { throw new Error("keys"); }; }};
    return Array.from(set.intersection(other));
});
show("has-cached", () => {
    let calls = [];
    let other = {size: 2, has(v) { calls.push(v); other.has = function () { throw new Error("late"); }; return true; }, keys() { throw new Error("keys"); }};
    return [Array.from(new Set([1, 2]).intersection(other)), calls];
});
show("keys-duplicates", () => {
    let values = [2, 1, 2, 1];
    let i = 0;
    let other = {size: 0, has() { throw new Error("has"); }, keys() { return {next() { if (i < values.length) return {done: false, value: values[i++]}; return {done: true}; }}; }};
    return Array.from(new Set([1, 2]).intersection(other));
});
show("size-nan", () => attempt(() => new Set([1]).intersection({size: NaN, has() {}, keys() {}})));
show("size-negative", () => attempt(() => new Set([1]).intersection({size: -1, has() {}, keys() {}})));
show("has-not-callable", () => attempt(() => new Set([1]).intersection({size: 1, has: 1, keys() {}})));
show("keys-not-callable", () => attempt(() => new Set([1]).intersection({size: 1, has() {}, keys: 1})));
show("keys-throws", () => attempt(() => new Set([1]).intersection({size: 0, has() {}, keys() { throw new RangeError("keys"); }})));
show("next-not-callable", () => attempt(() => new Set([1]).intersection({size: 0, has() {}, keys() { return {}; }})));
show("next-result-primitive", () => attempt(() => new Set([1]).intersection({size: 0, has() {}, keys() { return {next() { return 42; }}; }})));
show("next-throws", () => attempt(() => new Set([1]).intersection({size: 0, has() {}, keys() { return {next() { throw new RangeError("next"); }}; }})));
show("value-throws", () => attempt(() => new Set([1]).intersection({size: 0, has() {}, keys() { return {next() { return {done: false, get value() { throw new RangeError("value"); }}; }}; }})));
show("next-protection", () => { let proto=Object.getPrototypeOf(new Set().keys()); let saved=proto.next; proto.next=function(){throw new Error("replaced")}; try { return new Set([1,2]).intersection({size: 3,has(v){return v===1},keys(){throw new Error("keys")}}).size; } finally { proto.next=saved; } });
show("set-own-keys", () => { let n=0; let other=new Set([1,2]); Object.defineProperty(other,"keys",{get(){ return function(){return {next(){if(n++===0)return {done:false,value:9};return {done:true};}};}; }}); return Array.from(new Set([1,2]).intersection(other)); });
show("pristine-set", () => Array.from(new Set([1,2,3]).intersection(new Set([3,1]))));
show("pristine-map", () => Array.from(new Set([1,2]).intersection(new Map([[2,"x"],[3,"y"]]))));
"#;

const EXPECTED: &str = r#"own-branch:[[1,3],["has:1","has:2","has:3"]]
own-live:[[1,3,4,5],["has:1","has:3","has:4","has:5"],[1,3,4,5]]
keys-branch:[[2,1,3],["keys","next","next","next","next","next","next"]]
size-mutated-by-keys:[]
has-cached:[[1,2],[1,2]]
keys-duplicates:[2,1]
size-nan:"TypeError:Set operation expects first argument to have non-NaN 'size' property"
size-negative:"RangeError:Set operation expects first argument to have non-negative 'size' property"
has-not-callable:"TypeError:Set.prototype.intersection expects other.has to be callable"
keys-not-callable:"TypeError:Set.prototype.intersection expects other.keys to be callable"
keys-throws:"RangeError:keys"
next-not-callable:"TypeError:Type error"
next-result-primitive:"TypeError:Iterator result interface is not an object."
next-throws:"RangeError:next"
value-throws:"RangeError:value"
next-protection:1
set-own-keys:[1,2]
pristine-set:[3,1]
pristine-map:[2]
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
fn set_intersection_setlike_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed set intersection", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn intersection_live_iteration_uses_the_instruction_budget() {
    let source = r#"
        let set = new Set([1]);
        let first = true;
        set.intersection({
            size: 1,
            has(v) { if (first) first = false; set.add(v + 1); return true; },
            keys() { throw new Error("keys"); }
        });
    "#;
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        code.execute_value(5_000),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn set_intersection_setlike_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("set intersection set-like", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_intersection_tests_match_native() {
    let (native, lib) = native_shell();
    for name in [
        "set-prototype-intersection.js",
        "set-prototype-intersection-larger-other-effects-1.js",
        "set-prototype-intersection-larger-other-effects-2.js",
        "set-prototype-intersection-larger-this-effects-1.js",
        "set-prototype-intersection-larger-this-effects-2.js",
    ] {
        let path = pinned_file(name);
        assert!(path.is_file(), "missing pinned {name}");
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_same_output(name, &expected, &actual);
    }
}
