// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 BitAnd/BitOr/BitXor values through the
//! SSA representation against the pinned native jsc (JS & | ^ are exactly
//! the Int32 bitwise ops, and BigInt covers Int64). Bounded input tables,
//! fixed case count, bounded output lines; the native shell is only ever
//! invoked through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Opcode, Origin, Procedure};
use std::process::Command;

const CASES: usize = 24;

fn values32() -> Vec<i32> {
    let mut values = vec![
        i32::MIN,
        i32::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        0x5555_5555u32 as i32,
        0xaaaa_aaaau32 as i32,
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
        -1,
        -2,
        0,
        1,
        2,
        0x5555_5555_5555_5555u64 as i64,
        0xaaaa_aaaa_aaaa_aaaau64 as i64,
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

const OPS: [(&str, Opcode, &str); 3] = [
    ("and", Opcode::BitAnd, "A & B"),
    ("or", Opcode::BitOr, "A | B"),
    ("xor", Opcode::BitXor, "A ^ B"),
];

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_int32_bitwise_values_match_native_jsc() {
    let values = values32();
    let cases: Vec<(i32, i32, usize)> = (0..CASES)
        .map(|i| {
            (
                values[i % values.len()],
                values[(values.len() - 1 - (i % values.len())) % values.len()],
                i % OPS.len(),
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
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [a, b, oi] of cases) {{
            const A = a | 0, B = b | 0;
            let out;
            if (oi === 0) out = A & B;
            else if (oi === 1) out = A | B;
            else out = A ^ B;
            print(out | 0);
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, oi), line) in cases.iter().zip(lines) {
        let (name, op, _) = &OPS[*oi];
        let ca = proc.add_const32(Origin::bytecode(700), *a);
        let cb = proc.add_const32(Origin::bytecode(701), *b);
        let id = proc
            .add_bitwise(*op, Origin::bytecode(702), ca, cb)
            .unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(node.origin().bytecode_index(), Some(702));
        match proc.fold_binary(id).expect("constant pair must fold") {
            Folded::I32(v) => assert_eq!(v.to_string(), line, "{name}({a}, {b})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_int64_bitwise_values_match_native_jsc() {
    let values = values64();
    let cases: Vec<(i64, i64, usize)> = (0..CASES)
        .map(|i| {
            (
                values[i % values.len()],
                values[(values.len() - 1 - (i % values.len())) % values.len()],
                i % OPS.len(),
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
            const A = BigInt(a), B = BigInt(b);
            let out;
            if (oi === 0) out = A & B;
            else if (oi === 1) out = A | B;
            else out = A ^ B;
            print(out.toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, oi), line) in cases.iter().zip(lines) {
        let (name, op, _) = &OPS[*oi];
        let ca = proc.add_const64(Origin::bytecode(710), *a);
        let cb = proc.add_const64(Origin::bytecode(711), *b);
        let id = proc.add_bitwise(*op, Origin::NONE, ca, cb).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc.fold_binary(id).expect("constant pair must fold") {
            Folded::I64(v) => assert_eq!(v.to_string(), line, "{name}({a}, {b})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}
