// SPDX-License-Identifier: BSD-3-Clause
//! Focused structural tests for B3 Depend. Depend introduces an invisible
//! dependency (`@result = Depend(@phantom)`) and the pinned source forbids
//! reasoning that Depend "really is zero" — so the node is always preserved,
//! never folded. The differential part is a bounded native-oracle smoke check
//! that the oracle still evaluates simple arithmetic (Depend has no numeric
//! semantics of its own); all native runs go through NATIVE_JSC under
//! `timeout`.
use jsc_rs::b3::{Folded, Opcode, Origin, Procedure, Type, ValueError};
use std::process::Command;

#[test]
fn depend_shape_constraints_and_effects() {
    let mut proc = Procedure::new();
    let p = proc.add_const32(Origin::bytecode(2300), 3);
    let id = proc.add_depend(Origin::bytecode(2301), p).unwrap();
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Depend);
    assert_eq!(v.num_children(), 1);
    assert_eq!(v.ty(), Type::Int32);
    assert_eq!(v.origin().bytecode_index(), Some(2301));
    // Depend constrains ordering through its DATA edge (the phantom
    // operand), not through a controlDependent effect: pinned
    // constantEffectsForOpcode sets controlDependent only for
    // Div/UDiv/Mod/UMod in this scalar subset.
    assert!(!v.control_dependent());
    assert_eq!(v.child(0), p, "phantom operand edge is intact");
    assert!(!v.exits_sideways());
    assert!(!v.is_free());
    assert!(!v.is_pure());
    // Int64 phantom keeps Int64; float/double phantoms rejected.
    let p64 = proc.add_const64(Origin::NONE, 3);
    let id = proc.add_depend(Origin::NONE, p64).unwrap();
    assert_eq!(proc.value(id).ty(), Type::Int64);
    let d = proc.add_const_double(Origin::NONE, 3.0);
    assert!(matches!(
        proc.add_depend(Origin::NONE, d),
        Err(ValueError::BadType {
            opcode: Opcode::Depend,
            ..
        })
    ));
}

#[test]
fn depend_is_preserved_never_folded_to_zero() {
    let mut proc = Procedure::new();
    // Even a constant-zero phantom must not fold to 0.
    let z = proc.add_const32(Origin::NONE, 0);
    let id = proc.add_depend(Origin::NONE, z).unwrap();
    assert_eq!(proc.fold_binary(id), None, "Depend must be preserved");
    // The phantom itself still folds on its own.
    assert_eq!(proc.fold_binary(z), Some(Folded::I32(0)));
    // Non-constant phantom: same preservation.
    let c = proc.add_const32(Origin::NONE, 1);
    let hidden = proc.add_opaque(Origin::NONE, c).unwrap();
    let id = proc.add_depend(Origin::NONE, hidden).unwrap();
    assert_eq!(proc.fold_binary(id), None);
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_oracle_smoke_still_runs() {
    let binary = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to a native jsc binary");
    let execute = || {
        Command::new("timeout")
            .arg("30s")
            .arg(&binary)
            .args(["-e", "print(6 * 7);"])
            .output()
            .expect("launch JavaScriptCore")
    };
    let first = execute();
    assert!(first.status.success());
    let second = execute();
    assert_eq!(first.stdout, second.stdout, "oracle must be deterministic");
    assert_eq!(String::from_utf8_lossy(&first.stdout).trim(), "42");
}
