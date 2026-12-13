// SPDX-License-Identifier: BSD-3-Clause

//! `RegExp.prototype.compile`: observable pattern and flags conversion, source
//! and flag updates, `lastIndex` reset, invalid receivers, and recompilation
//! failures that leave the old matcher and index intact.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
show("basic", () => {
    let r = /a/g;
    r.lastIndex = 3;
    let v = r.compile("b", "iy");
    return [v === r, r.source, r.flags, r.lastIndex, r.test("B")];
});
show("empty", () => {
    let r = /a/;
    r.compile();
    return [r.source, r.flags, r.lastIndex, r.test(" ")];
});
show("emptyString", () => { let r = /a/; r.compile(""); return [r.source, r.flags]; });
show("undefinedPatternWithFlags", () => { let r = /a/; r.compile(undefined, "g"); return [r.source, r.flags]; });
show("nullPattern", () => { let r = /a/; r.compile(null); return [r.source, r.test("null")]; });
show("numberPattern", () => { let r = /a/; r.compile(12); return [r.source, r.test("12")]; });
show("fromRegex", () => {
    let r = /a/;
    r.lastIndex = 2;
    let v = r.compile(/b/gi);
    return [v === r, r.source, r.flags, r.lastIndex];
});
show("fromRegexLastIndex", () => {
    let r = /a/g;
    r.lastIndex = 5;
    let s = /b/g;
    s.lastIndex = 4;
    r.compile(s);
    return [r.lastIndex, r.test("b")];
});
show("fromRegexUndefinedFlags", () => { let r = /a/; r.compile(/b/g, undefined); return [r.source, r.flags]; });
show("fromRegexNullFlags", () => { let r = /a/; return r.compile(/b/, null); });
show("fromRegexOverrideSource", () => {
    let r = /a/;
    let s = /b/g;
    Object.defineProperty(s, "source", { value: "z" });
    Object.defineProperty(s, "flags", { value: "i" });
    r.compile(s);
    return [r.source, r.flags];
});
show("patternToString", () => {
    let log = [];
    let r = /a/;
    let p = { toString() { log.push("p"); return "b"; } };
    r.compile(p);
    return [r.source, log.join(",")];
});
show("flagsToString", () => {
    let log = [];
    let r = /a/;
    let f = { toString() { log.push("f"); return "gi"; } };
    r.compile("b", f);
    return [r.source, r.flags, log.join(",")];
});
show("order", () => {
    let log = [];
    let p = { toString() { log.push("p"); return "b"; } };
    let f = { toString() { log.push("f"); return "g"; } };
    let r = /a/;
    r.compile(p, f);
    return log.join(",");
});
show("toPrimitive", () => {
    let log = [];
    let r = /a/;
    let p = { [Symbol.toPrimitive](hint) { log.push(hint); return "b"; } };
    r.compile(p);
    return [r.source, log.join(",")];
});
show("patternThrows", () => {
    let r = /a/;
    let p = { toString() { throw new RangeError("pattern"); } };
    return r.compile(p);
});
show("flagsThrows", () => {
    let r = /a/;
    let f = { toString() { throw new RangeError("flags"); } };
    return r.compile("b", f);
});
show("patternSymbol", () => { let r = /a/; return r.compile(Symbol("p")); });
show("flagsSymbol", () => { let r = /a/; return r.compile("b", Symbol("f")); });
show("invalidFlagsKeeps", () => {
    let r = /a/g;
    r.lastIndex = 3;
    try { r.compile("b", "q"); } catch (e) {}
    return [r.source, r.flags, r.lastIndex, JSON.stringify(r.exec("ba"))];
});
show("invalidPatternKeeps", () => {
    let r = /a/g;
    r.lastIndex = 3;
    try { r.compile("("); } catch (e) {}
    return [r.source, r.flags, r.lastIndex, JSON.stringify(r.exec("ba"))];
});
show("badBothOrder", () => {
    let log = [];
    let p = { toString() { log.push("p"); return "("; } };
    let f = { toString() { log.push("f"); return "q"; } };
    let r = /a/;
    try { r.compile(p, f); } catch (e) { return [e.name, e.message, log.join(",")]; }
});
show("invalidFlagsAfterConversion", () => {
    let log = [];
    let p = { toString() { log.push("p"); return "b"; } };
    let f = { toString() { log.push("f"); return "q"; } };
    let r = /a/;
    try { r.compile(p, f); } catch (e) {}
    return log.join(",");
});
show("flagProperties", () => {
    let r = /a/;
    r.compile("b", "gimsy");
    return [r.global, r.ignoreCase, r.multiline, r.dotAll, r.sticky, r.unicode, r.flags];
});
show("fromRegexFlags", () => {
    let r = /a/;
    r.compile(/b/dgimsuy);
    return [r.hasIndices, r.global, r.ignoreCase, r.multiline, r.dotAll, r.sticky, r.unicode, r.flags];
});
show("oldExecUsesNewMatcher", () => {
    let r = /a/g;
    r.compile("b", "g");
    return [r.test("a"), r.test("b"), r.lastIndex];
});
show("escapeSlash", () => { let r = /a/; r.compile("/"); return [r.source, r.test("/")]; });
show("escapeNewline", () => { let r = /a/; r.compile("\n"); return [r.source, r.test("\n")]; });
show("fakeReceiver", () => { let o = Object.create(RegExp.prototype); return o.compile("a"); });
show("plainReceiver", () => { let o = {}; return o.compile("a"); });
show("prototypeReceiver", () => RegExp.prototype.compile("a"));
show("fakeReceiverSkipsConversion", () => {
    let log = [];
    let o = Object.create(RegExp.prototype);
    try { o.compile({ toString() { log.push("p"); return "a"; } }); } catch (e) {}
    return log.join(",");
});
show("readonlyLastIndex", () => {
    let r = /a/g;
    Object.defineProperty(r, "lastIndex", { writable: false });
    return r.compile("b");
});
"#;

const EXPECTED: &[&str] = &[
    r#"basic:[true,"b","iy",0,true]"#,
    r#"empty:["(?:)","",0,true]"#,
    r#"emptyString:["(?:)",""]"#,
    r#"undefinedPatternWithFlags:["(?:)","g"]"#,
    r#"nullPattern:["null",true]"#,
    r#"numberPattern:["12",true]"#,
    r#"fromRegex:[true,"b","gi",0]"#,
    r#"fromRegexLastIndex:[0,true]"#,
    r#"fromRegexUndefinedFlags:["b","g"]"#,
    r#"fromRegexNullFlags:TypeError:"Cannot supply flags when constructing one RegExp from another.""#,
    r#"fromRegexOverrideSource:["b","g"]"#,
    r#"patternToString:["b","p"]"#,
    r#"flagsToString:["b","gi","f"]"#,
    r#"order:"p,f""#,
    r#"toPrimitive:["b","string"]"#,
    r#"patternThrows:RangeError:"pattern""#,
    r#"flagsThrows:RangeError:"flags""#,
    r#"patternSymbol:TypeError:"Cannot convert a symbol to a string""#,
    r#"flagsSymbol:TypeError:"Cannot convert a symbol to a string""#,
    r#"invalidFlagsKeeps:["a","g",3,"null"]"#,
    r#"invalidPatternKeeps:["a","g",3,"null"]"#,
    r#"badBothOrder:["SyntaxError","Invalid flags supplied to RegExp constructor.","p,f"]"#,
    r#"invalidFlagsAfterConversion:"p,f""#,
    r#"flagProperties:[true,true,true,true,true,false,"gimsy"]"#,
    r#"fromRegexFlags:[true,true,true,true,true,true,true,"dgimsuy"]"#,
    r#"oldExecUsesNewMatcher:[false,true,1]"#,
    r#"escapeSlash:["\\/",true]"#,
    r#"escapeNewline:["\\n",true]"#,
    r#"fakeReceiver:TypeError:"Type error""#,
    r#"plainReceiver:TypeError:"o.compile is not a function. (In 'o.compile(\"a\")', 'o.compile' is undefined)""#,
    r#"prototypeReceiver:TypeError:"Type error""#,
    r#"fakeReceiverSkipsConversion:"""#,
    r#"readonlyLastIndex:TypeError:"Attempted to assign to readonly property.""#,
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
        .expect("run RegExp compile shell")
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
fn compile_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust RegExp compile", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn compile_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native RegExp compile", &expected);
    assert_success("rust RegExp compile", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn compile_corpus_matches_native() {
    let script = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const patterns = [
    function () { return "a"; },
    function () { return "b"; },
    function () { return ""; },
    function () { return "("; },
    function () { return { toString() { return "a"; } }; },
    function () { return { toString() { throw new RangeError("pattern"); } }; },
    function () { return /c/g; },
    function () { return /d/iy; },
];
const flags = [
    function () { return undefined; },
    function () { return "g"; },
    function () { return "gi"; },
    function () { return "q"; },
    function () { return { toString() { return "m"; } }; },
];
for (let p = 0; p < patterns.length; p++) {
    for (let f = 0; f < flags.length; f++) {
        show(p + ":" + f, function () {
            let r = /z/;
            r.lastIndex = 1;
            try {
                r.compile(patterns[p](), flags[f]());
            } catch (e) {
                return [e.name, e.message, r.source, r.flags, r.lastIndex, r.test("a")];
            }
            return [r.source, r.flags, r.lastIndex, r.test("a")];
        });
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
    assert_success("native compile corpus", &expected);
    assert_success("rust compile corpus", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
