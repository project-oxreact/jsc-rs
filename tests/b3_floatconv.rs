// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 FloatToDouble/DoubleToFloat values against
//! the pinned native jsc. DoubleToFloat is verified with Math.fround (the exact
//! f32 narrowing); FloatToDouble is exact widening. Bit patterns cover signed
//! zero, NaN payloads, subnormals, precision rounding, and overflow to Inf.
//! Bounded input tables, fixed case count, bounded output lines; the native
//! shell is only ever invoked through NATIVE_JSC under `timeout`.
//! Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 20;

/// Edge double bit patterns: ±0, ±Inf, NaN payloads, subnormals, precision
/// edges, overflow boundary, plus an LCG stream.
fn values64_bits() -> Vec<u64> {
    let mut values = vec![
        0x0000_0000_0000_0000, // +0
        0x8000_0000_0000_0000, // -0
        0x7ff0_0000_0000_0000, // +Inf
        0xfff0_0000_0000_0000, // -Inf
        0x7ff8_0000_0000_0001, // +NaN payload
        0xfff8_0000_0000_0001, // -NaN payload
        0x0000_0000_0000_0001, // smallest f64 subnormal (underflows to 0)
        0x000f_ffff_ffff_ffff, // largest f64 subnormal (fits f32 subnormal)
        0x3ff0_0000_0000_0000, // 1.0
        0x3ff0_0000_0000_0001, // 1.0 + half ulp
        0x7fef_ffff_ffff_ffff, // f64::MAX (overflows f32 -> +Inf)
        0x40ef_ffff_ffff_ffff, // just over f32::MAX boundary
        0x3ff0_0000_0000_0001 + (1u64 << 51),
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

/// Edge float bit patterns for the widening direction.
fn values32_bits() -> Vec<u32> {
    let mut values = vec![
        0x0000_0000, // +0
        0x8000_0000, // -0
        0x7f80_0000, // +Inf
        0xff80_0000, // -Inf
        0x7fc0_0001, // +NaN payload
        0xffc0_0001, // -NaN payload
        0x0000_0001, // smallest f32 subnormal
        0x7f7f_ffff, // f32::MAX
        0x3f80_0000, // 1.0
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
fn b3_double_to_float_matches_native_fround_bits() {
    let values = values64_bits();
    let cases: Vec<u64> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|b| format!("\"{b:016x}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Math.fround is the exact f64->f32 narrowing. NaN prints "nan".
    let script = format!(
        r#"
        const buf = new ArrayBuffer(4), f32 = new Float32Array(buf), u32 = new Uint32Array(buf);
        const d64 = new ArrayBuffer(8), f64 = new Float64Array(d64), u64 = new BigUint64Array(d64);
        const cases = {cases_js};
        for (const hex of cases) {{
            u64[0] = BigInt("0x" + hex);
            f32[0] = Math.fround(f64[0]);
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
        let c = proc.add_const_double(Origin::bytecode(2100), f64::from_bits(*bits));
        let id = proc.add_double_to_float(Origin::bytecode(2101), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Float);
        assert_eq!(node.origin().bytecode_index(), Some(2101));
        match proc.fold_binary(id).expect("constant conversion folds") {
            Folded::F32(x) => {
                if line == "nan" {
                    assert!(x.is_nan(), "D2F({bits:016x}) must be NaN");
                } else {
                    assert_eq!(format!("{:08x}", x.to_bits()), line, "D2F({bits:016x})");
                }
            }
            other => panic!("expected F32, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_float_to_double_matches_native_widening_bits() {
    let values = values32_bits();
    let cases: Vec<u32> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|b| format!("\"{b:08x}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Widening is exact: d = f (JS number widening of f32 stored via u32).
    let script = format!(
        r#"
        const fbuf = new ArrayBuffer(4), f32 = new Float32Array(fbuf), u32 = new Uint32Array(fbuf);
        const dbuf = new ArrayBuffer(8), f64 = new Float64Array(dbuf), u64 = new BigUint64Array(dbuf);
        const cases = {cases_js};
        for (const hex of cases) {{
            u32[0] = parseInt(hex, 16);
            f64[0] = f32[0];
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
        let c = proc.add_const_float(Origin::bytecode(2110), f32::from_bits(*bits));
        let id = proc.add_float_to_double(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Double);
        match proc.fold_binary(id).expect("constant conversion folds") {
            Folded::F64(x) => {
                if line == "nan" {
                    assert!(x.is_nan(), "F2D({bits:08x}) must be NaN");
                } else {
                    assert_eq!(format!("{:016x}", x.to_bits()), line, "F2D({bits:08x})");
                }
            }
            other => panic!("expected F64, got {other:?}"),
        }
    }
}
