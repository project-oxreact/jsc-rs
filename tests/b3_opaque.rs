// SPDX-License-Identifier: BSD-3-Clause
//! Focused structural tests for B3 Opaque values: construction,
//! operand/result typing, origin preservation, and the prohibition on
//! looking through Opaque during constant folding (a constant child
//! must NOT fold). No native oracle is needed: Opaque defines no
//! constant semantics by design.
use jsc_rs::b3::Opcode;
use jsc_rs::b3::{Folded, Origin, Procedure, Type, ValueError};

#[test]
fn opaque_keeps_child_type_and_origin_and_never_folds() {
    let mut proc = Procedure::new();
    for (v, ty) in [
        (proc.add_const32(Origin::bytecode(3300), -7), Type::Int32),
        (
            proc.add_const64(Origin::bytecode(3301), i64::MAX),
            Type::Int64,
        ),
        (
            proc.add_const_double(Origin::bytecode(3302), -0.0),
            Type::Double,
        ),
        (
            proc.add_const_float(Origin::bytecode(3303), f32::NAN),
            Type::Float,
        ),
    ] {
        let id = proc.add_opaque(Origin::bytecode(3304), v).unwrap();
        let node = proc.value(id);
        assert_eq!(node.opcode(), Opcode::Opaque);
        assert_eq!(node.ty(), ty);
        assert_eq!(node.num_children(), 1);
        assert_eq!(node.origin().bytecode_index(), Some(3404 - 100));
        assert!(node.is_opaque());
        // The whole point: no fold may look through Opaque, even with a
        // constant child.
        assert_eq!(proc.fold_binary(id), None);
    }
}

#[test]
fn opaque_rejects_void_child() {
    let mut proc = Procedure::new();
    let ret = proc.add_return(Origin::NONE, None).unwrap();
    assert!(matches!(
        proc.add_opaque(Origin::NONE, ret),
        Err(ValueError::BadType {
            opcode: Opcode::Opaque,
            ..
        })
    ));
}

#[test]
fn identity_contrast_folds_but_opaque_does_not() {
    let mut proc = Procedure::new();
    let c = proc.add_const32(Origin::NONE, 9);
    let id_id = proc.add_identity(Origin::NONE, c).unwrap();
    let id_op = proc.add_opaque(Origin::NONE, c).unwrap();
    assert_eq!(
        proc.fold_binary(id_id),
        Some(Folded::I32(9)),
        "Identity folds through"
    );
    assert_eq!(proc.fold_binary(id_op), None, "Opaque never folds through");
}
