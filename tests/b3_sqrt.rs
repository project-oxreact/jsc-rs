// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 Sqrt values (Float/Double) through the
//! SSA representation against the pinned native jsc. Math.sqrt is IEEE sqrt:
//! sqrt(-x) is NaN for x > 0, sqrt(-0) is -0, sqrt(+Inf) is +Inf. Bounded
//! input tables, fixed case count, bounded output lines; the native shell is
//! only ever invoked through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 20;

/// Edge double bit patterns: ±0, ±Inf, negatives, NaN, perfect squares,
/// subnormals, plus an LCG stream.
fn values64f_bits() -> Vec<u64> {
    let mut values = vec![
        0x0000_0000_0000_0000, // +0
        0x8000_0000_0000_0000, // -0
        0x7ff0_0000_0000_0000, // +Inf
        0xfff0_0000_0000_0000, // -Inf
        0x8000_0000_0000_0001, // negative subnormal
        0xbff0_0000_0000_0000, // -1
        0x7ff8_0000_0000_0001, // NaN payload
        0x4000_0000_0000_0000, // 2
        0x4010_0000_0000_0000, // 4 (sqrt = 2)
        0x4024_0000_0000_0000, // 10
        0x0000_0000_0000_0001, // smallest subnormal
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
        0x7f80_0000, // +Inf
        0xff80_0000, // -Inf
        0xbf80_0000, // -1
        0x7fc0_0001, // NaN payload
        0x4000_0000, // 2
        0x4080_0000, // 4 (sqrt = 2)
        0x4120_0000, // 10
        0x0000_0001, // smallest subnormal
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
fn b3_sqrt_double_matches_native_jsc_bits() {
    let values = values64f_bits();
    let cases: Vec<u64> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|b| format!("\"{b:016x}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Math.sqrt = IEEE sqrt; print result bits (NaN payload canonicalized by
    // the hardware on both sides, so compare NaN-ness + sign only for NaN).
    let script = format!(
        r#"
        const buf = new ArrayBuffer(8), f64 = new Float64Array(buf), u64 = new BigUint64Array(buf);
        const cases = {cases_js};
        for (const hex of cases) {{
            u64[0] = BigInt("0x" + hex);
            f64[0] = Math.sqrt(f64[0]);
            const b = u64[0];
            if ((b >> 52n & 0x7ffn) === 0x7ffn && (b & 0xfffffffffffffn) !== 0n) print("nan");
            else print(b.toString(16).padStart(16, "0"));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (bits, line) in cases.iter().zip(lines) {
        let c = proc.add_const_double(Origin::bytecode(1500), f64::from_bits(*bits));
        let id = proc.add_sqrt(Origin::bytecode(1501), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Double);
        assert_eq!(node.origin().bytecode_index(), Some(1501));
        match proc.fold_binary(id).expect("constant sqrt folds") {
            Folded::F64(x) => {
                if line == "nan" {
                    assert!(x.is_nan(), "Sqrt64f({bits:016x}) must be NaN");
                } else {
                    assert_eq!(
                        format!("{:016x}", x.to_bits()),
                        line,
                        "Sqrt64f({bits:016x})"
                    );
                }
            }
            other => panic!("expected F64, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_sqrt_float_matches_native_jsc_bits() {
    let values = values32f_bits();
    let cases: Vec<u32> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|b| format!("\"{b:08x}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const buf = new ArrayBuffer(4), f32 = new Float32Array(buf), u32 = new Uint32Array(buf);
        const cases = {cases_js};
        for (const hex of cases) {{
            u32[0] = parseInt(hex, 16);
            f32[0] = Math.sqrt(f32[0]);
            const b = u32[0];
            if ((b >>> 23 & 0xff) === 0xff && (b & 0x7fffff) !== 0) print("nan");
            else print(b.toString(16).padStart(8, "0"));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (bits, line) in cases.iter().zip(lines) {
        let c = proc.add_const_float(Origin::bytecode(1510), f32::from_bits(*bits));
        let id = proc.add_sqrt(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Float);
        match proc.fold_binary(id).expect("constant sqrt folds") {
            Folded::F32(x) => {
                if line == "nan" {
                    assert!(x.is_nan(), "Sqrt32f({bits:08x}) must be NaN");
                } else {
                    assert_eq!(format!("{:08x}", x.to_bits()), line, "Sqrt32f({bits:08x})");
                }
            }
            other => panic!("expected F32, got {other:?}"),
        }
    }
}
