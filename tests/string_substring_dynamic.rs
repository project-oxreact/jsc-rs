// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `substring` and `substr` calls on primitive strings and string
//! wrappers.
//!
//! The computed key is evaluated after the receiver and before the arguments.
//! The virtual method is resolved before argument evaluation, so later changes
//! to `String.prototype.substring`/`substr` affect only subsequent calls.
//! Concrete shadows (functions, non-callables and explicit `undefined`) use
//! ordinary call semantics; a non-shadowed string-like receiver uses the
//! existing substring/substr implementation. Nullish receivers throw after key
//! evaluation and before arguments, and UTF-16 code units are preserved. The
//! ignored test compares a bounded generated corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_substring_dynamic -- --ignored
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
show("substring", () => { let k = "substring"; return "abcdef"[k](1, 3); });
show("substringSwap", () => { let k = "substring"; return "abcdef"[k](3, 1); });
show("substringNeg", () => { let k = "substring"; return "abcdef"[k](-1, 3); });
show("substr", () => { let k = "substr"; return "abcdef"[k](1, 3); });
show("substrNeg", () => { let k = "substr"; return "abcdef"[k](-3); });
show("substrZero", () => { let k = "substr"; return "abcdef"[k](0, 0); });
show("order", () => { let log = []; let r = (log.push("r"), "abcdef")[(log.push("k"), "substring")]((log.push("a"), 1), (log.push("b"), 3)); return [r, log]; });
show("keyThrow", () => { let log = []; let r = attempt(() => { return "abcdef"[(log.push("k"), (() => { throw new RangeError("key"); })())]((log.push("a"), 1)); }); return [r, log]; });
show("argThrow", () => { let log = []; let r = attempt(() => { let k = "substring"; return "abcdef"[k]((log.push("a"), Symbol())); }); return [r, log]; });
show("bigint", () => { let k = "substr"; return attempt(() => "abcdef"[k](1n)); });
show("utf16", () => { let k = "substring"; return "a😀b"[k](1, 3); });
show("utf16Substr", () => { let k = "substr"; return "a😀b"[k](1, 2); });
show("lone", () => { let k = "substring"; return "a\ud800b"[k](1, 2); });
show("loneSubstr", () => { let k = "substr"; return "a\ud800b"[k](1, 1); });
show("iterator", () => { let k = "substring"; return [..."a😀b"[k](1, 3)]; });
show("wrapper", () => { let k = "substring"; let o = Object("abcdef"); return o[k](1, 3); });
show("grouped", () => { let k = "substr"; return ("abcdef"[k])(1, 3); });
show("nullSubstring", () => { let log = []; try { null[(log.push("k"), "substring")]((log.push("a"), 1)); } catch (e) { log.push(e.name); } return log; });
show("nullSubstr", () => { let log = []; try { undefined[(log.push("k"), "substr")]((log.push("a"), 1)); } catch (e) { log.push(e.name); } return log; });
show("ownSubstring", () => { let o = Object("abcdef"); o.substring = function (a, b) { return "own:" + this.length + ":" + a + ":" + b; }; let k = "substring"; let r = o[k](1, 3); delete o.substring; return r; });
show("ownSubstr", () => { let o = Object("abcdef"); o.substr = function (a, b) { return "own:" + this.length + ":" + a + ":" + b; }; let k = "substr"; let r = o[k](1, 3); delete o.substr; return r; });
show("customSubstring", () => { String.prototype.substring = function (a, b) { return "custom:" + this + ":" + a + ":" + b; }; let k = "substring"; return "abc"[k](1, 2); });
show("customSubstr", () => { String.prototype.substr = function (a, b) { return "custom:" + this + ":" + a + ":" + b; }; let k = "substr"; return "abc"[k](1, 2); });
show("undefinedSubstring", () => { String.prototype.substring = undefined; let k = "substring"; return attempt(() => "abc"[k](1)); });
show("undefinedSubstr", () => { String.prototype.substr = undefined; let k = "substr"; return attempt(() => "abc"[k](1)); });
"#;

const EXPECTED: &str = r#"substring:"bc"
substringSwap:"bc"
substringNeg:"abc"
substr:"bcd"
substrNeg:"def"
substrZero:""
order:["bc",["r","k","a","b"]]
keyThrow:["RangeError:key",["k"]]
argThrow:["TypeError:Cannot convert a symbol to a number",["a"]]
bigint:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
utf16:"😀"
utf16Substr:"😀"
lone:"\ud800"
loneSubstr:"\ud800"
iterator:["😀"]
wrapper:"bc"
grouped:"bcd"
nullSubstring:["k","TypeError"]
nullSubstr:["k","TypeError"]
ownSubstring:"own:6:1:3"
ownSubstr:"own:6:1:3"
customSubstring:"custom:abc:1:2"
customSubstr:"custom:abc:1:2"
undefinedSubstring:"TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is undefined)"
undefinedSubstr:"TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is undefined)"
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
fn dynamic_substring_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic substring", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_substring_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcdef", "a😀b", Object("abcdef")];
const keys = ["substring", "substr", "sub" + "string", "sub" + "str", ["s", "u", "b", "s", "t", "r"].join("")];
const args = [
    [],
    [0],
    [1],
    [1, 3],
    [3, 1],
    [-1],
    [-3],
    [-3, 2],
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
    let result = (log.push("r"), "abcdef")[(log.push("k"), "substring")](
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
show("utf16", function () {
    let k = "substring";
    return "a😀b"[k](1, 3);
});
show("substr-utf16", function () {
    let k = "substr";
    return "a😀b"[k](1, 2);
});
show("wrapper-own", function () {
    let o = Object("abcdef");
    o.substring = function (a, b) { return "own:" + a + ":" + b; };
    let k = "substring";
    let r = o[k](1, 3);
    delete o.substring;
    return r;
});
show("shadow-function", function () {
    String.prototype.substring = function (a, b) { return "shadow:" + a + ":" + b; };
    let k = "substring";
    return "abc"[k](1, 2);
});
show("shadow-undefined", function () {
    String.prototype.substring = undefined;
    let k = "substring";
    try { "abc"[k](1); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic substring corpus", &expected, &actual);
}
