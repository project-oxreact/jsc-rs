// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `indexOf`/`lastIndexOf` calls and their `.call`/`.apply` forms.
//!
//! A computed key resolves the virtual string method before arguments. The
//! search value is converted with the string hint before the position with the
//! number hint, so object hooks and their exceptions stay observable. The
//! existing string search implementations handle absent arguments, UTF-16
//! code units and `lastIndexOf`'s end-relative position. Borrowed calls convert
//! the receiver with ToString (rejecting nullish and unboxing wrappers) first.
//! The ignored test compares a bounded generated corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_index_dynamic -- --ignored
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
show("index", () => { let k = "indexOf"; return "abcabc"[k]("bc"); });
show("last", () => { let k = "lastIndexOf"; return "abcabc"[k]("bc"); });
show("indexPos", () => { let k = "indexOf"; return "abcabc"[k]("bc", 2); });
show("lastPos", () => { let k = "lastIndexOf"; return "abcabc"[k]("bc", 4); });
show("lastNeg", () => { let k = "lastIndexOf"; return "abcabc"[k]("bc", -1); });
show("missing", () => { let k = "indexOf"; return "undefined"[k](); });
show("lastMissing", () => { let k = "lastIndexOf"; return "undefined"[k](); });
show("emptyNeedle", () => { let k = "indexOf"; return "abc"[k](""); });
show("emptyLast", () => { let k = "lastIndexOf"; return "abc"[k]("", 1); });
show("posValues", () => { let k = "indexOf"; return ["abcabc"[k]("bc", undefined), "abcabc"[k]("bc", null), "abcabc"[k]("bc", NaN), "abcabc"[k]("bc", Infinity), "abcabc"[k]("bc", -Infinity), "abcabc"[k]("bc", "2")]; });
show("conv", () => { let log = []; let k = "indexOf"; let r = "abcabc"[k]({ toString() { log.push("s"); return "bc"; } }, { valueOf() { log.push("p"); return 1; } }); return [r, log]; });
show("order", () => { let log = []; let r = (log.push("r"), "abc")[(log.push("k"), "indexOf")]((log.push("a"), "b"), (log.push("p"), 1)); return [r, log]; });
show("needleThrow", () => { let k = "indexOf"; return attempt(() => "abc"[k]({ toString() { throw new RangeError("n"); } })); });
show("posThrow", () => { let k = "lastIndexOf"; return attempt(() => "abc"[k]("b", { valueOf() { throw new RangeError("p"); } })); });
show("symbolNeedle", () => { let k = "indexOf"; return attempt(() => "abc"[k](Symbol())); });
show("bigintNeedle", () => { let k = "indexOf"; return "0123456789"[k](1n); });
show("needleNull", () => { let k = "indexOf"; return "anullb"[k](null); });
show("utf16", () => { let k = "indexOf"; return "a😀b😀"[k]("😀", 2); });
show("lastUtf16", () => { let k = "lastIndexOf"; return "a😀b😀"[k]("😀"); });
show("extra", () => { let log = []; let k = "indexOf"; let r = "abc"[k]("b", 0, (log.push("x"), Symbol())); return [r, log]; });
show("wrapper", () => { let k = "indexOf"; let o = Object("abcabc"); return o[k]("bc", 2); });
show("grouped", () => { let k = "lastIndexOf"; return ("abcabc"[k])("bc"); });
show("nullDynamic", () => { let log = []; try { null[(log.push("k"), "indexOf")]((log.push("a"), "b")); } catch (e) { log.push(e.name); } return log; });
show("borrowIndex", () => String.prototype.indexOf.call("abcabc", "bc", 2));
show("borrowLast", () => String.prototype.lastIndexOf.call("abcabc", "bc", 4));
show("borrowMissing", () => String.prototype.indexOf.call("undefined"));
show("borrowNumber", () => [String.prototype.indexOf.call(1234512, 34), String.prototype.lastIndexOf.call(1234512, 12)]);
show("borrowBool", () => [String.prototype.indexOf.call(true, "ru"), String.prototype.lastIndexOf.call(true, "ue")]);
show("borrowObject", () => String.prototype.indexOf.call({ toString() { return "abcabc"; } }, "bc", 2));
show("borrowWrapper", () => String.prototype.indexOf.call(Object("abcabc"), "bc", 2));
show("borrowNull", () => [attempt(() => String.prototype.indexOf.call(null, "b")), attempt(() => String.prototype.lastIndexOf.call(undefined, "b"))]);
show("borrowSymbol", () => attempt(() => String.prototype.indexOf.call(Symbol("s"), "b")));
show("borrowSymbolNeedle", () => attempt(() => String.prototype.indexOf.call("abc", Symbol())));
show("borrowSymbolPos", () => attempt(() => String.prototype.indexOf.call("abc", "b", Symbol())));
show("borrowBigIntPos", () => attempt(() => String.prototype.lastIndexOf.call("abc", "b", 1n)));
show("borrowConv", () => { let log = []; let r = String.prototype.lastIndexOf.call("abcabc", { toString() { log.push("s"); return "bc"; } }, { valueOf() { log.push("p"); return 4; } }); return [r, log]; });
show("borrowThrow", () => attempt(() => String.prototype.indexOf.call("abc", { toString() { throw new RangeError("n"); } }, { valueOf() { throw new RangeError("p"); } })));
show("borrowUtf16", () => [String.prototype.indexOf.call("a😀b😀", "😀", 2), String.prototype.lastIndexOf.call("a😀b😀", "😀")]);
show("borrowApply", () => [String.prototype.indexOf.apply("abcabc", ["bc", 2]), String.prototype.lastIndexOf.apply("abcabc", ["bc", 4])]);
show("borrowApplyMissing", () => String.prototype.indexOf.apply("undefined", []));
show("customIndex", () => { String.prototype.indexOf = function (s, p) { return "customIndex:" + s + ":" + p; }; let k = "indexOf"; let r = "abc"[k]("b", 1); let c = String.prototype.indexOf.call("abc", "b", 1); delete String.prototype.indexOf; return [r, c]; });
show("customLast", () => { String.prototype.lastIndexOf = function (s, p) { return "customLast:" + s + ":" + p; }; let k = "lastIndexOf"; let r = "abc"[k]("b", 1); let c = String.prototype.lastIndexOf.call("abc", "b", 1); delete String.prototype.lastIndexOf; return [r, c]; });
show("undefinedIndex", () => { String.prototype.indexOf = undefined; let k = "indexOf"; return [attempt(() => "abc"[k]("b")), attempt(() => String.prototype.indexOf.call("abc", "b"))]; });
show("undefinedLast", () => { String.prototype.lastIndexOf = undefined; let k = "lastIndexOf"; return [attempt(() => "abc"[k]("b")), attempt(() => String.prototype.lastIndexOf.call("abc", "b"))]; });
"#;

const EXPECTED: &str = r#"index:1
last:4
indexPos:4
lastPos:4
lastNeg:-1
missing:0
lastMissing:0
emptyNeedle:0
emptyLast:1
posValues:[1,1,1,-1,1,4]
conv:[1,["s","p"]]
order:[1,["r","k","a","p"]]
needleThrow:"RangeError:n"
posThrow:"RangeError:p"
symbolNeedle:"TypeError:Cannot convert a symbol to a string"
bigintNeedle:1
needleNull:1
utf16:4
lastUtf16:4
extra:[1,["x"]]
wrapper:4
grouped:4
nullDynamic:["k","TypeError"]
borrowIndex:4
borrowLast:4
borrowMissing:0
borrowNumber:[2,5]
borrowBool:[1,2]
borrowObject:4
borrowWrapper:4
borrowNull:["TypeError:Type error","TypeError:Type error"]
borrowSymbol:"TypeError:Cannot convert a symbol to a string"
borrowSymbolNeedle:"TypeError:Cannot convert a symbol to a string"
borrowSymbolPos:"TypeError:Cannot convert a symbol to a number"
borrowBigIntPos:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
borrowConv:[4,["s","p"]]
borrowThrow:"RangeError:n"
borrowUtf16:[4,4]
borrowApply:[4,4]
borrowApplyMissing:0
customIndex:["customIndex:b:1","customIndex:b:1"]
customLast:["customLast:b:1","customLast:b:1"]
undefinedIndex:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](\"b\")', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.indexOf.call')"]
undefinedLast:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](\"b\")', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.lastIndexOf.call')"]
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
fn dynamic_index_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic indexOf", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_index_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcabc", "a😀b😀", Object("abcabc")];
const keys = ["indexOf", "lastIndexOf", "index" + "Of", "last" + "IndexOf"];
const calls = [
    [],
    ["bc"],
    [""],
    ["", 0],
    ["bc", 0],
    ["bc", 2],
    ["bc", -1],
    ["bc", Infinity],
    ["bc", -Infinity],
    ["bc", NaN],
    ["bc", "2"],
    [null],
    [undefined],
    ["😀"],
    ["😀", 2],
];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < keys.length; j++) {
        for (let k = 0; k < calls.length; k++) {
            show("dyn-r" + i + "k" + j + "a" + k, function () {
                let key = keys[j];
                let list = calls[k];
                if (list.length === 0) return receivers[i][key]();
                if (list.length === 1) return receivers[i][key](list[0]);
                return receivers[i][key](list[0], list[1]);
            });
        }
    }
}
const borrowedReceivers = ["abcabc", "a😀b😀", 1234512, true, Object("abcabc")];
for (let i = 0; i < borrowedReceivers.length; i++) {
    for (let k = 0; k < calls.length; k++) {
        show("borrow-index-r" + i + "a" + k, function () {
            let list = calls[k];
            return String.prototype.indexOf.call(borrowedReceivers[i], list[0], list[1]);
        });
        show("borrow-last-r" + i + "a" + k, function () {
            let list = calls[k];
            return String.prototype.lastIndexOf.call(borrowedReceivers[i], list[0], list[1]);
        });
    }
}
show("conv-order", function () {
    let log = [];
    let k = "indexOf";
    let result = "abcabc"[k]({ toString() { log.push("s"); return "bc"; } }, { valueOf() { log.push("p"); return 1; } });
    return [result, log];
});
show("needle-throw", function () {
    let k = "indexOf";
    try { "abc"[k]({ toString() { throw new RangeError("n"); } }, { valueOf() { throw new RangeError("p"); } }); }
    catch (e) { return e.name + ":" + e.message; }
});
show("symbol-needle", function () {
    try { "abc"["indexOf"](Symbol()); } catch (e) { return e.name + ":" + e.message; }
});
show("symbol-position", function () {
    try { "abc"["lastIndexOf"]("b", Symbol()); } catch (e) { return e.name + ":" + e.message; }
});
show("apply", function () {
    return [String.prototype.indexOf.apply("abcabc", ["bc", 2]), String.prototype.lastIndexOf.apply("abcabc", ["bc", 4])];
});
show("shadow", function () {
    String.prototype.indexOf = function (s, p) { return "shadow:" + s + ":" + p; };
    return String.prototype.indexOf.call("abc", "b", 1);
});
show("shadow-undefined", function () {
    String.prototype.indexOf = undefined;
    try { String.prototype.indexOf.call("abc", "b"); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic indexOf corpus", &expected, &actual);
}
