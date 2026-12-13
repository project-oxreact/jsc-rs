// SPDX-License-Identifier: BSD-3-Clause

//! `String.prototype.match` with a script `Symbol.match`.
//!
//! These are the match cases of the pinned
//! `JSTests/stress/string-symbol-customization.js` plus observable order,
//! receiver and default-regexp cases. The full pinned file also runs as a
//! separate live test.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + fn()); }
    catch (e) { print(label + ":throw:" + String(e)); }
}
show("errNumber", () => "Cocoa".match({ [Symbol.match]: 42 }));
show("errObject", () => "Cocoa".match({ [Symbol.match]: {} }));
show("nullToString", () => JSON.stringify("Cocoa".match({ [Symbol.match]: null, toString() { return "C"; } })));
show("undefinedToString", () => JSON.stringify("Cocoa".match({ [Symbol.match]: undefined, toString() { return "C"; } })));
show("custom", () => "Cocoa".match({ [Symbol.match]() { return 42; } }));
show("defaultRegex", () => JSON.stringify("Cocoa".match(/C/)));
show("defaultGlobal", () => JSON.stringify("Cocoa".match(/o/g)));
show("defaultPrimitive", () => JSON.stringify("Cocoa".match("C")));
show("defaultUndefined", () => JSON.stringify("Cocoa".match()));
show("defaultNull", () => JSON.stringify("Cocoa".match(null)));
show("defaultObject", () => JSON.stringify("Cocoa".match({})));
let log = [];
let target = {
    get [Symbol.match]() {
        log.push("get");
        return function (string) {
            log.push("call:" + (this === target) + ":" + string);
            return 7;
        };
    }
};
show("order", () => "Cocoa".match((log.push("arg"), target)) + ":" + log.join(","));
show("getterThrow", () => {
    "x".match({ get [Symbol.match]() { throw new Error("getter boom"); } });
});
show("callThrow", () => {
    "x".match({ [Symbol.match]() { throw new Error("call boom"); } });
});
RegExp.prototype[Symbol.match] = function (string) { return "proto:" + this.constructor.name + ":" + string; };
show("overrideNull", () => "Cocoa".match({ [Symbol.match]: null }));
show("overrideUndefined", () => "Cocoa".match({ [Symbol.match]: undefined }));
show("overrideRegex", () => {
    let regexp = /a/g;
    regexp.lastIndex = 1;
    return "Cocoa".match(regexp) + ":" + regexp.lastIndex;
});
"#;

const EXPECTED: &[&str] = &[
    "errNumber:throw:TypeError: 42 is not a function",
    "errObject:throw:TypeError: Object is not a function",
    r#"nullToString:["C"]"#,
    r#"undefinedToString:["C"]"#,
    "custom:42",
    r#"defaultRegex:["C"]"#,
    r#"defaultGlobal:["o","o"]"#,
    r#"defaultPrimitive:["C"]"#,
    r#"defaultUndefined:[""]"#,
    "defaultNull:null",
    r#"defaultObject:["o"]"#,
    "order:7:arg,get,call:true:Cocoa",
    "getterThrow:throw:Error: getter boom",
    "callThrow:throw:Error: call boom",
    "overrideNull:proto:RegExp:Cocoa",
    "overrideUndefined:proto:RegExp:Cocoa",
    "overrideRegex:proto:RegExp:Cocoa:1",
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

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Symbol.match shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run Symbol.match file")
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
fn match_symbol_dispatch_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust Symbol.match", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn match_symbol_dispatch_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native Symbol.match", &expected);
    assert_success("rust Symbol.match", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_string_symbol_customization_matches_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let path = root.join("JSTests/stress/string-symbol-customization.js");
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_success("native pinned Symbol.match", &expected);
    assert_success("rust pinned Symbol.match", &actual);
    assert_eq!(actual.stdout, expected.stdout);
    assert_eq!(actual.stderr, expected.stderr);
}
