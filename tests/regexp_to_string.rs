// SPDX-License-Identifier: BSD-3-Clause

//! `RegExp.prototype.toString`: observable `source` then `flags` reads,
//! ordinary string conversion of both, custom getters, exceptions, symbol
//! rejection and the generic `.call` form over script receivers.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
show("basic", () => /a/gi.toString());
show("empty", () => / /.toString());
show("prototype", () => RegExp.prototype.toString());
show("plainDirect", () => ({ source: "a", flags: "g" }).toString());
show("fakeDirect", () => Object.create(RegExp.prototype).toString());
show("fakeOwnDirect", () => {
    let o = Object.create(RegExp.prototype);
    Object.defineProperty(o, "source", { value: "a" });
    Object.defineProperty(o, "flags", { value: "g" });
    return o.toString();
});
show("callPlain", () => RegExp.prototype.toString.call({ source: "a", flags: "g" }));
show("callRegex", () => RegExp.prototype.toString.call(/a/gi));
show("callEmpty", () => RegExp.prototype.toString.call({}));
show("callArgumentsIgnored", () => RegExp.prototype.toString.call({ source: "a", flags: "g" }, 1, 2));
show("primitive", () => RegExp.prototype.toString.call(1));
show("symbolPrimitive", () => RegExp.prototype.toString.call(Symbol()));
show("nullReceiver", () => RegExp.prototype.toString.call(null));
show("undefinedReceiver", () => RegExp.prototype.toString.call());
show("getterOrder", () => {
    let log = [];
    let o = {
        get source() { log.push("source"); return "a"; },
        get flags() { log.push("flags"); return "g"; }
    };
    return [RegExp.prototype.toString.call(o), log.join(",")];
});
show("regexGetterOrder", () => {
    let log = [];
    let r = /a/g;
    Object.defineProperty(r, "source", { get() { log.push("source"); return "x"; } });
    Object.defineProperty(r, "flags", { get() { log.push("flags"); return "y"; } });
    return [r.toString(), log.join(",")];
});
show("sourceToString", () => {
    let log = [];
    let o = { source: { toString() { log.push("source"); return "a"; } }, flags: "g" };
    return [RegExp.prototype.toString.call(o), log.join(",")];
});
show("flagsToString", () => {
    let log = [];
    let o = { source: "a", flags: { toString() { log.push("flags"); return "g"; } } };
    return [RegExp.prototype.toString.call(o), log.join(",")];
});
show("sourceToPrimitive", () => {
    let log = [];
    let o = {
        source: { [Symbol.toPrimitive](hint) { log.push("s:" + hint); return "a"; } },
        flags: { [Symbol.toPrimitive](hint) { log.push("f:" + hint); return "g"; } }
    };
    return [RegExp.prototype.toString.call(o), log.join(",")];
});
show("sourceValueOf", () => {
    let log = [];
    let o = {
        source: { toString() { log.push("toString"); return {}; }, valueOf() { log.push("valueOf"); return "a"; } },
        flags: "g"
    };
    return [RegExp.prototype.toString.call(o), log.join(",")];
});
show("sourceSymbol", () => RegExp.prototype.toString.call({ source: Symbol(), flags: "g" }));
show("flagsSymbol", () => RegExp.prototype.toString.call({ source: "a", flags: Symbol() }));
show("sourceThrows", () => {
    let o = { get source() { throw new RangeError("source"); }, flags: "g" };
    return RegExp.prototype.toString.call(o);
});
show("flagsThrows", () => {
    let o = { source: "a", get flags() { throw new RangeError("flags"); } };
    return RegExp.prototype.toString.call(o);
});
show("sourceThrowsSkipsFlags", () => {
    let log = [];
    let o = {
        get source() { log.push("source"); throw new RangeError("source"); },
        get flags() { log.push("flags"); return "g"; }
    };
    try { RegExp.prototype.toString.call(o); } catch (e) {}
    return log.join(",");
});
show("sourceSymbolSkipsFlags", () => {
    let log = [];
    let o = { source: Symbol(), get flags() { log.push("flags"); return "g"; } };
    try { RegExp.prototype.toString.call(o); } catch (e) {}
    return log.join(",");
});
show("undefinedValues", () => RegExp.prototype.toString.call({ source: undefined, flags: undefined }));
show("nullValues", () => RegExp.prototype.toString.call({ source: null, flags: null }));
show("numberValues", () => RegExp.prototype.toString.call({ source: 1, flags: 2 }));
"#;

const EXPECTED: &[&str] = &[
    r#"basic:"/a/gi""#,
    r#"empty:"/ /""#,
    r#"prototype:"/(?:)/""#,
    r#"plainDirect:"[object Object]""#,
    r#"fakeDirect:TypeError:"The RegExp.prototype.source getter can only be called on a RegExp object""#,
    r#"fakeOwnDirect:"/a/g""#,
    r#"callPlain:"/a/g""#,
    r#"callRegex:"/a/gi""#,
    r#"callEmpty:"/undefined/undefined""#,
    r#"callArgumentsIgnored:"/a/g""#,
    r#"primitive:TypeError:"Type error""#,
    r#"symbolPrimitive:TypeError:"Type error""#,
    r#"nullReceiver:TypeError:"Type error""#,
    r#"undefinedReceiver:TypeError:"Type error""#,
    r#"getterOrder:["/a/g","source,flags"]"#,
    r#"regexGetterOrder:["/x/y","source,flags"]"#,
    r#"sourceToString:["/a/g","source"]"#,
    r#"flagsToString:["/a/g","flags"]"#,
    r#"sourceToPrimitive:["/a/g","s:string,f:string"]"#,
    r#"sourceValueOf:["/a/g","toString,valueOf"]"#,
    r#"sourceSymbol:TypeError:"Cannot convert a symbol to a string""#,
    r#"flagsSymbol:TypeError:"Cannot convert a symbol to a string""#,
    r#"sourceThrows:RangeError:"source""#,
    r#"flagsThrows:RangeError:"flags""#,
    r#"sourceThrowsSkipsFlags:"source""#,
    r#"sourceSymbolSkipsFlags:"""#,
    r#"undefinedValues:"/undefined/undefined""#,
    r#"nullValues:"/null/null""#,
    r#"numberValues:"/1/2""#,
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
        .expect("run RegExp toString shell")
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
fn to_string_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust RegExp toString", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn to_string_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native RegExp toString", &expected);
    assert_success("rust RegExp toString", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn to_string_corpus_matches_native() {
    let script = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const receivers = [
    function () { return /a/g; },
    function () { return Object.create(RegExp.prototype); },
    function () { return {}; },
];
const sources = [
    function () { return "a"; },
    function () { return { toString() { return "b"; } }; },
    function () { return Symbol(); },
];
const flags = [
    function () { return "g"; },
    function () { return { toString() { return "i"; } }; },
    function () { return Symbol(); },
];
for (let r = 0; r < receivers.length; r++) {
    for (let s = 0; s < sources.length; s++) {
        for (let f = 0; f < flags.length; f++) {
            show(r + ":" + s + ":" + f, function () {
                let receiver = receivers[r]();
                Object.defineProperty(receiver, "source", { value: sources[s](), configurable: true });
                Object.defineProperty(receiver, "flags", { value: flags[f](), configurable: true });
                return RegExp.prototype.toString.call(receiver);
            });
        }
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
    assert_success("native RegExp toString corpus", &expected);
    assert_success("rust RegExp toString corpus", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
