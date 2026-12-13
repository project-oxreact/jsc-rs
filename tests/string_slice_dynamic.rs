// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `slice` calls on primitive strings and string wrappers.
//!
//! The computed key is evaluated after the receiver and before the arguments.
//! The virtual method is resolved before argument evaluation, so a later
//! `String.prototype.slice` change affects only subsequent calls. Concrete
//! shadows (functions, non-callables, and explicit `undefined`) use ordinary
//! call semantics; a non-shadowed string-like receiver uses the existing slice
//! implementation. Other computed keys, including `Symbol.iterator`, stay on
//! the normal path. The ignored test compares a bounded generated corpus with
//! the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_slice_dynamic -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("basic", () => { let k = "slice"; return "abc"[k](1); });
show("two", () => { let k = "slice"; return "abcd"[k](1, 3); });
show("negative", () => { let k = "slice"; return "abcd"[k](-2); });
show("order", () => { let log = []; let r = (log.push("r"), "abcdef")[(log.push("k"), "slice")]((log.push("a"), 1), (log.push("b"), 3)); return [r, log]; });
show("argThrow", () => { let log = []; let r = attempt(() => { let k = "slice"; return "abcdef"[k]((log.push("a"), Symbol())); }); return [r, log]; });
show("keyThrow", () => { let log = []; let r = attempt(() => { return "abcdef"[(log.push("k"), (() => { throw new RangeError("key"); })())]((log.push("a"), 1)); }); return [r, log]; });
show("bigint", () => { let k = "slice"; return attempt(() => "abcdef"[k](1n)); });
show("iteratorResult", () => { let k = "slice"; return [..."abcd"[k](1, 3)]; });
show("iteratorKey", () => { let k = Symbol.iterator; return [..."abc"[k]()]; });
show("wrapper", () => { let k = "slice"; let o = Object("abcd"); return o[k](1, 3); });
show("grouped", () => { let k = "slice"; return ("abc"[k])(1); });
show("own", () => { let o = Object("abc"); o.slice = function (a) { return "own:" + this.length + ":" + a; }; let k = "slice"; let r = o[k](1); delete o.slice; return r; });
show("custom", () => { String.prototype.slice = function (a, b) { return "custom:" + this + ":" + a + ":" + b; }; let k = "slice"; return "abc"[k](1, 2); });
show("snapshotArgs", () => { String.prototype.slice = function (a) { return "base:" + a; }; let k = "slice"; return "abc"[k]((String.prototype.slice = function () { return "late"; }, 1)); });
show("keyShadow", () => { String.prototype.slice = function () { return "late"; }; return "abc"[(String.prototype.slice = function () { return "keyed"; }, "slice")](1); });
show("undefined", () => { String.prototype.slice = undefined; let k = "slice"; return attempt(() => "abc"[k](1)); });
show("notCallable", () => { String.prototype.slice = 5; let k = "slice"; return attempt(() => "abc"[k](1)); });
"#;

const EXPECTED: &str = r#"basic:"bc"
two:"bc"
negative:"cd"
order:["bc",["r","k","a","b"]]
argThrow:["TypeError:Cannot convert a symbol to a number",["a"]]
keyThrow:["RangeError:key",["k"]]
bigint:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
iteratorResult:["b","c"]
iteratorKey:["a","b","c"]
wrapper:"bc"
grouped:"bc"
own:"own:3:1"
custom:"custom:abc:1:2"
snapshotArgs:"base:1"
keyShadow:"keyed"
undefined:"TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is undefined)"
notCallable:"TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is 5)"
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

#[test]
fn dynamic_slice_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic slice", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_slice_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcdef", Object("abcdef")];
const keys = ["slice", "sli" + "ce", ["s", "l", "i", "c", "e"].join("")];
const args = [
    [],
    [0],
    [1],
    [1, 3],
    [-2],
    [2, 1],
    [NaN],
    [Infinity],
    [-Infinity],
    ["2"],
    [null],
    [undefined],
];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < keys.length; j++) {
        for (let k = 0; k < args.length; k++) {
            show("r" + i + "k" + j + "a" + k, function () {
                let key = keys[j];
                let list = args[k];
                if (list.length === 0) return receivers[i][key]();
                if (list.length === 1) return receivers[i][key](list[0]);
                return receivers[i][key](list[0], list[1]);
            });
        }
    }
}
show("order", function () {
    let log = [];
    let result = (log.push("r"), "abcdef")[(log.push("k"), "slice")](
        (log.push("a"), 1),
        (log.push("b"), 3),
    );
    return [result, log];
});
show("key-throw", function () {
    let log = [];
    try {
        "abcdef"[(log.push("k"), (() => { throw new RangeError("key"); })())](
            (log.push("a"), 1),
        );
    } catch (e) {
        log.push(e.name);
    }
    return log;
});
show("iterator", function () {
    let k = "slice";
    return [..."abcd"[k](1, 3)];
});
show("symbol-iterator-key", function () {
    let k = Symbol.iterator;
    return [..."abc"[k]()];
});
show("wrapper-own", function () {
    let o = Object("abc");
    o.slice = function (a) { return "own:" + a; };
    let k = "slice";
    let r = o[k](1);
    delete o.slice;
    return r;
});
show("shadow-function", function () {
    String.prototype.slice = function (a) { return "shadow:" + a; };
    let k = "slice";
    return "abc"[k](2);
});
show("shadow-undefined", function () {
    String.prototype.slice = undefined;
    let k = "slice";
    try { "abc"[k](1); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic slice corpus", &expected, &actual);
}
