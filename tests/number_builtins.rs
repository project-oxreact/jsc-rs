// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::values::ValueBits as Word;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(100_000).unwrap()
}

fn text(source: &str) -> Vec<u16> {
    value(source).as_utf16().unwrap().to_vec()
}

#[test]
fn number_constants_have_reference_values() {
    for (name, expected) in [
        ("EPSILON", f64::EPSILON),
        ("MAX_SAFE_INTEGER", 9_007_199_254_740_991.0),
        ("MIN_SAFE_INTEGER", -9_007_199_254_740_991.0),
        ("MAX_VALUE", f64::MAX),
        ("MIN_VALUE", f64::from_bits(1)),
        ("POSITIVE_INFINITY", f64::INFINITY),
        ("NEGATIVE_INFINITY", f64::NEG_INFINITY),
    ] {
        assert_eq!(
            value(&format!("Number.{name}")).to_number().to_bits(),
            expected.to_bits(),
            "{name}"
        );
        assert_eq!(
            value(&format!("Number['{name}']")).to_number().to_bits(),
            expected.to_bits(),
            "{name} computed"
        );
    }
    assert!(value("Number.NaN").to_number().is_nan());
    assert!(value("Number['NaN']").to_number().is_nan());
    assert_eq!(value("1 / Number.MIN_VALUE").to_number(), f64::INFINITY);
    assert_eq!(
        value("Number.MAX_SAFE_INTEGER + 1").to_number(),
        9_007_199_254_740_992.0
    );
}

#[test]
fn number_static_methods_behave_like_javascript() {
    assert_eq!(
        script(
            r#"
            Number.parseInt('0x10') === 16 &&
                Number.parseInt('11', 2) === 3 &&
                Number.parseInt('  -0xFFpx', 16) === -255 &&
                Number.parseInt() !== Number.parseInt() &&
                Number.parseFloat('1.5x') === 1.5 &&
                Number.parseFloat(' +.5e+3x') === 500 &&
                Number.parseFloat('1e-') === 1 &&
                1 / Number.parseFloat('-0') === -Infinity &&
                Number.isNaN(NaN) && !Number.isNaN('NaN') &&
                Number.isFinite(Infinity) === false &&
                Number.isFinite(-0) && !Number.isFinite('1') &&
                Number.isInteger(-0) && Number.isInteger(1.0) &&
                !Number.isInteger(1.5) && !Number.isInteger('1') &&
                Number.isSafeInteger(9007199254740991) &&
                !Number.isSafeInteger(9007199254740992)
            "#
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn number_is_shadowable() {
    assert_eq!(
        text("var Number = {EPSILON: 1, MAX_VALUE: 7}; '' + Number.EPSILON + Number.MAX_VALUE"),
        "17".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        text("(function (Number) { return Number.NaN })({NaN: 'local'})"),
        "local".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(
        text("let Number = 5; typeof Number.MAX_VALUE"),
        "undefined".encode_utf16().collect::<Vec<_>>()
    );
}

fn native_jsc(source: &str) -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let output = Command::new("timeout")
        .arg("20s")
        .env("LD_LIBRARY_PATH", lib)
        .arg(&native)
        .arg("-e")
        .arg(source)
        .output()
        .expect("run native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn number_constants_match_native_jsc() {
    let native = native_jsc(
        r#"
        const f = new Float64Array(1), b = new BigUint64Array(f.buffer);
        function bits(x) {
            if (Number.isNaN(x)) return 'nan';
            f[0] = x;
            return b[0].toString(16);
        }
        for (const name of ['EPSILON', 'MAX_SAFE_INTEGER', 'MIN_SAFE_INTEGER',
            'MAX_VALUE', 'MIN_VALUE', 'POSITIVE_INFINITY', 'NEGATIVE_INFINITY', 'NaN'])
            print(name + ' ' + bits(Number[name]));
    "#,
    );
    let mut lines = native.lines();
    for name in [
        "EPSILON",
        "MAX_SAFE_INTEGER",
        "MIN_SAFE_INTEGER",
        "MAX_VALUE",
        "MIN_VALUE",
        "POSITIVE_INFINITY",
        "NEGATIVE_INFINITY",
        "NaN",
    ] {
        let line = lines.next().unwrap();
        let (label, expected) = line.split_once(' ').unwrap();
        assert_eq!(label, name);
        let actual = value(&format!("Number.{name}")).to_number();
        if expected == "nan" {
            assert!(actual.is_nan(), "{name}");
        } else {
            assert_eq!(
                actual.to_bits(),
                u64::from_str_radix(expected, 16).unwrap(),
                "{name}"
            );
        }
    }
    assert!(lines.next().is_none());
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn number_statics_match_native_jsc() {
    let expressions = [
        "Number.parseInt('0x10')",
        "Number.parseInt('11', 2)",
        "Number.parseInt('  -0xFFpx', 16)",
        "Number.parseInt('')",
        "Number.parseFloat('1.5x')",
        "Number.parseFloat(' +.5e+3x')",
        "Number.parseFloat('1e-')",
        "Number.parseFloat('-0')",
        "Number.isNaN(NaN)",
        "Number.isNaN('NaN')",
        "Number.isFinite(Infinity)",
        "Number.isFinite(-0)",
        "Number.isFinite('1')",
        "Number.isInteger(-0)",
        "Number.isInteger(1.0)",
        "Number.isInteger(1.5)",
        "Number.isInteger('1')",
        "Number.isSafeInteger(9007199254740991)",
        "Number.isSafeInteger(9007199254740992)",
        "Number.EPSILON",
        "Number.MAX_SAFE_INTEGER",
        "Number.MIN_SAFE_INTEGER",
        "Number.MAX_VALUE",
        "Number.MIN_VALUE",
        "Number.POSITIVE_INFINITY",
        "Number.NEGATIVE_INFINITY",
        "Number.NaN",
    ];
    let mut source = String::new();
    for (index, expression) in expressions.iter().enumerate() {
        source.push_str(&format!("print('{index}=' + String({expression}));\n"));
    }
    let native = native_jsc(&source);
    let mut lines = native.lines();
    for (index, expression) in expressions.iter().enumerate() {
        let line = lines.next().unwrap();
        let (label, expected) = line.split_once('=').unwrap();
        assert_eq!(label, index.to_string());
        assert_eq!(
            String::from_utf16(&text(&format!("String({expression})"))).unwrap(),
            expected,
            "{expression}"
        );
    }
    assert!(lines.next().is_none());
}
