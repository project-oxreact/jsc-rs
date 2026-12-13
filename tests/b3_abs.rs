// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 Abs values (Float/Double) through the
//! SSA representation against the pinned native jsc. Math.abs is exactly fabs
//! (clears the sign bit: -0.0 -> +0.0, -Inf -> +Inf, NaN payload preserved).
//! Bounded input tables, fixed case count, bounded output lines; the native
//! shell is only ever invoked through NATIVE_JSC under `timeout`.
//! Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 20;

/// Edge double bit patterns: ±0, ±Inf, NaNs with payloads, subnormals,
/// ordinary values, plus an LCG stream.
fn values64f_bits() -> Vec<u64> {
    let mut values = vec![
        0x0000_0000_0000_0000, // +0
        0x8000_0000_0000_0000, // -0
        0x7ff0_0000_0000_0000, // +Inf
        0xfff0_0000_0000_0000, // -Inf
        0x7ff8_0000_0000_0000, // quiet NaN
        0xfff8_0000_0000_0001, // negative NaN with payload
        0x7ff0_0000_0000_0001, // signaling NaN payload
        0x0000_0000_0000_0001, // smallest subnormal
        0x8000_0000_0000_0001, // negative smallest subnormal
        0xbfe0_0000_0000_0000, // -0.5
        0x3fe0_0000_0000_0000, // 0.5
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
        0x7fc0_0000, // quiet NaN
        0xffc0_0001, // negative NaN payload
        0x7f80_0001, // signaling NaN payload
        0x0000_0001, // smallest subnormal
        0xbf00_0000, // -0.5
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
fn b3_abs_double_matches_native_jsc_bits() {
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
    // Math.abs is fabs: sign-bit clear. Oracle via typed-array round trip,
    // printing bits (Math.abs does not quiet NaN payloads at the JS level).
    let script = format!(
        r#"
        const buf = new ArrayBuffer(8), f64 = new Float64Array(buf), u64 = new BigUint64Array(buf);
        const cases = {cases_js};
        for (const hex of cases) {{
            u64[0] = BigInt("0x" + hex);
            f64[0] = Math.abs(f64[0]);
            print(u64[0].toString(16).padStart(16, "0"));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (bits, line) in cases.iter().zip(lines) {
        let c = proc.add_const_double(Origin::bytecode(1300), f64::from_bits(*bits));
        let id = proc.add_abs(Origin::bytecode(1301), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Double);
        assert_eq!(node.origin().bytecode_index(), Some(1301));
        match proc.fold_binary(id).expect("constant abs folds") {
            Folded::F64(x) => {
                // fabs clears the sign bit only; native load quiets sNaN
                // payloads, so compare with NaN payload+quiet bit masked out.
                let mask = |b: u64| {
                    if b & 0x7ff0_0000_0000_0000 == 0x7ff0_0000_0000_0000
                        && b & 0x000f_ffff_ffff_ffff != 0
                    {
                        b & 0xfff0_0000_0000_0000
                    } else {
                        b
                    }
                };
                assert_eq!(
                    format!("{:016x}", mask(x.to_bits())),
                    format!("{:016x}", mask(u64::from_str_radix(line, 16).unwrap())),
                    "Abs64f({bits:016x})"
                );
            }
            other => panic!("expected F64, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_abs_float_matches_native_jsc_bits() {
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
            f32[0] = Math.abs(f32[0]);
            print(u32[0].toString(16).padStart(8, "0"));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (bits, line) in cases.iter().zip(lines) {
        let c = proc.add_const_float(Origin::bytecode(1310), f32::from_bits(*bits));
        let id = proc.add_abs(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Float);
        match proc.fold_binary(id).expect("constant abs folds") {
            Folded::F32(x) => {
                let mask = |b: u32| {
                    if b & 0x7f80_0000 == 0x7f80_0000 && b & 0x007f_ffff != 0 {
                        b & 0xff80_0000
                    } else {
                        b
                    }
                };
                assert_eq!(
                    format!("{:08x}", mask(x.to_bits())),
                    format!("{:08x}", mask(u32::from_str_radix(line, 16).unwrap())),
                    "Abs32f({bits:08x})"
                );
            }
            other => panic!("expected F32, got {other:?}"),
        }
    }
}
