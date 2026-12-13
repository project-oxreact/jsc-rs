// SPDX-License-Identifier: BSD-3-Clause
//! Adapter tests: real DFG graphs select plans, bail out exactly and recover
//! live values; a mixed hot loop carries Int32, Int52 and double lanes.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, GraphPlan, MixedLoopPlan, NumericKind};
use jsc_rs::dfg::arm64_numeric::{BailoutKind, RunOutcome};
use jsc_rs::dfg::{
    AddOperandSpeculation, AddResultPrediction, ArithMode, NodeFlags, NodeKind, Prediction,
    ResultKind, SpeculatedType, build_function_graph,
};
use jsc_rs::interpreter::RuntimeValue;
use jsc_rs::values::ValueBits;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn function_constants(program: &Script) -> Vec<ValueBits> {
    let block = program.function_block(0).expect("function block");
    block
        .constants()
        .iter()
        .map(|value| match value {
            RuntimeValue::Scalar(word) => *word,
            _ => ValueBits::from_raw(0),
        })
        .collect()
}

fn interpreter_bits(program: &Script) -> ValueBits {
    let value = program.execute_value(1_000).unwrap();
    value.as_scalar().expect("scalar result")
}

#[test]
fn real_int32_graph_selects_checked_add_and_mul() {
    let program = script("function f(a,b){ let c = a + b; return c * 2 } f(1,2)");
    let expected = interpreter_bits(&program);
    assert_eq!(expected.as_i32(), Some(6));
    let graph = build_function_graph(&program, 0).unwrap();
    let plan = GraphPlan::lower(&graph, &function_constants(&program)).unwrap();
    assert_eq!(plan.result_kind, NumericKind::Int32);
    assert!(
        plan.nodes
            .iter()
            .all(|node| node.kind == NumericKind::Int32)
    );
    assert!(
        plan.bailouts
            .iter()
            .any(|edge| edge.kind == BailoutKind::Overflow)
    );
    let run = plan
        .run(&[ExitValue::Int32(1), ExitValue::Int32(2)])
        .unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.value, Some(ExitValue::Int32(6)));
    let encoded = plan.encode().unwrap();
    assert_eq!(encoded.words[0], 0x0b03_0041);
    assert_eq!(plan.apple_assembly()[0], "add w1, w2, w3");

    // Precise live sets: the add recovers its two aliases, the multiply only
    // the alias that carries the add result.
    let add_node = graph
        .nodes
        .iter()
        .position(|node| node.kind == NodeKind::ValueAdd)
        .unwrap();
    let mul_node = graph
        .nodes
        .iter()
        .position(|node| node.kind == NodeKind::ValueMul)
        .unwrap();
    let add_live: Vec<usize> = plan
        .bailouts
        .iter()
        .find(|edge| edge.node == add_node)
        .unwrap()
        .live
        .iter()
        .map(|value| value.node)
        .collect();
    let mul_live: Vec<usize> = plan
        .bailouts
        .iter()
        .find(|edge| edge.node == mul_node)
        .unwrap()
        .live
        .iter()
        .map(|value| value.node)
        .collect();
    assert_eq!(add_live, vec![4, 5]);
    assert_eq!(mul_live, vec![10, 11]);
}

#[test]
fn real_double_graph_selects_double_arithmetic() {
    let program = script("function f(a,b){ return (a + b) * 2.5 } f(1.5,2.5)");
    let expected = interpreter_bits(&program);
    assert_eq!(expected.as_number(), Some(10.0));
    let graph = build_function_graph(&program, 0).unwrap();
    let plan = GraphPlan::lower(&graph, &function_constants(&program)).unwrap();
    assert_eq!(plan.result_kind, NumericKind::Double);
    assert!(
        plan.nodes
            .iter()
            .all(|node| node.kind == NumericKind::Double)
    );
    let run = plan
        .run(&[ExitValue::Double(1.5), ExitValue::Double(2.5)])
        .unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.value, Some(ExitValue::Double(10.0)));
    let assembly = plan.apple_assembly();
    assert_eq!(assembly[0], "fadd d1, d2, d3");
    let encoded = plan.encode().unwrap();
    assert_eq!(encoded.words[0], 0x1e63_2841);
    assert!(encoded.words.contains(&0x1e64_0820));
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn adapter_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let program = script("function f(a,b){ let c = a + b; return c * 2 } f(1,2)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let plan = GraphPlan::lower(&graph, &function_constants(&program)).unwrap();
    let arguments = [ExitValue::Int32(1), ExitValue::Int32(2)];
    const ROUNDS: usize = 2_000;

    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(plan.run(&arguments).unwrap());
    }
    eprintln!(
        "arm64 graph adapter run ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );

    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(plan.encode().unwrap());
    }
    eprintln!(
        "arm64 graph adapter encode ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}

#[test]
fn int32_overflow_bails_out_and_recovers_operands() {
    let program = script("function f(a,b){ return a + b } f(1,2)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let plan = GraphPlan::lower(&graph, &function_constants(&program)).unwrap();
    let run = plan
        .run(&[ExitValue::Int32(i32::MAX), ExitValue::Int32(1)])
        .unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::Overflow));
    let edge = run.bailout.expect("overflow edge");
    assert_eq!(edge.kind, BailoutKind::Overflow);
    assert!(!edge.live.is_empty());
    assert!(
        run.recovered
            .iter()
            .any(|(_, value)| *value == ExitValue::Int32(i32::MAX))
    );
    assert!(
        run.recovered
            .iter()
            .any(|(_, value)| *value == ExitValue::Int32(1))
    );

    // The interpreter produces the double result that the bailout is guarding
    // against, so the exit state is the expected slow-path state.
    let program = script("function f(a,b){ return a + b } f(2147483647,1)");
    let slow = interpreter_bits(&program);
    assert_eq!(slow.as_number(), Some(2_147_483_648.0));
}

#[test]
fn real_graph_topology_selects_int52_when_prediction_says_so() {
    // The current prediction pass does not emit Int52Checked for this graph
    // shape, so attach the same prediction the pinned Int52 fixup would and
    // verify that the real graph's nodes still lower to the Int52 lane.
    let program = script("function f(a,b){ return a + b } f(1,2)");
    program.execute(1_000).unwrap();
    let mut graph = build_function_graph(&program, 0).unwrap();
    let add = graph
        .nodes
        .iter()
        .position(|node| node.kind == NodeKind::ValueAdd)
        .unwrap();
    graph.nodes[add].prediction = Some(Prediction::Add(AddResultPrediction {
        kind: ResultKind::Int52Checked,
        arith_mode: ArithMode::CheckOverflow,
        result: SpeculatedType::from_bits(SpeculatedType::INT52_ANY),
        flags: NodeFlags::empty(),
        operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
    }));
    let plan = GraphPlan::lower(&graph, &function_constants(&program)).unwrap();
    assert_eq!(plan.result_kind, NumericKind::Int52);
    let value = 1_i64 << 40;
    let run = plan
        .run(&[ExitValue::Int52(value), ExitValue::Int52(2)])
        .unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.value, Some(ExitValue::Int52(value + 2)));

    let run = plan
        .run(&[ExitValue::Int52(i64::MAX), ExitValue::Int52(1)])
        .unwrap();
    assert_eq!(run.outcome, RunOutcome::Bailed(BailoutKind::Int52Overflow));
    assert!(run.bailout.is_some());
}

#[test]
fn invalid_inputs_and_undefined_locals_are_rejected() {
    let program = script("function f(a,b){ return a + b } f(1,2)");
    program.execute(1_000).unwrap();
    let graph = build_function_graph(&program, 0).unwrap();
    let plan = GraphPlan::lower(&graph, &function_constants(&program)).unwrap();
    let error = plan.run(&[ExitValue::Int32(1)]).unwrap_err();
    assert!(error.to_string().contains("argument 1"));
    let error = plan
        .run(&[ExitValue::Int32(1), ExitValue::Double(2.0)])
        .unwrap_err();
    assert!(error.to_string().contains("expected Int32"));

    // An `undefined` local is a non-numeric constant in the real graph.
    let program = script("function f(){ let a; return a } f()");
    let graph = build_function_graph(&program, 0).unwrap();
    let error = GraphPlan::lower(&graph, &function_constants(&program)).unwrap_err();
    assert!(error.to_string().contains("not numeric"), "{error}");

    // A childless `GetLocal` is the explicit undefined-register case.
    use jsc_rs::baseline::VirtualRegister;
    use jsc_rs::dfg::{CodeOrigin, DfgGraph, Node};
    let graph = DfgGraph {
        constants: Default::default(),
        nodes: vec![
            Node {
                kind: NodeKind::GetLocal,
                origin: CodeOrigin::new(0),
                children: Vec::new(),
                def: Some(VirtualRegister::Local(0)),
                prediction: None,
            },
            Node {
                kind: NodeKind::Return,
                origin: CodeOrigin::new(1),
                children: vec![0],
                def: None,
                prediction: None,
            },
        ],
        definitions: Vec::new(),
        return_node: 1,
        num_locals: 1,
        num_parameters: 0,
    };
    let error = GraphPlan::lower(&graph, &[]).unwrap_err();
    assert!(error.to_string().contains("undefined local"), "{error}");
}

#[test]
fn mixed_hot_loop_carries_three_lanes_and_bails_exactly() {
    let plan = MixedLoopPlan::new(10, 0, 0);
    let run = plan.run().unwrap();
    assert_eq!(run.outcome, RunOutcome::Completed);
    assert_eq!(run.int32, Some(10));
    assert_eq!(run.int52, Some(10 * (1_i64 << 32)));
    assert_eq!(run.double, Some(5.0));
    let encoded = plan.encode().unwrap();
    assert!(encoded.bailout_offsets.len() == 2);
    assert!(encoded.words.len() >= 20);

    let overflow = MixedLoopPlan::new(1, i32::MAX, 0).run().unwrap();
    assert_eq!(overflow.outcome, RunOutcome::Bailed(BailoutKind::Overflow));
    assert_eq!(overflow.bailout.expect("overflow edge").live.len(), 4);

    let int52 = MixedLoopPlan::new(1, 0, i64::MAX).run().unwrap();
    assert_eq!(
        int52.outcome,
        RunOutcome::Bailed(BailoutKind::Int52Overflow)
    );
    assert!(
        int52
            .recovered
            .iter()
            .any(|(_, value)| matches!(value, ExitValue::Int52(_)))
    );
}
