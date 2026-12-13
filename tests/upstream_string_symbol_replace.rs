// SPDX-License-Identifier: BSD-3-Clause

//! `String.prototype.replace` and `replaceAll` with a script `Symbol.replace`:
//! getter order, receiver/arguments, validation, errors and default paths.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + fn()); }
    catch (e) { print(label + ":throw:" + String(e)); }
}
show("errNumber", () => "a".replace({ [Symbol.replace]: 42 }, "x"));
show("errNumberAll", () => "a".replaceAll({ [Symbol.replace]: 42 }, "x"));
show("nullToString", () => "aXb".replace({ [Symbol.replace]: null, toString() { return "X"; } }, "-"));
show("undefinedToStringAll", () => "aXbXc".replaceAll({ [Symbol.replace]: undefined, toString() { return "X"; } }, "-"));
show("custom", () => "abc".replace({ [Symbol.replace]() { return "custom"; } }, "x"));
show("customAll", () => "abc".replaceAll({ [Symbol.replace]() { return "customAll"; } }, "x"));
show("defaultRegex", () => "aba".replace(/a/, "X"));
show("defaultRegexAll", () => "aba".replaceAll(/a/g, "X"));
show("defaultString", () => "aba".replace("a", "X"));
show("defaultStringAll", () => "aba".replaceAll("a", "X"));
show("defaultDollar", () => "abc".replace(/b/, "[$&]"));
let log = [];
let target = {
    get [Symbol.replace]() {
        log.push("get");
        return function (string, replacement) {
            log.push("call:" + (this === target) + ":" + string + ":" + replacement);
            return [string, replacement, String(this === target)];
        };
    }
};
show("order", () => JSON.stringify("abc".replace((log.push("search"), target), (log.push("replacement"), "R"))) + ":" + log.join(","));
show("getterThrow", () => {
    "x".replace({ get [Symbol.replace]() { throw new Error("getter boom"); } }, "y");
});
show("callThrow", () => {
    "x".replace({ [Symbol.replace]() { throw new Error("call boom"); } }, "y");
});
show("allNonGlobal", () => "a".replaceAll(/a/, "x"));
show("allNonGlobalCustom", () => {
    let object = {
        [Symbol.match]: true,
        get flags() { return "i"; },
        get [Symbol.replace]() { throw new Error("should not read"); }
    };
    return "a".replaceAll(object, "x");
});
let orderLog = [];
let generic = {
    get [Symbol.match]() { orderLog.push("match"); return true; },
    get flags() { orderLog.push("flags"); return "g"; },
    get [Symbol.replace]() {
        orderLog.push("replace");
        return function () { orderLog.push("call"); return "G"; };
    }
};
show("allGeneric", () => "a".replaceAll(generic, "x") + ":" + orderLog.join(","));
let noMatchLog = [];
let noMatch = {
    get [Symbol.match]() { noMatchLog.push("match"); return false; },
    get [Symbol.replace]() {
        noMatchLog.push("replace");
        return function () { return "N"; };
    }
};
show("allNoMatch", () => "a".replaceAll(noMatch, "x") + ":" + noMatchLog.join(","));
RegExp.prototype[Symbol.replace] = function () { return "override"; };
show("overrideRegex", () => "abc".replace(/b/, "x"));
show("overrideRegexAll", () => "abc".replaceAll(/b/g, "x"));
"#;

const EXPECTED: &[&str] = &[
    "errNumber:throw:TypeError: @@replace method is not callable",
    "errNumberAll:throw:TypeError: @@replace method is not callable",
    "nullToString:a-b",
    "undefinedToStringAll:a-b-c",
    "custom:custom",
    "customAll:customAll",
    "defaultRegex:Xba",
    "defaultRegexAll:XbX",
    "defaultString:Xba",
    "defaultStringAll:XbX",
    "defaultDollar:a[b]c",
    r#"order:["abc","R","true"]:search,replacement,get,call:true:abc:R"#,
    "getterThrow:throw:Error: getter boom",
    "callThrow:throw:Error: call boom",
    "allNonGlobal:throw:TypeError: String.prototype.replaceAll argument must not be a non-global regular expression",
    "allNonGlobalCustom:throw:TypeError: String.prototype.replaceAll argument must not be a non-global regular expression",
    "allGeneric:G:match,flags,replace,call",
    "allNoMatch:N:match,replace",
    "overrideRegex:override",
    "overrideRegexAll:override",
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
        .expect("run Symbol.replace shell")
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
fn replace_symbol_dispatch_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust Symbol.replace", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn replace_symbol_dispatch_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native Symbol.replace", &expected);
    assert_success("rust Symbol.replace", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
