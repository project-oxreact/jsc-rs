// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGOSRExit.cpp,DFGOSRExit.h,DFGSpeculativeJIT.cpp}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Deoptimization from a bailing callee into its caller at an exact numeric
//! guard PC. Reconstructs mixed Int32/Int52/double values, including signed
//! zero, from checked exit slots and caller homes.

use std::collections::BTreeMap;
use std::fmt;

use super::adapter::{ExitValue, Location};
use super::call_frame::ArgKind;
use super::emitted::EmittedSnapshot;
use super::exit::{Allocation, ExitError, ExitSideTable, Program, RecoveryTechnique, ValueId};
use super::{Fpr, Gpr, Machine};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallerHome {
    Register(Location),
    Stack(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallerLive {
    pub value: ValueId,
    pub kind: ArgKind,
    pub home: CallerHome,
}

#[derive(Clone, Debug)]
pub struct DeoptPlan {
    pub guard_pc: usize,
    pub caller_live: Vec<CallerLive>,
    pub callee: ExitSideTable,
    pub program: Program,
    pub caller_sp: u32,
    pub caller_fp: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reconstruction {
    pub guard_pc: usize,
    pub caller_values: BTreeMap<ValueId, ExitValue>,
    pub callee_values: BTreeMap<ValueId, ExitValue>,
    pub sp: u32,
    pub fp: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeoptError {
    WrongGuard { expected: usize, found: usize },
    MissingCallerValue(ValueId),
    InvalidLayout,
    Callee(ExitError),
    TypeMismatch(ValueId),
}

impl fmt::Display for DeoptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongGuard { expected, found } => {
                write!(f, "guard PC {found} does not match {expected}")
            }
            Self::MissingCallerValue(value) => write!(f, "caller value {value} is missing"),
            Self::InvalidLayout => write!(f, "invalid deopt layout"),
            Self::Callee(error) => write!(f, "callee exit: {error}"),
            Self::TypeMismatch(value) => write!(f, "value {value} kind mismatch"),
        }
    }
}

impl std::error::Error for DeoptError {}

impl From<ExitError> for DeoptError {
    fn from(error: ExitError) -> Self {
        Self::Callee(error)
    }
}

pub fn deopt(
    plan: &DeoptPlan,
    callee: &EmittedSnapshot,
    caller: &EmittedSnapshot,
) -> Result<Reconstruction, DeoptError> {
    let found = plan.callee.position.index as usize;
    if plan.guard_pc != found {
        return Err(DeoptError::WrongGuard {
            expected: plan.guard_pc,
            found,
        });
    }
    let mut machine = Machine::new();
    machine.gpr = callee.gpr;
    machine.fpr = callee.fpr;
    machine.frame = callee.frame.clone();
    for slot in &plan.callee.slots {
        if let RecoveryTechnique::Register(Location::Frame(index)) = slot.technique
            && index as usize >= callee.frame.len()
        {
            return Err(DeoptError::Callee(ExitError::KindLocationMismatch {
                value: slot.value,
                kind: slot.kind,
            }));
        }
    }
    let mut locations = BTreeMap::new();
    for slot in &plan.callee.slots {
        if let RecoveryTechnique::Register(location) = slot.technique {
            locations.insert(slot.value, location);
        }
    }
    let allocation = Allocation {
        locations,
        frame: plan.callee.frame.clone(),
    };
    let callee_state = plan
        .callee
        .rebuild(&plan.program, &allocation, &machine)
        .map_err(DeoptError::Callee)?;

    let mut caller_values = BTreeMap::new();
    for live in &plan.caller_live {
        let value = match live.home {
            CallerHome::Register(Location::Gpr(register)) => match live.kind {
                ArgKind::Int32 => ExitValue::Int32(caller.gpr[register.0 as usize] as u32 as i32),
                ArgKind::Int52 => ExitValue::Int52(caller.gpr[register.0 as usize] as i64),
                ArgKind::Double => return Err(DeoptError::TypeMismatch(live.value)),
            },
            CallerHome::Register(Location::Fpr(register)) => {
                if live.kind != ArgKind::Double {
                    return Err(DeoptError::TypeMismatch(live.value));
                }
                ExitValue::Double(f64::from_bits(caller.fpr[register.0 as usize]))
            }
            CallerHome::Register(Location::Frame(slot)) => {
                let bits = caller
                    .frame
                    .get(slot as usize)
                    .copied()
                    .ok_or(DeoptError::MissingCallerValue(live.value))?;
                value_from_bits(bits, live.kind).ok_or(DeoptError::TypeMismatch(live.value))?
            }
            CallerHome::Stack(offset) => {
                let address = plan
                    .caller_sp
                    .checked_add(offset)
                    .ok_or(DeoptError::InvalidLayout)?;
                let bits = caller
                    .stack
                    .get(&address)
                    .copied()
                    .ok_or(DeoptError::MissingCallerValue(live.value))?;
                value_from_bits(bits, live.kind).ok_or(DeoptError::TypeMismatch(live.value))?
            }
        };
        caller_values.insert(live.value, value);
    }
    Ok(Reconstruction {
        guard_pc: plan.guard_pc,
        caller_values,
        callee_values: callee_state.values,
        sp: plan.caller_sp,
        fp: plan.caller_fp,
    })
}

fn value_from_bits(bits: u64, kind: ArgKind) -> Option<ExitValue> {
    match kind {
        ArgKind::Int32 => Some(ExitValue::Int32(bits as u32 as i32)),
        ArgKind::Int52 => Some(ExitValue::Int52(bits as i64)),
        ArgKind::Double => Some(ExitValue::Double(f64::from_bits(bits))),
    }
}

/// Build a minimal allocation for a caller home table.
pub fn caller_home_location(home: CallerHome) -> Option<Location> {
    match home {
        CallerHome::Register(location) => Some(location),
        CallerHome::Stack(_) => None,
    }
}

/// Convenience: register a GPR/FP caller home.
pub fn caller_gpr(register: u8) -> CallerHome {
    CallerHome::Register(Location::Gpr(Gpr(register)))
}

pub fn caller_fpr(register: u8) -> CallerHome {
    CallerHome::Register(Location::Fpr(Fpr(register)))
}
