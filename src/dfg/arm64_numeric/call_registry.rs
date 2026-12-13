// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp,DFGCallRecord.h,DFGSpeculativeJIT.cpp}
//   Source/JavaScriptCore/bytecode/BytecodeList.rb
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Known numeric callees for real bytecode `op_call` sites. A registry entry
//! binds one call-site bytecode offset to a checked identity, an optional
//! callee-register check and a bounded `CallNode` ABI. Lowering refuses sites
//! without an entry, mismatched arity, stack arguments or unsupported kinds.

use std::collections::BTreeMap;
use std::fmt;

use super::adapter::{Location, NumericKind};
use super::call_frame::{ArgKind, ArgLocation};
use super::call_sim::CallNode;

/// Builtin ids at or above this base name a registered nested call rather than
/// one of the small leaf builtins in the machine.
pub const CALL_BUILTIN_BASE: u32 = 0x1000_0000;

/// One registered callee at a bytecode call site.
#[derive(Clone, Debug)]
pub struct CalleeSpec {
    pub identity: u32,
    /// Optional bytecode register (raw offset) holding the callee identity.
    pub callee_local: Option<i32>,
    /// Whether the bytecode argument window includes a receiver slot that maps
    /// to the first ABI argument.
    pub include_receiver: bool,
    /// Template used for the nested bounded call.
    pub node: CallNode,
}

impl CalleeSpec {
    pub fn new(identity: u32, node: CallNode) -> Self {
        Self {
            identity,
            callee_local: None,
            include_receiver: false,
            node,
        }
    }

    pub fn with_callee_local(mut self, raw: i32) -> Self {
        self.callee_local = Some(raw);
        self
    }

    pub fn with_receiver(mut self) -> Self {
        self.include_receiver = true;
        self
    }

    /// ABI locations for the nested call, refusing stack arguments.
    pub fn abi(&self) -> Result<Vec<Location>, CallRegistryError> {
        let mut locations = Vec::with_capacity(self.node.plan.args.len());
        for location in &self.node.plan.arg_locations {
            match location {
                ArgLocation::Gpr(register) => locations.push(Location::Gpr(*register)),
                ArgLocation::Fpr(register) => locations.push(Location::Fpr(*register)),
                ArgLocation::Stack(_) => return Err(CallRegistryError::StackArguments),
            }
        }
        Ok(locations)
    }

    pub fn result_kind(&self) -> Result<Option<NumericKind>, CallRegistryError> {
        self.node.plan.result.map(numeric_kind).transpose()
    }
}

/// Errors from validating a registered callee.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallRegistryError {
    StackArguments,
    UnsupportedKind(ArgKind),
    InvalidCalleeLayout,
}

impl fmt::Display for CallRegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StackArguments => write!(f, "registered call uses stack arguments"),
            Self::UnsupportedKind(kind) => write!(f, "unsupported argument kind {kind:?}"),
            Self::InvalidCalleeLayout => write!(f, "invalid registered callee layout"),
        }
    }
}

impl std::error::Error for CallRegistryError {}

/// Call-site offset to callee binding.
#[derive(Clone, Debug, Default)]
pub struct CallRegistry {
    sites: BTreeMap<usize, CalleeSpec>,
}

impl CallRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        call_site: usize,
        spec: CalleeSpec,
    ) -> Result<(), CallRegistryError> {
        if !spec.node.plan.validate().is_ok() {
            return Err(CallRegistryError::InvalidCalleeLayout);
        }
        spec.abi()?;
        spec.result_kind()?;
        self.sites.insert(call_site, spec);
        Ok(())
    }

    pub fn get(&self, call_site: usize) -> Option<&CalleeSpec> {
        self.sites.get(&call_site)
    }

    pub fn len(&self) -> usize {
        self.sites.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }

    pub fn builtin(identity: u32) -> u32 {
        CALL_BUILTIN_BASE.wrapping_add(identity)
    }

    pub fn is_registered_builtin(builtin: u32) -> bool {
        builtin >= CALL_BUILTIN_BASE
    }
}

pub fn numeric_kind(kind: ArgKind) -> Result<NumericKind, CallRegistryError> {
    match kind {
        ArgKind::Int32 => Ok(NumericKind::Int32),
        ArgKind::Int52 => Ok(NumericKind::Int52),
        ArgKind::Double => Ok(NumericKind::Double),
    }
}
