// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 Trunc/ZExt32/SExt32 conversion values
//! through the SSA representation against the pinned native jsc. Bounded input
//! tables, fixed case count, bounded output lines; the native shell is only
//! ever invoked through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 24;

fn values64() -> Vec<i64> {
    let mut values = vec![
        i64::MIN,
        i64::MIN + 1,
        -1,
        -2,
        0,
        1,
        2,
        0x1234_5678_9abc_def0u64 as i64,
        0xffff_ffff_0000_0000u64 as i64,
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
fn b3_trunc_values_match_native_jsc() {
    let values = values64();
    let cases: Vec<i64> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|v| format!("\"{v}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Trunc(int64) = low 32 bits reinterpreted signed: BigInt.asIntN(32, ...).
    let script = format!(
        r#"
        const values = {cases_js};
        for (const v of values) print(BigInt.asIntN(32, BigInt(v)).toString());
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let c = proc.add_const64(Origin::bytecode(500), *v);
        let id = proc.add_trunc(Origin::bytecode(501), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(node.origin().bytecode_index(), Some(501));
        match proc.fold_binary(id).expect("constant child must fold") {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "Trunc({v})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_zext_sext_values_match_native_jsc() {
    let values = values32();
    let cases: Vec<i32> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|v| format!("{v}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // ZExt32: zero-extend the 32-bit pattern. SExt32: sign-extend. Both print
    // the resulting Int64 in decimal.
    let script = format!(
        r#"
        const values = {cases_js};
        for (const v of values) {{
            const z = BigInt.asIntN(64, BigInt.asUintN(32, BigInt(v | 0)));
            const s = BigInt.asIntN(64, BigInt(v | 0));
            print(z.toString() + " " + s.toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let (want_z, want_s) = line.split_once(' ').unwrap();
        let c = proc.add_const32(Origin::bytecode(510), *v);
        let z = proc.add_zext32(Origin::bytecode(511), c).unwrap();
        let s = proc.add_sext32(Origin::bytecode(512), c).unwrap();
        assert_eq!(proc.value(z).ty(), jsc_rs::b3::Type::Int64);
        assert_eq!(proc.value(s).ty(), jsc_rs::b3::Type::Int64);
        assert_eq!(proc.value(z).origin().bytecode_index(), Some(511));
        assert_eq!(proc.value(s).origin().bytecode_index(), Some(512));
        match proc.fold_binary(z).expect("constant child must fold") {
            Folded::I64(x) => assert_eq!(x.to_string(), want_z, "ZExt32({v})"),
            other => panic!("expected I64, got {other:?}"),
        }
        match proc.fold_binary(s).expect("constant child must fold") {
            Folded::I64(x) => assert_eq!(x.to_string(), want_s, "SExt32({v})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}
