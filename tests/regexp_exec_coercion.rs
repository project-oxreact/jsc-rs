// SPDX-License-Identifier: BSD-3-Clause

//! `RegExp.prototype.exec` argument coercion: observable `ToString` through
//! `toString`, `valueOf` and `Symbol.toPrimitive`, symbol exceptions, and the
//! order relative to the built-in matcher's `lastIndex` read.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
show("basic", () => { let m = /a/.exec("ba"); return [m[0], m.index]; });
show("miss", () => /a/.exec("zz"));
show("lastIndex", () => { let r = /a/g; r.lastIndex = 1; let m = r.exec("ba"); return [m.index, r.lastIndex]; });
show("toString", () => {
    let log = [];
    let arg = { toString() { log.push("toString"); return "ba"; } };
    let m = /a/.exec(arg);
    return [m[0], m.index, log.join(",")];
});
show("valueOf", () => {
    let log = [];
    let arg = { toString() { log.push("toString"); return {}; }, valueOf() { log.push("valueOf"); return "ba"; } };
    let m = /a/.exec(arg);
    return [m[0], log.join(",")];
});
show("toPrimitive", () => {
    let log = [];
    let arg = { [Symbol.toPrimitive](hint) { log.push(hint); return "ba"; } };
    let m = /a/.exec(arg);
    return [m[0], log.join(",")];
});
show("symbol", () => /a/.exec(Symbol("s")));
show("boxedSymbol", () => /a/.exec(Object(Symbol("s"))));
show("toStringThrows", () => {
    let arg = { toString() { throw new RangeError("arg"); } };
    return /a/.exec(arg);
});
show("toStringSymbol", () => {
    let arg = { toString() { return Symbol(); } };
    return /a/.exec(arg);
});
show("conversionOnce", () => {
    let calls = 0;
    let arg = { toString() { calls++; return "a"; } };
    /a/.exec(arg);
    return calls;
});
show("coercionSetsLastIndex", () => {
    let r = /a/g;
    let arg = { toString() { r.lastIndex = 2; return "aaa"; } };
    let m = r.exec(arg);
    return [m.index, r.lastIndex];
});
show("coercionResetsLastIndex", () => {
    let r = /a/g;
    r.lastIndex = 2;
    let arg = { toString() { r.lastIndex = 0; return "aaa"; } };
    let m = r.exec(arg);
    return [m.index, r.lastIndex];
});
show("throwKeepsLastIndex", () => {
    let r = /a/g;
    r.lastIndex = 1;
    let arg = { toString() { throw new RangeError("arg"); } };
    try { r.exec(arg); } catch (e) {}
    return r.lastIndex;
});
show("symbolKeepsLastIndex", () => {
    let r = /a/g;
    r.lastIndex = 1;
    try { r.exec(Symbol()); } catch (e) {}
    return r.lastIndex;
});
show("argBeforeLastIndexError", () => {
    let r = /a/g;
    r.lastIndex = { valueOf() { throw new RangeError("lastIndex"); } };
    let arg = { toString() { throw new RangeError("arg"); } };
    return r.exec(arg);
});
show("nonGlobal", () => {
    let log = [];
    let arg = { toString() { log.push("toString"); return "a"; } };
    let r = /a/;
    let m = r.exec(arg);
    return [m.index, r.lastIndex, log.join(",")];
});
show("sticky", () => {
    let r = /a/y;
    r.lastIndex = 1;
    let m = r.exec("ba");
    return [m.index, r.lastIndex];
});
show("stickyMiss", () => {
    let r = /a/y;
    r.lastIndex = 1;
    let m = r.exec("bb");
    return [m, r.lastIndex];
});
show("customArray", () => {
    let a = ["x"];
    a.toString = function () { return "a"; };
    return [/a/.exec(a)[0], /x/.exec(a)];
});
show("customTyped", () => {
    let a = new Uint8Array([9]);
    a.toString = function () { return "a"; };
    return [/a/.exec(a)[0], /9/.exec(a)];
});
show("boxedString", () => /a/.exec(Object("ba"))[0]);
show("undefinedArgument", () => /undefined/.exec().index);
show("numberArgument", () => /2/.exec(12)[0]);
"#;

const EXPECTED: &[&str] = &[
    r#"basic:["a",1]"#,
    "miss:null",
    "lastIndex:[1,2]",
    r#"toString:["a",1,"toString"]"#,
    r#"valueOf:["a","toString,valueOf"]"#,
    r#"toPrimitive:["a","string"]"#,
    "symbol:TypeError:Cannot convert a symbol to a string",
    "boxedSymbol:TypeError:Cannot convert a symbol to a string",
    "toStringThrows:RangeError:arg",
    "toStringSymbol:TypeError:Cannot convert a symbol to a string",
    "conversionOnce:1",
    "coercionSetsLastIndex:[2,3]",
    "coercionResetsLastIndex:[0,1]",
    "throwKeepsLastIndex:1",
    "symbolKeepsLastIndex:1",
    "argBeforeLastIndexError:RangeError:arg",
    r#"nonGlobal:[0,0,"toString"]"#,
    "sticky:[1,2]",
    "stickyMiss:[null,0]",
    r#"customArray:["a",null]"#,
    r#"customTyped:["a",null]"#,
    r#"boxedString:"a""#,
    "undefinedArgument:0",
    r#"numberArgument:"2""#,
];

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&std::path::Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run RegExp exec shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn exec_coercion_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust RegExp exec coercion", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn exec_coercion_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native RegExp exec coercion", &expected);
    assert_success("rust RegExp exec coercion", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn exec_coercion_corpus_matches_native() {
    let script = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const regexes = [
    function () { return /a/; },
    function () { return /a/g; },
    function () { return /a/y; },
    function () { return /(a)/g; },
];
const arguments_ = [
    function () { return "ba"; },
    function () { return undefined; },
    function () { return 12; },
    function () { return { toString() { return "ba"; } }; },
    function () { return { [Symbol.toPrimitive]() { return "aa"; } }; },
    function () { return Symbol("s"); },
    function () { return { toString() { throw new RangeError("arg"); } }; },
    function (r) { return { toString() { r.lastIndex = 2; return "aaa"; } }; },
];
for (let kind = 0; kind < regexes.length; kind++) {
    for (let index = 0; index < arguments_.length; index++) {
        show(kind + ":" + index, function () {
            let r = regexes[kind]();
            r.lastIndex = 1;
            let m = r.exec(arguments_[index](r));
            return [m === null ? null : m[0], m === null ? null : m.index, r.lastIndex];
        });
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
    assert_success("native exec coercion corpus", &expected);
    assert_success("rust exec coercion corpus", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
