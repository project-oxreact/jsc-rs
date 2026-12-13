// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 Clz values (Int32/Int64) through the
//! SSA representation against the pinned native jsc. Int32 uses Math.clz32;
//! Int64 uses a bounded BigInt loop (at most 64 iterations). Bounded input
//! tables, fixed case count, bounded output lines; the native shell is only
//! ever invoked through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 24;

fn values32() -> Vec<i32> {
    let mut values = vec![
        0,
        -1,
        1,
        2,
        i32::MIN,
        i32::MIN + 1,
        i32::MAX,
        i32::MAX - 1,
        0x0000_ffff,
        0x00ff_ffff,
        0x0f0f_0f0f,
        0x8000_0000u32 as i32,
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
        0,
        -1,
        1,
        2,
        i64::MIN,
        i64::MIN + 1,
        i64::MAX,
        i64::MAX - 1,
        0x0000_0000_ffff_ffff,
        0x0000_ffff_ffff_ffff,
        0x8000_0000_0000_0000u64 as i64,
        0x0f0f_0f0f_0f0f_0f0fu64 as i64,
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
fn b3_clz32_values_match_native_jsc() {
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
    // Math.clz32 is exactly B3 Clz on Int32 (0 -> 32).
    let script = format!(
        r#"
        const values = {cases_js};
        for (const v of values) print(Math.clz32(v | 0));
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let c = proc.add_const32(Origin::bytecode(900), *v);
        let id = proc.add_clz(Origin::bytecode(901), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Int32);
        assert_eq!(node.origin().bytecode_index(), Some(901));
        match proc.fold_binary(id).expect("constant child must fold") {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "Clz32({v})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_clz64_values_match_native_jsc() {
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
    // Bounded BigInt clz64: at most 64 iterations per value.
    let script = format!(
        r#"
        const values = {cases_js};
        function clz64(v) {{
            const u = BigInt.asUintN(64, BigInt(v));
            let n = 0;
            for (let i = 63; i >= 0 && n < 64; i--) {{
                if ((u >> BigInt(i)) & 1n) return 63 - i;
                n++;
            }}
            return 64;
        }}
        for (const v of values) print(clz64(v));
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let c = proc.add_const64(Origin::bytecode(910), *v);
        let id = proc.add_clz(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc.fold_binary(id).expect("constant child must fold") {
            Folded::I64(x) => assert_eq!(x.to_string(), line, "Clz64({v})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}
