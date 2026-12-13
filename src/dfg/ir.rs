// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGNodeType.h,DFGNode.h,DFGNodeOrigin.h,
//     DFGUseKind.h,DFGBasicBlock.h,DFGGraph.h,DFGByteCodeParser.cpp,
//     DFGSSAConversionPhase.cpp}
//   Source/WTF/wtf/{Dominators.h,NaturalLoops.h,SSACalculator.h}
//   Source/JavaScriptCore/bytecode/{VirtualRegister.h,CodeOrigin.h}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Multi-block SSA DFG intermediate representation on stable typed IDs.
//!
//! Unlike the single-block straight-line builder in [`super::graph`], this
//! module builds a full control-flow graph of basic blocks with real branch
//! and loop bytecodes, SSA `Phi`/`Upsilon` joins at iterated dominance
//! frontiers, dominance and natural-loop metadata, origin tracking
//! ([`NodeOrigin`]), explicit effect flags, and explicit unsupported/skipped
//! site reporting.
//!
//! Every node lives in a stable arena indexed by [`NodeId`]; optimization
//! passes in [`super::plan`] mutate or deactivate nodes in place without
//! renumbering live IDs, preserving stable IDs, origins, and exit data across
//! pass boundaries. No machine code, Air, B3, or executable memory is touched.

use super::arith_mode::ArithMode;
use super::bitwise::BitOp;
use super::cfg::{Cfg, CfgError, build_dfg_cfg};
use super::dominators::{DominatorError, Dominators, NONE};
use super::frontiers::DominanceFrontiers;
use super::graph::{ConstantValue, ConvKind, IsPred, RelOp, TypeTestKind};
use super::heap::{ArrayMode, CalleeId, PropertyId, PropertyOffset, PrototypeChainId, StructureId};
use super::loops::{NO_LOOP, NaturalLoops};
use super::node_flags::NodeFlags;
use super::predict::ProfileSupport;
use super::shifts::ShiftOp;
use super::speculated_type::SpeculatedType;
use crate::baseline::{BinaryArithProfile, OperandTypes, ResultType, VirtualRegister};
use crate::bytecode::{Instruction, Value, Width, decode_at};
use crate::compiler::{BlockView, Script};
use crate::interpreter::{HOST_STRING_LIMIT, RuntimeValue};
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

/// Stable node identifier inside [`SsaGraph::nodes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

impl NodeId {
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Stable basic-block identifier inside [`SsaGraph::blocks`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u32);

impl BlockId {
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// Bytecode stream offset (including any width prefix).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ByteOffset(pub usize);

/// Virtual register alias for clarity at IR boundaries.
pub type VReg = VirtualRegister;

/// `NodeOrigin` (`DFGNodeOrigin.h`): semantic origin, OSR exit origin, and
/// exit legality flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeOrigin {
    /// Bytecode offset this node semantically represents.
    pub semantic: ByteOffset,
    /// Bytecode offset to resume at on OSR exit.
    pub for_exit: ByteOffset,
    /// Whether exiting before this node is valid (`exitOK`).
    pub exit_ok: bool,
    /// Whether this node was hoisted out of its original position.
    pub was_hoisted: bool,
}

impl NodeOrigin {
    /// Create an origin where semantic and exit offsets coincide and exiting is legal.
    #[must_use]
    pub const fn new(offset: usize) -> Self {
        let bo = ByteOffset(offset);
        Self {
            semantic: bo,
            for_exit: bo,
            exit_ok: true,
            was_hoisted: false,
        }
    }

    /// Return a copy with `exit_ok` updated.
    #[must_use]
    pub const fn with_exit_ok(self, exit_ok: bool) -> Self {
        Self { exit_ok, ..self }
    }
}

/// Edge speculation / representation use kind (`DFGUseKind.h` subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UseKind {
    #[default]
    Untyped,
    Int32,
    KnownInt32,
    Int52Rep,
    DoubleRep,
    Boolean,
    HeapBigInt,
    String,
    NotCellNorBigInt,
    /// Int32 conversion edge used by bitwise/shift/UInt32ToNumber fixup
    /// (`fixIntConvertingEdge`).
    Int32Truncate,
    /// Dense array index edge: exact `Int32` or canonical decimal Int32 string
    /// emitted by `op_to_property_key` for computed `a[i]`.
    ArrayIndex,
}

/// Directed operand edge from a node to a child [`NodeId`] with a [`UseKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Edge {
    pub node: NodeId,
    pub use_kind: UseKind,
}

impl Edge {
    #[must_use]
    pub const fn untyped(node: NodeId) -> Self {
        Self {
            node,
            use_kind: UseKind::Untyped,
        }
    }

    #[must_use]
    pub const fn new(node: NodeId, use_kind: UseKind) -> Self {
        Self { node, use_kind }
    }
}

/// Effect summary attached to an [`IrNode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NodeEffects {
    /// `NodeMustGenerate`: cannot be eliminated by DCE even if unused.
    pub must_generate: bool,
    /// Whether the node can invoke arbitrary user JS (`valueOf`/`toString`) or throw.
    pub clobbers_world: bool,
    /// Whether the node can trigger a speculative OSR exit.
    pub may_exit: bool,
}

/// DFG IR node operation (covers pre-fixup `Value*`, post-fixup `Arith*`,
/// SSA `Phi`/`Upsilon`, guards, and control-flow terminators).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrOp {
    /// Entry parameter read (`this` at offset 5, formal arg `i` at `6 + i`).
    GetArgument {
        vreg: VReg,
    },
    /// Frozen constant-pool value (`JSConstant`).
    JSConstant(ConstantValue),
    /// SSA join node at block head for a writable virtual register.
    Phi {
        vreg: VReg,
    },
    /// Predecessor-tail value assignment feeding a successor's `Phi`.
    Upsilon {
        value: Edge,
        phi: NodeId,
    },
    /// Value forwarding identity (created by algebraic simplification / folding).
    Identity(Edge),
    /// Pure speculation check retaining an edge's `UseKind` after elimination.
    Check(Edge),
    /// `op_loop_hint`: loop entry tier-up / safepoint marker.
    LoopHint,
    /// Arithmetic binary operations (pre-fixup `Value*` and post-fixup `Arith*`).
    ValueAdd(Edge, Edge),
    ArithAdd(Edge, Edge),
    ValueSub(Edge, Edge),
    ArithSub(Edge, Edge),
    ValueMul(Edge, Edge),
    ArithMul(Edge, Edge),
    ValueDiv(Edge, Edge),
    ArithDiv(Edge, Edge),
    ValueMod(Edge, Edge),
    ArithMod(Edge, Edge),
    ValuePow(Edge, Edge),
    ArithPow(Edge, Edge),
    /// Unary arithmetic operations.
    ValueNegate(Edge),
    ArithNegate(Edge),
    Inc(Edge),
    Dec(Edge),
    /// Bitwise & shift operations.
    ValueBitwise(BitOp, Edge, Edge),
    ArithBitwise(BitOp, Edge, Edge),
    ValueShift(ShiftOp, Edge, Edge),
    ArithShift(ShiftOp, Edge, Edge),
    ValueBitNot(Edge),
    ArithBitNot(Edge),
    /// `op_unsigned` (`UInt32ToNumber`).
    UInt32ToNumber(Edge),
    /// Logical and comparison operations.
    LogicalNot(Edge),
    CompareStrictEq(Edge, Edge),
    CompareEq(Edge, Edge),
    CompareEqNull(Edge),
    CompareRel(RelOp, Edge, Edge),
    CompareBelow(Edge, Edge),
    CompareBelowEq(Edge, Edge),
    /// Type-test and conversion operations.
    TypeTest(TypeTestKind, Edge),
    Pred(IsPred, Edge),
    ToNumber(Edge),
    ToNumeric(Edge),
    ToString(Edge),
    TypeOf(Edge),
    ToPrimitive(ConvKind, Edge),
    ToPropKeyOrNumber(Edge),
    /// Named property & indexed element access (pre-fixup generic / conservative).
    GetById {
        base: Edge,
        property: PropertyId,
    },
    PutById {
        base: Edge,
        property: PropertyId,
        value: Edge,
        strict: bool,
        direct: bool,
    },
    GetArrayLength {
        base: Edge,
        array_mode: ArrayMode,
    },
    GetByVal {
        base: Edge,
        index: Edge,
        array_mode: ArrayMode,
    },
    PutByVal {
        base: Edge,
        index: Edge,
        value: Edge,
        array_mode: ArrayMode,
        strict: bool,
        direct: bool,
    },
    /// Function call (`op_call` / `op_call_ignore_result`).
    Call {
        callee: Edge,
        receiver: Edge,
        args: Vec<Edge>,
        monomorphic_target: Option<CalleeId>,
    },
    /// Specialized structure / prototype / array / bounds / hole / callee guards.
    CheckStructure {
        base: Edge,
        expected: StructureId,
        prototype_chain: Option<PrototypeChainId>,
    },
    CheckArray {
        base: Edge,
        array_mode: ArrayMode,
    },
    CheckInBounds {
        index: Edge,
        length: Edge,
    },
    CheckNotHole(Edge),
    CheckFunction {
        callee: Edge,
        expected: CalleeId,
    },
    /// Structure-guarded fixed-offset property load/store (`GetByOffset` / `PutByOffset`).
    GetByOffset {
        base: Edge,
        property: PropertyId,
        offset: PropertyOffset,
        structure: StructureId,
        prototype_holder: Option<StructureId>,
    },
    PutByOffset {
        base: Edge,
        property: PropertyId,
        offset: PropertyOffset,
        value: Edge,
        structure: StructureId,
        transition_to: Option<StructureId>,
    },
    /// Control-flow terminators.
    Jump {
        target: BlockId,
    },
    Branch {
        condition: Edge,
        taken: BlockId,
        not_taken: BlockId,
    },
    Return(Edge),
    Throw(Edge),
    ThrowStaticError {
        message: Edge,
        error_type: u8,
    },
    Unreachable,
}

impl IrOp {
    /// Whether this operation is a basic-block terminator.
    #[must_use]
    pub const fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Jump { .. }
                | Self::Branch { .. }
                | Self::Return(_)
                | Self::Throw(_)
                | Self::ThrowStaticError { .. }
                | Self::Unreachable
        )
    }

    /// Visit every operand [`Edge`] read by this operation.
    pub fn for_each_edge(&self, mut f: impl FnMut(Edge)) {
        match self {
            Self::GetArgument { .. }
            | Self::JSConstant(_)
            | Self::Phi { .. }
            | Self::LoopHint
            | Self::Jump { .. }
            | Self::Unreachable => {}
            Self::Upsilon { value, .. }
            | Self::Identity(value)
            | Self::Check(value)
            | Self::ValueNegate(value)
            | Self::ArithNegate(value)
            | Self::Inc(value)
            | Self::Dec(value)
            | Self::ValueBitNot(value)
            | Self::ArithBitNot(value)
            | Self::UInt32ToNumber(value)
            | Self::LogicalNot(value)
            | Self::CompareEqNull(value)
            | Self::TypeTest(_, value)
            | Self::Pred(_, value)
            | Self::ToNumber(value)
            | Self::ToNumeric(value)
            | Self::ToString(value)
            | Self::TypeOf(value)
            | Self::ToPrimitive(_, value)
            | Self::ToPropKeyOrNumber(value)
            | Self::GetById { base: value, .. }
            | Self::GetArrayLength { base: value, .. }
            | Self::CheckStructure { base: value, .. }
            | Self::CheckArray { base: value, .. }
            | Self::CheckNotHole(value)
            | Self::CheckFunction { callee: value, .. }
            | Self::GetByOffset { base: value, .. }
            | Self::Branch {
                condition: value, ..
            }
            | Self::Return(value)
            | Self::Throw(value)
            | Self::ThrowStaticError { message: value, .. } => f(*value),
            Self::ValueAdd(a, b)
            | Self::ArithAdd(a, b)
            | Self::ValueSub(a, b)
            | Self::ArithSub(a, b)
            | Self::ValueMul(a, b)
            | Self::ArithMul(a, b)
            | Self::ValueDiv(a, b)
            | Self::ArithDiv(a, b)
            | Self::ValueMod(a, b)
            | Self::ArithMod(a, b)
            | Self::ValuePow(a, b)
            | Self::ArithPow(a, b)
            | Self::ValueBitwise(_, a, b)
            | Self::ArithBitwise(_, a, b)
            | Self::ValueShift(_, a, b)
            | Self::ArithShift(_, a, b)
            | Self::CompareStrictEq(a, b)
            | Self::CompareEq(a, b)
            | Self::CompareRel(_, a, b)
            | Self::CompareBelow(a, b)
            | Self::CompareBelowEq(a, b)
            | Self::PutById {
                base: a, value: b, ..
            }
            | Self::GetByVal {
                base: a, index: b, ..
            }
            | Self::CheckInBounds {
                index: a,
                length: b,
            }
            | Self::PutByOffset {
                base: a, value: b, ..
            } => {
                f(*a);
                f(*b);
            }
            Self::PutByVal {
                base, index, value, ..
            } => {
                f(*base);
                f(*index);
                f(*value);
            }
            Self::Call {
                callee,
                receiver,
                args,
                ..
            } => {
                f(*callee);
                f(*receiver);
                for &arg in args {
                    f(arg);
                }
            }
        }
    }

    /// Mutably visit every operand [`Edge`] read by this operation.
    pub fn for_each_edge_mut(&mut self, mut f: impl FnMut(&mut Edge)) {
        match self {
            Self::GetArgument { .. }
            | Self::JSConstant(_)
            | Self::Phi { .. }
            | Self::LoopHint
            | Self::Jump { .. }
            | Self::Unreachable => {}
            Self::Upsilon { value, .. }
            | Self::Identity(value)
            | Self::Check(value)
            | Self::ValueNegate(value)
            | Self::ArithNegate(value)
            | Self::Inc(value)
            | Self::Dec(value)
            | Self::ValueBitNot(value)
            | Self::ArithBitNot(value)
            | Self::UInt32ToNumber(value)
            | Self::LogicalNot(value)
            | Self::CompareEqNull(value)
            | Self::TypeTest(_, value)
            | Self::Pred(_, value)
            | Self::ToNumber(value)
            | Self::ToNumeric(value)
            | Self::ToString(value)
            | Self::TypeOf(value)
            | Self::ToPrimitive(_, value)
            | Self::ToPropKeyOrNumber(value)
            | Self::GetById { base: value, .. }
            | Self::GetArrayLength { base: value, .. }
            | Self::CheckStructure { base: value, .. }
            | Self::CheckArray { base: value, .. }
            | Self::CheckNotHole(value)
            | Self::CheckFunction { callee: value, .. }
            | Self::GetByOffset { base: value, .. }
            | Self::Branch {
                condition: value, ..
            }
            | Self::Return(value)
            | Self::Throw(value)
            | Self::ThrowStaticError { message: value, .. } => f(value),
            Self::ValueAdd(a, b)
            | Self::ArithAdd(a, b)
            | Self::ValueSub(a, b)
            | Self::ArithSub(a, b)
            | Self::ValueMul(a, b)
            | Self::ArithMul(a, b)
            | Self::ValueDiv(a, b)
            | Self::ArithDiv(a, b)
            | Self::ValueMod(a, b)
            | Self::ArithMod(a, b)
            | Self::ValuePow(a, b)
            | Self::ArithPow(a, b)
            | Self::ValueBitwise(_, a, b)
            | Self::ArithBitwise(_, a, b)
            | Self::ValueShift(_, a, b)
            | Self::ArithShift(_, a, b)
            | Self::CompareStrictEq(a, b)
            | Self::CompareEq(a, b)
            | Self::CompareRel(_, a, b)
            | Self::CompareBelow(a, b)
            | Self::CompareBelowEq(a, b)
            | Self::PutById {
                base: a, value: b, ..
            }
            | Self::GetByVal {
                base: a, index: b, ..
            }
            | Self::CheckInBounds {
                index: a,
                length: b,
            }
            | Self::PutByOffset {
                base: a, value: b, ..
            } => {
                f(a);
                f(b);
            }
            Self::PutByVal {
                base, index, value, ..
            } => {
                f(base);
                f(index);
                f(value);
            }
            Self::Call {
                callee,
                receiver,
                args,
                ..
            } => {
                f(callee);
                f(receiver);
                for arg in args {
                    f(arg);
                }
            }
        }
    }
}

/// One node in the stable [`SsaGraph`] arena.
#[derive(Debug, Clone)]
pub struct IrNode {
    /// Stable ID (`graph.nodes[id.index()].id == id`).
    pub id: NodeId,
    /// Owning basic block.
    pub block: BlockId,
    /// Operation and operand edges.
    pub op: IrOp,
    /// Semantic & OSR exit origin metadata.
    pub origin: NodeOrigin,
    /// Virtual register defined by this node (for OSR recovery & provenance).
    pub def_vreg: Option<VReg>,
    /// Speculated result type (refined by `PredictionPropagationPhase`).
    pub prediction: SpeculatedType,
    /// Arithmetic overflow / negative-zero mode (refined by `FixupPhase`).
    pub arith_mode: ArithMode,
    /// `NodeFlags` (merged by `makeSafe` and refined by `BackwardsPropagation`).
    pub flags: NodeFlags,
    /// Effect summary (refined by `FixupPhase` and honored by `DCE`).
    pub effects: NodeEffects,
    /// Profile feedback availability at this bytecode site.
    pub profile_support: ProfileSupport,
    /// Real binary profile snapshot when `profile_support` is `BinaryProfile`.
    pub binary_profile: Option<BinaryArithProfile>,
    /// Static operand types when carried by the bytecode (`op_add`/`sub`/`mul`/
    /// `div`/`bitand`/`bitor`/`bitxor`, or `op_negate`'s `resultType` in `first`).
    pub operand_types: Option<OperandTypes>,
    /// Whether this node is still live in `block.nodes` (false after DCE).
    pub alive: bool,
}

/// One basic block in [`SsaGraph`] with dominance and natural-loop metadata.
#[derive(Debug, Clone)]
pub struct IrBlock {
    pub id: BlockId,
    pub bytecode_range: Range<usize>,
    /// Ascending bytecode offsets of non-`op_loop_hint` instructions decoded in
    /// this block, used to charge exact interpreter-equivalent VM fuel across
    /// IR optimizations and OSR exits.
    pub bytecode_offsets: Vec<usize>,
    pub predecessors: Vec<BlockId>,
    pub successors: Vec<BlockId>,
    pub nodes: Vec<NodeId>,
    pub reachable: bool,
    /// Immediate dominator (`None` for entry or unreachable blocks).
    pub idom: Option<BlockId>,
    /// Enclosing natural loop header (`None` if outside loops).
    pub loop_header: Option<BlockId>,
    /// Loop nesting depth (`0` outside loops, `1` outermost loop, etc.).
    pub loop_depth: u32,
    /// Whether this block is the header of a natural loop.
    pub is_loop_header: bool,
}

/// Explicit reason why a bytecode site or block was skipped or declined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// Opcode is outside the supported Stage 8 DFG subset.
    UnsupportedOpcode,
    /// Bytecode carries a unary `profileIndex`, but `BlockView` has no
    /// `UnaryArithProfile` table (node is lowered conservatively without
    /// aliasing binary slot `0`).
    UnsupportedUnaryProfile { profile_index: u32 },
    /// Graph or pass budget was reached.
    BudgetExceeded { limit: usize },
    /// Compiled plan was invalidated (e.g. exit feedback / profile drift).
    Invalidated { detail: String },
}

/// Explicit record of a skipped or conservatively downgraded site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedSite {
    pub offset: ByteOffset,
    pub opcode: &'static str,
    pub block: Option<BlockId>,
    pub reason: SkipReason,
}

/// Resource budgets enforced during graph construction and optimization passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphBudget {
    pub max_blocks: usize,
    pub max_nodes: usize,
    pub max_phase_iterations: usize,
}

impl Default for GraphBudget {
    fn default() -> Self {
        Self {
            max_blocks: 4_096,
            max_nodes: 65_536,
            max_phase_iterations: 64,
        }
    }
}

/// A bytecode copy whose destination is not a separate SSA value.
///
/// `DFGByteCodeParser` resolves reads through the copy, so the destination may
/// have no node or definition. OSR recovery still has to reconstruct it when an
/// exit resumes after the copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovAlias {
    pub block: BlockId,
    pub offset: ByteOffset,
    pub dst: VReg,
    pub src: VReg,
}

/// A bytecode virtual-register definition whose producing SSA node was hoisted
/// out of `block` (e.g. by LICM into a loop preheader).
///
/// Clearing `def_vreg` on the hoisted node prevents OSR exits in the preheader
/// from prematurely clobbering `vreg`, while replaying this record at `offset`
/// inside `block` preserves exact OSR recovery after the original bytecode site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HoistedVRegDef {
    pub block: BlockId,
    pub offset: ByteOffset,
    pub vreg: VReg,
    pub node: NodeId,
}

/// Multi-block SSA DFG graph with CFG, dominators, natural loops, and explicit
/// skipped-site reporting.
#[derive(Debug, Clone)]
pub struct SsaGraph {
    pub blocks: Vec<IrBlock>,
    pub nodes: Vec<IrNode>,
    pub num_locals: usize,
    pub num_parameters: usize,
    pub cfg: Cfg,
    pub dominators: Dominators,
    pub loops: NaturalLoops,
    /// Explicit record of unsupported unary profiles or skipped sites.
    pub skipped_sites: Vec<SkippedSite>,
    /// Interned property names indexed by [`PropertyId`].
    pub property_names: Vec<String>,
    /// `op_mov` aliases needed to reconstruct optimized-away copy registers.
    pub mov_aliases: Vec<MovAlias>,
    /// Virtual-register definitions whose producing SSA node was hoisted out of
    /// its original block by LICM.
    pub hoisted_vreg_defs: Vec<HoistedVRegDef>,
    /// Active budgets for construction and passes.
    pub budget: GraphBudget,
    /// Number of pass/rewrite generations applied to this graph.
    pub phase_generation: u32,
}

impl SsaGraph {
    /// Borrow a node by stable [`NodeId`].
    #[must_use]
    pub fn node(&self, id: NodeId) -> &IrNode {
        &self.nodes[id.index()]
    }

    /// Mutably borrow a node by stable [`NodeId`].
    #[must_use]
    pub fn node_mut(&mut self, id: NodeId) -> &mut IrNode {
        &mut self.nodes[id.index()]
    }

    /// Borrow a block by stable [`BlockId`].
    #[must_use]
    pub fn block(&self, id: BlockId) -> &IrBlock {
        &self.blocks[id.index()]
    }

    /// Entry block ID (always `BlockId(0)`).
    #[must_use]
    pub const fn entry(&self) -> BlockId {
        BlockId(0)
    }

    /// Intern `name` into `self.property_names` and return its stable [`PropertyId`].
    pub fn intern_property(&mut self, name: &str) -> PropertyId {
        if let Some(pos) = self.property_names.iter().position(|s| s == name) {
            return PropertyId(pos as u32);
        }
        let id = PropertyId(self.property_names.len() as u32);
        self.property_names.push(name.to_owned());
        id
    }

    /// Resolve an interned [`PropertyId`] back to its property name string.
    #[must_use]
    pub fn property_name(&self, id: PropertyId) -> Option<&str> {
        self.property_names.get(id.0 as usize).map(String::as_str)
    }

    /// Count of currently alive nodes across all blocks.
    #[must_use]
    pub fn live_node_count(&self) -> usize {
        self.nodes.iter().filter(|n| n.alive).count()
    }

    /// Collect all alive [`NodeId`]s that directly use `target` as an edge.
    #[must_use]
    pub fn uses_of(&self, target: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        for node in &self.nodes {
            if !node.alive {
                continue;
            }
            let mut found = false;
            node.op.for_each_edge(|e| {
                if e.node == target {
                    found = true;
                }
            });
            if found {
                out.push(node.id);
            }
        }
        out
    }

    /// Collect all alive `Upsilon` nodes targeting `phi`.
    #[must_use]
    pub fn upsilons_for(&self, phi: NodeId) -> Vec<(BlockId, NodeId, Edge)> {
        let mut out = Vec::new();
        for node in &self.nodes {
            if !node.alive {
                continue;
            }
            if let IrOp::Upsilon { value, phi: target } = node.op
                && target == phi
            {
                out.push((node.block, node.id, value));
            }
        }
        out
    }

    /// Recompute `Dominators` and `NaturalLoops` and refresh block metadata
    /// after any CFG rewrite (e.g., constant branch folding).
    pub fn recompute_cfg_metadata(&mut self) -> Result<(), DominatorError> {
        // Mirror current block successors/predecessors into a fresh Cfg view.
        for (i, blk) in self.blocks.iter().enumerate() {
            self.cfg.blocks[i].successors = blk.successors.iter().map(|b| b.index()).collect();
            self.cfg.blocks[i].predecessors = blk.predecessors.iter().map(|b| b.index()).collect();
        }
        // Recompute reachability from entry BlockId(0).
        let n = self.blocks.len();
        let mut reachable = vec![false; n];
        if n > 0 {
            let mut stack = vec![0usize];
            reachable[0] = true;
            while let Some(b) = stack.pop() {
                for &s in &self.blocks[b].successors {
                    let si = s.index();
                    if si < n && !reachable[si] {
                        reachable[si] = true;
                        stack.push(si);
                    }
                }
            }
        }
        for (i, r) in reachable.iter().copied().enumerate() {
            self.blocks[i].reachable = r;
            self.cfg.blocks[i].reachable = r;
        }
        let dom = Dominators::new(&self.cfg)?;
        let loops = NaturalLoops::new(&self.cfg, &dom);
        apply_dom_and_loop_metadata(&mut self.blocks, &dom, &loops);
        self.dominators = dom;
        self.loops = loops;
        Ok(())
    }

    /// Allocate a new node in `block` (enforcing `budget.max_nodes`), without
    /// appending it to `block.nodes` yet so callers can place it precisely.
    pub fn alloc_node(
        &mut self,
        block: BlockId,
        op: IrOp,
        origin: NodeOrigin,
        def_vreg: Option<VReg>,
    ) -> Result<NodeId, IrBuildError> {
        if self.nodes.len() >= self.budget.max_nodes {
            return Err(IrBuildError::BudgetExceeded {
                limit: self.budget.max_nodes,
            });
        }
        let id = NodeId(self.nodes.len() as u32);
        let effects = default_effects(&op);
        let prediction = initial_prediction(&op);
        self.nodes.push(IrNode {
            id,
            block,
            op,
            origin,
            def_vreg,
            prediction,
            arith_mode: ArithMode::NotSet,
            flags: NodeFlags::empty(),
            effects,
            profile_support: ProfileSupport::Unprofiled,
            binary_profile: None,
            operand_types: None,
            alive: true,
        });
        Ok(id)
    }
}

/// Errors returned while constructing an [`SsaGraph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrBuildError {
    Cfg(CfgError),
    Dominators(DominatorError),
    Decode {
        offset: usize,
        error: crate::bytecode::DecodeError,
    },
    UnsupportedOpcode {
        offset: usize,
        opcode: &'static crate::bytecode::Opcode,
        block: BlockId,
    },
    SchemaMismatch {
        offset: usize,
        opcode: &'static crate::bytecode::Opcode,
    },
    ProfileOutOfRange {
        offset: usize,
        profile_index: u32,
        len: usize,
    },
    BadBranchTarget {
        offset: usize,
        target: usize,
    },
    BudgetExceeded {
        limit: usize,
    },
    Validation(super::validate::ValidationError),
}

impl fmt::Display for IrBuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cfg(e) => write!(f, "cfg: {e}"),
            Self::Dominators(e) => write!(f, "dominators: {e}"),
            Self::Decode { offset, error } => write!(f, "decode error at {offset}: {error:?}"),
            Self::UnsupportedOpcode {
                offset,
                opcode,
                block,
            } => write!(
                f,
                "unsupported opcode {} at {offset} in block {}",
                opcode.name, block.0
            ),
            Self::SchemaMismatch { offset, opcode } => {
                write!(f, "schema mismatch for {} at {offset}", opcode.name)
            }
            Self::ProfileOutOfRange {
                offset,
                profile_index,
                len,
            } => write!(
                f,
                "profileIndex {profile_index} out of range ({len} slots) at {offset}"
            ),
            Self::BadBranchTarget { offset, target } => {
                write!(f, "branch at {offset} targets non-block offset {target}")
            }
            Self::BudgetExceeded { limit } => {
                write!(f, "dfg graph budget exceeded (limit {limit})")
            }
            Self::Validation(e) => write!(f, "validation failed: {e}"),
        }
    }
}

impl std::error::Error for IrBuildError {}

/// Outcome of non-failing graph construction that records skipped unsupported
/// functions explicitly instead of panicking or silently dropping opcodes.
#[derive(Debug, Clone)]
pub enum SsaBuildOutcome {
    Built(Box<SsaGraph>),
    Skipped {
        skipped_site: SkippedSite,
        error: IrBuildError,
    },
}

/// Default effect summary for a freshly parsed IR node (`DFGNodeType.h`).
#[must_use]
pub fn default_effects(op: &IrOp) -> NodeEffects {
    match op {
        IrOp::GetArgument { .. }
        | IrOp::JSConstant(_)
        | IrOp::Phi { .. }
        | IrOp::Identity(_)
        | IrOp::LogicalNot(_)
        | IrOp::CompareStrictEq(_, _)
        | IrOp::CompareEqNull(_)
        | IrOp::TypeTest(_, _)
        | IrOp::Pred(_, _)
        | IrOp::TypeOf(_) => NodeEffects {
            must_generate: false,
            clobbers_world: false,
            may_exit: false,
        },
        IrOp::Check(_)
        | IrOp::CheckStructure { .. }
        | IrOp::CheckArray { .. }
        | IrOp::CheckInBounds { .. }
        | IrOp::CheckNotHole(_)
        | IrOp::CheckFunction { .. } => NodeEffects {
            must_generate: true,
            clobbers_world: false,
            may_exit: true,
        },
        IrOp::GetByOffset { .. } => NodeEffects {
            must_generate: false,
            clobbers_world: false,
            may_exit: false,
        },
        IrOp::PutByOffset { .. } => NodeEffects {
            must_generate: true,
            clobbers_world: false,
            may_exit: false,
        },
        IrOp::GetArrayLength { array_mode, .. } => {
            if array_mode.is_dense() {
                NodeEffects {
                    must_generate: false,
                    clobbers_world: false,
                    may_exit: false,
                }
            } else {
                NodeEffects {
                    must_generate: true,
                    clobbers_world: true,
                    may_exit: true,
                }
            }
        }
        IrOp::GetByVal { array_mode, .. } => {
            if array_mode.is_dense() && array_mode.is_in_bounds() {
                NodeEffects {
                    must_generate: array_mode.hole_check_required,
                    clobbers_world: false,
                    may_exit: array_mode.hole_check_required,
                }
            } else {
                NodeEffects {
                    must_generate: true,
                    clobbers_world: true,
                    may_exit: true,
                }
            }
        }
        IrOp::PutByVal { array_mode, .. } => {
            if array_mode.is_dense() && array_mode.is_in_bounds() {
                NodeEffects {
                    must_generate: true,
                    clobbers_world: false,
                    may_exit: true,
                }
            } else {
                NodeEffects {
                    must_generate: true,
                    clobbers_world: true,
                    may_exit: true,
                }
            }
        }
        IrOp::GetById { .. }
        | IrOp::PutById { .. }
        | IrOp::Call { .. }
        | IrOp::Throw(_)
        | IrOp::ThrowStaticError { .. } => NodeEffects {
            must_generate: true,
            clobbers_world: true,
            may_exit: true,
        },
        IrOp::Upsilon { .. }
        | IrOp::LoopHint
        | IrOp::Jump { .. }
        | IrOp::Branch { .. }
        | IrOp::Return(_)
        | IrOp::Unreachable => NodeEffects {
            must_generate: true,
            clobbers_world: false,
            may_exit: false,
        },
        IrOp::ArithAdd(_, _)
        | IrOp::ArithSub(_, _)
        | IrOp::ArithMul(_, _)
        | IrOp::ArithDiv(_, _)
        | IrOp::ArithMod(_, _)
        | IrOp::ArithPow(_, _)
        | IrOp::ArithNegate(_)
        | IrOp::ArithBitwise(_, _, _)
        | IrOp::ArithShift(_, _, _)
        | IrOp::ArithBitNot(_)
        | IrOp::UInt32ToNumber(_) => NodeEffects {
            must_generate: false,
            clobbers_world: false,
            may_exit: true,
        },
        // Pre-fixup Value*, Inc/Dec, CompareEq, CompareRel, ToNumber, ToNumeric,
        // ToString, ToPrimitive, ToPropKeyOrNumber can invoke user hooks or throw.
        IrOp::ValueAdd(_, _)
        | IrOp::ValueSub(_, _)
        | IrOp::ValueMul(_, _)
        | IrOp::ValueDiv(_, _)
        | IrOp::ValueMod(_, _)
        | IrOp::ValuePow(_, _)
        | IrOp::ValueNegate(_)
        | IrOp::Inc(_)
        | IrOp::Dec(_)
        | IrOp::ValueBitwise(_, _, _)
        | IrOp::ValueShift(_, _, _)
        | IrOp::ValueBitNot(_)
        | IrOp::CompareEq(_, _)
        | IrOp::CompareRel(_, _, _)
        | IrOp::CompareBelow(_, _)
        | IrOp::CompareBelowEq(_, _)
        | IrOp::ToNumber(_)
        | IrOp::ToNumeric(_)
        | IrOp::ToString(_)
        | IrOp::ToPrimitive(_, _)
        | IrOp::ToPropKeyOrNumber(_) => NodeEffects {
            must_generate: true,
            clobbers_world: true,
            may_exit: true,
        },
    }
}

/// Initial static prediction before `PredictionPropagationPhase`.
#[must_use]
pub fn initial_prediction(op: &IrOp) -> SpeculatedType {
    match op {
        IrOp::JSConstant(cv) => cv.speculated_type(),
        IrOp::LogicalNot(_)
        | IrOp::CompareStrictEq(_, _)
        | IrOp::CompareEq(_, _)
        | IrOp::CompareEqNull(_)
        | IrOp::CompareRel(_, _, _)
        | IrOp::CompareBelow(_, _)
        | IrOp::CompareBelowEq(_, _)
        | IrOp::TypeTest(_, _)
        | IrOp::Pred(_, _) => SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
        IrOp::ToString(_) | IrOp::TypeOf(_) => SpeculatedType::from_bits(SpeculatedType::STRING),
        IrOp::ArithBitwise(_, _, _)
        | IrOp::ArithShift(_, _, _)
        | IrOp::ArithBitNot(_)
        | IrOp::ValueShift(ShiftOp::URShift, _, _) => {
            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
        }
        IrOp::GetArrayLength { array_mode, .. } if array_mode.is_dense() => {
            SpeculatedType::from_bits(SpeculatedType::INT32_ONLY)
        }
        IrOp::GetByVal { array_mode, .. } if array_mode.is_dense() => array_mode.load_prediction(),
        _ => SpeculatedType::none(),
    }
}

/// Populate `idom`, `loop_header`, `loop_depth`, and `is_loop_header` on every block.
fn apply_dom_and_loop_metadata(blocks: &mut [IrBlock], dom: &Dominators, loops: &NaturalLoops) {
    for (i, blk) in blocks.iter_mut().enumerate() {
        let idom = dom.idom(i);
        blk.idom = if idom == NONE {
            None
        } else {
            Some(BlockId(idom as u32))
        };
        let mut depth = 0u32;
        let mut cur = loops.innermost_loop_of(i).map(|l| l.index);
        blk.loop_header = cur.map(|idx| BlockId(loops.loop_at(idx).header as u32));
        blk.is_loop_header = loops.header_of(i).is_some();
        while let Some(idx) = cur {
            depth += 1;
            let outer = loops.loop_at(idx).outer;
            cur = if outer == NO_LOOP { None } else { Some(outer) };
        }
        blk.loop_depth = depth;
    }
}

/// Collect all writable virtual registers (`Local` and `Argument`) defined in each block
/// so SSA phi placement covers both locals and mutated formal arguments.
fn collect_def_blocks(
    cfg: &Cfg,
    stream: &[u8],
    num_locals: usize,
    num_parameters: usize,
) -> Result<(Vec<VReg>, Vec<Vec<usize>>), IrBuildError> {
    let mut vregs: Vec<VReg> = Vec::with_capacity(num_locals + num_parameters + 1);
    for l in 0..num_locals {
        vregs.push(VirtualRegister::Local(l as u32));
    }
    // Include `this` (offset 5) and formal arguments (`6..6 + num_parameters`).
    vregs.push(VirtualRegister::Argument(5));
    for p in 0..num_parameters {
        vregs.push(VirtualRegister::Argument(6 + p as u32));
    }
    let mut slot_of: BTreeMap<i32, usize> = BTreeMap::new();
    for (idx, &vr) in vregs.iter().enumerate() {
        slot_of.insert(vr.offset(), idx);
    }

    let mut defs: Vec<Vec<usize>> = vec![Vec::new(); vregs.len()];
    for (b_idx, blk) in cfg.blocks.iter().enumerate() {
        if !blk.reachable {
            continue;
        }
        for &offset in &blk.instruction_offsets {
            let inst = decode_at(stream, offset)
                .map_err(|error| IrBuildError::Decode { offset, error })?;
            let id = inst.opcode().id;
            if id == super::graph::OP_ENTER {
                // op_enter initializes all locals to undefined in block b_idx.
                for slot in defs.iter_mut().take(num_locals) {
                    if !slot.contains(&b_idx) {
                        slot.push(b_idx);
                    }
                }
                continue;
            }
            if let Some(dst_vreg) = written_register_of(inst)? {
                let slot = match slot_of.get(&dst_vreg.offset()).copied() {
                    Some(s) => s,
                    None => {
                        let s = vregs.len();
                        vregs.push(dst_vreg);
                        defs.push(Vec::new());
                        slot_of.insert(dst_vreg.offset(), s);
                        s
                    }
                };
                if !defs[slot].contains(&b_idx) {
                    defs[slot].push(b_idx);
                }
            }
        }
    }
    Ok((vregs, defs))
}

/// Return the destination register written by `inst`, if any.
fn written_register_of(inst: Instruction<'_>) -> Result<Option<VReg>, IrBuildError> {
    use super::graph::*;
    let id = inst.opcode().id;
    let writes_first_operand = matches!(
        id,
        OP_MOV
            | OP_ADD
            | OP_SUB
            | OP_MUL
            | OP_DIV
            | OP_MOD
            | OP_POW
            | OP_NEGATE
            | OP_INC
            | OP_DEC
            | OP_BITAND
            | OP_BITOR
            | OP_BITXOR
            | OP_LSHIFT
            | OP_RSHIFT
            | OP_URSHIFT
            | OP_UNSIGNED
            | OP_BITNOT
            | OP_NOT
            | OP_STRICTEQ
            | OP_NSTRICTEQ
            | OP_EQ
            | OP_NEQ
            | OP_LESS
            | OP_LESSEQ
            | OP_GREATER
            | OP_GREATEREQ
            | OP_BELOW
            | OP_BELOWEQ
            | OP_EQ_NULL
            | OP_NEQ_NULL
            | OP_IS_UNDEFINED_OR_NULL
            | OP_IS_BOOLEAN
            | OP_IS_NUMBER
            | OP_IS_OBJECT
            | OP_IS_EMPTY
            | OP_IS_CALLABLE
            | OP_TO_NUMBER
            | OP_TO_NUMERIC
            | OP_TO_STRING
            | OP_TYPEOF
            | OP_TO_PRIMITIVE
            | OP_TO_PROPERTY_KEY
            | OP_TO_PROPERTY_KEY_OR_NUMBER
            | OP_GET_BY_ID
            | OP_GET_BY_ID_DIRECT
            | OP_GET_LENGTH
            | OP_GET_BY_VAL
            | OP_CALL
    );
    if !writes_first_operand {
        return Ok(None);
    }
    let offset = inst.offset();
    let mismatch = || IrBuildError::SchemaMismatch {
        offset,
        opcode: inst.opcode(),
    };
    let Value::Register(raw) = inst.operands().next().ok_or_else(mismatch)?.value else {
        return Err(mismatch());
    };
    match VirtualRegister::from_offset(raw) {
        Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => Ok(Some(reg)),
        Some(VirtualRegister::Constant(_)) | None => Err(mismatch()),
    }
}

const OP_PUT_BY_ID: u8 = 11;
const OP_GET_BY_ID: u8 = 22;
const OP_GET_LENGTH: u8 = 23;
const OP_CALL: u8 = 27;
const OP_CALL_IGNORE_RESULT: u8 = 28;
const OP_GET_BY_VAL: u8 = 39;
const OP_PUT_BY_VAL: u8 = 40;
const OP_PUT_BY_VAL_DIRECT: u8 = 41;
const OP_GET_BY_ID_DIRECT: u8 = 49;
const OP_THROW: u8 = 116;
const OP_THROW_STATIC_ERROR: u8 = 117;

// Branch / comparison opcode constants from src/bytecode/schema.rs.
const OP_JMP: u8 = 72;
const OP_JTRUE: u8 = 73;
const OP_JFALSE: u8 = 74;
const OP_JNUNDEFINED_OR_NULL: u8 = 78;
const OP_JEQ: u8 = 80;
const OP_JSTRICTEQ: u8 = 81;
const OP_JNEQ: u8 = 82;
const OP_JNSTRICTEQ: u8 = 83;
const OP_JLESS: u8 = 84;
const OP_JLESSEQ: u8 = 85;
const OP_JGREATER: u8 = 86;
const OP_JGREATEREQ: u8 = 87;
const OP_JNLESS: u8 = 88;
const OP_JNLESSEQ: u8 = 89;
const OP_JNGREATER: u8 = 90;
const OP_JNGREATEREQ: u8 = 91;
const OP_JBELOW: u8 = 92;
const OP_JBELOWEQ: u8 = 93;
const OP_LOOP_HINT: u8 = 94;
const OP_NOP: u8 = 130;
const OP_BELOW: u8 = 156;
const OP_BELOWEQ: u8 = 157;
const OP_EQ_NULL: u8 = 170;
const OP_NEQ_NULL: u8 = 171;

/// Compute dominator-tree preorder over reachable blocks starting from entry `0`.
fn dom_preorder(dom: &Dominators, n: usize) -> Vec<usize> {
    let mut order = Vec::with_capacity(n);
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        order.push(b);
        let kids = dom.idom_children(b);
        for &kid in kids.iter().rev() {
            stack.push(kid);
        }
    }
    order
}

/// Build a validated multi-block [`SsaGraph`] for a compiled [`BlockView`]
/// using default [`GraphBudget`].
pub fn build_ssa_graph(block: &BlockView<'_>) -> Result<SsaGraph, IrBuildError> {
    build_ssa_graph_with_budget(block, GraphBudget::default())
}

/// Build a validated multi-block [`SsaGraph`] for a compiled [`Script`]'s entry block.
pub fn build_script_ssa_graph(script: &Script) -> Result<SsaGraph, IrBuildError> {
    build_ssa_graph(&script.entry_block())
}

/// Build a validated multi-block [`SsaGraph`] for a compiled function at `index`.
pub fn build_function_ssa_graph(script: &Script, index: usize) -> Result<SsaGraph, IrBuildError> {
    let block = script
        .function_block(index)
        .ok_or(IrBuildError::Cfg(CfgError::UnreachableEntry))?;
    build_ssa_graph(&block)
}

/// Build a validated multi-block [`SsaGraph`] or return an explicit
/// [`SsaBuildOutcome::Skipped`] record when an unsupported opcode or budget
/// limit is encountered.
#[must_use]
pub fn build_ssa_graph_or_skip(block: &BlockView<'_>, budget: GraphBudget) -> SsaBuildOutcome {
    match build_ssa_graph_with_budget(block, budget) {
        Ok(graph) => SsaBuildOutcome::Built(Box::new(graph)),
        Err(err) => {
            let skipped_site = match &err {
                IrBuildError::UnsupportedOpcode {
                    offset,
                    opcode,
                    block,
                } => SkippedSite {
                    offset: ByteOffset(*offset),
                    opcode: opcode.name,
                    block: Some(*block),
                    reason: SkipReason::UnsupportedOpcode,
                },
                IrBuildError::Cfg(CfgError::Analysis(crate::liveness::Error::Unsupported {
                    offset,
                    opcode,
                })) => SkippedSite {
                    offset: ByteOffset(*offset),
                    opcode: opcode.name,
                    block: None,
                    reason: SkipReason::UnsupportedOpcode,
                },
                IrBuildError::BudgetExceeded { limit } => SkippedSite {
                    offset: ByteOffset(0),
                    opcode: "<budget>",
                    block: None,
                    reason: SkipReason::BudgetExceeded { limit: *limit },
                },
                _ => SkippedSite {
                    offset: ByteOffset(0),
                    opcode: "<error>",
                    block: None,
                    reason: SkipReason::Invalidated {
                        detail: err.to_string(),
                    },
                },
            };
            SsaBuildOutcome::Skipped {
                skipped_site,
                error: err,
            }
        }
    }
}

/// Build a validated multi-block [`SsaGraph`] under explicit [`GraphBudget`].
pub fn build_ssa_graph_with_budget(
    block: &BlockView<'_>,
    budget: GraphBudget,
) -> Result<SsaGraph, IrBuildError> {
    let cfg = build_dfg_cfg(block).map_err(IrBuildError::Cfg)?;
    if cfg.len() > budget.max_blocks {
        return Err(IrBuildError::BudgetExceeded {
            limit: budget.max_blocks,
        });
    }
    let dominators = Dominators::new(&cfg).map_err(IrBuildError::Dominators)?;
    let loops = NaturalLoops::new(&cfg, &dominators);
    let stream = &block.bytecode().bytes;
    let constants = block.constants();
    let profiles: Vec<BinaryArithProfile> = block
        .arithmetic_profiles()
        .iter()
        .map(|site| {
            BinaryArithProfile::from_bits(site.bits())
                .expect("interpreter uses the pinned BinaryArithProfile layout")
        })
        .collect();

    // 1. Collect all writable VReg def blocks and compute iterated dominance
    //    frontier Phis (pruned by live_in for locals, and always kept for
    //    mutated arguments since liveness only tracks locals).
    let (vregs, def_blocks) = collect_def_blocks(&cfg, stream, block.locals(), block.parameters())?;
    let df = DominanceFrontiers::new(&cfg, &dominators);
    let n_blocks = cfg.len();
    let mut phi_vregs_at: Vec<Vec<VReg>> = vec![Vec::new(); n_blocks];
    for (slot_idx, defs) in def_blocks.iter().enumerate() {
        let vreg = vregs[slot_idx];
        let mut visited = vec![false; n_blocks];
        let mut worklist: Vec<usize> = defs
            .iter()
            .copied()
            .filter(|&b| b < n_blocks && dominators.is_reachable(b))
            .collect();
        while let Some(b) = worklist.pop() {
            for &to in df.frontier_of(b) {
                if visited[to] {
                    continue;
                }
                visited[to] = true;
                // Prune dead locals using CFG live_in; keep mutated arguments
                // (arguments are always live across joins until proven unused).
                let is_live = match vreg {
                    VirtualRegister::Local(l) => cfg.blocks[to].live_in.contains(&l),
                    VirtualRegister::Argument(_) => true,
                    VirtualRegister::Constant(_) => false,
                };
                if !is_live {
                    continue;
                }
                phi_vregs_at[to].push(vreg);
                worklist.push(to);
            }
        }
    }

    // 2. Initialize IrBlocks with CFG edges, dominator, and loop metadata.
    let mut blocks: Vec<IrBlock> = cfg
        .blocks
        .iter()
        .map(|cb| IrBlock {
            id: BlockId(cb.index as u32),
            bytecode_range: cb.bytes.clone(),
            bytecode_offsets: Vec::new(),
            predecessors: cb.predecessors.iter().map(|&p| BlockId(p as u32)).collect(),
            successors: cb.successors.iter().map(|&s| BlockId(s as u32)).collect(),
            nodes: Vec::new(),
            reachable: cb.reachable,
            idom: None,
            loop_header: None,
            loop_depth: 0,
            is_loop_header: false,
        })
        .collect();
    apply_dom_and_loop_metadata(&mut blocks, &dominators, &loops);

    let mut graph = SsaGraph {
        blocks,
        nodes: Vec::new(),
        num_locals: block.locals(),
        num_parameters: block.parameters(),
        cfg: cfg.clone(),
        dominators: dominators.clone(),
        loops,
        skipped_sites: Vec::new(),
        property_names: Vec::new(),
        mov_aliases: Vec::new(),
        hoisted_vreg_defs: Vec::new(),
        budget,
        phase_generation: 0,
    };

    // Map bytecode block-start offset -> BlockId for branch target resolution.
    let mut block_by_start: BTreeMap<usize, BlockId> = BTreeMap::new();
    for cb in &cfg.blocks {
        block_by_start.insert(cb.bytes.start, BlockId(cb.index as u32));
    }

    // 3. Place Phi nodes at the head of every reachable block that needs them.
    let mut phi_node_map: Vec<BTreeMap<i32, NodeId>> = vec![BTreeMap::new(); n_blocks];
    for (b_idx, vreg_list) in phi_vregs_at.iter().enumerate() {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let bid = BlockId(b_idx as u32);
        let head_offset = graph.blocks[b_idx].bytecode_range.start;
        for &vreg in vreg_list {
            let pid = graph.alloc_node(
                bid,
                IrOp::Phi { vreg },
                NodeOrigin::new(head_offset),
                Some(vreg),
            )?;
            graph.blocks[b_idx].nodes.push(pid);
            phi_node_map[b_idx].insert(vreg.offset(), pid);
        }
    }

    // 4. Create entry-block Undefined constant + GetArgument nodes for all
    //    arguments (`this` and formal parameters) so every dominated block can
    //    read them without violating SSA dominance.
    let entry_id = BlockId(0);
    let entry_origin = NodeOrigin::new(0);
    let undef_id = graph.alloc_node(
        entry_id,
        IrOp::JSConstant(ConstantValue::Undefined),
        entry_origin,
        None,
    )?;
    graph.blocks[0].nodes.push(undef_id);

    let mut entry_env: BTreeMap<i32, NodeId> = BTreeMap::new();
    for l in 0..block.locals() {
        entry_env.insert(VirtualRegister::Local(l as u32).offset(), undef_id);
    }
    let this_reg = VirtualRegister::Argument(5);
    let this_node = graph.alloc_node(
        entry_id,
        IrOp::GetArgument { vreg: this_reg },
        entry_origin,
        Some(this_reg),
    )?;
    graph.blocks[0].nodes.push(this_node);
    entry_env.insert(this_reg.offset(), this_node);
    for p in 0..block.parameters() {
        let arg_reg = VirtualRegister::Argument(6 + p as u32);
        let arg_node = graph.alloc_node(
            entry_id,
            IrOp::GetArgument { vreg: arg_reg },
            entry_origin,
            Some(arg_reg),
        )?;
        graph.blocks[0].nodes.push(arg_node);
        entry_env.insert(arg_reg.offset(), arg_node);
    }

    // 5. Parse reachable blocks in dominator-tree preorder so each block
    //    inherits its immediate dominator's tail value map.
    let mut tail_envs: Vec<Option<BTreeMap<i32, NodeId>>> = vec![None; n_blocks];
    let order = dom_preorder(&dominators, n_blocks);
    for b_idx in order {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let bid = BlockId(b_idx as u32);
        let mut env = if b_idx == 0 {
            entry_env.clone()
        } else {
            let idom = dominators.idom(b_idx);
            tail_envs[idom].clone().unwrap_or_else(|| entry_env.clone())
        };
        // Phis at the head of this block override the inherited definitions.
        for (&vreg_off, &pid) in &phi_node_map[b_idx] {
            env.insert(vreg_off, pid);
        }

        let offsets = cfg.blocks[b_idx].instruction_offsets.clone();
        let mut terminated = false;
        for &offset in &offsets {
            let inst = decode_at(stream, offset)
                .map_err(|error| IrBuildError::Decode { offset, error })?;
            let did_term = parse_instruction(
                &mut graph,
                bid,
                inst,
                constants,
                &profiles,
                &block_by_start,
                &block.bytecode().out_of_line,
                &mut env,
                undef_id,
            )?;
            if did_term {
                terminated = true;
                break;
            }
        }
        if !terminated {
            // Fallthrough edge to the next sequential block (if present), else Unreachable.
            let fallthrough_offset = cfg.blocks[b_idx].bytes.end;
            let op = if let Some(&target) = block_by_start.get(&fallthrough_offset) {
                IrOp::Jump { target }
            } else {
                IrOp::Unreachable
            };
            let term_offset = offsets
                .last()
                .copied()
                .unwrap_or(cfg.blocks[b_idx].bytes.start);
            let tid = graph.alloc_node(bid, op, NodeOrigin::new(term_offset), None)?;
            graph.blocks[b_idx].nodes.push(tid);
        }
        tail_envs[b_idx] = Some(env);
    }

    // Mark unreachable blocks with an explicit Unreachable terminal.
    for b_idx in 0..n_blocks {
        if !graph.blocks[b_idx].reachable {
            let bid = BlockId(b_idx as u32);
            let tid = graph.alloc_node(
                bid,
                IrOp::Unreachable,
                NodeOrigin::new(graph.blocks[b_idx].bytecode_range.start),
                None,
            )?;
            graph.blocks[b_idx].nodes.push(tid);
        }
    }

    // 6. Wire Upsilon nodes at the tail of every reachable predecessor block
    //    (immediately before its terminator) for every Phi in its successors.
    for (p_idx, p_env_opt) in tail_envs.iter().enumerate() {
        if !graph.blocks[p_idx].reachable {
            continue;
        }
        let pid_block = BlockId(p_idx as u32);
        let p_env = p_env_opt
            .as_ref()
            .expect("reachable block was parsed in dom preorder");
        let succs = graph.blocks[p_idx].successors.clone();
        let term_origin = graph.blocks[p_idx]
            .nodes
            .last()
            .map_or(NodeOrigin::new(0), |&id| graph.node(id).origin);
        let mut upsilons = Vec::new();
        for succ in succs {
            for (&vreg_off, &phi_id) in &phi_node_map[succ.index()] {
                let val_id = p_env.get(&vreg_off).copied().unwrap_or(undef_id);
                let uid = graph.alloc_node(
                    pid_block,
                    IrOp::Upsilon {
                        value: Edge::untyped(val_id),
                        phi: phi_id,
                    },
                    term_origin,
                    None,
                )?;
                upsilons.push(uid);
            }
        }
        if !upsilons.is_empty() {
            let term = graph.blocks[p_idx]
                .nodes
                .pop()
                .expect("reachable block has terminator");
            graph.blocks[p_idx].nodes.extend(upsilons);
            graph.blocks[p_idx].nodes.push(term);
        }
    }

    // 7. Reconcile block successor/predecessor sets with actual emitted
    //    terminators (e.g., if a synthetic block fell off the end) and validate.
    sync_edges_from_terminators(&mut graph);
    super::validate::validate_ssa_graph(&graph).map_err(IrBuildError::Validation)?;
    Ok(graph)
}

/// Synchronize `block.successors` and `block.predecessors` from each block's
/// terminator (used after CFG rewrites and initial construction).
pub(super) fn sync_edges_from_terminators(graph: &mut SsaGraph) {
    let n = graph.blocks.len();
    for b in &mut graph.blocks {
        b.predecessors.clear();
        b.successors.clear();
    }
    let mut succ_lists: Vec<Vec<BlockId>> = vec![Vec::new(); n];
    for (b_idx, succ_slot) in succ_lists.iter_mut().enumerate() {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let Some(&term_id) = graph.blocks[b_idx].nodes.last() else {
            continue;
        };
        let mut targets = Vec::new();
        match &graph.node(term_id).op {
            IrOp::Jump { target } => targets.push(*target),
            IrOp::Branch {
                taken, not_taken, ..
            } => {
                targets.push(*taken);
                if not_taken != taken {
                    targets.push(*not_taken);
                }
            }
            IrOp::Return(_)
            | IrOp::Throw(_)
            | IrOp::ThrowStaticError { .. }
            | IrOp::Unreachable => {}
            _ => {}
        }
        targets.sort_unstable();
        targets.dedup();
        *succ_slot = targets;
    }
    for (src, targets) in succ_lists.into_iter().enumerate() {
        let src_id = BlockId(src as u32);
        for &dst in &targets {
            if dst.index() < n {
                graph.blocks[dst.index()].predecessors.push(src_id);
            }
        }
        graph.blocks[src].successors = targets;
    }
    for b in &mut graph.blocks {
        b.predecessors.sort_unstable();
        b.predecessors.dedup();
    }
}

/// Resolve a virtual register read inside `block` (inserting a `JSConstant` or
/// `GetArgument` node as needed).
fn resolve_read(
    graph: &mut SsaGraph,
    block: BlockId,
    offset: usize,
    raw_reg: i32,
    constants: &[RuntimeValue],
    env: &mut BTreeMap<i32, NodeId>,
    undef_id: NodeId,
) -> Result<NodeId, IrBuildError> {
    let opcode = &crate::bytecode::OPCODES[0];
    let vreg = VirtualRegister::from_offset(raw_reg)
        .ok_or(IrBuildError::SchemaMismatch { offset, opcode })?;
    match vreg {
        VirtualRegister::Constant(index) => {
            let val = constants
                .get(index as usize)
                .ok_or(IrBuildError::SchemaMismatch { offset, opcode })?;
            let cv = ConstantValue::from_runtime(val);
            let cid = graph.alloc_node(
                block,
                IrOp::JSConstant(cv),
                NodeOrigin::new(offset),
                Some(vreg),
            )?;
            graph.blocks[block.index()].nodes.push(cid);
            Ok(cid)
        }
        VirtualRegister::Local(_) => Ok(env.get(&vreg.offset()).copied().unwrap_or(undef_id)),
        VirtualRegister::Argument(_) => {
            if let Some(&id) = env.get(&vreg.offset()) {
                return Ok(id);
            }
            // Extra argument beyond declared formal count: materialize in entry
            // block so it dominates every use.
            let aid = graph.alloc_node(
                BlockId(0),
                IrOp::GetArgument { vreg },
                NodeOrigin::new(0),
                Some(vreg),
            )?;
            // Insert before entry terminator (or at end while entry is still being built).
            let entry_nodes = &mut graph.blocks[0].nodes;
            if entry_nodes
                .last()
                .is_some_and(|&last| graph.nodes[last.index()].op.is_terminal())
            {
                let pos = entry_nodes.len() - 1;
                entry_nodes.insert(pos, aid);
            } else {
                entry_nodes.push(aid);
            }
            env.insert(vreg.offset(), aid);
            Ok(aid)
        }
    }
}

fn writable_vreg(
    raw: i32,
    offset: usize,
    opcode: &'static crate::bytecode::Opcode,
) -> Result<VReg, IrBuildError> {
    match VirtualRegister::from_offset(raw) {
        Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => Ok(reg),
        Some(VirtualRegister::Constant(_)) | None => {
            Err(IrBuildError::SchemaMismatch { offset, opcode })
        }
    }
}

fn resolve_branch_target(
    offset: usize,
    delta: i32,
    out_of_line: &BTreeMap<usize, i32>,
    block_by_start: &BTreeMap<usize, BlockId>,
) -> Result<BlockId, IrBuildError> {
    let actual_delta = if delta == 0 {
        out_of_line.get(&offset).copied().unwrap_or(0)
    } else {
        delta
    };
    let target = offset
        .checked_add_signed(actual_delta as isize)
        .ok_or(IrBuildError::BadBranchTarget { offset, target: 0 })?;
    block_by_start
        .get(&target)
        .copied()
        .ok_or(IrBuildError::BadBranchTarget { offset, target })
}

/// Parse one decoded instruction into [`SsaGraph`], returning `Ok(true)` if
/// it emitted a basic-block terminator.
#[allow(clippy::too_many_arguments)]
fn parse_instruction(
    graph: &mut SsaGraph,
    block: BlockId,
    inst: Instruction<'_>,
    constants: &[RuntimeValue],
    profiles: &[BinaryArithProfile],
    block_by_start: &BTreeMap<usize, BlockId>,
    out_of_line: &BTreeMap<usize, i32>,
    env: &mut BTreeMap<i32, NodeId>,
    undef_id: NodeId,
) -> Result<bool, IrBuildError> {
    use super::graph::*;
    let offset = inst.offset();
    let opcode = inst.opcode();
    let id = opcode.id;
    let origin = NodeOrigin::new(offset);
    let mismatch = || IrBuildError::SchemaMismatch { offset, opcode };
    if id != OP_LOOP_HINT {
        graph.blocks[block.index()].bytecode_offsets.push(offset);
    }

    let emit_def = |g: &mut SsaGraph,
                    op: IrOp,
                    dst: VReg,
                    support: ProfileSupport,
                    bprof: Option<BinaryArithProfile>,
                    otypes: Option<OperandTypes>,
                    flags: NodeFlags|
     -> Result<NodeId, IrBuildError> {
        let nid = g.alloc_node(block, op, origin, Some(dst))?;
        {
            let node = g.node_mut(nid);
            node.profile_support = support;
            node.binary_profile = bprof;
            node.operand_types = otypes;
            node.flags = flags;
        }
        g.blocks[block.index()].nodes.push(nid);
        Ok(nid)
    };

    match id {
        OP_ENTER | OP_NOP => {
            if inst.operands().next().is_some() {
                return Err(mismatch());
            }
            Ok(false)
        }
        OP_LOOP_HINT => {
            if inst.operands().next().is_some() {
                return Err(mismatch());
            }
            let nid = graph.alloc_node(block, IrOp::LoopHint, origin, None)?;
            graph.blocks[block.index()].nodes.push(nid);
            Ok(false)
        }
        OP_MOV => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(src) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let src_id = resolve_read(graph, block, offset, src, constants, env, undef_id)?;
            if let Some(src_reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) =
                VirtualRegister::from_offset(src)
            {
                graph.mov_aliases.push(MovAlias {
                    block,
                    offset: ByteOffset(offset),
                    dst: dst_reg,
                    src: src_reg,
                });
            }
            env.insert(dst_reg.offset(), src_id);
            Ok(false)
        }
        OP_ADD | OP_SUB | OP_MUL | OP_DIV | OP_BITAND | OP_BITOR | OP_BITXOR | OP_LSHIFT
        | OP_RSHIFT => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(lhs) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(rhs) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(profile_index) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let operand_types = if id == OP_LSHIFT || id == OP_RSHIFT {
                if ops.next().is_some() {
                    return Err(mismatch());
                }
                OperandTypes::new(ResultType::unknown(), ResultType::unknown())
            } else {
                let types_op = ops.next().ok_or_else(mismatch)?;
                let Value::OperandTypes { first, second } = types_op.value else {
                    return Err(mismatch());
                };
                if ops.next().is_some() {
                    return Err(mismatch());
                }
                if inst.width() == Width::Wide32 && (types_op.raw >> 16) != 0 {
                    return Err(mismatch());
                }
                OperandTypes::from_raw_pair(first, second).ok_or_else(mismatch)?
            };
            let prof =
                *profiles
                    .get(profile_index as usize)
                    .ok_or(IrBuildError::ProfileOutOfRange {
                        offset,
                        profile_index,
                        len: profiles.len(),
                    })?;
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let lhs_id = resolve_read(graph, block, offset, lhs, constants, env, undef_id)?;
            let rhs_id = resolve_read(graph, block, offset, rhs, constants, env, undef_id)?;
            let (l, r) = (Edge::untyped(lhs_id), Edge::untyped(rhs_id));
            let op = match id {
                OP_ADD => IrOp::ValueAdd(l, r),
                OP_SUB => IrOp::ValueSub(l, r),
                OP_MUL => IrOp::ValueMul(l, r),
                OP_DIV => IrOp::ValueDiv(l, r),
                OP_BITAND => IrOp::ValueBitwise(BitOp::And, l, r),
                OP_BITOR => IrOp::ValueBitwise(BitOp::Or, l, r),
                OP_BITXOR => IrOp::ValueBitwise(BitOp::Xor, l, r),
                OP_LSHIFT => IrOp::ValueShift(ShiftOp::LShift, l, r),
                OP_RSHIFT => IrOp::ValueShift(ShiftOp::RShift, l, r),
                _ => unreachable!(),
            };
            let mut flags = super::predict::make_safe_flags(Some(prof));
            if id == OP_MUL {
                let obs = prof.observed_results();
                if obs.did_observe_neg_zero_double() {
                    flags.merge(NodeFlags::MAY_NEG_ZERO_IN_BASELINE);
                }
                if obs.did_observe_int52_overflow() {
                    flags.merge(NodeFlags::MAY_OVERFLOW_INT52);
                }
            } else if id == OP_DIV
                && (prof.took_special_fast_path() || prof.observed_results().did_observe_double())
            {
                flags.merge(NodeFlags::MAY_NEG_ZERO_IN_BASELINE);
            }
            let nid = emit_def(
                graph,
                op,
                dst_reg,
                ProfileSupport::BinaryProfile {
                    index: profile_index,
                },
                Some(prof),
                Some(operand_types),
                flags,
            )?;
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_MOD | OP_POW | OP_URSHIFT | OP_EQ | OP_NEQ | OP_STRICTEQ | OP_NSTRICTEQ | OP_LESS
        | OP_LESSEQ | OP_GREATER | OP_GREATEREQ | OP_BELOW | OP_BELOWEQ => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(lhs) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(rhs) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let lhs_id = resolve_read(graph, block, offset, lhs, constants, env, undef_id)?;
            let rhs_id = resolve_read(graph, block, offset, rhs, constants, env, undef_id)?;
            let (l, r) = (Edge::untyped(lhs_id), Edge::untyped(rhs_id));
            let nid = match id {
                OP_MOD => emit_def(
                    graph,
                    IrOp::ValueMod(l, r),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_POW => emit_def(
                    graph,
                    IrOp::ValuePow(l, r),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_URSHIFT => emit_def(
                    graph,
                    IrOp::ValueShift(ShiftOp::URShift, l, r),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_EQ => emit_def(
                    graph,
                    IrOp::CompareEq(l, r),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_NEQ => {
                    let cmp = graph.alloc_node(block, IrOp::CompareEq(l, r), origin, None)?;
                    graph.blocks[block.index()].nodes.push(cmp);
                    emit_def(
                        graph,
                        IrOp::LogicalNot(Edge::untyped(cmp)),
                        dst_reg,
                        ProfileSupport::Unprofiled,
                        None,
                        None,
                        NodeFlags::empty(),
                    )?
                }
                OP_STRICTEQ => emit_def(
                    graph,
                    IrOp::CompareStrictEq(l, r),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_NSTRICTEQ => {
                    let cmp = graph.alloc_node(block, IrOp::CompareStrictEq(l, r), origin, None)?;
                    graph.blocks[block.index()].nodes.push(cmp);
                    emit_def(
                        graph,
                        IrOp::LogicalNot(Edge::untyped(cmp)),
                        dst_reg,
                        ProfileSupport::Unprofiled,
                        None,
                        None,
                        NodeFlags::empty(),
                    )?
                }
                OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ => {
                    let rel = match id {
                        OP_LESS => RelOp::Less,
                        OP_LESSEQ => RelOp::LessEq,
                        OP_GREATER => RelOp::Greater,
                        _ => RelOp::GreaterEq,
                    };
                    emit_def(
                        graph,
                        IrOp::CompareRel(rel, l, r),
                        dst_reg,
                        ProfileSupport::Unprofiled,
                        None,
                        None,
                        NodeFlags::empty(),
                    )?
                }
                OP_BELOW => emit_def(
                    graph,
                    IrOp::CompareBelow(l, r),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_BELOWEQ => emit_def(
                    graph,
                    IrOp::CompareBelowEq(l, r),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                _ => unreachable!(),
            };
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_INC | OP_DEC => {
            let mut ops = inst.operands();
            let Value::Register(src_dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(profile_index) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let reg = writable_vreg(src_dst, offset, opcode)?;
            let arg_id = resolve_read(graph, block, offset, src_dst, constants, env, undef_id)?;
            graph.skipped_sites.push(SkippedSite {
                offset: ByteOffset(offset),
                opcode: opcode.name,
                block: Some(block),
                reason: SkipReason::UnsupportedUnaryProfile { profile_index },
            });
            let op = if id == OP_INC {
                IrOp::Inc(Edge::untyped(arg_id))
            } else {
                IrOp::Dec(Edge::untyped(arg_id))
            };
            let nid = emit_def(
                graph,
                op,
                reg,
                ProfileSupport::UnsupportedUnaryProfile { profile_index },
                None,
                None,
                NodeFlags::empty(),
            )?;
            env.insert(reg.offset(), nid);
            Ok(false)
        }
        OP_NEGATE => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(operand) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(profile_index) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let rt_op = ops.next().ok_or_else(mismatch)?;
            let Value::Unsigned(_) = rt_op.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() || (rt_op.raw >> 8) != 0 {
                return Err(mismatch());
            }
            let rt = ResultType::from_bits(rt_op.raw as u8).ok_or_else(mismatch)?;
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let arg_id = resolve_read(graph, block, offset, operand, constants, env, undef_id)?;
            graph.skipped_sites.push(SkippedSite {
                offset: ByteOffset(offset),
                opcode: opcode.name,
                block: Some(block),
                reason: SkipReason::UnsupportedUnaryProfile { profile_index },
            });
            let nid = emit_def(
                graph,
                IrOp::ValueNegate(Edge::untyped(arg_id)),
                dst_reg,
                ProfileSupport::UnsupportedUnaryProfile { profile_index },
                None,
                Some(OperandTypes::new(rt, ResultType::unknown())),
                NodeFlags::empty(),
            )?;
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_BITNOT | OP_UNSIGNED | OP_TO_NUMBER | OP_TO_NUMERIC => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(operand) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(profile_index) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let arg_id = resolve_read(graph, block, offset, operand, constants, env, undef_id)?;
            graph.skipped_sites.push(SkippedSite {
                offset: ByteOffset(offset),
                opcode: opcode.name,
                block: Some(block),
                reason: SkipReason::UnsupportedUnaryProfile { profile_index },
            });
            let e = Edge::untyped(arg_id);
            let op = match id {
                OP_BITNOT => IrOp::ValueBitNot(e),
                OP_UNSIGNED => IrOp::UInt32ToNumber(e),
                OP_TO_NUMBER => IrOp::ToNumber(e),
                OP_TO_NUMERIC => IrOp::ToNumeric(e),
                _ => unreachable!(),
            };
            let nid = emit_def(
                graph,
                op,
                dst_reg,
                ProfileSupport::UnsupportedUnaryProfile { profile_index },
                None,
                None,
                NodeFlags::empty(),
            )?;
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_NOT
        | OP_EQ_NULL
        | OP_NEQ_NULL
        | OP_IS_UNDEFINED_OR_NULL
        | OP_IS_BOOLEAN
        | OP_IS_NUMBER
        | OP_IS_OBJECT
        | OP_IS_EMPTY
        | OP_IS_CALLABLE
        | OP_TO_STRING
        | OP_TYPEOF
        | OP_TO_PRIMITIVE
        | OP_TO_PROPERTY_KEY
        | OP_TO_PROPERTY_KEY_OR_NUMBER => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(operand) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let arg_id = resolve_read(graph, block, offset, operand, constants, env, undef_id)?;
            let e = Edge::untyped(arg_id);
            let nid = match id {
                OP_NOT => emit_def(
                    graph,
                    IrOp::LogicalNot(e),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_EQ_NULL => emit_def(
                    graph,
                    IrOp::CompareEqNull(e),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_NEQ_NULL => {
                    let eq = graph.alloc_node(block, IrOp::CompareEqNull(e), origin, None)?;
                    graph.blocks[block.index()].nodes.push(eq);
                    emit_def(
                        graph,
                        IrOp::LogicalNot(Edge::untyped(eq)),
                        dst_reg,
                        ProfileSupport::Unprofiled,
                        None,
                        None,
                        NodeFlags::empty(),
                    )?
                }
                OP_IS_UNDEFINED_OR_NULL | OP_IS_BOOLEAN | OP_IS_NUMBER | OP_IS_OBJECT => {
                    let kind = match id {
                        OP_IS_UNDEFINED_OR_NULL => TypeTestKind::IsUndefinedOrNull,
                        OP_IS_BOOLEAN => TypeTestKind::IsBoolean,
                        OP_IS_NUMBER => TypeTestKind::IsNumber,
                        _ => TypeTestKind::IsObject,
                    };
                    emit_def(
                        graph,
                        IrOp::TypeTest(kind, e),
                        dst_reg,
                        ProfileSupport::Unprofiled,
                        None,
                        None,
                        NodeFlags::empty(),
                    )?
                }
                OP_IS_EMPTY | OP_IS_CALLABLE => {
                    let pred = if id == OP_IS_EMPTY {
                        IsPred::IsEmpty
                    } else {
                        IsPred::IsCallable
                    };
                    emit_def(
                        graph,
                        IrOp::Pred(pred, e),
                        dst_reg,
                        ProfileSupport::Unprofiled,
                        None,
                        None,
                        NodeFlags::empty(),
                    )?
                }
                OP_TO_STRING => emit_def(
                    graph,
                    IrOp::ToString(e),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_TYPEOF => emit_def(
                    graph,
                    IrOp::TypeOf(e),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                OP_TO_PRIMITIVE | OP_TO_PROPERTY_KEY => {
                    let kind = if id == OP_TO_PRIMITIVE {
                        ConvKind::ToPrimitive
                    } else {
                        ConvKind::ToPropertyKey
                    };
                    emit_def(
                        graph,
                        IrOp::ToPrimitive(kind, e),
                        dst_reg,
                        ProfileSupport::Unprofiled,
                        None,
                        None,
                        NodeFlags::empty(),
                    )?
                }
                OP_TO_PROPERTY_KEY_OR_NUMBER => emit_def(
                    graph,
                    IrOp::ToPropKeyOrNumber(e),
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?,
                _ => unreachable!(),
            };
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_JMP => {
            let mut ops = inst.operands();
            let Value::BranchOffset(delta) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let target = resolve_branch_target(offset, delta, out_of_line, block_by_start)?;
            let tid = graph.alloc_node(block, IrOp::Jump { target }, origin, None)?;
            graph.blocks[block.index()].nodes.push(tid);
            Ok(true)
        }
        OP_JTRUE
        | OP_JFALSE
        | OP_JEQ_NULL
        | OP_JNEQ_NULL
        | OP_JUNDEFINED_OR_NULL
        | OP_JNUNDEFINED_OR_NULL => {
            let mut ops = inst.operands();
            let Value::Register(cond_reg) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::BranchOffset(delta) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let target = resolve_branch_target(offset, delta, out_of_line, block_by_start)?;
            let fallthrough_offset = inst.next_offset();
            let fallthrough = block_by_start.get(&fallthrough_offset).copied().ok_or(
                IrBuildError::BadBranchTarget {
                    offset,
                    target: fallthrough_offset,
                },
            )?;
            let val_id = resolve_read(graph, block, offset, cond_reg, constants, env, undef_id)?;
            let (cond_id, invert) = match id {
                OP_JTRUE => (val_id, false),
                OP_JFALSE => (val_id, true),
                OP_JEQ_NULL => {
                    let cmp = graph.alloc_node(
                        block,
                        IrOp::CompareEqNull(Edge::untyped(val_id)),
                        origin,
                        None,
                    )?;
                    graph.blocks[block.index()].nodes.push(cmp);
                    (cmp, false)
                }
                OP_JNEQ_NULL => {
                    let cmp = graph.alloc_node(
                        block,
                        IrOp::CompareEqNull(Edge::untyped(val_id)),
                        origin,
                        None,
                    )?;
                    graph.blocks[block.index()].nodes.push(cmp);
                    (cmp, true)
                }
                OP_JUNDEFINED_OR_NULL => {
                    let cmp = graph.alloc_node(
                        block,
                        IrOp::TypeTest(TypeTestKind::IsUndefinedOrNull, Edge::untyped(val_id)),
                        origin,
                        None,
                    )?;
                    graph.blocks[block.index()].nodes.push(cmp);
                    (cmp, false)
                }
                OP_JNUNDEFINED_OR_NULL => {
                    let cmp = graph.alloc_node(
                        block,
                        IrOp::TypeTest(TypeTestKind::IsUndefinedOrNull, Edge::untyped(val_id)),
                        origin,
                        None,
                    )?;
                    graph.blocks[block.index()].nodes.push(cmp);
                    (cmp, true)
                }
                _ => unreachable!(),
            };
            let (taken, not_taken) = if invert {
                (fallthrough, target)
            } else {
                (target, fallthrough)
            };
            let tid = graph.alloc_node(
                block,
                IrOp::Branch {
                    condition: Edge::untyped(cond_id),
                    taken,
                    not_taken,
                },
                origin,
                None,
            )?;
            graph.blocks[block.index()].nodes.push(tid);
            Ok(true)
        }
        OP_JEQ | OP_JNEQ | OP_JSTRICTEQ | OP_JNSTRICTEQ | OP_JLESS | OP_JLESSEQ | OP_JGREATER
        | OP_JGREATEREQ | OP_JNLESS | OP_JNLESSEQ | OP_JNGREATER | OP_JNGREATEREQ | OP_JBELOW
        | OP_JBELOWEQ => {
            let mut ops = inst.operands();
            let Value::Register(lhs) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(rhs) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::BranchOffset(delta) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let target = resolve_branch_target(offset, delta, out_of_line, block_by_start)?;
            let fallthrough_offset = inst.next_offset();
            let fallthrough = block_by_start.get(&fallthrough_offset).copied().ok_or(
                IrBuildError::BadBranchTarget {
                    offset,
                    target: fallthrough_offset,
                },
            )?;
            let lhs_id = resolve_read(graph, block, offset, lhs, constants, env, undef_id)?;
            let rhs_id = resolve_read(graph, block, offset, rhs, constants, env, undef_id)?;
            let (l, r) = (Edge::untyped(lhs_id), Edge::untyped(rhs_id));
            let (cmp_op, invert) = match id {
                OP_JEQ => (IrOp::CompareEq(l, r), false),
                OP_JNEQ => (IrOp::CompareEq(l, r), true),
                OP_JSTRICTEQ => (IrOp::CompareStrictEq(l, r), false),
                OP_JNSTRICTEQ => (IrOp::CompareStrictEq(l, r), true),
                OP_JLESS => (IrOp::CompareRel(RelOp::Less, l, r), false),
                OP_JNLESS => (IrOp::CompareRel(RelOp::Less, l, r), true),
                OP_JLESSEQ => (IrOp::CompareRel(RelOp::LessEq, l, r), false),
                OP_JNLESSEQ => (IrOp::CompareRel(RelOp::LessEq, l, r), true),
                OP_JGREATER => (IrOp::CompareRel(RelOp::Greater, l, r), false),
                OP_JNGREATER => (IrOp::CompareRel(RelOp::Greater, l, r), true),
                OP_JGREATEREQ => (IrOp::CompareRel(RelOp::GreaterEq, l, r), false),
                OP_JNGREATEREQ => (IrOp::CompareRel(RelOp::GreaterEq, l, r), true),
                OP_JBELOW => (IrOp::CompareBelow(l, r), false),
                OP_JBELOWEQ => (IrOp::CompareBelowEq(l, r), false),
                _ => unreachable!(),
            };
            let cmp_id = graph.alloc_node(block, cmp_op, origin, None)?;
            graph.blocks[block.index()].nodes.push(cmp_id);
            let (taken, not_taken) = if invert {
                (fallthrough, target)
            } else {
                (target, fallthrough)
            };
            let tid = graph.alloc_node(
                block,
                IrOp::Branch {
                    condition: Edge::untyped(cmp_id),
                    taken,
                    not_taken,
                },
                origin,
                None,
            )?;
            graph.blocks[block.index()].nodes.push(tid);
            Ok(true)
        }
        OP_GET_BY_ID | OP_GET_BY_ID_DIRECT => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(base) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(prop_idx) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let base_id = resolve_read(graph, block, offset, base, constants, env, undef_id)?;
            let property = graph.intern_property(&format!("#id{prop_idx}"));
            let nid = emit_def(
                graph,
                IrOp::GetById {
                    base: Edge::untyped(base_id),
                    property,
                },
                dst_reg,
                ProfileSupport::Unprofiled,
                None,
                None,
                NodeFlags::empty(),
            )?;
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_PUT_BY_ID => {
            let mut ops = inst.operands();
            let Value::Register(base) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(prop_idx) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(val) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let (direct, strict) = match ops.next().ok_or_else(mismatch)?.value {
                Value::PutByIdFlags { direct, strict } => (direct, strict),
                _ => return Err(mismatch()),
            };
            let base_id = resolve_read(graph, block, offset, base, constants, env, undef_id)?;
            let val_id = resolve_read(graph, block, offset, val, constants, env, undef_id)?;
            let property = graph.intern_property(&format!("#id{prop_idx}"));
            let nid = graph.alloc_node(
                block,
                IrOp::PutById {
                    base: Edge::untyped(base_id),
                    property,
                    value: Edge::untyped(val_id),
                    strict,
                    direct,
                },
                origin,
                None,
            )?;
            graph.blocks[block.index()].nodes.push(nid);
            Ok(false)
        }
        OP_GET_LENGTH => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(base) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let base_id = resolve_read(graph, block, offset, base, constants, env, undef_id)?;
            let nid = emit_def(
                graph,
                IrOp::GetArrayLength {
                    base: Edge::untyped(base_id),
                    array_mode: ArrayMode::generic(),
                },
                dst_reg,
                ProfileSupport::Unprofiled,
                None,
                None,
                NodeFlags::empty(),
            )?;
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_GET_BY_VAL => {
            let mut ops = inst.operands();
            let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(base) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(key) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let dst_reg = writable_vreg(dst, offset, opcode)?;
            let base_id = resolve_read(graph, block, offset, base, constants, env, undef_id)?;
            // Real compiled scripts emit `op_get_by_val` with a constant string
            // key for named property loads (`o.x`). Promote non-index constant
            // string keys to `GetById` while keeping dynamic / numeric keys as `GetByVal`.
            let op = if let Some(name) = constant_non_index_property_name(key, constants) {
                let property = graph.intern_property(&name);
                IrOp::GetById {
                    base: Edge::untyped(base_id),
                    property,
                }
            } else {
                let key_id = resolve_read(graph, block, offset, key, constants, env, undef_id)?;
                IrOp::GetByVal {
                    base: Edge::untyped(base_id),
                    index: Edge::untyped(key_id),
                    array_mode: ArrayMode::generic(),
                }
            };
            let nid = emit_def(
                graph,
                op,
                dst_reg,
                ProfileSupport::Unprofiled,
                None,
                None,
                NodeFlags::empty(),
            )?;
            env.insert(dst_reg.offset(), nid);
            Ok(false)
        }
        OP_PUT_BY_VAL | OP_PUT_BY_VAL_DIRECT => {
            let direct = id == OP_PUT_BY_VAL_DIRECT;
            let mut ops = inst.operands();
            let Value::Register(base) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(key) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Register(val) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(ecma_mode) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            // Strict is 0 in pinned WebKit runtime/ECMAMode.h.
            let strict = ecma_mode == 0;
            let base_id = resolve_read(graph, block, offset, base, constants, env, undef_id)?;
            let val_id = resolve_read(graph, block, offset, val, constants, env, undef_id)?;
            let op = if let Some(name) = constant_non_index_property_name(key, constants) {
                let property = graph.intern_property(&name);
                IrOp::PutById {
                    base: Edge::untyped(base_id),
                    property,
                    value: Edge::untyped(val_id),
                    strict,
                    direct,
                }
            } else {
                let key_id = resolve_read(graph, block, offset, key, constants, env, undef_id)?;
                IrOp::PutByVal {
                    base: Edge::untyped(base_id),
                    index: Edge::untyped(key_id),
                    value: Edge::untyped(val_id),
                    array_mode: ArrayMode::generic(),
                    strict,
                    direct,
                }
            };
            let nid = graph.alloc_node(block, op, origin, None)?;
            graph.blocks[block.index()].nodes.push(nid);
            Ok(false)
        }
        OP_CALL | OP_CALL_IGNORE_RESULT => {
            const FIRST_ARGUMENT_SLOTS: usize = crate::baseline::FIRST_ARGUMENT_REGISTER as usize;
            let has_dst = id == OP_CALL;
            let mut ops = inst.operands();
            let dst_reg = if has_dst {
                let Value::Register(dst) = ops.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                Some(writable_vreg(dst, offset, opcode)?)
            } else {
                None
            };
            let Value::Register(callee) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(argc_u32) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(argv_u32) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let argc = argc_u32 as usize;
            let argv = argv_u32 as usize;
            let end = argv
                .checked_sub(FIRST_ARGUMENT_SLOTS)
                .ok_or_else(mismatch)?;
            if argc == 0 || end >= graph.num_locals || argc - 1 > end {
                return Err(mismatch());
            }
            let callee_id = resolve_read(graph, block, offset, callee, constants, env, undef_id)?;
            // Receiver lives in local `end`; args live in `(end - (argc - 1)..end).rev()`.
            let recv_reg = !(end as i32);
            let receiver_id =
                resolve_read(graph, block, offset, recv_reg, constants, env, undef_id)?;
            let mut arg_edges = Vec::with_capacity(argc - 1);
            for slot in (end - (argc - 1)..end).rev() {
                let arg_reg = !(slot as i32);
                let aid = resolve_read(graph, block, offset, arg_reg, constants, env, undef_id)?;
                arg_edges.push(Edge::untyped(aid));
            }
            let call_op = IrOp::Call {
                callee: Edge::untyped(callee_id),
                receiver: Edge::untyped(receiver_id),
                args: arg_edges,
                monomorphic_target: None,
            };
            if let Some(dst_reg) = dst_reg {
                let nid = emit_def(
                    graph,
                    call_op,
                    dst_reg,
                    ProfileSupport::Unprofiled,
                    None,
                    None,
                    NodeFlags::empty(),
                )?;
                env.insert(dst_reg.offset(), nid);
            } else {
                let nid = graph.alloc_node(block, call_op, origin, None)?;
                graph.blocks[block.index()].nodes.push(nid);
            }
            Ok(false)
        }
        OP_THROW => {
            let mut ops = inst.operands();
            let Value::Register(val) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let val_id = resolve_read(graph, block, offset, val, constants, env, undef_id)?;
            let tid = graph.alloc_node(block, IrOp::Throw(Edge::untyped(val_id)), origin, None)?;
            graph.blocks[block.index()].nodes.push(tid);
            Ok(true)
        }
        OP_THROW_STATIC_ERROR => {
            let mut ops = inst.operands();
            let Value::Register(msg) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            let Value::Unsigned(err_type) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let msg_id = resolve_read(graph, block, offset, msg, constants, env, undef_id)?;
            let tid = graph.alloc_node(
                block,
                IrOp::ThrowStaticError {
                    message: Edge::untyped(msg_id),
                    error_type: err_type as u8,
                },
                origin,
                None,
            )?;
            graph.blocks[block.index()].nodes.push(tid);
            Ok(true)
        }
        OP_RET => {
            let mut ops = inst.operands();
            let Value::Register(val) = ops.next().ok_or_else(mismatch)?.value else {
                return Err(mismatch());
            };
            if ops.next().is_some() {
                return Err(mismatch());
            }
            let val_id = resolve_read(graph, block, offset, val, constants, env, undef_id)?;
            let tid = graph.alloc_node(block, IrOp::Return(Edge::untyped(val_id)), origin, None)?;
            graph.blocks[block.index()].nodes.push(tid);
            Ok(true)
        }
        _ => Err(IrBuildError::UnsupportedOpcode {
            offset,
            opcode,
            block,
        }),
    }
}

/// If `raw_reg` refers to a constant-pool string that is NOT a canonical array
/// index (`0..=2^32-2`), return that property name so `op_get_by_val` /
/// `op_put_by_val` emitted by the compiler for `o.x` lowers to `GetById` / `PutById`.
fn constant_non_index_property_name(raw_reg: i32, constants: &[RuntimeValue]) -> Option<String> {
    let VirtualRegister::Constant(idx) = VirtualRegister::from_offset(raw_reg)? else {
        return None;
    };
    let val = constants.get(idx as usize)?;
    if !val.is_string_like() {
        return None;
    }
    let name = val.try_display(HOST_STRING_LIMIT).ok()?;
    if is_canonical_array_index(&name) {
        return None;
    }
    Some(name)
}

/// ECMA-262 canonical array index: decimal string for `0..=u32::MAX - 1` with no leading zeros.
fn is_canonical_array_index(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if s == "0" {
        return true;
    }
    let bytes = s.as_bytes();
    if bytes[0] == b'0' || !bytes.iter().all(u8::is_ascii_digit) {
        return false;
    }
    s.parse::<u32>().is_ok_and(|n| n < u32::MAX)
}
