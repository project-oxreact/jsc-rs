// SPDX-License-Identifier: BSD-3-Clause

use jsc_rs::baseline::VirtualRegister;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::{
    ArithMode, ConstantValue, DfgPlan, ExitKind, ExitProfile, GraphBudget, IrOp, PlanError,
    SpeculatedType, UseKind, build_function_ssa_graph, build_ssa_graph_with_budget,
    validate_ssa_graph,
};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

#[test]
fn dfg_plan_specializes_warmed_int32_arithmetic_and_validates_each_phase() {
    let program = script("function f(a, b) { return (a + b) - 1; } f(10, 20); f(3, 4);");
    program.execute_value(1_000).unwrap();
    let mut graph = build_function_ssa_graph(&program, 0).unwrap();

    let plan = DfgPlan::default();
    let report = plan.run(&mut graph).unwrap();
    assert!(report.validations_passed >= 10);
    assert!(report.fixup_rewrites >= 2);
    validate_ssa_graph(&graph).unwrap();

    let has_arith_add = graph.nodes.iter().any(|n| {
        n.alive
            && matches!(n.op, IrOp::ArithAdd(l, r) if l.use_kind == UseKind::Int32 && r.use_kind == UseKind::Int32)
            && n.arith_mode == ArithMode::CheckOverflow
    });
    let has_arith_sub = graph.nodes.iter().any(|n| {
        n.alive
            && matches!(n.op, IrOp::ArithSub(l, r) if l.use_kind == UseKind::KnownInt32 && r.use_kind == UseKind::KnownInt32)
            && n.arith_mode == ArithMode::CheckOverflow
    });
    assert!(report.checks_narrowed >= 2);
    assert!(
        has_arith_add,
        "warmed op_add must fixup to checked Int32 ArithAdd"
    );
    assert!(
        has_arith_sub,
        "warmed op_sub must fixup to checked Int32 ArithSub"
    );
}

#[test]
fn dfg_plan_backprop_drives_negate_negzero_and_uint32_to_number_modes() {
    // `return -a` needs negative zero -> CheckOverflowAndNegativeZero.
    let p_ret = script("function f(a) { return -a; } f(3);");
    p_ret.execute_value(1_000).unwrap();
    let mut g_ret = build_function_ssa_graph(&p_ret, 0).unwrap();
    let mut plan = DfgPlan::default();
    plan.argument_predictions.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    plan.run(&mut g_ret).unwrap();
    let neg_ret = g_ret
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::ArithNegate(_)))
        .expect("ArithNegate in return -a");
    assert_eq!(neg_ret.arith_mode, ArithMode::CheckOverflowAndNegativeZero);

    // `return (-a) | 0` ignores negative zero -> CheckOverflow!
    let p_trunc = script("function f(a) { return (-a) | 0; } f(3);");
    p_trunc.execute_value(1_000).unwrap();
    let mut g_trunc = build_function_ssa_graph(&p_trunc, 0).unwrap();
    plan.run(&mut g_trunc).unwrap();
    let neg_trunc = g_trunc
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::ArithNegate(_)))
        .expect("ArithNegate in (-a) | 0");
    assert_eq!(neg_trunc.arith_mode, ArithMode::CheckOverflow);

    // `return a >>> 0` with Overflow exit recorded on op_unsigned -> DoOverflow (Int52Any).
    let p_u = script("function f(a) { return a >>> 0; } f(-1);");
    p_u.execute_value(1_000).unwrap();
    let mut g_u = build_function_ssa_graph(&p_u, 0).unwrap();
    let u_origin = g_u
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::UInt32ToNumber(_)))
        .unwrap()
        .origin
        .semantic;
    let mut exits = ExitProfile::empty();
    exits.record(u_origin, ExitKind::Overflow);
    DfgPlan::with_exit_profile(exits.clone())
        .run(&mut g_u)
        .unwrap();
    let u_node = g_u
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::UInt32ToNumber(_)))
        .unwrap();
    assert_eq!(u_node.arith_mode, ArithMode::DoOverflow);
    assert_eq!(u_node.prediction.bits(), SpeculatedType::INT52_ANY);

    // `return (a >>> 0) | 0` with Overflow exit recorded on op_unsigned ->
    // `| 0` truncates integers so UInt32ToNumber stays CheckOverflow (Int32Only)!
    let p_ut = script("function f(a) { return (a >>> 0) | 0; } f(-1);");
    p_ut.execute_value(1_000).unwrap();
    let mut g_ut = build_function_ssa_graph(&p_ut, 0).unwrap();
    let ut_origin = g_ut
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::UInt32ToNumber(_)))
        .unwrap()
        .origin
        .semantic;
    let mut exits2 = ExitProfile::empty();
    exits2.record(ut_origin, ExitKind::Overflow);
    DfgPlan::with_exit_profile(exits2).run(&mut g_ut).unwrap();
    let ut_node = g_ut
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::UInt32ToNumber(_)))
        .unwrap();
    assert_eq!(ut_node.arith_mode, ArithMode::CheckOverflow);
    assert_eq!(ut_node.prediction.bits(), SpeculatedType::INT32_ONLY);
}

#[test]
fn dfg_plan_rewrites_loop_inc_to_checked_arith_add_with_constant_one() {
    let program = script(
        "function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; } sum(10);",
    );
    program.execute_value(10_000).unwrap();
    let mut graph = build_function_ssa_graph(&program, 0).unwrap();

    let mut plan = DfgPlan::default();
    plan.argument_predictions.insert(
        VirtualRegister::Argument(6).offset(),
        SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
    );
    let report = plan.run(&mut graph).unwrap();
    assert!(report.fixup_rewrites >= 2);
    validate_ssa_graph(&graph).unwrap();

    // `i++` (originally IrOp::Inc) is rewritten to checked Int32 ArithAdd with constant 1.
    let has_inc = graph
        .nodes
        .iter()
        .any(|n| n.alive && matches!(n.op, IrOp::Inc(_)));
    assert!(!has_inc, "Int32 loop Inc must be rewritten by FixupPhase");
    let has_add_one = graph.nodes.iter().any(|n| {
        n.alive
            && n.arith_mode == ArithMode::CheckOverflow
            && matches!(
                n.op,
                IrOp::ArithAdd(_, rhs)
                    if matches!(graph.node(rhs.node).op, IrOp::JSConstant(ConstantValue::Int32(1)))
            )
    });
    assert!(has_add_one, "Inc must lower to checked ArithAdd(_, 1)");
}

#[test]
fn dfg_plan_constant_folding_numeric_edge_cases_and_branch_simplification() {
    // Constant arithmetic + shifts + bitnot fold cleanly with JS semantics.
    let program = script(
        "function c() { let a = (1 << 31); let b = (1 << 32); let c = ~(-1); return (a | b) ^ c; } c();",
    );
    program.execute_value(1_000).unwrap();
    let mut graph = build_function_ssa_graph(&program, 0).unwrap();
    let report = DfgPlan::default().run(&mut graph).unwrap();
    assert!(report.constants_folded >= 4);
    validate_ssa_graph(&graph).unwrap();
    let ret = graph
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::Return(_)))
        .unwrap();
    let IrOp::Return(edge) = ret.op else {
        unreachable!()
    };
    assert_eq!(
        graph.node(edge.node).op,
        IrOp::JSConstant(ConstantValue::Int32((-2_147_483_648_i32) | 1))
    );

    // Cold ValueAdd(2147483647, 1) folds to exact IEEE-754 Double(2147483648.0),
    // never a wrapped Int32!
    let ovf_cold = script("function f() { let x = 2147483647; let y = 1; return x + y; }");
    let mut g_cold = build_function_ssa_graph(&ovf_cold, 0).unwrap();
    DfgPlan::default().run(&mut g_cold).unwrap();
    let ret_cold = g_cold
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::Return(_)))
        .unwrap();
    let IrOp::Return(cold_edge) = ret_cold.op else {
        unreachable!()
    };
    assert_eq!(
        g_cold.node(cold_edge.node).op,
        IrOp::JSConstant(ConstantValue::from_f64(2_147_483_648.0))
    );

    // Checked Int32 ArithAdd(2147483647, 1) (profiled Int32, no overflow yet)
    // must NOT fold to a wrapped i32 — it stays ArithAdd(CheckOverflow) to exit.
    let mut g_ovf = build_function_ssa_graph(&ovf_cold, 0).unwrap();
    let int32_prof = jsc_rs::baseline::BinaryArithProfile::with_observed_types(
        jsc_rs::baseline::ObservedType::INT32,
        jsc_rs::baseline::ObservedType::INT32,
    );
    for n in &mut g_ovf.nodes {
        if matches!(n.op, IrOp::ValueAdd(_, _)) {
            n.binary_profile = Some(int32_prof);
        }
    }
    DfgPlan::default().run(&mut g_ovf).unwrap();
    let ret_ovf = g_ovf
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::Return(_)))
        .unwrap();
    let IrOp::Return(ret_edge) = ret_ovf.op else {
        unreachable!()
    };
    assert!(
        matches!(g_ovf.node(ret_edge.node).op, IrOp::ArithAdd(_, _)),
        "checked Int32 overflow must not fold to wrapped i32, got {:?}",
        g_ovf.node(ret_edge.node).op
    );

    // Constant branch folding: `if (1 < 2)` folds Branch -> Jump, prunes else
    // block, collapses join Phi, and validates!
    let branchy = script(
        "function f(x) { let r = 0; if (1 < 2) { r = x + 1; } else { r = x - 99; } return r; } f(5);",
    );
    branchy.execute_value(1_000).unwrap();
    let mut g_br = build_function_ssa_graph(&branchy, 0).unwrap();
    let report = DfgPlan::default().run(&mut g_br).unwrap();
    assert!(
        report.branches_folded >= 1,
        "constant `1 < 2` branch must fold"
    );
    validate_ssa_graph(&g_br).unwrap();
    assert!(
        g_br.blocks.iter().any(|b| !b.reachable),
        "pruned else block must become unreachable"
    );
    // No live Phi remains after single-predecessor collapse.
    assert!(
        !g_br
            .nodes
            .iter()
            .any(|n| n.alive && matches!(n.op, IrOp::Phi { .. }))
    );
}

#[test]
fn dfg_plan_dce_eliminates_dead_pure_work_but_preserves_effectful_nodes() {
    // Dead pure constant computation is eliminated.
    let pure_dead = script("function f(a) { let dead = (10 & 7) << 2; return a; } f(1);");
    pure_dead.execute_value(1_000).unwrap();
    let mut g_pure = build_function_ssa_graph(&pure_dead, 0).unwrap();
    let report = DfgPlan::default().run(&mut g_pure).unwrap();
    assert!(report.nodes_eliminated > 0);
    assert!(
        !g_pure
            .nodes
            .iter()
            .any(|n| { n.alive && matches!(n.op, IrOp::ArithBitwise(..) | IrOp::ArithShift(..)) })
    );

    // Cold untyped `let unused = a + b; return 1;` must KEEP ValueAdd because
    // a/b could be objects with side-effecting `valueOf()`!
    let effectful = script("function f(a, b) { let unused = a + b; return 1; }");
    let mut g_eff = build_function_ssa_graph(&effectful, 0).unwrap();
    DfgPlan::default().run(&mut g_eff).unwrap();
    assert!(
        g_eff
            .nodes
            .iter()
            .any(|n| n.alive && matches!(n.op, IrOp::ValueAdd(_, _)) && n.effects.clobbers_world),
        "effectful untyped ValueAdd must never be eliminated by DCE"
    );
}

#[test]
fn dfg_plan_exit_profile_drops_failing_speculation_and_enforces_iteration_budget() {
    // Warmed Int32 `a + b`: first plan produces ArithAdd(Int32, Int32).
    // After recording ExitKind::Overflow at that origin, re-running DfgPlan
    // widens it to DoubleRep! After ExitKind::BadType, it stays ValueAdd(Untyped)!
    let program = script("function f(a, b) { return a + b; } f(1, 2);");
    program.execute_value(1_000).unwrap();
    let base = build_function_ssa_graph(&program, 0).unwrap();
    let add_origin = base
        .nodes
        .iter()
        .find(|n| n.alive && matches!(n.op, IrOp::ValueAdd(_, _)))
        .unwrap()
        .origin
        .semantic;

    let mut g1 = base.clone();
    DfgPlan::default().run(&mut g1).unwrap();
    assert!(g1.nodes.iter().any(|n| {
        n.alive
            && matches!(n.op, IrOp::ArithAdd(l, r) if l.use_kind == UseKind::Int32 && r.use_kind == UseKind::Int32)
    }));

    let mut ovf_exits = ExitProfile::empty();
    ovf_exits.record(add_origin, ExitKind::Overflow);
    let mut g2 = base.clone();
    DfgPlan::with_exit_profile(ovf_exits).run(&mut g2).unwrap();
    assert!(g2.nodes.iter().any(|n| {
        n.alive
            && matches!(n.op, IrOp::ArithAdd(l, r) if l.use_kind == UseKind::DoubleRep && r.use_kind == UseKind::DoubleRep)
    }));

    let mut bad_type_exits = ExitProfile::empty();
    bad_type_exits.record(add_origin, ExitKind::BadType);
    let mut g3 = base.clone();
    DfgPlan::with_exit_profile(bad_type_exits)
        .run(&mut g3)
        .unwrap();
    assert!(g3
        .nodes
        .iter()
        .any(|n| n.alive && matches!(n.op, IrOp::ValueAdd(l, r) if l.use_kind == UseKind::Untyped && r.use_kind == UseKind::Untyped)));

    // Tight phase iteration budget triggers PlanError::BudgetExceeded cleanly.
    let loop_prog = script(
        "function sum(n) { let s = 0; let i = 0; while (i < n) { s = s + i; i++; } return s; } sum(5);",
    );
    loop_prog.execute_value(5_000).unwrap();
    let fblk = loop_prog.function_block(0).unwrap();
    let mut g_tight = build_ssa_graph_with_budget(
        &fblk,
        GraphBudget {
            max_blocks: 64,
            max_nodes: 1024,
            max_phase_iterations: 1,
        },
    )
    .unwrap();
    let err = DfgPlan::default().run(&mut g_tight).unwrap_err();
    assert!(matches!(err, PlanError::BudgetExceeded { limit: 1, .. }));
}
