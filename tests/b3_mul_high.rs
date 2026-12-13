// SPDX-License-Identifier: BSD-3-Clause
//! Focused native-oracle differential tests for B3 MulHigh/UMulHigh
//! constant folding (Int32 and Int64). JS has no direct high-word
//! operator, so the oracle reconstructs it from BigInt:
//!   MulHigh(a, b)   = high 32/64 bits of the *signed* extended product
//!   UMulHigh(a, b)  = high 32/64 bits of the *unsigned* product
//! Inputs are generated server-side, bounded, and the native jsc oracle
//! runs twice under a timeout via the bounded wrapper (NATIVE_JSC).
use jsc_rs::b3::{Folded, Origin, Procedure, Type};

fn oracle() -> String {
    std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point at the bounded jsc wrapper")
}

fn run_native(script: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("b3_mul_high_{}_{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("oracle.js");
    std::fs::write(&path, script).unwrap();
    let out = std::process::Command::new("timeout")
        .arg("30s")
        .arg(oracle())
        .arg(path.to_str().unwrap())
        .output()
        .expect("failed to spawn bounded jsc");
    assert!(
        out.status.success(),
        "native jsc failed ({:?}): {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// Bounded deterministic case list: (a, b) as bit patterns (i64 repr).
const CASES32: [(i32, i32); 24] = [
    (i32::MIN, i32::MIN),
    (i32::MIN, -1),
    (i32::MIN, 1),
    (i32::MIN, i32::MAX),
    (i32::MAX, i32::MAX),
    (i32::MAX, -1),
    (-1, -1),
    (-1, 1),
    (0, 0),
    (0, i32::MIN),
    (1, i32::MIN),
    (3, 7),
    (0x10000, 0x10000),
    (0x10000, -0x10000),
    (-0x10000, -0x10000),
    (0x40000000, 4),
    (0x40000000, -4),
    (-0x40000000, 4),
    (12345, -67890),
    (-12345, 67890),
    (0x55555555, 0x55555555),
    (0x7fffffff, 2),
    (0x80000001u32 as i32, 2),
    (7, 1 << 28),
];

const CASES64: [(i64, i64); 24] = [
    (i64::MIN, i64::MIN),
    (i64::MIN, -1),
    (i64::MIN, 1),
    (i64::MIN, i64::MAX),
    (i64::MAX, i64::MAX),
    (i64::MAX, -1),
    (-1, -1),
    (0, 0),
    (1, i64::MIN),
    (3, 7),
    (1 << 32, 1 << 32),
    (1 << 32, -(1 << 32)),
    (-(1 << 32), -(1 << 32)),
    (1 << 62, 4),
    (1 << 62, -4),
    (0x5555555555555555, 0x5555555555555555),
    (0x7fffffffffffffff, 2),
    (-2147483648i64 * 4294967296, 3),
    (123456789012345, -987654321098765),
    (-123456789012345, 987654321098765),
    (1, 1 << 60),
    (i64::MIN + 1, -1),
    (42, 0),
    (0, i64::MIN),
];

fn native_script(width: u32, cases: &[(i64, i64)]) -> String {
    let bits = width;
    let mut lines = vec!["const out = [];".to_string()];
    for (a, b) in cases {
        lines.push(format!(
            "{{ const a = {a}n, b = {b}n; \
               const signed = (BigInt.asIntN({bits}, a) * BigInt.asIntN({bits}, b)) >> {bits}n; \
               const unsigned = (BigInt.asUintN({bits}, a) * BigInt.asUintN({bits}, b)) >> {bits}n; \
               out.push(signed.toString() + ',' + unsigned.toString()); }}"
        ));
    }
    lines.push("print(out.join(';'));".to_string());
    lines.join("\n")
}

/// Parse an oracle token: the high word as an unsigned bit pattern of `width`
/// bits, returned as the two's-complement i64 of that width.
fn parse_bounded(token: &str, width: u32) -> i64 {
    let token = token.trim();
    let unsigned = if let Ok(v) = token.parse::<u64>() {
        v
    } else {
        // Negative decimal: reinterpret via two's complement of width bits.
        let v: i128 = token.parse().expect("oracle token must be an integer");
        (v as u128 & ((1u128 << width) - 1)) as u64
    };
    match width {
        32 => (unsigned as u32) as i32 as i64,
        _ => unsigned as i64,
    }
}

fn check(
    width: u32,
    cases: &[(i64, i64)],
    ty: Type,
    as_const: fn(&mut Procedure, i64) -> jsc_rs::b3::ValueId,
) {
    let scripts: Vec<String> = (0..2)
        .map(|run| native_script(width, cases) + &format!("\n// run {run}\n"))
        .collect();
    let first = run_native(&scripts[0]);
    let second = run_native(&scripts[1]);
    assert_eq!(first, second, "oracle must be deterministic");
    let pairs: Vec<(i64, i64)> = first
        .split(';')
        .map(|pair| {
            let mut it = pair.split(',');
            (
                parse_bounded(it.next().unwrap(), width),
                parse_bounded(it.next().unwrap(), width),
            )
        })
        .collect();
    assert_eq!(pairs.len(), cases.len());

    let mut proc = Procedure::new();
    for ((a, b), (native_signed, native_unsigned)) in cases.iter().zip(&pairs) {
        let (a, b) = if width == 32 {
            (*a as i32 as i64, *b as i32 as i64)
        } else {
            (*a, *b)
        };
        let ca = as_const(&mut proc, a);
        let cb = as_const(&mut proc, b);
        let idh = proc.add_mulhigh(Origin::NONE, ca, cb).unwrap();
        let idu = proc.add_umulhigh(Origin::NONE, ca, cb).unwrap();
        assert_eq!(proc.value(idh).ty(), ty);
        let folded_h = proc.fold_binary(idh).expect("MulHigh of constants folds");
        let folded_u = proc.fold_binary(idu).expect("UMulHigh of constants folds");
        let (got_h, got_u) = if width == 32 {
            match (folded_h, folded_u) {
                (Folded::I32(h), Folded::I32(u)) => (i64::from(h), i64::from(u)),
                _ => panic!("expected I32 folds"),
            }
        } else {
            match (folded_h, folded_u) {
                (Folded::I64(h), Folded::I64(u)) => (h, u),
                _ => panic!("expected I64 folds"),
            }
        };
        assert_eq!(got_h, *native_signed, "MulHigh({a}, {b}) width {width}");
        assert_eq!(got_u, *native_unsigned, "UMulHigh({a}, {b}) width {width}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC bounded oracle"]
fn mulhigh_umulhigh_int32_match_native_jsc() {
    check(
        32,
        &CASES32.map(|(a, b)| (i64::from(a), i64::from(b))),
        Type::Int32,
        |proc, v| proc.add_const32(Origin::NONE, v as i32),
    );
}

#[test]
#[ignore = "requires NATIVE_JSC bounded oracle"]
fn mulhigh_umulhigh_int64_match_native_jsc() {
    check(64, &CASES64, Type::Int64, |proc, v| {
        proc.add_const64(Origin::NONE, v)
    });
}

#[test]
fn mulhigh_rejects_wrong_operand_types() {
    let mut proc = Procedure::new();
    let f = proc.add_const_float(Origin::NONE, 2.5);
    let d = proc.add_const_double(Origin::NONE, 2.5);
    let c32 = proc.add_const32(Origin::NONE, 2);
    let c64 = proc.add_const64(Origin::NONE, 2);
    for (l, r, name) in [
        (f, f, "float/float"),
        (d, d, "double/double"),
        (f, c32, "float/int32"),
        (c32, c64, "int32/int64"),
        (c64, c32, "int64/int32"),
    ] {
        assert!(
            proc.add_mulhigh(Origin::NONE, l, r).is_err(),
            "MulHigh must reject {name}"
        );
        assert!(
            proc.add_umulhigh(Origin::NONE, l, r).is_err(),
            "UMulHigh must reject {name}"
        );
    }
    // Non-constant operand (Opaque barrier keeps Int32 but hides the
    // constant): constructs fine, simply does not fold.
    let op = proc.add_opaque(Origin::NONE, c32).unwrap();
    let id = proc.add_mulhigh(Origin::NONE, op, c32).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int32);
    assert_eq!(proc.fold_binary(id), None);
}
