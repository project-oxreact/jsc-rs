// SPDX-License-Identifier: BSD-3-Clause

//! Set-like arguments for `Set.prototype.difference`.
//!
//! GetSetRecord observes `size`, `has` and `keys`; the receiver is cloned
//! before the branch. Small results walk the clone through `other.has`; large
//! results drain `other.keys` and remove members. Receiver mutations after the
//! clone do not affect the result.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + JSON.stringify(f())); } catch (e) { print(label + ":" + e.name + ":" + e.message); } }
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("own-branch", () => { let log=[]; let other={size:4,has(v){log.push("has:"+v);return v%2===0},keys(){log.push("keys");throw new Error("keys")}}; return [Array.from(new Set([1,2,3,4]).difference(other)),log]; });
show("keys-branch", () => { let log=[]; let vals=[2,2,4,6]; let i=0; let other={size:1,has(){throw new Error("has")},keys(){log.push("keys");return {next(){log.push("next");if(i<vals.length)return {done:false,value:vals[i++]};return {done:true}},return(){log.push("return");return {}}}}}; return [Array.from(new Set([1,2,3,4]).difference(other)),log]; });
show("receiver-snapshot", () => { let set=new Set([1,2,3,4]); let first=true; let other={size:100,has(v){if(first){first=false;set.clear();set.add(11);set.add(22)}return true},keys(){throw new Error("keys")}}; return [Array.from(set.difference(other)),Array.from(set)]; });
show("keys-snapshot", () => { let set=new Set([1,2,3,4]); let other={size:0,has(){throw new Error("has")},keys(){set.clear();set.add(11);set.add(22);return [1,2,3,4].values()}}; return [Array.from(set.difference(other)),Array.from(set)]; });
show("has-cached", () => { let calls=[]; let other={size:3,has(v){calls.push(v);other.has=function(){throw new Error("late")};return true},keys(){throw new Error("keys")}}; return [Array.from(new Set([1,2]).difference(other)),calls]; });
show("size-mutated-by-keys", () => { let set=new Set([1]); let other={size:0,has(){throw new Error("has")},get keys(){set.clear();return function(){throw new Error("keys")}}}; return Array.from(set.difference(other)); });
show("keys-duplicates", () => { let vals=[2,2,1,1]; let i=0; let other={size:0,has(){throw new Error("has")},keys(){return {next(){if(i<vals.length)return {done:false,value:vals[i++]};return {done:true}}}}}; return Array.from(new Set([1,2,3]).difference(other)); });
show("size-nan", () => attempt(() => new Set([1]).difference({size:NaN,has(){},keys(){}})));
show("size-negative", () => attempt(() => new Set([1]).difference({size:-1,has(){},keys(){}})));
show("has-not-callable", () => attempt(() => new Set([1]).difference({size:1,has:1,keys(){}})));
show("keys-not-callable", () => attempt(() => new Set([1]).difference({size:1,has(){},keys:1})));
show("keys-throws", () => attempt(() => new Set([1]).difference({size:0,has(){},keys(){throw new RangeError("keys")}})));
show("next-not-callable", () => attempt(() => new Set([1]).difference({size:0,has(){},keys(){return {}}})));
show("keys-result-primitive", () => attempt(() => new Set([1]).difference({size:0,has(){},keys(){return 42}})));
show("next-result-primitive", () => attempt(() => new Set([1]).difference({size:0,has(){},keys(){return {next(){return 42}}}})));
show("next-throws", () => attempt(() => new Set([1]).difference({size:0,has(){},keys(){return {next(){throw new RangeError("next")}}}})));
show("value-throws", () => attempt(() => new Set([1]).difference({size:0,has(){},keys(){return {next(){return {done:false,get value(){throw new RangeError("value")}}}}}})));
show("next-protection", () => { let proto=Object.getPrototypeOf(new Set().keys()); let saved=proto.next; proto.next=function(){throw new Error("replaced")}; try { return new Set([1,2]).difference({size:3,has(v){return v===1},keys(){throw new Error("keys")}}).size; } finally { proto.next=saved; } });
show("set-own-keys", () => { let n=0; let other=new Set([1,2]); Object.defineProperty(other,"keys",{get(){return function(){return {next(){if(n++===0)return {done:false,value:9};return {done:true}}}}}}); return Array.from(new Set([1,2]).difference(other)); });
show("pristine-set", () => Array.from(new Set([1,2,3]).difference(new Set([2,4]))));
show("pristine-map", () => Array.from(new Set([1,2]).difference(new Map([[2,"x"],[3,"y"]]))));
"#;

const EXPECTED: &str = r#"own-branch:[[1,3],["has:1","has:2","has:3","has:4"]]
keys-branch:[[1,3],["keys","next","next","next","next","next"]]
receiver-snapshot:[[],[11,22]]
keys-snapshot:[[],[11,22]]
has-cached:[[],[1,2]]
size-mutated-by-keys:[]
keys-duplicates:[3]
size-nan:"TypeError:Set operation expects first argument to have non-NaN 'size' property"
size-negative:"RangeError:Set operation expects first argument to have non-negative 'size' property"
has-not-callable:"TypeError:Set.prototype.difference expects other.has to be callable"
keys-not-callable:"TypeError:Set.prototype.difference expects other.keys to be callable"
keys-throws:"RangeError:keys"
next-not-callable:"TypeError:Set.prototype.difference expects other.keys().next to be callable"
keys-result-primitive:"TypeError:Set.prototype.difference expects other.keys().next to be callable"
next-result-primitive:"TypeError:Iterator result interface is not an object."
next-throws:"RangeError:next"
value-throws:"RangeError:value"
next-protection:1
set-own-keys:[]
pristine-set:[1,3]
pristine-map:[1]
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
fn set_difference_setlike_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed set difference", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn difference_keys_iteration_uses_the_instruction_budget() {
    let source = r#"
        let set = new Set([1, 2]);
        set.difference({
            size: 0,
            has() { throw new Error("has"); },
            keys() { return { next() { return {done: false, value: 9}; } }; }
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
fn set_difference_setlike_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("set difference set-like", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_difference_tests_match_native() {
    let (native, lib) = native_shell();
    for name in [
        "set-prototype-difference.js",
        "set-prototype-difference-update-this.js",
        "set-prototype-difference-property-access-order.js",
    ] {
        let path = pinned_file(name);
        assert!(path.is_file(), "missing pinned {name}");
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_same_output(name, &expected, &actual);
    }
}
