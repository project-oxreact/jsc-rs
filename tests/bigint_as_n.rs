// SPDX-License-Identifier: BSD-3-Clause

//! `BigInt.asIntN`/`asUintN`: observable ToIndex and ToBigInt hooks, their
//! order, thrown errors, bounded widths and non-number/non-BigInt inputs.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
const N = 1100000;
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
show("basic", () => [BigInt.asIntN(8, 255n).toString(), BigInt.asUintN(8, 255n).toString()]);
show("zeroWidth", () => [BigInt.asIntN(0, 255n).toString(), BigInt.asUintN(0, -1n).toString()]);
show("stringValue", () => BigInt.asIntN(8, "255").toString());
show("booleanValue", () => BigInt.asUintN(8, true).toString());
show("numberValue", () => BigInt.asIntN(8, 1));
show("symbolValue", () => BigInt.asIntN(8, Symbol("v")));
show("objectValue", () => BigInt.asIntN(8, {}));
show("nullProtoValue", () => BigInt.asIntN(8, Object.create(null)));
show("nonCallableValueOf", () => BigInt.asIntN(8, { valueOf: null }));
show("nonCallableToString", () => BigInt.asIntN(8, { toString: null }));
show("valueOfBigInt", () => {
    let log = [];
    let value = { valueOf() { log.push("valueOf"); return 255n; } };
    return [BigInt.asUintN(8, value).toString(), log.join(",")];
});
show("valueOfString", () => BigInt.asIntN(8, { valueOf() { return "255"; } }).toString());
show("toStringHook", () => {
    let log = [];
    let value = { toString() { log.push("toString"); return "255"; } };
    return [BigInt.asIntN(8, value).toString(), log.join(",")];
});
show("toPrimitiveHook", () => {
    let log = [];
    let value = { [Symbol.toPrimitive](hint) { log.push(hint); return 255n; } };
    return [BigInt.asIntN(8, value).toString(), log.join(",")];
});
show("toPrimitiveNumber", () => BigInt.asIntN(8, { [Symbol.toPrimitive]() { return 1; } }));
show("valueOfThenToString", () => {
    let log = [];
    let value = { valueOf() { log.push("valueOf"); return {}; }, toString() { log.push("toString"); return "255"; } };
    return [BigInt.asIntN(8, value).toString(), log.join(",")];
});
show("valueThrows", () => BigInt.asIntN(8, { valueOf() { throw new RangeError("value"); } }));
show("valueGetter", () => {
    let log = [];
    let value = { get valueOf() { log.push("get"); return function () { log.push("call"); return 255n; }; } };
    return [BigInt.asIntN(8, value).toString(), log.join(",")];
});
show("bitsObject", () => {
    let log = [];
    let bits = { valueOf() { log.push("bits"); return 8; } };
    return [BigInt.asIntN(bits, 255n).toString(), log.join(",")];
});
show("bitsToString", () => BigInt.asUintN({ toString() { return "8"; } }, 255n).toString());
show("bitsToPrimitive", () => {
    let log = [];
    let bits = { [Symbol.toPrimitive](hint) { log.push(hint); return 8; } };
    return [BigInt.asIntN(bits, 255n).toString(), log.join(",")];
});
show("bitsBigInt", () => BigInt.asIntN(8n, 255n));
show("bitsSymbol", () => BigInt.asIntN(Symbol("b"), 255n));
show("bitsNaN", () => BigInt.asIntN(NaN, 255n).toString());
show("bitsNull", () => BigInt.asIntN(null, 255n).toString());
show("bitsUndefined", () => BigInt.asUintN(undefined, 255n).toString());
show("bitsNegative", () => BigInt.asIntN(-1, 255n));
show("bitsInfinity", () => BigInt.asIntN(Infinity, 255n));
show("bitsTooLarge", () => BigInt.asUintN(2 ** 53, 255n));
show("bitsFraction", () => BigInt.asIntN(8.9, 255n).toString());
show("hugeWidth", () => BigInt.asIntN("1".repeat(N), 255n));
show("hugeNegativeWidth", () => BigInt.asIntN("-" + "1".repeat(N), 255n));
show("paddedHugeWidth", () => BigInt.asIntN("   +" + "1".repeat(N), 255n));
show("paddedNegativeWidth", () => BigInt.asIntN("   -" + "1".repeat(N), 255n));
show("trailingSpaceHugeWidth", () => BigInt.asIntN("1".repeat(N) + "   ", 255n));
show("zeroWidthString", () => BigInt.asIntN("0".repeat(N), 255n).toString());
show("negativeZeroWidthString", () => BigInt.asIntN("-" + "0".repeat(N), 255n).toString());
show("whitespaceWidthString", () => BigInt.asUintN(" ".repeat(N), 255n).toString());
show("leadingZerosValue", () => BigInt.asIntN("0".repeat(N) + "255", 255n).toString());
show("leadingZerosOverflow", () => BigInt.asIntN("0".repeat(N) + "9".repeat(20), 255n));
show("order", () => {
    let log = [];
    let bits = { valueOf() { log.push("bits"); return 8; } };
    let value = { valueOf() { log.push("value"); return 255n; } };
    BigInt.asIntN(bits, value);
    return log.join(",");
});
show("bitsThrowsSkipsValue", () => {
    let log = [];
    let bits = { valueOf() { log.push("bits"); throw new RangeError("bits"); } };
    let value = { valueOf() { log.push("value"); return 255n; } };
    try { BigInt.asIntN(bits, value); } catch (e) {}
    return log.join(",");
});
show("valueThrowsAfterBits", () => {
    let log = [];
    let bits = { valueOf() { log.push("bits"); return 8; } };
    let value = { valueOf() { log.push("value"); throw new RangeError("value"); } };
    try { BigInt.asIntN(bits, value); } catch (e) {}
    return log.join(",");
});
show("boxedBigIntValue", () => BigInt.asIntN(8, Object(255n)).toString());
show("boxedNumberValue", () => BigInt.asIntN(8, Object(1)));
show("boxedStringValue", () => BigInt.asIntN(8, Object("255")).toString());
show("boxedBooleanValue", () => BigInt.asUintN(8, Object(true)).toString());
show("arrayValue", () => BigInt.asIntN(8, []).toString());
show("arrayValueParse", () => BigInt.asIntN(8, [255]).toString());
show("boxedWidth", () => BigInt.asIntN(Object(8), 255n).toString());
show("arrayWidth", () => BigInt.asIntN([8], 255n).toString());
"#;

const EXPECTED: &[&str] = &[
    r#"basic:["-1","255"]"#,
    r#"zeroWidth:["0","0"]"#,
    r#"stringValue:"-1""#,
    r#"booleanValue:"1""#,
    r#"numberValue:TypeError:"Invalid argument type in ToBigInt operation""#,
    r#"symbolValue:TypeError:"Invalid argument type in ToBigInt operation""#,
    r#"objectValue:SyntaxError:"Failed to parse String to BigInt""#,
    r#"nullProtoValue:TypeError:"No default value""#,
    r#"nonCallableValueOf:SyntaxError:"Failed to parse String to BigInt""#,
    r#"nonCallableToString:TypeError:"No default value""#,
    r#"valueOfBigInt:["255","valueOf"]"#,
    r#"valueOfString:"-1""#,
    r#"toStringHook:["-1","toString"]"#,
    r#"toPrimitiveHook:["-1","number"]"#,
    r#"toPrimitiveNumber:TypeError:"Invalid argument type in ToBigInt operation""#,
    r#"valueOfThenToString:["-1","valueOf,toString"]"#,
    r#"valueThrows:RangeError:"value""#,
    r#"valueGetter:["-1","get,call"]"#,
    r#"bitsObject:["-1","bits"]"#,
    r#"bitsToString:"255""#,
    r#"bitsToPrimitive:["-1","number"]"#,
    r#"bitsBigInt:TypeError:"Conversion from 'BigInt' to 'number' is not allowed.""#,
    r#"bitsSymbol:TypeError:"Cannot convert a symbol to a number""#,
    r#"bitsNaN:"0""#,
    r#"bitsNull:"0""#,
    r#"bitsUndefined:"0""#,
    r#"bitsNegative:RangeError:"number of bits cannot be negative""#,
    r#"bitsInfinity:RangeError:"number of bits larger than (2 ** 53) - 1""#,
    r#"bitsTooLarge:RangeError:"number of bits larger than (2 ** 53) - 1""#,
    r#"bitsFraction:"-1""#,
    r#"hugeWidth:RangeError:"number of bits larger than (2 ** 53) - 1""#,
    r#"hugeNegativeWidth:RangeError:"number of bits cannot be negative""#,
    r#"paddedHugeWidth:RangeError:"number of bits larger than (2 ** 53) - 1""#,
    r#"paddedNegativeWidth:RangeError:"number of bits cannot be negative""#,
    r#"trailingSpaceHugeWidth:RangeError:"number of bits larger than (2 ** 53) - 1""#,
    r#"zeroWidthString:"0""#,
    r#"negativeZeroWidthString:"0""#,
    r#"whitespaceWidthString:"0""#,
    r#"leadingZerosValue:"255""#,
    r#"leadingZerosOverflow:RangeError:"number of bits larger than (2 ** 53) - 1""#,
    r#"order:"bits,value""#,
    r#"bitsThrowsSkipsValue:"bits""#,
    r#"valueThrowsAfterBits:"bits,value""#,
    r#"boxedBigIntValue:"-1""#,
    r#"boxedNumberValue:TypeError:"Invalid argument type in ToBigInt operation""#,
    r#"boxedStringValue:"-1""#,
    r#"boxedBooleanValue:"1""#,
    r#"arrayValue:"0""#,
    r#"arrayValueParse:"-1""#,
    r#"boxedWidth:"-1""#,
    r#"arrayWidth:"-1""#,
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
        .expect("run BigInt asN shell")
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
fn bigint_as_n_matches_the_expected_transcript() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust BigInt asN", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn huge_unproven_widths_preserve_the_string_limit() {
    let expressions = [
        "BigInt.asIntN('x'.repeat(1100000), 255n)",
        "BigInt.asIntN('1'.repeat(1100000) + 'x', 255n)",
        "BigInt.asIntN('1.5'.repeat(366666), 255n)",
        "BigInt.asIntN('1e' + '0'.repeat(1100000), 255n)",
        "BigInt.asIntN('1'.repeat(1100000) + '.0', 255n)",
        "BigInt.asIntN('  -  '.repeat(1100000), 255n)",
    ];
    for expression in expressions {
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, expression);
        assert!(!output.status.success(), "{expression}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("StringLimit") && !stderr.contains("RangeError"),
            "{expression}: {stderr}"
        );
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_as_n_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native BigInt asN", &expected);
    assert_success("rust BigInt asN", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn bigint_as_n_corpus_matches_native() {
    let script = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const widths = [0, 1, 8, 32, 64];
const values = [
    function () { return 0n; },
    function () { return 255n; },
    function () { return -1n; },
    function () { return "16"; },
    function () { return true; },
    function () { return { valueOf() { return 7n; } }; },
    function () { return { valueOf() { return "9"; } }; },
    function () { return Symbol("v"); },
];
for (let w = 0; w < widths.length; w++) {
    for (let v = 0; v < values.length; v++) {
        show(w + ":" + v, function () {
            let value = values[v]();
            return [
                BigInt.asIntN(widths[w], value).toString(),
                BigInt.asUintN(widths[w], value).toString()
            ];
        });
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
    assert_success("native BigInt asN corpus", &expected);
    assert_success("rust BigInt asN corpus", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
