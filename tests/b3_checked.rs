// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 CheckAdd/CheckSub/CheckMul folding
//! against the pinned native jsc. The oracle models the checked Int32
//! operation exactly in BigInt and reports either the value or "OVERFLOW"
//! (the exit the check would take). Bounded input table, fixed case count,
//! bounded output lines; the native shell is only ever invoked through
//! NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{CheckedFold, Folded, Opcode, Origin, Procedure};
use std::process::Command;

const CASES: usize = 24;

/// Bounded operand table: extrema and near-extrema plus an LCG stream.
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
        0x40000000,
        -0x40000000,
        46341, // ~sqrt(MAX)
    ];
    let mut seed: u32 = 0x2545_f491;
    while values.len() < 48 {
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
fn b3_checked_int32_folds_match_native_jsc() {
    let ops = ["add", "sub", "mul"];
    let operands = operands32();
    let cases: Vec<(i32, i32, &'static str)> = (0..CASES)
        .map(|i| {
            (
                operands[i % operands.len()],
                operands[(operands.len() - 1 - i) % operands.len()],
                ops[i % ops.len()],
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b, op)| format!("[{a},{b},\"{op}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // Exact BigInt model of a checked Int32 op: overflow iff the exact result
    // is outside [MIN, MAX]; otherwise the wrapped-as-checked value.
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [a, b, op] of cases) {{
            const A = BigInt(a), B = BigInt(b);
            const exact = op === "add" ? A + B : op === "sub" ? A - B : A * B;
            if (exact < -2147483648n || exact > 2147483647n) print("OVERFLOW");
            else print(BigInt.asIntN(32, exact).toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, op), line) in cases.iter().zip(lines) {
        let ca = proc.add_const32(Origin::bytecode(50), *a);
        let cb = proc.add_const32(Origin::bytecode(51), *b);
        let origin_index = match *op {
            "add" => 52u32,
            "sub" => 53,
            "mul" => 54,
            other => panic!("unknown op {other}"),
        };
        let id = match *op {
            "add" => proc
                .add_check_add(Origin::bytecode(origin_index), ca, cb)
                .unwrap(),
            "sub" => proc
                .add_check_sub(Origin::bytecode(origin_index), ca, cb)
                .unwrap(),
            "mul" => proc
                .add_check_mul(Origin::bytecode(origin_index), ca, cb)
                .unwrap(),
            _ => unreachable!(),
        };
        // The check value keeps its origin and marks the sideways exit.
        let v = proc.value(id);
        assert!(v.exits_sideways());
        assert_eq!(v.ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(v.origin().bytecode_index(), Some(origin_index));
        // The fold through the representation must match the oracle line.
        match proc.fold_checked(id).expect("constant pair must fold") {
            CheckedFold::Value(Folded::I32(v32)) => {
                assert_eq!(v32.to_string(), line, "Check{op}({a}, {b})")
            }
            CheckedFold::Overflow => assert_eq!(line, "OVERFLOW", "Check{op}({a}, {b})"),
            other => panic!("expected I32 result or overflow, got {other:?}"),
        }
        // fold_binary deliberately does not fold checked ops.
        assert_eq!(proc.fold_binary(id), None);
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_checked_int64_extrema_match_native_jsc() {
    let cases: Vec<(i64, i64, &'static str)> = vec![
        (i64::MIN, 1, "sub"),
        (i64::MAX, 1, "add"),
        (i64::MIN, -1, "mul"),
        (i64::MIN, -1, "add"),
        (i64::MAX, i64::MAX, "mul"),
        (i64::MIN, i64::MIN, "add"),
        (i64::MAX, 2, "mul"),
        (i64::MIN + 1, -1, "add"),
        (i64::MAX - 1, 1, "add"),
        (i64::MIN / 2, 2, "mul"),
        (46340, 46340, "mul"),
        (46341, 46341, "mul"),
    ];
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(a, b, op)| format!("[\"{a}\",\"{b}\",\"{op}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [a, b, op] of cases) {{
            const A = BigInt(a), B = BigInt(b);
            const exact = op === "add" ? A + B : op === "sub" ? A - B : A * B;
            if (exact < -9223372036854775808n || exact > 9223372036854775807n) print("OVERFLOW");
            else print(exact.toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), cases.len(), "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, op), line) in cases.iter().zip(lines) {
        let ca = proc.add_const64(Origin::bytecode(60), *a);
        let cb = proc.add_const64(Origin::bytecode(61), *b);
        let id = match *op {
            "add" => proc.add_check_add(Origin::NONE, ca, cb).unwrap(),
            "sub" => proc.add_check_sub(Origin::NONE, ca, cb).unwrap(),
            "mul" => proc.add_check_mul(Origin::NONE, ca, cb).unwrap(),
            other => panic!("unknown op {other}"),
        };
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc.fold_checked(id).expect("constant pair must fold") {
            CheckedFold::Value(Folded::I64(v)) => {
                assert_eq!(v.to_string(), line, "Check{op}({a}, {b})")
            }
            CheckedFold::Overflow => assert_eq!(line, "OVERFLOW", "Check{op}({a}, {b})"),
            other => panic!("expected I64 result or overflow, got {other:?}"),
        }
    }
    // Type validation still applies: Int32 vs Int64 is rejected.
    let c32 = proc.add_const32(Origin::NONE, 1);
    let c64 = proc.add_const64(Origin::NONE, 1);
    assert!(proc.add_check_add(Origin::NONE, c32, c64).is_err());
    // Non-constant operand: no fold, the check stays.
    let arg = proc.add_argument_reg(Origin::NONE, jsc_rs::b3::Reg::gpr(2).unwrap());
    let id = proc.add_check_add(Origin::NONE, arg, c64).unwrap();
    assert_eq!(proc.fold_checked(id), None);
    assert_eq!(proc.fold_binary(id), None);
    assert!(proc.value(id).exits_sideways());
    let _ = Opcode::CheckAdd; // opcode remains exported and usable
}
