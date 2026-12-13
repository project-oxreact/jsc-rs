// SPDX-License-Identifier: BSD-3-Clause

//! `RegExp.prototype.test` dispatch through an overridden `exec`.
//!
//! The runtime checks the receiver, converts the argument, reads `exec`, calls
//! it when callable, and validates its null-or-object result. The fixed script
//! pins call order and every result/error shape. Ignored tests compare a bounded
//! generated corpus and applicable pinned JSC stress files with the native
//! shell. Adaptations only bound loops and remove JIT-only recompilation checks;
//! every adaptation marker is asserted.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test regexp_test_dispatch -- --ignored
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
show("own-null", () => { let r=/a/; let calls=0; r.exec=function(s){calls++;return null}; let v=r.test("a"); return [v,calls]; });
show("own-object", () => { let r=/a/; let calls=0; r.exec=function(s){calls++;return {}}; let v=r.test("a"); return [v,calls]; });
show("own-undefined", () => { let r=/a/; r.exec=function(){return undefined}; return r.test("a"); });
show("own-number", () => { let r=/a/; r.exec=function(){return 1}; return r.test("a"); });
show("own-symbol", () => { let r=/a/; r.exec=function(){return Symbol()}; return r.test("a"); });
show("own-throw", () => { let r=/a/; r.exec=function(){throw new RangeError("boom")}; return r.test("a"); });
show("noncallable", () => { let r=/a/; r.exec=1; return r.test("a"); });
show("fake", () => { let f=Object.create(RegExp.prototype); f.exec=function(){return null}; return f.test("x"); });
show("plain", () => ({}).test("x"));
show("prototype-receiver", () => RegExp.prototype.test({}));
show("proto-exec", () => { let old=RegExp.prototype.exec; RegExp.prototype.exec=function(){return null}; let r=/a/; let v=r.test("a"); RegExp.prototype.exec=old; return v; });
show("getter-order", () => {
    let log=[];
    let proto = { get exec() { log.push("get"); return function(){ log.push("call"); return null; }; } };
    Object.setPrototypeOf(proto, RegExp.prototype);
    let r = Object.create(proto);
    let v = r.test((log.push("argument"), "a"));
    return [v, log.join(",")];
});
show("argument-coercion", () => [ /undefined/.test(), /null/.test(null), /12/.test(12), /a,b/.test(["a","b"]) ]);
show("arg-toString", () => { let log=[]; let arg={toString(){log.push("toString");return "a"}}; return [/a/.test(arg), log.join(",")]; });
show("arg-toPrimitive", () => { let log=[]; let arg={[Symbol.toPrimitive](hint){log.push(hint);return "a"}}; return [/a/.test(arg), log.join(",")]; });
show("arg-valueOf", () => { let log=[]; let arg={toString(){log.push("toString");return {}},valueOf(){log.push("valueOf");return "a"}}; return [/a/.test(arg), log.join(",")]; });
show("arg-toString-throws", () => { let arg={toString(){throw new RangeError("arg boom")}}; return /a/.test(arg); });
show("arg-order", () => {
    let log=[];
    let arg={toString(){log.push("toString");return "a"}};
    let r=/a/;
    r.exec=function(s){log.push("exec:"+s);return null};
    return [r.test(arg), log.join(",")];
});
show("arg-throws-before-exec", () => {
    let log=[];
    let arg={toString(){log.push("toString");throw new RangeError("arg boom")}};
    let r=/a/;
    r.exec=function(){log.push("exec");return null};
    try { r.test(arg); } catch (e) {}
    return log.join(",");
});
show("arg-symbol", () => /a/.test(Symbol("s")));
show("arg-boxed-symbol", () => /a/.test(Object(Symbol("s"))));
show("arg-custom-array", () => { let a=["x"]; a.toString=function(){return "a"}; return [/a/.test(a), /x/.test(a)]; });
show("arg-custom-typed", () => { let a=new Uint8Array([9]); a.toString=function(){return "a"}; return [/a/.test(a), /9/.test(a)]; });
"#;

const EXPECTED: &str = r#"own-null:[false,1]
own-object:[true,1]
own-undefined:TypeError:The result of RegExp exec must be null or an object
own-number:TypeError:The result of RegExp exec must be null or an object
own-symbol:TypeError:The result of RegExp exec must be null or an object
own-throw:RangeError:boom
noncallable:true
fake:false
plain:TypeError:({}).test is not a function. (In '({}).test("x")', '({}).test' is undefined)
prototype-receiver:TypeError:Builtin RegExp exec can only be called on a RegExp object
proto-exec:false
getter-order:[false,"argument,get,call"]
argument-coercion:[true,true,true,true]
arg-toString:[true,"toString"]
arg-toPrimitive:[true,"string"]
arg-valueOf:[true,"toString,valueOf"]
arg-toString-throws:RangeError:arg boom
arg-order:[false,"toString,exec:a"]
arg-throws-before-exec:"toString"
arg-symbol:TypeError:Cannot convert a symbol to a string
arg-boxed-symbol:TypeError:Cannot convert a symbol to a string
arg-custom-array:[true,false]
arg-custom-typed:[true,false]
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

fn webkit_stress(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

fn assert_bounded(source: &str, pinned: &str, replacement: &str) -> String {
    assert!(source.contains(pinned), "pinned text missing: {pinned}");
    source.replacen(pinned, replacement, 1)
}

#[test]
fn test_dispatch_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed test dispatch", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn fixed_test_dispatch_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(rust_shell(), None, SCRIPT);
    assert_same_output("fixed test dispatch", &expected, &actual);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_test_dispatch_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const behaviors = [
    ["null", function () { return null; }],
    ["object", function () { return {}; }],
    ["undefined", function () { return undefined; }],
    ["number", function () { return 1; }],
    ["string", function () { return "x"; }],
    ["symbol", function () { return Symbol(); }],
    ["throw", function () { throw new RangeError("boom"); }],
];
const arguments_ = [
    "a", undefined, null, 12, ["a"], true,
    { toString() { return "a"; } },
    { [Symbol.toPrimitive](hint) { return hint; } },
    { toString() { return {}; }, valueOf() { return "a"; } },
    { toString() { throw new RangeError("arg"); } },
    Symbol("s"),
];
for (const [name, behavior] of behaviors) {
    for (let index = 0; index < arguments_.length; index++) {
        let argument = arguments_[index];
        show(name + ":" + index, function () {
            let r = /a/;
            let calls = 0;
            let thisValue = null;
            r.exec = function (s) {
                calls++;
                thisValue = this;
                return behavior.call(this, s);
            };
            let result = r.test(argument);
            return [result, calls, thisValue === r];
        });
    }
}
show("fallback-regexp", function () { let r = /a/; r.exec = 1; return [r.test("a"), r.test("b")]; });
show("fallback-fake", function () { let r = Object.create(RegExp.prototype); r.exec = 1; return r.test("a"); });
show("plain", function () { return ({}).test("a"); });
show("prototype-receiver", function () { return RegExp.prototype.test({}); });
show("getter-order", function () {
    let log = [];
    let proto = { get exec() { log.push("get"); return function () { log.push("call"); return null; }; } };
    Object.setPrototypeOf(proto, RegExp.prototype);
    let r = Object.create(proto);
    let result = r.test((log.push("argument"), "a"));
    return [result, log.join(",")];
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("test dispatch corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_own_exec_test_matches_native() {
    let path = webkit_stress("regexp-test-own-exec.js");
    let source = fs::read_to_string(&path).expect("read pinned own-exec stress");
    let source = assert_bounded(&source, "i < testLoopCount", "i < 100");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output("regexp-test-own-exec.js", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_exec_watchpoint_invalidation_matches_native() {
    let path = webkit_stress("regexp-test-exec-watchpoint-invalidation.js");
    let source = fs::read_to_string(&path).expect("read pinned exec-watchpoint stress");
    let source = assert_bounded(&source, "i < testLoopCount", "i < 100");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output(
        "regexp-test-exec-watchpoint-invalidation.js",
        &expected,
        &actual,
    );
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_non_regexp_receiver_test_matches_native() {
    let path = webkit_stress("regexp-prototype-test-on-non-regexp.js");
    let source = fs::read_to_string(&path).expect("read pinned non-regexp stress");
    let source = assert_bounded(&source, "i < 1e5", "i < 100");
    let recompile = "\nif (numberOfDFGCompiles(test) > 2)\n    throw new Error(\"too many recompiles: \" + numberOfDFGCompiles(test));\n";
    assert!(
        source.contains(recompile),
        "pinned stress no longer contains the JIT recompilation check"
    );
    let source = source.replacen(recompile, "\n", 1);
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &source);
    let actual = run_script(rust_shell(), None, &source);
    assert_same_output("regexp-prototype-test-on-non-regexp.js", &expected, &actual);
}
