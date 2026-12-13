// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    AbstractHeap, AbstractHeapKind, ArrayAccessFeedback, ArrayBoundsMode, ArrayMode, ArrayShape,
    ByteOffset, CallFeedback, CalleeId, ClobberSet, DfgPlan, DfgProfileData, IrOp,
    PropertyAccessFeedback, PropertyId, PropertyOffset, PrototypeChainId, SpeculatedType,
    StructureId, UseKind, build_function_ssa_graph, clobberize,
};

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

#[test]
fn abstract_heap_four_level_lattice_subsumption_and_overlap_symmetry() {
    let px = AbstractHeap::named_property(PropertyId(1));
    let py = AbstractHeap::named_property(PropertyId(2));
    let s0 = AbstractHeap::stack_slot(-1);
    let s1 = AbstractHeap::stack_slot(-2);
    let i32_arr = AbstractHeap::INDEXED_INT32_PROPERTIES;
    let dbl_arr = AbstractHeap::INDEXED_DOUBLE_PROPERTIES;
    let cont_arr = AbstractHeap::INDEXED_CONTIGUOUS_PROPERTIES;

    let all = [
        AbstractHeap::WORLD,
        AbstractHeap::HEAP,
        AbstractHeap::STACK,
        AbstractHeap::SIDE_STATE,
        AbstractHeap::JSCELL_STRUCTURE_ID,
        AbstractHeap::JSCELL_INDEXING_TYPE,
        AbstractHeap::BUTTERFLY_PUBLIC_LENGTH,
        AbstractHeap::NAMED_PROPERTIES,
        px,
        py,
        AbstractHeap::INDEXED_PROPERTIES,
        i32_arr,
        dbl_arr,
        cont_arr,
        s0,
        s1,
    ];

    // Symmetry and reflexivity of overlaps across all pairs.
    for &a in &all {
        assert!(a.overlaps(a), "reflexive overlap failed for {a:?}");
        assert!(
            AbstractHeap::WORLD.is_supertype_of(a),
            "World must subsume {a:?}"
        );
        for &b in &all {
            assert_eq!(
                a.overlaps(b),
                b.overlaps(a),
                "overlap must be symmetric for {a:?} and {b:?}"
            );
        }
    }

    // Heap subsumes all concrete heap kinds, NOT Stack or SideState.
    assert!(AbstractHeap::HEAP.is_supertype_of(px));
    assert!(AbstractHeap::HEAP.is_supertype_of(i32_arr));
    assert!(AbstractHeap::HEAP.is_supertype_of(AbstractHeap::JSCELL_STRUCTURE_ID));
    assert!(!AbstractHeap::HEAP.overlaps(AbstractHeap::STACK));
    assert!(!AbstractHeap::HEAP.overlaps(s0));
    assert!(!AbstractHeap::HEAP.overlaps(AbstractHeap::SIDE_STATE));

    // Named property keys are disjoint from each other, from structure IDs, and from indexed storage.
    assert!(AbstractHeap::NAMED_PROPERTIES.is_supertype_of(px));
    assert!(!px.overlaps(py));
    assert!(!px.overlaps(AbstractHeap::JSCELL_STRUCTURE_ID));
    assert!(!px.overlaps(AbstractHeap::INDEXED_PROPERTIES));
    assert!(!px.overlaps(i32_arr));

    // IndexedProperties(Top) subsumes concrete typed/contiguous indexed storage; concrete kinds are disjoint.
    assert!(AbstractHeap::INDEXED_PROPERTIES.is_supertype_of(i32_arr));
    assert!(AbstractHeap::INDEXED_PROPERTIES.is_supertype_of(dbl_arr));
    assert!(AbstractHeap::INDEXED_PROPERTIES.is_supertype_of(cont_arr));
    assert!(!i32_arr.overlaps(dbl_arr));
    assert!(!i32_arr.overlaps(cont_arr));
    assert!(!dbl_arr.overlaps(cont_arr));

    // Stack(Top) subsumes concrete stack slots; distinct stack slots are disjoint.
    assert!(AbstractHeap::STACK.is_supertype_of(s0));
    assert!(!s0.overlaps(s1));
    assert!(!s0.overlaps(AbstractHeap::SIDE_STATE));
    assert_eq!(
        AbstractHeap::exact(AbstractHeapKind::World, 7),
        AbstractHeap::WORLD
    );
}

#[test]
fn clobber_set_minimality_and_aliasing_conflict_queries() {
    let px = PropertyId(10);
    let py = PropertyId(20);

    // Non-transitioning store to `x`: writes NamedProperties(x) only.
    let mut store_x = ClobberSet::pure();
    store_x.add_write(AbstractHeap::named_property(px));
    assert!(store_x.clobbers_named_property(px));
    assert!(!store_x.clobbers_named_property(py));
    assert!(!store_x.clobbers_structure());
    assert!(!store_x.clobbers_indexed());
    assert!(!store_x.writes_world());

    // Load of `y`: reads NamedProperties(y) only -> disjoint from store_x!
    let mut load_y = ClobberSet::pure();
    load_y.add_read(AbstractHeap::named_property(py));
    assert!(!store_x.conflicts_with(&load_y));

    // Load of `x`: reads NamedProperties(x) -> conflicts with store_x (RAW)!
    let mut load_x = ClobberSet::pure();
    load_x.add_read(AbstractHeap::named_property(px));
    assert!(store_x.conflicts_with(&load_x));

    // World clobber absorbs narrower entries and conflicts with everything.
    let mut call_set = ClobberSet::pure();
    call_set.add_write(AbstractHeap::named_property(px));
    call_set.clobber_world();
    assert_eq!(call_set.writes(), &[AbstractHeap::WORLD]);
    assert!(call_set.writes_world());
    assert!(call_set.clobbers_structure());
    assert!(call_set.clobbers_named_property(py));
    assert!(call_set.clobbers_indexed());
    assert!(call_set.clobbers_public_length());
    assert!(call_set.conflicts_with(&load_y));
}

#[test]
fn array_mode_and_profile_data_defaults_stay_conservative() {
    let generic = ArrayMode::generic();
    assert!(!generic.is_dense());
    assert!(!generic.is_in_bounds());
    assert_eq!(generic.indexed_heap(), AbstractHeap::WORLD);
    assert_eq!(generic.store_value_use_kind(), UseKind::Untyped);

    let i32_mode = ArrayMode::dense_int32_in_bounds();
    assert!(i32_mode.is_dense());
    assert!(i32_mode.is_in_bounds());
    assert!(i32_mode.hole_check_required);
    assert_eq!(
        i32_mode.indexed_heap(),
        AbstractHeap::INDEXED_INT32_PROPERTIES
    );
    assert_eq!(i32_mode.store_value_use_kind(), UseKind::Int32);
    assert_eq!(
        i32_mode.load_prediction().bits(),
        SpeculatedType::INT32_ONLY
    );

    let sane = i32_mode.with_sane_chain();
    assert_eq!(sane.bounds, ArrayBoundsMode::InBoundsSaneChain);
    assert!(!sane.hole_check_required);
    assert_eq!(
        sane.load_prediction().bits(),
        SpeculatedType::INT32_ONLY | SpeculatedType::OTHER
    );

    let to_hole = ArrayMode::dense_double_in_bounds().with_to_hole();
    assert_eq!(to_hole.shape, ArrayShape::Double);
    assert_eq!(to_hole.bounds, ArrayBoundsMode::ToHole);
    assert_eq!(to_hole.store_value_use_kind(), UseKind::DoubleRep);

    let mut profiles = DfgProfileData::empty();
    assert!(profiles.is_empty());
    profiles.insert_property(
        ByteOffset(4),
        PropertyAccessFeedback::StructureLoad {
            structure: StructureId(1),
            offset: PropertyOffset(0),
            prototype_chain: Some(PrototypeChainId(1)),
            watchpoint_valid: true,
            result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
        },
    );
    profiles.insert_array(
        ByteOffset(10),
        ArrayAccessFeedback::Dense {
            mode: i32_mode,
            result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
        },
    );
    profiles.insert_call(
        ByteOffset(16),
        CallFeedback::Monomorphic {
            callee: CalleeId(7),
            expected_argc: Some(2),
            result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
        },
    );
    assert!(!profiles.is_empty());
}

#[test]
fn clobberize_distinguishes_unspecialized_value_add_from_specialized_arith_add() {
    let prog = compile_script("function f(a, b) { return a + b; } f(1, 2);");
    prog.execute_value(10_000).unwrap();
    let mut graph = build_function_ssa_graph(&prog, 0).unwrap();

    // Before fixup: ValueAdd clobbers World (could invoke valueOf/toString).
    let add_id = graph
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::ValueAdd(_, _)))
        .expect("ValueAdd before fixup")
        .id;
    assert!(clobberize(&graph, add_id).writes_world());

    // After DfgPlan fixup: ArithAdd(Int32, Int32) has pure clobber set (no heap writes).
    DfgPlan::default().run(&mut graph).unwrap();
    assert!(matches!(graph.node(add_id).op, IrOp::ArithAdd(_, _)));
    assert!(clobberize(&graph, add_id).is_pure());
}
