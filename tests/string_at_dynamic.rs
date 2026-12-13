// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `at`/`charAt` calls and their explicit `.call`/`.apply` forms.
//!
//! A computed key resolves the virtual string method before arguments, then
//! the index argument is converted with the ordinary number hint so object
//! `valueOf`/`toString` calls and their exceptions stay observable. The
//! existing string `at`/`charAt` implementations produce UTF-16 code units.
//! Borrowed calls convert the receiver with ToString (rejecting nullish and
//! unboxing string wrappers) before the index conversion. The ignored tests
//! compare a bounded generated corpus and the pinned `at-method.js` string
//! half with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_SOURCE=/path/to/WebKit \
//!   WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_at_dynamic -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("at", () => { let k = "at"; return "abc"[k](1); });
show("charAt", () => { let k = "charAt"; return "abc"[k](1); });
show("atNeg", () => { let k = "at"; return "abc"[k](-1); });
show("atOut", () => { let k = "at"; return "abc"[k](5); });
show("charOut", () => { let k = "charAt"; return "abc"[k](5); });
show("missing", () => { let k = "at"; return "abc"[k](); });
show("extra", () => { let log = []; let k = "at"; let r = "abc"[k]((log.push("a"), 1), (log.push("b"), Symbol())); return [r, log]; });
show("order", () => { let log = []; let r = (log.push("r"), "abcdef")[(log.push("k"), "charAt")]((log.push("a"), 2), (log.push("b"), 1)); return [r, log]; });
show("indexValueOf", () => { let log = []; let k = "at"; let r = "abc"[k]({ valueOf() { log.push("v"); return 1; } }); return [r, log]; });
show("indexToString", () => { let log = []; let k = "charAt"; let r = "abc"[k]({ toString() { log.push("s"); return "1"; } }); return [r, log]; });
show("indexThrow", () => { let k = "at"; return attempt(() => "abc"[k]({ valueOf() { throw new RangeError("x"); } })); });
show("symbol", () => { let k = "charAt"; return attempt(() => "abc"[k](Symbol())); });
show("bigint", () => { let k = "at"; return attempt(() => "abc"[k](1n)); });
show("utf16", () => { let k = "at"; return "a😀b"[k](-2); });
show("charUtf16", () => { let k = "charAt"; return "a😀b"[k](1); });
show("lone", () => { let k = "at"; return "a\ud800b"[k](1); });
show("wrapper", () => { let k = "at"; let o = Object("abc"); return o[k](1); });
show("grouped", () => { let k = "charAt"; return ("abc"[k])(2); });
show("nullDynamic", () => { let log = []; try { null[(log.push("k"), "at")]((log.push("a"), 1)); } catch (e) { log.push(e.name); } return log; });
show("borrowAt", () => String.prototype.at.call("abc", 1));
show("borrowCharAt", () => String.prototype.charAt.call("abc", 1));
show("borrowMissing", () => String.prototype.at.call("abc"));
show("borrowExtra", () => { let log = []; let r = String.prototype.at.call("abc", 1, (log.push("extra"), Symbol())); return [r, log]; });
show("borrowNumber", () => [String.prototype.at.call(42, 0), String.prototype.charAt.call(42, 0)]);
show("borrowBool", () => [String.prototype.at.call(true, 0), String.prototype.charAt.call(true, 0)]);
show("borrowObject", () => [String.prototype.at.call({ toString() { return "abc"; } }, 1), String.prototype.charAt.call({ toString() { return "abc"; } }, 1)]);
show("borrowWrapper", () => String.prototype.at.call(Object("abc"), 1));
show("borrowNull", () => [attempt(() => String.prototype.at.call(null, 0)), attempt(() => String.prototype.charAt.call(null, 0))]);
show("borrowSymbol", () => attempt(() => String.prototype.at.call(Symbol("s"), 0)));
show("borrowIndex", () => { let log = []; let r = String.prototype.at.call("abc", { valueOf() { log.push("v"); return -1; } }); return [r, log]; });
show("borrowIndexThrow", () => attempt(() => String.prototype.charAt.call("abc", { toString() { throw new RangeError("i"); } })));
show("borrowSymbolIndex", () => attempt(() => String.prototype.at.call("abc", Symbol())));
show("borrowBigIntIndex", () => attempt(() => String.prototype.charAt.call("abc", 1n)));
show("borrowUtf16", () => [String.prototype.at.call("a😀b", -2), String.prototype.charAt.call("a😀b", 1)]);
show("borrowApply", () => [String.prototype.at.apply("abc", [1]), String.prototype.charAt.apply("abc", [1])]);
show("borrowApplyObject", () => String.prototype.at.apply({ toString() { return "abc"; } }, [1]));
show("borrowApplyEmpty", () => attempt(() => String.prototype.at.apply("abc", [])));
show("atLength", () => String.prototype.at.length);
show("atName", () => String.prototype.at.name);
show("atDescriptor", () => { let d = Object.getOwnPropertyDescriptor(String.prototype, "at"); return [d.writable, d.enumerable, d.configurable, typeof d.value, d.value.length, d.value.name]; });
show("atPrototype", () => Object.getPrototypeOf(String.prototype.at) === Function.prototype);
show("detached", () => { let at = String.prototype.at; let log = []; let r = at.call({ toString() { log.push("r"); return "abcdef"; } }, { valueOf() { log.push("i"); return -2; } }); return [r, log]; });
show("borrowOrder", () => { let log = []; let r = String.prototype.at.call({ toString() { log.push("r"); return "abc"; } }, { valueOf() { log.push("i"); return 1; } }); return [r, log]; });
show("snapshotAt", () => { String.prototype.at = function (i) { return "base:" + i; }; let k = "at"; return "abc"[k]((String.prototype.at = function () { return "late"; }, 1)); });
show("snapshotBorrow", () => { String.prototype.at = function (i) { return "base:" + i; }; return String.prototype.at.call("abc", (String.prototype.at = function () { return "late"; }, 1)); });
show("customAt", () => { String.prototype.at = function (i) { return "customAt:" + this + ":" + i; }; let k = "at"; let r = "abc"[k](1); let c = String.prototype.at.call("xyz", 2); delete String.prototype.at; return [r, c]; });
show("customCharAt", () => { String.prototype.charAt = function (i) { return "customCharAt:" + this + ":" + i; }; let k = "charAt"; let r = "abc"[k](1); let c = String.prototype.charAt.call("xyz", 2); delete String.prototype.charAt; return [r, c]; });
show("undefinedAt", () => { String.prototype.at = undefined; let k = "at"; return [attempt(() => "abc"[k](1)), attempt(() => String.prototype.at.call("abc", 1))]; });
show("undefinedCharAt", () => { String.prototype.charAt = undefined; let k = "charAt"; return [attempt(() => "abc"[k](1)), attempt(() => String.prototype.charAt.call("abc", 1))]; });
"#;

const EXPECTED: &str = r#"at:"b"
charAt:"b"
atNeg:"c"
atOut:undefined
charOut:""
missing:"a"
extra:["b",["a","b"]]
order:["c",["r","k","a","b"]]
indexValueOf:["b",["v"]]
indexToString:["b",["s"]]
indexThrow:"RangeError:x"
symbol:"TypeError:Cannot convert a symbol to a number"
bigint:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
utf16:"\ude00"
charUtf16:"\ud83d"
lone:"\ud800"
wrapper:"b"
grouped:"c"
nullDynamic:["k","TypeError"]
borrowAt:"b"
borrowCharAt:"b"
borrowMissing:"a"
borrowExtra:["b",["extra"]]
borrowNumber:["4","4"]
borrowBool:["t","t"]
borrowObject:["b","b"]
borrowWrapper:"b"
borrowNull:["TypeError:Type error","TypeError:Type error"]
borrowSymbol:"TypeError:Cannot convert a symbol to a string"
borrowIndex:["c",["v"]]
borrowIndexThrow:"RangeError:i"
borrowSymbolIndex:"TypeError:Cannot convert a symbol to a number"
borrowBigIntIndex:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
borrowUtf16:["\ude00","\ud83d"]
borrowApply:["b","b"]
borrowApplyObject:"b"
borrowApplyEmpty:"a"
atLength:1
atName:"at"
atDescriptor:[true,false,true,"function",1,"at"]
atPrototype:true
detached:["e",["r","i"]]
borrowOrder:["b",["r","i"]]
snapshotAt:"base:1"
snapshotBorrow:"base:1"
customAt:["customAt:abc:1","customAt:xyz:2"]
customCharAt:["customCharAt:abc:1","customCharAt:xyz:2"]
undefinedAt:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.at.call')"]
undefinedCharAt:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.charAt.call')"]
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
fn dynamic_at_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic at", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_at_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "a😀b", Object("abc")];
const keys = ["at", "charAt", "a" + "t", "char" + "At"];
const indexes = [
    [undefined],
    [0],
    [1],
    [2],
    [-1],
    [-2],
    [5],
    [NaN],
    [Infinity],
    [-Infinity],
    [1.9],
    ["1"],
    [null],
    [],
];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < keys.length; j++) {
        for (let k = 0; k < indexes.length; k++) {
            show("dyn-r" + i + "k" + j + "i" + k, function () {
                let key = keys[j];
                let list = indexes[k];
                if (list.length === 0) return receivers[i][key]();
                return receivers[i][key](list[0]);
            });
        }
    }
}
const borrowedReceivers = ["abc", "a😀b", 42, true, Object("abc")];
for (let i = 0; i < borrowedReceivers.length; i++) {
    for (let k = 0; k < indexes.length; k++) {
        show("borrow-at-r" + i + "i" + k, function () {
            let list = indexes[k];
            return String.prototype.at.call(borrowedReceivers[i], list[0]);
        });
        show("borrow-char-r" + i + "i" + k, function () {
            let list = indexes[k];
            return String.prototype.charAt.call(borrowedReceivers[i], list[0]);
        });
    }
}
show("order", function () {
    let log = [];
    let result = (log.push("r"), "abcdef")[(log.push("k"), "charAt")](
        (log.push("a"), 2),
        (log.push("b"), 1),
    );
    return [result, log];
});
show("index-valueof", function () {
    let log = [];
    let result = String.prototype.at.call("abc", { valueOf() { log.push("v"); return 1; } });
    return [result, log];
});
show("index-throw", function () {
    try { String.prototype.charAt.call("abc", { toString() { throw new RangeError("i"); } }); }
    catch (e) { return e.name + ":" + e.message; }
});
show("nullish", function () {
    let log = [];
    try { String.prototype.at.call(null, (log.push("a"), 0)); }
    catch (e) { log.push(e.name); }
    return log;
});
show("symbol", function () {
    try { String.prototype.at.call(Symbol("s"), 0); }
    catch (e) { return e.name + ":" + e.message; }
});
show("apply", function () {
    return [String.prototype.at.apply("abc", [1]), String.prototype.charAt.apply("abc", [1])];
});
show("shadow", function () {
    String.prototype.at = function (i) { return "shadow:" + i; };
    return String.prototype.at.call("abc", 1);
});
show("shadow-undefined", function () {
    String.prototype.at = undefined;
    try { String.prototype.at.call("abc", 1); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic at corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_at_method_string_half_matches_native() {
    let path = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/at-method.js");
    let source = fs::read_to_string(&path).expect("read pinned at-method test");
    let start = source
        .find("shouldBe(String.prototype.at.length, 1);")
        .expect("pinned at-method test no longer contains the string half");
    // The typed array half precedes this point; only the String.prototype half
    // is extracted here.
    let helpers = r#"
function shouldBe(actual, expected) {
    if (actual !== expected)
        throw new Error(`expected ${expected} but got ${actual}`);
}
function shouldThrowTypeError(func) {
    let error;
    try { func(); } catch (e) { error = e; }
    if (!(error instanceof TypeError))
        throw new Error('Expected TypeError!');
}
"#;
    let script = format!("{helpers}{}\nprint(\"ok\");\n", &source[start..]);
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &script);
    let actual = run_script(rust_shell(), None, &script);
    assert_same_output("at-method.js string half", &expected, &actual);
}
