// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGOSRExit.cpp,DFGSSAConversionPhase.cpp,
//     DFGLoopPreHeaderCreationPhase.cpp,DFGNaturalLoops.h}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Loop compilation over the numeric CFG: block labels, phi edge shuffles,
//! backedge reentries and checked exit side tables.
//!
//! The lowering follows the pinned DFG shape: each block is labelled, phi
//! values are moved on the incoming edge (including the loop backedge), and a
//! speculation check branches to a side table that rebuilds the bytecode
//! state. No executable memory is allocated.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::adapter::{ExitValue, Location, NumericKind};
use super::encode::{EncodeError, EncodedProgram, encode};
use super::exit::{
    Allocation, AllocationError, Block, BytecodeState, ExitError, ExitPoint, ExitSideTable,
    Liveness, Move, MoveError, Op, Program, ProgramError, Terminator, ValueId,
    lower_parallel_moves,
};
use super::{BailoutKind, BailoutPlan, Condition, Instruction, Machine, RunOutcome};

/// A compiled loop plan.
#[derive(Clone, Debug)]
pub struct LoopPlan {
    pub program: Program,
    pub liveness: Liveness,
    pub allocation: Allocation,
    pub code: Vec<Instruction>,
    /// Exit tables keyed by the instruction index of their bailout branch.
    pub exits: BTreeMap<usize, ExitSideTable>,
    pub result_block: usize,
    pub result_values: Vec<ValueId>,
}

/// One loop run.
#[derive(Clone, Debug)]
pub struct LoopRun {
    pub outcome: RunOutcome,
    pub values: BTreeMap<ValueId, ExitValue>,
    pub exit: Option<ExitSideTable>,
    pub state: Option<BytecodeState>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopError {
    Program(ProgramError),
    Allocation(AllocationError),
    Move(MoveError),
    Exit(ExitError),
    MissingPhiInput {
        block: usize,
        from: usize,
        value: ValueId,
    },
    MissingExit(usize),
    NoReturn,
    MultipleReturns(usize),
    ReservedRegister {
        value: ValueId,
        register: u8,
    },
    FrameSlotOutOfRange {
        value: ValueId,
        slot: u32,
        frame: usize,
    },
    BadLocation {
        value: ValueId,
        location: Location,
    },
    Machine(super::MachineError),
    MissingValue(ValueId),
    MissingInput(ValueId),
    InputKindMismatch {
        value: ValueId,
        expected: NumericKind,
        found: NumericKind,
    },
}

impl fmt::Display for LoopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Program(error) => write!(f, "program: {error}"),
            Self::Allocation(error) => write!(f, "allocation: {error}"),
            Self::Move(error) => write!(f, "move: {error}"),
            Self::Exit(error) => write!(f, "exit: {error}"),
            Self::MissingPhiInput { block, from, value } => write!(
                f,
                "phi {value} at block {block} has no input from block {from}"
            ),
            Self::MissingExit(pc) => write!(f, "no exit side table at instruction {pc}"),
            Self::NoReturn => write!(f, "program has no return block"),
            Self::MultipleReturns(count) => write!(f, "program has {count} return blocks"),
            Self::ReservedRegister { value, register } => write!(
                f,
                "value {value} is allocated to reserved register {register}"
            ),
            Self::FrameSlotOutOfRange { value, slot, frame } => write!(
                f,
                "value {value} spills to slot {slot} outside the {frame}-slot frame"
            ),
            Self::BadLocation { value, location } => {
                write!(f, "value {value} cannot use location {location:?}")
            }
            Self::Machine(error) => write!(f, "machine: {error}"),
            Self::MissingValue(value) => write!(f, "value {value} has no location"),
            Self::MissingInput(value) => write!(f, "input value {value} was not supplied"),
            Self::InputKindMismatch {
                value,
                expected,
                found,
            } => write!(
                f,
                "input value {value} has kind {found:?}, expected {expected:?}"
            ),
        }
    }
}

impl std::error::Error for LoopError {}

impl From<ProgramError> for LoopError {
    fn from(error: ProgramError) -> Self {
        Self::Program(error)
    }
}

impl From<AllocationError> for LoopError {
    fn from(error: AllocationError) -> Self {
        Self::Allocation(error)
    }
}

impl From<MoveError> for LoopError {
    fn from(error: MoveError) -> Self {
        Self::Move(error)
    }
}

impl From<ExitError> for LoopError {
    fn from(error: ExitError) -> Self {
        Self::Exit(error)
    }
}

fn validate_allocation(program: &Program, allocation: &Allocation) -> Result<(), LoopError> {
    let frame = allocation.frame.len();
    for (value, location) in &allocation.locations {
        if !program.value_kinds.contains_key(value) {
            return Err(LoopError::MissingValue(*value));
        }
        match location {
            Location::Gpr(register) => {
                if register.0 > super::exit::MAX_ALLOC_GPR {
                    return Err(LoopError::ReservedRegister {
                        value: *value,
                        register: register.0,
                    });
                }
            }
            Location::Fpr(register) => {
                if register.0 > super::exit::MAX_ALLOC_FPR {
                    return Err(LoopError::ReservedRegister {
                        value: *value,
                        register: register.0,
                    });
                }
            }
            Location::Frame(slot) => {
                if *slot as usize >= frame {
                    return Err(LoopError::FrameSlotOutOfRange {
                        value: *value,
                        slot: *slot,
                        frame,
                    });
                }
            }
        }
    }
    Ok(())
}

impl LoopPlan {
    pub fn compile(program: Program) -> Result<Self, LoopError> {
        program.validate()?;
        let liveness = program.liveness()?;
        let allocation = program.allocate(&liveness)?;
        validate_allocation(&program, &allocation)?;
        let returns: Vec<usize> = program
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(index, block)| {
                matches!(block.terminator, Terminator::Return).then_some(index)
            })
            .collect();
        let result_block = match returns.as_slice() {
            [] => return Err(LoopError::NoReturn),
            [only] => *only,
            _ => return Err(LoopError::MultipleReturns(returns.len())),
        };
        let mut code = Vec::new();
        let mut exits = BTreeMap::new();
        let terminal_label = program.blocks.len() as u32 + 1;
        let mut next_label = terminal_label + 1;
        let mut next_exit = 0u32;
        for block in &program.blocks {
            code.push(Instruction::Label(block.id));
            emit_exits(
                &program,
                &liveness,
                &allocation,
                block,
                0,
                &mut code,
                &mut exits,
            )?;
            for (index, op) in block.instructions.iter().enumerate() {
                let (op_code, op_exits) = op.lower_with_exits(&allocation);
                let start = code.len();
                code.extend(op_code);
                for op_exit in op_exits {
                    let pc = start + op_exit.instruction;
                    let exit_point = ExitPoint {
                        id: next_exit,
                        kind: op_exit.kind,
                        condition: op_exit.condition,
                        bytecode_offset: block.bytecode_offset,
                        after: index,
                        operands: op.uses(),
                        recovery: op_exit.recovery,
                        speculation: op.speculation_for(&allocation, &op_exit),
                    };
                    next_exit += 1;
                    let table = ExitSideTable::build(
                        &program,
                        &liveness,
                        &allocation,
                        block.id,
                        &exit_point,
                    )?;
                    exits.insert(pc, table);
                }
                emit_exits(
                    &program,
                    &liveness,
                    &allocation,
                    block,
                    index + 1,
                    &mut code,
                    &mut exits,
                )?;
            }
            match block.terminator {
                Terminator::Jump(target) => {
                    code.extend(edge_shuffle(&program, &allocation, block.id, target)?);
                    code.push(Instruction::B { target });
                }
                Terminator::Branch {
                    condition,
                    taken,
                    fallthrough,
                } => {
                    let taken_label = next_label;
                    next_label += 1;
                    code.push(Instruction::Bcond {
                        condition,
                        target: taken_label,
                    });
                    code.extend(edge_shuffle(&program, &allocation, block.id, fallthrough)?);
                    code.push(Instruction::B {
                        target: fallthrough,
                    });
                    code.push(Instruction::Label(taken_label));
                    code.extend(edge_shuffle(&program, &allocation, block.id, taken)?);
                    code.push(Instruction::B { target: taken });
                }
                Terminator::Return => {
                    code.push(Instruction::B {
                        target: terminal_label,
                    });
                }
            }
        }
        code.push(Instruction::Label(terminal_label));
        Ok(Self {
            result_values: program.result_values.clone(),
            program,
            liveness,
            allocation,
            code,
            exits,
            result_block,
        })
    }

    pub fn input_values(&self) -> Vec<ValueId> {
        self.program
            .blocks
            .iter()
            .flat_map(|block| block.instructions.iter())
            .filter_map(|op| match op {
                Op::Input32 { dst } | Op::Input64 { dst } | Op::InputDouble { dst } => Some(*dst),
                _ => None,
            })
            .collect()
    }

    pub fn run(&self) -> Result<LoopRun, LoopError> {
        self.run_with_inputs(&BTreeMap::new())
    }

    pub fn run_with_inputs(
        &self,
        inputs: &BTreeMap<ValueId, ExitValue>,
    ) -> Result<LoopRun, LoopError> {
        let mut machine = Machine::new();
        machine.ensure_frame(self.allocation.frame.len());
        for value in self.input_values() {
            let kind = *self
                .program
                .value_kinds
                .get(&value)
                .ok_or(LoopError::MissingValue(value))?;
            let location = self
                .allocation
                .location(value)
                .ok_or(LoopError::MissingValue(value))?;
            let input = *inputs.get(&value).ok_or(LoopError::MissingInput(value))?;
            if input.kind() != kind {
                return Err(LoopError::InputKindMismatch {
                    value,
                    expected: kind,
                    found: input.kind(),
                });
            }
            set_value(&mut machine, location, input)
                .map_err(|_| LoopError::BadLocation { value, location })?;
        }
        let outcome = machine.run(&self.code).map_err(LoopError::Machine)?;
        if outcome == RunOutcome::Completed {
            let mut values = BTreeMap::new();
            for value in &self.result_values {
                let kind = *self
                    .program
                    .value_kinds
                    .get(value)
                    .ok_or(LoopError::MissingValue(*value))?;
                let location = self
                    .allocation
                    .location(*value)
                    .ok_or(LoopError::MissingValue(*value))?;
                values.insert(
                    *value,
                    read_value(&machine, location, kind).map_err(|_| LoopError::BadLocation {
                        value: *value,
                        location,
                    })?,
                );
            }
            return Ok(LoopRun {
                outcome,
                values,
                exit: None,
                state: None,
            });
        }
        let RunOutcome::Bailed(_kind) = outcome else {
            return Err(LoopError::NoReturn);
        };
        let pc = machine.bailout_pc.unwrap_or(usize::MAX);
        let exit = self
            .exits
            .get(&pc)
            .cloned()
            .ok_or(LoopError::MissingExit(pc))?;
        let state = exit.rebuild(&self.program, &self.allocation, &machine)?;
        Ok(LoopRun {
            outcome,
            values: BTreeMap::new(),
            exit: Some(exit),
            state: Some(state),
        })
    }

    pub fn encode(&self) -> Result<EncodedProgram, EncodeError> {
        encode(&self.code)
    }

    pub fn apple_assembly(&self) -> Vec<String> {
        super::apple_assembly(&self.code)
    }
}

fn emit_exits(
    program: &Program,
    liveness: &Liveness,
    allocation: &Allocation,
    block: &Block,
    after: usize,
    code: &mut Vec<Instruction>,
    exits: &mut BTreeMap<usize, ExitSideTable>,
) -> Result<(), LoopError> {
    for exit in block.exits.iter().filter(|exit| exit.after == after) {
        let pc = code.len();
        code.push(Instruction::BailoutIf(BailoutPlan {
            kind: exit.kind,
            condition: exit.condition,
            recovery: exit.recovery,
        }));
        let table = ExitSideTable::build(program, liveness, allocation, block.id, exit)?;
        exits.insert(pc, table);
    }
    Ok(())
}

fn edge_shuffle(
    program: &Program,
    allocation: &Allocation,
    from: u32,
    to: u32,
) -> Result<Vec<Instruction>, LoopError> {
    let mut moves = Vec::new();
    for phi in &program.blocks[to as usize].phis {
        let input = phi.inputs.iter().find(|input| input.from == from).ok_or(
            LoopError::MissingPhiInput {
                block: to as usize,
                from: from as usize,
                value: phi.dst,
            },
        )?;
        let kind = *program
            .value_kinds
            .get(&phi.dst)
            .ok_or(LoopError::MissingValue(phi.dst))?;
        let dst = allocation
            .location(phi.dst)
            .ok_or(LoopError::MissingValue(phi.dst))?;
        let src = allocation
            .location(input.value)
            .ok_or(LoopError::MissingValue(input.value))?;
        moves.push(Move { dst, src, kind });
    }
    lower_parallel_moves(&moves).map_err(LoopError::Move)
}

fn read_value(machine: &Machine, location: Location, kind: NumericKind) -> Result<ExitValue, ()> {
    Ok(match (location, kind) {
        (Location::Gpr(register), NumericKind::Int32) => {
            ExitValue::Int32(machine.u64(register) as u32 as i32)
        }
        (Location::Gpr(register), NumericKind::Int52) => {
            ExitValue::Int52(machine.u64(register) as i64)
        }
        (Location::Fpr(register), NumericKind::Double) => ExitValue::Double(machine.f64(register)),
        (Location::Frame(slot), NumericKind::Int32) => {
            ExitValue::Int32(machine.frame_u64(slot) as u32 as i32)
        }
        (Location::Frame(slot), NumericKind::Int52) => {
            ExitValue::Int52(machine.frame_u64(slot) as i64)
        }
        (Location::Frame(slot), NumericKind::Double) => ExitValue::Double(machine.frame_f64(slot)),
        _ => return Err(()),
    })
}

fn set_value(machine: &mut Machine, location: Location, value: ExitValue) -> Result<(), ()> {
    match (location, value) {
        (Location::Gpr(register), ExitValue::Int32(value)) => {
            machine.set_u64(register, u64::from(value as u32));
        }
        (Location::Gpr(register), ExitValue::Int52(value)) => {
            machine.set_u64(register, value as u64);
        }
        (Location::Fpr(register), ExitValue::Double(value)) => machine.set_f64(register, value),
        (Location::Frame(slot), ExitValue::Int32(value)) => {
            machine.set_frame_u64(slot, u64::from(value as u32));
        }
        (Location::Frame(slot), ExitValue::Int52(value)) => {
            machine.set_frame_u64(slot, value as u64);
        }
        (Location::Frame(slot), ExitValue::Double(value)) => machine.set_frame_f64(slot, value),
        _ => return Err(()),
    }
    Ok(())
}

/// A small reference counted loop used by the bounded fixtures.
pub fn counted_loop_program(limit: i32) -> Program {
    use std::collections::BTreeMap;

    let mut value_kinds = BTreeMap::new();
    for value in [
        0, 1, 3, 4, 6, 7, 9, 11, // Int32
    ] {
        value_kinds.insert(value, NumericKind::Int32);
    }
    for value in [12, 13, 14, 15] {
        value_kinds.insert(value, NumericKind::Int52);
    }
    for value in [2, 5, 8, 10] {
        value_kinds.insert(value, NumericKind::Double);
    }
    Program {
        entry: 0,
        result_values: vec![6, 7, 8, 13],
        value_kinds,
        blocks: vec![
            Block {
                id: 0,
                bytecode_offset: 0,
                phis: Vec::new(),
                instructions: vec![
                    Op::Const32 { dst: 0, value: 0 },
                    Op::Const32 { dst: 1, value: 0 },
                    Op::ConstDouble { dst: 2, value: 0.0 },
                    Op::Const32 {
                        dst: 3,
                        value: limit as u32,
                    },
                    Op::Const32 { dst: 4, value: 1 },
                    Op::ConstDouble { dst: 5, value: 0.5 },
                    Op::Const64 { dst: 12, value: 0 },
                    Op::Const64 {
                        dst: 15,
                        value: 1u64 << 32,
                    },
                ],
                exits: Vec::new(),
                terminator: Terminator::Jump(1),
            },
            Block {
                id: 1,
                bytecode_offset: 20,
                phis: vec![
                    super::exit::Phi {
                        dst: 6,
                        inputs: vec![
                            super::exit::PhiInput { from: 0, value: 0 },
                            super::exit::PhiInput { from: 2, value: 11 },
                        ],
                    },
                    super::exit::Phi {
                        dst: 7,
                        inputs: vec![
                            super::exit::PhiInput { from: 0, value: 1 },
                            super::exit::PhiInput { from: 2, value: 9 },
                        ],
                    },
                    super::exit::Phi {
                        dst: 8,
                        inputs: vec![
                            super::exit::PhiInput { from: 0, value: 2 },
                            super::exit::PhiInput { from: 2, value: 10 },
                        ],
                    },
                    super::exit::Phi {
                        dst: 13,
                        inputs: vec![
                            super::exit::PhiInput { from: 0, value: 12 },
                            super::exit::PhiInput { from: 2, value: 14 },
                        ],
                    },
                ],
                instructions: vec![Op::Cmp32 { lhs: 6, rhs: 3 }],
                exits: Vec::new(),
                terminator: Terminator::Branch {
                    condition: Condition::Ge,
                    taken: 3,
                    fallthrough: 2,
                },
            },
            Block {
                id: 2,
                bytecode_offset: 40,
                phis: Vec::new(),
                instructions: vec![
                    Op::Add32 {
                        dst: 9,
                        lhs: 7,
                        rhs: 6,
                    },
                    Op::Add64 {
                        dst: 14,
                        lhs: 13,
                        rhs: 15,
                    },
                    Op::Fadd {
                        dst: 10,
                        lhs: 8,
                        rhs: 5,
                    },
                    Op::Add32 {
                        dst: 11,
                        lhs: 6,
                        rhs: 4,
                    },
                ],
                exits: vec![
                    ExitPoint {
                        id: 0,
                        kind: BailoutKind::Overflow,
                        condition: Condition::Vs,
                        bytecode_offset: 42,
                        after: 1,
                        operands: vec![6, 7, 8, 13],
                        recovery: super::Recovery::None,
                        speculation: None,
                    },
                    ExitPoint {
                        id: 1,
                        kind: BailoutKind::Int52Overflow,
                        condition: Condition::Vs,
                        bytecode_offset: 45,
                        after: 2,
                        operands: vec![6, 7, 8, 13],
                        recovery: super::Recovery::None,
                        speculation: None,
                    },
                ],
                terminator: Terminator::Jump(1),
            },
            Block {
                id: 3,
                bytecode_offset: 60,
                phis: Vec::new(),
                instructions: Vec::new(),
                exits: Vec::new(),
                terminator: Terminator::Return,
            },
        ],
    }
}

/// Reference result of the counted loop: `(i, sum, double sum, int52 sum)`.
pub fn counted_loop_reference(limit: i32) -> (i32, i32, f64, i64) {
    let mut i = 0_i32;
    let mut sum = 0_i32;
    let mut dsum = 0.0_f64;
    let mut a52 = 0_i64;
    while i < limit {
        sum = sum.wrapping_add(i);
        a52 = a52.wrapping_add(1_i64 << 32);
        dsum += 0.5;
        i = i.wrapping_add(1);
    }
    (i, sum, dsum, a52)
}

/// Whether a loop plan's result map matches the reference tuple.
pub fn counted_loop_matches(run: &LoopRun, reference: (i32, i32, f64, i64)) -> bool {
    let (i, sum, dsum, a52) = reference;
    run.values.get(&6) == Some(&ExitValue::Int32(i))
        && run.values.get(&7) == Some(&ExitValue::Int32(sum))
        && run.values.get(&8) == Some(&ExitValue::Double(dsum))
        && run.values.get(&13) == Some(&ExitValue::Int52(a52))
}

/// Count the block labels in a lowered loop (one label per block plus branch
/// stubs), used by tests to prove the backedge reenters the header.
pub fn block_labels(code: &[Instruction]) -> BTreeSet<u32> {
    code.iter()
        .filter_map(|instruction| match instruction {
            Instruction::Label(id) => Some(*id),
            _ => None,
        })
        .collect()
}
