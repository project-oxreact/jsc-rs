// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 BitwiseCast values (Int32<->Float,
//! Int64<->Double) against the pinned native jsc. The cast is a pure bit
//! reinterpretation, verified bit-exactly via typed-array views (NaN payloads
//! and signed zeros included). Bounded input tables, fixed case count,
//! bounded output lines; the native shell is only ever invoked through
//! NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 20;

/// Edge payload bit patterns: ±0, ±Inf, NaN payloads, -1.0, MIN/MAX, plus LCG.
fn payloads64() -> Vec<u64> {
    let mut values = vec![
        0x0000_0000_0000_0000, // +0
        0x8000_0000_0000_0000, // -0
        0x7ff0_0000_0000_0000, // +Inf
        0xfff0_0000_0000_0000, // -Inf
        0x7ff8_0000_0000_0001, // +NaN payload
        0xfff8_0000_0000_0001, // -NaN payload
        0xbff0_0000_0000_0000, // -1.0
        0x3ff0_0000_0000_0000, // 1.0
        0x8000_0000_0000_0000,
        0xffff_ffff_ffff_ffff, // all ones
        i64::MIN as u64,
        i64::MAX as u64,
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

fn payloads32() -> Vec<u32> {
    let mut values = vec![
        0x0000_0000, // +0
        0x8000_0000, // -0
        0x7f80_0000, // +Inf
        0xff80_0000, // -Inf
        0x7fc0_0001, // +NaN payload
        0xffc0_0001, // -NaN payload
        0xbf80_0000, // -1.0f
        0x3f80_0000, // 1.0f
        i32::MIN as u32,
        i32::MAX as u32,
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
fn b3_bitwise_cast_64_matches_native_views() {
    let values = payloads64();
    let cases: Vec<u64> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|b| format!("\"{b:016x}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Both directions are a pure bit reinterpretation, so the oracle just prints
    // the payload bits (identity through the typed-array views).
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const hex of cases) print(BigInt("0x" + hex).toString(16).padStart(16, "0"));
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES);

    let mut proc = Procedure::new();
    for (bits, line) in cases.iter().zip(lines) {
        // Int64 -> Double: fold gives f64::from_bits(payload).
        let c = proc.add_const64(Origin::bytecode(2500), *bits as i64);
        let id = proc.add_bitwise_cast(Origin::bytecode(2501), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Double);
        assert_eq!(node.origin().bytecode_index(), Some(2501));
        match proc.fold_binary(id).expect("cast folds") {
            Folded::F64(x) => assert_eq!(
                format!("{:016x}", x.to_bits()),
                line,
                "I64->F64({bits:016x})"
            ),
            other => panic!("expected F64, got {other:?}"),
        }
        // Double -> Int64: exact reverse.
        let c = proc.add_const_double(Origin::NONE, f64::from_bits(*bits));
        let id = proc.add_bitwise_cast(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc.fold_binary(id).expect("cast folds") {
            Folded::I64(x) => {
                assert_eq!(format!("{:016x}", x as u64), line, "F64->I64({bits:016x})")
            }
            other => panic!("expected I64, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_bitwise_cast_32_matches_native_views() {
    let values = payloads32();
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
        const cases = {cases_js};
        for (const hex of cases) print(parseInt(hex, 16).toString(16).padStart(8, "0"));
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES);

    let mut proc = Procedure::new();
    for (bits, line) in cases.iter().zip(lines) {
        let c = proc.add_const32(Origin::NONE, *bits as i32);
        let id = proc.add_bitwise_cast(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Float);
        match proc.fold_binary(id).expect("cast folds") {
            Folded::F32(x) => {
                assert_eq!(format!("{:08x}", x.to_bits()), line, "I32->F32({bits:08x})")
            }
            other => panic!("expected F32, got {other:?}"),
        }
        let c = proc.add_const_float(Origin::NONE, f32::from_bits(*bits));
        let id = proc.add_bitwise_cast(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int32);
        match proc.fold_binary(id).expect("cast folds") {
            Folded::I32(x) => assert_eq!(format!("{:08x}", x as u32), line, "F32->I32({bits:08x})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}
