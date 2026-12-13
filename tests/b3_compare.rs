// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 integer equality and signed/unsigned
//! comparison values through the SSA representation against the pinned
//! native jsc. Bounded operand tables, fixed case count, bounded output
//! lines; the native shell is only ever invoked through NATIVE_JSC under
//! `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Opcode, Origin, Procedure};
use std::process::Command;

const CASES: usize = 30;

fn operands32() -> Vec<i32> {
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

/// (opcode, JS expression for the same comparison on Int32 operands).
const OPS: [(&str, Opcode, &str); 10] = [
    ("eq", Opcode::Equal, "A === B ? 1 : 0"),
    ("ne", Opcode::NotEqual, "A !== B ? 1 : 0"),
    ("lt", Opcode::LessThan, "A < B ? 1 : 0"),
    ("gt", Opcode::GreaterThan, "A > B ? 1 : 0"),
    ("le", Opcode::LessEqual, "A <= B ? 1 : 0"),
    ("ge", Opcode::GreaterEqual, "A >= B ? 1 : 0"),
    ("ab", Opcode::Above, "(A >>> 0) > (B >>> 0) ? 1 : 0"),
    ("be", Opcode::Below, "(A >>> 0) < (B >>> 0) ? 1 : 0"),
    ("ae", Opcode::AboveEqual, "(A >>> 0) >= (B >>> 0) ? 1 : 0"),
    ("beq", Opcode::BelowEqual, "(A >>> 0) <= (B >>> 0) ? 1 : 0"),
];

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_int32_compare_values_match_native_jsc() {
    let operands = operands32();
    let cases: Vec<(i32, i32, usize)> = (0..CASES)
        .map(|i| {
            (
                operands[i % operands.len()],
                operands[(operands.len() - 1 - i) % operands.len()],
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
    let ops_js = format!(
        "[{}]",
        OPS.iter()
            .map(|(_, _, expr)| format!("\"{expr}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const cases = {cases_js};
        const ops = {ops_js};
        for (const [a, b, oi] of cases) {{
            const A = a | 0, B = b | 0;
            print(eval(ops[oi]));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, oi), line) in cases.iter().zip(lines) {
        let (name, op, _) = &OPS[*oi];
        let ca = proc.add_const32(Origin::bytecode(120), *a);
        let cb = proc.add_const32(Origin::bytecode(121), *b);
        let id = proc
            .add_compare(*op, Origin::bytecode(122), ca, cb)
            .unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert!(node.returns_bool());
        assert_eq!(node.origin().bytecode_index(), Some(122));
        match proc.fold_binary(id).expect("constant pair must fold") {
            Folded::I32(v) => assert_eq!(v.to_string(), line, "{name}({a}, {b})"),
            other => panic!("expected I32 bool, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_int64_compare_values_match_native_jsc() {
    let operands: Vec<i64> = vec![
        i64::MIN,
        i64::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        i64::MAX - 1,
        i64::MAX,
        0x1234_5678_9abc_def0u64 as i64,
    ];
    let cases: Vec<(i64, i64, usize)> = (0..CASES)
        .map(|i| {
            (
                operands[i % operands.len()],
                operands[(operands.len() - 1 - (i % operands.len())) % operands.len()],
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
    // BigInt oracle: signed ops compare BigInt.asIntN(64, .), unsigned compare
    // the unsigned bit patterns.
    let script = format!(
        r#"
        const cases = {cases_js};
        const signed = new Set([0,1,2,3,4,5]);
        for (const [a, b, oi] of cases) {{
            const A = BigInt.asIntN(64, BigInt(a)), B = BigInt.asIntN(64, BigInt(b));
            const UA = BigInt.asUintN(64, A), UB = BigInt.asUintN(64, B);
            let r;
            if (oi === 0) r = A === B;
            else if (oi === 1) r = A !== B;
            else if (oi === 2) r = A < B;
            else if (oi === 3) r = A > B;
            else if (oi === 4) r = A <= B;
            else if (oi === 5) r = A >= B;
            else if (oi === 6) r = UA > UB;
            else if (oi === 7) r = UA < UB;
            else if (oi === 8) r = UA >= UB;
            else r = UA <= UB;
            print(r ? 1 : 0);
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, oi), line) in cases.iter().zip(lines) {
        let (name, op, _) = &OPS[*oi];
        let ca = proc.add_const64(Origin::bytecode(130), *a);
        let cb = proc.add_const64(Origin::bytecode(131), *b);
        let id = proc.add_compare(*op, Origin::NONE, ca, cb).unwrap();
        // Comparison result type is Int32 (bool) even for Int64 operands.
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int32);
        match proc.fold_binary(id).expect("constant pair must fold") {
            Folded::I32(v) => assert_eq!(v.to_string(), line, "{name}({a}, {b})"),
            other => panic!("expected I32 bool, got {other:?}"),
        }
    }
}
