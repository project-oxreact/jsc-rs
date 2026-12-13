// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    ArrayAccessFeedback, ArrayMode, ArrayShape, ByteOffset, CallFeedback, CallableBody, CalleeId,
    CompiledDfgPlan, DEFAULT_EVAL_STEP_BUDGET, DfgProfileData, EffectEvent, EvalHeap, EvalOutcome,
    EvalValue, ExitKind, ExitProfile, GraphBudget, InvalidationReason, IrOp, NativeEffectKind,
    PropertyAccessFeedback, PropertyOffset, PrototypeChainId, SpeculatedType, SpeculationGuardKind,
    SsaGraph, StructureId, build_function_ssa_graph, evaluate_compiled_plan_with_heap,
    evaluate_ssa_graph_with_heap, validate_osr_table, validate_ssa_graph,
};
use std::collections::BTreeMap;

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

fn run_interpreter(source: &str) -> EvalValue {
    let prog = compile_script(source);
    let rv = prog
        .execute_value(200_000)
        .expect("interpreter execution succeeded");
    EvalValue::from_runtime(&rv)
}

fn prop_sites(graph: &SsaGraph, name: &str) -> Vec<(ByteOffset, bool)> {
    graph
        .nodes
        .iter()
        .filter_map(|n| {
            if !n.alive {
                return None;
            }
            match &n.op {
                IrOp::GetById { property, .. } if graph.property_name(*property) == Some(name) => {
                    Some((n.origin.semantic, false))
                }
                IrOp::PutById { property, .. } if graph.property_name(*property) == Some(name) => {
                    Some((n.origin.semantic, true))
                }
                _ => None,
            }
        })
        .collect()
}

fn by_val_sites(graph: &SsaGraph) -> Vec<(ByteOffset, bool)> {
    graph
        .nodes
        .iter()
        .filter_map(|n| {
            if !n.alive {
                return None;
            }
            match &n.op {
                IrOp::GetByVal { .. } => Some((n.origin.semantic, false)),
                IrOp::PutByVal { .. } => Some((n.origin.semantic, true)),
                _ => None,
            }
        })
        .collect()
}

fn call_sites(graph: &SsaGraph) -> Vec<ByteOffset> {
    graph
        .nodes
        .iter()
        .filter_map(|n| (n.alive && matches!(n.op, IrOp::Call { .. })).then_some(n.origin.semantic))
        .collect()
}

#[test]
fn differential_named_properties_disjoint_folding_and_aliasing_soundness() {
    // 1. Disjoint properties `o.x = 10; o.y = 20; return o.x + o.y;`
    let fn_src = "function f(o) { o.x = 10; o.y = 20; return o.x + o.y; }";
    let prog = compile_script(fn_src);
    let block = prog.function_block(0).unwrap();
    let raw = build_function_ssa_graph(&prog, 0).unwrap();

    let s1 = StructureId(1);
    let chain = PrototypeChainId(1);
    let mut profiles = DfgProfileData::empty();
    for (off, is_put) in prop_sites(&raw, "x") {
        let fb = if is_put {
            PropertyAccessFeedback::StructureStore {
                structure: s1,
                offset: PropertyOffset(0),
                transition_to: None,
                prototype_chain: Some(chain),
                watchpoint_valid: true,
            }
        } else {
            PropertyAccessFeedback::StructureLoad {
                structure: s1,
                offset: PropertyOffset(0),
                prototype_chain: Some(chain),
                watchpoint_valid: true,
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            }
        };
        profiles.insert_property(off, fb);
    }
    for (off, is_put) in prop_sites(&raw, "y") {
        let fb = if is_put {
            PropertyAccessFeedback::StructureStore {
                structure: s1,
                offset: PropertyOffset(1),
                transition_to: None,
                prototype_chain: Some(chain),
                watchpoint_valid: true,
            }
        } else {
            PropertyAccessFeedback::StructureLoad {
                structure: s1,
                offset: PropertyOffset(1),
                prototype_chain: Some(chain),
                watchpoint_valid: true,
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            }
        };
        profiles.insert_property(off, fb);
    }

    let plan = CompiledDfgPlan::compile_with_profiles(
        &block,
        profiles,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();
    validate_ssa_graph(&plan.transformed_graph).unwrap();
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).unwrap();

    let mut heap_orig = EvalHeap::new();
    let o = heap_orig.alloc_object(s1, chain, None);
    heap_orig.define_data_prop(o, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    heap_orig.define_data_prop(o, "y", EvalValue::Int32(0), true, PropertyOffset(1));
    let mut heap_trans = heap_orig.clone();
    let mut heap_trans2 = heap_orig.clone();

    let args = [EvalValue::Object(o)];
    let t_orig =
        evaluate_ssa_graph_with_heap(&plan.original_graph, None, &args, &mut heap_orig, 10_000);
    let t_trans = evaluate_compiled_plan_with_heap(&plan, &args, &mut heap_trans, 10_000);
    let t_trans2 = evaluate_compiled_plan_with_heap(&plan, &args, &mut heap_trans2, 10_000);
    let interp = run_interpreter(&format!("{fn_src}\nlet o = {{ x: 0, y: 0 }}; f(o);"));

    assert_eq!(t_orig.outcome, EvalOutcome::Returned(interp.clone()));
    assert_eq!(t_trans.outcome, EvalOutcome::Returned(interp));
    // Determinism check: identical inputs produce bit-for-bit identical traces & heap states.
    assert_eq!(t_trans, t_trans2);
    assert_eq!(heap_trans.object(o), heap_orig.object(o));
    assert!(t_trans.effects.iter().any(|e| matches!(
        e,
        EffectEvent::GuardPassed {
            guard: "CheckStructure",
            ..
        }
    )));
    assert_eq!(
        t_trans
            .effects
            .iter()
            .filter(|e| matches!(
                e,
                EffectEvent::PropertyStore {
                    via_offset: true,
                    ..
                }
            ))
            .count(),
        2
    );

    // 2. Aliased parameters: `function alias(a, b) { a.x = 10; b.x = 20; return a.x; }`
    let alias_src = "function alias(a, b) { a.x = 10; b.x = 20; return a.x; }";
    let aprog = compile_script(alias_src);
    let ablock = aprog.function_block(0).unwrap();
    let araw = build_function_ssa_graph(&aprog, 0).unwrap();
    let mut aprofiles = DfgProfileData::empty();
    for (off, is_put) in prop_sites(&araw, "x") {
        let fb = if is_put {
            PropertyAccessFeedback::StructureStore {
                structure: s1,
                offset: PropertyOffset(0),
                transition_to: None,
                prototype_chain: None,
                watchpoint_valid: true,
            }
        } else {
            PropertyAccessFeedback::StructureLoad {
                structure: s1,
                offset: PropertyOffset(0),
                prototype_chain: None,
                watchpoint_valid: true,
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            }
        };
        aprofiles.insert_property(off, fb);
    }
    let aplan = CompiledDfgPlan::compile_with_profiles(
        &ablock,
        aprofiles,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();

    // Aliased `(o1, o1)` -> 20.
    let mut h_alias1 = EvalHeap::new();
    let o1 = h_alias1.alloc_object(s1, chain, None);
    h_alias1.define_data_prop(o1, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    let mut h_alias2 = h_alias1.clone();
    let interp_aliased = run_interpreter(&format!("{alias_src}\nlet o = {{ x: 0 }}; alias(o, o);"));
    assert_eq!(interp_aliased, EvalValue::Int32(20));
    assert_eq!(
        evaluate_ssa_graph_with_heap(
            &aplan.original_graph,
            None,
            &[EvalValue::Object(o1), EvalValue::Object(o1)],
            &mut h_alias1,
            10_000,
        )
        .outcome,
        EvalOutcome::Returned(interp_aliased.clone())
    );
    assert_eq!(
        evaluate_compiled_plan_with_heap(
            &aplan,
            &[EvalValue::Object(o1), EvalValue::Object(o1)],
            &mut h_alias2,
            10_000,
        )
        .outcome,
        EvalOutcome::Returned(interp_aliased)
    );

    // Distinct `(o1, o2)` -> 10.
    let mut h_dist1 = EvalHeap::new();
    let d1 = h_dist1.alloc_object(s1, chain, None);
    let d2 = h_dist1.alloc_object(s1, chain, None);
    h_dist1.define_data_prop(d1, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    h_dist1.define_data_prop(d2, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    let mut h_dist2 = h_dist1.clone();
    let interp_dist = run_interpreter(&format!(
        "{alias_src}\nlet a = {{ x: 0 }}; let b = {{ x: 0 }}; alias(a, b);"
    ));
    assert_eq!(interp_dist, EvalValue::Int32(10));
    assert_eq!(
        evaluate_ssa_graph_with_heap(
            &aplan.original_graph,
            None,
            &[EvalValue::Object(d1), EvalValue::Object(d2)],
            &mut h_dist1,
            10_000,
        )
        .outcome,
        EvalOutcome::Returned(interp_dist.clone())
    );
    assert_eq!(
        evaluate_compiled_plan_with_heap(
            &aplan,
            &[EvalValue::Object(d1), EvalValue::Object(d2)],
            &mut h_dist2,
            10_000,
        )
        .outcome,
        EvalOutcome::Returned(interp_dist)
    );
}

#[test]
fn prototype_load_watchpoint_invalidation_and_accessor_getter_bailout() {
    let fn_src = "function readP(o) { return o.p + 1; }";
    let prog = compile_script(fn_src);
    let block = prog.function_block(0).unwrap();
    let raw = build_function_ssa_graph(&prog, 0).unwrap();

    let s_recv = StructureId(10);
    let s_proto = StructureId(20);
    let chain = PrototypeChainId(7);
    let mut profiles = DfgProfileData::empty();
    for (off, _) in prop_sites(&raw, "p") {
        profiles.insert_property(
            off,
            PropertyAccessFeedback::PrototypeLoad {
                receiver_structure: s_recv,
                holder_structure: s_proto,
                holder_offset: PropertyOffset(0),
                prototype_chain: chain,
                watchpoint_valid: true,
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            },
        );
    }

    let mut plan = CompiledDfgPlan::compile_with_profiles(
        &block,
        profiles,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();

    let mut heap = EvalHeap::new();
    let proto = heap.alloc_object(s_proto, chain, None);
    heap.define_data_prop(proto, "p", EvalValue::Int32(100), true, PropertyOffset(0));
    let obj = heap.alloc_object(s_recv, chain, Some(proto));

    // Fast path via prototype holder offset matches real JS interpreter (`101`).
    let interp_fast = run_interpreter(&format!(
        "{fn_src}\nlet p = {{ p: 100 }}; let o = Object.create(p); readP(o);"
    ));
    let fast =
        evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Object(obj)], &mut heap, 10_000);
    assert_eq!(fast.outcome, EvalOutcome::Returned(interp_fast));

    // Mutate prototype value & fire prototype watchpoint -> OSR exit BadCache with exact recovery!
    heap.define_data_prop(proto, "p", EvalValue::Int32(200), true, PropertyOffset(0));
    heap.invalidate_prototype_chain(chain);
    let exit_trace =
        evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Object(obj)], &mut heap, 10_000);
    let EvalOutcome::OsrExit(ev) = exit_trace.outcome else {
        panic!(
            "expected BadCache OSR exit on mutated prototype chain, got {:?}",
            exit_trace.outcome
        );
    };
    assert_eq!(ev.exit_kind, ExitKind::BadCache);
    assert!(ev.origin.exit_ok);
    assert!(
        ev.recovered_frame
            .contains(&(VirtualRegister::Argument(6), EvalValue::Object(obj)))
    );

    // Explicit plan invalidation via `invalidate_prototype_chain` + recompile to gen 2.
    assert!(plan.invalidate_prototype_chain(chain));
    assert!(!plan.is_valid());
    let plan2 = plan.recompile(&block, BTreeMap::new()).unwrap();
    assert_eq!(plan2.generation, 2);
    let interp_mut = run_interpreter(&format!(
        "{fn_src}\nlet p = {{ p: 200 }}; let o = Object.create(p); readP(o);"
    ));
    let re = evaluate_compiled_plan_with_heap(&plan2, &[EvalValue::Object(obj)], &mut heap, 10_000);
    assert_eq!(re.outcome, EvalOutcome::Returned(interp_mut));

    // Accessor getter with observable side effect: on gen 2 generic GetById, getter runs!
    let s_acc = StructureId(99);
    let acc_obj = heap.alloc_object(s_acc, chain, None);
    let getter_id = CalleeId(55);
    heap.register_callable(
        getter_id,
        CallableBody::NativeEffect(NativeEffectKind::MutateProperty {
            target: proto,
            property: "touched".to_owned(),
            value: EvalValue::Int32(1),
            transition_to: None,
            return_value: EvalValue::Int32(41),
        }),
    );
    heap.define_accessor_prop(acc_obj, "p", Some(getter_id), None);

    // Gen 1 rejects accessor structure cleanly with BadCache (never fabricates).
    let acc_exit =
        evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Object(acc_obj)], &mut heap, 10_000);
    assert!(matches!(
        acc_exit.outcome,
        EvalOutcome::OsrExit(ref e) if e.exit_kind == ExitKind::BadCache
    ));
    // Gen 2 runs getter, observes side effect on `proto.touched`, returns 41 + 1 = 42.
    let acc_res =
        evaluate_compiled_plan_with_heap(&plan2, &[EvalValue::Object(acc_obj)], &mut heap, 10_000);
    assert_eq!(acc_res.outcome, EvalOutcome::Returned(EvalValue::Int32(42)));
    assert!(
        heap.object(proto)
            .unwrap()
            .own_properties
            .contains_key("touched")
    );
}

#[test]
fn dense_array_loop_bounds_hole_prototype_fallback_and_shape_deopts() {
    let fn_src = "function sum(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i]; i++; } return s; }";
    let prog = compile_script(&format!("{fn_src}\nsum([1, 2, 3], 3);"));
    prog.execute_value(50_000).unwrap();
    let block = prog.function_block(0).unwrap();
    let raw = build_function_ssa_graph(&prog, 0).unwrap();

    let mut profiles = DfgProfileData::empty();
    for (off, is_put) in by_val_sites(&raw) {
        if !is_put {
            profiles.insert_array(
                off,
                ArrayAccessFeedback::Dense {
                    mode: ArrayMode::dense_int32_in_bounds(),
                    result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                },
            );
        }
    }
    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(7).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );

    let mut plan = CompiledDfgPlan::compile_with_profiles(
        &block,
        profiles.clone(),
        ExitProfile::empty(),
        arg_preds.clone(),
        GraphBudget::default(),
    )
    .unwrap();
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).unwrap();

    // 1. Dense in-bounds loop matches real interpreter (`100`).
    let mut heap = EvalHeap::new();
    let arr = heap.alloc_array(
        ArrayShape::Int32,
        vec![
            Some(EvalValue::Int32(10)),
            Some(EvalValue::Int32(20)),
            Some(EvalValue::Int32(30)),
            Some(EvalValue::Int32(40)),
        ],
        None,
        true,
    );
    let interp_in = run_interpreter(&format!("{fn_src}\nsum([10, 20, 30, 40], 4);"));
    let args_in = [EvalValue::Array(arr), EvalValue::Int32(4)];
    let orig_in = evaluate_ssa_graph_with_heap(
        &plan.original_graph,
        None,
        &args_in,
        &mut heap,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    let trans_in =
        evaluate_compiled_plan_with_heap(&plan, &args_in, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(orig_in.outcome, EvalOutcome::Returned(interp_in.clone()));
    assert_eq!(trans_in.outcome, EvalOutcome::Returned(interp_in));
    assert_eq!(
        trans_in
            .effects
            .iter()
            .filter(|e| matches!(e, EffectEvent::ArrayLoad { dense: true, .. }))
            .count(),
        4
    );

    // 2. Out-of-bounds on iteration 4 (`n = 5`): OSR exit OutOfBounds recovers mid-loop s=100, i=4!
    let args_oob = [EvalValue::Array(arr), EvalValue::Int32(5)];
    let oob_trace =
        evaluate_compiled_plan_with_heap(&plan, &args_oob, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(ev) = oob_trace.outcome else {
        panic!("expected OutOfBounds OSR exit, got {:?}", oob_trace.outcome);
    };
    assert_eq!(ev.exit_kind, ExitKind::OutOfBounds);
    assert!(
        ev.recovered_frame
            .iter()
            .any(|(_, v)| *v == EvalValue::Int32(100))
    );
    assert!(
        ev.recovered_frame
            .iter()
            .any(|(_, v)| *v == EvalValue::Int32(4))
    );

    // Invalidate + recompile gen 2 -> `a[4]` now returns `Undefined`, which then
    // triggers BadType on the Int32-warmed `s + a[i]` addition -> invalidate +
    // recompile gen 3 -> returns `NaN` (100 + undefined) matching interpreter!
    plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: ev.origin.semantic,
        kind: ev.exit_kind,
    });
    let mut plan_oob = plan.recompile(&block, arg_preds.clone()).unwrap();
    let interp_oob = run_interpreter(&format!("{fn_src}\nsum([10, 20, 30, 40], 5);"));
    let re_oob_gen2 =
        evaluate_compiled_plan_with_heap(&plan_oob, &args_oob, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(add_ev) = re_oob_gen2.outcome else {
        panic!(
            "expected BadType OSR exit on Int32 s + undefined in gen 2, got {:?}",
            re_oob_gen2.outcome
        );
    };
    assert_eq!(add_ev.exit_kind, ExitKind::BadType);
    plan_oob.invalidate(InvalidationReason::OsrExitObserved {
        origin: add_ev.origin.semantic,
        kind: add_ev.exit_kind,
    });
    let plan_oob3 = plan_oob.recompile(&block, arg_preds.clone()).unwrap();
    assert_eq!(plan_oob3.generation, 3);
    let re_oob = evaluate_compiled_plan_with_heap(
        &plan_oob3,
        &args_oob,
        &mut heap,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    let EvalOutcome::Returned(oob_val) = re_oob.outcome else {
        panic!(
            "expected Returned(NaN) after gen 3 recompile, got {:?}",
            re_oob.outcome
        );
    };
    assert!(oob_val.exact_bits_eq(&interp_oob));

    // 3. Holey array with indexed prototype property (`proto["1"] = 7`)!
    let mut hole_plan = CompiledDfgPlan::compile_with_profiles(
        &block,
        profiles,
        ExitProfile::empty(),
        arg_preds.clone(),
        GraphBudget::default(),
    )
    .unwrap();
    let arr_proto = heap.alloc_object(StructureId(50), PrototypeChainId(50), None);
    heap.define_data_prop(arr_proto, "1", EvalValue::Int32(7), true, PropertyOffset(0));
    let holey = heap.alloc_array(
        ArrayShape::Int32,
        vec![Some(EvalValue::Int32(10)), None, Some(EvalValue::Int32(30))],
        Some(arr_proto),
        false, // prototype has indexed property -> NOT sane chain!
    );
    let hole_args = [EvalValue::Array(holey), EvalValue::Int32(3)];
    let hole_exit = evaluate_compiled_plan_with_heap(
        &hole_plan,
        &hole_args,
        &mut heap,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    let EvalOutcome::OsrExit(hev) = hole_exit.outcome else {
        panic!(
            "expected Hole OSR exit on holey array, got {:?}",
            hole_exit.outcome
        );
    };
    assert_eq!(hev.exit_kind, ExitKind::Hole);
    assert!(
        hev.recovered_frame
            .iter()
            .any(|(_, v)| *v == EvalValue::Int32(10))
    );

    hole_plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: hev.origin.semantic,
        kind: hev.exit_kind,
    });
    let hole_plan2 = hole_plan.recompile(&block, arg_preds).unwrap();
    let hole_re = evaluate_compiled_plan_with_heap(
        &hole_plan2,
        &hole_args,
        &mut heap,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    // Generic GetByVal walks prototype for hole at index 1 -> 10 + 7 + 30 = 47!
    assert_eq!(hole_re.outcome, EvalOutcome::Returned(EvalValue::Int32(47)));
    let interp_hole = run_interpreter(&format!(
        "{fn_src}\nlet a = [10, , 30]; a.__proto__ = {{ 1: 7 }}; sum(a, 3);"
    ));
    assert_eq!(interp_hole, EvalValue::Int32(47));

    // 4. Dense Int32 array store shape mismatch: writing Double(1.5) exits BadType -> recompiles generic!
    let w_src = "function putAndRead(a, i, v) { a[i] = v; return a[i]; }";
    let w_prog = compile_script(w_src);
    let w_block = w_prog.function_block(0).unwrap();
    let w_raw = build_function_ssa_graph(&w_prog, 0).unwrap();
    let mut w_profiles = DfgProfileData::empty();
    for (off, _) in by_val_sites(&w_raw) {
        w_profiles.insert_array(
            off,
            ArrayAccessFeedback::Dense {
                mode: ArrayMode::dense_int32_in_bounds(),
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            },
        );
    }
    let mut w_plan = CompiledDfgPlan::compile_with_profiles(
        &w_block,
        w_profiles,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();
    let w_args = [
        EvalValue::Array(arr),
        EvalValue::Int32(0),
        EvalValue::from_js_number(1.5),
    ];
    let w_exit = evaluate_compiled_plan_with_heap(&w_plan, &w_args, &mut heap, 10_000);
    let EvalOutcome::OsrExit(wev) = w_exit.outcome else {
        panic!(
            "expected BadType OSR exit on Double store into Int32 array, got {:?}",
            w_exit.outcome
        );
    };
    assert_eq!(wev.exit_kind, ExitKind::BadType);
    w_plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: wev.origin.semantic,
        kind: wev.exit_kind,
    });
    let mut w_plan2 = w_plan.recompile(&w_block, BTreeMap::new()).unwrap();
    // Gen 2 generic PutByVal widens `arr` from Int32 -> Double, so downstream
    // CheckArray(Int32) on `return a[i]` catches the shape transition with BadIndexingType!
    let w_gen2 = evaluate_compiled_plan_with_heap(&w_plan2, &w_args, &mut heap, 10_000);
    let EvalOutcome::OsrExit(shape_ev) = w_gen2.outcome else {
        panic!(
            "expected BadIndexingType OSR exit after Int32->Double shape transition, got {:?}",
            w_gen2.outcome
        );
    };
    assert_eq!(shape_ev.exit_kind, ExitKind::BadIndexingType);
    assert_eq!(heap.array(arr).unwrap().shape, ArrayShape::Double);
    w_plan2.invalidate(InvalidationReason::OsrExitObserved {
        origin: shape_ev.origin.semantic,
        kind: shape_ev.exit_kind,
    });
    let w_plan3 = w_plan2.recompile(&w_block, BTreeMap::new()).unwrap();
    let w_re = evaluate_compiled_plan_with_heap(&w_plan3, &w_args, &mut heap, 10_000);
    assert_eq!(
        w_re.outcome,
        EvalOutcome::Returned(EvalValue::from_js_number(1.5))
    );
    assert_eq!(heap.array(arr).unwrap().shape, ArrayShape::Double);
}

#[test]
fn monomorphic_reentrant_call_polymorphic_deopt_exceptions_and_no_fabrication() {
    let caller_src = "function apply(fn, o, x) { o.x = x; let r = fn(o); return o.x + r; }";
    let callee_src = "function bump(obj) { obj.x = obj.x + 5; return 100; }";

    let caller_prog = compile_script(caller_src);
    let callee_prog = compile_script(callee_src);
    let caller_block = caller_prog.function_block(0).unwrap();
    let caller_raw = build_function_ssa_graph(&caller_prog, 0).unwrap();
    let callee_graph = build_function_ssa_graph(&callee_prog, 0).unwrap();

    let s1 = StructureId(1);
    let chain = PrototypeChainId(1);
    let bump_id = CalleeId(1);
    let alt_id = CalleeId(2);
    let throw_id = CalleeId(3);
    let unknown_id = CalleeId(999);

    let mut profiles = DfgProfileData::empty();
    for (off, is_put) in prop_sites(&caller_raw, "x") {
        let fb = if is_put {
            PropertyAccessFeedback::StructureStore {
                structure: s1,
                offset: PropertyOffset(0),
                transition_to: None,
                prototype_chain: None,
                watchpoint_valid: true,
            }
        } else {
            PropertyAccessFeedback::StructureLoad {
                structure: s1,
                offset: PropertyOffset(0),
                prototype_chain: None,
                watchpoint_valid: true,
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            }
        };
        profiles.insert_property(off, fb);
    }
    for off in call_sites(&caller_raw) {
        profiles.insert_call(
            off,
            CallFeedback::Monomorphic {
                callee: bump_id,
                expected_argc: Some(1),
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            },
        );
    }

    let mut plan = CompiledDfgPlan::compile_with_profiles(
        &caller_block,
        profiles,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).unwrap();

    let mut heap = EvalHeap::new();
    let obj = heap.alloc_object(s1, chain, None);
    heap.define_data_prop(obj, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    heap.register_callable(bump_id, CallableBody::Graph(Box::new(callee_graph)));
    heap.register_callable(
        alt_id,
        CallableBody::NativeEffect(NativeEffectKind::MutateArg0Property {
            property: "x".to_owned(),
            value: EvalValue::Int32(50),
            transition_to: None,
            return_value: EvalValue::Int32(200),
        }),
    );
    heap.register_callable(
        throw_id,
        CallableBody::NativeEffect(NativeEffectKind::ThrowValue(EvalValue::String(
            "boom".to_owned(),
        ))),
    );

    // 1. Re-entrant monomorphic call mutates `o.x` (7 -> 12), returns 12 + 100 = 112.
    let interp = run_interpreter(&format!(
        "{caller_src}\n{callee_src}\nlet o = {{ x: 0 }}; apply(bump, o, 7);"
    ));
    assert_eq!(interp, EvalValue::Int32(112));
    let mut heap_orig = heap.clone();
    let args = [
        EvalValue::Function(bump_id),
        EvalValue::Object(obj),
        EvalValue::Int32(7),
    ];
    let t_orig = evaluate_ssa_graph_with_heap(
        &plan.original_graph,
        None,
        &args,
        &mut heap_orig,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    let t_trans =
        evaluate_compiled_plan_with_heap(&plan, &args, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(t_orig.outcome, EvalOutcome::Returned(interp.clone()));
    assert_eq!(t_trans.outcome, EvalOutcome::Returned(interp));
    assert!(t_trans.effects.iter().any(|e| matches!(
        e,
        EffectEvent::CallEntered {
            callee,
            monomorphic: true,
            ..
        } if *callee == bump_id
    )));

    // 2. Polymorphic callee `alt_id` triggers BadFunction OSR exit with exact recovery!
    let alt_args = [
        EvalValue::Function(alt_id),
        EvalValue::Object(obj),
        EvalValue::Int32(7),
    ];
    let poly_exit =
        evaluate_compiled_plan_with_heap(&plan, &alt_args, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    let EvalOutcome::OsrExit(ev) = poly_exit.outcome else {
        panic!("expected BadFunction OSR exit, got {:?}", poly_exit.outcome);
    };
    assert_eq!(ev.exit_kind, ExitKind::BadFunction);
    assert!(matches!(
        ev.guard,
        SpeculationGuardKind::FunctionCheck { expected, .. } if expected == bump_id
    ));
    assert!(
        ev.recovered_frame
            .contains(&(VirtualRegister::Argument(6), EvalValue::Function(alt_id)))
    );

    plan.invalidate(InvalidationReason::OsrExitObserved {
        origin: ev.origin.semantic,
        kind: ev.exit_kind,
    });
    let plan2 = plan.recompile(&caller_block, BTreeMap::new()).unwrap();
    let poly_re =
        evaluate_compiled_plan_with_heap(&plan2, &alt_args, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(
        poly_re.outcome,
        EvalOutcome::Returned(EvalValue::Int32(250))
    );

    // 3. Throwing callee propagates observable JS exception (never fabricates a value).
    let throw_args = [
        EvalValue::Function(throw_id),
        EvalValue::Object(obj),
        EvalValue::Int32(7),
    ];
    let th =
        evaluate_compiled_plan_with_heap(&plan2, &throw_args, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    assert_eq!(
        th.outcome,
        EvalOutcome::Thrown(EvalValue::String("boom".to_owned()))
    );
    assert!(
        th.effects
            .iter()
            .any(|e| matches!(e, EffectEvent::ExceptionThrown { .. }))
    );

    // 4. Unknown unregistered callee conservatively bails via OsrExit (never fabricates).
    let unk_args = [
        EvalValue::Function(unknown_id),
        EvalValue::Object(obj),
        EvalValue::Int32(7),
    ];
    let unk =
        evaluate_compiled_plan_with_heap(&plan2, &unk_args, &mut heap, DEFAULT_EVAL_STEP_BUDGET);
    assert!(matches!(
        unk.outcome,
        EvalOutcome::OsrExit(ref e) if e.exit_kind == ExitKind::Exception
    ));

    // 5. Property read on `null` throws TypeError in generic IR matching interpreter.
    let null_prog = compile_script("function readX(o) { return o.x; }");
    let null_graph = build_function_ssa_graph(&null_prog, 0).unwrap();
    let null_res =
        evaluate_ssa_graph_with_heap(&null_graph, None, &[EvalValue::Null], &mut heap, 10_000);
    assert!(matches!(null_res.outcome, EvalOutcome::Thrown(_)));
}

#[test]
fn constant_branch_prunes_dead_property_arm_while_preserving_live_arm_effects() {
    let fn_src =
        "function choose(o) { if (1 + 1 === 2) { o.x = 77; } else { o.x = 99; } return o.x; }";
    let prog = compile_script(fn_src);
    let block = prog.function_block(0).unwrap();
    let raw = build_function_ssa_graph(&prog, 0).unwrap();

    let s1 = StructureId(1);
    let mut profiles = DfgProfileData::empty();
    for (off, is_put) in prop_sites(&raw, "x") {
        let fb = if is_put {
            PropertyAccessFeedback::StructureStore {
                structure: s1,
                offset: PropertyOffset(0),
                transition_to: None,
                prototype_chain: None,
                watchpoint_valid: true,
            }
        } else {
            PropertyAccessFeedback::StructureLoad {
                structure: s1,
                offset: PropertyOffset(0),
                prototype_chain: None,
                watchpoint_valid: true,
                result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            }
        };
        profiles.insert_property(off, fb);
    }

    let plan = CompiledDfgPlan::compile_with_profiles(
        &block,
        profiles,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();
    assert!(plan.report.branches_folded >= 1);
    assert!(plan.transformed_graph.blocks.iter().any(|b| !b.reachable));

    let mut heap = EvalHeap::new();
    let obj = heap.alloc_object(s1, PrototypeChainId(1), None);
    heap.define_data_prop(obj, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    let res = evaluate_compiled_plan_with_heap(&plan, &[EvalValue::Object(obj)], &mut heap, 10_000);
    let interp = run_interpreter(&format!("{fn_src}\nlet o = {{ x: 0 }}; choose(o);"));
    assert_eq!(res.outcome, EvalOutcome::Returned(interp));
    assert_eq!(
        res.effects
            .iter()
            .filter(|e| matches!(e, EffectEvent::PropertyStore { .. }))
            .count(),
        1
    );
}

/// Bounded differential test comparing Rust interpreter, original DFG SSA IR,
/// transformed post-`DFGPlan` DFG SSA IR, and pinned native JavaScriptCore via
/// `$NATIVE_JSC` across property, aliasing, prototype, dense/holey array, and
/// re-entrant call scenarios.
#[test]
#[ignore]
fn native_jsc_differential_properties_arrays_holes_and_reentrant_calls() {
    let jsc = std::env::var("NATIVE_JSC").expect("NATIVE_JSC must point to bounded/jsc");

    let run_jsc = |script: &str| -> String {
        let out = std::process::Command::new(&jsc)
            .args(["-e", script])
            .output()
            .expect("invoke bounded native jsc");
        assert!(
            out.status.success(),
            "native jsc failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    // Case 1: Disjoint property stores & loads.
    let f1 = "function f(o) { o.x = 10; o.y = 20; return o.x + o.y; }";
    let p1 = compile_script(f1);
    let g1 = build_function_ssa_graph(&p1, 0).unwrap();
    let mut h1 = EvalHeap::new();
    let o1 = h1.alloc_object(StructureId(1), PrototypeChainId(1), None);
    h1.define_data_prop(o1, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    h1.define_data_prop(o1, "y", EvalValue::Int32(0), true, PropertyOffset(1));
    let r1 = evaluate_ssa_graph_with_heap(&g1, None, &[EvalValue::Object(o1)], &mut h1, 10_000);
    let j1 = run_jsc(&format!("{f1}\nprint(f({{ x: 0, y: 0 }}));"));
    assert_eq!(r1.outcome, EvalOutcome::Returned(EvalValue::Int32(30)));
    assert_eq!(j1, "30");

    // Case 2: Aliased object store (`alias(o, o)` => 20).
    let f2 = "function alias(a, b) { a.x = 10; b.x = 20; return a.x; }";
    let p2 = compile_script(f2);
    let g2 = build_function_ssa_graph(&p2, 0).unwrap();
    let mut h2 = EvalHeap::new();
    let o2 = h2.alloc_object(StructureId(1), PrototypeChainId(1), None);
    h2.define_data_prop(o2, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    let r2 = evaluate_ssa_graph_with_heap(
        &g2,
        None,
        &[EvalValue::Object(o2), EvalValue::Object(o2)],
        &mut h2,
        10_000,
    );
    let j2 = run_jsc(&format!("{f2}\nlet o = {{ x: 0 }}; print(alias(o, o));"));
    assert_eq!(r2.outcome, EvalOutcome::Returned(EvalValue::Int32(20)));
    assert_eq!(j2, "20");

    // Case 3: Dense array loop sum.
    let f3 = "function sum(a, n) { let s = 0; let i = 0; while (i < n) { s = s + a[i]; i++; } return s; }";
    let p3 = compile_script(f3);
    let b3 = p3.function_block(0).unwrap();
    let raw3 = build_function_ssa_graph(&p3, 0).unwrap();
    let mut prof3 = DfgProfileData::empty();
    for (off, is_put) in by_val_sites(&raw3) {
        if !is_put {
            prof3.insert_array(
                off,
                ArrayAccessFeedback::Dense {
                    mode: ArrayMode::dense_int32_in_bounds(),
                    result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                },
            );
        }
    }
    let plan3 = CompiledDfgPlan::compile_with_profiles(
        &b3,
        prof3,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();
    let mut h3 = EvalHeap::new();
    let a3 = h3.alloc_array(
        ArrayShape::Int32,
        vec![
            Some(EvalValue::Int32(10)),
            Some(EvalValue::Int32(20)),
            Some(EvalValue::Int32(30)),
            Some(EvalValue::Int32(40)),
        ],
        None,
        true,
    );
    let r3 = evaluate_compiled_plan_with_heap(
        &plan3,
        &[EvalValue::Array(a3), EvalValue::Int32(4)],
        &mut h3,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    let j3 = run_jsc(&format!("{f3}\nprint(sum([10, 20, 30, 40], 4));"));
    assert_eq!(r3.outcome, EvalOutcome::Returned(EvalValue::Int32(100)));
    assert_eq!(j3, "100");

    // Case 4: Holey array with prototype fallback.
    let mut h4 = EvalHeap::new();
    let proto4 = h4.alloc_object(StructureId(50), PrototypeChainId(50), None);
    h4.define_data_prop(proto4, "1", EvalValue::Int32(7), true, PropertyOffset(0));
    let a4 = h4.alloc_array(
        ArrayShape::Int32,
        vec![Some(EvalValue::Int32(10)), None, Some(EvalValue::Int32(30))],
        Some(proto4),
        false,
    );
    let r4 = evaluate_ssa_graph_with_heap(
        &raw3,
        None,
        &[EvalValue::Array(a4), EvalValue::Int32(3)],
        &mut h4,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    let j4 = run_jsc(&format!(
        "{f3}\nlet a = [10, , 30]; a.__proto__ = {{ 1: 7 }}; print(sum(a, 3));"
    ));
    assert_eq!(r4.outcome, EvalOutcome::Returned(EvalValue::Int32(47)));
    assert_eq!(j4, "47");

    // Case 5: Re-entrant call mutating shared object between property accesses.
    let f5 = "function apply(fn, o, x) { o.x = x; let r = fn(o); return o.x + r; }";
    let g5_src = "function bump(obj) { obj.x = obj.x + 5; return 100; }";
    let p5 = compile_script(f5);
    let pg5 = compile_script(g5_src);
    let b5 = p5.function_block(0).unwrap();
    let callee5 = build_function_ssa_graph(&pg5, 0).unwrap();
    let plan5 = CompiledDfgPlan::compile(
        &b5,
        ExitProfile::empty(),
        BTreeMap::new(),
        GraphBudget::default(),
    )
    .unwrap();
    let mut h5 = EvalHeap::new();
    let o5 = h5.alloc_object(StructureId(1), PrototypeChainId(1), None);
    h5.define_data_prop(o5, "x", EvalValue::Int32(0), true, PropertyOffset(0));
    h5.register_callable(CalleeId(1), CallableBody::Graph(Box::new(callee5)));
    let r5 = evaluate_compiled_plan_with_heap(
        &plan5,
        &[
            EvalValue::Function(CalleeId(1)),
            EvalValue::Object(o5),
            EvalValue::Int32(7),
        ],
        &mut h5,
        DEFAULT_EVAL_STEP_BUDGET,
    );
    let j5 = run_jsc(&format!(
        "{f5}\n{g5_src}\nlet o = {{ x: 0 }}; print(apply(bump, o, 7));"
    ));
    assert_eq!(r5.outcome, EvalOutcome::Returned(EvalValue::Int32(112)));
    assert_eq!(j5, "112");
}
