// SPDX-License-Identifier: BSD-3-Clause

//! Focused tests for Stage 8 DFG Loop-Invariant Code Motion (`perform_licm`),
//! covering guard hoisting, invariant load/arithmetic hoisting, clobber safety,
//! precise OSR recovery at preheaders and mid-loop exits, recompile hoist
//! suppression, and Loop OSR entry soundness with before/after evidence.

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    ArrayAccessFeedback, ArrayMode, ArrayShape, CallFeedback, CalleeId, CompileOutcome,
    CompiledDfgPlan, DfgPlan, DfgProfileData, EffectEvent, EvalHeap, EvalOutcome, EvalValue,
    ExitKind, ExitProfile, GraphBudget, IrOp, PropertyAccessFeedback, PropertyOffset,
    PrototypeChainId, SpeculatedType, StructureId, build_function_ssa_graph,
    evaluate_compiled_plan_with_heap, evaluate_ssa_graph_from_block_with_registers,
    evaluate_ssa_graph_with_heap, validate_osr_table, validate_ssa_graph,
};
use std::collections::BTreeMap;

fn compile_script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile test script")
}

fn make_obj(
    heap: &mut EvalHeap,
    structure: StructureId,
    chain: PrototypeChainId,
    prop_name: &str,
    value: EvalValue,
) -> jsc_rs::dfg::ObjId {
    let oid = heap.alloc_object(structure, chain, None);
    heap.define_data_prop(oid, prop_name, value, true, PropertyOffset(0));
    oid
}

fn collect_prop_and_array_sites(
    graph: &jsc_rs::dfg::SsaGraph,
    prop_name: &str,
    s1: StructureId,
    proto_chain: PrototypeChainId,
    array_mode: ArrayMode,
) -> DfgProfileData {
    let mut profiles = DfgProfileData::empty();
    for node in &graph.nodes {
        if !node.alive {
            continue;
        }
        match &node.op {
            IrOp::GetById { property, .. } if graph.property_name(*property) == Some(prop_name) => {
                profiles.insert_property(
                    node.origin.semantic,
                    PropertyAccessFeedback::StructureLoad {
                        structure: s1,
                        offset: PropertyOffset(0),
                        prototype_chain: Some(proto_chain),
                        watchpoint_valid: true,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            IrOp::GetArrayLength { .. } => {
                profiles.insert_array(
                    node.origin.semantic,
                    ArrayAccessFeedback::Dense {
                        mode: array_mode,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            IrOp::GetById { property, .. } if graph.property_name(*property) == Some("length") => {
                profiles.insert_array(
                    node.origin.semantic,
                    ArrayAccessFeedback::Dense {
                        mode: array_mode,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            IrOp::GetByVal { .. } => {
                profiles.insert_array(
                    node.origin.semantic,
                    ArrayAccessFeedback::Dense {
                        mode: array_mode,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            _ => {}
        }
    }
    profiles
}

#[test]
fn hoists_guards_and_invariant_loads_out_of_hot_loop_with_before_after_evidence() {
    let source = "function sumPropAndArr(obj, arr) { \
                  let s = 0; let i = 0; \
                  while (i < arr.length) { \
                      s = s + obj.x + arr[i]; \
                      i++; \
                  } \
                  return s; \
                  } \
                  let o = { x: 7 }; let a = [1, 2, 3, 4, 5]; \
                  for (let k = 0; k < 20; k++) sumPropAndArr(o, a);";
    let script = compile_script(source);
    script
        .execute_interpreted_value(200_000)
        .expect("warm profiles");

    let initial = build_function_ssa_graph(&script, 0).expect("build ssa");
    let s1 = StructureId(1);
    let chain = PrototypeChainId(1);
    let mode = ArrayMode::dense_int32_in_bounds();
    let profiles = collect_prop_and_array_sites(&initial, "x", s1, chain, mode);

    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::FINAL_OBJECT),
    );
    arg_preds.insert(
        VirtualRegister::Argument(7).offset(),
        SpeculatedType::from_bits(SpeculatedType::ARRAY),
    );

    let block = script.function_block(0).expect("function block");
    let plan = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        profiles,
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };

    assert!(
        plan.report.guards_hoisted >= 2,
        "CheckStructure and CheckArray must hoist out of loop: {:?}",
        plan.report
    );
    assert!(
        plan.report.invariants_hoisted >= 2,
        "GetArrayLength and GetByOffset must hoist out of loop: {:?}",
        plan.report
    );
    validate_ssa_graph(&plan.transformed_graph).expect("valid graph");
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).expect("valid osr");

    // Verify ZERO CheckStructure, CheckArray, GetArrayLength, or GetByOffset remain in any loop block.
    for blk in &plan.transformed_graph.blocks {
        if !blk.reachable || blk.loop_depth == 0 {
            continue;
        }
        for &nid in &blk.nodes {
            let node = plan.transformed_graph.node(nid);
            if !node.alive {
                continue;
            }
            assert!(
                !matches!(
                    node.op,
                    IrOp::CheckStructure { .. }
                        | IrOp::CheckArray { .. }
                        | IrOp::GetArrayLength { .. }
                        | IrOp::GetByOffset { .. }
                ),
                "loop block {} still contains hoistable op {:?}",
                blk.id.0,
                node.op
            );
        }
    }

    // Differential before/after runtime evidence on a 20-element array.
    let mut heap_before = EvalHeap::new();
    let o_before = make_obj(&mut heap_before, s1, chain, "x", EvalValue::Int32(7));
    let elements: Vec<Option<EvalValue>> = (1..=20).map(|v| Some(EvalValue::Int32(v))).collect();
    let a_before = heap_before.alloc_array(ArrayShape::Int32, elements.clone(), None, true);
    let before = evaluate_ssa_graph_with_heap(
        &plan.original_graph,
        None,
        &[EvalValue::Object(o_before), EvalValue::Array(a_before)],
        &mut heap_before,
        10_000,
    );

    let mut heap_after = EvalHeap::new();
    let o_after = make_obj(&mut heap_after, s1, chain, "x", EvalValue::Int32(7));
    let a_after = heap_after.alloc_array(ArrayShape::Int32, elements, None, true);
    let after = evaluate_compiled_plan_with_heap(
        &plan,
        &[EvalValue::Object(o_after), EvalValue::Array(a_after)],
        &mut heap_after,
        10_000,
    );

    // 20 * 7 + (1 + ... + 20) = 140 + 210 = 350.
    assert_eq!(before.outcome, EvalOutcome::Returned(EvalValue::Int32(350)));
    assert_eq!(after.outcome, EvalOutcome::Returned(EvalValue::Int32(350)));
    assert!(
        after.steps < before.steps,
        "hoisting guards and loads must reduce dynamic IR steps: before={} after={}",
        before.steps,
        after.steps
    );

    // CheckStructure and CheckArray guards execute ONCE (in preheader), not 20 times!
    let struct_checks = after
        .effects
        .iter()
        .filter(|e| {
            matches!(
                e,
                EffectEvent::GuardPassed {
                    guard: "CheckStructure",
                    ..
                }
            )
        })
        .count();
    let array_checks = after
        .effects
        .iter()
        .filter(|e| {
            matches!(
                e,
                EffectEvent::GuardPassed {
                    guard: "CheckArray",
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        struct_checks, 1,
        "CheckStructure must run once in preheader"
    );
    assert_eq!(array_checks, 1, "CheckArray must run once in preheader");
}

#[test]
fn hoists_loop_invariant_arithmetic_and_recovers_mid_loop_osr_vregs() {
    let source = "function scaleLoop(a, b, n) { \
                  let s = 0; let i = 0; let k = 0; \
                  while (i < n) { \
                      k = a * b; \
                      s = s + k; \
                      i++; \
                  } \
                  return s; \
                  } \
                  for (let m = 0; m < 25; m++) scaleLoop(3, 5, 4);";
    let script = compile_script(source);
    script
        .execute_interpreted_value(200_000)
        .expect("warm profiles");

    let mut arg_preds = BTreeMap::new();
    for arg in 6..9 {
        arg_preds.insert(
            VirtualRegister::Argument(arg).offset(),
            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
        );
    }

    let block = script.function_block(0).expect("function block");
    let plan = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        DfgProfileData::empty(),
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };

    assert!(
        plan.report.invariants_hoisted >= 1,
        "loop-invariant `a * b` must hoist to preheader: {:?}",
        plan.report
    );
    assert!(
        !plan.transformed_graph.hoisted_vreg_defs.is_empty(),
        "hoisted value-producing node must record HoistedVRegDef for mid-loop OSR recovery"
    );
    validate_osr_table(&plan.transformed_graph, &plan.osr_table).expect("valid osr");

    // Verify `ArithMul` is now in preheader (loop_depth == 0) with `was_hoisted == true`.
    let hoisted_muls: Vec<_> = plan
        .transformed_graph
        .nodes
        .iter()
        .filter(|n| {
            n.alive
                && matches!(n.op, IrOp::ArithMul(_, _))
                && plan.transformed_graph.block(n.block).loop_depth == 0
                && n.origin.was_hoisted
        })
        .collect();
    assert_eq!(hoisted_muls.len(), 1, "a * b should be hoisted once");

    // Normal execution matches exact value: 10 * (3 * 5) = 150.
    let mut heap = EvalHeap::new();
    let normal = evaluate_compiled_plan_with_heap(
        &plan,
        &[
            EvalValue::Int32(3),
            EvalValue::Int32(5),
            EvalValue::Int32(10),
        ],
        &mut heap,
        10_000,
    );
    assert_eq!(normal.outcome, EvalOutcome::Returned(EvalValue::Int32(150)));

    // Mid-loop overflow on `s = s + k` (k = 1000 * 1000 = 1_000_000; overflows after 2147 iters)
    // must OSR-exit cleanly and STILL recover `k`'s hoisted VReg value (1_000_000)!
    let mut heap_ovf = EvalHeap::new();
    let ovf = evaluate_compiled_plan_with_heap(
        &plan,
        &[
            EvalValue::Int32(1000),
            EvalValue::Int32(1000),
            EvalValue::Int32(3000),
        ],
        &mut heap_ovf,
        200_000,
    );
    match ovf.outcome {
        EvalOutcome::OsrExit(event) => {
            assert_eq!(event.exit_kind, ExitKind::Overflow);
            let k_vreg = plan.transformed_graph.hoisted_vreg_defs[0].vreg;
            let recovered_k = event
                .recovered_frame
                .iter()
                .find(|(vr, _)| *vr == k_vreg)
                .map(|(_, v)| v.clone());
            assert_eq!(
                recovered_k,
                Some(EvalValue::Int32(1_000_000)),
                "mid-loop OSR exit must recover hoisted local k accurately: {:?}",
                event.recovered_frame
            );
        }
        other => panic!("expected Overflow OsrExit, got {other:?}"),
    }
}

#[test]
fn blocks_hoisting_when_loop_clobbers_property_structure_or_calls() {
    // Case A: loop mutates `obj.x` (no transition) -> CheckStructure hoists, GetByOffset(x) does NOT!
    let src_mut = "function mutProp(obj, n) { \
                   let s = 0; let i = 0; \
                   while (i < n) { s = s + obj.x; obj.x = i; i++; } \
                   return s; } \
                   let o = { x: 1 }; for (let k = 0; k < 20; k++) mutProp(o, 4);";
    let prog_mut = compile_script(src_mut);
    prog_mut
        .execute_interpreted_value(200_000)
        .expect("warm mutProp");
    let mut g_mut = build_function_ssa_graph(&prog_mut, 0).expect("build ssa");
    let s1 = StructureId(1);
    let chain = PrototypeChainId(1);
    let mut prof_mut = DfgProfileData::empty();
    for node in &g_mut.nodes {
        match &node.op {
            IrOp::GetById { property, .. } if g_mut.property_name(*property) == Some("x") => {
                prof_mut.insert_property(
                    node.origin.semantic,
                    PropertyAccessFeedback::StructureLoad {
                        structure: s1,
                        offset: PropertyOffset(0),
                        prototype_chain: Some(chain),
                        watchpoint_valid: true,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            IrOp::PutById { property, .. } if g_mut.property_name(*property) == Some("x") => {
                prof_mut.insert_property(
                    node.origin.semantic,
                    PropertyAccessFeedback::StructureStore {
                        structure: s1,
                        offset: PropertyOffset(0),
                        transition_to: None,
                        prototype_chain: Some(chain),
                        watchpoint_valid: true,
                    },
                );
            }
            _ => {}
        }
    }
    let mut plan_mut = DfgPlan::with_profiles(prof_mut, ExitProfile::empty());
    plan_mut.argument_predictions.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::FINAL_OBJECT),
    );
    plan_mut.argument_predictions.insert(
        VirtualRegister::Argument(7).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let rep_mut = plan_mut.run(&mut g_mut).expect("plan mut");
    assert!(
        rep_mut.guards_hoisted >= 1,
        "non-transitioning store allows CheckStructure to hoist: {rep_mut:?}"
    );
    let loop_loads = g_mut
        .nodes
        .iter()
        .filter(|n| {
            n.alive
                && matches!(n.op, IrOp::GetByOffset { .. })
                && g_mut.block(n.block).loop_depth > 0
        })
        .count();
    assert_eq!(
        loop_loads, 1,
        "clobbered GetByOffset(obj.x) MUST stay inside the loop"
    );

    // Case B: loop contains a world-clobbering Call -> NEITHER CheckStructure NOR GetByOffset may hoist!
    let src_call = "function callLoop(obj, fn, n) { \
                    let s = 0; let i = 0; \
                    while (i < n) { s = s + obj.x; fn(i); i++; } \
                    return s; }";
    let prog_call = compile_script(src_call);
    let mut g_call = build_function_ssa_graph(&prog_call, 0).expect("build ssa");
    let mut prof_call = DfgProfileData::empty();
    for node in &g_call.nodes {
        match &node.op {
            IrOp::GetById { property, .. } if g_call.property_name(*property) == Some("x") => {
                prof_call.insert_property(
                    node.origin.semantic,
                    PropertyAccessFeedback::StructureLoad {
                        structure: s1,
                        offset: PropertyOffset(0),
                        prototype_chain: Some(chain),
                        watchpoint_valid: true,
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            IrOp::Call { .. } => {
                prof_call.insert_call(
                    node.origin.semantic,
                    CallFeedback::Monomorphic {
                        callee: CalleeId(7),
                        expected_argc: Some(1),
                        result_prediction: SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
                    },
                );
            }
            _ => {}
        }
    }
    let plan_call = DfgPlan::with_profiles(prof_call, ExitProfile::empty());
    plan_call.run(&mut g_call).expect("plan call");
    let hoisted_struct_or_load = g_call
        .nodes
        .iter()
        .filter(|n| {
            n.alive
                && n.origin.was_hoisted
                && matches!(n.op, IrOp::CheckStructure { .. } | IrOp::GetByOffset { .. })
        })
        .count();
    assert_eq!(
        hoisted_struct_or_load, 0,
        "world-clobbering Call inside loop must block hoisting CheckStructure and GetByOffset"
    );
}

#[test]
fn hoisted_guard_failure_exits_at_preheader_and_suppresses_hoisting_on_recompile() {
    let source = "function readObjLoop(obj, n) { \
                  let s = 0; let i = 0; \
                  while (i < n) { s = s + obj.x; i++; } \
                  return s; } \
                  let o = { x: 4 }; for (let k = 0; k < 20; k++) readObjLoop(o, 5);";
    let script = compile_script(source);
    script
        .execute_interpreted_value(200_000)
        .expect("warm profiles");

    let initial = build_function_ssa_graph(&script, 0).expect("build ssa");
    let s1 = StructureId(1);
    let s2 = StructureId(2);
    let chain = PrototypeChainId(1);
    let mode = ArrayMode::dense_int32_in_bounds();
    let profiles = collect_prop_and_array_sites(&initial, "x", s1, chain, mode);

    let block = script.function_block(0).expect("function block");
    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::FINAL_OBJECT),
    );
    arg_preds.insert(
        VirtualRegister::Argument(7).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );

    let plan = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        profiles.clone(),
        ExitProfile::empty(),
        arg_preds.clone(),
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };
    assert!(plan.report.guards_hoisted >= 1);

    // Execute with WRONG structure S2 and n = 0: hoisted CheckStructure fails cleanly at preheader!
    let mut heap = EvalHeap::new();
    let bad_obj = make_obj(&mut heap, s2, chain, "x", EvalValue::Int32(99));
    let trace = evaluate_compiled_plan_with_heap(
        &plan,
        &[EvalValue::Object(bad_obj), EvalValue::Int32(0)],
        &mut heap,
        10_000,
    );
    let failed_semantic = match trace.outcome {
        EvalOutcome::OsrExit(event) => {
            assert_eq!(event.exit_kind, ExitKind::BadCache);
            assert!(
                event.origin.was_hoisted,
                "failed guard must report was_hoisted = true"
            );
            assert!(
                event.origin.for_exit.0 < event.origin.semantic.0,
                "hoisted guard must resume at preheader for_exit ({}) before loop semantic ({})",
                event.origin.for_exit.0,
                event.origin.semantic.0
            );
            event.origin.semantic
        }
        other => panic!("expected BadCache OsrExit at preheader, got {other:?}"),
    };

    // Recompile with exit profile recording the failure at `failed_semantic`:
    // the guard MUST NOT be blindly hoisted again!
    let mut exit_profile = ExitProfile::empty();
    exit_profile.record(failed_semantic, ExitKind::BadCache);
    let recompiled = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        profiles,
        exit_profile,
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected recompiled plan: {error:?}"),
    };
    let still_hoisted = recompiled
        .transformed_graph
        .nodes
        .iter()
        .any(|n| n.alive && n.origin.semantic == failed_semantic && n.origin.was_hoisted);
    assert!(
        !still_hoisted,
        "exited guard at {failed_semantic:?} must not be blindly hoisted on recompile"
    );
}

#[test]
fn loop_osr_entry_validates_hoisted_guards_and_materializes_hoisted_values() {
    let source = "function readObjLoop(obj, n) { \
                  let s = 0; let i = 0; \
                  while (i < n) { s = s + obj.x; i++; } \
                  return s; } \
                  let o = { x: 11 }; for (let k = 0; k < 20; k++) readObjLoop(o, 5);";
    let script = compile_script(source);
    script
        .execute_interpreted_value(200_000)
        .expect("warm profiles");

    let initial = build_function_ssa_graph(&script, 0).expect("build ssa");
    let s1 = StructureId(1);
    let s2 = StructureId(2);
    let chain = PrototypeChainId(1);
    let mode = ArrayMode::dense_int32_in_bounds();
    let profiles = collect_prop_and_array_sites(&initial, "x", s1, chain, mode);

    let block = script.function_block(0).expect("function block");
    let mut arg_preds = BTreeMap::new();
    arg_preds.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::FINAL_OBJECT),
    );
    arg_preds.insert(
        VirtualRegister::Argument(7).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );

    let plan = match CompiledDfgPlan::compile_or_skip_with_profiles(
        &block,
        profiles,
        ExitProfile::empty(),
        arg_preds,
        GraphBudget::default(),
    ) {
        CompileOutcome::Compiled(p) => *p,
        CompileOutcome::Skipped { error, .. } => panic!("expected compiled plan: {error:?}"),
    };
    assert!(plan.report.guards_hoisted >= 1 && plan.report.invariants_hoisted >= 1);

    let loop_entry = plan
        .transformed_graph
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::LoopHint))
        .map(|n| n.block)
        .expect("loop hint block");
    let header_block = jsc_rs::dfg::BlockId(
        plan.transformed_graph
            .loops
            .innermost_loop_of(loop_entry.index())
            .expect("enclosing natural loop")
            .header as u32,
    );

    // Seed mid-loop registers: s = 22 (after 2 iters), i = 2, n = 5 -> 3 remaining iters -> 22 + 33 = 55!
    let mut seeds = Vec::new();
    // Collect header phi def_vregs to seed s and i accurately.
    let phi_vregs: Vec<_> = plan
        .transformed_graph
        .block(header_block)
        .nodes
        .iter()
        .filter_map(|&nid| {
            let n = plan.transformed_graph.node(nid);
            matches!(n.op, IrOp::Phi { .. })
                .then_some(n.def_vreg)
                .flatten()
        })
        .collect();
    assert!(phi_vregs.len() >= 2, "expected s and i phis in loop header");
    seeds.push((phi_vregs[0], EvalValue::Int32(22)));
    seeds.push((phi_vregs[1], EvalValue::Int32(2)));

    // 1. Valid object on Loop OSR entry: hoisted GetByOffset(obj.x) materializes as 11!
    let mut heap_ok = EvalHeap::new();
    let good_obj = make_obj(&mut heap_ok, s1, chain, "x", EvalValue::Int32(11));
    let ok_trace = evaluate_ssa_graph_from_block_with_registers(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        loop_entry,
        &EvalValue::Undefined,
        &[EvalValue::Object(good_obj), EvalValue::Int32(5)],
        &seeds,
        &mut heap_ok,
        10_000,
    );
    assert_eq!(
        ok_trace.outcome,
        EvalOutcome::Returned(EvalValue::Int32(55))
    );

    // 2. Wrong structure on Loop OSR entry: hoisted CheckStructure catches it BEFORE entering loop body!
    let mut heap_bad = EvalHeap::new();
    let bad_obj = make_obj(&mut heap_bad, s2, chain, "x", EvalValue::Int32(11));
    let bad_trace = evaluate_ssa_graph_from_block_with_registers(
        &plan.transformed_graph,
        Some(&plan.osr_table),
        loop_entry,
        &EvalValue::Undefined,
        &[EvalValue::Object(bad_obj), EvalValue::Int32(5)],
        &seeds,
        &mut heap_bad,
        10_000,
    );
    match bad_trace.outcome {
        EvalOutcome::OsrExit(event) => {
            assert_eq!(event.exit_kind, ExitKind::BadCache);
            assert_eq!(event.recovered_frame, seeds);
        }
        other => panic!("expected BadCache OsrExit on Loop OSR entry, got {other:?}"),
    }
}
