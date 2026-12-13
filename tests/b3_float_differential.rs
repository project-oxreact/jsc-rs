// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of the B3 ConstDouble/ConstFloat folds against
//! the pinned native jsc. Operands are passed as hex bit patterns, output is
//! bounded to a fixed line count per run, and the native shell is always
//! invoked through the NATIVE_JSC wrapper under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{ConstDouble, ConstFloat};
use std::process::Command;

/// Bounded edge table as raw bit patterns (NaNs, signed zeros, infinities,
/// subnormals, ordinary values) plus a deterministic LCG stream.
fn f64_bits() -> Vec<u64> {
    let mut values = vec![
        0x7ff8_0000_0000_0000, // quiet NaN
        0x7ff0_0000_0000_0001, // signaling NaN payload
        0xfff8_0000_0000_0000, // negative quiet NaN
        0x0000_0000_0000_0000, // +0
        0x8000_0000_0000_0000, // -0
        0x7ff0_0000_0000_0000, // +Inf
        0xfff0_0000_0000_0000, // -Inf
        0x0000_0000_0000_0001, // smallest subnormal
        0x3ff0_0000_0000_0000, // 1.0
        0xbff0_0000_0000_0000, // -1.0
        0x400a_0000_0000_0000, // 3.25
        0x7fef_ffff_ffff_ffff, // f64::MAX
    ];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    while values.len() < 40 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        values.push(seed);
    }
    values
}

fn f32_bits() -> Vec<u32> {
    let mut values = vec![
        0x7fc0_0000, // quiet NaN
        0x7f80_0001, // signaling NaN payload
        0xffc0_0000, // negative quiet NaN
        0x0000_0000, // +0
        0x8000_0000, // -0
        0x7f80_0000, // +Inf
        0xff80_0000, // -Inf
        0x0000_0001, // smallest subnormal
        0x3f80_0000, // 1.0
        0xbf80_0000, // -1.0
        0x404a_0000, // 3.25
        0x7f7f_ffff, // f32::MAX
    ];
    let mut seed: u32 = 0x9e37_79b9;
    while values.len() < 40 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values.push(seed);
    }
    values
}

const PAIRS: usize = 20;

/// NaN payloads are not semantically meaningful (the hardware may quiet a
/// signaling NaN with a different payload), so canonicalize any NaN to
/// the quiet NaN before comparing hex output.
fn norm64(hex: &str) -> String {
    let bits = u64::from_str_radix(hex, 16).unwrap();
    if bits & 0x7ff0_0000_0000_0000 == 0x7ff0_0000_0000_0000 && bits & 0x000f_ffff_ffff_ffff != 0 {
        format!("{:016x}", 0x7ff8_0000_0000_0000u64)
    } else {
        hex.to_string()
    }
}

fn norm32(hex: &str) -> String {
    let bits =
        u32::from_str_radix(hex, 8).unwrap_or_else(|_| u32::from_str_radix(hex, 16).unwrap());
    if bits & 0x7f80_0000 == 0x7f80_0000 && bits & 0x007f_ffff != 0 {
        format!("{:08x}", 0x7fc0_0000u32)
    } else {
        hex.to_string()
    }
}

/// Compare two space-separated hex/0-1 lines with NaN canonicalization.
fn assert_line_eq(actual: &str, expected: &str, ctx: &str) {
    let norm = |line: &str, width: usize| -> Vec<String> {
        line.split(' ')
            .map(|tok| {
                if tok.len() == width {
                    if width == 16 {
                        norm64(tok)
                    } else {
                        norm32(tok)
                    }
                } else {
                    tok.to_string()
                }
            })
            .collect()
    };
    let width = expected.split(' ').next().map_or(16, |t| t.len());
    assert_eq!(norm(actual, width), norm(expected, width), "{ctx}");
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
fn b3_const_double_folds_match_native_jsc() {
    let bits = f64_bits();
    let pairs: Vec<(u64, u64)> = (0..PAIRS)
        .map(|i| (bits[i], bits[bits.len() - 1 - i]))
        .collect();
    let pairs_js = format!(
        "[{}]",
        pairs
            .iter()
            .map(|(a, b)| format!("[\"{a:016x}\",\"{b:016x}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const ops = {pairs_js};
        const buf = new ArrayBuffer(8), f64 = new Float64Array(buf), u64 = new BigUint64Array(buf);
        function d(hex) {{ u64[0] = BigInt("0x" + hex); return f64[0]; }}
        function hex(x) {{ f64[0] = x; return u64[0].toString(16).padStart(16, "0"); }}
        for (const [a, b] of ops) {{
            const A = d(a), B = d(b);
            print([hex(A+B), hex(A-B), hex(A*B), hex(A/B), hex(A%B), hex(Math.min(A,B)),
                   hex(Math.max(A,B)), hex(Math.abs(A)), hex(Math.ceil(A)), hex(Math.floor(A)),
                   hex(Math.trunc(A)), hex(Math.sqrt(A)),
                   A === B ? 1 : 0, A < B ? 1 : 0, A > B ? 1 : 0, A <= B ? 1 : 0, A >= B ? 1 : 0,
                   (A !== A || B !== B || A === B) ? 1 : 0].join(" "));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), PAIRS, "bounded output line count");
    for ((a_bits, b_bits), line) in pairs.iter().zip(lines) {
        let (a, b) = (f64::from_bits(*a_bits), f64::from_bits(*b_bits));
        let x = ConstDouble::new(a);
        let y = Some(ConstDouble::new(b));
        let expected = format!(
            "{:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {:016x} {} {} {} {} {} {}",
            x.add(y).unwrap().value().to_bits(),
            x.sub(y).unwrap().value().to_bits(),
            x.mul(y).unwrap().value().to_bits(),
            x.div(y).unwrap().value().to_bits(),
            x.rem(y).unwrap().value().to_bits(),
            x.f_min(y).unwrap().value().to_bits(),
            x.f_max(y).unwrap().value().to_bits(),
            x.abs().value().to_bits(),
            x.ceil().value().to_bits(),
            x.floor().value().to_bits(),
            x.trunc().value().to_bits(),
            x.sqrt().value().to_bits(),
            x.equal(y).unwrap() as u8,
            x.less_than(y).unwrap() as u8,
            x.greater_than(y).unwrap() as u8,
            x.less_equal(y).unwrap() as u8,
            x.greater_equal(y).unwrap() as u8,
            x.equal_or_unordered(y).unwrap() as u8,
        );
        assert_line_eq(
            line,
            &expected,
            &format!("ConstDouble folds for ({a_bits:016x}, {b_bits:016x})"),
        );
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_const_float_folds_match_native_jsc() {
    let bits = f32_bits();
    let pairs: Vec<(u32, u32)> = (0..PAIRS)
        .map(|i| (bits[i], bits[bits.len() - 1 - i]))
        .collect();
    let pairs_js = format!(
        "[{}]",
        pairs
            .iter()
            .map(|(a, b)| format!("[\"{a:08x}\",\"{b:08x}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const ops = {pairs_js};
        const buf = new ArrayBuffer(4), f32 = new Float32Array(buf), u32 = new Uint32Array(buf);
        function f(hex) {{ u32[0] = parseInt(hex, 16); return f32[0]; }}
        function hex(x) {{ f32[0] = x; return u32[0].toString(16).padStart(8, "0"); }}
        for (const [a, b] of ops) {{
            const A = f(a), B = f(b);
            // Widen through Math.fround to keep the oracle on f32 values.
            print([hex(Math.fround(A+B)), hex(Math.fround(A-B)), hex(Math.fround(A*B)),
                   hex(Math.fround(A/B)), hex(Math.fround(Math.min(A,B))), hex(Math.fround(Math.max(A,B))),
                   hex(Math.fround(Math.abs(A))), hex(Math.fround(Math.ceil(A))),
                   hex(Math.fround(Math.floor(A))), hex(Math.fround(Math.trunc(A))),
                   hex(Math.fround(Math.sqrt(A))),
                   A === B ? 1 : 0, A < B ? 1 : 0, A > B ? 1 : 0,
                   (A !== A || B !== B || A === B) ? 1 : 0].join(" "));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), PAIRS, "bounded output line count");
    for ((a_bits, b_bits), line) in pairs.iter().zip(lines) {
        let (a, b) = (f32::from_bits(*a_bits), f32::from_bits(*b_bits));
        let x = ConstFloat::new(a);
        let y = Some(ConstFloat::new(b));
        let expected = format!(
            "{:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {} {} {} {}",
            x.add(y).unwrap().value().to_bits(),
            x.sub(y).unwrap().value().to_bits(),
            x.mul(y).unwrap().value().to_bits(),
            x.div(y).unwrap().value().to_bits(),
            x.f_min(y).unwrap().value().to_bits(),
            x.f_max(y).unwrap().value().to_bits(),
            x.abs().value().to_bits(),
            x.ceil().value().to_bits(),
            x.floor().value().to_bits(),
            x.trunc().value().to_bits(),
            x.sqrt().value().to_bits(),
            x.equal(y).unwrap() as u8,
            x.less_than(y).unwrap() as u8,
            x.greater_than(y).unwrap() as u8,
            x.equal_or_unordered(y).unwrap() as u8,
        );
        assert_line_eq(
            line,
            &expected,
            &format!("ConstFloat folds for ({a_bits:08x}, {b_bits:08x})"),
        );
    }
}
