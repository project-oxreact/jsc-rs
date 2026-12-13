// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of B3 IToD/IToF values (Int32/Int64 ->
//! Double/Float) through the SSA representation against the pinned native
//! jsc. JS numbers are f64, so IToD is exact identity-of-value; IToF is
//! verified via Math.fround(Number(v)). Bounded input tables, fixed case
//! count, bounded output lines; the native shell is only ever invoked
//! through NATIVE_JSC under `timeout`. Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Origin, Procedure};
use std::process::Command;

const CASES: usize = 20;

fn values32() -> Vec<i32> {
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

fn values64() -> Vec<i64> {
    // Include values beyond 2^53 to cover double rounding.
    let mut values = vec![
        i64::MIN,
        i64::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        1i64 << 53,
        (1i64 << 53) + 2,
        (1i64 << 53) + 1,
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
fn b3_itod_values_match_native_jsc() {
    let mut proc = Procedure::new();

    // Int32 -> Double: JS Number(v) is exact for all Int32; print f64 bits.
    let v32 = values32();
    let cases32: Vec<i32> = (0..CASES).map(|i| v32[i % v32.len()]).collect();
    let cases32_js = format!(
        "[{}]",
        cases32
            .iter()
            .map(|v| format!("{v}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script32 = format!(
        r#"
        const buf = new ArrayBuffer(8), f64 = new Float64Array(buf), u64 = new BigUint64Array(buf);
        const cases = {cases32_js};
        for (const v of cases) {{ f64[0] = Number(v | 0); print(u64[0].toString(16).padStart(16, "0")); }}
        "#
    );
    let actual = oracle(&script32);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES);
    for (v, line) in cases32.iter().zip(lines) {
        let c = proc.add_const32(Origin::bytecode(2300), *v);
        let id = proc.add_itod(Origin::bytecode(2301), c).unwrap();
        let node = proc.value(id);
        assert_eq!(node.ty(), jsc_rs::b3::Type::Double);
        assert_eq!(node.origin().bytecode_index(), Some(2301));
        match proc.fold_binary(id).expect("itod folds") {
            Folded::F64(x) => assert_eq!(format!("{:016x}", x.to_bits()), line, "IToD32({v})"),
            other => panic!("expected F64, got {other:?}"),
        }
    }

    // Int64 -> Double: BigInt -> Number (f64) conversion, print f64 bits.
    let v64 = values64();
    let cases64: Vec<i64> = (0..CASES).map(|i| v64[i % v64.len()]).collect();
    let cases64_js = format!(
        "[{}]",
        cases64
            .iter()
            .map(|v| format!("\"{v}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script64 = format!(
        r#"
        const buf = new ArrayBuffer(8), f64 = new Float64Array(buf), u64 = new BigUint64Array(buf);
        const cases = {cases64_js};
        for (const v of cases) {{ f64[0] = Number(BigInt(v)); print(u64[0].toString(16).padStart(16, "0")); }}
        "#
    );
    let actual64 = oracle(&script64);
    let lines64: Vec<&str> = actual64.lines().collect();
    assert_eq!(lines64.len(), CASES);
    for (v, line) in cases64.iter().zip(lines64) {
        let c = proc.add_const64(Origin::NONE, *v);
        let id = proc.add_itod(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Double);
        match proc.fold_binary(id).expect("itod folds") {
            Folded::F64(x) => assert_eq!(format!("{:016x}", x.to_bits()), line, "IToD64({v})"),
            other => panic!("expected F64, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_itof_values_match_native_fround_bits() {
    let mut proc = Procedure::new();
    // Int32 -> Float via Math.fround(Number(v)); Int64 -> Float via fround of
    // the f64 rounding of the BigInt (two-step rounding matches IToF(i64)
    // because f32(f64(i64)) == f32(i64) by double rounding monotonicity).
    let v32 = values32();
    let cases32: Vec<i32> = (0..CASES).map(|i| v32[i % v32.len()]).collect();
    let cases32_js = format!(
        "[{}]",
        cases32
            .iter()
            .map(|v| format!("{v}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script32 = format!(
        r#"
        const buf = new ArrayBuffer(4), f32 = new Float32Array(buf), u32 = new Uint32Array(buf);
        const cases = {cases32_js};
        for (const v of cases) {{ f32[0] = Math.fround(Number(v | 0)); print(u32[0].toString(16).padStart(8, "0")); }}
        "#
    );
    let actual = oracle(&script32);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES);
    for (v, line) in cases32.iter().zip(lines) {
        let c = proc.add_const32(Origin::bytecode(2310), *v);
        let id = proc.add_itof(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Float);
        match proc.fold_binary(id).expect("itof folds") {
            Folded::F32(x) => assert_eq!(format!("{:08x}", x.to_bits()), line, "IToF32({v})"),
            other => panic!("expected F32, got {other:?}"),
        }
    }

    let v64 = values64();
    let cases64: Vec<i64> = (0..CASES).map(|i| v64[i % v64.len()]).collect();
    let cases64_js = format!(
        "[{}]",
        cases64
            .iter()
            .map(|v| format!("\"{v}\""))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script64 = format!(
        r#"
        const buf = new ArrayBuffer(4), f32 = new Float32Array(buf), u32 = new Uint32Array(buf);
        const cases = {cases64_js};
        for (const v of cases) {{ f32[0] = Math.fround(Number(BigInt(v))); print(u32[0].toString(16).padStart(8, "0")); }}
        "#
    );
    let actual64 = oracle(&script64);
    let lines64: Vec<&str> = actual64.lines().collect();
    assert_eq!(lines64.len(), CASES);
    for (v, line) in cases64.iter().zip(lines64) {
        let c = proc.add_const64(Origin::NONE, *v);
        let id = proc.add_itof(Origin::NONE, c).unwrap();
        assert_eq!(proc.value(id).ty(), jsc_rs::b3::Type::Float);
        match proc.fold_binary(id).expect("itof folds") {
            Folded::F32(x) => assert_eq!(format!("{:08x}", x.to_bits()), line, "IToF64({v})"),
            other => panic!("expected F32, got {other:?}"),
        }
    }
}
