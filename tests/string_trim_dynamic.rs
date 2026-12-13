// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `String.prototype.trim`/`trimStart`/`trimEnd` and borrowed calls.
//!
//! The receiver is converted with ToString (observable for objects) and the
//! existing trim implementations run on the result. Extra arguments are
//! evaluated but not converted, and missing/nullish receivers throw the usual
//! `Type error`. The ignored test compares a bounded generated corpus with the
//! native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_trim_dynamic -- --ignored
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
function units(s) { let a = []; for (let i = 0; i < s.length; i++) a.push(s.charCodeAt(i)); return a; }
show("trim", () => { let k = "trim"; return "  x  "[k](); });
show("trimStart", () => { let k = "trimStart"; return "  x  "[k](); });
show("trimEnd", () => { let k = "trimEnd"; return "  x  "[k](); });
show("ws", () => { let k = "trim"; return units("\u0009\u000a\u000b\u000c\u000d\u0020\u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeffx\u0009\u000a\u000b\u000c\u000d\u0020\u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u2028\u2029\u202f\u205f\u3000\ufeff"[k]()); });
show("nonws", () => { let k = "trim"; return units("\u0085\u180e\u200bx\u0085\u180e\u200b"[k]()); });
show("startWs", () => { let k = "trimStart"; return units("\u00a0 x \u00a0"[k]()); });
show("endWs", () => { let k = "trimEnd"; return units("\u00a0 x \u00a0"[k]()); });
show("extra", () => { let log = []; let k = "trim"; let r = "  x  "[k]((log.push("a"), Symbol())); return [r, log]; });
show("wrapper", () => { let k = "trim"; let o = Object("  x  "); return o[k](); });
show("grouped", () => { let k = "trimStart"; return ("  x  "[k])(); });
show("nullDynamic", () => { let log = []; try { null[(log.push("k"), "trim")]((log.push("a"), 1)); } catch (e) { log.push(e.name); } return log; });
show("borrowTrim", () => String.prototype.trim.call("  x  "));
show("borrowStart", () => String.prototype.trimStart.call("  x  "));
show("borrowEnd", () => String.prototype.trimEnd.call("  x  "));
show("borrowNumber", () => [String.prototype.trim.call(42), String.prototype.trimStart.call(true)]);
show("borrowNull", () => [attempt(() => String.prototype.trim.call(null)), attempt(() => String.prototype.trimStart.call(undefined)), attempt(() => String.prototype.trimEnd.call())]);
show("borrowSymbol", () => attempt(() => String.prototype.trim.call(Symbol("s"))));
show("borrowObject", () => { let log = []; let o = { toString() { log.push("t"); return "  x  "; } }; let r = String.prototype.trim.call(o); return [r, log]; });
show("borrowPrimitive", () => { let log = []; let o = { [Symbol.toPrimitive](h) { log.push(h); return "  x  "; } }; let r = String.prototype.trimEnd.call(o); return [r, log]; });
show("borrowThrow", () => attempt(() => String.prototype.trim.call({ toString() { throw new RangeError("t"); } })));
show("borrowWrapper", () => String.prototype.trimStart.call(Object("  x  ")));
show("borrowApply", () => String.prototype.trim.apply("  x  ", [Symbol()]));
show("borrowApplyEmpty", () => String.prototype.trimEnd.apply("  x  ", []));
show("borrowExtra", () => { let log = []; let r = String.prototype.trim.call("  x  ", (log.push("a"), Symbol())); return [r, log]; });
show("customTrim", () => { String.prototype.trim = function () { return "customTrim:" + this; }; let k = "trim"; let r = "  x  "[k](); let c = String.prototype.trim.call("  x  "); delete String.prototype.trim; return [r, c]; });
show("customStart", () => { String.prototype.trimStart = function () { return "customStart:" + this; }; let k = "trimStart"; let r = "  x  "[k](); let c = String.prototype.trimStart.call("  x  "); delete String.prototype.trimStart; return [r, c]; });
show("customEnd", () => { String.prototype.trimEnd = function () { return "customEnd:" + this; }; let k = "trimEnd"; let r = "  x  "[k](); let c = String.prototype.trimEnd.call("  x  "); delete String.prototype.trimEnd; return [r, c]; });
show("undefinedTrim", () => { String.prototype.trim = undefined; let k = "trim"; return [attempt(() => "  x  "[k]()), attempt(() => String.prototype.trim.call("  x  "))]; });
show("undefinedStart", () => { String.prototype.trimStart = undefined; let k = "trimStart"; return [attempt(() => "  x  "[k]()), attempt(() => String.prototype.trimStart.call("  x  "))]; });
show("undefinedEnd", () => { String.prototype.trimEnd = undefined; let k = "trimEnd"; return [attempt(() => "  x  "[k]()), attempt(() => String.prototype.trimEnd.call("  x  "))]; });
"#;

const EXPECTED: &str = r#"trim:"x"
trimStart:"x  "
trimEnd:"  x"
ws:[120]
nonws:[133,6158,8203,120,133,6158,8203]
startWs:[120,32,160]
endWs:[160,32,120]
extra:["x",["a"]]
wrapper:"x"
grouped:"x  "
nullDynamic:["k","TypeError"]
borrowTrim:"x"
borrowStart:"x  "
borrowEnd:"  x"
borrowNumber:["42","true"]
borrowNull:["TypeError:Type error","TypeError:Type error","TypeError:Type error"]
borrowSymbol:"TypeError:Cannot convert a symbol to a string"
borrowObject:["x",["t"]]
borrowPrimitive:["  x",["string"]]
borrowThrow:"RangeError:t"
borrowWrapper:"x  "
borrowApply:"x"
borrowApplyEmpty:"  x"
borrowExtra:["x",["a"]]
customTrim:["customTrim:  x  ","customTrim:  x  "]
customStart:["customStart:  x  ","customStart:  x  "]
customEnd:["customEnd:  x  ","customEnd:  x  "]
undefinedTrim:["TypeError:\"  x  \"[k] is not a function. (In '\"  x  \"[k]()', '\"  x  \"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.trim.call')"]
undefinedStart:["TypeError:\"  x  \"[k] is not a function. (In '\"  x  \"[k]()', '\"  x  \"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.trimStart.call')"]
undefinedEnd:["TypeError:\"  x  \"[k] is not a function. (In '\"  x  \"[k]()', '\"  x  \"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.trimEnd.call')"]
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
fn dynamic_trim_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic trim", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_trim_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = [
    "", "x", "  x  ", "\t\n x \r", "\u00a0x\u00a0", "\u0085\u180e\u200bx\u200b",
    "\u2028x\u2029", "\ufeffx\ufeff", "a\u3000b", Object("  x  "),
];
const keys = ["trim", "trimStart", "trimEnd", "tri" + "m", "trim" + "Start", "trim" + "End"];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < keys.length; j++) {
        show("dyn-r" + i + "k" + j, function () {
            let key = keys[j];
            return receivers[i][key]();
        });
    }
}
const borrowedReceivers = ["", "x", "  x  ", "\t\n x \r", "\u00a0x\u00a0", 42, true, Object("  x  ")];
for (let i = 0; i < borrowedReceivers.length; i++) {
    show("borrow-trim-r" + i, function () { return String.prototype.trim.call(borrowedReceivers[i]); });
    show("borrow-start-r" + i, function () { return String.prototype.trimStart.call(borrowedReceivers[i]); });
    show("borrow-end-r" + i, function () { return String.prototype.trimEnd.call(borrowedReceivers[i]); });
}
show("hook", function () {
    let log = [];
    let o = { toString() { log.push("t"); return "  x  "; } };
    return [String.prototype.trim.call(o), log];
});
show("hook-start", function () {
    let log = [];
    let o = { toString() { log.push("t"); return "  x  "; } };
    return [String.prototype.trimStart.call(o), log];
});
show("hook-end", function () {
    let log = [];
    let o = { toString() { log.push("t"); return "  x  "; } };
    return [String.prototype.trimEnd.call(o), log];
});
show("hook-throw", function () {
    try { String.prototype.trim.call({ toString() { throw new RangeError("t"); } }); }
    catch (e) { return e.name + ":" + e.message; }
});
show("symbol", function () {
    try { String.prototype.trim.call(Symbol("s")); } catch (e) { return e.name + ":" + e.message; }
});
show("nullish", function () {
    let log = [];
    try { String.prototype.trim.call(null, (log.push("a"), 0)); } catch (e) { log.push(e.name); }
    return log;
});
show("apply", function () {
    return [String.prototype.trim.apply("  x  ", []), String.prototype.trimStart.apply("  x  ", [])];
});
show("shadow", function () {
    String.prototype.trim = function () { return "shadow"; };
    return String.prototype.trim.call("  x  ");
});
show("shadow-undefined", function () {
    String.prototype.trim = undefined;
    try { String.prototype.trim.call("  x  "); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic trim corpus", &expected, &actual);
}

#[test]
fn first_class_trim_case_normalize_and_well_formed_ropes_cross_realm_gc_and_budgets() {
    use jsc_rs::compiler::{RuntimeValue, compile};
    use jsc_rs::interpreter::Error;

    let run = |source: &str| {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(1_000_000)
            .unwrap()
    };
    let text = |s: &str| RuntimeValue::String(s.encode_utf16().collect::<Vec<_>>().into());

    // Descriptors (length 0), Annex B trimLeft/trimRight identity, and non-constructibility.
    assert_eq!(
        run(
            r#"var names = ["trim", "trimStart", "trimEnd", "isWellFormed", "toWellFormed", "toLowerCase", "toUpperCase", "normalize"];
               var descs = names.every(function (name) {
                   var d = Object.getOwnPropertyDescriptor(String.prototype, name);
                   var ctorErr = false;
                   try { new d.value(); } catch (e) { ctorErr = e instanceof TypeError; }
                   return d.writable && !d.enumerable && d.configurable
                       && typeof d.value === "function"
                       && d.value.length === 0
                       && d.value.name === name
                       && Object.getPrototypeOf(d.value) === Function.prototype
                       && ctorErr;
               });
               [
                   descs,
                   String.prototype.trimLeft === String.prototype.trimStart,
                   String.prototype.trimRight === String.prototype.trimEnd,
                   String.prototype.trimLeft.name,
                   String.prototype.trimRight.name
               ].join("|")"#
        ),
        text("true|true|true|trimStart|trimEnd")
    );
    // Bounded rope-aware trimming on 2M-unit ropes without flattening.
    assert_eq!(
        run(
            r#"var big = " \t\uFEFF" + "x".repeat(2000000) + "\u2028\n ";
               var t = big.trim();
               var ts = big.trimStart();
               var te = big.trimEnd();
               var tl = big.trimLeft();
               var tr = big.trimRight();
               [
                   t.length, t[0], t[t.length - 1],
                   ts.length, ts[0],
                   te.length, te[te.length - 1],
                   tl.length === ts.length,
                   tr.length === te.length
               ].join("|")"#
        ),
        text("2000000|x|x|2000003|x|2000003|x|true|true")
    );
    // All-whitespace giant rope stops cleanly at the bounded scan limit.
    assert!(matches!(
        compile(&r#"" ".repeat(2000000).trim()"#.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(100_000),
        Err(Error::StringLimit)
    ));
    // Observable coercion order, normalize form argument (undefined vs object returning undefined vs symbol),
    // overridden wrappers, cross-realm errors, GC, delete, stack frames, and budgets.
    assert_eq!(
        run(r#"var g = createGlobalObject();
               var te = false, normErr = false, normSym = false;
               try { g.String.prototype.toLowerCase.call(null); } catch (e) { te = e instanceof g.TypeError && !(e instanceof TypeError); }
               try { g.String.prototype.normalize.call("a", { toString() { return undefined; } }); } catch (e) { normErr = e instanceof g.RangeError && !(e instanceof RangeError); }
               try { g.String.prototype.normalize.call("a", Symbol()); } catch (e) { normSym = e instanceof g.TypeError && !(e instanceof TypeError); }
               var w = new g.String("raw");
               w.toString = function () { gc(); return "  AbC  "; };
               var stackOk = false;
               try { String.prototype.toUpperCase.call({ toString() { throw new Error("boom"); } }); } catch (e) {
                   stackOk = e.stack.indexOf("toUpperCase@[native code]") >= 0;
               }
               [
                   te, normErr, normSym,
                   w.trim().toLowerCase(),
                   String.prototype.toUpperCase.call(w).trim(),
                   "a\ud800".isWellFormed(),
                   "a\ud800".toWellFormed().isWellFormed(),
                   stackOk
               ].join("|")"#),
        text("true|true|true|abc|ABC|false|true|true")
    );
    for m in [
        "trim",
        "trimStart",
        "trimEnd",
        "trimLeft",
        "trimRight",
        "isWellFormed",
        "toWellFormed",
        "toLowerCase",
        "toUpperCase",
        "normalize",
    ] {
        assert_eq!(
            run(&format!(
                "delete String.prototype.{m}; try {{ \"a\".{m}(); \"ok\" }} catch (e) {{ e.name }}"
            )),
            text("TypeError"),
            "delete {m}"
        );
    }
    assert!(matches!(
        compile(
            &r#"String.prototype.trim.call({ toString() { for (var i = 0; i < 1000; i++) {} return "a"; } })"#
                .encode_utf16()
                .collect::<Vec<_>>()
        )
        .unwrap()
        .execute_value(50),
        Err(Error::BudgetExceeded(_))
    ));
}
