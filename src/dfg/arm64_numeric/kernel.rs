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

use super::adapter::{ExitValue, Location};
use super::call_frame::ArgKind;
use super::call_sim::CallValue;
use super::emitted::{EmittedError, EmittedOp, EmittedProgram, EmittedSnapshot};
use super::{BailoutKind, BailoutPlan, Condition, Fpr, Gpr, Instruction, Recovery};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelKind {
    Int32Add,
    DoubleAdd,
    MixedAdd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardExit {
    pub emitted_pc: usize,
    pub bytecode_pc: u32,
    pub kind: BailoutKind,
    pub expected: ArgKind,
    pub actual: Option<ArgKind>,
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
        let (first, second) = (inputs[0], inputs[1]);
        let (input_ops, expected) = match self.kind {
            KernelKind::Int32Add => {
                if first.kind() != ArgKind::Int32 || second.kind() != ArgKind::Int32 {
                    let actual = if first.kind() != ArgKind::Int32 {
                        first.kind()
                    } else {
                        second.kind()
                    };
                    return Err(KernelError::Guard {
                        guard: GuardExit {
                            emitted_pc: 0,
                            bytecode_pc: self.bytecode_pc,
                            kind: BailoutKind::BadType,
                            expected: ArgKind::Int32,
                            actual: Some(actual),
                            note: "expected int32 inputs",
                        },
                        snapshot: None,
                    });
                }
                (
                    vec![
                        (Location::Gpr(Gpr(0)), first),
                        (Location::Gpr(Gpr(1)), second),
                    ],
                    ArgKind::Int32,
                )
            }
            KernelKind::DoubleAdd => {
                if first.kind() != ArgKind::Double || second.kind() != ArgKind::Double {
                    return Err(KernelError::Guard {
                        guard: GuardExit {
                            emitted_pc: 0,
                            bytecode_pc: self.bytecode_pc,
                            kind: BailoutKind::BadType,
                            expected: ArgKind::Double,
                            actual: Some(if first.kind() != ArgKind::Double {
                                first.kind()
                            } else {
                                second.kind()
                            }),
                            note: "expected double inputs",
                        },
                        snapshot: None,
                    });
                }
                (
                    vec![
                        (Location::Fpr(Fpr(0)), first),
                        (Location::Fpr(Fpr(1)), second),
                    ],
                    ArgKind::Double,
                )
            }
            KernelKind::MixedAdd => {
                let int = match (first, second) {
                    (CallValue::Int32(value), CallValue::Double(double)) => Some((value, double)),
                    (CallValue::Double(double), CallValue::Int32(value)) => Some((value, double)),
                    _ => None,
                };
                let Some((int, double)) = int else {
                    return Err(KernelError::Guard {
                        guard: GuardExit {
                            emitted_pc: 0,
                            bytecode_pc: self.bytecode_pc,
                            kind: BailoutKind::BadType,
                            expected: ArgKind::Double,
                            actual: Some(first.kind()),
                            note: "expected mixed int/double inputs",
                        },
                        snapshot: None,
                    });
                };
                (
                    vec![
                        (Location::Gpr(Gpr(0)), CallValue::Int32(int)),
                        (Location::Fpr(Fpr(1)), CallValue::Double(double)),
                    ],
                    ArgKind::Double,
                )
            }
        };
        let program = EmittedProgram::new(self.ops.clone(), Some(expected), 4096);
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
                let guard = self
                    .guards
                    .iter()
                    .find(|guard| guard.emitted_pc == pc && guard.kind == kind)
                    .cloned()
                    .ok_or(KernelError::TypeMismatch)?;
                Err(KernelError::Guard {
                    guard,
                    snapshot: Some(snapshot),
                })
            }
            Err(error) => Err(KernelError::Emitted(error)),
        }
    }
}

/// Loop entry and precise limit-exit metadata over a real bytecode loop.
#[derive(Clone, Debug)]
pub struct LoopKernelPlan {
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
            entry_values,
            limit_exit: GuardExit {
                emitted_pc: limit_pc,
                bytecode_pc,
                kind: BailoutKind::BadType,
                expected: ArgKind::Int32,
                actual: None,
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
}

#[derive(Debug)]
pub enum LoopKernelError {
    MissingFunction,
    MissingLoop,
    MissingInput,
    MissingLimitExit,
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
            Self::Bytecode(error) => write!(f, "bytecode: {error}"),
            Self::Interval(error) => write!(f, "interval: {error}"),
        }
    }
}

impl std::error::Error for LoopKernelError {}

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
