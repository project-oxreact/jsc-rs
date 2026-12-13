// SPDX-License-Identifier: BSD-3-Clause
//! Deopt from a bailing callee into the caller at an exact guard PC.

use std::collections::BTreeMap;

use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, Location, NumericKind};
use jsc_rs::dfg::arm64_numeric::call_frame::{
    ArgKind, CallFramePlan, SourceLocation, decode_frame_word,
};
use jsc_rs::dfg::arm64_numeric::deopt::{CallerHome, CallerLive, DeoptError, DeoptPlan, deopt};
use jsc_rs::dfg::arm64_numeric::emitted::EmittedSnapshot;
use jsc_rs::dfg::arm64_numeric::exit::{
    Allocation, Block, ExitPoint, ExitSideTable, FrameLayout, FrameSlot, Op, Program, Terminator,
};
use jsc_rs::dfg::arm64_numeric::{BailoutKind, Condition, Fpr, Gpr, Recovery};

fn callee_program() -> (Program, ExitSideTable) {
    let mut value_kinds = BTreeMap::new();
    value_kinds.insert(0, NumericKind::Int32);
    value_kinds.insert(1, NumericKind::Int52);
    value_kinds.insert(2, NumericKind::Double);
    let program = Program {
        entry: 0,
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![
                Op::Const32 { dst: 0, value: 7 },
                Op::Const64 { dst: 1, value: 123 },
                Op::ConstDouble {
                    dst: 2,
                    value: -0.0,
                },
            ],
            exits: vec![ExitPoint {
                id: 0,
                kind: BailoutKind::Overflow,
                condition: Condition::Vs,
                bytecode_offset: 3,
                after: 3,
                operands: vec![0, 1, 2],
                recovery: Recovery::None,
                speculation: None,
            }],
            terminator: Terminator::Return,
        }],
        value_kinds,
        result_values: vec![2],
    };
    let liveness = program.liveness().unwrap();
    let frame = FrameLayout {
        slots: vec![FrameSlot {
            index: 0,
            kind: NumericKind::Int32,
        }],
    };
    let allocation = Allocation {
        locations: BTreeMap::from([
            (0, Location::Frame(0)),
            (1, Location::Gpr(Gpr(1))),
            (2, Location::Fpr(Fpr(0))),
        ]),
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
    (program, table)
}

fn snapshots() -> (EmittedSnapshot, EmittedSnapshot) {
    let mut callee = EmittedSnapshot {
        gpr: [0; 32],
        fpr: [0; 32],
        frame: vec![7],
        stack: BTreeMap::new(),
        sp: 4080,
        fp: 4064,
    };
    callee.gpr[1] = 123;
    callee.fpr[0] = (-0.0_f64).to_bits();
    let mut caller = EmittedSnapshot {
        gpr: [0; 32],
        fpr: [0; 32],
        frame: Vec::new(),
        stack: BTreeMap::from([(4096 + 16, 9)]),
        sp: 4096,
        fp: 4080,
    };
    caller.gpr[0] = 5;
    caller.fpr[1] = 2.5_f64.to_bits();
    (callee, caller)
}

fn deopt_plan(program: Program, table: ExitSideTable) -> DeoptPlan {
    DeoptPlan {
        guard_pc: table.position.index as usize,
        caller_live: vec![
            CallerLive {
                value: 10,
                kind: ArgKind::Int32,
                home: CallerHome::Register(Location::Gpr(Gpr(0))),
            },
            CallerLive {
                value: 11,
                kind: ArgKind::Double,
                home: CallerHome::Register(Location::Fpr(Fpr(1))),
            },
            CallerLive {
                value: 12,
                kind: ArgKind::Int32,
                home: CallerHome::Stack(16),
            },
        ],
        callee: table,
        program,
        caller_sp: 4096,
        caller_fp: 4080,
    }
}

#[test]
fn deopt_reconstructs_mixed_callee_and_caller_values() {
    let (program, table) = callee_program();
    let plan = deopt_plan(program, table);
    let (callee, caller) = snapshots();
    let result = deopt(&plan, &callee, &caller).unwrap();
    assert_eq!(result.guard_pc, plan.guard_pc);
    assert_eq!(result.sp, 4096);
    assert_eq!(result.fp, 4080);
    assert_eq!(result.callee_values.get(&0), Some(&ExitValue::Int32(7)));
    assert_eq!(result.callee_values.get(&1), Some(&ExitValue::Int52(123)));
    assert!(
        result
            .callee_values
            .get(&2)
            .is_some_and(|value| value.same_bits(ExitValue::Double(-0.0)))
    );
    assert_eq!(result.caller_values.get(&10), Some(&ExitValue::Int32(5)));
    assert_eq!(result.caller_values.get(&11), Some(&ExitValue::Double(2.5)));
    assert_eq!(result.caller_values.get(&12), Some(&ExitValue::Int32(9)));
}

#[test]
fn deopt_checks_the_exact_guard_pc() {
    let (program, table) = callee_program();
    let mut plan = deopt_plan(program, table);
    plan.guard_pc += 1;
    let (callee, caller) = snapshots();
    assert!(matches!(
        deopt(&plan, &callee, &caller),
        Err(DeoptError::WrongGuard { .. })
    ));
}

#[test]
fn deopt_rejects_missing_and_mismatched_caller_homes() {
    let (program, table) = callee_program();
    let plan = deopt_plan(program, table);
    let (callee, mut caller) = snapshots();
    caller.stack.clear();
    assert!(matches!(
        deopt(&plan, &callee, &caller),
        Err(DeoptError::MissingCallerValue(12))
    ));

    let (program, table) = callee_program();
    let mut plan = deopt_plan(program, table);
    plan.caller_live[0].kind = ArgKind::Double;
    let (callee, caller) = snapshots();
    assert!(matches!(
        deopt(&plan, &callee, &caller),
        Err(DeoptError::TypeMismatch(10))
    ));
}

#[test]
fn deopt_rejects_invalid_layout_and_bad_frame() {
    let (program, table) = callee_program();
    let mut plan = deopt_plan(program, table);
    plan.caller_sp = u32::MAX;
    let (callee, caller) = snapshots();
    assert!(matches!(
        deopt(&plan, &callee, &caller),
        Err(DeoptError::InvalidLayout)
    ));

    let (program, table) = callee_program();
    let plan = deopt_plan(program, table);
    let (mut callee, caller) = snapshots();
    callee.frame.clear();
    assert!(matches!(
        deopt(&plan, &callee, &caller),
        Err(DeoptError::Callee(_))
    ));
}

#[test]
fn deopt_frame_words_and_homes_are_checked() {
    let (_, table) = callee_program();
    assert_eq!(table.frame.kind(0), Some(NumericKind::Int32));
    let plan =
        CallFramePlan::new(vec![ArgKind::Int32], Some(ArgKind::Int32), Vec::new(), 16).unwrap();
    for word in plan.words() {
        assert_eq!(decode_frame_word(word).unwrap().word(), word);
    }
    let ops = plan.marshal(&[SourceLocation::Gpr(Gpr(0))]).unwrap();
    assert!(ops.is_empty());
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn deopt_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let (program, table) = callee_program();
    let plan = deopt_plan(program, table);
    let (callee, caller) = snapshots();
    const ROUNDS: usize = 2_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(deopt(&plan, &callee, &caller).unwrap());
    }
    eprintln!(
        "arm64 deopt reconstruction ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}
