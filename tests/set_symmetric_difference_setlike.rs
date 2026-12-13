// SPDX-License-Identifier: BSD-3-Clause

//! Set-like arguments for `Set.prototype.symmetricDifference`.
//!
//! GetSetRecord observes `size`, `has` and `keys`; `keys().next` is read before
//! the receiver is cloned. Keys are then checked against the live receiver and
//! added to or removed from the clone, preserving first-seen order.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use jsc_rs::compiler::compile;
use jsc_rs::interpreter::Error;

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + JSON.stringify(f())); } catch (e) { print(label + ":" + e.name + ":" + e.message); } }
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("duplicates", () => { let vals=[2,2,4,4,1]; let i=0; let other={size:0,has(){throw new Error("has")},keys(){return {next(){if(i<vals.length)return {done:false,value:vals[i++]};return {done:true}}}}}; return Array.from(new Set([1,2,3]).symmetricDifference(other)); });
show("live-membership", () => { let set=new Set([1,2]); let n=0; let other={size:1,has(){throw new Error("has")},keys(){return {next(){if(n++===0){set.add(3);return {done:false,value:3}}return {done:true}}}}}; return [Array.from(set.symmetricDifference(other)),Array.from(set)]; });
show("clone-after-next", () => { let set=new Set([1]); let other={size:1,has(){throw new Error("has")},keys(){return {get next(){set.add(2);return function(){return {done:true}};}}}}; return Array.from(set.symmetricDifference(other)); });
show("has-getter-not-called", () => { let log=[]; let other={get size(){log.push("size");return 0},get has(){log.push("has");return function(){log.push("has-call")}},get keys(){log.push("keys");return function(){log.push("keys-call");return {next(){log.push("next");return {done:true}}}}}}; return [Array.from(new Set([1]).symmetricDifference(other)),log]; });
show("size-nan", () => attempt(() => new Set([1]).symmetricDifference({size:NaN,has(){},keys(){}})));
show("size-negative", () => attempt(() => new Set([1]).symmetricDifference({size:-1,has(){},keys(){}})));
show("has-not-callable", () => attempt(() => new Set([1]).symmetricDifference({size:1,has:1,keys(){}})));
show("keys-not-callable", () => attempt(() => new Set([1]).symmetricDifference({size:1,has(){},keys:1})));
show("keys-throws", () => attempt(() => new Set([1]).symmetricDifference({size:1,has(){},keys(){throw new RangeError("keys")}})));
show("next-not-callable", () => attempt(() => new Set([1]).symmetricDifference({size:1,has(){},keys(){return {}}})));
show("keys-result-primitive", () => attempt(() => new Set([1]).symmetricDifference({size:1,has(){},keys(){return 42}})));
show("next-result-primitive", () => attempt(() => new Set([1]).symmetricDifference({size:1,has(){},keys(){return {next(){return 42}}}})));
show("next-throws", () => attempt(() => new Set([1]).symmetricDifference({size:1,has(){},keys(){return {next(){throw new RangeError("next")}}}})));
show("value-throws", () => attempt(() => new Set([1]).symmetricDifference({size:1,has(){},keys(){return {next(){return {done:false,get value(){throw new RangeError("value")}}}}}})));
show("next-protection", () => { let proto=Object.getPrototypeOf(new Set().keys()); let saved=proto.next; proto.next=function(){throw new Error("replaced")}; try { return new Set([1,2]).symmetricDifference({size:3,has(){},keys(){throw new Error("keys")}}).size; } finally { proto.next=saved; } });
show("set-own-keys", () => { let n=0; let other=new Set([1,2]); Object.defineProperty(other,"keys",{get(){return function(){return {next(){if(n++===0)return {done:false,value:9};return {done:true}}}}}}); return Array.from(new Set([1,2]).symmetricDifference(other)); });
show("pristine-set", () => Array.from(new Set([1,2,3]).symmetricDifference(new Set([3,4]))));
show("pristine-map", () => Array.from(new Set([1,2]).symmetricDifference(new Map([[2,"x"],[3,"y"]]))));
"#;

const EXPECTED: &str = r#"duplicates:[3,4]
live-membership:[[1,2],[1,2,3]]
clone-after-next:[1,2]
has-getter-not-called:[[1],["size","has","keys","keys-call","next"]]
size-nan:"TypeError:Set operation expects first argument to have non-NaN 'size' property"
size-negative:"RangeError:Set operation expects first argument to have non-negative 'size' property"
has-not-callable:"TypeError:Set.prototype.symmetricDifference expects other.has to be callable"
keys-not-callable:"TypeError:Set.prototype.symmetricDifference expects other.keys to be callable"
keys-throws:"RangeError:keys"
next-not-callable:"TypeError:Set.prototype.symmetricDifference expects other.keys().next to be callable"
keys-result-primitive:"TypeError:Set.prototype.symmetricDifference expects other.keys().next to be callable"
next-result-primitive:"TypeError:Iterator result interface is not an object."
next-throws:"RangeError:next"
value-throws:"RangeError:value"
next-protection:Error:keys
set-own-keys:[1,2,9]
pristine-set:[1,2,4]
pristine-map:[1,3]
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
fn set_symmetric_difference_setlike_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed set symmetric difference", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
fn symmetric_difference_keys_iteration_uses_the_instruction_budget() {
    let source = r#"
        let set = new Set([1, 2]);
        set.symmetricDifference({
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
fn set_symmetric_difference_setlike_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("set symmetric difference set-like", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_symmetric_difference_tests_match_native() {
    let (native, lib) = native_shell();
    for name in [
        "set-prototype-symmetricDifference.js",
        "set-prototype-symmetricDifference-mutate-this.js",
        "set-prototype-symmetricDifference-keys-next-effects.js",
        "set-prototype-symmetricDifference-property-access-order.js",
        "set-prototype-symmetricDifference-reference.js",
    ] {
        let path = pinned_file(name);
        assert!(path.is_file(), "missing pinned {name}");
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_same_output(name, &expected, &actual);
    }
}
