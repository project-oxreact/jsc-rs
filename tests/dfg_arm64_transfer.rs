// SPDX-License-Identifier: BSD-3-Clause
//! Multi-loop transfer: cold prefix, precise live-value capture at each
//! backedge header, OSR-style resume, bounded budgets and nested calls.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::arm64_numeric::adapter::ExitValue;
use jsc_rs::dfg::arm64_numeric::call_frame::{ArgKind, CallFramePlan, CalleeSaved};
use jsc_rs::dfg::arm64_numeric::call_sim::{CallBody, CallNode, CallValue, ResultOp};
use jsc_rs::dfg::arm64_numeric::interval::LoweredIntervalPlan;
use jsc_rs::dfg::arm64_numeric::transfer::{LoopTransferPlan, TransferError};
use jsc_rs::dfg::arm64_numeric::{Gpr, MachineError};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn two_loops() -> Script {
    script(
        "function f(n){ var s=0; for(var i=0;i<n;i++) s+=i; for(var j=0;j<n;j++) s+=j; return s } f(5)",
    )
}

fn pressured_two_loops() -> Script {
    script(
        "function f(n){ var a=0,b=0,c=0; \
         for(var i=0;i<n;i++){ a+=i; b+=a; c+=b } \
         for(var j=0;j<n;j++){ a+=j; b+=a; c+=b } \
         return a+b+c } f(4)",
    )
}

fn nested_call() -> CallNode {
    let child = CallNode {
        plan: CallFramePlan::new(
            vec![ArgKind::Int32],
            Some(ArgKind::Int32),
            vec![CalleeSaved::Gpr(Gpr(19))],
            0,
        )
        .unwrap(),
        args: vec![CallValue::Int32(7)],
        body: CallBody::Leaf(CallValue::Int32(7)),
    };
    CallNode {
        plan: CallFramePlan::new(
            vec![ArgKind::Int32],
            Some(ArgKind::Int32),
            vec![CalleeSaved::Gpr(Gpr(20))],
            0,
        )
        .unwrap(),
        args: vec![CallValue::Int32(10)],
        body: CallBody::Call {
            callee: Box::new(child),
            op: ResultOp::AddInt32,
        },
    }
}

#[test]
fn transfers_across_two_real_loop_headers() {
    let program = two_loops();
    let transfer = LoopTransferPlan::from_script(&program).unwrap();
    assert_eq!(transfer.stages.len(), 2);
    assert!(transfer.compile_instructions > 0);
    assert!(transfer.compile_words > 0);
    let expected = program
        .execute_value(10_000)
        .unwrap()
        .as_scalar()
        .unwrap()
        .as_i32()
        .unwrap();
    let run = transfer.run(5, &[256, 256]).unwrap();
    assert_eq!(run.result, ExitValue::Int32(expected));
    assert_eq!(run.stages, 2);
    assert!(run.steps > 0);

    let interval = LoweredIntervalPlan::compile(transfer.plan.program.clone()).unwrap();
    let mut inputs = std::collections::BTreeMap::new();
    inputs.insert(transfer.input_value, ExitValue::Int32(5));
    let cold = interval.run_with_inputs(&inputs).unwrap();
    assert_eq!(
        cold.values.get(&transfer.plan.program.result_values[0]),
        Some(&run.result)
    );
}

#[test]
fn mixed_pressure_transfer_matches_the_interpreter() {
    let program = pressured_two_loops();
    let transfer = LoopTransferPlan::from_script(&program).unwrap();
    assert!(transfer.stages.len() >= 2);
    let expected = program
        .execute_value(10_000)
        .unwrap()
        .as_scalar()
        .unwrap()
        .as_i32()
        .unwrap();
    let shared = transfer.stages[0].live.values().any(|first| {
        transfer.stages[1]
            .live
            .values()
            .any(|second| first == second)
    });
    assert!(shared, "pressure stages should alias register homes");
    let run = transfer.run(4, &[512, 512]).unwrap();
    assert_eq!(run.result, ExitValue::Int32(expected));
}

#[test]
fn small_budgets_and_budget_shape_are_typed() {
    let transfer = LoopTransferPlan::from_script(&two_loops()).unwrap();
    assert!(matches!(
        transfer.run(5, &[1]),
        Err(TransferError::BudgetMismatch { .. })
    ));
    match transfer.run(5, &[2, 2]).unwrap_err() {
        TransferError::Machine(MachineError::StepLimit { .. }) => {}
        other => panic!("expected a typed step limit, got {other:?}"),
    }
}

#[test]
fn infinite_loop_is_stopped_by_the_budget() {
    let program = script("function f(n){ var i=0; for(;i<1;i=i){} return i } f(0)");
    let transfer = LoopTransferPlan::from_script(&program).unwrap();
    match transfer.run(0, &[16]) {
        Err(TransferError::Machine(MachineError::StepLimit { .. })) => {}
        Err(other) => panic!("expected a step limit, got {other:?}"),
        Ok(run) => panic!("infinite loop completed with {:?}", run.result),
    }
}

#[test]
fn transfer_measures_nested_bounded_calls() {
    let transfer = LoopTransferPlan::from_script(&two_loops()).unwrap();
    let call = nested_call();
    let run = transfer.run_with_calls(3, &[256, 256], &call, 4).unwrap();
    assert_eq!(run.calls, 2);
    assert_eq!(run.result, ExitValue::Int32(6));
    assert_eq!(run.call_result, Some(CallValue::Int32(17)));

    let error = transfer
        .run_with_calls(3, &[256, 256], &call, 1)
        .unwrap_err();
    assert!(matches!(error, TransferError::Call(_)));
}

#[test]
fn transfer_does_not_replay_the_first_loop() {
    // A replay of the first loop would double its contribution.
    let transfer = LoopTransferPlan::from_script(&two_loops()).unwrap();
    let run = transfer.run(5, &[256, 256]).unwrap();
    assert_eq!(run.result, ExitValue::Int32(20));
    let once = LoopTransferPlan::from_script(&two_loops())
        .unwrap()
        .run(5, &[256, 256])
        .unwrap();
    assert_eq!(run.result, once.result);
    assert_eq!(run.steps, once.steps);
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn transfer_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let program = two_loops();
    let compile_start = Instant::now();
    let transfer = LoopTransferPlan::from_script(&program).unwrap();
    let compile = compile_start.elapsed();
    const ROUNDS: usize = 2_000;
    let run_start = Instant::now();
    let mut steps = 0;
    for _ in 0..ROUNDS {
        let run = black_box(transfer.run(5, &[256, 256]).unwrap());
        steps = run.steps;
    }
    let execution = run_start.elapsed();
    eprintln!(
        "arm64 transfer compile {:.1} us | execute {:.1} ns/op | {} instructions | {} words | {} steps",
        compile.as_nanos() as f64 / 1_000.0,
        execution.as_nanos() as f64 / ROUNDS as f64,
        transfer.compile_instructions,
        transfer.compile_words,
        steps,
    );
}

#[test]
fn nested_call_depth_and_exception_are_bounded() {
    let leaf = CallNode {
        plan: CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0)
            .unwrap(),
        args: vec![CallValue::Int32(1)],
        body: CallBody::Leaf(CallValue::Int32(1)),
    };
    let mid = CallNode {
        plan: CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0)
            .unwrap(),
        args: vec![CallValue::Int32(2)],
        body: CallBody::Call {
            callee: Box::new(leaf),
            op: ResultOp::AddInt32,
        },
    };
    let root = CallNode {
        plan: CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0)
            .unwrap(),
        args: vec![CallValue::Int32(3)],
        body: CallBody::Call {
            callee: Box::new(mid),
            op: ResultOp::AddInt32,
        },
    };
    let transfer = LoopTransferPlan::from_script(&two_loops()).unwrap();
    let run = transfer.run_with_calls(2, &[256, 256], &root, 3).unwrap();
    assert_eq!(run.calls, 3);
    assert_eq!(run.call_result, Some(CallValue::Int32(6)));
    assert!(matches!(
        transfer.run_with_calls(2, &[256, 256], &root, 2),
        Err(TransferError::Call(_))
    ));

    let throwing = CallNode {
        plan: CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0)
            .unwrap(),
        args: vec![CallValue::Int32(0)],
        body: CallBody::Throw,
    };
    let exit = transfer
        .run_with_calls(2, &[256, 256], &throwing, 1)
        .unwrap();
    assert_eq!(exit.calls, 1);
    assert_eq!(exit.call_result, None);
}
