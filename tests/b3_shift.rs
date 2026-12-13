// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 integer shift/rotate values through the
//! SSA representation against the pinned native jsc. Counts are masked
//! exactly like the pinned folds (count & 31 for Int32, count & 63 for Int64).
//! Bounded input table, fixed case count, bounded output lines; the native
//! shell is only ever invoked through NATIVE_JSC under `timeout`.
//! Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Opcode, Origin, Procedure};
use std::process::Command;

const CASES: usize = 25;

fn values32() -> Vec<i32> {
    let mut values = vec![
        i32::MIN,
        i32::MIN + 1,
        -1,
        -2,
        0,
        1,
        2,
        0x1234_5678u32 as i32,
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

fn counts32() -> Vec<i32> {
    let mut values = vec![
        0,
        1,
        15,
        31,
        32,
        33,
        63,
        64,
        -1,
        -31,
        -32,
        -33,
        i32::MAX,
        i32::MIN,
    ];
    let mut seed: u32 = 0x1234_5678;
    while values.len() < 32 {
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
        0x1234_5678_9abc_def0u64 as i64,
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

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_int32_shift_rotate_values_match_native_jsc() {
    let ops = ["shl", "sshr", "zshr", "rotr", "rotl"];
    let values = values32();
    let counts = counts32();
    let cases: Vec<(i32, i32, &'static str)> = (0..CASES)
        .map(|i| {
            (
                values[i % values.len()],
                counts[(counts.len() - 1 - i) % counts.len()],
                ops[i % ops.len()],
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(v, c, op)| format!("[{v},{c},\"{op}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // JS bitwise ops already mask the count with 31 and wrap to Int32,
    // matching the pinned B3 folds exactly.
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [v, c, op] of cases) {{
            let out;
            if (op === "shl") out = v << c;
            else if (op === "sshr") out = v >> c;
            else if (op === "zshr") out = v >>> c;
            else if (op === "rotr") out = (v >>> 0) >>> 0, out = rotr32(v, c);
            else out = rotl32(v, c);
            print(out | 0);
        }}
        function rotr32(v, c) {{ const u = v >>> 0, s = c & 31; return ((u >>> s) | (u << (32 - s))) | 0; }}
        function rotl32(v, c) {{ const u = v >>> 0, s = c & 31; return ((u << s) | (u >>> (32 - s))) | 0; }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((v, c, op), line) in cases.iter().zip(lines) {
        let cv = proc.add_const32(Origin::bytecode(80), *v);
        let cc = proc.add_const32(Origin::bytecode(81), *c);
        let origin_index = match *op {
            "shl" => 82u32,
            "sshr" => 83,
            "zshr" => 84,
            "rotr" => 85,
            "rotl" => 86,
            other => panic!("unknown op {other}"),
        };
        let id = match *op {
            "shl" => proc
                .add_shift(Opcode::Shl, Origin::bytecode(origin_index), cv, cc)
                .unwrap(),
            "sshr" => proc
                .add_shift(Opcode::SShr, Origin::bytecode(origin_index), cv, cc)
                .unwrap(),
            "zshr" => proc
                .add_shift(Opcode::ZShr, Origin::bytecode(origin_index), cv, cc)
                .unwrap(),
            "rotr" => proc
                .add_shift(Opcode::RotR, Origin::bytecode(origin_index), cv, cc)
                .unwrap(),
            "rotl" => proc
                .add_shift(Opcode::RotL, Origin::bytecode(origin_index), cv, cc)
                .unwrap(),
            _ => unreachable!(),
        };
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(node.origin().bytecode_index(), Some(origin_index));
        match proc
            .fold_binary(id)
            .expect("constant value and count must fold")
        {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "{op}({v}, {c})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_int64_shift_rotate_values_match_native_jsc() {
    let ops = ["shl", "sshr", "zshr", "rotr", "rotl"];
    let values = values64();
    let counts = counts32();
    let cases: Vec<(i64, i32, &'static str)> = (0..CASES)
        .map(|i| {
            (
                values[i % values.len()],
                counts[(counts.len() - 1 - i) % counts.len()],
                ops[i % ops.len()],
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(v, c, op)| format!("[\"{v}\",{c},\"{op}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // BigInt model with the pinned 63-mask on the count.
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [v, c, op] of cases) {{
            const V = BigInt.asIntN(64, BigInt(v));
            const s = BigInt.asIntN(64, BigInt(c)) & 63n;
            const U = BigInt.asUintN(64, V);
            let out;
            if (op === "shl") out = V << s;
            else if (op === "sshr") out = V >> s;
            else if (op === "zshr") out = U >> s;
            else if (op === "rotr") out = (U >> s) | (U << (64n - s));
            else out = (U << s) | (U >> (64n - s));
            print(BigInt.asIntN(64, out).toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((v, c, op), line) in cases.iter().zip(lines) {
        let cv = proc.add_const64(Origin::bytecode(90), *v);
        let cc = proc.add_const32(Origin::bytecode(91), *c);
        let id = match *op {
            "shl" => proc.add_shift(Opcode::Shl, Origin::NONE, cv, cc).unwrap(),
            "sshr" => proc.add_shift(Opcode::SShr, Origin::NONE, cv, cc).unwrap(),
            "zshr" => proc.add_shift(Opcode::ZShr, Origin::NONE, cv, cc).unwrap(),
            "rotr" => proc.add_shift(Opcode::RotR, Origin::NONE, cv, cc).unwrap(),
            "rotl" => proc.add_shift(Opcode::RotL, Origin::NONE, cv, cc).unwrap(),
            other => panic!("unknown op {other}"),
        };
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc
            .fold_binary(id)
            .expect("constant value and count must fold")
        {
            Folded::I64(x) => assert_eq!(x.to_string(), line, "{op}({v}, {c})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}
