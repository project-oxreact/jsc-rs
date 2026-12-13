// SPDX-License-Identifier: BSD-3-Clause
//! Differential check of the B3 scalar constant folds against the pinned
//! native jsc. Bounded: a fixed operand table, a fixed pair count and a
//! bounded number of output lines. Requires NATIVE_JSC (and `timeout`).
use jsc_rs::b3::{Const32, Const64};
use std::process::Command;

/// Bounded operand table: edges plus a deterministic LCG stream.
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
    let mut seed: u32 = 0x1234_5678;
    while values.len() < 64 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        values.push(seed as i32);
    }
    values
}

fn operands64() -> Vec<i64> {
    let mut values = vec![
        i64::MIN,
        i64::MIN + 1,
        -2,
        -1,
        0,
        1,
        2,
        i64::MAX - 1,
        i64::MAX,
    ];
    let mut seed: u64 = 0x1234_5678_9abc_def0;
    while values.len() < 64 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        values.push(seed as i64);
    }
    values
}

const PAIRS: usize = 24;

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
fn b3_const32_folds_match_native_jsc() {
    let operands = operands32();
    let pairs: Vec<(i32, i32)> = (0..PAIRS)
        .map(|i| (operands[i], operands[operands.len() - 1 - i]))
        .collect();
    let pairs_js = format!(
        "[{}]",
        pairs
            .iter()
            .map(|(a, b)| format!("[\"{a}\",\"{b}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const ops = {pairs_js};
        const B = new BigInt64Array(1), U = new BigUint64Array(B.buffer);
        function i64(x) {{ B[0] = x; return Number(BigInt.asIntN(32, B[0])); }}
        function u64(x) {{ B[0] = x; return Number(BigInt.asIntN(32, U[0])); }}
        for (const [a, b] of ops) {{
            const A = BigInt(a), Bb = BigInt(b);
            const q = b === 0 ? 0n : BigInt.asIntN(32, A / Bb);
            const r = b === 0 ? 0n : BigInt.asIntN(32, A % Bb);
            const uu = a >>> 0;
            const ub = b & 31;
            print([i64(A+Bb), i64(A-Bb), i64(A*Bb), i64(A << BigInt(ub)), i64(A >> BigInt(ub)),
                   u64(BigInt.asUintN(32, A) >> BigInt(ub)), Number(q), Number(r)].join(" "));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), PAIRS, "bounded output line count");
    for ((a, b), line) in pairs.iter().zip(lines) {
        let (a, b) = (*a, *b);
        let x = Const32::new(a);
        let y = Const32::new(b);
        let expected = format!(
            "{} {} {} {} {} {} {} {}",
            x.add(Some(y)).unwrap().value(),
            x.sub(Some(y)).unwrap().value(),
            x.mul(Some(y)).unwrap().value(),
            x.shl(Some(y)).unwrap().value(),
            x.s_shr(Some(y)).unwrap().value(),
            x.z_shr(Some(y)).unwrap().value(),
            x.div(Some(y)).unwrap().value(),
            x.rem(Some(y)).unwrap().value(),
        );
        assert_eq!(line, expected, "Const32 folds for ({a}, {b})");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_const64_folds_match_native_jsc_bigint() {
    let operands = operands64();
    let pairs: Vec<(i64, i64)> = (0..PAIRS)
        .map(|i| (operands[i], operands[operands.len() - 1 - i]))
        .collect();
    let pairs_js = format!(
        "[{}]",
        pairs
            .iter()
            .map(|(a, b)| format!("[\"{a}\",\"{b}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const ops = {pairs_js};
        for (const [a, b] of ops) {{
            const A = BigInt.asIntN(64, BigInt(a));
            const Bb = BigInt.asIntN(64, BigInt(b));
            // B3 takes an int32_t shift count masked with 63.
            const s = BigInt.asIntN(64, BigInt(b)) & 63n;
            // BigInt division truncates toward zero like chillDiv; chillDiv
            // by zero yields 0 where BigInt would throw.
            const cd = Bb === 0n ? 0n : A / Bb;
            const cr = Bb === 0n ? 0n : A % Bb;
            print([A + Bb, A - Bb, A * Bb, A << s, A >> s, BigInt.asUintN(64, A) >> s, cd, cr]
                .map(v => BigInt.asIntN(64, v).toString()).join(" "));
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), PAIRS, "bounded output line count");
    for ((a, b), line) in pairs.iter().zip(lines) {
        let (a, b) = (*a, *b);
        let x = Const64::new(a);
        let y = Const64::new(b);
        let expected = format!(
            "{} {} {} {} {} {} {} {}",
            x.add(Some(y)).unwrap().value(),
            x.sub(Some(y)).unwrap().value(),
            x.mul(Some(y)).unwrap().value(),
            x.shl(Some(b as i32)).unwrap().value(),
            x.s_shr(Some(b as i32)).unwrap().value(),
            x.z_shr(Some(b as i32)).unwrap().value(),
            x.div(Some(y)).unwrap().value(),
            x.rem(Some(y)).unwrap().value(),
        );
        assert_eq!(line, expected, "Const64 folds for ({a}, {b})");
    }
}
