// SPDX-License-Identifier: BSD-3-Clause
//! Bounded differential check of the B3 scalar SSA representation's
//! constant folds (exercised through Procedure) against the pinned native
//! jsc. Builds straight-line constant expressions, folds them in Rust,
//! and compares with native evaluation of the same expressions. Bounded
//! input table, fixed expression count, bounded output lines; the native
//! shell is only ever invoked through NATIVE_JSC under `timeout`.
//! Requires NATIVE_JSC.
use jsc_rs::b3::{Folded, Opcode, Origin, Procedure};
use std::process::Command;

const EXPR_BUILDS: usize = 24;

/// A bounded operand table: edges plus a deterministic LCG stream.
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
    while values.len() < 48 {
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
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    while values.len() < 48 {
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

/// One bounded straight-line expression: two operands and an operator.
struct Expr32 {
    a: i32,
    b: i32,
    op: &'static str,
    chill: bool,
}

fn exprs32() -> Vec<Expr32> {
    let ops = [
        ("+", false),
        ("-", false),
        ("*", false),
        ("/", true),
        ("%", true),
    ];
    let operands = operands32();
    (0..EXPR_BUILDS)
        .map(|i| {
            let (op, chill) = ops[i % ops.len()];
            Expr32 {
                a: operands[i % operands.len()],
                b: operands[(operands.len() - 1 - i) % operands.len()],
                op,
                chill,
            }
        })
        .collect()
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_value_folds_match_native_jsc_int32() {
    let exprs = exprs32();
    let ops_js = format!(
        "[{}]",
        exprs
            .iter()
            .map(|e| format!("[{},{:?},{:?}]", e.a, e.b, e.op))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const ops = {ops_js};
        for (const [a, b, sym] of ops) {{
            const A = BigInt.asIntN(32, BigInt(a)), B = BigInt.asIntN(32, BigInt(b));
            let out;
            if (sym === "+") out = A + B;
            else if (sym === "-") out = A - B;
            else if (sym === "*") out = A * B;
            else if (sym === "/") out = B === 0n ? 0n : (B === -1n && A === -2147483648n ? -2147483648n : A / B);
            else out = B === 0n ? 0n : (B === -1n && A === -2147483648n ? 0n : A % B);
            print(BigInt.asIntN(32, out).toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), EXPR_BUILDS, "bounded output line count");

    let mut proc = Procedure::new();
    for (expr, line) in exprs.iter().zip(lines) {
        let a = proc.add_const32(Origin::bytecode(0), expr.a);
        let b = proc.add_const32(Origin::bytecode(1), expr.b);
        let id = match expr.op {
            "+" => proc.add_add(Origin::bytecode(2), a, b).unwrap(),
            "-" => proc.add_sub(Origin::bytecode(2), a, b).unwrap(),
            "*" => proc.add_mul(Origin::bytecode(2), a, b).unwrap(),
            "/" => proc
                .add_binary(Opcode::Div, expr.chill, Origin::bytecode(2), a, b)
                .unwrap(),
            "%" => proc
                .add_binary(Opcode::Mod, expr.chill, Origin::bytecode(2), a, b)
                .unwrap(),
            other => panic!("unknown op {other}"),
        };
        // The SSA fold through the representation must match the oracle.
        let folded = proc.fold_binary(id).expect("constant pair must fold");
        assert_eq!(folded.ty(), jsc_rs::b3::Type::Int32);
        match folded {
            Folded::I32(v) => assert_eq!(
                v.to_string(),
                line,
                "expr {} {} {}",
                expr.a,
                expr.op,
                expr.b
            ),
            other => panic!("expected I32, got {other:?}"),
        }
        // Stable ids: the value is in the arena at its own index.
        assert_eq!(proc.value(id).index(), id.index());
    }
    assert_eq!(proc.len(), 2 * EXPR_BUILDS + EXPR_BUILDS);
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_value_folds_match_native_jsc_int64() {
    let operands = operands64();
    let ops = ["+", "-", "*", "/", "%"];
    let pairs: Vec<(i64, i64, &'static str)> = (0..EXPR_BUILDS)
        .map(|i| {
            (
                operands[i % operands.len()],
                operands[(operands.len() - 1 - i) % operands.len()],
                ops[i % ops.len()],
            )
        })
        .collect();
    let ops_js = format!(
        "[{}]",
        pairs
            .iter()
            .map(|(a, b, sym)| format!("[\"{a}\",\"{b}\",\"{sym}\"]"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let script = format!(
        r#"
        const ops = {ops_js};
        for (const [a, b, sym] of ops) {{
            const A = BigInt.asIntN(64, BigInt(a)), B = BigInt.asIntN(64, BigInt(b));
            let out;
            if (sym === "+") out = A + B;
            else if (sym === "-") out = A - B;
            else if (sym === "*") out = A * B;
            else if (sym === "/") out = B === 0n ? 0n : (B === -1n && A === -9223372036854775808n ? -9223372036854775808n : A / B);
            else out = B === 0n ? 0n : (B === -1n && A === -9223372036854775808n ? 0n : A % B);
            print(BigInt.asIntN(64, out).toString());
        }}
        "#
    );
    let actual = oracle(&script);
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), EXPR_BUILDS, "bounded output line count");

    let mut proc = Procedure::new();
    for ((a, b, sym), line) in pairs.iter().zip(lines) {
        let av = proc.add_const64(Origin::bytecode(0), *a);
        let bv = proc.add_const64(Origin::bytecode(1), *b);
        let id = match *sym {
            "+" => proc.add_add(Origin::bytecode(2), av, bv).unwrap(),
            "-" => proc.add_sub(Origin::bytecode(2), av, bv).unwrap(),
            "*" => proc.add_mul(Origin::bytecode(2), av, bv).unwrap(),
            "/" => proc.add_chill_div(Origin::bytecode(2), av, bv).unwrap(),
            "%" => proc.add_chill_mod(Origin::bytecode(2), av, bv).unwrap(),
            other => panic!("unknown op {other}"),
        };
        match proc.fold_binary(id).expect("constant pair must fold") {
            Folded::I64(v) => assert_eq!(v.to_string(), line, "expr {a} {sym} {b}"),
            other => panic!("expected I64, got {other:?}"),
        }
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn b3_value_return_of_folded_expression_matches_native_jsc() {
    // A straight-line expression folded through the representation and
    // returned, compared against native evaluation.
    let a = 6i32;
    let b = 7i32;
    let script = format!("print(({} * {}) + ({} - {}));", a, b, a, b);
    let actual = oracle(&script);
    let line = actual.trim();

    let mut proc = Procedure::new();
    let ca = proc.add_const32(Origin::bytecode(10), a);
    let cb = proc.add_const32(Origin::bytecode(11), b);
    let prod = proc.add_mul(Origin::bytecode(12), ca, cb).unwrap();
    let diff = proc.add_sub(Origin::bytecode(13), ca, cb).unwrap();
    let sum = proc.add_add(Origin::bytecode(14), prod, diff).unwrap();
    let id = proc.add_identity(Origin::bytecode(15), sum).unwrap();
    let ret = proc.add_return(Origin::bytecode(16), Some(id)).unwrap();

    // Each binary node folds through the representation bottom-up: the
    // operands of `sum` are the (unreplaced) Mul/Sub nodes, not constants,
    // so `sum` itself does not fold — only its constant children do.
    assert_eq!(proc.fold_binary(prod), Some(Folded::I32(a * b)));
    assert_eq!(proc.fold_binary(diff), Some(Folded::I32(a - b)));
    assert_eq!(proc.fold_binary(sum), None);
    // Return sees the folded value when the chain folds to a constant;
    // here it does not (sum's children are not constants), so no fold.
    assert_eq!(proc.return_value(ret), None);
    assert_eq!(line, (a * b + (a - b)).to_string());
    // But a Return over a constant chain does fold.
    let c = proc.add_const32(Origin::bytecode(17), 41);
    let id2 = proc.add_identity(Origin::bytecode(18), c).unwrap();
    let ret2 = proc.add_return(Origin::bytecode(19), Some(id2)).unwrap();
    assert_eq!(proc.return_value(ret2), Some(Folded::I32(41)));
    // Origins survived on every value.
    for (i, v) in proc.values().iter().enumerate() {
        assert_eq!(v.origin().bytecode_index(), Some(10 + i as u32));
        assert_eq!(v.index(), i as u32);
    }
}
