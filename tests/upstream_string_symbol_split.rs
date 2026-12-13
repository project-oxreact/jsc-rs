// SPDX-License-Identifier: BSD-3-Clause

//! `String.prototype.split` with a script `Symbol.split`: getter order,
//! null fallback, receiver and limit arguments, errors and default paths.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + fn()); }
    catch (e) { print(label + ":throw:" + String(e)); }
}
show("errNumber", () => "a,b".split({ [Symbol.split]: 42 }));
show("errObject", () => "a,b".split({ [Symbol.split]: {} }));
show("nullToString", () => JSON.stringify("a,b".split({ [Symbol.split]: null, toString() { return ","; } })));
show("undefinedToString", () => JSON.stringify("a,b".split({ [Symbol.split]: undefined, toString() { return ","; } })));
show("custom", () => "abc".split({ [Symbol.split]() { return "custom"; } }));
show("defaultRegex", () => JSON.stringify("a,b,c".split(/,/)));
show("defaultRegexLimit", () => JSON.stringify("a,b,c".split(/,/, 2)));
show("defaultString", () => JSON.stringify("a,b,c".split(",")));
show("defaultUndefined", () => JSON.stringify("abc".split()));
show("defaultUndefinedLimit0", () => JSON.stringify("abc".split(undefined, 0)));
show("defaultNull", () => JSON.stringify("anullb".split(null)));
let log = [];
let target = {
    get [Symbol.split]() {
        log.push("get");
        return function (string, limit) {
            log.push("call:" + (this === target) + ":" + string + ":" + limit);
            return [string, limit, String(this === target)];
        };
    }
};
show("order", () => JSON.stringify("abc".split((log.push("sep"), target), (log.push("limit"), 2))) + ":" + log.join(","));
show("getterThrow", () => {
    "x".split({ get [Symbol.split]() { throw new Error("getter boom"); } });
});
show("callThrow", () => {
    "x".split({ [Symbol.split]() { throw new Error("call boom"); } });
});
RegExp.prototype[Symbol.split] = function (string, limit) {
    return "proto:" + (this instanceof RegExp) + ":" + string + ":" + limit;
};
show("overrideObjectNull", () => "a,b".split({ [Symbol.split]: null }));
show("overrideRegex", () => {
    let regexp = /,/g;
    regexp.lastIndex = 1;
    return "a,b".split(regexp) + ":" + regexp.lastIndex;
});
"#;

const EXPECTED: &[&str] = &[
    "errNumber:throw:TypeError: @@split method is not callable",
    "errObject:throw:TypeError: @@split method is not callable",
    r#"nullToString:["a","b"]"#,
    r#"undefinedToString:["a","b"]"#,
    "custom:custom",
    r#"defaultRegex:["a","b","c"]"#,
    r#"defaultRegexLimit:["a","b"]"#,
    r#"defaultString:["a","b","c"]"#,
    r#"defaultUndefined:["abc"]"#,
    "defaultUndefinedLimit0:[]",
    r#"defaultNull:["a","b"]"#,
    r#"order:["abc",2,"true"]:sep,limit,get,call:true:abc:2"#,
    "getterThrow:throw:Error: getter boom",
    "callThrow:throw:Error: call boom",
    "overrideObjectNull:a,b",
    "overrideRegex:proto:true:a,b:undefined:1",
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
        .expect("run Symbol.split shell")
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
fn split_symbol_dispatch_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust Symbol.split", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn split_symbol_dispatch_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native Symbol.split", &expected);
    assert_success("rust Symbol.split", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
