// SPDX-License-Identifier: BSD-3-Clause

//! `String.prototype.search` with a script `Symbol.search`.
//!
//! These are the search cases of the pinned
//! `JSTests/stress/string-symbol-customization.js` plus observable order,
//! receiver and default-regexp cases. The pinned file's `Symbol.match` cases
//! belong to the other dispatch worker.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + fn()); }
    catch (e) { print(label + ":throw:" + String(e)); }
}
show("errNumber", () => "Cocoa".search({ [Symbol.search]: 42 }));
show("errObject", () => "Cocoa".search({ [Symbol.search]: {} }));
show("nullToString", () => "Cocoa".search({ [Symbol.search]: null, toString() { return "C"; } }));
show("undefinedToString", () => "Cocoa".search({ [Symbol.search]: undefined, toString() { return "C"; } }));
show("custom", () => "Cocoa".search({ [Symbol.search]() { return 42; } }));
show("defaultRegex", () => "Cocoa".search(/C/));
show("defaultPrimitive", () => "Cocoa".search("C"));
show("defaultUndefined", () => "Cocoa".search());
show("defaultNull", () => "Cocoa".search(null));
show("defaultObject", () => "Cocoa".search({}));
let log = [];
let target = {
    get [Symbol.search]() {
        log.push("get");
        return function (string) {
            log.push("call:" + (this === target) + ":" + string);
            return 7;
        };
    }
};
show("order", () => "Cocoa".search((log.push("arg"), target)) + ":" + log.join(","));
show("getterThrow", () => {
    "x".search({ get [Symbol.search]() { throw new Error("getter boom"); } });
});
show("callThrow", () => {
    "x".search({ [Symbol.search]() { throw new Error("call boom"); } });
});
RegExp.prototype[Symbol.search] = function () { return 42; };
show("overrideNull", () => "Cocoa".search({ [Symbol.search]: null }));
show("overrideUndefined", () => "Cocoa".search({ [Symbol.search]: undefined }));
show("overrideRegex", () => {
    let regexp = /a/g;
    regexp.lastIndex = 1;
    return "Cocoa".search(regexp) + ":" + regexp.lastIndex;
});
"#;

const EXPECTED: &[&str] = &[
    "errNumber:throw:TypeError: 42 is not a function",
    "errObject:throw:TypeError: Object is not a function",
    "nullToString:0",
    "undefinedToString:0",
    "custom:42",
    "defaultRegex:0",
    "defaultPrimitive:0",
    "defaultUndefined:0",
    "defaultNull:-1",
    "defaultObject:1",
    "order:7:arg,get,call:true:Cocoa",
    "getterThrow:throw:Error: getter boom",
    "callThrow:throw:Error: call boom",
    "overrideNull:42",
    "overrideUndefined:42",
    "overrideRegex:42:1",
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
        .expect("run Symbol.search shell")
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
fn search_symbol_dispatch_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust Symbol.search", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn search_symbol_dispatch_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native Symbol.search", &expected);
    assert_success("rust Symbol.search", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
