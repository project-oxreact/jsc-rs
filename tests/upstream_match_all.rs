// SPDX-License-Identifier: BSD-3-Clause

//! `String.prototype.matchAll` over the built-in `RegExp` and primitive
//! patterns: lazy stepping, `lastIndex` copies, global validation, Unicode
//! empty-match progress, groups and the intrinsic iteration paths.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function enc(m) {
    let caps = [];
    for (let i = 0; i < m.length; i++) caps.push(m[i] === undefined ? "u" : JSON.stringify(m[i]));
    return JSON.stringify(m[0]) + "|" + m.index + "|" + caps.join(",");
}
function show(label, fn) {
    try { print(label + ":" + fn()); }
    catch (e) { print(label + ":throw:" + e.name + ":" + e.message); }
}
show("basic", () => JSON.stringify([..."a1b2".matchAll(/([a-z])(\d)/g)].map(enc)));
show("lastIndex", () => { let r = /a/g; r.lastIndex = 1; let it = "ba".matchAll(r); return r.lastIndex + ":" + enc(it.next().value) + ":" + r.lastIndex + ":" + JSON.stringify(it.next()); });
show("lazy", () => { let r = /a/g; let it = "aaa".matchAll(r); let m = it.next().value; return m.index + ":" + r.lastIndex + ":" + JSON.stringify(it.next().value) + ":" + r.lastIndex; });
show("nonglobal", () => { "a".matchAll(/a/); });
show("primitive", () => JSON.stringify([..."aXbX".matchAll("X")].map(enc)));
show("undefined", () => JSON.stringify([..."ab".matchAll()].map(enc)));
show("unicode", () => JSON.stringify([..."😀".matchAll(/(?:)/gu)].map(enc)));
show("groups", () => { let m = "ab".matchAll(/(?<x>a)(b)/g).next().value; return enc(m) + "|" + m.groups.x; });
show("done", () => { let it = "a".matchAll(/a/g); let a = it.next(); let b = it.next(); let c = it.next(); return JSON.stringify(a) + ":" + JSON.stringify(b) + ":" + JSON.stringify(c) + ":" + JSON.stringify(it.next()); });
show("arrayfrom", () => JSON.stringify(Array.from("a1b2".matchAll(/\d/g), m => m[0])));
show("forof", () => { let out = []; for (const m of "a1b2".matchAll(/(\d)/g)) out.push(m[0] + m[1]); return out.join(","); });
show("spread", () => JSON.stringify([..."ab".matchAll(/./g)].map(m => m[0])));
show("iter", () => { let it = "ab".matchAll(/./g); return (it[Symbol.iterator]() === it) + ":" + (typeof it.next); });
show("tag", () => "a".matchAll(/a/g)[Symbol.toStringTag]);
show("nextWrongObj", () => "a".matchAll(/a/g).next.call({}));
show("nextWrongPrim", () => "a".matchAll(/a/g).next.call(1));
"#;

const EXPECTED: &[&str] = &[
    r#"basic:["\"a1\"|0|\"a1\",\"a\",\"1\"","\"b2\"|2|\"b2\",\"b\",\"2\""]"#,
    r#"lastIndex:1:"a"|1|"a":1:{"done":true}"#,
    r#"lazy:0:0:["a"]:0"#,
    "nonglobal:throw:TypeError:String.prototype.matchAll argument must not be a non-global regular expression",
    r#"primitive:["\"X\"|1|\"X\"","\"X\"|3|\"X\""]"#,
    r#"undefined:["\"\"|0|\"\"","\"\"|1|\"\"","\"\"|2|\"\""]"#,
    r#"unicode:["\"\"|0|\"\"","\"\"|2|\"\""]"#,
    r#"groups:"ab"|0|"ab","a","b"|a"#,
    r#"done:{"value":["a"],"done":false}:{"done":true}:{"done":true}:{"done":true}"#,
    r#"arrayfrom:["1","2"]"#,
    "forof:11,22",
    r#"spread:["a","b"]"#,
    "iter:true:function",
    "tag:RegExp String Iterator",
    "nextWrongObj:throw:TypeError:%RegExpStringIteratorPrototype%.next requires |this| to be a RegExp String Iterator instance",
    "nextWrongPrim:throw:TypeError:%RegExpStringIteratorPrototype%.next requires |this| to be an Object",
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
        .expect("run matchAll shell")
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
fn match_all_shell_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust matchAll", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn match_all_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native matchAll", &expected);
    assert_success("rust matchAll", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
