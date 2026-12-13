// SPDX-License-Identifier: BSD-3-Clause

//! The set-like path of `Set.prototype.isSubsetOf`.
//!
//! GetSetRecord reads `size`, `has` and `keys` in order. A larger receiver
//! returns false immediately; otherwise the receiver's live internal keys are
//! checked through `other.has`, while `keys` is only callability-checked.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) { try { print(label + ":" + JSON.stringify(f())); } catch (e) { print(label + ":" + e.name + ":" + e.message); } }
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
function runLive(label, mutate) {
    let set = new Set([1, 2, 3, 4]);
    let log = [];
    let first = true;
    let other = {
        size: 4,
        has(key) { log.push("has:" + key); if (first) { first = false; mutate(set); } return true; },
        keys() { throw new Error("keys"); }
    };
    let result = set.isSubsetOf(other);
    return [label, result, log, Array.from(set)];
}
show("delete-upcoming", () => runLive("delete-upcoming", s => s.delete(2)));
show("delete-current", () => runLive("delete-current", s => s.delete(1)));
show("append", () => runLive("append", s => s.add(5)));
show("delete-reinsert", () => runLive("delete-reinsert", s => { s.delete(2); s.add(2); }));
show("reinsert-visited", () => runLive("reinsert-visited", s => { s.delete(1); s.add(1); }));
show("clear-add", () => runLive("clear-add", s => { s.clear(); s.add(9); }));
show("delete-all-add", () => runLive("delete-all-add", s => { s.delete(1); s.delete(2); s.delete(3); s.delete(4); s.add(9); }));
show("early-size", () => { let log=[]; let set=new Set([1,2,3]); let r=set.isSubsetOf({size:1,get has(){log.push("has");return function(){log.push("has-call");}},get keys(){log.push("keys");return function(){log.push("keys-call")}}}); return [r,log]; });
show("keys-not-called", () => { let log=[]; let set=new Set([1]); let r=set.isSubsetOf({size:2,has(v){log.push("has:"+v);return true},keys(){log.push("keys-call");throw new Error("no")}}); return [r,log]; });
show("has-false", () => { let log=[]; let set=new Set([1,2]); let r=set.isSubsetOf({size:2,has(v){log.push("has:"+v);return v!==2},keys(){throw new Error("no")}}); return [r,log]; });
show("has-throws", () => attempt(() => new Set([1]).isSubsetOf({size:1,has(){throw new RangeError("has")},keys(){}})));
show("keys-not-callable", () => attempt(() => new Set([1]).isSubsetOf({size:1,has(){return true},keys:1})));
show("has-not-callable", () => attempt(() => new Set([1]).isSubsetOf({size:1,has:1,keys(){}})));
show("size-nan", () => attempt(() => new Set([1]).isSubsetOf({size:NaN})));
show("size-negative", () => attempt(() => new Set([1]).isSubsetOf({size:-1})));
show("next-protected", () => { let proto=Object.getPrototypeOf(new Set().keys()); let saved=proto.next; proto.next=function(){throw new Error("replaced")}; try { return new Set([1,2]).isSubsetOf({size:3,has(v){return v<=2},keys(){throw new Error("keys")}}); } finally { proto.next=saved; } });
show("pristine-set", () => [new Set([1]).isSubsetOf(new Set([1,2])), new Set([1,2]).isSubsetOf(new Set([1]))]);
show("pristine-map", () => [new Set([1]).isSubsetOf(new Map([[1,"x"],[2,"y"]])), new Set([1,2]).isSubsetOf(new Map([[1,"x"]]))]);
"#;

const EXPECTED: &str = r#"delete-upcoming:["delete-upcoming",true,["has:1","has:3","has:4"],[1,3,4]]
delete-current:["delete-current",true,["has:1","has:2","has:3","has:4"],[2,3,4]]
append:["append",true,["has:1","has:2","has:3","has:4","has:5"],[1,2,3,4,5]]
delete-reinsert:["delete-reinsert",true,["has:1","has:3","has:4","has:2"],[1,3,4,2]]
reinsert-visited:["reinsert-visited",true,["has:1","has:2","has:3","has:4","has:1"],[2,3,4,1]]
clear-add:["clear-add",true,["has:1","has:9"],[9]]
delete-all-add:["delete-all-add",true,["has:1","has:9"],[9]]
early-size:[false,["has","keys"]]
keys-not-called:[true,["has:1"]]
has-false:[false,["has:1","has:2"]]
has-throws:"RangeError:has"
keys-not-callable:"TypeError:Set.prototype.isSubsetOf expects other.keys to be callable"
has-not-callable:"TypeError:Set.prototype.isSubsetOf expects other.has to be callable"
size-nan:"TypeError:Set operation expects first argument to have non-NaN 'size' property"
size-negative:"RangeError:Set operation expects first argument to have non-negative 'size' property"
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

fn pinned_file(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

#[test]
fn set_subset_setlike_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed set subset", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn set_subset_setlike_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("set subset set-like", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_subset_tests_match_native() {
    let (native, lib) = native_shell();
    for name in [
        "set-prototype-isSubsetOf.js",
        "set-prototype-isSubsetOf-reference.js",
    ] {
        let path = pinned_file(name);
        assert!(path.is_file(), "missing pinned {name}");
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_same_output(name, &expected, &actual);
    }
}
