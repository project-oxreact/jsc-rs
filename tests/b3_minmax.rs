// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 FMin/FMax values (Float/Double) through
//! the SSA representation against the pinned native jsc. Math.min/Math.max
//! match the pinned MathCommon fMin/fMax: NaN propagates, mixed-sign zero
//! yields -0 for min and +0 for max. Bounded input tables, fixed case
//! count, bounded output lines; the native shell is only ever invoked
//! through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 20;

/// Edge double bit patterns: ±0, ±Inf, NaNs, ordinary values, plus an LCG stream.
fn values64f_bits() -> Vec<u64> {
    let mut values = vec![
        0x0000_0000_0000_0000, // +0
        0x8000_0000_0000_0000, // -0
        0x7ff0_0000_0000_0000, // +Inf
        0xfff0_0000_0000_0000, // -Inf
        0x7ff8_0000_0000_0001, // +NaN payload
        0xfff8_0000_0000_0001, // -NaN payload
        0x3ff0_0000_0000_0000, // 1.0
        0xbff0_0000_0000_0000, // -1.0
        0x4000_0000_0000_0000, // 2.0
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
        0x7fc0_0001, // +NaN payload
        0xffc0_0001, // -NaN payload
        0x3f80_0000, // 1.0
        0xbf80_0000, // -1.0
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
fn b3_fmin_fmax_double_matches_native_jsc_bits() {
    let values = values64f_bits();
    let cases: Vec<(u64, u64)> = (0..CASES)
        .map(|i| {
            (
                values[i % values.len()],
                values[(values.len() - 1 - (i % values.len())) % values.len()],
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b)| format!("[\"{a:016x}\",\"{b:016x}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Math.min/Math.max == fMin/fMax. NaN results print "nan" (payload may be
    // quieted); others print result bits.
    let script = format!(
        r#"
        const buf = new ArrayBuffer(8), f64 = new Float64Array(buf), u64 = new BigUint64Array(buf);
        const cases = {cases_js};
        for (const [ah, bh] of cases) {{
            u64[0] = BigInt("0x" + ah); const a = f64[0];
            u64[0] = BigInt("0x" + bh); const b = f64[0];
            for (const fn of [Math.min, Math.max]) {{
                const r = fn(a, b);
                f64[0] = r;
                const bits = u64[0];
                if ((bits >> 52n & 0x7ffn) === 0x7ffn && (bits & 0xfffffffffffffn) !== 0n) print("nan");
                else print(bits.toString(16).padStart(16, "0"));
            }}
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES * 2, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a_bits, b_bits), chunk) in cases.iter().zip(lines.chunks(2)) {
        let (min_line, max_line) = (chunk[0], chunk[1]);
        let a = proc.add_const_double(Origin::bytecode(1900), f64::from_bits(*a_bits));
        let b = proc.add_const_double(Origin::bytecode(1901), f64::from_bits(*b_bits));
        let imin = proc.add_fmin(Origin::bytecode(1902), a, b).unwrap();
        let imax = proc.add_fmax(Origin::NONE, a, b).unwrap();
        assert_eq!(proc.value(imin).ty(), jsc_rs::b3::Type::Double);
        assert_eq!(proc.value(imin).origin().bytecode_index(), Some(1902));
        for (id, line, name) in [(imin, min_line, "FMin"), (imax, max_line, "FMax")] {
            match proc.fold_binary(id).expect("constant pair folds") {
                Folded::F64(x) => {
                    if line == "nan" {
                        assert!(
                            x.is_nan(),
                            "{name}({a_bits:016x}, {b_bits:016x}) must be NaN"
                        );
                    } else {
                        assert_eq!(
                            format!("{:016x}", x.to_bits()),
                            line,
                            "{name}({a_bits:016x}, {b_bits:016x})"
                        );
                    }
                }
                other => panic!("expected F64, got {other:?}"),
            }
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_fmin_fmax_float_matches_native_jsc_bits() {
    let values = values32f_bits();
    let cases: Vec<(u32, u32)> = (0..CASES)
        .map(|i| {
            (
                values[i % values.len()],
                values[(values.len() - 1 - (i % values.len())) % values.len()],
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b)| format!("[\"{a:08x}\",\"{b:08x}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const buf = new ArrayBuffer(4), f32 = new Float32Array(buf), u32 = new Uint32Array(buf);
        const cases = {cases_js};
        for (const [ah, bh] of cases) {{
            u32[0] = parseInt(ah, 16); const a = f32[0];
            u32[0] = parseInt(bh, 16); const b = f32[0];
            for (const fn of [Math.min, Math.max]) {{
                const r = Math.fround(fn(a, b));
                f32[0] = r;
                const bits = u32[0];
                if ((bits >>> 23 & 0xff) === 0xff && (bits & 0x7fffff) !== 0) print("nan");
                else print(bits.toString(16).padStart(8, "0"));
            }}
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES * 2, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a_bits, b_bits), chunk) in cases.iter().zip(lines.chunks(2)) {
        let (min_line, max_line) = (chunk[0], chunk[1]);
        let a = proc.add_const_float(Origin::bytecode(1910), f32::from_bits(*a_bits));
        let b = proc.add_const_float(Origin::NONE, f32::from_bits(*b_bits));
        let imin = proc.add_fmin(Origin::NONE, a, b).unwrap();
        let imax = proc.add_fmax(Origin::NONE, a, b).unwrap();
        assert_eq!(proc.value(imin).ty(), jsc_rs::b3::Type::Float);
        for (id, line, name) in [(imin, min_line, "FMin"), (imax, max_line, "FMax")] {
            match proc.fold_binary(id).expect("constant pair folds") {
                Folded::F32(x) => {
                    if line == "nan" {
                        assert!(x.is_nan(), "{name}({a_bits:08x}, {b_bits:08x}) must be NaN");
                    } else {
                        assert_eq!(
                            format!("{:08x}", x.to_bits()),
                            line,
                            "{name}({a_bits:08x}, {b_bits:08x})"
                        );
                    }
                }
                other => panic!("expected F32, got {other:?}"),
            }
        }
    }
}
