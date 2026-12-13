// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.join` and its `.call`/`.apply` forms over arrays and
//! array-like receivers.
//!
//! The lowering captures length before separator conversion, then reads and
//! converts elements in order. The fixed script pins sparse objects, script
//! getters, separator side effects, abrupt completion, cycles and override
//! behavior. Ignored tests compare a bounded generated corpus and the pinned
//! join mutation stress with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test array_join_call -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
show("basic", () => [1,2,3].join("-"));
show("holes", () => [1,,3,undefined,null].join("-"));
show("default", () => [1,2].join());
show("nullsep", () => [1,2].join(null));
show("arraysep", () => [1,2].join([3,4]));
show("objsep", () => { let log=[]; let sep={toString(){log.push("sep");return "|"}}; let r=[1,2].join(sep); return [r,log]; });
show("call", () => Array.prototype.join.call({0:"a",1:"b",length:2},"-"));
show("stringcall", () => Array.prototype.join.call("abc","-"));
show("apply", () => Array.prototype.join.apply({0:"a",1:"b",length:2},["-"]));
show("stringapply", () => Array.prototype.join.apply("abc",["-"]));
show("sparse", () => Array.prototype.join.call({length:3,1:"x"},"-"));
show("getter", () => { let log=[]; let o={length:2}; Object.defineProperty(o,"0",{get(){log.push("g0");return "a"}}); Object.defineProperty(o,"1",{get(){log.push("g1");return "b"}}); let r=Array.prototype.join.call(o,"-"); return [r,log]; });
show("callseporder", () => { let log=[]; let o={0:"a",1:"b",length:2}; let sep={toString(){log.push("sep");o[0]="z";o.length=1;return "-"}}; let r=Array.prototype.join.call(o,sep); return [r,log,o.length]; });
show("throwget", () => { let o={length:1}; Object.defineProperty(o,"0",{get(){throw new RangeError("g")}}); return Array.prototype.join.call(o); });
show("throwsep", () => { let sep={toString(){throw new RangeError("s")}}; return [1,2].join(sep); });
show("cycle", () => { let a=[]; a[0]=a; return a.join(); });
show("mutual", () => { let a=[], b=[]; a[0]=b; b[0]=a; return a.join("-"); });
show("objstr", () => [{toString(){return "X"}}].join("-"));
show("nested", () => [[1,2],[3]].join("-"));
show("override", () => { let a=[1,2]; a.join=function(){return "O"}; return a.join("-"); });
show("protooverride", () => { let old=Array.prototype.join; Array.prototype.join=function(){return "P"}; let v=[1,2].join(); Array.prototype.join=old; return v; });
"#;

const EXPECTED: &str = r#"basic:"1-2-3"
holes:"1--3--"
default:"1,2"
nullsep:"1null2"
arraysep:"13,42"
objsep:["1|2",["sep"]]
call:"a-b"
stringcall:"a-b-c"
apply:"a-b"
stringapply:"a-b-c"
sparse:"-x-"
getter:["a-b",["g0","g1"]]
callseporder:["z-b",["sep"],1]
throwget:RangeError:g
throwsep:RangeError:s
cycle:RangeError:Maximum call stack size exceeded.
mutual:RangeError:Maximum call stack size exceeded.
objstr:"X"
nested:"1,2-3"
override:"O"
protooverride:"P"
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

fn rust_shell() -> &'static OsStr {
    OsStr::new(env!("CARGO_BIN_EXE_jsc"))
}

#[test]
fn join_call_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed join", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_join_call_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = [
    [1,2,3], [1,,3,undefined,null], [], [[1,2],[3]], [{toString(){return "X"}}],
    {0:"a",1:"b",length:2}, {length:3,1:"x"}, {length:0},
];
for (let i = 0; i < receivers.length; i++) {
    show("r" + i, function () { return Array.prototype.join.call(receivers[i], "-"); });
}
show("sparse-getter", function () {
    let log = [];
    let o = { length: 2 };
    Object.defineProperty(o, "0", { get() { log.push("g0"); return "a"; } });
    Object.defineProperty(o, "1", { get() { log.push("g1"); throw new RangeError("g1"); } });
    try { Array.prototype.join.call(o, "-"); }
    catch (e) { return [e.name, e.message, log]; }
    return ["no-throw", log];
});
show("separator-mutates", function () {
    let log = [];
    let o = { 0: "a", 1: "b", 2: "c", length: 3 };
    let sep = { toString() { log.push("sep"); o.length = 1; return "-"; } };
    return [Array.prototype.join.call(o, sep), log, o.length];
});
show("separator-grows", function () {
    let log = [];
    let o = { 0: "a", 1: "b", length: 2 };
    let sep = { toString() { log.push("sep"); o[2] = "c"; o.length = 3; return "-"; } };
    return [Array.prototype.join.call(o, sep), log, o.length];
});
show("separator-throws", function () {
    let sep = { toString() { throw new RangeError("sep"); } };
    return Array.prototype.join.call({0:"a",length:1}, sep);
});
show("cycle", function () { let a=[]; a[0]=a; return a.join(); });
show("apply", function () { return Array.prototype.join.apply("abc", ["-"]); });
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("join call corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_join_separator_mutation_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/array-join-dfg-tostring-mutation.js");
    let source = fs::read_to_string(&path).expect("read pinned join stress");
    assert!(
        source.contains("i < testLoopCount"),
        "pinned stress no longer contains testLoopCount"
    );
    let source = source.replace("i < testLoopCount", "i < 100");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output("array-join-dfg-tostring-mutation.js", &expected, &actual);
}
