// SPDX-License-Identifier: BSD-3-Clause
//! Checked ARM64 numeric call frames: banks, stack arguments, saves,
//! alignment, prologue/epilogue words and exit reconstruction.

use std::collections::BTreeMap;

use jsc_rs::dfg::arm64_numeric::adapter::{Location, NumericKind};
use jsc_rs::dfg::arm64_numeric::call_frame::{
    ArgKind, ArgLocation, CallFramePlan, CalleeSaved, FrameOp, SourceLocation, decode_frame_word,
    refuse_effect,
};
use jsc_rs::dfg::arm64_numeric::exit::{
    Allocation, Block, ExitPoint, ExitSideTable, FrameLayout, FrameSlot, Op, Program, Terminator,
};
use jsc_rs::dfg::arm64_numeric::{BailoutKind, Condition, Fpr, Gpr, Machine, Recovery};

#[test]
fn prologue_and_epilogue_words_are_exact() {
    let plan = CallFramePlan::new(Vec::new(), None, Vec::new(), 16).unwrap();
    plan.validate().unwrap();
    assert_eq!(plan.frame_bytes, 16);
    assert_eq!(
        plan.words(),
        vec![
            0xa9bf_7bfd,
            0x9100_03fd,
            0xd100_43ff,
            0x9100_43ff,
            0xa8c1_7bfd,
            0xd65f_03c0,
        ]
    );
    assert_eq!(
        plan.apple_assembly(),
        vec![
            "stp x29, x30, [sp, #-16]!",
            "mov x29, sp",
            "sub sp, sp, #16",
            "add sp, sp, #16",
            "ldp x29, x30, [sp], #16",
            "ret",
        ]
    );
    for word in plan.words() {
        assert_eq!(decode_frame_word(word).unwrap().word(), word);
    }
}

#[test]
fn argument_banks_overflow_to_stack_arguments() {
    let mut args = Vec::new();
    for _ in 0..10 {
        args.push(ArgKind::Int32);
    }
    for _ in 0..10 {
        args.push(ArgKind::Double);
    }
    let plan = CallFramePlan::new(args, Some(ArgKind::Int32), Vec::new(), 0).unwrap();
    plan.validate().unwrap();
    assert_eq!(plan.arg_locations[0], ArgLocation::Gpr(Gpr(0)));
    assert_eq!(plan.arg_locations[7], ArgLocation::Gpr(Gpr(7)));
    assert_eq!(plan.arg_locations[8], ArgLocation::Stack(0));
    assert_eq!(plan.arg_locations[9], ArgLocation::Stack(8));
    assert_eq!(plan.arg_locations[10], ArgLocation::Fpr(Fpr(0)));
    assert_eq!(plan.arg_locations[17], ArgLocation::Fpr(Fpr(7)));
    assert_eq!(plan.arg_locations[18], ArgLocation::Stack(16));
    assert_eq!(plan.arg_locations[19], ArgLocation::Stack(24));
    assert_eq!(plan.stack_arg_bytes, 32);
    assert_eq!(plan.frame_bytes, 32);
    assert_eq!(plan.result_location, Some(Location::Gpr(Gpr(0))));
    assert_eq!(
        plan.setup
            .iter()
            .map(|op| match op {
                FrameOp::StrGpr { offset, .. } => *offset,
                _ => panic!("stack argument setup uses a GPR store"),
            })
            .collect::<Vec<_>>(),
        vec![0, 8, 16, 24]
    );

    let double =
        CallFramePlan::new(vec![ArgKind::Double], Some(ArgKind::Double), Vec::new(), 0).unwrap();
    assert_eq!(double.result_location, Some(Location::Fpr(Fpr(0))));
}

#[test]
fn callee_saves_and_alignment_are_checked() {
    let plan = CallFramePlan::new(
        vec![ArgKind::Int32],
        Some(ArgKind::Int32),
        vec![
            CalleeSaved::Gpr(Gpr(19)),
            CalleeSaved::Gpr(Gpr(20)),
            CalleeSaved::Fpr(Fpr(8)),
        ],
        8,
    )
    .unwrap();
    plan.validate().unwrap();
    assert_eq!(plan.local_bytes, 16);
    assert_eq!(plan.callee_save_bytes, 24);
    assert_eq!(plan.frame_bytes, 48);
    assert!(plan.frame_bytes.is_multiple_of(16));
    assert_eq!(
        plan.prologue,
        vec![
            FrameOp::StpFpLr,
            FrameOp::MovFpSp,
            FrameOp::SubSp(48),
            FrameOp::StrGpr {
                src: Gpr(19),
                offset: 16
            },
            FrameOp::StrGpr {
                src: Gpr(20),
                offset: 24
            },
            FrameOp::StrFpr {
                src: Fpr(8),
                offset: 32
            },
        ]
    );
    assert!(CallFramePlan::new(Vec::new(), None, vec![CalleeSaved::Gpr(Gpr(1))], 0).is_err());
}

#[test]
fn marshals_mixed_gp_fp_and_stack_arguments() {
    let mut args = Vec::new();
    for _ in 0..9 {
        args.push(ArgKind::Int32);
    }
    for _ in 0..9 {
        args.push(ArgKind::Double);
    }
    let plan = CallFramePlan::new(args, Some(ArgKind::Int32), Vec::new(), 0).unwrap();
    let mut sources = Vec::new();
    for index in 0..9 {
        sources.push(SourceLocation::Gpr(Gpr(index)));
    }
    for index in 0..9 {
        sources.push(SourceLocation::Fpr(Fpr(index)));
    }
    let ops = plan.marshal(&sources).unwrap();
    assert!(ops.contains(&FrameOp::StrGpr {
        src: Gpr(8),
        offset: 0
    }));
    assert!(ops.contains(&FrameOp::StrFpr {
        src: Fpr(8),
        offset: 8
    }));
    assert_eq!(plan.arg_locations[8], ArgLocation::Stack(0));
    assert_eq!(plan.arg_locations[17], ArgLocation::Stack(8));
    for op in &ops {
        assert_eq!(decode_frame_word(op.word()).unwrap(), *op);
    }
}

#[test]
fn marshal_breaks_register_cycles() {
    let plan = CallFramePlan::new(
        vec![ArgKind::Int32, ArgKind::Int32],
        Some(ArgKind::Int32),
        Vec::new(),
        0,
    )
    .unwrap();
    let ops = plan
        .marshal(&[SourceLocation::Gpr(Gpr(1)), SourceLocation::Gpr(Gpr(0))])
        .unwrap();
    assert_eq!(
        ops,
        vec![
            FrameOp::MovGpr {
                dst: Gpr(16),
                src: Gpr(1)
            },
            FrameOp::MovGpr {
                dst: Gpr(1),
                src: Gpr(0)
            },
            FrameOp::MovGpr {
                dst: Gpr(0),
                src: Gpr(16)
            },
        ]
    );
    assert_eq!(
        ops.iter().map(|op| op.word()).collect::<Vec<_>>(),
        vec![0xaa01_03f0, 0xaa00_03e1, 0xaa10_03e0]
    );

    let fpr = CallFramePlan::new(
        vec![ArgKind::Double, ArgKind::Double],
        Some(ArgKind::Double),
        Vec::new(),
        0,
    )
    .unwrap();
    let ops = fpr
        .marshal(&[SourceLocation::Fpr(Fpr(1)), SourceLocation::Fpr(Fpr(0))])
        .unwrap();
    assert!(ops.iter().all(|op| matches!(op, FrameOp::MovFpr { .. })));
    assert_eq!(ops.len(), 3);
}

#[test]
fn callee_saved_register_classes_are_checked() {
    assert!(CallFramePlan::gpr_is_callee_saved(Gpr(19)));
    assert!(CallFramePlan::gpr_is_callee_saved(Gpr(28)));
    assert!(!CallFramePlan::gpr_is_callee_saved(Gpr(18)));
    assert!(CallFramePlan::fpr_is_callee_saved(Fpr(8)));
    assert!(CallFramePlan::fpr_is_callee_saved(Fpr(15)));
    assert!(!CallFramePlan::fpr_is_callee_saved(Fpr(7)));
    assert!(CallFramePlan::gpr_is_caller_saved(Gpr(0)));
    assert!(CallFramePlan::fpr_is_caller_saved(Fpr(16)));
}

#[test]
fn marshal_rejects_mismatched_sources() {
    let plan = CallFramePlan::new(vec![ArgKind::Int32], None, Vec::new(), 0).unwrap();
    assert!(plan.marshal(&[]).is_err());
    assert!(plan.marshal(&[SourceLocation::Fpr(Fpr(0))]).is_err());
}

#[test]
fn nested_call_frames_stay_aligned() {
    let parent = CallFramePlan::new(vec![ArgKind::Int32], None, Vec::new(), 32).unwrap();
    let child = CallFramePlan::new(vec![ArgKind::Double], None, Vec::new(), 32).unwrap();
    assert_eq!(parent.child_stack_offset(), 32);
    assert_eq!(parent.nested_bytes(&child), 64);
    assert_eq!(parent.nested_bytes(&child) % 16, 0);
}

#[test]
fn decoder_roundtrips_every_frame_word() {
    let plan = CallFramePlan::new(
        vec![ArgKind::Int32; 10],
        Some(ArgKind::Int32),
        vec![CalleeSaved::Gpr(Gpr(19)), CalleeSaved::Fpr(Fpr(8))],
        16,
    )
    .unwrap();
    for word in plan.words() {
        let decoded = decode_frame_word(word).unwrap();
        assert_eq!(decoded.word(), word);
    }
}

#[test]
fn refuses_effects_outside_the_numeric_frame() {
    assert!(refuse_effect("int32").is_ok());
    assert!(refuse_effect("double").is_ok());
    assert!(refuse_effect("object property access").is_err());
    assert!(refuse_effect("string concatenation").is_err());
    assert!(refuse_effect("exception").is_err());
}

#[test]
fn frame_slots_reconstruct_exit_state() {
    let mut value_kinds = BTreeMap::new();
    value_kinds.insert(0, NumericKind::Int32);
    let program = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![Op::Const32 { dst: 0, value: 7 }],
            exits: vec![ExitPoint {
                id: 0,
                kind: BailoutKind::Overflow,
                condition: Condition::Vs,
                bytecode_offset: 1,
                after: 1,
                operands: vec![0],
                recovery: Recovery::None,
                speculation: None,
            }],
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![0],
    };
    let liveness = program.liveness().unwrap();
    let frame = FrameLayout {
        slots: vec![FrameSlot {
            index: 0,
            kind: NumericKind::Int32,
        }],
    };
    let allocation = Allocation {
        locations: BTreeMap::from([(0, Location::Frame(0))]),
        frame,
    };
    let table = ExitSideTable::build(
        &program,
        &liveness,
        &allocation,
        0,
        &program.blocks[0].exits[0],
    )
    .unwrap();
    let mut machine = Machine::new();
    machine.ensure_frame(1);
    machine.set_frame_u64(0, 7);
    let state = table.rebuild(&program, &allocation, &machine).unwrap();
    assert_eq!(
        state.values.get(&0),
        Some(&jsc_rs::dfg::arm64_numeric::adapter::ExitValue::Int32(7))
    );

    let plan = CallFramePlan::new(Vec::new(), None, Vec::new(), 16).unwrap();
    assert!(plan.local_bytes >= 2 * 8);
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn call_frame_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let args = vec![ArgKind::Int32; 12];
    const ROUNDS: usize = 2_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(CallFramePlan::new(args.clone(), Some(ArgKind::Int32), Vec::new(), 16).unwrap());
    }
    eprintln!(
        "arm64 call frame plan ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
