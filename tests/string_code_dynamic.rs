// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `charCodeAt`/`codePointAt` calls and their `.call`/`.apply`
//! forms.
//!
//! A computed key resolves the virtual string method before arguments, then the
//! index argument is converted with the ordinary number hint so object hooks
//! and their exceptions stay observable. The existing string methods return
//! UTF-16 code units or full supplementary code points. Borrowed calls convert
//! the receiver with ToString (rejecting nullish and unboxing string wrappers)
//! before the index conversion. The ignored test compares a bounded generated
//! corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_code_dynamic -- --ignored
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
show("char", () => { let k = "charCodeAt"; return "abc"[k](1); });
show("point", () => { let k = "codePointAt"; return "abc"[k](1); });
show("charNeg", () => { let k = "charCodeAt"; return "abc"[k](-1); });
show("pointNeg", () => { let k = "codePointAt"; return "abc"[k](-1); });
show("charOut", () => { let k = "charCodeAt"; return "abc"[k](5); });
show("pointOut", () => { let k = "codePointAt"; return "abc"[k](5); });
show("missing", () => { let k = "codePointAt"; return "abc"[k](); });
show("extra", () => { let log = []; let k = "charCodeAt"; let r = "abc"[k](1, (log.push("b"), Symbol())); return [r, log]; });
show("order", () => { let log = []; let r = (log.push("r"), "abcdef")[(log.push("k"), "charCodeAt")]((log.push("a"), 2), (log.push("b"), 1)); return [r, log]; });
show("indexValueOf", () => { let log = []; let k = "charCodeAt"; let r = "abc"[k]({ valueOf() { log.push("v"); return 1; } }); return [r, log]; });
show("indexToString", () => { let log = []; let k = "codePointAt"; let r = "abc"[k]({ toString() { log.push("s"); return "1"; } }); return [r, log]; });
show("indexThrow", () => { let k = "charCodeAt"; return attempt(() => "abc"[k]({ valueOf() { throw new RangeError("x"); } })); });
show("symbol", () => { let k = "charCodeAt"; return attempt(() => "abc"[k](Symbol())); });
show("bigint", () => { let k = "codePointAt"; return attempt(() => "abc"[k](1n)); });
show("supplementary", () => { let k = "charCodeAt"; return ["😀"[k](0), "😀"[k](1)]; });
show("supplementaryPoint", () => { let k = "codePointAt"; return ["😀"[k](0), "😀"[k](1)]; });
show("lonePoint", () => { let k = "codePointAt"; return "a\ud800b"[k](1); });
show("wrapper", () => { let k = "charCodeAt"; let o = Object("abc"); return o[k](1); });
show("grouped", () => { let k = "codePointAt"; return ("abc"[k])(1); });
show("nullDynamic", () => { let log = []; try { null[(log.push("k"), "charCodeAt")]((log.push("a"), 1)); } catch (e) { log.push(e.name); } return log; });
show("borrowChar", () => String.prototype.charCodeAt.call("abc", 1));
show("borrowPoint", () => String.prototype.codePointAt.call("abc", 1));
show("borrowMissing", () => String.prototype.codePointAt.call("abc"));
show("borrowExtra", () => { let log = []; let r = String.prototype.charCodeAt.call("abc", 1, (log.push("extra"), Symbol())); return [r, log]; });
show("borrowNumber", () => [String.prototype.charCodeAt.call(42, 0), String.prototype.codePointAt.call(42, 0)]);
show("borrowBool", () => [String.prototype.charCodeAt.call(true, 0), String.prototype.codePointAt.call(true, 0)]);
show("borrowObject", () => [String.prototype.charCodeAt.call({ toString() { return "abc"; } }, 1), String.prototype.codePointAt.call({ toString() { return "abc"; } }, 1)]);
show("borrowWrapper", () => String.prototype.charCodeAt.call(Object("abc"), 1));
show("borrowNull", () => [attempt(() => String.prototype.charCodeAt.call(null, 0)), attempt(() => String.prototype.codePointAt.call(null, 0))]);
show("borrowSymbol", () => attempt(() => String.prototype.charCodeAt.call(Symbol("s"), 0)));
show("borrowIndex", () => { let log = []; let r = String.prototype.charCodeAt.call("abc", { valueOf() { log.push("v"); return -1; } }); return [r, log]; });
show("borrowIndexThrow", () => attempt(() => String.prototype.codePointAt.call("abc", { toString() { throw new RangeError("i"); } })));
show("borrowSymbolIndex", () => attempt(() => String.prototype.charCodeAt.call("abc", Symbol())));
show("borrowBigIntIndex", () => attempt(() => String.prototype.codePointAt.call("abc", 1n)));
show("borrowSupplementary", () => [String.prototype.charCodeAt.call("😀", 0), String.prototype.charCodeAt.call("😀", 1)]);
show("borrowSupplementaryPoint", () => [String.prototype.codePointAt.call("😀", 0), String.prototype.codePointAt.call("😀", 1)]);
show("borrowApply", () => [String.prototype.charCodeAt.apply("abc", [1]), String.prototype.codePointAt.apply("abc", [1])]);
show("borrowApplyObject", () => String.prototype.codePointAt.apply({ toString() { return "abc"; } }, [1]));
show("borrowApplyEmpty", () => attempt(() => String.prototype.codePointAt.apply("abc", [])));
show("borrowOrder", () => { let log = []; let r = String.prototype.charCodeAt.call({ toString() { log.push("r"); return "abc"; } }, { valueOf() { log.push("i"); return 1; } }); return [r, log]; });
show("customChar", () => { String.prototype.charCodeAt = function (i) { return "customChar:" + this + ":" + i; }; let k = "charCodeAt"; let r = "abc"[k](1); let c = String.prototype.charCodeAt.call("xyz", 2); delete String.prototype.charCodeAt; return [r, c]; });
show("customPoint", () => { String.prototype.codePointAt = function (i) { return "customPoint:" + this + ":" + i; }; let k = "codePointAt"; let r = "abc"[k](1); let c = String.prototype.codePointAt.call("xyz", 2); delete String.prototype.codePointAt; return [r, c]; });
show("undefinedChar", () => { String.prototype.charCodeAt = undefined; let k = "charCodeAt"; return [attempt(() => "abc"[k](1)), attempt(() => String.prototype.charCodeAt.call("abc", 1))]; });
show("undefinedPoint", () => { String.prototype.codePointAt = undefined; let k = "codePointAt"; return [attempt(() => "abc"[k](1)), attempt(() => String.prototype.codePointAt.call("abc", 1))]; });
"#;

const EXPECTED: &str = r#"char:98
point:98
charNeg:null
pointNeg:undefined
charOut:null
pointOut:undefined
missing:97
extra:[98,["b"]]
order:[99,["r","k","a","b"]]
indexValueOf:[98,["v"]]
indexToString:[98,["s"]]
indexThrow:"RangeError:x"
symbol:"TypeError:Cannot convert a symbol to a number"
bigint:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
supplementary:[55357,56832]
supplementaryPoint:[128512,56832]
lonePoint:55296
wrapper:98
grouped:98
nullDynamic:["k","TypeError"]
borrowChar:98
borrowPoint:98
borrowMissing:97
borrowExtra:[98,["extra"]]
borrowNumber:[52,52]
borrowBool:[116,116]
borrowObject:[98,98]
borrowWrapper:98
borrowNull:["TypeError:Type error","TypeError:Type error"]
borrowSymbol:"TypeError:Cannot convert a symbol to a string"
borrowIndex:[null,["v"]]
borrowIndexThrow:"RangeError:i"
borrowSymbolIndex:"TypeError:Cannot convert a symbol to a number"
borrowBigIntIndex:"TypeError:Conversion from 'BigInt' to 'number' is not allowed."
borrowSupplementary:[55357,56832]
borrowSupplementaryPoint:[128512,56832]
borrowApply:[98,98]
borrowApplyObject:98
borrowApplyEmpty:97
borrowOrder:[98,["r","i"]]
customChar:["customChar:abc:1","customChar:xyz:2"]
customPoint:["customPoint:abc:1","customPoint:xyz:2"]
undefinedChar:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.charCodeAt.call')"]
undefinedPoint:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](1)', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.codePointAt.call')"]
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
fn dynamic_char_code_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic charCodeAt", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_char_code_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "😀", "a😀b", Object("abc")];
const keys = ["charCodeAt", "codePointAt", "char" + "CodeAt", "code" + "PointAt"];
const indexes = [
    [undefined],
    [0],
    [1],
    [2],
    [-1],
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
const borrowedReceivers = ["abc", "😀", "a😀b", 42, true, Object("abc")];
for (let i = 0; i < borrowedReceivers.length; i++) {
    for (let k = 0; k < indexes.length; k++) {
        show("borrow-char-r" + i + "i" + k, function () {
            return String.prototype.charCodeAt.call(borrowedReceivers[i], indexes[k][0]);
        });
        show("borrow-point-r" + i + "i" + k, function () {
            return String.prototype.codePointAt.call(borrowedReceivers[i], indexes[k][0]);
        });
    }
}
show("order", function () {
    let log = [];
    let result = (log.push("r"), "abcdef")[(log.push("k"), "charCodeAt")](
        (log.push("a"), 2),
        (log.push("b"), 1),
    );
    return [result, log];
});
show("index-valueof", function () {
    let log = [];
    let result = String.prototype.charCodeAt.call("abc", { valueOf() { log.push("v"); return 1; } });
    return [result, log];
});
show("index-throw", function () {
    try { String.prototype.codePointAt.call("abc", { toString() { throw new RangeError("i"); } }); }
    catch (e) { return e.name + ":" + e.message; }
});
show("nullish", function () {
    let log = [];
    try { String.prototype.charCodeAt.call(null, (log.push("a"), 0)); }
    catch (e) { log.push(e.name); }
    return log;
});
show("symbol", function () {
    try { String.prototype.charCodeAt.call(Symbol("s"), 0); }
    catch (e) { return e.name + ":" + e.message; }
});
show("apply", function () {
    return [String.prototype.charCodeAt.apply("abc", [1]), String.prototype.codePointAt.apply("abc", [1])];
});
show("shadow", function () {
    String.prototype.charCodeAt = function (i) { return "shadow:" + i; };
    return String.prototype.charCodeAt.call("abc", 1);
});
show("shadow-undefined", function () {
    String.prototype.charCodeAt = undefined;
    try { String.prototype.charCodeAt.call("abc", 1); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic charCodeAt corpus", &expected, &actual);
}

#[test]
fn first_class_code_unit_access_ropes_cross_realm_gc_and_budgets() {
    use jsc_rs::compiler::{RuntimeValue, compile};
    use jsc_rs::interpreter::Error;

    let run = |source: &str| {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(1_000_000)
            .unwrap()
    };
    let text = |s: &str| RuntimeValue::String(s.encode_utf16().collect::<Vec<_>>().into());

    // Descriptors and non-constructibility for at, charAt, charCodeAt, codePointAt.
    assert_eq!(
        run(
            r#"["at", "charAt", "charCodeAt", "codePointAt"].map(function (name) {
            var d = Object.getOwnPropertyDescriptor(String.prototype, name);
            var ctorErr = false;
            try { new d.value(); } catch (e) { ctorErr = e instanceof TypeError; }
            return [
                d.writable, d.enumerable, d.configurable,
                typeof d.value, d.value.length, d.value.name === name,
                Object.getPrototypeOf(d.value) === Function.prototype,
                ctorErr
            ].join(",");
        }).join("|")"#
        ),
        text(
            "true,false,true,function,1,true,true,true|true,false,true,function,1,true,true,true|true,false,true,function,1,true,true,true|true,false,true,function,1,true,true,true"
        )
    );
    // O(log n) rope indexing on 2M-unit rope, including a surrogate pair split across leaves.
    assert_eq!(
        run(r#"var left = "a".repeat(1000000) + "\ud83d";
               var right = "\ude00" + "z".repeat(1000000);
               var rope = left + right;
               [
                   rope.length,
                   rope.at(0), rope.at(-1),
                   rope.charAt(1000000).charCodeAt(0).toString(16),
                   rope.charCodeAt(1000000).toString(16),
                   rope.charCodeAt(1000001).toString(16),
                   rope.codePointAt(1000000).toString(16),
                   rope.codePointAt(1000001).toString(16),
                   rope.at(rope.length) === undefined,
                   rope.charAt(-1),
                   Number.isNaN(rope.charCodeAt(-1)),
                   rope.codePointAt(rope.length) === undefined
               ].join("|")"#),
        text("2000002|a|z|d83d|d83d|de00|1f600|de00|true||true|true")
    );
    // Flat vs rope equivalence, array/plain object receivers, overridden wrappers, cross-realm, GC, delete, stack frames.
    assert_eq!(
        run(r#"var g = createGlobalObject();
               var te = false;
               try { g.String.prototype.charCodeAt.call(null, 0); } catch (e) { te = e instanceof g.TypeError && !(e instanceof TypeError); }
               var w = new g.String("raw");
               w.toString = function () { gc(); return "xy"; };
               var s = String.prototype.charAt.call([1, 2], 1);
               var c = String.prototype.codePointAt.call(w, { valueOf() { gc(); return 1; } });
               var f = String.prototype.charCodeAt;
               var stackOk = false;
               try { "a".codePointAt({ valueOf() { throw new Error("boom"); } }); } catch (e) {
                   stackOk = e.stack.indexOf("codePointAt@[native code]") >= 0;
               }
               [te, s, c, Reflect.apply(f, "ab", [0]), stackOk].join("|")"#),
        text("true|,|121|97|true")
    );
    for m in ["at", "charAt", "charCodeAt", "codePointAt"] {
        assert_eq!(
            run(&format!(
                "delete String.prototype.{m}; try {{ \"abc\".{m}(0); \"ok\" }} catch (e) {{ e.name }}"
            )),
            text("TypeError"),
            "delete {m}"
        );
    }
    assert!(matches!(
        compile(
            &r#""abc".charCodeAt({ valueOf() { for (var i = 0; i < 1000; i++) {} return 0; } })"#
                .encode_utf16()
                .collect::<Vec<_>>()
        )
        .unwrap()
        .execute_value(50),
        Err(Error::BudgetExceeded(_))
    ));
}
