// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 Select nodes through the SSA
//! representation against the pinned native jsc: for constant conditions
//! the fold must pick the same arm bit-exactly as JS ternary evaluation.
//! Bounded input tables, fixed case count, bounded output lines; the
//! native shell is only ever invoked through NATIVE_JSC under `timeout`.
//! Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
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

fn conditions32() -> Vec<i32> {
    let mut values = vec![0, 1, 2, -1, i32::MAX, i32::MIN];
    let mut seed: u32 = 0x1234_5678;
    while values.len() < 24 {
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
fn b3_select_fold_matches_native_jsc_ternary() {
    let conds = conditions32();
    let arms = operands32();
    let cases: Vec<(i32, i32, i32)> = (0..CASES)
        .map(|i| {
            (
                conds[i % conds.len()],
                arms[i % arms.len()],
                arms[(arms.len() - 1 - (i % arms.len())) % arms.len()],
            )
        })
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(c, a, b)| format!("[{c},{a},{b}]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // JS ternary uses ToBoolean: 0 -> false, anything else -> true. Print the
    // chosen arm as a signed Int32, bit-exact.
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [c, a, b] of cases) {{
            print((c ? a : b) | 0);
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((c, a, b), line) in cases.iter().zip(lines) {
        let cond = proc.add_const32(Origin::bytecode(300), *c);
        let when_true = proc.add_const32(Origin::bytecode(301), *a);
        let when_false = proc.add_const32(Origin::bytecode(302), *b);
        let id = proc
            .add_select(Origin::bytecode(303), cond, when_true, when_false)
            .unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(node.num_children(), 3);
        assert_eq!(node.origin().bytecode_index(), Some(303));
        match proc.fold_binary(id).expect("constant condition must fold") {
            Folded::I32(v) => assert_eq!(v.to_string(), line, "Select({c}, {a}, {b})"),
            other => panic!("expected I32 arm, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_select_same_arms_fold_regardless_of_condition() {
    // Select(c, x, x) folds to x even for an unknown condition (pinned
    // `Select(stuff, x, x) -> x`). The oracle is just x.
    let values = operands32();
    let cases: Vec<(i32, i32)> = (0..12)
        .map(|i| (values[i], values[(values.len() - 1 - i) % values.len()]))
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(c, x)| format!("[{c},{x}]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [c, x] of cases) print(x | 0);
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), 12);

    let mut proc = Procedure::new();
    for ((c, x), line) in cases.iter().zip(lines) {
        let cond = proc.add_const32(Origin::NONE, *c);
        let arm = proc.add_const32(Origin::NONE, *x);
        let id = proc.add_select(Origin::NONE, cond, arm, arm).unwrap();
        match proc.fold_binary(id).expect("same arms must fold") {
            Folded::I32(v) => assert_eq!(v.to_string(), line, "Select({c}, {x}, {x})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}
