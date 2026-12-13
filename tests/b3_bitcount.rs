// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of the local Ctz/Popcount SSA extensions
//! (Int32/Int64; pinned B3 only has Clz, so there is no native B3 opcode to
//! compare against — the oracle reconstructs the semantics) against the
//! pinned native jsc.
//! JS has no native ctz/popcount, so the oracle uses bounded BigInt loops
//! (at most 32/64 iterations per value). Bounded input tables, fixed case
//! count, bounded output lines; the native shell is only ever invoked
//! through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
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
        0xaaaa_aaaau32 as i32,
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
        0x5555_5555_5555_5555u64 as i64,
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

/// Bounded BigInt bit-count oracle: at most `bits` iterations per value.
fn native_script(bits: u32, cases: &[String], op: &str) -> String {
    let cases_js = format!("[{}]", cases.join(","));
    format!(
        r#"
        const values = {cases_js};
        function {op}(v) {{
            const u = BigInt.asUintN({bits}, BigInt(v));
            let n = 0;
            for (let i = 0; i < {bits}; i++) {{
                if ((u >> BigInt(i)) & 1n) {{
                    return {op_name}(i);
                }}
                n++;
            }}
            return {fail};
        }}
        function ctzIdx(i) {{ return i; }}
        function pcIdx(i) {{ return 1; }}
        for (const v of values) print({op}(v));
        "#,
        op_name = if op == "ctz" { "ctzIdx" } else { "pcIdx" },
        fail = if op == "ctz" { bits } else { 0 },
    )
}

fn popcount_script(bits: u32, cases: &[String]) -> String {
    let cases_js = format!("[{}]", cases.join(","));
    format!(
        r#"
        const values = {cases_js};
        function pc(v) {{
            const u = BigInt.asUintN({bits}, BigInt(v));
            let n = 0;
            for (let i = 0; i < {bits}; i++) {{
                if ((u >> BigInt(i)) & 1n) n++;
            }}
            return n;
        }}
        for (const v of values) print(pc(v));
        "#
    )
}

fn check32(op: &str) {
    let values = values32();
    let cases: Vec<i32> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let js_cases: Vec<String> = cases.iter().map(|v| format!("{v}")).collect();
    let script = if op == "ctz" {
        native_script(32, &js_cases, "ctz")
    } else {
        popcount_script(32, &js_cases)
    };
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let c = proc.add_const32(Origin::bytecode(1200), *v);
        let id = if op == "ctz" {
            proc.add_ctz(Origin::bytecode(1201), c).unwrap()
        } else {
            proc.add_popcount(Origin::bytecode(1201), c).unwrap()
        };
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int32);
        match proc.fold_binary(id).expect("constant child must fold") {
            Folded::I32(x) => assert_eq!(x.to_string(), line, "{op}32({v})"),
            other => panic!("expected I32, got {other:?}"),
        }
    }
}

fn check64(op: &str) {
    let values = values64();
    let cases: Vec<i64> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let js_cases: Vec<String> = cases.iter().map(|v| format!("\"{v}\"")).collect();
    let script = if op == "ctz" {
        native_script(64, &js_cases, "ctz")
    } else {
        popcount_script(64, &js_cases)
    };
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let c = proc.add_const64(Origin::bytecode(1210), *v);
        let id = if op == "ctz" {
            proc.add_ctz(Origin::NONE, c).unwrap()
        } else {
            proc.add_popcount(Origin::NONE, c).unwrap()
        };
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Int64);
        match proc.fold_binary(id).expect("constant child must fold") {
            Folded::I64(x) => assert_eq!(x.to_string(), line, "{op}64({v})"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_ctz32_values_match_native_jsc() {
    check32("ctz");
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_ctz64_values_match_native_jsc() {
    check64("ctz");
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_popcount32_values_match_native_jsc() {
    check32("popcount");
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_popcount64_values_match_native_jsc() {
    check64("popcount");
}
