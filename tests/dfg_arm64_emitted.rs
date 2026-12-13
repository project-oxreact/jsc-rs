// SPDX-License-Identifier: BSD-3-Clause
//! One checked emitted stream: frame movement, spill loads/stores, nested
//! calls, stack bounds and decoded execution.

use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, Location};
use jsc_rs::dfg::arm64_numeric::call_frame::{
    ArgKind, ArgLocation, CallFramePlan, FrameOp, SourceLocation, decode_frame_word,
};
use jsc_rs::dfg::arm64_numeric::call_sim::CallValue;
use jsc_rs::dfg::arm64_numeric::emitted::{
    EmittedCall, EmittedError, EmittedOp, EmittedProgram, caller_home, snapshot_value,
};
use jsc_rs::dfg::arm64_numeric::{BailoutKind, Condition, Fpr, Gpr, Instruction};

fn frame_program(
    plan: &CallFramePlan,
    body: Vec<EmittedOp>,
    result: Option<ArgKind>,
    stack_limit: u32,
) -> EmittedProgram {
    let mut ops: Vec<EmittedOp> = plan
        .prologue
        .iter()
        .copied()
        .map(EmittedOp::Frame)
        .collect();
    ops.extend(body);
    ops.extend(plan.epilogue.iter().copied().map(EmittedOp::Frame));
    EmittedProgram::new(ops, result, stack_limit)
}

#[test]
fn emitted_stream_moves_gp_fp_and_stack_arguments() {
    let plan = CallFramePlan::new(
        vec![ArgKind::Int32; 9],
        Some(ArgKind::Int32),
        Vec::new(),
        16,
    )
    .unwrap();
    let body = vec![
        EmittedOp::Frame(FrameOp::LdrGpr {
            dst: Gpr(2),
            offset: 16,
        }),
        EmittedOp::Dfg(Instruction::Mov32 {
            dst: Gpr(0),
            src: Gpr(2),
        }),
    ];
    let sources: Vec<SourceLocation> = (0..9)
        .map(|index| SourceLocation::Gpr(Gpr(index)))
        .collect();
    let mut ops: Vec<EmittedOp> = plan
        .prologue
        .iter()
        .copied()
        .map(EmittedOp::Frame)
        .collect();
    ops.extend(
        plan.marshal(&sources)
            .unwrap()
            .into_iter()
            .map(EmittedOp::Frame),
    );
    ops.extend(body);
    ops.extend(plan.epilogue.iter().copied().map(EmittedOp::Frame));
    let program = EmittedProgram::new(ops, Some(ArgKind::Int32), 4096);
    let mut inputs = Vec::new();
    for index in 0..9 {
        inputs.push((
            Location::Gpr(Gpr(index)),
            CallValue::Int32(index as i32 + 1),
        ));
    }
    let run = program.run_with_inputs(&inputs, 1).unwrap();
    assert_eq!(run.result, Some(CallValue::Int32(9)));
    assert!(program.decoded_roundtrip().is_ok());
    assert_eq!(plan.arg_locations[8], ArgLocation::Stack(16));
}

#[test]
fn emitted_nested_call_uses_real_caller_homes() {
    let callee_plan = CallFramePlan::new(
        vec![ArgKind::Int32, ArgKind::Double],
        Some(ArgKind::Int32),
        Vec::new(),
        0,
    )
    .unwrap();
    let callee = EmittedProgram::new(
        vec![EmittedOp::Dfg(Instruction::Mov32 {
            dst: Gpr(0),
            src: Gpr(0),
        })],
        Some(ArgKind::Int32),
        4096,
    );
    let call = EmittedCall {
        plan: callee_plan.clone(),
        sources: vec![SourceLocation::Gpr(Gpr(0)), SourceLocation::Fpr(Fpr(0))],
        callee: Box::new(callee),
        result: Some(Location::Gpr(Gpr(0))),
    };
    let parent_plan = CallFramePlan::new(
        vec![ArgKind::Int32, ArgKind::Double],
        Some(ArgKind::Int32),
        vec![jsc_rs::dfg::arm64_numeric::call_frame::CalleeSaved::Gpr(
            Gpr(19),
        )],
        0,
    )
    .unwrap();
    let mut ops: Vec<EmittedOp> = parent_plan
        .prologue
        .iter()
        .copied()
        .map(EmittedOp::Frame)
        .collect();
    ops.push(EmittedOp::Call(call));
    ops.extend(parent_plan.epilogue.iter().copied().map(EmittedOp::Frame));
    let parent = EmittedProgram::new(ops, Some(ArgKind::Int32), 4096);
    let run = parent
        .run_with_inputs(
            &[
                (Location::Gpr(Gpr(0)), CallValue::Int32(11)),
                (Location::Fpr(Fpr(0)), CallValue::Double(2.5)),
            ],
            2,
        )
        .unwrap();
    assert_eq!(run.result, Some(CallValue::Int32(11)));
    assert_eq!(run.calls, 1);
    assert!(parent.decoded_roundtrip().is_ok());
}

#[test]
fn emitted_spill_load_store_roundtrips() {
    let plan = CallFramePlan::new(Vec::new(), Some(ArgKind::Int32), Vec::new(), 16).unwrap();
    let body = vec![
        EmittedOp::Dfg(Instruction::StoreFrame32 {
            src: Gpr(0),
            slot: 0,
        }),
        EmittedOp::Dfg(Instruction::LoadFrame32 {
            dst: Gpr(0),
            slot: 0,
        }),
    ];
    let program = frame_program(&plan, body, Some(ArgKind::Int32), 4096);
    let run = program
        .run_with_inputs(&[(Location::Gpr(Gpr(0)), CallValue::Int32(7))], 1)
        .unwrap();
    assert_eq!(run.result, Some(CallValue::Int32(7)));
}

#[test]
fn emitted_stack_bounds_and_bailout_are_explicit() {
    let plan = CallFramePlan::new(Vec::new(), Some(ArgKind::Int32), Vec::new(), 4096).unwrap();
    let program = frame_program(&plan, Vec::new(), Some(ArgKind::Int32), 64);
    assert!(matches!(
        program.run_with_inputs(&[], 1),
        Err(EmittedError::StackBounds)
    ));

    let plan = CallFramePlan::new(Vec::new(), Some(ArgKind::Int32), Vec::new(), 0).unwrap();
    let body = vec![
        EmittedOp::Dfg(Instruction::Add32 {
            dst: Gpr(2),
            lhs: Gpr(0),
            rhs: Gpr(1),
        }),
        EmittedOp::Dfg(Instruction::BailoutIf(
            jsc_rs::dfg::arm64_numeric::BailoutPlan {
                kind: BailoutKind::Overflow,
                condition: Condition::Vs,
                recovery: jsc_rs::dfg::arm64_numeric::Recovery::None,
            },
        )),
    ];
    let program = frame_program(&plan, body, Some(ArgKind::Int32), 4096);
    let error = program
        .run_with_inputs(
            &[
                (Location::Gpr(Gpr(0)), CallValue::Int32(i32::MAX)),
                (Location::Gpr(Gpr(1)), CallValue::Int32(1)),
            ],
            1,
        )
        .unwrap_err();
    assert!(matches!(
        error,
        EmittedError::Bailout {
            kind: BailoutKind::Overflow,
            ..
        }
    ));
}

#[test]
fn caller_homes_and_signed_zero_snapshots_are_exact() {
    assert_eq!(caller_home(Location::Frame(2)), SourceLocation::Stack(16));
    let plan = CallFramePlan::new(Vec::new(), None, Vec::new(), 16).unwrap();
    let program = frame_program(&plan, Vec::new(), None, 4096);
    let run = program
        .run_with_inputs(&[(Location::Fpr(Fpr(0)), CallValue::Double(-0.0))], 1)
        .unwrap();
    let value = snapshot_value(&run.snapshot, Location::Fpr(Fpr(0)), ArgKind::Double).unwrap();
    assert_eq!(value, ExitValue::Double(-0.0));
    assert!(value.same_bits(ExitValue::Double(-0.0)));
}

#[test]
fn emitted_words_decode_independently() {
    let plan = CallFramePlan::new(
        vec![ArgKind::Int32; 9],
        Some(ArgKind::Int32),
        vec![jsc_rs::dfg::arm64_numeric::call_frame::CalleeSaved::Gpr(
            Gpr(19),
        )],
        16,
    )
    .unwrap();
    for word in plan.words() {
        assert_eq!(decode_frame_word(word).unwrap().word(), word);
    }
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn emitted_stream_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let plan =
        CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 16).unwrap();
    let body = vec![EmittedOp::Dfg(Instruction::Mov32 {
        dst: Gpr(0),
        src: Gpr(0),
    })];
    let program = frame_program(&plan, body, Some(ArgKind::Int32), 4096);
    const ROUNDS: usize = 2_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(
            program
                .run_with_inputs(&[(Location::Gpr(Gpr(0)), CallValue::Int32(3))], 1)
                .unwrap(),
        );
    }
    eprintln!(
        "arm64 emitted stream ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
