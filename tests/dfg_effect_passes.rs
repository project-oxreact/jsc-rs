// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    ArrayAccessFeedback, ArrayMode, ByteOffset, CallFeedback, CalleeId, ConstantValue, DfgPlan,
    DfgProfileData, ExitKind, ExitProfile, IrOp, PropertyAccessFeedback, PropertyOffset,
    PrototypeChainId, SpeculatedType, StructureId, build_function_ssa_graph, validate_ssa_graph,
};

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

/// Find bytecode offsets of all alive `GetById` / `PutById` nodes for `prop_name`.
fn prop_offsets(graph: &jsc_rs::dfg::SsaGraph, prop_name: &str) -> Vec<(ByteOffset, bool)> {
    graph
        .nodes
        .iter()
        .filter_map(|n| {
            if !n.alive {
                return None;
            }
            match &n.op {
                IrOp::GetById { property, .. }
                    if graph.property_name(*property) == Some(prop_name) =>
                {
                    Some((n.origin.semantic, false))
                }
                IrOp::PutById { property, .. }
                    if graph.property_name(*property) == Some(prop_name) =>
                {
                    Some((n.origin.semantic, true))
                }
                _ => None,
            }
        })
        .collect()
}

#[test]
fn structure_guard_elimination_and_disjoint_store_to_load_folding() {
    // `o.x = 10; o.y = 20; return o.x + o.y;`
    // With monomorphic structure profiles (no transition):
    // - 4 accesses on `o` initially emit 4 CheckStructure guards -> 3 redundant guards eliminated!
    // - `o.y = 20` writes NamedProperties(y), disjoint from NamedProperties(x) -> BOTH loads forward!
    // - Constant folding collapses `10 + 20` to `30`, while keeping BOTH `PutByOffset` stores alive!
    let prog = compile_script("function f(o) { o.x = 10; o.y = 20; return o.x + o.y; }");
    let mut graph = build_function_ssa_graph(&prog, 0).unwrap();

    let mut profiles = DfgProfileData::empty();
    let s1 = StructureId(1);
    for (off, is_put) in prop_offsets(&graph, "x") {
        if is_put {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureStore {
                    structure: s1,
                    offset: PropertyOffset(0),
                    transition_to: None,
                    prototype_chain: Some(PrototypeChainId(1)),
                    watchpoint_valid: true,
                },
            );
        } else {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureLoad {
                    structure: s1,
                    offset: PropertyOffset(0),
                    prototype_chain: Some(PrototypeChainId(1)),
                    watchpoint_valid: true,
                    result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                },
            );
        }
    }
    for (off, is_put) in prop_offsets(&graph, "y") {
        if is_put {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureStore {
                    structure: s1,
                    offset: PropertyOffset(1),
                    transition_to: None,
                    prototype_chain: Some(PrototypeChainId(1)),
                    watchpoint_valid: true,
                },
            );
        } else {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureLoad {
                    structure: s1,
                    offset: PropertyOffset(1),
                    prototype_chain: Some(PrototypeChainId(1)),
                    watchpoint_valid: true,
                    result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                },
            );
        }
    }

    let report = DfgPlan::with_profiles(profiles, ExitProfile::empty())
        .run(&mut graph)
        .unwrap();
    validate_ssa_graph(&graph).unwrap();

    assert!(
        report.guards_eliminated >= 3,
        "expected >= 3 redundant CheckStructure guards eliminated, got {}",
        report.guards_eliminated
    );
    assert!(
        report.loads_forwarded >= 2,
        "expected both o.x and o.y loads forwarded, got {}",
        report.loads_forwarded
    );

    let check_count = graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::CheckStructure { .. }))
        .count();
    assert_eq!(
        check_count, 1,
        "only 1 dominating CheckStructure should remain"
    );

    let put_count = graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::PutByOffset { .. }))
        .count();
    assert_eq!(
        put_count, 2,
        "DCE must preserve both PutByOffset side effects"
    );

    // Return value folded to constant 30!
    let ret_val = graph
        .nodes
        .iter()
        .find_map(|n| match &n.op {
            IrOp::Return(e) if n.alive => Some(e.node),
            _ => None,
        })
        .unwrap();
    assert!(
        matches!(
            graph.node(ret_val).op,
            IrOp::JSConstant(ConstantValue::Int32(30))
        ),
        "expected return value folded to 30, got {:?}",
        graph.node(ret_val).op
    );
}

#[test]
fn aliased_same_property_store_blocks_load_forwarding() {
    // `a.x = 10; b.x = 20; return a.x;`
    // `a` and `b` MAY alias the same JS object! So `b.x = 20` MUST clobber `NamedProperties(x)`
    // across all bases, preventing `a.x` from forwarding to `10`!
    let prog = compile_script("function f(a, b) { a.x = 10; b.x = 20; return a.x; }");
    let mut graph = build_function_ssa_graph(&prog, 0).unwrap();

    let mut profiles = DfgProfileData::empty();
    let s1 = StructureId(1);
    for (off, is_put) in prop_offsets(&graph, "x") {
        if is_put {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureStore {
                    structure: s1,
                    offset: PropertyOffset(0),
                    transition_to: None,
                    prototype_chain: None,
                    watchpoint_valid: true,
                },
            );
        } else {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureLoad {
                    structure: s1,
                    offset: PropertyOffset(0),
                    prototype_chain: None,
                    watchpoint_valid: true,
                    result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                },
            );
        }
    }

    let report = DfgPlan::with_profiles(profiles, ExitProfile::empty())
        .run(&mut graph)
        .unwrap();
    validate_ssa_graph(&graph).unwrap();
    assert_eq!(
        report.loads_forwarded, 0,
        "aliased b.x store must block forwarding of a.x"
    );
    let get_count = graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::GetByOffset { .. }))
        .count();
    assert_eq!(get_count, 1, "GetByOffset for a.x must remain live");
}

#[test]
fn call_clobbers_world_and_blocks_load_forwarding_and_structure_guard_reuse() {
    // `o.x = 1; fn(o); return o.x;`
    // Even a monomorphic Call clobbers World: it can mutate `o.x` OR transition `o`'s structure!
    // Therefore the second CheckStructure and GetByOffset MUST survive.
    let prog = compile_script("function f(o, fn) { o.x = 1; fn(o); return o.x; }");
    let mut graph = build_function_ssa_graph(&prog, 0).unwrap();

    let mut profiles = DfgProfileData::empty();
    let s1 = StructureId(1);
    for (off, is_put) in prop_offsets(&graph, "x") {
        if is_put {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureStore {
                    structure: s1,
                    offset: PropertyOffset(0),
                    transition_to: None,
                    prototype_chain: None,
                    watchpoint_valid: true,
                },
            );
        } else {
            profiles.insert_property(
                off,
                PropertyAccessFeedback::StructureLoad {
                    structure: s1,
                    offset: PropertyOffset(0),
                    prototype_chain: None,
                    watchpoint_valid: true,
                    result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                },
            );
        }
    }
    for n in &graph.nodes {
        if n.alive && matches!(n.op, IrOp::Call { .. }) {
            profiles.insert_call(
                n.origin.semantic,
                CallFeedback::Monomorphic {
                    callee: CalleeId(7),
                    expected_argc: Some(1),
                    result_prediction: SpeculatedType::from_bits(SpeculatedType::OTHER),
                },
            );
        }
    }

    let report = DfgPlan::with_profiles(profiles, ExitProfile::empty())
        .run(&mut graph)
        .unwrap();
    validate_ssa_graph(&graph).unwrap();

    assert_eq!(report.loads_forwarded, 0, "call must block load forwarding");
    let check_structs = graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::CheckStructure { .. }))
        .count();
    assert_eq!(
        check_structs, 2,
        "CheckStructure after Call cannot be eliminated because Call clobbers JSCellStructureId"
    );
    let check_fn = graph
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::CheckFunction { .. }))
        .count();
    assert_eq!(
        check_fn, 1,
        "monomorphic Call must emit CheckFunction guard"
    );
}

#[test]
fn dense_array_access_eliminates_duplicate_guards_and_respects_exit_profile() {
    let prog = compile_script("function f(a) { return a[0] + a[0]; }");
    let mut graph = build_function_ssa_graph(&prog, 0).unwrap();

    let mut profiles = DfgProfileData::empty();
    let by_val_offsets: Vec<ByteOffset> = graph
        .nodes
        .iter()
        .filter_map(|n| {
            (n.alive && matches!(n.op, IrOp::GetByVal { .. })).then_some(n.origin.semantic)
        })
        .collect();
    assert_eq!(by_val_offsets.len(), 2);
    for &off in &by_val_offsets {
        profiles.insert_array(
            off,
            ArrayAccessFeedback::Dense {
                mode: ArrayMode::dense_int32_in_bounds(),
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            },
        );
    }

    // 1. Without exits: both specialize to dense Int32; second CheckArray, GetArrayLength,
    //    CheckInBounds, and GetByVal are eliminated/forwarded!
    let mut g_fast = graph.clone();
    let report = DfgPlan::with_profiles(profiles.clone(), ExitProfile::empty())
        .run(&mut g_fast)
        .unwrap();
    validate_ssa_graph(&g_fast).unwrap();
    assert!(
        report.guards_eliminated >= 2,
        "expected redundant CheckArray + CheckInBounds eliminated, got {}",
        report.guards_eliminated
    );
    assert!(
        report.loads_forwarded >= 2,
        "expected redundant GetArrayLength + GetByVal forwarded, got {}",
        report.loads_forwarded
    );
    let check_arrays = g_fast
        .nodes
        .iter()
        .filter(|n| n.alive && matches!(n.op, IrOp::CheckArray { .. }))
        .count();
    assert_eq!(check_arrays, 1);

    // 2. With OutOfBounds exit recorded on site 0: site 0 MUST remain conservative generic!
    let mut exits = ExitProfile::empty();
    exits.record(by_val_offsets[0], ExitKind::OutOfBounds);
    DfgPlan::with_profiles(profiles, exits)
        .run(&mut graph)
        .unwrap();
    validate_ssa_graph(&graph).unwrap();
    let site0 = graph
        .nodes
        .iter()
        .find(|n| {
            n.alive
                && n.origin.semantic == by_val_offsets[0]
                && matches!(n.op, IrOp::GetByVal { .. })
        })
        .expect("site 0 GetByVal alive");
    match site0.op {
        IrOp::GetByVal { array_mode, .. } => {
            assert!(
                !array_mode.is_dense(),
                "OutOfBounds exit must disable dense InBounds specialization"
            );
        }
        _ => unreachable!(),
    }
}

#[test]
fn dce_eliminates_dead_pure_get_by_offset_while_preserving_check_structure_guard() {
    // `let unused = o.x; return 42;`
    // With monomorphic StructureLoad, `GetByOffset` is pure and unused -> DCE'd,
    // while `CheckStructure` stays alive because it may exit!
    let prog = compile_script("function f(o) { let unused = o.x; return 42; }");
    let mut graph = build_function_ssa_graph(&prog, 0).unwrap();

    let mut profiles = DfgProfileData::empty();
    for (off, _) in prop_offsets(&graph, "x") {
        profiles.insert_property(
            off,
            PropertyAccessFeedback::StructureLoad {
                structure: StructureId(5),
                offset: PropertyOffset(0),
                prototype_chain: None,
                watchpoint_valid: true,
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            },
        );
    }

    DfgPlan::with_profiles(profiles, ExitProfile::empty())
        .run(&mut graph)
        .unwrap();
    validate_ssa_graph(&graph).unwrap();

    assert!(
        !graph
            .nodes
            .iter()
            .any(|n| n.alive && matches!(n.op, IrOp::GetByOffset { .. })),
        "dead pure GetByOffset should be eliminated by DCE"
    );
    assert!(
        graph
            .nodes
            .iter()
            .any(|n| n.alive && matches!(n.op, IrOp::CheckStructure { .. })),
        "CheckStructure guard must survive DCE"
    );
}
