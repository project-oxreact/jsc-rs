// SPDX-License-Identifier: BSD-3-Clause
//! Bounded nested direct-call simulation over checked AAPCS64 frames.

use jsc_rs::dfg::arm64_numeric::call_frame::{ArgKind, CallFramePlan, CalleeSaved};
use jsc_rs::dfg::arm64_numeric::call_sim::{
    CallBody, CallError, CallNode, CallOutcome, CallValue, ResultOp, decoded_roundtrip, simulate,
};
use jsc_rs::dfg::arm64_numeric::{Fpr, Gpr};

fn leaf(
    args: Vec<ArgKind>,
    result: ArgKind,
    value: CallValue,
    callee_saved: Vec<CalleeSaved>,
    local_bytes: u32,
) -> CallNode {
    let plan = CallFramePlan::new(args, Some(result), callee_saved, local_bytes).unwrap();
    let values = plan
        .args
        .iter()
        .enumerate()
        .map(|(index, kind)| match kind {
            ArgKind::Int32 | ArgKind::Int52 => CallValue::Int32(index as i32 + 1),
            ArgKind::Double => CallValue::Double(index as f64 + 0.5),
        })
        .collect();
    CallNode {
        plan,
        args: values,
        body: CallBody::Leaf(value),
    }
}

#[test]
fn nested_direct_calls_marshal_and_return() {
    let child = leaf(
        vec![ArgKind::Int32, ArgKind::Double],
        ArgKind::Int32,
        CallValue::Int32(7),
        vec![CalleeSaved::Gpr(Gpr(19)), CalleeSaved::Fpr(Fpr(8))],
        16,
    );
    let parent_plan = CallFramePlan::new(
        vec![ArgKind::Int32, ArgKind::Double],
        Some(ArgKind::Int32),
        vec![CalleeSaved::Gpr(Gpr(20))],
        16,
    )
    .unwrap();
    let parent = CallNode {
        plan: parent_plan,
        args: vec![CallValue::Int32(10), CallValue::Double(2.5)],
        body: CallBody::Call {
            callee: Box::new(child),
            op: ResultOp::AddInt32,
        },
    };
    assert!(decoded_roundtrip(&parent.plan));
    if let CallBody::Call { callee, .. } = &parent.body {
        assert!(decoded_roundtrip(&callee.plan));
    }
    let simulation = simulate(&parent, 2).unwrap();
    assert_eq!(simulation.outcome, CallOutcome::Return);
    assert_eq!(simulation.result, Some(CallValue::Int32(17)));
    assert_eq!(simulation.calls, 2);
    assert_eq!(
        simulation
            .snapshot
            .callee_saved
            .get(&CalleeSaved::Gpr(Gpr(20))),
        Some(&CallValue::Int32(1))
    );
}

#[test]
fn nested_calls_keep_stack_arguments_and_callee_saves() {
    let mut args = vec![ArgKind::Int32; 9];
    args.push(ArgKind::Double);
    let child = leaf(
        args,
        ArgKind::Int32,
        CallValue::Int32(5),
        vec![CalleeSaved::Gpr(Gpr(19))],
        0,
    );
    let parent_plan = CallFramePlan::new(
        vec![ArgKind::Int32; 9],
        Some(ArgKind::Int32),
        vec![CalleeSaved::Gpr(Gpr(20))],
        0,
    )
    .unwrap();
    let parent = CallNode {
        plan: parent_plan,
        args: vec![CallValue::Int32(3); 9],
        body: CallBody::Call {
            callee: Box::new(child),
            op: ResultOp::Identity,
        },
    };
    let simulation = simulate(&parent, 2).unwrap();
    assert_eq!(simulation.result, Some(CallValue::Int32(5)));
    assert_eq!(
        simulation.snapshot.stack.get(&0),
        Some(&CallValue::Int32(3))
    );
}

#[test]
fn exception_exit_reconstructs_parent_frame() {
    let child_plan = CallFramePlan::new(
        vec![ArgKind::Int32],
        Some(ArgKind::Int32),
        vec![CalleeSaved::Gpr(Gpr(19))],
        0,
    )
    .unwrap();
    let child = CallNode {
        plan: child_plan,
        args: vec![CallValue::Int32(1)],
        body: CallBody::Throw,
    };
    let parent_plan = CallFramePlan::new(
        vec![ArgKind::Int32],
        Some(ArgKind::Int32),
        vec![CalleeSaved::Gpr(Gpr(20)), CalleeSaved::Fpr(Fpr(8))],
        16,
    )
    .unwrap();
    let parent = CallNode {
        plan: parent_plan,
        args: vec![CallValue::Int32(9)],
        body: CallBody::Call {
            callee: Box::new(child),
            op: ResultOp::AddInt32,
        },
    };
    let simulation = simulate(&parent, 2).unwrap();
    assert_eq!(simulation.outcome, CallOutcome::Exception);
    assert_eq!(simulation.result, None);
    assert_eq!(
        simulation
            .snapshot
            .callee_saved
            .get(&CalleeSaved::Gpr(Gpr(20))),
        Some(&CallValue::Int32(1))
    );
    assert_eq!(
        simulation
            .snapshot
            .callee_saved
            .get(&CalleeSaved::Fpr(Fpr(8))),
        Some(&CallValue::Int32(2))
    );
    assert_eq!(simulation.snapshot.gpr.get(&20), Some(&CallValue::Int32(1)));
}

#[test]
fn exact_fuel_and_bounded_failures() {
    let leaf_node = leaf(
        vec![ArgKind::Int32],
        ArgKind::Int32,
        CallValue::Int32(1),
        Vec::new(),
        0,
    );
    let middle_plan =
        CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0).unwrap();
    let middle = CallNode {
        plan: middle_plan,
        args: vec![CallValue::Int32(1)],
        body: CallBody::Call {
            callee: Box::new(leaf_node.clone()),
            op: ResultOp::AddInt32,
        },
    };
    let root_plan =
        CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 0).unwrap();
    let root = CallNode {
        plan: root_plan,
        args: vec![CallValue::Int32(1)],
        body: CallBody::Call {
            callee: Box::new(middle),
            op: ResultOp::AddInt32,
        },
    };
    assert!(simulate(&root, 3).is_ok());
    assert!(matches!(simulate(&root, 2), Err(CallError::FuelExhausted)));

    let mut invalid = root.clone();
    invalid.plan.frame_bytes = 15;
    assert!(matches!(
        simulate(&invalid, 4),
        Err(CallError::InvalidLayout(_))
    ));

    let mut mismatch = root.clone();
    mismatch.args.clear();
    assert!(matches!(
        simulate(&mismatch, 4),
        Err(CallError::TypeMismatch)
    ));
}

#[test]
fn exception_and_fuel_are_reported_separately() {
    let plan = CallFramePlan::new(vec![ArgKind::Int32], None, Vec::new(), 0).unwrap();
    let throw = CallNode {
        plan,
        args: vec![CallValue::Int32(1)],
        body: CallBody::Throw,
    };
    let simulation = simulate(&throw, 1).unwrap();
    assert_eq!(simulation.outcome, CallOutcome::Exception);
    assert!(matches!(simulate(&throw, 0), Err(CallError::FuelExhausted)));
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn nested_call_simulation_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let leaf_node = leaf(
        vec![ArgKind::Int32],
        ArgKind::Int32,
        CallValue::Int32(1),
        Vec::new(),
        0,
    );
    const ROUNDS: usize = 2_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(simulate(&leaf_node, 1).unwrap());
    }
    eprintln!(
        "arm64 nested call simulation ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
