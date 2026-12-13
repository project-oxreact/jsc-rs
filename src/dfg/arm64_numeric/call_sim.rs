// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGJITCode.cpp,DFGOSRExit.cpp}
//   Source/JavaScriptCore/jit/AssemblyHelpers.cpp
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Bounded simulation of nested direct numeric calls over checked AAPCS64
//! frames. The simulator models argument banks, stack arguments, callee saves,
//! caller-saved clobbers, exception unwinding, exact fuel and frame
//! reconstruction.

use std::collections::BTreeMap;
use std::fmt;

use super::adapter::Location;
use super::call_frame::{ArgKind, ArgLocation, CallFramePlan, CalleeSaved, FrameRefusal};
use super::{Fpr, Gpr};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CallValue {
    Int32(i32),
    Int52(i64),
    Double(f64),
}

impl CallValue {
    pub fn kind(self) -> ArgKind {
        match self {
            Self::Int32(_) => ArgKind::Int32,
            Self::Int52(_) => ArgKind::Int52,
            Self::Double(_) => ArgKind::Double,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultOp {
    Identity,
    AddInt32,
    AddDouble,
}

#[derive(Clone, Debug)]
pub enum CallBody {
    Leaf(CallValue),
    Call { callee: Box<CallNode>, op: ResultOp },
    Throw,
}

#[derive(Clone, Debug)]
pub struct CallNode {
    pub plan: CallFramePlan,
    pub args: Vec<CallValue>,
    pub body: CallBody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallOutcome {
    Return,
    Exception,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameSnapshot {
    pub gpr: BTreeMap<u8, CallValue>,
    pub fpr: BTreeMap<u8, CallValue>,
    pub stack: BTreeMap<u32, CallValue>,
    pub callee_saved: BTreeMap<CalleeSaved, CallValue>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Simulation {
    pub outcome: CallOutcome,
    pub result: Option<CallValue>,
    pub snapshot: FrameSnapshot,
    /// Direct child simulation, retained for caller/child reconstruction.
    pub child: Option<Box<Simulation>>,
    pub calls: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    FuelExhausted,
    InvalidLayout(FrameRefusal),
    TypeMismatch,
    StackOverflow,
    DepthExceeded,
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FuelExhausted => write!(f, "call fuel exhausted"),
            Self::InvalidLayout(error) => write!(f, "invalid frame layout: {error}"),
            Self::TypeMismatch => write!(f, "argument or result kind mismatch"),
            Self::StackOverflow => write!(f, "stack argument overflow"),
            Self::DepthExceeded => write!(f, "nested call depth exceeded"),
        }
    }
}

impl std::error::Error for CallError {}

pub fn simulate(node: &CallNode, fuel: usize) -> Result<Simulation, CallError> {
    simulate_at(node, fuel, 0)
}

fn simulate_at(node: &CallNode, fuel: usize, depth: usize) -> Result<Simulation, CallError> {
    if fuel == 0 {
        return Err(CallError::FuelExhausted);
    }
    if depth > 256 {
        return Err(CallError::DepthExceeded);
    }
    node.plan.validate().map_err(CallError::InvalidLayout)?;
    if node.args.len() != node.plan.args.len() {
        return Err(CallError::TypeMismatch);
    }
    let mut gpr = BTreeMap::new();
    let mut fpr = BTreeMap::new();
    let mut stack = BTreeMap::new();
    for ((arg, expected), location) in node
        .args
        .iter()
        .zip(node.plan.args.iter())
        .zip(node.plan.arg_locations.iter())
    {
        if arg.kind() != *expected {
            return Err(CallError::TypeMismatch);
        }
        match location {
            ArgLocation::Gpr(register) => {
                gpr.insert(register.0, *arg);
            }
            ArgLocation::Fpr(register) => {
                fpr.insert(register.0, *arg);
            }
            ArgLocation::Stack(offset) => {
                if *offset >= node.plan.frame_bytes {
                    return Err(CallError::StackOverflow);
                }
                stack.insert(*offset, *arg);
            }
        }
    }
    let mut callee_saved = BTreeMap::new();
    for (index, saved) in node.plan.callee_saved.iter().enumerate() {
        let value = CallValue::Int32(index as i32 + 1);
        callee_saved.insert(*saved, value);
        match saved {
            CalleeSaved::Gpr(register) => {
                gpr.insert(register.0, value);
            }
            CalleeSaved::Fpr(register) => {
                fpr.insert(register.0, value);
            }
        }
    }
    let mut snapshot = FrameSnapshot {
        gpr,
        fpr,
        stack,
        callee_saved,
    };
    match &node.body {
        CallBody::Leaf(value) => {
            if node.plan.result != Some(value.kind()) {
                return Err(CallError::TypeMismatch);
            }
            set_result(&mut snapshot, node.plan.result_location, *value)?;
            Ok(Simulation {
                outcome: CallOutcome::Return,
                result: Some(*value),
                snapshot,
                child: None,
                calls: 1,
            })
        }
        CallBody::Throw => Ok(Simulation {
            outcome: CallOutcome::Exception,
            result: None,
            snapshot,
            child: None,
            calls: 1,
        }),
        CallBody::Call { callee, op } => {
            let child = simulate_at(callee, fuel - 1, depth + 1)?;
            if child.outcome == CallOutcome::Exception {
                return Ok(Simulation {
                    outcome: CallOutcome::Exception,
                    result: None,
                    snapshot,
                    child: Some(Box::new(child)),
                    calls: 1,
                });
            }
            // Caller-saved registers are clobbered; callee-saved values survive.
            snapshot
                .gpr
                .retain(|register, _| *register >= 19 && *register <= 28);
            snapshot
                .fpr
                .retain(|register, _| *register >= 8 && *register <= 15);
            restore_callee_saved(&mut snapshot);
            let child_result = child.result.ok_or(CallError::TypeMismatch)?;
            let result = match op {
                ResultOp::Identity => child_result,
                ResultOp::AddInt32 => {
                    let lhs = first_arg(node, ArgKind::Int32)?;
                    let (CallValue::Int32(lhs), CallValue::Int32(rhs)) = (lhs, child_result) else {
                        return Err(CallError::TypeMismatch);
                    };
                    CallValue::Int32(lhs.wrapping_add(rhs))
                }
                ResultOp::AddDouble => {
                    let lhs = first_arg(node, ArgKind::Double)?;
                    let (CallValue::Double(lhs), CallValue::Double(rhs)) = (lhs, child_result)
                    else {
                        return Err(CallError::TypeMismatch);
                    };
                    CallValue::Double(lhs + rhs)
                }
            };
            set_result(&mut snapshot, node.plan.result_location, result)?;
            let calls = child.calls + 1;
            Ok(Simulation {
                outcome: CallOutcome::Return,
                result: Some(result),
                snapshot,
                child: Some(Box::new(child)),
                calls,
            })
        }
    }
}

fn restore_callee_saved(snapshot: &mut FrameSnapshot) {
    for (saved, value) in &snapshot.callee_saved {
        match saved {
            CalleeSaved::Gpr(register) => {
                snapshot.gpr.insert(register.0, *value);
            }
            CalleeSaved::Fpr(register) => {
                snapshot.fpr.insert(register.0, *value);
            }
        }
    }
}

fn first_arg(node: &CallNode, kind: ArgKind) -> Result<CallValue, CallError> {
    node.args
        .iter()
        .copied()
        .find(|value| value.kind() == kind)
        .ok_or(CallError::TypeMismatch)
}

fn set_result(
    snapshot: &mut FrameSnapshot,
    location: Option<Location>,
    value: CallValue,
) -> Result<(), CallError> {
    match location {
        Some(Location::Gpr(register)) => {
            snapshot.gpr.insert(register.0, value);
        }
        Some(Location::Fpr(register)) => {
            snapshot.fpr.insert(register.0, value);
        }
        Some(Location::Frame(_)) | None => return Err(CallError::TypeMismatch),
    }
    Ok(())
}

/// Verify that every emitted frame word decodes back to the same word.
pub fn decoded_roundtrip(plan: &CallFramePlan) -> bool {
    plan.words().into_iter().all(|word| {
        super::call_frame::decode_frame_word(word)
            .map(|op| op.word() == word)
            .unwrap_or(false)
    })
}

/// A convenient callee-saved register set for tests.
pub fn callee_saved_pair() -> Vec<CalleeSaved> {
    vec![CalleeSaved::Gpr(Gpr(19)), CalleeSaved::Fpr(Fpr(8))]
}
