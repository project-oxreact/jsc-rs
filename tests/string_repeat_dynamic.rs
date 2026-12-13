// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `String.prototype.repeat` calls and `.call`/`.apply` forms.
//!
//! The receiver is converted with ToString and the count with the ordinary
//! number hint before the existing repeat implementation checks negative or
//! infinite counts and the result size. Hooks, Symbol/BigInt errors and UTF-16
//! code units stay observable. Borrowed calls use the repeat-specific nullish
//! receiver message and share the same conversion order. The ignored test
//! compares a bounded generated corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_repeat_dynamic -- --ignored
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
show("basic", () => { let k = "repeat"; return "ab"[k](3); });
show("zero", () => { let k = "repeat"; return "ab"[k](0); });
show("neg", () => { let k = "repeat"; return attempt(() => "ab"[k](-1)); });
show("inf", () => { let k = "repeat"; return attempt(() => "ab"[k](Infinity)); });
show("emptyInf", () => { let k = "repeat"; return attempt(() => ""[k](Infinity)); });
show("nan", () => { let k = "repeat"; return "ab"[k](NaN); });
show("frac", () => { let k = "repeat"; return "ab"[k](1.9); });
show("missing", () => { let k = "repeat"; return "ab"[k](); });
show("stringCount", () => { let k = "repeat"; return "ab"[k]("2"); });
show("hook", () => { let log = []; let k = "repeat"; let r = "ab"[k]({ valueOf() { log.push("v"); return 2; } }); return [r, log]; });
show("hookToString", () => { let log = []; let k = "repeat"; let r = "ab"[k]({ toString() { log.push("s"); return "2"; } }); return [r, log]; });
show("hookThrow", () => { let k = "repeat"; return attempt(() => "ab"[k]({ valueOf() { throw new RangeError("x"); } })); });
show("symbol", () => { let k = "repeat"; return attempt(() => "ab"[k](Symbol())); });
show("bigint", () => { let k = "repeat"; return attempt(() => "ab"[k](1n)); });
show("big", () => { let k = "repeat"; return attempt(() => "a"[k](2147483648)); });
show("utf16", () => { let k = "repeat"; return "😀"[k](2); });
show("wrapper", () => { let k = "repeat"; let o = Object("ab"); return o[k](2); });
show("grouped", () => { let k = "repeat"; return ("ab"[k])(2); });
show("nullDynamic", () => { let log = []; try { null[(log.push("k"), "repeat")]((log.push("a"), 2)); } catch (e) { log.push(e.name); } return log; });
show("borrow", () => String.prototype.repeat.call("ab", 2));
show("borrowNeg", () => attempt(() => String.prototype.repeat.call("ab", -1)));
show("borrowInf", () => attempt(() => String.prototype.repeat.call("ab", Infinity)));
show("borrowNull", () => [attempt(() => String.prototype.repeat.call(null, 2)), attempt(() => String.prototype.repeat.call(undefined, 2))]);
show("borrowNumber", () => [String.prototype.repeat.call(12, 2), String.prototype.repeat.call(true, 2)]);
show("borrowObject", () => String.prototype.repeat.call({ toString() { return "ab"; } }, 2));
show("borrowWrapper", () => String.prototype.repeat.call(Object("ab"), 2));
show("borrowSymbol", () => attempt(() => String.prototype.repeat.call(Symbol("s"), 2)));
show("borrowHook", () => { let log = []; let r = String.prototype.repeat.call("ab", { valueOf() { log.push("v"); return 2; } }); return [r, log]; });
show("borrowHookThrow", () => attempt(() => String.prototype.repeat.call("ab", { valueOf() { throw new RangeError("x"); } })));
show("borrowSymbolCount", () => attempt(() => String.prototype.repeat.call("ab", Symbol())));
show("borrowBigIntCount", () => attempt(() => String.prototype.repeat.call("ab", 1n)));
show("borrowBig", () => attempt(() => String.prototype.repeat.call("a", 2147483648)));
show("borrowUtf16", () => String.prototype.repeat.call("😀", 2));
show("borrowApply", () => String.prototype.repeat.apply("ab", [2]));
show("borrowApplyMissing", () => String.prototype.repeat.apply("ab", []));
show("customRepeat", () => { String.prototype.repeat = function (n) { return "customRepeat:" + this + ":" + n; }; let k = "repeat"; let r = "ab"[k](2); let c = String.prototype.repeat.call("ab", 2); delete String.prototype.repeat; return [r, c]; });
show("undefinedRepeat", () => { String.prototype.repeat = undefined; let k = "repeat"; return [attempt(() => "ab"[k](2)), attempt(() => String.prototype.repeat.call("ab", 2))]; });
"#;

const EXPECTED: &str = r#"basic:"ababab"
zero:""
neg:"RangeError:String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity"
inf:"RangeError:String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity"
emptyInf:"RangeError:String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity"
nan:""
frac:"ab"
missing:""
stringCount:"abab"
hook:["abab",["v"]]
hookToString:["abab",["s"]]
hookThrow:"RangeError:x"
symbol:"TypeError:Cannot convert a symbol to a number"
bigint:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
big:"RangeError:Out of memory"
utf16:"😀😀"
wrapper:"abab"
grouped:"abab"
nullDynamic:["k","TypeError"]
borrow:"abab"
borrowNeg:"RangeError:String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity"
borrowInf:"RangeError:String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity"
borrowNull:["TypeError:String.prototype.repeat requires that |this| not be null or undefined","TypeError:String.prototype.repeat requires that |this| not be null or undefined"]
borrowNumber:["1212","truetrue"]
borrowObject:"abab"
borrowWrapper:"abab"
borrowSymbol:"TypeError:Cannot convert a symbol to a string"
borrowHook:["abab",["v"]]
borrowHookThrow:"RangeError:x"
borrowSymbolCount:"TypeError:Cannot convert a symbol to a number"
borrowBigIntCount:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
borrowBig:"RangeError:Out of memory"
borrowUtf16:"😀😀"
borrowApply:"abab"
borrowApplyMissing:""
customRepeat:["customRepeat:ab:2","customRepeat:ab:2"]
undefinedRepeat:["TypeError:\"ab\"[k] is not a function. (In '\"ab\"[k](2)', '\"ab\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.repeat.call')"]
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
fn dynamic_repeat_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic repeat", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_repeat_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "ab", "abc", "😀", Object("ab")];
const keys = ["repeat", "rep" + "eat"];
const counts = [
    [],
    [0],
    [1],
    [2],
    [3],
    [-1],
    [NaN],
    [Infinity],
    [-Infinity],
    [1.9],
    ["2"],
    [null],
    [undefined],
];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < keys.length; j++) {
        for (let k = 0; k < counts.length; k++) {
            show("dyn-r" + i + "k" + j + "c" + k, function () {
                let key = keys[j];
                let list = counts[k];
                if (list.length === 0) return receivers[i][key]();
                return receivers[i][key](list[0]);
            });
        }
    }
}
const borrowedReceivers = ["ab", "abc", "😀", 12, true, Object("ab")];
for (let i = 0; i < borrowedReceivers.length; i++) {
    for (let k = 0; k < counts.length; k++) {
        show("borrow-r" + i + "c" + k, function () {
            return String.prototype.repeat.call(borrowedReceivers[i], counts[k][0]);
        });
    }
}
show("hook", function () {
    let log = [];
    let k = "repeat";
    let result = "ab"[k]({ valueOf() { log.push("v"); return 2; } });
    return [result, log];
});
show("hook-throw", function () {
    let k = "repeat";
    try { "ab"[k]({ valueOf() { throw new RangeError("x"); } }); }
    catch (e) { return e.name + ":" + e.message; }
});
show("symbol", function () {
    let k = "repeat";
    try { "ab"[k](Symbol()); } catch (e) { return e.name + ":" + e.message; }
});
show("bigint", function () {
    let k = "repeat";
    try { "ab"[k](1n); } catch (e) { return e.name + ":" + e.message; }
});
show("size", function () {
    let k = "repeat";
    try { "a"[k](2147483648); } catch (e) { return e.name + ":" + e.message; }
});
show("apply", function () {
    return String.prototype.repeat.apply("ab", [2]);
});
show("shadow", function () {
    String.prototype.repeat = function (n) { return "shadow:" + n; };
    return String.prototype.repeat.call("ab", 2);
});
show("shadow-undefined", function () {
    String.prototype.repeat = undefined;
    try { String.prototype.repeat.call("ab", 2); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic repeat corpus", &expected, &actual);
}
