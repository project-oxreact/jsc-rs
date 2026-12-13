// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGSpeculativeJIT.cpp,DFGJITCode.cpp,
//     DFGOSRExit.cpp}
//   Source/JavaScriptCore/assembler/MacroAssemblerARM64.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Guarded numeric kernels with mixed int/double promotion, exact NaN and
//! negative-zero checks, typed speculation exits at emitted offsets and loop
//! entry/limit metadata. Execution uses the checked emitted interpreter.

use std::collections::BTreeMap;
use std::fmt;

use super::adapter::{ExitValue, Location, NumericKind};
use super::call_frame::ArgKind;
use super::call_sim::CallValue;
use super::emitted::{EmittedError, EmittedOp, EmittedProgram, EmittedSnapshot};
use super::exit::{Move, MoveError, Position, ValueLocator, lower_parallel_moves};
use super::{BailoutKind, BailoutPlan, Condition, Fpr, Gpr, Instruction, Machine, Recovery};

pub const TAG_INT32: u32 = 1;
pub const TAG_INT52: u32 = 2;
pub const TAG_DOUBLE: u32 = 3;

/// Default budget for one OSR entry and its resumed suffix.
pub const OSR_STEP_LIMIT: usize = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelKind {
    Int32Add,
    DoubleAdd,
    MixedAdd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveExit {
    pub input: usize,
    pub kind: ArgKind,
    pub location: Location,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardExit {
    pub emitted_pc: usize,
    pub bytecode_pc: u32,
    pub kind: BailoutKind,
    pub expected: ArgKind,
    pub actual: Option<ArgKind>,
    pub input: Option<usize>,
    pub live: Vec<LiveExit>,
    pub note: &'static str,
}

#[derive(Clone, Debug)]
pub struct KernelPlan {
    pub kind: KernelKind,
    pub ops: Vec<EmittedOp>,
    pub guards: Vec<GuardExit>,
    pub result: ArgKind,
    pub bytecode_pc: u32,
    pub promotions: usize,
    pub spill_loads: usize,
    pub spill_stores: usize,
    pub elided_moves: usize,
}

#[derive(Clone, Debug)]
pub enum KernelError {
    Guard {
        guard: GuardExit,
        snapshot: Option<Box<EmittedSnapshot>>,
    },
    Emitted(EmittedError),
    TypeMismatch,
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Guard { guard, .. } => write!(
                f,
                "kernel guard {} at emitted {} (bytecode {})",
                guard.note, guard.emitted_pc, guard.bytecode_pc
            ),
            Self::Emitted(error) => write!(f, "emitted: {error}"),
            Self::TypeMismatch => write!(f, "kernel type mismatch"),
        }
    }
}

impl std::error::Error for KernelError {}

#[derive(Clone, Debug)]
pub struct KernelRun {
    pub result: CallValue,
    pub promotions: usize,
    pub spill_loads: usize,
    pub spill_stores: usize,
    pub elided_moves: usize,
    pub snapshot: EmittedSnapshot,
}

impl KernelPlan {
    pub fn new(kind: KernelKind, bytecode_pc: u32) -> Self {
        let mut ops = Vec::new();
        let mut guards = Vec::new();
        let (tag0, tag1, live0, live1) = match kind {
            KernelKind::Int32Add => (
                TAG_INT32,
                TAG_INT32,
                LiveExit {
                    input: 0,
                    kind: ArgKind::Int32,
                    location: Location::Gpr(Gpr(0)),
                },
                LiveExit {
                    input: 1,
                    kind: ArgKind::Int32,
                    location: Location::Gpr(Gpr(1)),
                },
            ),
            KernelKind::DoubleAdd => (
                TAG_DOUBLE,
                TAG_DOUBLE,
                LiveExit {
                    input: 0,
                    kind: ArgKind::Double,
                    location: Location::Fpr(Fpr(0)),
                },
                LiveExit {
                    input: 1,
                    kind: ArgKind::Double,
                    location: Location::Fpr(Fpr(1)),
                },
            ),
            KernelKind::MixedAdd => (
                TAG_INT32,
                TAG_DOUBLE,
                LiveExit {
                    input: 0,
                    kind: ArgKind::Int32,
                    location: Location::Gpr(Gpr(0)),
                },
                LiveExit {
                    input: 1,
                    kind: ArgKind::Double,
                    location: Location::Fpr(Fpr(1)),
                },
            ),
        };
        for (index, (tag, live)) in [(tag0, live0), (tag1, live1)].into_iter().enumerate() {
            ops.push(EmittedOp::Dfg(Instruction::MovImm32 {
                dst: Gpr(10),
                value: tag,
            }));
            ops.push(EmittedOp::Dfg(Instruction::Cmp32 {
                lhs: Gpr(if index == 0 { 8 } else { 9 }),
                rhs: Gpr(10),
            }));
            guards.push(GuardExit {
                emitted_pc: ops.len(),
                bytecode_pc,
                kind: BailoutKind::BadType,
                expected: live.kind,
                actual: None,
                input: Some(index),
                live: vec![live],
                note: if index == 0 {
                    "input 0 tag"
                } else {
                    "input 1 tag"
                },
            });
            ops.push(EmittedOp::Dfg(Instruction::BailoutIf(BailoutPlan {
                kind: BailoutKind::BadType,
                condition: Condition::Ne,
                recovery: Recovery::None,
            })));
        }
        let result = match kind {
            KernelKind::Int32Add => {
                ops.push(EmittedOp::Dfg(Instruction::Add32 {
                    dst: Gpr(2),
                    lhs: Gpr(0),
                    rhs: Gpr(1),
                }));
                guards.push(GuardExit {
                    emitted_pc: ops.len(),
                    bytecode_pc,
                    kind: BailoutKind::Overflow,
                    expected: ArgKind::Int32,
                    actual: None,
                    input: None,
                    live: vec![live0, live1],
                    note: "int32 overflow",
                });
                ops.push(EmittedOp::Dfg(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::Overflow,
                    condition: Condition::Vs,
                    recovery: Recovery::None,
                })));
                ops.push(EmittedOp::Dfg(Instruction::Mov32 {
                    dst: Gpr(0),
                    src: Gpr(2),
                }));
                ArgKind::Int32
            }
            KernelKind::DoubleAdd | KernelKind::MixedAdd => {
                if kind == KernelKind::MixedAdd {
                    ops.push(EmittedOp::Dfg(Instruction::Scvtf32 {
                        dst: Fpr(2),
                        src: Gpr(0),
                    }));
                    ops.push(EmittedOp::Dfg(Instruction::Fadd {
                        dst: Fpr(0),
                        lhs: Fpr(2),
                        rhs: Fpr(1),
                    }));
                } else {
                    ops.push(EmittedOp::Dfg(Instruction::Fadd {
                        dst: Fpr(0),
                        lhs: Fpr(0),
                        rhs: Fpr(1),
                    }));
                }
                ops.push(EmittedOp::Dfg(Instruction::Fcmp {
                    lhs: Fpr(0),
                    rhs: Fpr(0),
                }));
                guards.push(GuardExit {
                    emitted_pc: ops.len(),
                    bytecode_pc,
                    kind: BailoutKind::Nan,
                    expected: ArgKind::Double,
                    actual: None,
                    input: None,
                    live: vec![live0, live1],
                    note: "double NaN",
                });
                ops.push(EmittedOp::Dfg(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::Nan,
                    condition: Condition::Vs,
                    recovery: Recovery::None,
                })));
                ops.push(EmittedOp::Dfg(Instruction::FcmpZero { src: Fpr(0) }));
                ops.push(EmittedOp::Dfg(Instruction::Cset {
                    dst: Gpr(3),
                    condition: Condition::Eq,
                }));
                ops.push(EmittedOp::Dfg(Instruction::FmovToGpr {
                    dst: Gpr(2),
                    src: Fpr(0),
                }));
                ops.push(EmittedOp::Dfg(Instruction::Lsr64 {
                    dst: Gpr(2),
                    src: Gpr(2),
                    shift: 63,
                }));
                ops.push(EmittedOp::Dfg(Instruction::And32 {
                    dst: Gpr(3),
                    lhs: Gpr(3),
                    rhs: Gpr(2),
                }));
                ops.push(EmittedOp::Dfg(Instruction::Tst32 {
                    lhs: Gpr(3),
                    rhs: Gpr(3),
                }));
                guards.push(GuardExit {
                    emitted_pc: ops.len(),
                    bytecode_pc,
                    kind: BailoutKind::NegativeZero,
                    expected: ArgKind::Double,
                    actual: None,
                    input: None,
                    live: vec![live0, live1],
                    note: "double negative zero",
                });
                ops.push(EmittedOp::Dfg(Instruction::BailoutIf(BailoutPlan {
                    kind: BailoutKind::NegativeZero,
                    condition: Condition::Ne,
                    recovery: Recovery::None,
                })));
                ArgKind::Double
            }
        };
        let spill_loads = ops
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    EmittedOp::Dfg(
                        Instruction::LoadFrame32 { .. }
                            | Instruction::LoadFrame64 { .. }
                            | Instruction::LoadFrameFpr { .. }
                    )
                )
            })
            .count();
        let spill_stores = ops
            .iter()
            .filter(|op| {
                matches!(
                    op,
                    EmittedOp::Dfg(
                        Instruction::StoreFrame32 { .. }
                            | Instruction::StoreFrame64 { .. }
                            | Instruction::StoreFrameFpr { .. }
                    )
                )
            })
            .count();
        Self {
            kind,
            ops,
            guards,
            result,
            bytecode_pc,
            promotions: u32::from(kind == KernelKind::MixedAdd) as usize,
            spill_loads,
            spill_stores,
            elided_moves: 0,
        }
    }

    pub fn with_elided_moves(mut self, elided: usize) -> Self {
        self.elided_moves = elided;
        self
    }

    /// Encode the flat DFG part of the kernel and expose the genuine exit stubs.
    pub fn encoded_words(
        &self,
    ) -> Result<super::encode::EncodedProgram, super::encode::EncodeError> {
        let instructions: Vec<Instruction> = self
            .ops
            .iter()
            .filter_map(|op| match op {
                EmittedOp::Dfg(instruction) => Some(instruction.clone()),
                _ => None,
            })
            .collect();
        super::encode::encode(&instructions)
    }

    pub fn validate_guards(&self) -> bool {
        self.guards.iter().all(|guard| {
            self.ops.get(guard.emitted_pc).is_some_and(|op| {
                matches!(
                    op,
                    EmittedOp::Dfg(Instruction::BailoutIf(plan)) if plan.kind == guard.kind
                )
            })
        }) && EmittedProgram::new(self.ops.clone(), Some(self.result), 4096)
            .decoded_roundtrip()
            .is_ok()
    }

    pub fn run(&self, inputs: &[CallValue]) -> Result<KernelRun, KernelError> {
        if inputs.len() != 2 {
            return Err(KernelError::TypeMismatch);
        }
        let first = inputs[0];
        let second = inputs[1];
        let mut input_ops = vec![
            (Location::Gpr(Gpr(8)), CallValue::Int32(tag(first) as i32)),
            (Location::Gpr(Gpr(9)), CallValue::Int32(tag(second) as i32)),
        ];
        let result_kind = match self.kind {
            KernelKind::Int32Add => {
                input_ops.push((
                    Location::Gpr(Gpr(0)),
                    if first.kind() == ArgKind::Int32 {
                        first
                    } else {
                        CallValue::Int32(0)
                    },
                ));
                input_ops.push((
                    Location::Gpr(Gpr(1)),
                    if second.kind() == ArgKind::Int32 {
                        second
                    } else {
                        CallValue::Int32(0)
                    },
                ));
                ArgKind::Int32
            }
            KernelKind::DoubleAdd => {
                input_ops.push((
                    Location::Fpr(Fpr(0)),
                    if first.kind() == ArgKind::Double {
                        first
                    } else {
                        CallValue::Double(0.0)
                    },
                ));
                input_ops.push((
                    Location::Fpr(Fpr(1)),
                    if second.kind() == ArgKind::Double {
                        second
                    } else {
                        CallValue::Double(0.0)
                    },
                ));
                ArgKind::Double
            }
            KernelKind::MixedAdd => {
                let (int, double) = match (first, second) {
                    (CallValue::Int32(int), CallValue::Double(double)) => (Some(int), Some(double)),
                    (CallValue::Double(double), CallValue::Int32(int)) => (Some(int), Some(double)),
                    _ => (None, None),
                };
                input_ops.push((
                    Location::Gpr(Gpr(0)),
                    int.map(CallValue::Int32).unwrap_or(CallValue::Int32(0)),
                ));
                input_ops.push((
                    Location::Fpr(Fpr(1)),
                    double
                        .map(CallValue::Double)
                        .unwrap_or(CallValue::Double(0.0)),
                ));
                ArgKind::Double
            }
        };
        let program = EmittedProgram::new(self.ops.clone(), Some(result_kind), 4096);
        match program.run_with_inputs(&input_ops, 1) {
            Ok(run) => Ok(KernelRun {
                result: run.result.ok_or(KernelError::TypeMismatch)?,
                promotions: self.promotions,
                spill_loads: self.spill_loads,
                spill_stores: self.spill_stores,
                elided_moves: self.elided_moves,
                snapshot: run.snapshot,
            }),
            Err(EmittedError::Bailout { pc, kind, snapshot }) => {
                let mut guard = self
                    .guards
                    .iter()
                    .find(|guard| guard.emitted_pc == pc && guard.kind == kind)
                    .cloned()
                    .ok_or(KernelError::TypeMismatch)?;
                if let Some(index) = guard.input {
                    guard.actual = Some(if index == 0 {
                        first.kind()
                    } else {
                        second.kind()
                    });
                }
                Err(KernelError::Guard {
                    guard,
                    snapshot: Some(snapshot),
                })
            }
            Err(error) => Err(KernelError::Emitted(error)),
        }
    }
}

fn tag(value: CallValue) -> u32 {
    match value {
        CallValue::Int32(_) => TAG_INT32,
        CallValue::Int52(_) => TAG_INT52,
        CallValue::Double(_) => TAG_DOUBLE,
    }
}

/// Loop entry and precise limit-exit metadata over a real bytecode loop.
#[derive(Clone, Debug)]
pub struct LoopKernelPlan {
    pub header: u32,
    pub entry_values: BTreeMap<super::exit::ValueId, ExitValue>,
    pub limit_exit: GuardExit,
    pub input_value: super::exit::ValueId,
    pub plan: super::interval::LoweredIntervalPlan,
}

impl LoopKernelPlan {
    pub fn from_script(script: &crate::compiler::Script) -> Result<Self, LoopKernelError> {
        let block = script
            .function_block(0)
            .ok_or(LoopKernelError::MissingFunction)?;
        let lowered = super::bytecode_loop::lower_bytecode_loop(&block)?;
        let header =
            super::bytecode_loop::loop_header(&lowered).ok_or(LoopKernelError::MissingLoop)?;
        let mut entry_values = BTreeMap::new();
        for ((block, _local), value) in &lowered.phi_values {
            if *block == header {
                entry_values.insert(*value, ExitValue::Int32(0));
            }
        }
        let input_value = *lowered
            .argument_values
            .get(&0)
            .ok_or(LoopKernelError::MissingInput)?;
        let plan = super::interval::LoweredIntervalPlan::compile(lowered.program.clone())?;
        let limit_pc = plan
            .code
            .iter()
            .position(|instruction| matches!(instruction, Instruction::Bcond { .. }))
            .ok_or(LoopKernelError::MissingLimitExit)?;
        let real_header = lowered
            .block_map
            .iter()
            .position(|mapped| *mapped == Some(header))
            .ok_or(LoopKernelError::MissingLoop)?;
        let bytecode_pc = lowered.cfg.blocks[real_header].bytes.start as u32;
        Ok(Self {
            header,
            entry_values,
            limit_exit: GuardExit {
                emitted_pc: limit_pc,
                bytecode_pc,
                kind: BailoutKind::BadType,
                expected: ArgKind::Int32,
                actual: None,
                input: None,
                live: Vec::new(),
                note: "loop limit",
            },
            input_value,
            plan,
        })
    }

    pub fn run(&self, limit: i32) -> Result<super::interval::IntervalRun, LoopKernelError> {
        let mut inputs = BTreeMap::new();
        inputs.insert(self.input_value, ExitValue::Int32(limit));
        Ok(self.plan.run_with_inputs(&inputs)?)
    }

    /// Build a direct OSR entry at the actual loop header.
    ///
    /// Imported live values are copied from their caller locations into the
    /// allocator's header-entry locations. Register-to-register imports become
    /// parallel moves; frame imports and spills are lowered to explicit loads
    /// and stores so the entry can resume even under pressure.
    pub fn osr_entry(
        &self,
        imports: &BTreeMap<super::exit::ValueId, (Location, ExitValue)>,
    ) -> Result<OsrEntry, LoopKernelError> {
        let entry_pc = self
            .plan
            .code
            .iter()
            .position(
                |instruction| matches!(instruction, Instruction::Label(id) if *id == self.header),
            )
            .ok_or(LoopKernelError::MissingLoop)?;
        let header_position = Position {
            block: self.header,
            index: 0,
        };
        let mut moves = Vec::new();
        let mut parallel = Vec::new();
        for (value, (source, _)) in imports {
            let destination = self
                .plan
                .allocation
                .location_at(*value, header_position)
                .ok_or(LoopKernelError::MissingLocation(*value))?;
            let kind = self
                .plan
                .program
                .value_kinds
                .get(value)
                .copied()
                .ok_or(LoopKernelError::MissingLocation(*value))?;
            match (*source, destination) {
                (Location::Gpr(_), Location::Gpr(_)) | (Location::Fpr(_), Location::Fpr(_)) => {
                    parallel.push(Move {
                        dst: destination,
                        src: *source,
                        kind,
                    });
                }
                (Location::Frame(slot), Location::Gpr(register)) => {
                    moves.push(frame_load_gpr(slot, register, kind)?);
                }
                (Location::Frame(slot), Location::Fpr(register)) => {
                    if kind != NumericKind::Double {
                        return Err(LoopKernelError::UnsupportedHome);
                    }
                    moves.push(Instruction::LoadFrameFpr {
                        dst: register,
                        slot,
                    });
                }
                (Location::Gpr(register), Location::Frame(slot)) => {
                    moves.push(frame_store_gpr(register, slot, kind)?);
                }
                (Location::Fpr(register), Location::Frame(slot)) => {
                    if kind != NumericKind::Double {
                        return Err(LoopKernelError::UnsupportedHome);
                    }
                    moves.push(Instruction::StoreFrameFpr {
                        src: register,
                        slot,
                    });
                }
                (Location::Frame(source), Location::Frame(destination)) => {
                    moves.extend(frame_copy(source, destination, kind)?);
                }
                _ => return Err(LoopKernelError::UnsupportedHome),
            }
        }
        moves.extend(lower_parallel_moves(&parallel)?);
        Ok(OsrEntry {
            header: self.header,
            entry_pc,
            code: self.plan.code.clone(),
            moves,
            imports: imports.clone(),
            plan: self.plan.clone(),
            limit_exit: self.limit_exit.clone(),
        })
    }
}

fn frame_load_gpr(
    slot: u32,
    register: Gpr,
    kind: NumericKind,
) -> Result<Instruction, LoopKernelError> {
    match kind {
        NumericKind::Int32 => Ok(Instruction::LoadFrame32 {
            dst: register,
            slot,
        }),
        NumericKind::Int52 => Ok(Instruction::LoadFrame64 {
            dst: register,
            slot,
        }),
        NumericKind::Double => Err(LoopKernelError::UnsupportedHome),
    }
}

fn frame_store_gpr(
    register: Gpr,
    slot: u32,
    kind: NumericKind,
) -> Result<Instruction, LoopKernelError> {
    match kind {
        NumericKind::Int32 => Ok(Instruction::StoreFrame32 {
            src: register,
            slot,
        }),
        NumericKind::Int52 => Ok(Instruction::StoreFrame64 {
            src: register,
            slot,
        }),
        NumericKind::Double => Err(LoopKernelError::UnsupportedHome),
    }
}

fn frame_copy(
    source: u32,
    destination: u32,
    kind: NumericKind,
) -> Result<Vec<Instruction>, LoopKernelError> {
    Ok(match kind {
        NumericKind::Int32 => vec![
            Instruction::LoadFrame32 {
                dst: Gpr(super::exit::SPILL_SCRATCH_GPR),
                slot: source,
            },
            Instruction::StoreFrame32 {
                src: Gpr(super::exit::SPILL_SCRATCH_GPR),
                slot: destination,
            },
        ],
        NumericKind::Int52 => vec![
            Instruction::LoadFrame64 {
                dst: Gpr(super::exit::SPILL_SCRATCH_GPR),
                slot: source,
            },
            Instruction::StoreFrame64 {
                src: Gpr(super::exit::SPILL_SCRATCH_GPR),
                slot: destination,
            },
        ],
        NumericKind::Double => vec![
            Instruction::LoadFrameFpr {
                dst: Fpr(super::exit::SPILL_SCRATCH_FPR),
                slot: source,
            },
            Instruction::StoreFrameFpr {
                src: Fpr(super::exit::SPILL_SCRATCH_FPR),
                slot: destination,
            },
        ],
    })
}

#[derive(Clone, Debug)]
pub struct OsrEntry {
    pub header: u32,
    pub entry_pc: usize,
    pub code: Vec<Instruction>,
    pub moves: Vec<Instruction>,
    pub imports: BTreeMap<super::exit::ValueId, (Location, ExitValue)>,
    pub plan: super::interval::LoweredIntervalPlan,
    pub limit_exit: GuardExit,
}

#[derive(Clone, Debug)]
pub struct OsrRun {
    pub values: BTreeMap<super::exit::ValueId, ExitValue>,
    pub limit_exit: GuardExit,
}

impl OsrEntry {
    /// Check every import against the header's allocation home and kind
    /// before the first resumed instruction executes.
    pub fn verify_imports(&self) -> Result<(), LoopKernelError> {
        let position = Position {
            block: self.header,
            index: 0,
        };
        for (value, (location, _)) in &self.imports {
            let kind = *self
                .plan
                .program
                .value_kinds
                .get(value)
                .ok_or(LoopKernelError::MissingFunction)?;
            let home = self.plan.allocation.location_at(*value, position).ok_or(
                LoopKernelError::LocationKind {
                    value: *value,
                    location: *location,
                },
            )?;
            let home_matches = matches!(
                (kind, home),
                (
                    super::adapter::NumericKind::Int32 | super::adapter::NumericKind::Int52,
                    Location::Gpr(_) | Location::Frame(_)
                ) | (
                    super::adapter::NumericKind::Double,
                    Location::Fpr(_) | Location::Frame(_)
                )
            );
            if !home_matches {
                return Err(LoopKernelError::LocationKind {
                    value: *value,
                    location: home,
                });
            }
            let file_matches = matches!(
                (kind, location),
                (
                    super::adapter::NumericKind::Int32 | super::adapter::NumericKind::Int52,
                    Location::Gpr(_) | Location::Frame(_)
                ) | (
                    super::adapter::NumericKind::Double,
                    Location::Fpr(_) | Location::Frame(_)
                )
            );
            if !file_matches {
                return Err(LoopKernelError::LocationKind {
                    value: *value,
                    location: *location,
                });
            }
        }
        Ok(())
    }

    pub fn run(&self) -> Result<OsrRun, LoopKernelError> {
        self.run_budget(OSR_STEP_LIMIT)
    }

    /// Resume at the loop header with an explicit step budget for the entry
    /// moves and the resumed code.
    pub fn run_budget(&self, fuel: usize) -> Result<OsrRun, LoopKernelError> {
        self.run_budget_with_calls(fuel, BTreeMap::new(), 0)
    }

    /// Resume with an opt-in nested call graph for call-bearing loops.
    pub fn run_budget_with_calls(
        &self,
        fuel: usize,
        call_graph: BTreeMap<u32, super::call_sim::CallNode>,
        call_fuel: usize,
    ) -> Result<OsrRun, LoopKernelError> {
        self.verify_imports()?;
        let frame = self.plan.allocation.frame.len();
        let limit = frame + self.plan.input_slots.len();
        let mut machine = Machine::new().with_calls(call_graph, call_fuel);
        machine.ensure_frame(limit);
        machine.frame_limit = Some(limit);
        for (location, value) in self.imports.values() {
            set_location(&mut machine, *location, *value)?;
        }
        let moves = match machine.try_run_from(&self.moves, 0, fuel) {
            Ok(outcome) => outcome,
            Err(super::MachineError::CallException) => {
                return Err(LoopKernelError::CallException(
                    machine.last_call.clone().map(Box::new),
                ));
            }
            Err(error) => return Err(LoopKernelError::Machine(error)),
        };
        if let super::RunOutcome::Bailed(kind) = moves {
            return Err(LoopKernelError::Bailed(kind));
        }
        let outcome = match machine.try_run_from(&self.code, self.entry_pc, fuel) {
            Ok(outcome) => outcome,
            Err(super::MachineError::CallException) => {
                return Err(LoopKernelError::CallException(
                    machine.last_call.clone().map(Box::new),
                ));
            }
            Err(error) => return Err(LoopKernelError::Machine(error)),
        };
        if let super::RunOutcome::Bailed(kind) = outcome {
            return Err(LoopKernelError::Bailed(kind));
        }
        let block = self
            .plan
            .program
            .blocks
            .get(self.plan.result_block)
            .ok_or(LoopKernelError::MissingFunction)?;
        let position = Position {
            block: block.id,
            index: block.instructions.len() as u32,
        };
        let mut values = BTreeMap::new();
        for value in &self.plan.result_values {
            let kind = *self
                .plan
                .program
                .value_kinds
                .get(value)
                .ok_or(LoopKernelError::MissingFunction)?;
            if let Some(location) = self.plan.allocation.location_at(*value, position) {
                values.insert(*value, read_location(&machine, location, kind)?);
            } else if let Some(remat) = self.plan.allocation.remat_at(*value, position)
                && let Some(computed) = remat.evaluate()
            {
                values.insert(*value, computed);
            }
        }
        Ok(OsrRun {
            values,
            limit_exit: self.limit_exit.clone(),
        })
    }
}

fn set_location(
    machine: &mut Machine,
    location: Location,
    value: ExitValue,
) -> Result<(), LoopKernelError> {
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
        _ => return Err(LoopKernelError::UnsupportedHome),
    }
    Ok(())
}

fn read_location(
    machine: &Machine,
    location: Location,
    kind: NumericKind,
) -> Result<ExitValue, LoopKernelError> {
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
        _ => return Err(LoopKernelError::UnsupportedHome),
    })
}

#[derive(Debug)]
pub enum LoopKernelError {
    MissingFunction,
    MissingLoop,
    MissingInput,
    MissingLimitExit,
    MissingLocation(super::exit::ValueId),
    UnsupportedHome,
    Bailed(BailoutKind),
    Move(MoveError),
    Machine(super::MachineError),
    CallException(Option<Box<super::call_sim::Simulation>>),
    LocationKind {
        value: super::exit::ValueId,
        location: Location,
    },
    Bytecode(super::bytecode_loop::BytecodeLoopError),
    Interval(super::interval::IntervalError),
}

impl fmt::Display for LoopKernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingFunction => write!(f, "missing function block"),
            Self::MissingLoop => write!(f, "missing loop header"),
            Self::MissingInput => write!(f, "missing loop input"),
            Self::MissingLimitExit => write!(f, "missing loop limit exit"),
            Self::MissingLocation(value) => write!(f, "no location for loop value {value}"),
            Self::UnsupportedHome => write!(f, "unsupported OSR import or value home"),
            Self::Bailed(kind) => write!(f, "osr bailed with {kind:?}"),
            Self::Move(error) => write!(f, "osr move: {error}"),
            Self::Machine(error) => write!(f, "machine: {error}"),
            Self::CallException(_) => write!(f, "nested call raised an exception"),
            Self::LocationKind { value, location } => {
                write!(f, "OSR import {value} does not fit {location:?}")
            }
            Self::Bytecode(error) => write!(f, "bytecode: {error}"),
            Self::Interval(error) => write!(f, "interval: {error}"),
        }
    }
}

impl std::error::Error for LoopKernelError {}

impl From<MoveError> for LoopKernelError {
    fn from(error: MoveError) -> Self {
        Self::Move(error)
    }
}

impl From<super::bytecode_loop::BytecodeLoopError> for LoopKernelError {
    fn from(error: super::bytecode_loop::BytecodeLoopError) -> Self {
        Self::Bytecode(error)
    }
}

impl From<super::interval::IntervalError> for LoopKernelError {
    fn from(error: super::interval::IntervalError) -> Self {
        Self::Interval(error)
    }
}
