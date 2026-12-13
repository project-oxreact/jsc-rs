// SPDX-License-Identifier: BSD-3-Clause
//! Focused tests for the bare B3 Check side-exit. The pinned semantics are
//! `Check(bool predicate)`: a true predicate jumps to the slow path, so a
//! constant-zero predicate never exits (ReduceStrength turns it into a Nop)
//! and a constant non-zero predicate always exits; any unknown non-constant
//! predicate is conservatively kept. Because Check has no numeric result,
//! the differential part is a bounded native-oracle smoke check confirming
//! the oracle's own branch behavior (`!!x` jumps) matches the fold
//! classification for the same bounded inputs; all native runs go through
//! NATIVE_JSC under `timeout`.
use jsc_rs::b3::{CheckFold, Opcode, Origin, Procedure, Type, ValueError};
use std::process::Command;

const CASES: usize = 24;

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
fn check_shape_validation_and_effects() {
    let mut proc = Procedure::new();
    let cond = proc.add_const32(Origin::bytecode(2000), 1);
    let id = proc.add_check(Origin::bytecode(2001), cond).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Check);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Void);
    assert_eq!(v.origin().bytecode_index(), Some(2001));
    assert!(v.exits_sideways());
    assert!(v.reads_top_on_exit());
    assert!(!v.is_free());
    assert!(!v.is_pure());
    // Int64 predicate accepted; float/double rejected.
    let c64 = proc.add_const64(Origin::NONE, 2);
    assert!(proc.add_check(Origin::NONE, c64).is_ok());
    let f = proc.add_const_float(Origin::NONE, 1.0);
    assert!(matches!(
        proc.add_check(Origin::NONE, f),
        Err(ValueError::BadType {
            opcode: Opcode::Check,
            ..
        })
    ));
}

#[test]
fn check_constant_predicates_classify_and_unknown_stays() {
    let mut proc = Procedure::new();
    let z = proc.add_const32(Origin::NONE, 0);
    let nz = proc.add_const32(Origin::NONE, 7);
    let id_z = proc.add_check(Origin::NONE, z).unwrap();
    let id_nz = proc.add_check(Origin::NONE, nz).unwrap();
    assert_eq!(proc.fold_check(id_z), Some(CheckFold::NeverExits));
    assert_eq!(proc.fold_check(id_nz), Some(CheckFold::AlwaysExits));
    assert_eq!(proc.fold_binary(id_z), None, "Check never folds to a value");
    assert_eq!(proc.fold_binary(id_nz), None);
    // Unknown non-constant predicate: conservative.
    let hidden = proc.add_opaque(Origin::NONE, nz).unwrap();
    let id_u = proc.add_check(Origin::NONE, hidden).unwrap();
    assert_eq!(proc.fold_check(id_u), Some(CheckFold::Unknown));
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn check_classification_matches_native_branch_behavior() {
    // Bounded inputs; the oracle branch `if (v|0) print(1); else print(0);`
    // is exactly the true/false exit of a Check on (v|0).
    let values: Vec<i32> = {
        let mut v = vec![0, 1, -1, i32::MIN, i32::MAX];
        let mut seed: u32 = 0x2545_f491;
        while v.len() < 40 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            v.push(seed as i32);
        }
        v
    };
    let cases: Vec<i32> = (0..CASES).map(|i| values[i % values.len()]).collect();
    let cases_js = format!(
        "[{}]",
        cases
            .iter()
            .map(|v| format!("{v}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    let actual = oracle(&format!(
        "const vs = {cases_js}; for (const v of vs) print((v | 0) ? 1 : 0);"
    ));
    let lines: Vec<&str> = actual.lines().collect();
    assert_eq!(lines.len(), CASES, "bounded output line count");

    let mut proc = Procedure::new();
    for (v, line) in cases.iter().zip(lines) {
        let c = proc.add_const32(Origin::bytecode(2100), *v);
        let id = proc.add_check(Origin::bytecode(2101), c).unwrap();
        let classified = proc.fold_check(id).expect("constant predicate classifies");
        let native_exits = line == "1";
        match classified {
            CheckFold::NeverExits => assert!(!native_exits, "Check({v}) must not exit"),
            CheckFold::AlwaysExits => assert!(native_exits, "Check({v}) must exit"),
            CheckFold::Unknown => panic!("constant predicate must not be Unknown"),
        }
    }
}
