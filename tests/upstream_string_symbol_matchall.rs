// SPDX-License-Identifier: BSD-3-Clause

//! `String.prototype.matchAll` with a script `Symbol.matchAll`: the RegExp
//! global check, getter order, receiver/arguments, validation, errors, the
//! default fallback and a shadowed string method.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + fn()); }
    catch (e) { print(label + ":throw:" + e.name + ":" + e.message); }
}
show("errNumber", () => "a".matchAll({ [Symbol.matchAll]: 42 }));
show("errObject", () => "a".matchAll({ [Symbol.matchAll]: {} }));
show("errArray", () => "a".matchAll({ [Symbol.matchAll]: [] }));
show("errString", () => "a".matchAll({ [Symbol.matchAll]: "x" }));
show("custom", () => "abc".matchAll({ [Symbol.matchAll]() { return "custom"; } }));
show("customThis", () => {
    let pattern = { [Symbol.matchAll](string) { return (this === pattern) + ":" + string; } };
    return "abc".matchAll(pattern);
});
show("customReceiver", () => {
    let captured;
    let pattern = { [Symbol.matchAll](string) { captured = string; return "ok"; } };
    let result = "abc".matchAll(pattern);
    return result + ":" + captured;
});
show("nullToDefault", () => "aXb".matchAll({ [Symbol.matchAll]: null, toString() { return "X"; } }).next().value[0]);
show("undefinedToDefault", () => "aXbXc".matchAll({ [Symbol.matchAll]: undefined, toString() { return "X"; } }).next().value[0]);
show("defaultRegex", () => JSON.stringify([..."aba".matchAll(/a/g)].map(m => m[0])));
show("defaultRegexNonGlobal", () => "aba".matchAll(/a/));
show("defaultString", () => JSON.stringify([..."aXbX".matchAll("X")].map(m => m[0])));
show("defaultUndefined", () => JSON.stringify([..."ab".matchAll()].map(m => m[0])));
show("order", () => {
    let log = [];
    let pattern = {
        get [Symbol.matchAll]() {
            log.push("get");
            return function (string) {
                log.push("call:" + (this === pattern) + ":" + string);
                return "R";
            };
        }
    };
    return "abc".matchAll((log.push("receiver"), pattern)) + ":" + log.join(",");
});
show("genericOrder", () => {
    let log = [];
    let pattern = {
        get [Symbol.match]() { log.push("match"); return true; },
        get flags() { log.push("flags"); return "g"; },
        get [Symbol.matchAll]() { log.push("matchAll"); return function () { log.push("call"); return "G"; }; }
    };
    return "a".matchAll(pattern) + ":" + log.join(",");
});
show("flagsObject", () => {
    let log = [];
    let pattern = {
        [Symbol.match]: true,
        get flags() { log.push("flags"); return { toString() { log.push("toString"); return "g"; } }; },
        get [Symbol.matchAll]() { log.push("matchAll"); return function () { log.push("call"); return "F"; }; }
    };
    return "a".matchAll(pattern) + ":" + log.join(",");
});
show("flagsSymbol", () => "a".matchAll({ [Symbol.match]: true, get flags() { return Symbol("g"); } }));
show("nonGlobal", () => {
    let log = [];
    let pattern = {
        [Symbol.match]: true,
        get flags() { log.push("flags"); return "i"; },
        get [Symbol.matchAll]() { log.push("matchAll"); return function () { log.push("call"); return "x"; }; }
    };
    return "a".matchAll(pattern) + ":" + log.join(",");
});
show("matchFalse", () => {
    let log = [];
    let pattern = {
        get [Symbol.match]() { log.push("match"); return false; },
        get flags() { log.push("flags"); return "i"; },
        get [Symbol.matchAll]() { log.push("matchAll"); return function () { log.push("call"); return "N"; }; }
    };
    return "a".matchAll(pattern) + ":" + log.join(",");
});
show("matchNull", () => {
    let log = [];
    let pattern = {
        get [Symbol.match]() { log.push("match"); return null; },
        get flags() { log.push("flags"); return "i"; },
        get [Symbol.matchAll]() { log.push("matchAll"); return function () { log.push("call"); return "Z"; }; }
    };
    return "a".matchAll(pattern) + ":" + log.join(",");
});
show("matchUndefined", () => {
    let log = [];
    let pattern = {
        get [Symbol.match]() { log.push("match"); return undefined; },
        get flags() { log.push("flags"); return "g"; },
        get [Symbol.matchAll]() { log.push("matchAll"); return function () { log.push("call"); return "U"; }; }
    };
    return "a".matchAll(pattern) + ":" + log.join(",");
});
show("getterThrow", () => {
    "x".matchAll({ get [Symbol.matchAll]() { throw new Error("getter boom"); } });
});
show("callThrow", () => {
    "x".matchAll({ [Symbol.matchAll]() { throw new Error("call boom"); } });
});
show("getterOnce", () => {
    let count = 0;
    let pattern = { get [Symbol.matchAll]() { count++; return () => "ok"; } };
    return "x".matchAll(pattern) + ":" + count;
});
show("customRegex", () => {
    let log = [];
    let r = /a/g;
    r[Symbol.matchAll] = function (string) { log.push((this === r) + ":" + string); return "CR"; };
    return "abc".matchAll(r) + ":" + log.join(",");
});
show("nonGlobalCustomRegex", () => {
    let log = [];
    let r = /a/;
    r[Symbol.matchAll] = function () { log.push("call"); return "x"; };
    return "abc".matchAll(r) + ":" + log.join(",");
});
show("nullCustomRegex", () => {
    let r = /a/g;
    r[Symbol.matchAll] = null;
    return JSON.stringify([..."a/a/g".matchAll(r)].map(m => m[0]));
});
show("fallbackConversion", () => {
    let log = [];
    let pattern = {
        get [Symbol.matchAll]() { log.push("matchAll"); return null; },
        get [Symbol.toPrimitive]() { log.push("toPrimitive"); return function (hint) { log.push("call:" + hint); return "Y"; }; }
    };
    return JSON.stringify([..."aYa".matchAll(pattern)].map(m => m[0])) + ":" + log.join(",");
});
show("fallbackToString", () => {
    let log = [];
    let pattern = {
        [Symbol.matchAll]: undefined,
        toString() { log.push("toString"); return "Z"; }
    };
    return JSON.stringify([..."aZa".matchAll(pattern)].map(m => m[0])) + ":" + log.join(",");
});
show("scriptShadow", () => {
    let log = [];
    String.prototype.matchAll = function (pattern) { log.push(pattern); return "shadow"; };
    let result = "abc".matchAll("p");
    return result + ":" + log.join(",");
});
"#;

const EXPECTED: &[&str] = &[
    "errNumber:throw:TypeError:42 is not a function",
    "errObject:throw:TypeError:Object is not a function",
    "errArray:throw:TypeError:Array is not a function",
    r#"errString:throw:TypeError:"x" is not a function"#,
    "custom:custom",
    "customThis:true:abc",
    "customReceiver:ok:abc",
    "nullToDefault:X",
    "undefinedToDefault:X",
    r#"defaultRegex:["a","a"]"#,
    "defaultRegexNonGlobal:throw:TypeError:String.prototype.matchAll argument must not be a non-global regular expression",
    r#"defaultString:["X","X"]"#,
    r#"defaultUndefined:["","",""]"#,
    r#"order:R:receiver,get,call:true:abc"#,
    "genericOrder:G:match,flags,matchAll,call",
    "flagsObject:F:flags,toString,matchAll,call",
    "flagsSymbol:throw:TypeError:Cannot convert a symbol to a string",
    "nonGlobal:throw:TypeError:String.prototype.matchAll argument must not be a non-global regular expression",
    "matchFalse:N:match,matchAll,call",
    "matchNull:Z:match,matchAll,call",
    "matchUndefined:U:match,matchAll,call",
    "getterThrow:throw:Error:getter boom",
    "callThrow:throw:Error:call boom",
    "getterOnce:ok:1",
    "customRegex:CR:true:abc",
    "nonGlobalCustomRegex:throw:TypeError:String.prototype.matchAll argument must not be a non-global regular expression",
    r#"nullCustomRegex:["/a/g"]"#,
    r#"fallbackConversion:["Y"]:matchAll,toPrimitive,call:string"#,
    r#"fallbackToString:["Z"]:toString"#,
    "scriptShadow:shadow:p",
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
        .expect("run Symbol.matchAll shell")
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
fn match_all_symbol_dispatch_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust Symbol.matchAll", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn match_all_symbol_dispatch_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native Symbol.matchAll", &expected);
    assert_success("rust Symbol.matchAll", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
