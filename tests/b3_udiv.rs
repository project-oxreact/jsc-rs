// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 UDiv/UMod values (Int32/Int64, unsigned
//! bit-pattern division/remainder, chillUdiv/chillUMod zero-divisor -> 0)
//! against the pinned native jsc via BigInt.asUintN. Bounded input tables,
//! fixed case count, bounded output lines; the native shell is only ever
//! invoked through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Opcode, Origin, Procedure};
use std::process::Command;

const CASES: usize = 24;

fn operands32() -> Vec<i32> {
    let mut values = vec![
        i32::MIN,
        i32::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        3,
        7,
        i32::MAX - 1,
        i32::MAX,
    ];
    let mut seed: u32 = 0x2545_f491;
    while values.len() < 48 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values.push(seed as i32);
    }
    values
}

fn operands64() -> Vec<i64> {
    let mut values = vec![
        i64::MIN,
        i64::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        3,
        10,
        i64::MAX - 1,
        i64::MAX,
    ];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    while values.len() < 48 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        values.push(seed as i64);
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
fn b3_udiv_umod_int32_match_native_jsc() {
    let operands = operands32();
    let cases: Vec<(i32, i32, usize)> = (0..CASES)
        .map(|i| {
            (
                operands[i % operands.len()],
                operands[(operands.len() - 1 - (i % operands.len())) % operands.len()],
                i % 2,
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b, oi)| format!("[{a},{b},{oi}]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Unsigned bit-pattern division/remainder; zero divisor -> 0 (chilled).
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [a, b, oi] of cases) {{
            const A = BigInt.asUintN(32, BigInt(a | 0));
            const B = BigInt.asUintN(32, BigInt(b | 0));
            const q = B === 0n ? 0n : A / B;
            const r = B === 0n ? 0n : A % B;
            print(BigInt.asIntN(32, oi === 0 ? q : r).toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, oi), line) in cases.iter().zip(lines) {
        let op = if *oi == 0 { Opcode::UDiv } else { Opcode::UMod };
        let ca = proc.add_const32(Origin::bytecode(3100), *a);
        let cb = proc.add_const32(Origin::bytecode(3101), *b);
        let id = proc
            .add_binary(op, false, Origin::bytecode(3102), ca, cb)
            .unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert!(!node.kind().is_chill());
        assert_eq!(node.origin().bytecode_index(), Some(3102));
        match proc.fold_binary(id).expect("constant pair folds") {
            Folded::I32(v) => assert_eq!(v.to_string(), line, "{op:?}({a}, {b})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_udiv_umod_int64_match_native_jsc() {
    let operands = operands64();
    let cases: Vec<(i64, i64, usize)> = (0..CASES)
        .map(|i| {
            (
                operands[i % operands.len()],
                operands[(operands.len() - 1 - (i % operands.len())) % operands.len()],
                i % 2,
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b, oi)| format!("[\"{a}\",\"{b}\",{oi}]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [a, b, oi] of cases) {{
            const A = BigInt.asUintN(64, BigInt(a));
            const B = BigInt.asUintN(64, BigInt(b));
            const q = B === 0n ? 0n : A / B;
            const r = B === 0n ? 0n : A % B;
            print(BigInt.asIntN(64, oi === 0 ? q : r).toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, oi), line) in cases.iter().zip(lines) {
        let op = if *oi == 0 { Opcode::UDiv } else { Opcode::UMod };
        let ca = proc.add_const64(Origin::NONE, *a);
        let cb = proc.add_const64(Origin::NONE, *b);
        let id = proc.add_binary(op, false, Origin::NONE, ca, cb).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc.fold_binary(id).expect("constant pair folds") {
            Folded::I64(v) => assert_eq!(v.to_string(), line, "{op:?}({a}, {b})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}
