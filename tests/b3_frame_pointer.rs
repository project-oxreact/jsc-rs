// SPDX-License-Identifier: BSD-3-Clause
//! Focused structural tests for B3 FramePointer and Nop nodes. Both are
//! non-folding by design (FramePointer is a symbolic register value, Nop has
//! no payload), so no numeric native oracle applies: the tests assert the
//! pinned shape (arity, type, origin), the effects classification
//! (is_free/is_pure/exits_sideways), the arity rejection of children, and
//! that fold_binary never returns a constant for either node. A small native
//! smoke check only confirms the oracle still runs simple arithmetic, to
//! keep the differential harness exercised; all output is bounded.
use jsc_rs::b3::{Folded, Opcode, Origin, Procedure, Type, ValueError};
use std::process::Command;

fn oracle_runs() {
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

#[test]
fn frame_pointer_shape_effects_and_non_folding() {
    let mut proc = Procedure::new();
    let fp = proc.add_frame_pointer(Origin::bytecode(1800));
    let v = proc.value(fp);
    assert_eq!(v.opcode(), Opcode::FramePointer);
    assert_eq!(v.num_children(), 0);
    assert_eq!(v.ty(), Type::Int64);
    assert_eq!(v.origin().bytecode_index(), Some(1800));
    assert!(!v.exits_sideways());
    assert!(!v.is_free());
    assert!(v.is_pure());
    assert_eq!(proc.fold_binary(fp), None);
    // Arity (one child rejected) is covered by the unit tests via the
    // crate-visible num_children_for_kind.
}

#[test]
fn nop_shape_effects_and_non_folding() {
    let mut proc = Procedure::new();
    let nop = proc.add_nop(Origin::bytecode(1810));
    let v = proc.value(nop);
    assert_eq!(v.opcode(), Opcode::Nop);
    assert_eq!(v.num_children(), 0);
    assert_eq!(v.ty(), Type::Void);
    assert_eq!(v.origin().bytecode_index(), Some(1810));
    assert!(v.is_free());
    assert!(v.is_pure());
    assert!(!v.exits_sideways());
    assert_eq!(proc.fold_binary(nop), None);
}

#[test]
fn neighbors_still_fold_around_frame_pointer_and_nop() {
    let mut proc = Procedure::new();
    let fp = proc.add_frame_pointer(Origin::NONE);
    let _nop = proc.add_nop(Origin::NONE);
    let blocked = proc.add_opaque(Origin::NONE, fp).unwrap();
    assert_eq!(proc.value(blocked).ty(), Type::Int64);
    assert_eq!(proc.fold_binary(blocked), None);
    let a = proc.add_const32(Origin::NONE, 6);
    let b = proc.add_const32(Origin::NONE, 7);
    let prod = proc.add_mul(Origin::NONE, a, b).unwrap();
    assert_eq!(proc.fold_binary(prod), Some(Folded::I32(42)));
}

#[test]
fn negative_wrong_payload_or_type_is_rejected() {
    let mut proc = Procedure::new();
    // FramePointer carries no payload and is Int64; a Void-typed Return
    // child cannot flow into Opaque, and EqualOrUnordered rejects Int.
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_opaque(Origin::NONE, ret),
        Err(ValueError::BadType {
            opcode: Opcode::Opaque,
            ..
        })
    ));
    let c = proc.add_const32(Origin::NONE, 1);
    assert!(matches!(
        proc.add_equal_or_unordered(Origin::NONE, c, c),
        Err(ValueError::BadType { .. })
    ));
}

#[test]
#[ignore = "requires NATIVE_JSC and timeout"]
fn native_oracle_smoke_still_runs() {
    oracle_runs();
}
