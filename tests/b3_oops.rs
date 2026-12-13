// SPDX-License-Identifier: BSD-3-Clause
//! Focused structural tests for the B3 Oops terminal node and the
//! terminal-effect query. Oops is childless, Void, terminal, and never
//! folds — there are no numeric semantics, so the differential part is a
//! bounded native-oracle smoke check only. All native runs go through
//! NATIVE_JSC under `timeout`.
use jsc_rs::b3::{Opcode, Origin, Procedure, Type};
use std::process::Command;

#[test]
fn oops_shape_constraints_and_terminal_effect() {
    let mut proc = Procedure::new();
    let id = proc.add_oops(Origin::bytecode(2500));
    let v = proc.value(id);
    assert_eq!(v.opcode(), Opcode::Oops);
    assert_eq!(v.num_children(), 0);
    assert_eq!(v.ty(), Type::Void);
    assert_eq!(v.origin().bytecode_index(), Some(2500));
    assert!(v.is_terminal());
    assert!(!v.exits_sideways());
    assert!(!v.control_dependent());
    assert!(!v.is_free());
    assert!(!v.is_pure());
    assert_eq!(proc.fold_binary(id), None);
}

#[test]
fn terminal_query_for_supported_scalar_opcodes() {
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::NONE, 1);
    let r = proc.add_return(Origin::NONE, Some(c)).unwrap();
    let o = proc.add_oops(Origin::NONE);
    assert!(proc.value(r).is_terminal());
    assert!(proc.value(o).is_terminal());
    let add = proc.add_add(Origin::NONE, c, c).unwrap();
    let chk = proc.add_check(Origin::NONE, c).unwrap();
    assert!(!proc.value(c).is_terminal());
    assert!(!proc.value(add).is_terminal());
    assert!(
        !proc.value(chk).is_terminal(),
        "Check side-exits but is not terminal"
    );
    assert!(proc.value(chk).exits_sideways());
    // Return with a child still folds its value via return_value, but the
    // Return node itself never folds to a value.
    assert_eq!(proc.fold_binary(r), None);
    assert_eq!(
        proc.return_value(r),
        Some(jsc_rs::b3::Folded::I32(1)),
        "the returned constant is still inspectable"
    );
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
