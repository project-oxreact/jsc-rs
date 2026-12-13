// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 EqualOrUnordered values (Double and
//! Float) against the pinned native jsc. The JS oracle is
//! `a !== a || b !== b || a === b` (unordered-or-equal), which covers both
//! NaN paths and makes +0.0 === -0.0 true. Bounded input tables, fixed case
//! count, bounded output lines; the native shell is only ever invoked
//! through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 24;

fn doubles() -> Vec<f64> {
    let nan = f64::NAN;
    let mut values = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        -0.5,
        2.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::MIN_POSITIVE,
        f64::MAX,
        f64::MIN,
        nan,
    ];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    while values.len() < 40 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        values.push(f64::from_bits(seed));
    }
    values
}

fn floats() -> Vec<f32> {
    let nan = f32::NAN;
    let mut values = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        0.5,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE,
        f32::MAX,
        nan,
    ];
    let mut seed: u32 = 0x2545_f491;
    while values.len() < 40 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values.push(f32::from_bits(seed));
    }
    values
}

fn oracle(script: &str) -> String {
    let binary = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to a native jsc binary");
    let execute = || {
        let output = Command::new("timeout")
            .arg("30s")
            .arg(&binary)
            .args(["-e", script])
            .output()
            .expect("launch JavaScriptCore");
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let first = execute();
    assert!(first == execute(), "native results changed between runs");
    first
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_equal_or_unordered_double_match_native_jsc() {
    let values = doubles();
    let cases: Vec<(f64, f64)> = (0..CASES)
        .map(|i| (values[i % values.len()], values[(i * 7 + 3) % values.len()]))
        .collect();
    // Encode doubles exactly via their bit patterns so NaN payloads round-trip.
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b)| format!(
                "[Number64.fromBits(0x{:016x}n), Number64.fromBits(0x{:016x}n)]",
                a.to_bits(),
                b.to_bits()
            ))
            .collect::<Vec<_>>()
            .join(",")
    );
    let actual = oracle(&format!(
        r#"
        function Number64(){{}}
        Number64.fromBits = function(bits16) {{
            const buf = new ArrayBuffer(8);
            new DataView(buf).setBigUint64(0, bits16, false);
            return new DataView(buf).getFloat64(0, false);
        }};
        const pairs = {cases_js};
        for (const [a, b] of pairs) print((a !== a || b !== b || a === b) ? 1 : 0);
        "#
    ));
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b), line) in cases.iter().zip(lines) {
        let ca = proc.add_const_double(Origin::bytecode(1600), *a);
        let cb = proc.add_const_double(Origin::bytecode(1601), *b);
        let id = proc
            .add_equal_or_unordered(Origin::bytecode(1602), ca, cb)
            .unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int32);
        match proc.fold_binary(id).expect("constant pair must fold") {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "EqualOrUnordered({a}, {b})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_equal_or_unordered_float_match_native_jsc() {
    let values = floats();
    let cases: Vec<(f32, f32)> = (0..CASES)
        .map(|i| (values[i % values.len()], values[(i * 5 + 1) % values.len()]))
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b)| format!(
                "[Number32.fromBits(0x{:08x}n), Number32.fromBits(0x{:08x}n)]",
                a.to_bits(),
                b.to_bits()
            ))
            .collect::<Vec<_>>()
            .join(",")
    );
    let actual = oracle(&format!(
        r#"
        function Number32(){{}}
        Number32.fromBits = function(bits8) {{
            const buf = new ArrayBuffer(4);
            new DataView(buf).setUint32(0, Number(bits8), false);
            return new DataView(buf).getFloat32(0, false);
        }};
        const pairs = {cases_js};
        for (const [a, b] of pairs) print((a !== a || b !== b || a === b) ? 1 : 0);
        "#
    ));
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b), line) in cases.iter().zip(lines) {
        let ca = proc.add_const_float(Origin::NONE, *a);
        let cb = proc.add_const_float(Origin::NONE, *b);
        let id = proc.add_equal_or_unordered(Origin::NONE, ca, cb).unwrap();
        match proc.fold_binary(id).expect("constant pair must fold") {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "EqualOrUnorderedF32({a}, {b})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}
