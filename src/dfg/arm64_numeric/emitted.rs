// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGJITCode.cpp,DFGOSRExit.cpp}
//   Source/JavaScriptCore/jit/AssemblyHelpers.cpp
//   Source/JavaScriptCore/assembler/MacroAssemblerARM64.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! One checked emitted stream combining AAPCS64 frame movement, numeric DFG
//! instructions, spill loads/stores and nested direct calls. Execution is a
//! bounded interpreter over the same words the independent decoder accepts.

use std::collections::BTreeMap;
use std::fmt;

use super::adapter::{ExitValue, Location};
use super::call_frame::{
    ArgKind, CallFramePlan, FrameOp, FrameRefusal, SourceLocation, decode_frame_word,
};
use super::call_sim::CallValue;
use super::encode::{DecodeError, decode_word, encode};
use super::{BailoutKind, Fpr, Gpr, Instruction, Machine, MachineError, RunOutcome};

#[derive(Clone, Debug)]
pub enum EmittedOp {
    Frame(FrameOp),
    Dfg(Instruction),
    Call(EmittedCall),
}

#[derive(Clone, Debug)]
pub struct EmittedCall {
    pub plan: CallFramePlan,
    pub sources: Vec<SourceLocation>,
    pub callee: Box<EmittedProgram>,
    pub result: Option<Location>,
}

impl EmittedCall {
    pub fn marshalling_words(&self) -> Result<Vec<u32>, FrameRefusal> {
        self.plan
            .marshal(&self.sources)
            .map(|ops| ops.into_iter().map(|op| op.word()).collect())
    }
}

#[derive(Clone, Debug)]
pub struct EmittedProgram {
    pub ops: Vec<EmittedOp>,
    pub result: Option<ArgKind>,
    pub stack_limit: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmittedSnapshot {
    pub gpr: [u64; 32],
    pub fpr: [u64; 32],
    pub frame: Vec<u64>,
    pub stack: BTreeMap<u32, u64>,
    pub sp: u32,
    pub fp: u32,
}

#[derive(Clone, Debug)]
pub struct EmittedRun {
    pub result: Option<CallValue>,
    pub snapshot: EmittedSnapshot,
    pub calls: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmittedError {
    FuelExhausted,
    StackBounds,
    InvalidLayout(FrameRefusal),
    Decode(DecodeError),
    Bailout {
        pc: usize,
        kind: BailoutKind,
        snapshot: Box<EmittedSnapshot>,
    },
    Machine(MachineError),
    MissingResult,
    TypeMismatch,
    DepthExceeded,
}

impl fmt::Display for EmittedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FuelExhausted => write!(f, "emitted fuel exhausted"),
            Self::StackBounds => write!(f, "stack bounds exceeded"),
            Self::InvalidLayout(error) => write!(f, "invalid frame layout: {error}"),
            Self::Machine(error) => write!(f, "machine: {error}"),
            Self::Decode(error) => write!(f, "decode error: {error:?}"),
            Self::Bailout { pc, kind, .. } => write!(f, "bailout at {pc}: {kind:?}"),
            Self::MissingResult => write!(f, "missing result"),
            Self::TypeMismatch => write!(f, "type mismatch"),
            Self::DepthExceeded => write!(f, "call depth exceeded"),
        }
    }
}

impl std::error::Error for EmittedError {}

struct State {
    machine: Machine,
    stack: BTreeMap<u32, u64>,
    sp: u32,
    fp: u32,
    lr: u32,
    stack_limit: u32,
    fuel: usize,
    calls: usize,
}

impl State {
    fn new(stack_limit: u32, fuel: usize) -> Self {
        Self {
            machine: Machine::new(),
            stack: BTreeMap::new(),
            sp: stack_limit,
            fp: stack_limit,
            lr: 0,
            stack_limit,
            fuel,
            calls: 0,
        }
    }

    fn snapshot(&self) -> EmittedSnapshot {
        EmittedSnapshot {
            gpr: self.machine.gpr,
            fpr: self.machine.fpr,
            frame: self.machine.frame.clone(),
            stack: self.stack.clone(),
            sp: self.sp,
            fp: self.fp,
        }
    }

    fn check(&self, address: u32, bytes: u32) -> Result<(), EmittedError> {
        if address
            .checked_add(bytes)
            .is_none_or(|end| end > self.stack_limit)
        {
            return Err(EmittedError::StackBounds);
        }
        Ok(())
    }

    fn store(&mut self, offset: u32, value: u64) -> Result<(), EmittedError> {
        let address = self
            .sp
            .checked_add(offset)
            .ok_or(EmittedError::StackBounds)?;
        self.check(address, 8)?;
        self.stack.insert(address, value);
        Ok(())
    }

    fn load(&self, offset: u32) -> Result<u64, EmittedError> {
        let address = self
            .sp
            .checked_add(offset)
            .ok_or(EmittedError::StackBounds)?;
        self.check(address, 8)?;
        Ok(self.stack.get(&address).copied().unwrap_or(0))
    }

    fn execute_frame(&mut self, op: FrameOp) -> Result<Option<CallValue>, EmittedError> {
        match op {
            FrameOp::StpFpLr => {
                self.sp = self.sp.checked_sub(16).ok_or(EmittedError::StackBounds)?;
                self.check(self.sp, 16)?;
                self.stack.insert(self.sp, u64::from(self.fp));
                self.stack.insert(self.sp + 8, u64::from(self.lr));
            }
            FrameOp::LdpFpLr => {
                self.fp = self.stack.get(&self.sp).copied().unwrap_or(0) as u32;
                self.lr = self.stack.get(&(self.sp + 8)).copied().unwrap_or(0) as u32;
                self.sp = self.sp.checked_add(16).ok_or(EmittedError::StackBounds)?;
                self.check(self.sp, 0)?;
            }
            FrameOp::MovFpSp => self.fp = self.sp,
            FrameOp::SubSp(imm) => {
                self.sp = self.sp.checked_sub(imm).ok_or(EmittedError::StackBounds)?;
            }
            FrameOp::AddSp(imm) => {
                self.sp = self.sp.checked_add(imm).ok_or(EmittedError::StackBounds)?;
                self.check(self.sp, 0)?;
            }
            FrameOp::StrGpr { src, offset } => {
                self.store(offset, self.machine.u64(src))?;
            }
            FrameOp::LdrGpr { dst, offset } => {
                self.machine.set_u64(dst, self.load(offset)?);
            }
            FrameOp::StrFpr { src, offset } => {
                self.store(offset, self.machine.fpr[src.0 as usize])?;
            }
            FrameOp::LdrFpr { dst, offset } => {
                self.machine.fpr[dst.0 as usize] = self.load(offset)?;
            }
            FrameOp::MovGpr { dst, src } => {
                self.machine.set_u64(dst, self.machine.u64(src));
            }
            FrameOp::MovFpr { dst, src } => {
                self.machine.fpr[dst.0 as usize] = self.machine.fpr[src.0 as usize];
            }
            FrameOp::Bl { .. } => return Err(EmittedError::TypeMismatch),
            FrameOp::Ret => return Ok(None),
        }
        Ok(None)
    }
}

impl EmittedProgram {
    pub fn new(ops: Vec<EmittedOp>, result: Option<ArgKind>, stack_limit: u32) -> Self {
        Self {
            ops,
            result,
            stack_limit,
        }
    }

    pub fn run(&self, fuel: usize) -> Result<EmittedRun, EmittedError> {
        self.run_with_inputs(&[], fuel)
    }

    pub fn run_with_inputs(
        &self,
        inputs: &[(Location, CallValue)],
        fuel: usize,
    ) -> Result<EmittedRun, EmittedError> {
        let mut state = State::new(self.stack_limit, fuel);
        for (location, value) in inputs {
            match location {
                Location::Gpr(register) => {
                    set_result(&mut state, Some(Location::Gpr(*register)), *value)?;
                }
                Location::Fpr(register) => {
                    set_result(&mut state, Some(Location::Fpr(*register)), *value)?;
                }
                Location::Frame(slot) => {
                    let bits = match value {
                        CallValue::Int32(value) => u64::from(*value as u32),
                        CallValue::Int52(value) => *value as u64,
                        CallValue::Double(value) => value.to_bits(),
                    };
                    state.machine.set_frame_u64(*slot, bits);
                }
            }
        }
        let result = self.run_state(&mut state, 0)?;
        Ok(EmittedRun {
            result,
            snapshot: state.snapshot(),
            calls: state.calls,
        })
    }

    fn run_state(
        &self,
        state: &mut State,
        depth: usize,
    ) -> Result<Option<CallValue>, EmittedError> {
        if state.fuel == 0 {
            return Err(EmittedError::FuelExhausted);
        }
        if depth > 256 {
            return Err(EmittedError::DepthExceeded);
        }
        let saved_gpr: [u64; 10] = std::array::from_fn(|index| state.machine.gpr[19 + index]);
        let saved_fpr: [u64; 8] = std::array::from_fn(|index| state.machine.fpr[8 + index]);
        for (index, op) in self.ops.iter().enumerate() {
            match op {
                EmittedOp::Frame(frame) => {
                    state.execute_frame(*frame)?;
                }
                EmittedOp::Dfg(instruction) => {
                    let code = [instruction.clone()];
                    let outcome = state.machine.run(&code).map_err(EmittedError::Machine)?;
                    if let RunOutcome::Bailed(kind) = outcome {
                        return Err(EmittedError::Bailout {
                            pc: index,
                            kind,
                            snapshot: Box::new(state.snapshot()),
                        });
                    }
                }
                EmittedOp::Call(call) => {
                    state.fuel -= 1;
                    state.calls += 1;
                    call.plan.validate().map_err(EmittedError::InvalidLayout)?;
                    let call_sp = state.sp;
                    let call_fp = state.fp;
                    let marshal = call
                        .plan
                        .marshal(&call.sources)
                        .map_err(EmittedError::InvalidLayout)?;
                    let mut ops = Vec::new();
                    ops.extend(call.plan.prologue.iter().copied().map(EmittedOp::Frame));
                    ops.extend(marshal.into_iter().map(EmittedOp::Frame));
                    ops.extend(call.callee.ops.iter().cloned());
                    ops.extend(call.plan.epilogue.iter().copied().map(EmittedOp::Frame));
                    let program = EmittedProgram {
                        ops,
                        result: call.callee.result,
                        stack_limit: call.callee.stack_limit,
                    };
                    let result = program.run_state(state, depth + 1)?;
                    state.sp = call_sp;
                    state.fp = call_fp;
                    for (index, value) in saved_gpr.into_iter().enumerate() {
                        state.machine.gpr[19 + index] = value;
                    }
                    for (index, value) in saved_fpr.into_iter().enumerate() {
                        state.machine.fpr[8 + index] = value;
                    }
                    if let Some(result) = result {
                        set_result(state, call.result, result)?;
                    }
                }
            }
        }
        read_result(state, self.result)
    }

    /// Decode every emitted frame and DFG word independently.
    pub fn decoded_roundtrip(&self) -> Result<(), EmittedError> {
        for op in &self.ops {
            match op {
                EmittedOp::Frame(frame) => {
                    if decode_frame_word(frame.word())
                        .map_err(EmittedError::InvalidLayout)?
                        .word()
                        != frame.word()
                    {
                        return Err(EmittedError::TypeMismatch);
                    }
                }
                EmittedOp::Dfg(instruction) => {
                    let encoded = encode(std::slice::from_ref(instruction))
                        .map_err(|_| EmittedError::TypeMismatch)?;
                    for word in encoded.words {
                        let decoded = decode_word(word).map_err(EmittedError::Decode)?;
                        if decoded.word() != word {
                            return Err(EmittedError::TypeMismatch);
                        }
                    }
                }
                EmittedOp::Call(call) => {
                    call.plan.validate().map_err(EmittedError::InvalidLayout)?;
                    for word in call.plan.words() {
                        decode_frame_word(word).map_err(EmittedError::InvalidLayout)?;
                    }
                    call.callee.decoded_roundtrip()?;
                }
            }
        }
        Ok(())
    }
}

fn set_result(
    state: &mut State,
    location: Option<Location>,
    value: CallValue,
) -> Result<(), EmittedError> {
    match (location, value) {
        (Some(Location::Gpr(register)), CallValue::Int32(value)) => {
            state.machine.set_u64(register, u64::from(value as u32));
        }
        (Some(Location::Gpr(register)), CallValue::Int52(value)) => {
            state.machine.set_u64(register, value as u64);
        }
        (Some(Location::Fpr(register)), CallValue::Double(value)) => {
            state.machine.set_f64(register, value);
        }
        _ => return Err(EmittedError::TypeMismatch),
    }
    Ok(())
}

fn read_result(state: &State, kind: Option<ArgKind>) -> Result<Option<CallValue>, EmittedError> {
    match kind {
        None => Ok(None),
        Some(ArgKind::Int32) => Ok(Some(CallValue::Int32(
            state.machine.u64(Gpr(0)) as u32 as i32
        ))),
        Some(ArgKind::Int52) => Ok(Some(CallValue::Int52(state.machine.u64(Gpr(0)) as i64))),
        Some(ArgKind::Double) => Ok(Some(CallValue::Double(state.machine.f64(Fpr(0))))),
    }
}

/// Convert a caller interval location into a real caller home for marshalling.
pub fn caller_home(location: Location) -> SourceLocation {
    match location {
        Location::Gpr(register) => SourceLocation::Gpr(register),
        Location::Fpr(register) => SourceLocation::Fpr(register),
        Location::Frame(slot) => SourceLocation::Stack(slot * 8),
    }
}

/// Read a snapshot value as an exit value, preserving signed zero bits.
pub fn snapshot_value(
    snapshot: &EmittedSnapshot,
    location: Location,
    kind: ArgKind,
) -> Option<ExitValue> {
    match (location, kind) {
        (Location::Gpr(register), ArgKind::Int32) => Some(ExitValue::Int32(
            snapshot.gpr[register.0 as usize] as u32 as i32,
        )),
        (Location::Gpr(register), ArgKind::Int52) => {
            Some(ExitValue::Int52(snapshot.gpr[register.0 as usize] as i64))
        }
        (Location::Fpr(register), ArgKind::Double) => Some(ExitValue::Double(f64::from_bits(
            snapshot.fpr[register.0 as usize],
        ))),
        (Location::Frame(slot), _) => {
            snapshot
                .frame
                .get(slot as usize)
                .copied()
                .map(|bits| match kind {
                    ArgKind::Int32 => ExitValue::Int32(bits as u32 as i32),
                    ArgKind::Int52 => ExitValue::Int52(bits as i64),
                    ArgKind::Double => ExitValue::Double(f64::from_bits(bits)),
                })
        }
        _ => None,
    }
}
