// SPDX-License-Identifier: BSD-3-Clause
//! Checked scalar lowering from DFG into B3. Executable Script functions require the opt-in baseline-jit feature.
//!
//! Entry ABI: one Int32, Double or Boolean per formal parameter, excluding
//! `this`. Predictions are hints, never proof of an operand's type.
//! Every intermediate must have a known representation. In particular a
//! boolean is transported in an Int32 but is not a Number at an exit.
use crate::{
    b3::{self, Procedure, ValueId},
    baseline::{THIS_ARGUMENT_REGISTER, VirtualRegister as Vr},
    dfg::{CodeOrigin, DfgGraph, Node, NodeKind as K, ShiftOp},
    interpreter::RuntimeValue,
};
use std::collections::HashMap;
mod abi;
#[cfg(all(feature = "baseline-jit", feature = "dfg-tier"))]
mod dfg_adapter;
#[cfg(feature = "baseline-jit")]
pub mod inline;
#[cfg(feature = "baseline-jit")]
pub(crate) mod inline_cache;
#[cfg(all(
    feature = "baseline-jit",
    test,
    target_arch = "x86_64",
    target_os = "linux"
))]
mod inline_forced;
#[cfg(feature = "baseline-jit")]
pub(crate) mod native;
#[cfg(all(feature = "baseline-jit", feature = "dfg-tier"))]
pub use dfg_adapter::{
    CompiledNativeTransfer, FtlNativeTransferCompiler, NATIVE_PROGRAM_CACHE_CAPACITY,
    NATIVE_PROGRAM_DEOPT_LIMIT, NativeTransferStats, compile_checked_transfer,
};
#[cfg(feature = "baseline-jit")]
pub use native::{
    Completion, NativeError, NativeFunction, NativeRun, POLL_INTERVAL, compile_function,
};
mod cfg;
mod contract;
use contract::{ACTIVE, poll};
pub use contract::{Budget, Eligible, Safepoint};
use std::sync::atomic::AtomicBool;
mod eval;
mod lower;
mod recovery;
#[cfg(feature = "baseline-jit")]
mod region;
#[cfg(feature = "baseline-jit")]
mod select;
#[cfg(feature = "baseline-jit")]
mod tier;
use cfg::{Block, Flow, Incoming};
pub use cfg::{Upsilon, lower_block, prepare_block, prepare_typed_block};
pub use eval::{Fault, Frame, Outcome};
pub use recovery::{
    Arena, Execution, Input, Materialization, Plan, Recipe, Recovered, Recovery, RecoveryError,
    Snapshot,
};
#[cfg(feature = "baseline-jit")]
pub use tier::{FtlTier, Stats};

const MAX_NODES: usize = 4096;
const MAX_LOCALS: usize = 256;
const FIRST: u32 = THIS_ARGUMENT_REGISTER as u32 + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rep {
    Int32,
    Double,
    Boolean,
    Void,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scalar {
    Int32(i32),
    /// Raw IEEE-754 bits so equality distinguishes signed zeros.
    Double(u64),
    Boolean(bool),
}
impl Scalar {
    fn rep(self) -> Rep {
        match self {
            Self::Int32(_) => Rep::Int32,
            Self::Double(_) => Rep::Double,
            Self::Boolean(_) => Rep::Boolean,
        }
    }
    pub fn double(value: f64) -> Self {
        Self::Double(crate::values::purify_nan(value).to_bits())
    }
    fn bits(self) -> u64 {
        match self {
            Self::Int32(x) => x as u32 as u64,
            Self::Double(x) => x,
            Self::Boolean(x) => u64::from(x),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Overflow,
    NegativeZero,
    DivisionByZero,
    Inexact,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    pub node: usize,
    pub origin: CodeOrigin,
    pub value: ValueId,
    pub reason: Reason,
}
#[derive(Debug)]
pub enum Error {
    Cancelled,
    Limit,
    InvalidGraph,
    Signature,
    Cfg(crate::dfg::CfgError),
    Bytecode(usize, &'static str),
    InvalidNode(usize),
    Unsupported(usize, K),
    Representation(usize),
    Backend(b3::ValueError),
}
impl From<b3::ValueError> for Error {
    fn from(e: b3::ValueError) -> Self {
        Self::Backend(e)
    }
}

/// Immutable pairing. Arena indices, code origins and exit descriptions
/// are meaningful only within this procedure.
pub struct Lowered {
    source: Source,
    procedure: Procedure,
    results: Vec<ValueId>,
    owners: Vec<usize>,
    #[cfg(feature = "baseline-jit")]
    pub(crate) comparisons: HashMap<ValueId, (b3::Opcode, ValueId)>,
    sites: Vec<Site>,
    edges: HashMap<(b3::BlockId, b3::BlockId), Vec<Upsilon>>,
    maps: HashMap<usize, Vec<Option<ValueId>>>,
}
impl Lowered {
    pub fn frame_size(&self) -> (usize, usize) {
        (self.source.signature.len(), self.source.locals)
    }
    pub fn procedure(&self) -> &Procedure {
        &self.procedure
    }
    pub fn exits(&self) -> &[Site] {
        &self.sites
    }
    pub fn result(&self, node: usize) -> Option<(ValueId, Rep)> {
        Some((*self.results.get(node)?, self.source.reps[node]))
    }
    pub fn origin(&self, id: ValueId) -> Option<(usize, CodeOrigin)> {
        if !id.belongs_to(self.procedure.id()) {
            return None;
        }
        let node = *self.owners.get(id.index() as usize)?;
        Some((node, self.source.nodes[node].origin))
    }
    #[cfg(all(feature = "baseline-jit", feature = "dfg-tier"))]
    pub(super) fn site_local_map(&self, node: usize) -> Option<&[Option<ValueId>]> {
        self.maps.get(&node).map(Vec::as_slice)
    }
}
struct Source {
    blocks: Vec<Block>,
    incoming: Vec<Incoming>,
    phis: HashMap<usize, b3::Reg>,
    nodes: Vec<Node>,
    reps: Vec<Rep>,
    literals: Vec<Option<Scalar>>,
    signature: Vec<Rep>,
    locals: usize,
}
fn literal(value: &RuntimeValue) -> Option<Scalar> {
    let RuntimeValue::Scalar(word) = value else {
        return None;
    };
    word.as_i32()
        .map(Scalar::Int32)
        .or_else(|| word.as_double().map(Scalar::double))
        .or_else(|| word.as_bool().map(Scalar::Boolean))
}
fn operation(id: usize, kind: K, inputs: &[Rep]) -> Result<Rep, Error> {
    use Rep::{Boolean as B, Double as D, Int32 as I, Void};
    match (kind, inputs) {
        (K::GetLocal, [r]) if *r != Void => Ok(*r),
        (K::Return, [I | B | Rep::Double]) => Ok(Void),
        (K::LogicalNot, [I | B | Rep::Double]) => Ok(B),
        (K::ValueNegate, [D]) => Ok(D),
        (K::ValueBitNot, [D]) | (K::ValueBitwise(_) | K::ValueShift(_), [D, I | D] | [I, D]) => {
            Ok(I)
        }
        (
            K::ValueAdd | K::ValueSub | K::ValueMul | K::ValueDiv | K::ValueMod,
            [D, I | D] | [I, D],
        ) => Ok(D),
        (K::Relational(_) | K::StrictEq(_) | K::LooseEqual(_), [D, I | D] | [I, D]) => Ok(B),
        (K::ValueBitNot | K::ValueNegate | K::UInt32ToNumber, [I]) => Ok(I),
        (
            K::ValueAdd
            | K::ValueSub
            | K::ValueMul
            | K::ValueDiv
            | K::ValueMod
            | K::ValueBitwise(_)
            | K::ValueShift(_),
            [I, I],
        ) => Ok(I),
        (K::Relational(_), [I, I]) | (K::StrictEq(_) | K::LooseEqual(_), [I, I] | [B, B]) => Ok(B),
        (
            K::GetLocal
            | K::Return
            | K::LogicalNot
            | K::ValueBitNot
            | K::ValueNegate
            | K::ValueAdd
            | K::ValueSub
            | K::ValueMul
            | K::ValueDiv
            | K::ValueMod
            | K::ValueBitwise(_)
            | K::ValueShift(_)
            | K::UInt32ToNumber
            | K::Relational(_)
            | K::StrictEq(_)
            | K::LooseEqual(_),
            _,
        ) => Err(Error::Representation(id)),
        _ => Err(Error::Unsupported(id, kind)),
    }
}
/// Lower an existing straight-line DFG and its frozen constant pool.
/// Validate before allocating any B3 values. Replaced definitions cannot
/// be used as if they still held the current bytecode register.
pub fn lower(graph: &DfgGraph, pool: &[RuntimeValue]) -> Result<Lowered, Error> {
    prepare(graph, pool, &ACTIVE)?.emit(&ACTIVE)
}
/// Validate and freeze the numeric part of the graph before starting B3.
pub fn prepare(
    graph: &DfgGraph,
    pool: &[RuntimeValue],
    stop: &AtomicBool,
) -> Result<Eligible, Error> {
    poll(stop)?;
    let n = graph.nodes.len();
    if n > MAX_NODES
        || graph.num_locals > MAX_LOCALS
        || graph.num_parameters > b3::GPR_COUNT as usize
    {
        return Err(Error::Limit);
    }
    if n == 0 || graph.return_node != n - 1 || graph.definitions.len() > n {
        return Err(Error::InvalidGraph);
    }
    let mut defs = HashMap::new();
    let mut reps = Vec::with_capacity(n);
    let mut literals = vec![None; n];
    let mut offset = 0;
    for (i, node) in graph.nodes.iter().enumerate() {
        poll(stop)?;
        let bad = Error::InvalidNode(i);
        if node.origin.offset < offset
            || node.origin.offset > u32::MAX as usize
            || node.children.len() > 2
            || (node.kind == K::Return) != (i == n - 1)
        {
            return Err(bad);
        }
        offset = node.origin.offset;
        let mut inputs = Vec::new();
        for &child in &node.children {
            if child >= i || graph.nodes[child].def.and_then(|r| defs.get(&r)) != Some(&child) {
                return Err(bad);
            }
            inputs.push(reps[child]);
        }
        let rep = match (node.kind, node.def) {
            (K::Constant, Some(Vr::Constant(slot))) if inputs.is_empty() => {
                let value = pool
                    .get(slot as usize)
                    .and_then(literal)
                    .ok_or(Error::Representation(i))?;
                literals[i] = Some(value);
                value.rep()
            }
            (K::GetArgument, Some(Vr::Argument(slot)))
                if inputs.is_empty()
                    && (FIRST..FIRST + graph.num_parameters as u32).contains(&slot) =>
            {
                Rep::Int32
            }
            (K::Return, None) => operation(i, node.kind, &inputs)?,
            (_, Some(Vr::Local(slot))) if (slot as usize) < graph.num_locals => {
                operation(i, node.kind, &inputs)?
            }
            _ => return Err(bad),
        };
        if let Some(r) = node.def
            && defs.insert(r, i).is_some()
            && !r.is_local()
        {
            return Err(bad);
        }
        reps.push(rep);
    }
    for &(r, i) in &graph.definitions {
        if defs.remove(&r) != Some(i) {
            return Err(Error::InvalidGraph);
        }
    }
    if !defs.is_empty() {
        return Err(Error::InvalidGraph);
    }
    Ok(Eligible(Source {
        nodes: graph.nodes.clone(),
        blocks: vec![Block::single(n, graph.num_locals, graph.nodes[0].origin)],
        incoming: Vec::new(),
        phis: HashMap::new(),
        reps,
        literals,
        signature: vec![Rep::Int32; graph.num_parameters],
        locals: graph.num_locals,
    }))
}
