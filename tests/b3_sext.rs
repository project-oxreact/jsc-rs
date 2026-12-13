// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 SExt8/SExt16 values (Int32 -> Int32)
//! against the pinned native jsc. JS has no int8/int16 types, so the oracle
//! uses BigInt.asIntN(8/16) on the low bits, which is exactly the pinned
//! static_cast<int8_t>/static_cast<int16_t> fold. Bounded input table, fixed
//! case count, bounded output lines; the native shell is only ever invoked
//! through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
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
        0x7f,
        0x80,
        0xff,
        0x7fff,
        0x8000,
        0xffff,
        0x1234,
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
fn b3_sext8_sext16_values_match_native_jsc() {
    let operands = operands32();
    let cases: Vec<(i32, usize)> = (0..CASES)
        .map(|i| (operands[i % operands.len()], i % 2))
        .collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|(v, oi)| format!("[{v},{oi}]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    // BigInt.asIntN(8) / asIntN(16) = sign-extend of the low bits, matching the
    // pinned static_cast folds exactly.
    let script = format!(
        r#"
        const cases = {cases_js};
        for (const [v, oi] of cases) {{
            const A = BigInt.asIntN(32, BigInt(v | 0));
            print(BigInt.asIntN(oi === 0 ? 8 : 16, A).toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for ((v, oi), line) in cases.iter().zip(lines) {
        let op = if *oi == 0 {
            Opcode::SExt8
        } else {
            Opcode::SExt16
        };
        let c = proc.add_const32(Origin::bytecode(2900), *v);
        let id = proc.add_sext(op, Origin::bytecode(2901), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(node.origin().bytecode_index(), Some(2901));
        match proc.fold_binary(id).expect("constant child folds") {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "{op:?}({v})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}
