// SPDX-License-Identifier: BSD-3-Clause
//! Cross-cutting equivalence, exotic-input, rope-awareness, descriptor,
//! identifier, GC, budget, and bounded native-differential checks across all
//! first-class realm-owned `String.prototype` builtins.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_intrinsics_equivalence -- --ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(2_000_000).unwrap()
}

fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

#[test]
fn flat_and_rope_strings_are_equivalent_across_all_intrinsics() {
    // Construct identical logical strings: one flat, one rope (> 65536 units)
    // with lone surrogates and a valid surrogate pair split across rope leaves.
    let source = r#"
        var body = "a".repeat(35000);
        var ropeLeft = " \t" + body + "\ud83d";
        var ropeRight = "\ude00\ud800AbC" + body + "\n ";
        var rope = ropeLeft + ropeRight;
        // Build an exact short slice pair around the boundary for flat-vs-rope checks.
        var midStart = 35000;
        var ropeMid = rope.slice(midStart, midStart + 12);
        var flatMid = "aa\ud83d\ude00\ud800AbCaaaa";
        gc();
        var eqMid = (ropeMid === flatMid) && (ropeMid == flatMid);

        // Compare operations on a 70008-unit rope vs direct checks, plus GC and stable keys.
        var trimmed = rope.trim();
        var trimStart = rope.trimStart();
        var trimEnd = rope.trimEnd();
        var padded = rope.padStart(rope.length + 3, "xy");
        var paddedEnd = rope.padEnd(rope.length + 3, "xy");
        var repeated = ropeMid.repeat(2);
        var cat = ropeLeft.concat(ropeRight);
        gc();

        // Stable property keys from flat vs rope slices, including lone surrogates.
        var keyFlat = "\ud800key\ud83d\ude00";
        var keyRope = ("\ud800".repeat(1) + "a".repeat(70000) + keyFlat).slice(70001);
        var bag = {};
        bag[keyFlat] = 77;
        gc();

        [
            eqMid,
            cat === rope,
            cat.length === rope.length,
            trimmed.length === rope.length - 4,
            trimStart.length === rope.length - 2,
            trimEnd.length === rope.length - 2,
            padded.startsWith("xyx \t"),
            paddedEnd.endsWith("\n xyx"),
            rope.at(35002).charCodeAt(0).toString(16),
            rope.charAt(35003).charCodeAt(0).toString(16),
            rope.charCodeAt(35004).toString(16),
            rope.codePointAt(35002).toString(16),
            rope.substring(35002, 35008) === "\ud83d\ude00\ud800AbC",
            rope.substr(35002, 6) === "\ud83d\ude00\ud800AbC",
            rope.startsWith(" \taaa"),
            rope.endsWith("aaa\n "),
            rope.indexOf("", 50000),
            rope.lastIndexOf("", 50000),
            rope.includes("", 999999),
            repeated === flatMid + flatMid,
            ropeMid.isWellFormed() === flatMid.isWellFormed(),
            ropeMid.toWellFormed() === flatMid.toWellFormed(),
            ropeMid.toLowerCase() === flatMid.toLowerCase(),
            ropeMid.toUpperCase() === flatMid.toUpperCase(),
            bag[keyRope]
        ].join("|")
    "#;
    assert_eq!(
        value(source),
        text(
            "true|true|true|true|true|true|true|true|d83d|de00|d800|1f600|true|true|true|true|50000|50000|true|true|true|true|true|true|77"
        )
    );
}

#[test]
fn exotic_proxies_detached_views_descriptor_replacement_and_budgets() {
    // Proxy get traps on receivers, descriptor getters on String.prototype,
    // detached TypedArray conversion errors, and abrupt completions.
    let source = r#"
        var log = [];
        var proxyRecv = new Proxy(
            { toString() { log.push("toString"); return "  AbC  "; } },
            {
                get(target, prop, receiver) {
                    log.push("get:" + String(prop));
                    return Reflect.get(target, prop, receiver);
                }
            }
        );
        var trimmed = String.prototype.trim.call(proxyRecv);

        // Proxy around a String wrapper triggers get trap on method lookup;
        // raw Proxy fails String.prototype.toString brand check, while forwarding toString succeeds.
        var wrapLog = [];
        var rawWrapProxy = new Proxy(new String("abcdef"), {
            get(target, prop, receiver) {
                wrapLog.push(String(prop));
                return Reflect.get(target, prop, receiver);
            }
        });
        var rawProxyErr = "";
        try {
            rawWrapProxy.slice(1, 4);
        } catch (e) {
            rawProxyErr = e.name;
        }
        var fwdWrapProxy = new Proxy(new String("abcdef"), {
            get(target, prop, receiver) {
                var v = Reflect.get(target, prop, receiver);
                return prop === "toString" ? function () { return String.prototype.toString.call(target); } : v;
            }
        });
        var sliced = fwdWrapProxy.slice(1, 4);

        // Descriptor replacement via accessor (on wrapper) and via data descriptor (on primitive).
        var origPad = Object.getOwnPropertyDescriptor(String.prototype, "padStart");
        var getterHits = 0;
        Object.defineProperty(String.prototype, "padStart", {
            get() {
                getterHits++;
                return function (n, f) { return "acc:" + this + ":" + n + ":" + f; };
            },
            configurable: true
        });
        var viaGetter = new String("x").padStart(3, "0");
        Object.defineProperty(String.prototype, "padStart", {
            value: function (n, f) { return "data:" + this + ":" + n + ":" + f; },
            writable: true,
            enumerable: false,
            configurable: true
        });
        var viaData = "x".padStart(3, "0");
        Object.defineProperty(String.prototype, "padStart", origPad);
        var restored = "x".padStart(3, "0");

        // Detached TypedArray passed as receiver or argument throws TypeError.
        var buf = new ArrayBuffer(8);
        var view = new Uint8Array(buf);
        view[0] = 65;
        var beforeDetach = String.prototype.concat.call("v:", view);
        buf.transfer();
        var detachedErr = "";
        try {
            String.prototype.concat.call("v:", view);
        } catch (e) {
            detachedErr = e.name;
        }
        var detachedPadErr = "";
        try {
            String.prototype.padStart.call(view, 5, "0");
        } catch (e) {
            detachedPadErr = e.name;
        }

        [
            trimmed,
            log.join(","),
            rawProxyErr,
            sliced,
            wrapLog[0],
            getterHits,
            viaGetter,
            viaData,
            restored,
            beforeDetach,
            detachedErr,
            detachedPadErr
        ].join("|")
    "#;
    assert_eq!(
        value(source),
        text(
            "AbC|get:Symbol(Symbol.toPrimitive),get:toString,toString|TypeError|bcd|slice|1|acc:x:3:0|data:x:3:0|00x|v:65,0,0,0,0,0,0,0|TypeError|TypeError"
        )
    );

    // Budget enforcement in ordinary script calls.
    assert!(matches!(
        script(
            r#"var p = new Proxy({}, { get() { for (var i = 0; i < 1000; i++) {} return undefined; } });
               String.prototype.includes.call("abc", p)"#
        )
        .execute_value(50),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn shell_and_script_agree_on_real_string_intrinsics() {
    let probe = r#"
        var g = createGlobalObject();
        print([
            String.prototype.concat.length,
            String.prototype.padStart.length,
            String.prototype.padEnd.length,
            String.prototype.repeat.length,
            String.prototype.slice.length,
            String.prototype.substring.length,
            String.prototype.substr.length,
            String.prototype.at.length,
            String.prototype.charAt.length,
            String.prototype.charCodeAt.length,
            String.prototype.codePointAt.length,
            String.prototype.indexOf.length,
            String.prototype.lastIndexOf.length,
            String.prototype.includes.length,
            String.prototype.startsWith.length,
            String.prototype.endsWith.length,
            String.prototype.trim.length,
            String.prototype.trimStart.length,
            String.prototype.trimEnd.length,
            String.prototype.trimLeft === String.prototype.trimStart,
            String.prototype.trimRight === String.prototype.trimEnd,
            String.prototype.isWellFormed.length,
            String.prototype.toWellFormed.length,
            String.prototype.toLowerCase.length,
            String.prototype.toUpperCase.length,
            String.prototype.normalize.length,
            g.String.prototype.concat !== String.prototype.concat,
            g.String.prototype.padStart !== String.prototype.padStart,
            g.String.prototype.trimLeft === g.String.prototype.trimStart
        ].join(","));
    "#;
    let output = Command::new("timeout")
        .arg("40s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", probe])
        .output()
        .expect("run rust jsc shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "shell failed: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "1,1,1,1,2,2,2,1,1,1,1,1,1,1,1,1,0,0,0,true,true,0,0,0,0,0,true,true,true"
    );
}

// ---------------------------------------------------------------------------------------
// Bounded live comparison with the pinned native shell (small inputs only).
// ---------------------------------------------------------------------------------------

const TIMEOUT: &str = "40s";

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

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

const BOUNDED_CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const methods = [
    ["concat", 1], ["padStart", 1], ["padEnd", 1], ["repeat", 1],
    ["slice", 2], ["substring", 2], ["substr", 2],
    ["at", 1], ["charAt", 1], ["charCodeAt", 1], ["codePointAt", 1],
    ["indexOf", 1], ["lastIndexOf", 1], ["includes", 1], ["startsWith", 1], ["endsWith", 1],
    ["trim", 0], ["trimStart", 0], ["trimEnd", 0], ["trimLeft", 0], ["trimRight", 0],
    ["isWellFormed", 0], ["toWellFormed", 0], ["toLowerCase", 0], ["toUpperCase", 0],
    ["normalize", 0],
];
for (const [m, len] of methods) {
    show("desc-" + m, () => {
        const d = Object.getOwnPropertyDescriptor(String.prototype, m);
        return [d.writable, d.enumerable, d.configurable, typeof d.value, d.value.length === len, d.value.name];
    });
}
show("trim-aliases", () => [
    String.prototype.trimLeft === String.prototype.trimStart,
    String.prototype.trimRight === String.prototype.trimEnd,
]);
show("lazy-pad", () => {
    let log = [];
    let a = "abc".padStart({ valueOf() { log.push("l1"); return 3.9; } }, { toString() { log.push("f1"); return "*"; } });
    let b = "abc".padEnd({ valueOf() { log.push("l2"); return 5.9; } }, { toString() { log.push("f2"); return "xy"; } });
    let c = "abc".padStart(Infinity, { toString() { log.push("empty"); return ""; } });
    return [a, b, c, log];
});
show("undef-obj-bounds", () => {
    let u = { valueOf() { return undefined; } };
    return [
        "abcdef".slice(2, u),
        "abcdef".substring(2, u),
        "abcdef".substr(2, u),
        "abcdef".endsWith("a", u),
        "abcdef".endsWith("f", undefined),
    ];
});
show("normalize-obj-undef", () => "a".normalize({ toString() { return undefined; } }));
show("normalize-sym", () => "a".normalize(Symbol()));
show("proxy-recv", () => {
    let log = [];
    let p = new Proxy({ toString() { log.push("s"); return "  Hi  "; } }, {
        get(t, k, r) { log.push(String(k)); return Reflect.get(t, k, r); }
    });
    return [String.prototype.trim.call(p), log];
});
show("wrapper-override", () => {
    let w = new String("raw");
    w.toString = () => "  xy  ";
    return [w.trim(), w.padStart(8, "*"), w.slice(2, 4), w.concat("!")];
});
show("detached-view", () => {
    let b = new ArrayBuffer(4);
    let v = new Uint8Array(b);
    b.transfer();
    return String.prototype.concat.call("x", v);
});
show("cross-realm", () => {
    let g = createGlobalObject();
    let res = [];
    for (const f of [
        () => g.String.prototype.concat.call(null),
        () => g.String.prototype.padStart.call(null, 3),
        () => g.String.prototype.padEnd.call("a", Infinity),
        () => g.String.prototype.repeat.call("a", -1),
        () => g.String.prototype.startsWith.call("a", /a/),
        () => g.String.prototype.toLowerCase.call(null),
    ]) {
        try { f(); res.push("ok"); }
        catch (e) { res.push(e.name + ":" + (e instanceof g.Error) + ":" + (e instanceof Error)); }
    }
    return res;
});
show("surrogate-pad", () => [
    "x".padStart(4, "\ud83d\ude00").split("").map(c => c.charCodeAt(0).toString(16)),
    "x".padEnd(4, "\ud83d\ude00").split("").map(c => c.charCodeAt(0).toString(16)),
]);
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bounded_intrinsics_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), BOUNDED_CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, BOUNDED_CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    // 26 descriptor checks + 10 behavior checks.
    let expected_lines = 26 + 10;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} string-intrinsics lines matched native JSC");
}
