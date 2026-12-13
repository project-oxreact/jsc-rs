// SPDX-License-Identifier: BSD-3-Clause
//! Precise CFG liveness, register reuse, parallel shuffles and exit side
//! tables for the ARM64 numeric plans.

use std::collections::BTreeSet;

use jsc_rs::dfg::arm64_numeric::adapter::{ExitValue, Location, NumericKind};
use jsc_rs::dfg::arm64_numeric::encode::encode;
use jsc_rs::dfg::arm64_numeric::exit::{
    Block, ExitPoint, ExitSideTable, Move, Op, Phi, PhiInput, Program, ProgramError,
    RecoveryTechnique, SpeculationRecovery, Terminator, lower_parallel_moves,
};
use jsc_rs::dfg::arm64_numeric::{
    BailoutKind, Condition, Fpr, Gpr, Machine, Recovery, apple_assembly,
};

fn kind(kind: NumericKind, value: u32) -> (u32, NumericKind) {
    (value, kind)
}

fn loop_program() -> Program {
    let mut value_kinds = std::collections::BTreeMap::new();
    for (value, value_kind) in [
        kind(NumericKind::Int32, 0), // i0
        kind(NumericKind::Int32, 1), // sum0
        kind(NumericKind::Int32, 2), // limit
        kind(NumericKind::Int32, 3), // one
        kind(NumericKind::Int32, 4), // i
        kind(NumericKind::Int32, 5), // sum
        kind(NumericKind::Int32, 6), // i_next
        kind(NumericKind::Int32, 7), // sum_next
    ] {
        value_kinds.insert(value, value_kind);
    }
    Program {
        entry: 0,
        value_kinds,
        result_values: Vec::new(),
        blocks: vec![
            Block {
                id: 0,
                bytecode_offset: 0,
                phis: Vec::new(),
                instructions: vec![
                    Op::Const32 { dst: 0, value: 0 },
                    Op::Const32 { dst: 1, value: 0 },
                    Op::Const32 { dst: 2, value: 10 },
                    Op::Const32 { dst: 3, value: 1 },
                ],
                exits: Vec::new(),
                terminator: Terminator::Jump(1),
            },
            Block {
                id: 1,
                bytecode_offset: 10,
                phis: vec![
                    Phi {
                        dst: 4,
                        inputs: vec![
                            PhiInput { from: 0, value: 0 },
                            PhiInput { from: 2, value: 6 },
                        ],
                    },
                    Phi {
                        dst: 5,
                        inputs: vec![
                            PhiInput { from: 0, value: 1 },
                            PhiInput { from: 2, value: 7 },
                        ],
                    },
                ],
                instructions: vec![Op::Cmp32 { lhs: 4, rhs: 2 }],
                exits: Vec::new(),
                terminator: Terminator::Branch {
                    condition: Condition::Ge,
                    taken: 3,
                    fallthrough: 2,
                },
            },
            Block {
                id: 2,
                bytecode_offset: 20,
                phis: Vec::new(),
                instructions: vec![
                    Op::Add32 {
                        dst: 7,
                        lhs: 5,
                        rhs: 4,
                    },
                    Op::Add32 {
                        dst: 6,
                        lhs: 4,
                        rhs: 3,
                    },
                ],
                exits: Vec::new(),
                terminator: Terminator::Jump(1),
            },
            Block {
                id: 3,
                bytecode_offset: 30,
                phis: Vec::new(),
                instructions: Vec::new(),
                exits: Vec::new(),
                terminator: Terminator::Return,
            },
        ],
    }
}

#[test]
fn liveness_tracks_phi_edges_and_backedges() {
    let program = loop_program();
    program.validate().unwrap();
    let liveness = program.liveness().unwrap();

    assert_eq!(liveness.live_in[0], BTreeSet::new());
    assert!(liveness.live_out[0].contains(&0));
    assert!(liveness.live_out[0].contains(&1));
    assert!(liveness.live_out[0].contains(&2));
    assert!(liveness.live_out[0].contains(&3));

    // Header phi results are defined at the head, so they are not live-in.
    assert!(!liveness.live_in[1].contains(&4));
    assert!(!liveness.live_in[1].contains(&5));
    assert!(liveness.live_in[1].contains(&2));
    assert!(liveness.live_in[1].contains(&3));

    // The backedge carries the next values and keeps the loop values live.
    assert!(liveness.live_in[2].contains(&4));
    assert!(liveness.live_in[2].contains(&5));
    assert!(liveness.live_out[2].contains(&6));
    assert!(liveness.live_out[2].contains(&7));
    assert!(liveness.live_out[2].contains(&2));
    assert!(liveness.live_out[2].contains(&3));
}

#[test]
fn allocation_reuses_dead_temporaries() {
    let mut value_kinds = std::collections::BTreeMap::new();
    for value in 0..5 {
        value_kinds.insert(value, NumericKind::Int32);
    }
    let program = Program {
        entry: 0,
        value_kinds,
        result_values: Vec::new(),
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 0,
            phis: Vec::new(),
            instructions: vec![
                Op::Const32 { dst: 0, value: 1 },
                Op::Const32 { dst: 1, value: 2 },
                Op::Add32 {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                },
                Op::Add32 {
                    dst: 3,
                    lhs: 2,
                    rhs: 2,
                },
                Op::Add32 {
                    dst: 4,
                    lhs: 3,
                    rhs: 3,
                },
            ],
            exits: Vec::new(),
            terminator: Terminator::Return,
        }],
    };
    let liveness = program.liveness().unwrap();
    let allocation = program.allocate(&liveness).unwrap();
    assert_eq!(allocation.location(0), Some(Location::Gpr(Gpr(0))));
    assert_eq!(allocation.location(1), Some(Location::Gpr(Gpr(1))));
    assert_eq!(allocation.location(2), allocation.location(0));
    assert_eq!(allocation.location(3), allocation.location(0));
    assert_eq!(allocation.location(4), allocation.location(0));
}

#[test]
fn parallel_moves_handle_swaps_and_cycles() {
    let swap = [
        Move {
            dst: Location::Gpr(Gpr(0)),
            src: Location::Gpr(Gpr(1)),
            kind: NumericKind::Int32,
        },
        Move {
            dst: Location::Gpr(Gpr(1)),
            src: Location::Gpr(Gpr(0)),
            kind: NumericKind::Int32,
        },
    ];
    let code = lower_parallel_moves(&swap).unwrap();
    assert_eq!(
        apple_assembly(&code),
        vec!["mov w26, w1", "mov w1, w0", "mov w0, w26"]
    );
    let encoded = encode(&code).unwrap();
    assert_eq!(encoded.words, vec![0x2a01_03fa, 0x2a00_03e1, 0x2a1a_03e0]);
    let mut machine = Machine::new();
    machine.set_u64(Gpr(0), 1);
    machine.set_u64(Gpr(1), 2);
    machine.run(&code).unwrap();
    assert_eq!(machine.u64(Gpr(0)), 2);
    assert_eq!(machine.u64(Gpr(1)), 1);

    let cycle = [
        Move {
            dst: Location::Gpr(Gpr(0)),
            src: Location::Gpr(Gpr(1)),
            kind: NumericKind::Int52,
        },
        Move {
            dst: Location::Gpr(Gpr(1)),
            src: Location::Gpr(Gpr(2)),
            kind: NumericKind::Int52,
        },
        Move {
            dst: Location::Gpr(Gpr(2)),
            src: Location::Gpr(Gpr(0)),
            kind: NumericKind::Int52,
        },
    ];
    let code = lower_parallel_moves(&cycle).unwrap();
    let mut machine = Machine::new();
    machine.set_u64(Gpr(0), 10);
    machine.set_u64(Gpr(1), 20);
    machine.set_u64(Gpr(2), 30);
    machine.run(&code).unwrap();
    assert_eq!(machine.u64(Gpr(0)), 20);
    assert_eq!(machine.u64(Gpr(1)), 30);
    assert_eq!(machine.u64(Gpr(2)), 10);

    let fpr_swap = [
        Move {
            dst: Location::Fpr(Fpr(0)),
            src: Location::Fpr(Fpr(1)),
            kind: NumericKind::Double,
        },
        Move {
            dst: Location::Fpr(Fpr(1)),
            src: Location::Fpr(Fpr(0)),
            kind: NumericKind::Double,
        },
    ];
    let code = lower_parallel_moves(&fpr_swap).unwrap();
    let mut machine = Machine::new();
    machine.set_f64(Fpr(0), 1.5);
    machine.set_f64(Fpr(1), 2.5);
    machine.run(&code).unwrap();
    assert_eq!(machine.f64(Fpr(0)), 2.5);
    assert_eq!(machine.f64(Fpr(1)), 1.5);
}

fn exit_program() -> Program {
    let mut value_kinds = std::collections::BTreeMap::new();
    value_kinds.insert(0, NumericKind::Int32);
    value_kinds.insert(1, NumericKind::Int32);
    value_kinds.insert(2, NumericKind::Int32);
    Program {
        entry: 0,
        value_kinds,
        result_values: Vec::new(),
        blocks: vec![Block {
            id: 0,
            bytecode_offset: 100,
            phis: Vec::new(),
            instructions: vec![
                Op::Const32 { dst: 0, value: 7 },
                Op::Const32 { dst: 1, value: 3 },
                Op::Add32 {
                    dst: 2,
                    lhs: 0,
                    rhs: 1,
                },
            ],
            exits: vec![
                ExitPoint {
                    id: 0,
                    kind: BailoutKind::BadType,
                    condition: Condition::Vs,
                    bytecode_offset: 100,
                    after: 0,
                    operands: vec![0],
                    recovery: Recovery::None,
                    speculation: None,
                },
                ExitPoint {
                    id: 1,
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Eq,
                    bytecode_offset: 102,
                    after: 1,
                    operands: vec![0, 1],
                    recovery: Recovery::None,
                    speculation: None,
                },
                ExitPoint {
                    id: 2,
                    kind: BailoutKind::Overflow,
                    condition: Condition::Vs,
                    bytecode_offset: 104,
                    after: 3,
                    operands: vec![0, 1],
                    recovery: Recovery::None,
                    speculation: Some(SpeculationRecovery {
                        kind: Recovery::SpeculativeAdd,
                        dest: 0,
                        src: Some(1),
                        immediate: None,
                    }),
                },
                ExitPoint {
                    id: 3,
                    kind: BailoutKind::Truncation,
                    condition: Condition::Ne,
                    bytecode_offset: 105,
                    after: 3,
                    operands: vec![2],
                    recovery: Recovery::None,
                    speculation: None,
                },
            ],
            terminator: Terminator::Return,
        }],
    }
}

#[test]
fn checked_exit_tables_rebuild_bytecode_state() {
    let program = exit_program();
    let liveness = program.liveness().unwrap();
    let allocation = program.allocate(&liveness).unwrap();

    let mut machine = Machine::new();
    for op in &program.blocks[0].instructions {
        for instruction in op.lower(&allocation) {
            let code = [instruction];
            machine.run(&code).unwrap();
        }
    }
    assert_eq!(allocation.location(0), allocation.location(2));
    let sum_location = allocation.location(2).unwrap().gpr().unwrap();
    assert_eq!(machine.u64(sum_location), 10);
    assert_eq!(machine.u64(Gpr(1)), 3);

    let mut kinds = BTreeSet::new();
    for exit in &program.blocks[0].exits {
        let table = ExitSideTable::build(&program, &liveness, &allocation, 0, exit).unwrap();
        kinds.insert(table.kind);
        table.validate(&program).unwrap();
        let state = table.rebuild(&program, &allocation, &machine).unwrap();
        assert_eq!(state.block, 0);
        assert_eq!(state.bytecode_offset, exit.bytecode_offset);
    }
    assert!(kinds.contains(&BailoutKind::BadType));
    assert!(kinds.contains(&BailoutKind::NegativeZero));
    assert!(kinds.contains(&BailoutKind::Overflow));
    assert!(kinds.contains(&BailoutKind::Truncation));

    let overflow = ExitSideTable::build(
        &program,
        &liveness,
        &allocation,
        0,
        &program.blocks[0].exits[2],
    )
    .unwrap();
    assert_eq!(overflow.slots.len(), 2);
    assert!(
        overflow
            .slots
            .iter()
            .any(|slot| matches!(slot.technique, RecoveryTechnique::Register(_)))
    );
    let state = overflow.rebuild(&program, &allocation, &machine).unwrap();
    // SpeculativeAdd recovers the pre-add destination 7 from 10 - 3.
    assert_eq!(state.values.get(&0), Some(&ExitValue::Int32(7)));
    assert_eq!(state.values.get(&1), Some(&ExitValue::Int32(3)));

    let truncation = ExitSideTable::build(
        &program,
        &liveness,
        &allocation,
        0,
        &program.blocks[0].exits[3],
    )
    .unwrap();
    let state = truncation.rebuild(&program, &allocation, &machine).unwrap();
    assert_eq!(state.values.get(&2), Some(&ExitValue::Int32(10)));
    assert!(!state.values.contains_key(&1));
}

#[test]
#[ignore = "timing only; run with --ignored --nocapture"]
fn exit_liveness_timing() {
    use std::hint::black_box;
    use std::time::Instant;

    let program = loop_program();
    const ROUNDS: usize = 2_000;
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(program.liveness().unwrap());
    }
    eprintln!(
        "arm64 exit liveness ns/op: {:.1}",
        start.elapsed().as_nanos() as f64 / ROUNDS as f64
    );
}

#[test]
fn malformed_graphs_and_exit_tables_are_rejected() {
    let mut duplicate = exit_program();
    duplicate.blocks[0]
        .instructions
        .push(Op::Const32 { dst: 0, value: 9 });
    assert_eq!(duplicate.validate(), Err(ProgramError::DuplicateDef(0)));

    let mut bad_phi = loop_program();
    bad_phi.blocks[1].phis[0].inputs[1].from = 3;
    assert!(matches!(
        bad_phi.validate(),
        Err(ProgramError::PhiPredecessorMismatch { .. })
    ));

    let mut bad_exit = exit_program();
    bad_exit.blocks[0].exits[0].after = 99;
    assert!(matches!(
        bad_exit.validate(),
        Err(ProgramError::ExitOutOfBounds { .. })
    ));

    let mut undefined = exit_program();
    undefined.value_kinds.insert(9, NumericKind::Int32);
    undefined.blocks[0].instructions[0] = Op::Copy32 { dst: 0, src: 9 };
    assert_eq!(undefined.validate(), Err(ProgramError::UndefinedValue(9)));

    let mut bad_successor = loop_program();
    bad_successor.blocks[0].terminator = Terminator::Jump(9);
    assert!(matches!(
        bad_successor.validate(),
        Err(ProgramError::BadSuccessor { .. })
    ));

    let program = exit_program();
    let liveness = program.liveness().unwrap();
    let allocation = program.allocate(&liveness).unwrap();
    let mut table = ExitSideTable::build(
        &program,
        &liveness,
        &allocation,
        0,
        &program.blocks[0].exits[0],
    )
    .unwrap();
    table.slots.push(table.slots[0].clone());
    assert!(table.validate(&program).is_err());

    table.slots.pop();
    table.block = 9;
    assert!(table.validate(&program).is_err());

    table.block = 0;
    table.bytecode_offset = 1;
    assert!(table.validate(&program).is_err());

    table.bytecode_offset = 100;
    table.slots[0].kind = NumericKind::Double;
    assert!(table.validate(&program).is_err());
}
