// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 SExt8To64/SExt16To64 values against the
//! pinned native jsc. JS has no direct sign-extend-from-8/16 operator, so the
//! oracle uses BigInt.asIntN(8/16, ...) which is exactly static_cast<int8_t>
//! / static_cast<int16_t> widened to 64 bits. Bounded input tables, fixed
//! case count, bounded output lines; the native shell is only ever invoked
//! through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 24;

fn values32() -> Vec<i32> {
    let mut values = vec![
        0,
        1,
        0x7f,
        0x80u32 as i32,
        0xffu32 as i32,
        0x7fff,
        0x8000u32 as i32,
        0xffffu32 as i32,
        -1,
        i32::MIN,
        i32::MAX,
        0x1234_5678,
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
fn b3_sext8to64_sext16to64_match_native_jsc() {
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
    // BigInt.asIntN(8/16, v) is exactly static_cast<int8_t/int16_t> widened.
    let script = format!(
        r#"
        const values = {cases_js};
        for (const v of values) {{
            print(BigInt.asIntN(8, BigInt(v | 0)) + ',' + BigInt.asIntN(16, BigInt(v | 0)));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let mut parts = line.split(',');
        let native8: i64 = parts.next().unwrap().parse().unwrap();
        let native16: i64 = parts.next().unwrap().parse().unwrap();
        let c = proc.add_const32(Origin::bytecode(1400), *v);
        let i8 = proc.add_sext8_to64(Origin::bytecode(1401), c).unwrap();
        let i16 = proc.add_sext16_to64(Origin::bytecode(1402), c).unwrap();
        assert_eq!(proc.value(i8).ty(), jsc_rs::b3::Type::Int64);
        assert_eq!(proc.value(i16).ty(), jsc_rs::b3::Type::Int64);
        assert_eq!(proc.value(i8).origin().bytecode_index(), Some(1401));
        assert_eq!(proc.value(i16).origin().bytecode_index(), Some(1402));
        match proc.fold_binary(i8).expect("constant child must fold") {
            Folded::I64(x) => assert_eq!(x, native8, "SExt8To64({v})"),
            other => panic!("expected I64, got {other:?}"),
        }
        match proc.fold_binary(i16).expect("constant child must fold") {
            Folded::I64(x) => assert_eq!(x, native16, "SExt16To64({v})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}
