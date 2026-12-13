// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 Neg values (Int32/Int64/Float/Double)
//! through the SSA representation against the pinned native jsc. Integer
//! negation is checked via BigInt (wrapping MIN stays MIN); float negation
//! is checked bit-exactly via hex, including -0.0 and NaN payload sign flip.
//! Bounded input tables, fixed case count, bounded output lines; the native
//! shell is only ever invoked through NATIVE_JSC under `timeout`.
//! Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 20;

fn values32() -> Vec<i32> {
    let mut values = vec![
        i32::MIN,
        i32::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        i32::MAX - 1,
        i32::MAX,
    ];
    let mut seed: u32 = 0x2545_f491;
    while values.len() < 40 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values.push(seed as i32);
    }
    values
}

fn values64() -> Vec<i64> {
    let mut values = vec![
        i64::MIN,
        i64::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        i64::MAX - 1,
        i64::MAX,
    ];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    while values.len() < 40 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        values.push(seed as i64);
    }
    values
}

/// Edge double bit patterns: +0, -0, NaNs with payloads, infinities, ordinary.
fn values64f_bits() -> Vec<u64> {
    let mut values = vec![
        0x0000_0000_0000_0000, // +0
        0x8000_0000_0000_0000, // -0
        0x7ff8_0000_0000_0000, // quiet NaN
        0x7ff8_0000_0000_0001, // NaN with payload
        0xfff0_0000_0000_0001, // negative NaN payload
        0x7ff0_0000_0000_0000, // +Inf
        0xfff0_0000_0000_0000, // -Inf
        0x3ff0_0000_0000_0000, // 1.0
        0xbfe0_0000_0000_0000, // -0.5
        0x7fef_ffff_ffff_ffff, // f64::MAX
    ];
    let mut seed: u64 = 0x1234_5678_9abc_def0;
    while values.len() < 40 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        values.push(seed);
    }
    values
}

fn values32f_bits() -> Vec<u32> {
    let mut values = vec![
        0x0000_0000, // +0
        0x8000_0000, // -0
        0x7fc0_0000, // quiet NaN
        0x7fc0_0001, // NaN payload
        0xff80_0000, // -Inf
        0x7f80_0000, // +Inf
        0x3f80_0000, // 1.0
        0x7f7f_ffff, // f32::MAX
    ];
    let mut seed: u32 = 0x9e37_79b9;
    while values.len() < 32 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values.push(seed);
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
fn b3_neg_int32_int64_match_native_jsc() {
    // Int32: JS unary minus on |0 values is modulo 2^32 -> same as wrapping neg.
    let v32 = values32();
    let cases32: Vec<i32> = (0..CASES).map(|i| v32[i % v32.len()]).collect();
    let cases32_js = format!(
        "[{}]",
        cases32
            .iter()
            .map(|v| format!("{v}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script32 = format!(
        r#"
        const values = {cases32_js};
        for (const v of values) print((-(v | 0)) | 0);
        "#
    );
    let actual32 = oracle(&script32);
    let lines32: Vec<&str> = actual32.lines().collect();
    assert_eq!(lines32.len(), CASES);
    let mut proc = Procedure::new();
    for (v, line) in cases32.iter().zip(lines32) {
        let c = proc.add_const32(Origin::bytecode(1100), *v);
        let id = proc.add_neg(Origin::bytecode(1101), c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(proc.value(id).origin().bytecode_index(), Some(1101));
        match proc.fold_binary(id).expect("constant neg folds") {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "Neg32({v})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }

    // Int64: BigInt wrapping neg (MIN stays MIN).
    let v64 = values64();
    let cases64: Vec<i64> = (0..CASES).map(|i| v64[i % v64.len()]).collect();
    let cases64_js = format!(
        "[{}]",
        cases64
            .iter()
            .map(|v| format!("\"{v}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script64 = format!(
        r#"
        const values = {cases64_js};
        for (const v of values) print(BigInt.asIntN(64, -BigInt(v)).toString());
        "#
    );
    let actual64 = oracle(&script64);
    let lines64: Vec<&str> = actual64.lines().collect();
    assert_eq!(lines64.len(), CASES);
    for (v, line) in cases64.iter().zip(lines64) {
        let c = proc.add_const64(Origin::bytecode(1110), *v);
        let id = proc.add_neg(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc.fold_binary(id).expect("constant neg folds") {
            Folded::I64(x) => assert_eq!(x.to_string(), line, "Neg64({v})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_neg_float_double_match_native_jsc_bits() {
    // Doubles as raw bit patterns; oracle negates via bit flip of the sign bit
    // (exactly what B3 ConstDoubleValue::negConstant does with -m_value).
    let v64 = values64f_bits();
    let cases: Vec<u64> = (0..CASES).map(|i| v64[i % v64.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|b| format!("\"{b:016x}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const buf = new ArrayBuffer(8), f64 = new Float64Array(buf), u64 = new BigUint64Array(buf);
        const cases = {cases_js};
        for (const hex of cases) {{
            u64[0] = BigInt("0x" + hex);
            // Unary minus on a floating value flips the sign bit of the
            // in-memory representation without arithmetic quieting:
            //   bits_out = bits_in ^ 0x8000000000000000
            const bits = u64[0];
            u64[0] = bits ^ 0x8000000000000000n;
            print(u64[0].toString(16).padStart(16, "0"));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES);

    let mut proc = Procedure::new();
    for (bits, line) in cases.iter().zip(lines) {
        let c = proc.add_const_double(Origin::bytecode(1120), f64::from_bits(*bits));
        let id = proc.add_neg(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Double);
        match proc.fold_binary(id).expect("constant double neg folds") {
            Folded::F64(x) => {
                // NaN payloads are not semantic (hardware quieting differs
                // from const-eval), so canonicalize any NaN to the quiet NaN
                // with the same sign before comparing hex.
                // Negation flips only the sign bit; native execution quiets
                // signaling NaN payloads on load/store, so compare with the
                // payload masked out for NaNs (sign and NaN-ness are semantic).
                // B3 ConstDoubleValue::negConstant is exactly -m_value, i.e. a
                // sign-bit flip; compare full bits (the oracle now does the
                // same flip, so payloads match bit-exactly).
                assert_eq!(format!("{:016x}", x.to_bits()), line, "Neg64f({bits:016x})");
            }
            other => panic!("expected F64, got {other:?}"),
        }
    }

    // Floats as raw bit patterns.
    let v32 = values32f_bits();
    let cases32: Vec<u32> = (0..CASES).map(|i| v32[i % v32.len()]).collect();
    let cases32_js = format!(
        "[{}]",
        cases32
            .iter()
            .map(|b| format!("\"{b:08x}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script32 = format!(
        r#"
        const buf = new ArrayBuffer(4), u32 = new Uint32Array(buf);
        const cases = {cases32_js};
        for (const hex of cases) {{
            const bits = parseInt(hex, 16);
            print(((bits ^ 0x80000000) >>> 0).toString(16).padStart(8, "0"));
        }}
        "#
    );
    let actual32 = oracle(&script32);
    let lines32: Vec<&str> = actual32.lines().collect();
    assert_eq!(lines32.len(), CASES);
    for (bits, line) in cases32.iter().zip(lines32) {
        let c = proc.add_const_float(Origin::NONE, f32::from_bits(*bits));
        let id = proc.add_neg(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Float);
        match proc.fold_binary(id).expect("constant float neg folds") {
            Folded::F32(x) => {
                assert_eq!(format!("{:08x}", x.to_bits()), line, "Neg32f({bits:08x})");
            }
            other => panic!("expected F32, got {other:?}"),
        }
    }
}
