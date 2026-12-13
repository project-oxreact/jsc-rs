// SPDX-License-Identifier: BSD-3-Clause
//! Rope and substring performance, bounded flattening, equality (`===`, `==`,
//! `<`, `Object.is`, `Array.prototype.includes`), Latin-1/UTF-16 classification,
//! and canonical UTF-16 hashing across Latin-1, BMP UTF-16, supplementary pairs,
//! and ill-formed lone surrogates, plus GC, refusal boundaries, shell vs script
//! outputs, and a small bounded live differential matrix against native JSC.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_rope_storage_and_equality -- --ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::{Error, HOST_STRING_LIMIT};
use jsc_rs::rope::Rope;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compile(&units).unwrap_or_else(|e| panic!("compile failed for `{source}`: {e:?}"))
}

fn value(source: &str) -> RuntimeValue {
    script(source)
        .execute_value(10_000_000)
        .unwrap_or_else(|e| panic!("execution failed for `{source}`: {e:?}"))
}

fn text(s: &str) -> RuntimeValue {
    RuntimeValue::String(s.encode_utf16().collect::<Vec<_>>().into())
}

#[test]
fn flat_rope_and_sliced_rope_equality_ordering_and_hashing() {
    // 1. Cross-representation equality, Object.is, relational order, Map, Set, and object keys
    // across Latin-1, BMP UTF-16, supplementary pairs, and ill-formed lone surrogates.
    assert_eq!(
        value(
            r#"function makeRope(seed, reps) {
                   var s = seed;
                   for (var i = 0; i < reps; i++) s = s + s;
                   return s;
               }
               // Cross flat threshold (> 65536 units) via doubling then slice to a small substring.
               var latinRope = makeRope("a\u00ff\0b", 15);
               var latinCopy = "a\u00ff\0b".repeat(1 << 15);
               var utf16Rope = makeRope("\u0100\uD83D\uDE00", 15);
               var loneRope = makeRope("\uD800x\uDC00\uDFFF", 15);
               var slicedLone = loneRope.slice(4, 12);
               var flatLone = "\uD800x\uDC00\uDFFF\uD800x\uDC00\uDFFF";

               var m = new Map();
               m.set(latinRope, "lat");
               m.set(utf16Rope, "u16");
               m.set(loneRope, "lone");
               m.set(slicedLone, "slone");

               var set = new Set([latinRope, utf16Rope, loneRope, slicedLone]);

               var obj = {};
               obj[slicedLone] = 42;
               obj[latinRope.slice(0, 8)] = 99;

               [
                   latinRope === latinCopy,
                   Object.is(latinRope, latinCopy),
                   Object.is(utf16Rope, utf16Rope),
                   Object.is(loneRope, loneRope.slice(0, loneRope.length)),
                   slicedLone === flatLone,
                   Object.is(slicedLone, flatLone),
                   latinRope < utf16Rope,
                   utf16Rope < loneRope,
                   "\uD800" < "\uDC00",
                   "\uDC00" < "\uE000",
                   m.get(latinCopy),
                   m.get(flatLone),
                   set.has(latinCopy),
                   set.has(flatLone),
                   set.size,
                   obj[flatLone],
                   obj["a\u00ff\0ba\u00ff\0b"],
                   [latinRope, utf16Rope, loneRope].includes(latinCopy),
                   [flatLone].includes(slicedLone)
               ].join("|")"#
        ),
        text(
            "true|true|true|true|true|true|true|true|true|true|lat|slone|true|true|4|42|99|true|true"
        )
    );

    // 2. RuntimeValue::is_latin1 and RuntimeValue::string_hash match across flat and rope storage.
    let samples: &[(&str, bool)] = &[
        ("", true),
        ("hello world \u{0000}\u{00ff}", true),
        ("non-latin1 \u{0100}", false),
        ("emoji \u{1f600}", false),
    ];
    for &(sample, expected_latin1) in samples {
        let units: Vec<u16> = sample.encode_utf16().collect();
        let flat = RuntimeValue::String(units.clone().into());
        let rope = RuntimeValue::Rope(Rope::from_units(&units).unwrap());
        assert_eq!(flat.is_latin1(HOST_STRING_LIMIT), Some(Ok(expected_latin1)));
        assert_eq!(rope.is_latin1(HOST_STRING_LIMIT), Some(Ok(expected_latin1)));
        assert_eq!(
            flat.string_hash(HOST_STRING_LIMIT),
            rope.string_hash(HOST_STRING_LIMIT)
        );
    }

    // Ill-formed lone surrogate flat vs rope vs sliced rope hash & Latin-1 classification.
    let ill_units = vec![0x0061, 0xD800, 0x0000, 0xDC00, 0xDFFF];
    let ill_flat = RuntimeValue::String(ill_units.clone().into());
    let ill_rope = RuntimeValue::Rope(Rope::from_units(&ill_units).unwrap());
    let ill_padded = Rope::from_text("ZZ")
        .unwrap()
        .try_concat(&Rope::from_units(&ill_units).unwrap())
        .unwrap()
        .try_concat(&Rope::from_text("YY").unwrap())
        .unwrap();
    let ill_sliced = RuntimeValue::Rope(ill_padded.slice(2, 2 + ill_units.len()).unwrap());
    assert_eq!(ill_flat.is_latin1(100), Some(Ok(false)));
    assert_eq!(ill_rope.is_latin1(100), Some(Ok(false)));
    assert_eq!(ill_sliced.is_latin1(100), Some(Ok(false)));
    let h = ill_flat.string_hash(100).unwrap().unwrap();
    assert_eq!(ill_rope.string_hash(100), Some(Ok(h)));
    assert_eq!(ill_sliced.string_hash(100), Some(Ok(h)));
    assert_eq!(ill_flat, ill_rope);
    assert_eq!(ill_rope, ill_sliced);
}

#[test]
fn shared_giant_ropes_compare_fast_and_unshared_giant_ropes_refuse_boundedly() {
    // 1. Shared 2^26-unit (67M > 16M HOST_STRING_LIMIT) ropes skip shared subtrees in O(log n).
    assert_eq!(
        value(
            r#"var big = "a";
               for (var i = 0; i < 26; i++) big = big + big;
               var bx = big + "x";
               var by = big + "y";
               var bx2 = big + "x";
               var pb = "p" + big;
               var pb2 = "p" + big;
               [
                   big.length,
                   bx === bx2,
                   bx === by,
                   bx !== by,
                   bx < by,
                   by > bx,
                   pb === pb2,
                   Object.is(big, big),
                   Object.is(bx, bx2),
                   Object.is(bx, by),
                   [bx].includes(bx2),
                   (big + "xy").startsWith(bx),
                   ("ab" + big).endsWith("b" + big),
                   big.slice(1000, 1005) === "aaaaa",
                   big.charCodeAt(big.length - 1)
               ].join("|")"#
        ),
        text("67108864|true|false|true|true|true|true|true|true|false|true|true|true|true|97")
    );

    // 2. Two UNSHARED ropes longer than HOST_STRING_LIMIT (16M) with equal prefixes refuse
    // cleanly with Error::StringLimit across ===, <, Object.is, includes, startsWith, endsWith,
    // Map.set, and property lookup.
    let unshared_setup = r#"
        var a = "a", b = "b";
        // Build two distinct 64-unit leaves containing the same 'a' characters.
        var l1 = "", l2 = "";
        for (var k = 0; k < 64; k++) { l1 = l1 + "a"; l2 = l2 + String.fromCharCode(97); }
        // Keep l1 and l2 as distinct leaves, then double each 19 times -> 33,554,432 (> 16M).
        for (var i = 0; i < 19; i++) { l1 = l1 + l1; l2 = l2 + l2; }
    "#;
    for expr in [
        "l1 === l2",
        "l1 !== l2",
        "l1 < l2",
        "l1 <= l2",
        "l1 > l2",
        "l1 >= l2",
        "Object.is(l1, l2)",
        "l1.startsWith(l2)",
        "l1.endsWith(l2)",
        "new Map([[l1, 1]])",
        "var o = {}; o[l1] = 1",
    ] {
        assert_eq!(
            script(&format!("{unshared_setup}{expr}")).execute_value(200_000),
            Err(Error::StringLimit),
            "expected StringLimit for `{expr}`"
        );
    }

    // Different lengths short-circuit === / Object.is in O(1) even for unshared giant ropes!
    assert_eq!(
        value(&format!(
            "{unshared_setup}[l1 === (l2 + 'x'), Object.is(l1, l2 + 'x'), l1 !== (l2 + 'x')].join('|')"
        )),
        text("false|false|true")
    );

    // 3. Catchable RangeError: Out of memory on MAX_STRING_LENGTH overflow stays distinct from StringLimit.
    assert_eq!(
        value(
            r#"var s = "a";
               for (var i = 0; i < 30; i++) s = s + s;
               var err = "none";
               try { s + s; } catch (e) { err = e.name + ":" + e.message; }
               var repErr = "none";
               try { s.repeat(2); } catch (e) { repErr = e.name + ":" + e.message; }
               [s.length, err, repErr].join("|")"#
        ),
        text("1073741824|RangeError:Out of memory|RangeError:Out of memory")
    );

    // 4. RuntimeValue::is_latin1 and string_hash on giant ropes: shared Latin-1 succeeds,
    // hashing past limit refuses cleanly with StringLimit.
    let huge = value(r#"var s = "a"; for (var i = 0; i < 25; i++) s = s + s; s"#);
    assert!(huge.is_rope());
    assert_eq!(huge.is_latin1(HOST_STRING_LIMIT), Some(Ok(true)));
    assert_eq!(
        huge.string_hash(HOST_STRING_LIMIT),
        Some(Err(Error::StringLimit))
    );
}

#[test]
fn rope_gc_budget_and_shell_vs_script_outputs() {
    // 1. Forced GC across rope slices, Map/Set keys, and property lookups.
    assert_eq!(
        value(
            r#"var m = new Map();
               var base = "ab\u0100\uD800".repeat(20000);
               for (var i = 0; i < 40; i++) {
                   var sl = base.slice(i * 4, i * 4 + 12);
                   m.set(sl, i);
                   if (i % 10 === 0) gc();
               }
               gc();
               var check = "ab\u0100\uD800".repeat(3);
               [m.size, m.get(check), base.slice(0, 12) === check].join("|")"#
        ),
        text("1|39|true")
    );

    // 2. Execution budget check during repeated slicing/concatenation loop.
    assert!(matches!(
        script(
            r#"var s = "a".repeat(300); for (var i = 0; i < 2000; i++) s = s.slice(1) + "a"; s"#
        )
        .execute_value(100),
        Err(Error::BudgetExceeded(_))
    ));

    // 3. Shell output replaces lone surrogates at UTF-8 boundary, while VM keeps exact UTF-16.
    let shell_script = r#"
        var a = "L\u00ff\u0100\uD83D";
        var b = "\uDE00\uD800R";
        var combined = a + b;
        print(combined.length, combined.charCodeAt(3), combined.charCodeAt(4), combined.charCodeAt(5));
        print(combined);
    "#;
    let out = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, shell_script);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "shell failed: {:?} {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "7 55357 56832 55296\nLÿĀ😀\u{FFFD}R\n"
    );
}

// ---------------------------------------------------------------------------------------
// Small bounded live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

const TIMEOUT: &str = "40s";

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT);
    if native_lib.is_none()
        && let Some(wrapper) = std::env::var_os("RUST_SHELL")
    {
        command.arg(wrapper);
    }
    command.arg(shell);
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

// Small bounded inputs (2^17 = 131072 crosses Rust's flat->rope threshold while
// staying tiny and fast for native JSC).
const CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function dbl(seed, n) {
    let s = seed;
    for (let i = 0; i < n; i++) s = s + s;
    return s;
}
show("latin1-rope-eq", () => {
    let r = dbl("a\u00ff\0b", 15);
    let c = "a\u00ff\0b".repeat(1 << 15);
    return [r.length, r === c, Object.is(r, c), r < c, r <= c, r > c, r >= c];
});
show("utf16-rope-eq", () => {
    let r = dbl("\u0100\uD83D\uDE00", 15);
    let r2 = r + "x";
    let r3 = r + "y";
    return [r.length, r2 < r3, r3 > r2, Object.is(r2, r + "x"), r2.startsWith(r), ("z" + r).endsWith(r)];
});
show("lone-surrogate-order", () => {
    let hi = "\uD800", lo = "\uDC00", bmp = "\uE000", rep = "\uFFFD";
    let r = dbl("\uD800x\uDC00", 15);
    let sl = r.slice(3, 9);
    let fl = "\uD800x\uDC00\uD800x\uDC00";
    return [
        hi < lo, lo < bmp, hi !== rep, lo !== rep,
        sl === fl, Object.is(sl, fl),
        sl.charCodeAt(0), sl.charCodeAt(2),
        sl.isWellFormed(), (hi + lo).isWellFormed()
    ];
});
show("map-set-keys", () => {
    let rLat = dbl("ab\u00fe", 15).slice(0, 12);
    let fLat = "ab\u00fe".repeat(4);
    let rSur = dbl("\uD800\u0000\uDC00", 15).slice(3, 9);
    let fSur = "\uD800\u0000\uDC00\uD800\u0000\uDC00";
    let m = new Map([[rLat, 1], [rSur, 2]]);
    let s = new Set([rLat, rSur, fLat, fSur]);
    let o = {};
    o[rLat] = "L"; o[rSur] = "S";
    return [m.get(fLat), m.get(fSur), m.size, s.size, s.has(fLat), s.has(fSur), o[fLat], o[fSur]];
});
show("slice-chain", () => {
    let r = dbl("01234567", 14);
    let s1 = r.slice(1000, 90000);
    let s2 = s1.slice(500, 1000);
    let s3 = s2.slice(0, 16);
    return [s1.length, s2.length, s3, s3 === "4567012345670123", Object.is(s3, "4567012345670123")];
});
show("includes-samevaluezero", () => {
    let r = dbl("xy", 16);
    let c = "xy".repeat(1 << 16);
    let arr = [r, "z"];
    return [arr.includes(c), arr.indexOf(c), arr.lastIndexOf(c), Object.is(r, c)];
});
show("surrogate-join-boundary", () => {
    let a = dbl("a", 16) + "\uD83D";
    let b = "\uDE00" + dbl("b", 16);
    let joined = a + b;
    let mid = joined.slice(65535, 65539);
    return [joined.length, mid.length, mid.codePointAt(1), mid.isWellFormed(), mid.charCodeAt(1), mid.charCodeAt(2)];
});
show("shell-utf8-output", () => {
    let s = "L\u00ff\u0100\uD83D" + "\uDE00\uD800R";
    return [s.length, s.charCodeAt(3), s.charCodeAt(4), s.charCodeAt(5)];
});
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn string_rope_storage_and_equality_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    let expected_lines = 8;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} string-rope-storage-and-equality lines matched native JSC");
}
