// SPDX-License-Identifier: BSD-3-Clause

//! Checked transfer boundary from optimized Stage 8 DFG integer graphs
//! ([`CompiledDfgPlan`]) into an opt-in native FTL/B3 lowering target.
//!
//! # Contract
//! - Consumes `plan.transformed_graph` and `plan.osr_table` directly after all
//!   DFG passes (Fixup, LICM, CSE, redundant check elimination, strength
//!   reduction, branch folding, and DCE). It never reparses bytecode and never
//!   recompiles raw bytecode as a substitute for the optimized SSA graph.
//! - Accepts a plan **only** when every live value is strictly `Int32` or
//!   `Boolean`, every block's bytecode origins are monotonic, every fuel charge
//!   point and side-exit refund matches the VM interpreter exactly, and every
//!   side exit's local-slot recovery map is proven identical to
//!   `plan.osr_table`.
//! - Any graph outside the proven subset returns an explicit [`TransferRefusal`]
//!   so the caller falls back cleanly to the reference evaluator or bytecode
//!   interpreter without mutating VM state.

use super::arith_mode::{ArithMode, should_check_negative_zero, should_check_overflow};
use super::bitwise::BitOp;
use super::eval::EvalValue;
use super::graph::{ConstantValue, RelOp};
use super::ir::{BlockId, ByteOffset, IrOp, NodeId, NodeOrigin, SsaGraph, UseKind, VReg};
use super::osr::{CompiledDfgPlan, ValueRecovery, validate_osr_table};
use super::plan::ExitKind;
use super::shifts::ShiftOp;
use super::validate::validate_ssa_graph;
use crate::baseline::VirtualRegister;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::ops::Range;

/// Maximum GPR parameter + phi slots supported by the target B3/FTL ABI.
pub const MAX_TRANSFER_GPRS: usize = 16;
/// Maximum lowered transfer nodes accepted for one compiled graph.
pub const MAX_TRANSFER_NODES: usize = 4096;
/// Maximum bytecode local slots accepted for one compiled graph.
pub const MAX_TRANSFER_LOCALS: usize = 256;
/// First formal argument register offset in the VM frame (`this` is 5, arg0 is 6).
const FIRST_FORMAL_ARG: u32 = 6;

/// Machine scalar representation proven for every live node in [`CheckedFtlTransfer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferRep {
    /// Exact signed 32-bit integer (`JSValue::isInt32`).
    Int32,
    /// IEEE-754 double stored as raw `f64::to_bits()`. Int32 operands are
    /// widened with an exact (checked, loss-free) conversion at the boundary.
    Double,
    Boolean,
    Void,
}

impl TransferRep {
    /// Whether this representation is a JavaScript Number that a mixed
    /// double operation may consume (Int32 widens exactly, Double is already
    /// exact).
    #[must_use]
    pub const fn is_mixed_number(self) -> bool {
        matches!(self, Self::Int32 | Self::Double)
    }
}

/// Exact VM fuel charge point attached to one lowered transfer node.
///
/// Mirrors the interpreter's pre-opcode budget check: `consumes == true`
/// decrements remaining fuel by 1; `consumes == false` (`op_loop_hint`) tests
/// `remaining > 0` without consuming fuel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferStep {
    pub pc: u32,
    pub consumes: bool,
}

/// Pure integer/boolean/control operation in [`CheckedFtlTransfer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferOp {
    GetArgument {
        param_index: u32,
    },
    ConstInt32(i32),
    ConstDouble(u64),
    ConstBool(bool),
    Phi {
        reg_index: u8,
        vreg: VReg,
    },
    /// Identity or local-slot copy (for live `Identity`, `MovAlias`, or
    /// `HoistedVRegDef` synchronization).
    CopyLocal(usize),
    CheckedAdd(usize, usize),
    CheckedSub(usize, usize),
    CheckedMul {
        lhs: usize,
        rhs: usize,
        check_neg_zero: bool,
    },
    CheckedNegate {
        value: usize,
        check_neg_zero: bool,
    },
    CheckedDiv {
        lhs: usize,
        rhs: usize,
        check_neg_zero: bool,
    },
    CheckedMod {
        lhs: usize,
        rhs: usize,
        check_neg_zero: bool,
    },
    /// Exact mixed numeric `lhs + rhs`. Int32 operands widen losslessly to
    /// Double; the result is a JS Number (canonicalized to Int32 at returns,
    /// exactly like the DFG reference evaluator).
    DoubleAdd(usize, usize),
    DoubleSub(usize, usize),
    DoubleMul(usize, usize),
    /// IEEE-754 division, including `x/0`, `0/0`, NaN and signed zeros.
    DoubleDiv(usize, usize),
    /// `f64` remainder (`%`), matching the DFG reference evaluator.
    DoubleMod(usize, usize),
    DoubleNegate(usize),
    UInt32ToNumber(usize),
    BitNot(usize),
    Bitwise(BitOp, usize, usize),
    Shift(ShiftOp, usize, usize),
    LogicalNot(usize),
    CompareRel(RelOp, usize, usize),
    CompareStrictEq(usize, usize),
    CompareEq(usize, usize),
    Jump {
        target: usize,
    },
    Branch {
        condition: usize,
        taken: usize,
        not_taken: usize,
    },
    Return(usize),
}

impl TransferOp {
    /// Whether this operation can trigger a numeric side exit at runtime.
    #[must_use]
    pub const fn may_side_exit(self) -> bool {
        matches!(
            self,
            Self::CheckedAdd(_, _)
                | Self::CheckedSub(_, _)
                | Self::CheckedMul { .. }
                | Self::CheckedNegate { .. }
                | Self::CheckedDiv { .. }
                | Self::CheckedMod { .. }
                | Self::UInt32ToNumber(_)
        )
    }

    /// Whether this operation terminates its transfer block.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Jump { .. } | Self::Branch { .. } | Self::Return(_)
        )
    }
}

/// One node in [`CheckedFtlTransfer`], retaining provenance to its [`NodeId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferNode {
    pub dfg_node: NodeId,
    pub op: TransferOp,
    pub rep: TransferRep,
    pub origin: NodeOrigin,
    /// Bytecode local slot defined by this node (if any).
    pub def_local: Option<u32>,
    /// Exact VM fuel charge steps executed immediately before this node.
    pub charges: Vec<TransferStep>,
}

/// One basic block in [`CheckedFtlTransfer`] in reverse postorder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferBlock {
    pub dfg_block: BlockId,
    pub origin: ByteOffset,
    pub nodes: Range<usize>,
    /// Live bytecode local slot -> transfer node index at block entry (after
    /// head Phis, before the first body op).
    pub head_locals: Vec<Option<usize>>,
    /// Bytecode offset of a head `op_loop_hint` eligible for native Loop OSR.
    pub loop_hint_pc: Option<usize>,
}

/// One parallel edge copy feeding a successor block's Phi register.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferEdge {
    pub from: usize,
    pub to: usize,
    pub value: usize,
    pub phi: usize,
    pub phi_reg: u8,
}

/// Verified side-exit recovery descriptor cross-checked against `OsrExitTable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferExit {
    pub node: usize,
    pub dfg_node: NodeId,
    pub origin: NodeOrigin,
    pub kind: ExitKind,
    /// Bytecode local slot -> transfer node index valid immediately BEFORE
    /// `node` executes at `origin.for_exit`.
    pub live_locals: Vec<Option<usize>>,
}

/// Explicit reason why a [`CompiledDfgPlan`] was refused for native FTL transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferRefusal {
    InvalidPlan,
    ValidationFailed,
    NoIntegerLoop,
    LimitsExceeded,
    UnsupportedOp(NodeId),
    UnsupportedType(NodeId),
    UnsupportedControlFlow(BlockId),
    NonMonotonicOrigin {
        block: BlockId,
        prev: usize,
        cur: usize,
    },
    EmptyFuelBlock(BlockId),
    FuelChargeMismatch {
        node: NodeId,
        expected_pc: usize,
    },
    ExitNotAllowed(NodeId),
    MissingOsrDescriptor(NodeId),
    StateMismatch {
        node: NodeId,
        local: u32,
    },
}

impl fmt::Display for TransferRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPlan => write!(f, "compiled DFG plan is invalidated"),
            Self::ValidationFailed => write!(f, "DFG graph or OSR table validation failed"),
            Self::NoIntegerLoop => write!(f, "plan contains no reachable integer loop"),
            Self::LimitsExceeded => write!(f, "plan exceeds FTL transfer node/local/GPR limits"),
            Self::UnsupportedOp(nid) => write!(f, "unsupported op on DFG node {}", nid.0),
            Self::UnsupportedType(nid) => {
                write!(f, "non-integer/boolean representation on node {}", nid.0)
            }
            Self::UnsupportedControlFlow(bid) => {
                write!(f, "unsupported control flow in block {}", bid.0)
            }
            Self::NonMonotonicOrigin { block, prev, cur } => write!(
                f,
                "non-monotonic exit origin in block {}: {} -> {}",
                block.0, prev, cur
            ),
            Self::EmptyFuelBlock(bid) => write!(f, "block {} has zero VM fuel steps", bid.0),
            Self::FuelChargeMismatch { node, expected_pc } => write!(
                f,
                "fuel charge mismatch on exiting node {} (expected pc {})",
                node.0, expected_pc
            ),
            Self::ExitNotAllowed(nid) => {
                write!(f, "exiting node {} has exit_ok == false", nid.0)
            }
            Self::MissingOsrDescriptor(nid) => {
                write!(f, "exiting node {} has no OSR exit descriptor", nid.0)
            }
            Self::StateMismatch { node, local } => write!(
                f,
                "side-exit local r{} recovery mismatch on node {}",
                local, node.0
            ),
        }
    }
}

impl std::error::Error for TransferRefusal {}

/// Validated, self-contained integer-loop transfer snapshot derived directly
/// from an optimized [`CompiledDfgPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedFtlTransfer {
    pub(crate) blocks: Vec<TransferBlock>,
    pub(crate) nodes: Vec<TransferNode>,
    pub(crate) edges: Vec<TransferEdge>,
    pub(crate) exits: Vec<TransferExit>,
    pub(crate) num_parameters: usize,
    pub(crate) num_locals: usize,
    pub(crate) phi_count: usize,
    pub(crate) has_loop: bool,
    pub(crate) osr_entry_pcs: Vec<usize>,
    /// DFG entry block this transfer was lowered from.
    pub(crate) root_block: BlockId,
    /// Generation of the source [`CompiledDfgPlan`]; bumped on every recompile
    /// so a native program cache never serves a stale specialisation.
    pub generation: u64,
}

impl CheckedFtlTransfer {
    // Keep the proof immutable once extracted. The native adapter relies on
    // the source graph and its exit maps describing the same operations.
    pub fn blocks(&self) -> &[TransferBlock] {
        &self.blocks
    }
    pub fn nodes(&self) -> &[TransferNode] {
        &self.nodes
    }
    pub fn edges(&self) -> &[TransferEdge] {
        &self.edges
    }
    pub fn exits(&self) -> &[TransferExit] {
        &self.exits
    }
    pub fn num_parameters(&self) -> usize {
        self.num_parameters
    }
    pub fn num_locals(&self) -> usize {
        self.num_locals
    }
    pub fn phi_count(&self) -> usize {
        self.phi_count
    }
    pub fn has_loop(&self) -> bool {
        self.has_loop
    }
    pub fn osr_entry_pcs(&self) -> &[usize] {
        &self.osr_entry_pcs
    }

    /// Verify structural, origin, fuel, and local-slot invariants of this transfer.
    pub fn verify_invariants(&self) -> Result<(), TransferRefusal> {
        if self.blocks.is_empty()
            || self.nodes.len() > MAX_TRANSFER_NODES
            || self.num_locals > MAX_TRANSFER_LOCALS
            || self.num_parameters.saturating_add(self.phi_count) > MAX_TRANSFER_GPRS
        {
            return Err(TransferRefusal::LimitsExceeded);
        }
        for (b_idx, blk) in self.blocks.iter().enumerate() {
            if blk.nodes.is_empty() || blk.nodes.end > self.nodes.len() {
                return Err(TransferRefusal::UnsupportedControlFlow(blk.dfg_block));
            }
            if blk.head_locals.len() != self.num_locals {
                return Err(TransferRefusal::InvalidPlan);
            }
            let mut total_steps = 0usize;
            let mut prev_origin = blk.origin.0;
            for n_idx in blk.nodes.clone() {
                let node = &self.nodes[n_idx];
                if !matches!(node.op, TransferOp::Phi { .. }) {
                    if node.origin.for_exit.0 < prev_origin {
                        return Err(TransferRefusal::NonMonotonicOrigin {
                            block: blk.dfg_block,
                            prev: prev_origin,
                            cur: node.origin.for_exit.0,
                        });
                    }
                    prev_origin = node.origin.for_exit.0;
                }
                total_steps += node.charges.len();
                let is_last = n_idx + 1 == blk.nodes.end;
                if node.op.is_terminal() != is_last {
                    return Err(TransferRefusal::UnsupportedControlFlow(blk.dfg_block));
                }
                if node.op.may_side_exit() {
                    if !node.origin.exit_ok {
                        return Err(TransferRefusal::ExitNotAllowed(node.dfg_node));
                    }
                    let last_step = node.charges.last().copied();
                    let expected_pc = node.origin.for_exit.0;
                    if !matches!(
                        last_step,
                        Some(TransferStep { pc, consumes: true }) if pc as usize == expected_pc
                    ) {
                        return Err(TransferRefusal::FuelChargeMismatch {
                            node: node.dfg_node,
                            expected_pc,
                        });
                    }
                }
            }
            if total_steps == 0 {
                return Err(TransferRefusal::EmptyFuelBlock(blk.dfg_block));
            }
            // Validate terminator target indices are in bounds.
            let term = &self.nodes[blk.nodes.end - 1];
            match term.op {
                TransferOp::Jump { target } if target >= self.blocks.len() => {
                    return Err(TransferRefusal::UnsupportedControlFlow(blk.dfg_block));
                }
                TransferOp::Branch {
                    taken, not_taken, ..
                } if taken >= self.blocks.len() || not_taken >= self.blocks.len() => {
                    return Err(TransferRefusal::UnsupportedControlFlow(blk.dfg_block));
                }
                TransferOp::Jump { .. } | TransferOp::Branch { .. } | TransferOp::Return(_) => {}
                _ => return Err(TransferRefusal::UnsupportedControlFlow(blk.dfg_block)),
            }
            // Check edges originating at `b_idx` reference valid nodes and phis.
            for edge in self.edges.iter().filter(|e| e.from == b_idx) {
                if edge.to >= self.blocks.len()
                    || edge.value >= self.nodes.len()
                    || edge.phi >= self.nodes.len()
                {
                    return Err(TransferRefusal::InvalidPlan);
                }
            }
        }
        Ok(())
    }
}

/// Extract a checked integer transfer from `plan`, requiring at least one
/// reachable natural loop.
pub fn extract_checked_integer_loop_transfer(
    plan: &CompiledDfgPlan,
) -> Result<CheckedFtlTransfer, TransferRefusal> {
    let transfer = extract_checked_integer_transfer(plan)?;
    if !transfer.has_loop {
        return Err(TransferRefusal::NoIntegerLoop);
    }
    Ok(transfer)
}

/// Extract and verify a checked integer transfer directly from an optimized
/// [`CompiledDfgPlan`] without reparsing bytecode.
pub fn extract_checked_integer_transfer(
    plan: &CompiledDfgPlan,
) -> Result<CheckedFtlTransfer, TransferRefusal> {
    if !plan.is_valid() {
        return Err(TransferRefusal::InvalidPlan);
    }
    let graph = &plan.transformed_graph;
    if validate_ssa_graph(graph).is_err() || validate_osr_table(graph, &plan.osr_table).is_err() {
        return Err(TransferRefusal::ValidationFailed);
    }
    if graph.blocks.is_empty()
        || graph.num_locals > MAX_TRANSFER_LOCALS
        || graph.num_parameters > MAX_TRANSFER_GPRS
    {
        return Err(TransferRefusal::LimitsExceeded);
    }

    // 1. Reverse-postorder over reachable blocks starting from entry block 0.
    let rpo = reachable_rpo(graph);
    if rpo.is_empty() || rpo[0] != 0 {
        return Err(TransferRefusal::UnsupportedControlFlow(BlockId(0)));
    }
    let mut block_map: HashMap<usize, usize> = HashMap::with_capacity(rpo.len());
    for (t_idx, &dfg_b) in rpo.iter().enumerate() {
        block_map.insert(dfg_b, t_idx);
    }

    let has_loop = graph
        .loops
        .loops()
        .iter()
        .any(|l| graph.blocks[l.header].reachable && block_map.contains_key(&l.header));

    // 2. Pre-check Phi GPR budget (args occupy 0..num_parameters; Phis take the rest).
    let mut next_phi_reg = graph.num_parameters;
    let mut phi_regs: HashMap<NodeId, u8> = HashMap::new();
    let mut phi_reps: HashMap<NodeId, TransferRep> = HashMap::new();
    for &dfg_b in &rpo {
        for &nid in &graph.blocks[dfg_b].nodes {
            let node = graph.node(nid);
            if node.alive && matches!(node.op, IrOp::Phi { .. }) {
                if next_phi_reg >= MAX_TRANSFER_GPRS {
                    return Err(TransferRefusal::LimitsExceeded);
                }
                let rep = phi_transfer_rep(node.prediction)
                    .ok_or(TransferRefusal::UnsupportedType(nid))?;
                phi_regs.insert(nid, next_phi_reg as u8);
                phi_reps.insert(nid, rep);
                next_phi_reg += 1;
            }
        }
    }
    let phi_count = phi_regs.len();

    // 3. Lower each reachable block directly from `SsaGraph`, tracking exact
    //    local-slot state and bytecode fuel charge points.
    let mut nodes: Vec<TransferNode> = Vec::new();
    let mut blocks: Vec<TransferBlock> = Vec::with_capacity(rpo.len());
    let mut exits: Vec<TransferExit> = Vec::new();
    let mut dfg_to_transfer: HashMap<NodeId, usize> = HashMap::new();
    let mut tail_locals: Vec<Option<Vec<Option<usize>>>> = vec![None; graph.blocks.len()];
    let mut pending_upsilons: Vec<(usize, NodeId, NodeId)> = Vec::new();
    let mut osr_entry_pcs: Vec<usize> = Vec::new();

    for (t_bidx, &dfg_b) in rpo.iter().enumerate() {
        let blk = &graph.blocks[dfg_b];
        let bid = blk.id;
        let block_start = nodes.len();

        // Inherit live local-slot map from immediate dominator.
        let mut locals: Vec<Option<usize>> = if dfg_b == 0 {
            vec![None; graph.num_locals]
        } else {
            let idom = graph.dominators.idom(dfg_b);
            tail_locals
                .get(idom)
                .and_then(|t| t.clone())
                .unwrap_or_else(|| vec![None; graph.num_locals])
        };

        // Collect block-local MovAlias and HoistedVRegDef records sorted by offset.
        let mut aliases: Vec<&super::ir::MovAlias> = graph
            .mov_aliases
            .iter()
            .filter(|a| a.block == bid)
            .collect();
        aliases.sort_by_key(|a| a.offset.0);
        let mut alias_cursor = 0usize;

        let mut hdefs: Vec<&super::ir::HoistedVRegDef> = graph
            .hoisted_vreg_defs
            .iter()
            .filter(|h| h.block == bid)
            .collect();
        hdefs.sort_by_key(|h| h.offset.0);
        let mut hdef_cursor = 0usize;

        // Build ordered fuel steps for this block directly from `blk.bytecode_offsets`
        // plus any `LoopHint` node's non-consuming check at its semantic offset.
        let mut block_steps: Vec<TransferStep> = blk
            .bytecode_offsets
            .iter()
            .map(|&off| TransferStep {
                pc: off as u32,
                consumes: true,
            })
            .collect();
        let mut loop_hint_pc: Option<usize> = None;
        for &nid in &blk.nodes {
            let n = graph.node(nid);
            if n.alive && matches!(n.op, IrOp::LoopHint) {
                let pc = n.origin.semantic.0;
                block_steps.push(TransferStep {
                    pc: pc as u32,
                    consumes: false,
                });
                if pc == blk.bytecode_range.start {
                    loop_hint_pc = Some(pc);
                }
            }
        }
        block_steps.sort_by_key(|s| (s.pc, s.consumes));
        if block_steps.is_empty() {
            return Err(TransferRefusal::EmptyFuelBlock(bid));
        }
        let mut step_cursor = 0usize;

        // Emit block-head Phis first (never consume fuel, define their local slot).
        let mut head_locals_captured = false;
        let mut head_locals = locals.clone();

        let block_nodes = &blk.nodes;
        for &nid in block_nodes {
            let node = graph.node(nid);
            if !node.alive {
                continue;
            }
            if let IrOp::Phi { vreg } = node.op {
                let reg_index = phi_regs[&nid];
                let def_local = match vreg {
                    VirtualRegister::Local(slot) if (slot as usize) < graph.num_locals => {
                        Some(slot)
                    }
                    _ => return Err(TransferRefusal::UnsupportedOp(nid)),
                };
                let t_idx = push_node(
                    &mut nodes,
                    TransferNode {
                        dfg_node: nid,
                        op: TransferOp::Phi { reg_index, vreg },
                        rep: phi_reps[&nid],
                        origin: NodeOrigin::new(blk.bytecode_range.start),
                        def_local,
                        charges: Vec::new(),
                    },
                )?;
                dfg_to_transfer.insert(nid, t_idx);
                if let Some(slot) = def_local {
                    locals[slot as usize] = Some(t_idx);
                }
                continue;
            }

            if !head_locals_captured {
                head_locals = locals.clone();
                head_locals_captured = true;
            }

            // Skip LoopHint (its non-consuming TransferStep is already in `block_steps`)
            // and Upsilons (recorded as TransferEdges at block end).
            if matches!(node.op, IrOp::LoopHint) {
                continue;
            }
            if let IrOp::Upsilon { value, phi } = node.op {
                pending_upsilons.push((t_bidx, value.node, phi));
                continue;
            }

            // Replay any MovAlias or HoistedVRegDef strictly before this node's exit origin.
            let exit_pos = node.origin.for_exit.0;
            replay_local_copies(
                &aliases,
                &mut alias_cursor,
                &hdefs,
                &mut hdef_cursor,
                exit_pos,
                &dfg_to_transfer,
                &mut locals,
                &mut nodes,
                nid,
                &block_steps,
                &mut step_cursor,
            )?;

            // Elide a `Check` once its operand already carries the proven
            // representation (Int32, Double, or Boolean). A check that would
            // perform a conversion or a real guard is not elided.
            if let IrOp::Check(edge) = node.op {
                let target_idx = *dfg_to_transfer
                    .get(&edge.node)
                    .ok_or(TransferRefusal::UnsupportedOp(nid))?;
                let proven = match edge.use_kind {
                    UseKind::Int32 | UseKind::KnownInt32 => {
                        nodes[target_idx].rep == TransferRep::Int32
                    }
                    UseKind::DoubleRep => nodes[target_idx].rep == TransferRep::Double,
                    UseKind::Boolean => nodes[target_idx].rep == TransferRep::Boolean,
                    _ => false,
                };
                if proven {
                    continue;
                }
                return Err(TransferRefusal::UnsupportedType(nid));
            }

            // Translate the DFG node into a verified integer/boolean/control TransferOp.
            let (op, rep, exit_kind_opt) =
                translate_node(graph, nid, &dfg_to_transfer, &nodes, &block_map)?;

            // Collect exact fuel charge steps for this node.
            let mut charges = Vec::new();
            if op.is_terminal() {
                // Before terminator, flush any remaining local copies in this block.
                replay_local_copies(
                    &aliases,
                    &mut alias_cursor,
                    &hdefs,
                    &mut hdef_cursor,
                    usize::MAX,
                    &dfg_to_transfer,
                    &mut locals,
                    &mut nodes,
                    nid,
                    &block_steps,
                    &mut step_cursor,
                )?;
                while step_cursor < block_steps.len() {
                    charges.push(block_steps[step_cursor]);
                    step_cursor += 1;
                }
            } else if op.may_side_exit() {
                // Charge up to AND INCLUDING `exit_pos` so native `charge(<= pc)`
                // plus slow-exit `+1` refund equals exact `charge(< pc)`.
                while step_cursor < block_steps.len()
                    && (block_steps[step_cursor].pc as usize) <= exit_pos
                {
                    charges.push(block_steps[step_cursor]);
                    step_cursor += 1;
                }
                let exact_match = matches!(
                    charges.last().copied(),
                    Some(TransferStep { pc, consumes: true }) if pc as usize == exit_pos
                );
                if !exact_match {
                    return Err(TransferRefusal::FuelChargeMismatch {
                        node: nid,
                        expected_pc: exit_pos,
                    });
                }
            } else {
                // Non-exiting op: charge steps strictly <= `exit_pos` (except
                // hoisted constants/arith in preheader with no own offset, which
                // still stay monotonic and attach any preceding steps).
                while step_cursor < block_steps.len()
                    && (block_steps[step_cursor].pc as usize) < exit_pos
                {
                    charges.push(block_steps[step_cursor]);
                    step_cursor += 1;
                }
            }

            let def_local = match node.def_vreg {
                Some(VirtualRegister::Local(slot)) if (slot as usize) < graph.num_locals => {
                    Some(slot)
                }
                _ => None,
            };

            // Cross-check side-exit state recovery against `plan.osr_table` BEFORE
            // this node commits its own `def_local`!
            let pre_locals = if op.may_side_exit() {
                if !node.origin.exit_ok {
                    return Err(TransferRefusal::ExitNotAllowed(nid));
                }
                verify_exit_recovery_against_osr_table(
                    plan,
                    nid,
                    &locals,
                    &dfg_to_transfer,
                    &nodes,
                )?;
                Some(locals.clone())
            } else {
                None
            };

            let t_idx = push_node(
                &mut nodes,
                TransferNode {
                    dfg_node: nid,
                    op,
                    rep,
                    origin: node.origin,
                    def_local,
                    charges,
                },
            )?;
            dfg_to_transfer.insert(nid, t_idx);

            if let Some(live_locals) = pre_locals {
                let kind = exit_kind_opt.unwrap_or(ExitKind::Overflow);
                exits.push(TransferExit {
                    node: t_idx,
                    dfg_node: nid,
                    origin: node.origin,
                    kind,
                    live_locals,
                });
            }

            if let Some(slot) = def_local {
                locals[slot as usize] = Some(t_idx);
            }
        }

        if !head_locals_captured {
            head_locals = locals.clone();
        }
        if step_cursor != block_steps.len() {
            return Err(TransferRefusal::EmptyFuelBlock(bid));
        }

        if let Some(pc) = loop_hint_pc {
            osr_entry_pcs.push(pc);
        }

        blocks.push(TransferBlock {
            dfg_block: bid,
            origin: ByteOffset(blk.bytecode_range.start),
            nodes: block_start..nodes.len(),
            head_locals,
            loop_hint_pc,
        });
        tail_locals[dfg_b] = Some(locals);
    }

    // 4. Resolve all Upsilon edges into TransferEdges. An Int32 value may feed
    //    a Double phi (exact widening); a Double value may never be narrowed
    //    into an Int32/Boolean phi.
    let mut edges = Vec::with_capacity(pending_upsilons.len());
    for (from_b, val_nid, phi_nid) in pending_upsilons {
        let &val_idx = dfg_to_transfer
            .get(&val_nid)
            .ok_or(TransferRefusal::UnsupportedOp(val_nid))?;
        let &phi_idx = dfg_to_transfer
            .get(&phi_nid)
            .ok_or(TransferRefusal::UnsupportedOp(phi_nid))?;
        let val_rep = nodes[val_idx].rep;
        let phi_rep = nodes[phi_idx].rep;
        let edge_ok = match phi_rep {
            TransferRep::Int32 => val_rep == TransferRep::Int32,
            TransferRep::Boolean => val_rep == TransferRep::Boolean,
            TransferRep::Double => val_rep.is_mixed_number(),
            TransferRep::Void => false,
        };
        if !edge_ok {
            return Err(TransferRefusal::UnsupportedType(phi_nid));
        }
        let phi_dfg_block = graph.node(phi_nid).block.index();
        let &to_b =
            block_map
                .get(&phi_dfg_block)
                .ok_or(TransferRefusal::UnsupportedControlFlow(
                    graph.node(phi_nid).block,
                ))?;
        let phi_reg = phi_regs[&phi_nid];
        edges.push(TransferEdge {
            from: from_b,
            to: to_b,
            value: val_idx,
            phi: phi_idx,
            phi_reg,
        });
    }

    let transfer = CheckedFtlTransfer {
        blocks,
        nodes,
        edges,
        exits,
        num_parameters: graph.num_parameters,
        num_locals: graph.num_locals,
        phi_count,
        has_loop,
        osr_entry_pcs,
        root_block: graph.blocks[rpo[0]].id,
        generation: plan.generation,
    };
    transfer.verify_invariants()?;
    Ok(transfer)
}

fn push_node(nodes: &mut Vec<TransferNode>, node: TransferNode) -> Result<usize, TransferRefusal> {
    if nodes.len() >= MAX_TRANSFER_NODES {
        return Err(TransferRefusal::LimitsExceeded);
    }
    let idx = nodes.len();
    nodes.push(node);
    Ok(idx)
}

#[allow(clippy::too_many_arguments)]
fn replay_local_copies(
    aliases: &[&super::ir::MovAlias],
    alias_cursor: &mut usize,
    hdefs: &[&super::ir::HoistedVRegDef],
    hdef_cursor: &mut usize,
    limit_offset: usize,
    dfg_to_transfer: &HashMap<NodeId, usize>,
    locals: &mut [Option<usize>],
    nodes: &mut Vec<TransferNode>,
    anchor_dfg: NodeId,
    block_steps: &[TransferStep],
    step_cursor: &mut usize,
) -> Result<(), TransferRefusal> {
    loop {
        let next_alias = aliases
            .get(*alias_cursor)
            .filter(|a| a.offset.0 < limit_offset)
            .map(|a| a.offset.0);
        let next_hdef = hdefs
            .get(*hdef_cursor)
            .filter(|h| h.offset.0 < limit_offset)
            .map(|h| h.offset.0);

        let pick_alias = match (next_alias, next_hdef) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(a), Some(h)) => a <= h,
        };
        if pick_alias {
            let alias = aliases[*alias_cursor];
            let ao = alias.offset.0;
            *alias_cursor += 1;
            if let VirtualRegister::Local(dst_slot) = alias.dst
                && (dst_slot as usize) < locals.len()
            {
                let src_idx = match alias.src {
                    VirtualRegister::Local(src_slot) => {
                        locals.get(src_slot as usize).copied().flatten()
                    }
                    VirtualRegister::Argument(a) if a >= FIRST_FORMAL_ARG => {
                        let param = a - FIRST_FORMAL_ARG;
                        nodes.iter().position(|n| {
                            matches!(n.op, TransferOp::GetArgument { param_index } if param_index == param)
                        })
                    }
                    _ => None,
                };
                if let Some(src_t) = src_idx {
                    let mut charges = Vec::new();
                    while *step_cursor < block_steps.len()
                        && (block_steps[*step_cursor].pc as usize) <= ao
                    {
                        charges.push(block_steps[*step_cursor]);
                        *step_cursor += 1;
                    }
                    let rep = nodes[src_t].rep;
                    let copy_idx = push_node(
                        nodes,
                        TransferNode {
                            dfg_node: anchor_dfg,
                            op: TransferOp::CopyLocal(src_t),
                            rep,
                            origin: NodeOrigin::new(ao),
                            def_local: Some(dst_slot),
                            charges,
                        },
                    )?;
                    locals[dst_slot as usize] = Some(copy_idx);
                }
            }
        } else {
            let hdef = hdefs[*hdef_cursor];
            let ho = hdef.offset.0;
            *hdef_cursor += 1;
            if let VirtualRegister::Local(dst_slot) = hdef.vreg
                && (dst_slot as usize) < locals.len()
                && let Some(&src_t) = dfg_to_transfer.get(&hdef.node)
            {
                let mut charges = Vec::new();
                while *step_cursor < block_steps.len()
                    && (block_steps[*step_cursor].pc as usize) <= ho
                {
                    charges.push(block_steps[*step_cursor]);
                    *step_cursor += 1;
                }
                let rep = nodes[src_t].rep;
                let copy_idx = push_node(
                    nodes,
                    TransferNode {
                        dfg_node: hdef.node,
                        op: TransferOp::CopyLocal(src_t),
                        rep,
                        origin: NodeOrigin::new(ho),
                        def_local: Some(dst_slot),
                        charges,
                    },
                )?;
                locals[dst_slot as usize] = Some(copy_idx);
            }
        }
    }
    Ok(())
}

/// Representation of an SSA `Phi` from its propagated prediction. A phi that
/// may hold any bytecode double is materialized as Double so Int32 incoming
/// edges widen exactly; pure Int32/Boolean phis stay scalar.
fn phi_transfer_rep(pred: super::speculated_type::SpeculatedType) -> Option<TransferRep> {
    use super::speculated_type::SpeculatedType;
    if pred.is_int32_or_boolean() {
        if pred.intersects(SpeculatedType::INT32_ONLY) {
            Some(TransferRep::Int32)
        } else if pred.intersects(SpeculatedType::BOOLEAN) {
            Some(TransferRep::Boolean)
        } else {
            None
        }
    } else if pred.intersects(
        SpeculatedType::BYTECODE_DOUBLE | SpeculatedType::INT52_ANY | SpeculatedType::FULL_NUMBER,
    ) {
        Some(TransferRep::Double)
    } else {
        None
    }
}

fn is_int32_edge(edge: super::ir::Edge) -> bool {
    matches!(edge.use_kind, UseKind::Int32 | UseKind::KnownInt32)
}

fn is_double_edge(edge: super::ir::Edge) -> bool {
    matches!(edge.use_kind, UseKind::DoubleRep)
}

fn truthiness_rep(rep: TransferRep) -> bool {
    matches!(
        rep,
        TransferRep::Int32 | TransferRep::Double | TransferRep::Boolean
    )
}

/// Look up both operands of a mixed numeric operation, requiring each to be an
/// Int32 or Double and proving the exact widening the native adapter performs.
fn mixed_number_operands(
    lhs: usize,
    rhs: usize,
    nid: NodeId,
    nodes: &[TransferNode],
) -> Result<(usize, usize), TransferRefusal> {
    if nodes[lhs].rep.is_mixed_number() && nodes[rhs].rep.is_mixed_number() {
        Ok((lhs, rhs))
    } else {
        Err(TransferRefusal::UnsupportedType(nid))
    }
}

fn translate_node(
    graph: &SsaGraph,
    nid: NodeId,
    map: &HashMap<NodeId, usize>,
    nodes: &[TransferNode],
    block_map: &HashMap<usize, usize>,
) -> Result<(TransferOp, TransferRep, Option<ExitKind>), TransferRefusal> {
    let node = graph.node(nid);
    let lookup = |edge: super::ir::Edge| -> Result<usize, TransferRefusal> {
        map.get(&edge.node)
            .copied()
            .ok_or(TransferRefusal::UnsupportedOp(nid))
    };
    let require_int32 = |idx: usize| -> Result<usize, TransferRefusal> {
        if nodes[idx].rep == TransferRep::Int32 {
            Ok(idx)
        } else {
            Err(TransferRefusal::UnsupportedType(nid))
        }
    };

    match node.op {
        IrOp::GetArgument { vreg } => match vreg {
            VirtualRegister::Argument(slot)
                if slot >= FIRST_FORMAL_ARG
                    && ((slot - FIRST_FORMAL_ARG) as usize) < graph.num_parameters =>
            {
                Ok((
                    TransferOp::GetArgument {
                        param_index: slot - FIRST_FORMAL_ARG,
                    },
                    TransferRep::Int32,
                    None,
                ))
            }
            _ => Err(TransferRefusal::UnsupportedOp(nid)),
        },
        IrOp::JSConstant(ConstantValue::Int32(v)) => {
            Ok((TransferOp::ConstInt32(v), TransferRep::Int32, None))
        }
        IrOp::JSConstant(ConstantValue::Double(bits)) => {
            Ok((TransferOp::ConstDouble(bits), TransferRep::Double, None))
        }
        IrOp::JSConstant(ConstantValue::Boolean(b)) => {
            Ok((TransferOp::ConstBool(b), TransferRep::Boolean, None))
        }
        IrOp::JSConstant(_) => Err(TransferRefusal::UnsupportedType(nid)),
        IrOp::Identity(e) => {
            let src = lookup(e)?;
            let rep = nodes[src].rep;
            if matches!(e.use_kind, UseKind::Int32 | UseKind::KnownInt32)
                && rep != TransferRep::Int32
            {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            if rep == TransferRep::Void {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            Ok((TransferOp::CopyLocal(src), rep, None))
        }
        IrOp::ArithAdd(l, r) => {
            if is_double_edge(l) || is_double_edge(r) {
                let (li, ri) = mixed_number_operands(lookup(l)?, lookup(r)?, nid, nodes)?;
                return Ok((TransferOp::DoubleAdd(li, ri), TransferRep::Double, None));
            }
            if !is_int32_edge(l)
                || !is_int32_edge(r)
                || !matches!(
                    node.arith_mode,
                    ArithMode::CheckOverflow | ArithMode::CheckOverflowAndNegativeZero
                )
            {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let li = require_int32(lookup(l)?)?;
            let ri = require_int32(lookup(r)?)?;
            Ok((
                TransferOp::CheckedAdd(li, ri),
                TransferRep::Int32,
                Some(ExitKind::Overflow),
            ))
        }
        IrOp::ArithSub(l, r) => {
            if is_double_edge(l) || is_double_edge(r) {
                let (li, ri) = mixed_number_operands(lookup(l)?, lookup(r)?, nid, nodes)?;
                return Ok((TransferOp::DoubleSub(li, ri), TransferRep::Double, None));
            }
            if !is_int32_edge(l)
                || !is_int32_edge(r)
                || !matches!(
                    node.arith_mode,
                    ArithMode::CheckOverflow | ArithMode::CheckOverflowAndNegativeZero
                )
            {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let li = require_int32(lookup(l)?)?;
            let ri = require_int32(lookup(r)?)?;
            Ok((
                TransferOp::CheckedSub(li, ri),
                TransferRep::Int32,
                Some(ExitKind::Overflow),
            ))
        }
        IrOp::ArithMul(l, r) => {
            if is_double_edge(l) || is_double_edge(r) {
                let (li, ri) = mixed_number_operands(lookup(l)?, lookup(r)?, nid, nodes)?;
                return Ok((TransferOp::DoubleMul(li, ri), TransferRep::Double, None));
            }
            if !is_int32_edge(l)
                || !is_int32_edge(r)
                || !matches!(
                    node.arith_mode,
                    ArithMode::CheckOverflow | ArithMode::CheckOverflowAndNegativeZero
                )
            {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let li = require_int32(lookup(l)?)?;
            let ri = require_int32(lookup(r)?)?;
            Ok((
                TransferOp::CheckedMul {
                    lhs: li,
                    rhs: ri,
                    check_neg_zero: should_check_negative_zero(node.arith_mode),
                },
                TransferRep::Int32,
                Some(ExitKind::Overflow),
            ))
        }
        IrOp::ArithNegate(e) => {
            if is_double_edge(e) {
                let vi = lookup(e)?;
                if !nodes[vi].rep.is_mixed_number() {
                    return Err(TransferRefusal::UnsupportedType(nid));
                }
                return Ok((TransferOp::DoubleNegate(vi), TransferRep::Double, None));
            }
            if !is_int32_edge(e)
                || !matches!(
                    node.arith_mode,
                    ArithMode::CheckOverflow | ArithMode::CheckOverflowAndNegativeZero
                )
            {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let vi = require_int32(lookup(e)?)?;
            Ok((
                TransferOp::CheckedNegate {
                    value: vi,
                    check_neg_zero: should_check_negative_zero(node.arith_mode),
                },
                TransferRep::Int32,
                Some(ExitKind::Overflow),
            ))
        }
        IrOp::ArithDiv(l, r) => {
            if is_double_edge(l) || is_double_edge(r) {
                let (li, ri) = mixed_number_operands(lookup(l)?, lookup(r)?, nid, nodes)?;
                return Ok((TransferOp::DoubleDiv(li, ri), TransferRep::Double, None));
            }
            if !is_int32_edge(l) || !is_int32_edge(r) {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let li = require_int32(lookup(l)?)?;
            let ri = require_int32(lookup(r)?)?;
            Ok((
                TransferOp::CheckedDiv {
                    lhs: li,
                    rhs: ri,
                    check_neg_zero: should_check_negative_zero(node.arith_mode),
                },
                TransferRep::Int32,
                Some(ExitKind::Overflow),
            ))
        }
        IrOp::ArithMod(l, r) => {
            if is_double_edge(l) || is_double_edge(r) {
                let (li, ri) = mixed_number_operands(lookup(l)?, lookup(r)?, nid, nodes)?;
                return Ok((TransferOp::DoubleMod(li, ri), TransferRep::Double, None));
            }
            if !is_int32_edge(l) || !is_int32_edge(r) {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let li = require_int32(lookup(l)?)?;
            let ri = require_int32(lookup(r)?)?;
            Ok((
                TransferOp::CheckedMod {
                    lhs: li,
                    rhs: ri,
                    check_neg_zero: should_check_negative_zero(node.arith_mode),
                },
                TransferRep::Int32,
                Some(ExitKind::Overflow),
            ))
        }
        IrOp::UInt32ToNumber(e) => {
            if !should_check_overflow(node.arith_mode) {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let vi = require_int32(lookup(e)?)?;
            Ok((
                TransferOp::UInt32ToNumber(vi),
                TransferRep::Int32,
                Some(ExitKind::Overflow),
            ))
        }
        IrOp::ArithBitNot(e) => {
            let vi = require_int32(lookup(e)?)?;
            Ok((TransferOp::BitNot(vi), TransferRep::Int32, None))
        }
        IrOp::ArithBitwise(op, l, r) => {
            let li = require_int32(lookup(l)?)?;
            let ri = require_int32(lookup(r)?)?;
            Ok((TransferOp::Bitwise(op, li, ri), TransferRep::Int32, None))
        }
        IrOp::ArithShift(op, l, r) => {
            let li = require_int32(lookup(l)?)?;
            let ri = require_int32(lookup(r)?)?;
            Ok((TransferOp::Shift(op, li, ri), TransferRep::Int32, None))
        }
        IrOp::LogicalNot(e) => {
            let vi = lookup(e)?;
            if !truthiness_rep(nodes[vi].rep) {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            Ok((TransferOp::LogicalNot(vi), TransferRep::Boolean, None))
        }
        IrOp::CompareRel(rel, l, r) => {
            let li = lookup(l)?;
            let ri = lookup(r)?;
            if !nodes[li].rep.is_mixed_number() || !nodes[ri].rep.is_mixed_number() {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            Ok((
                TransferOp::CompareRel(rel, li, ri),
                TransferRep::Boolean,
                None,
            ))
        }
        IrOp::CompareStrictEq(l, r) => {
            let li = lookup(l)?;
            let ri = lookup(r)?;
            let lr = nodes[li].rep;
            let rr = nodes[ri].rep;
            let ok = (lr.is_mixed_number() && rr.is_mixed_number())
                || (lr == TransferRep::Boolean && rr == TransferRep::Boolean);
            if !ok {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            Ok((
                TransferOp::CompareStrictEq(li, ri),
                TransferRep::Boolean,
                None,
            ))
        }
        IrOp::CompareEq(l, r) => {
            let li = lookup(l)?;
            let ri = lookup(r)?;
            let lr = nodes[li].rep;
            let rr = nodes[ri].rep;
            let ok = (lr.is_mixed_number() && rr.is_mixed_number())
                || (lr == TransferRep::Boolean && rr == TransferRep::Boolean);
            if !ok {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            Ok((TransferOp::CompareEq(li, ri), TransferRep::Boolean, None))
        }
        IrOp::Jump { target } => {
            let &t_target = block_map
                .get(&target.index())
                .ok_or(TransferRefusal::UnsupportedControlFlow(target))?;
            Ok((
                TransferOp::Jump { target: t_target },
                TransferRep::Void,
                None,
            ))
        }
        IrOp::Branch {
            condition,
            taken,
            not_taken,
        } => {
            let cond = lookup(condition)?;
            if !truthiness_rep(nodes[cond].rep) {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            let &t_taken = block_map
                .get(&taken.index())
                .ok_or(TransferRefusal::UnsupportedControlFlow(taken))?;
            let &t_not_taken = block_map
                .get(&not_taken.index())
                .ok_or(TransferRefusal::UnsupportedControlFlow(not_taken))?;
            Ok((
                TransferOp::Branch {
                    condition: cond,
                    taken: t_taken,
                    not_taken: t_not_taken,
                },
                TransferRep::Void,
                None,
            ))
        }
        IrOp::Return(e) => {
            let val = lookup(e)?;
            if !truthiness_rep(nodes[val].rep) {
                return Err(TransferRefusal::UnsupportedType(nid));
            }
            Ok((TransferOp::Return(val), TransferRep::Void, None))
        }
        _ => Err(TransferRefusal::UnsupportedOp(nid)),
    }
}

fn verify_exit_recovery_against_osr_table(
    plan: &CompiledDfgPlan,
    nid: NodeId,
    locals: &[Option<usize>],
    dfg_to_transfer: &HashMap<NodeId, usize>,
    nodes: &[TransferNode],
) -> Result<(), TransferRefusal> {
    let descs = plan.osr_table.descriptors_for(nid);
    let Some(first) = descs.first() else {
        return Err(TransferRefusal::MissingOsrDescriptor(nid));
    };
    let graph = &plan.transformed_graph;
    for &(vreg, rec) in &first.live_recovery {
        let VirtualRegister::Local(slot) = vreg else {
            continue;
        };
        let Some(&local_slot) = locals.get(slot as usize) else {
            return Err(TransferRefusal::StateMismatch {
                node: nid,
                local: slot,
            });
        };
        match rec {
            ValueRecovery::Constant(ConstantValue::Undefined) => {
                // Dead/uninitialized local retains its entry `Undefined` in VM.
                if local_slot.is_some() {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                }
            }
            ValueRecovery::Constant(ConstantValue::Int32(expected)) => {
                let Some(t_idx) = local_slot else {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                };
                if chase_transfer_const_i32(nodes, t_idx) != Some(expected) {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                }
            }
            ValueRecovery::Constant(ConstantValue::Double(expected)) => {
                let Some(t_idx) = local_slot else {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                };
                if chase_transfer_const_double(nodes, t_idx) != Some(expected) {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                }
            }
            ValueRecovery::Constant(ConstantValue::Boolean(expected)) => {
                let Some(t_idx) = local_slot else {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                };
                if chase_transfer_const_bool(nodes, t_idx) != Some(expected) {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                }
            }
            ValueRecovery::NodeValue(expected_dfg) => {
                let Some(t_idx) = local_slot else {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                };
                let expected_root = chase_dfg_identity(graph, expected_dfg);
                let actual_root = chase_transfer_root(nodes, t_idx);
                let matches_node = dfg_to_transfer
                    .get(&expected_root)
                    .is_some_and(|&exp_t| chase_transfer_root(nodes, exp_t) == actual_root);
                let matches_const = match graph.node(expected_root).op {
                    IrOp::JSConstant(ConstantValue::Int32(v)) => {
                        chase_transfer_const_i32(nodes, t_idx) == Some(v)
                    }
                    IrOp::JSConstant(ConstantValue::Double(bits)) => {
                        chase_transfer_const_double(nodes, t_idx) == Some(bits)
                    }
                    IrOp::JSConstant(ConstantValue::Boolean(b)) => {
                        chase_transfer_const_bool(nodes, t_idx) == Some(b)
                    }
                    _ => false,
                };
                if !matches_node && !matches_const {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                }
            }
            ValueRecovery::Argument(VirtualRegister::Argument(arg_slot))
                if arg_slot >= FIRST_FORMAL_ARG =>
            {
                let expected_param = arg_slot - FIRST_FORMAL_ARG;
                let Some(t_idx) = local_slot else {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                };
                let root = chase_transfer_root(nodes, t_idx);
                if !matches!(
                    nodes[root].op,
                    TransferOp::GetArgument { param_index } if param_index == expected_param
                ) {
                    return Err(TransferRefusal::StateMismatch {
                        node: nid,
                        local: slot,
                    });
                }
            }
            _ => {
                return Err(TransferRefusal::StateMismatch {
                    node: nid,
                    local: slot,
                });
            }
        }
    }
    Ok(())
}

fn chase_dfg_identity(graph: &SsaGraph, mut nid: NodeId) -> NodeId {
    for _ in 0..16 {
        if let IrOp::Identity(edge) = graph.node(nid).op {
            nid = edge.node;
        } else {
            break;
        }
    }
    nid
}

fn chase_transfer_root(nodes: &[TransferNode], mut idx: usize) -> usize {
    for _ in 0..16 {
        if let TransferOp::CopyLocal(src) = nodes[idx].op {
            idx = src;
        } else {
            break;
        }
    }
    idx
}

fn chase_transfer_const_i32(nodes: &[TransferNode], idx: usize) -> Option<i32> {
    match nodes[chase_transfer_root(nodes, idx)].op {
        TransferOp::ConstInt32(v) => Some(v),
        _ => None,
    }
}

fn chase_transfer_const_bool(nodes: &[TransferNode], idx: usize) -> Option<bool> {
    match nodes[chase_transfer_root(nodes, idx)].op {
        TransferOp::ConstBool(b) => Some(b),
        _ => None,
    }
}

fn chase_transfer_const_double(nodes: &[TransferNode], idx: usize) -> Option<u64> {
    match nodes[chase_transfer_root(nodes, idx)].op {
        TransferOp::ConstDouble(bits) => Some(bits),
        _ => None,
    }
}

fn reachable_rpo(graph: &SsaGraph) -> Vec<usize> {
    let n = graph.blocks.len();
    let mut visited = vec![false; n];
    let mut postorder = Vec::with_capacity(n);
    let mut stack: Vec<(usize, bool)> = vec![(0, false)];
    while let Some((b, done)) = stack.pop() {
        if b >= n || !graph.blocks[b].reachable {
            continue;
        }
        if done {
            postorder.push(b);
        } else if !visited[b] {
            visited[b] = true;
            stack.push((b, true));
            for &succ in graph.blocks[b].successors.iter().rev() {
                let s = succ.index();
                if s < n && graph.blocks[s].reachable && !visited[s] {
                    stack.push((s, false));
                }
            }
        }
    }
    postorder.reverse();
    postorder
}

/// Outcome of executing a [`CheckedFtlTransfer`] directly via
/// [`evaluate_checked_transfer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferEvalOutcome {
    Return(EvalValue),
    /// Entry parameter guard failed before committing any bytecode instruction.
    GuardFailed {
        param_index: usize,
    },
    /// Numeric side exit with exact pre-op local recovery and refunded fuel.
    SideExit {
        exit_index: usize,
        pc: usize,
        kind: ExitKind,
        dfg_node: NodeId,
        recovered_locals: Vec<(u32, EvalValue)>,
    },
    /// Exact VM instruction fuel exhausted at bytecode offset `pc`.
    BudgetExceeded {
        pc: usize,
    },
}

/// Execution report returned by [`evaluate_checked_transfer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferEvalResult {
    pub outcome: TransferEvalOutcome,
    pub vm_fuel_used: usize,
    pub remaining_fuel: usize,
    pub backedges: usize,
}

/// A node result in the exact scalar domain: Int32/Boolean word or raw double
/// bits. Kept separate so the reference evaluator never reinterprets bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Produced {
    Int(i32),
    Double(u64),
}

/// Exact numeric read for a mixed operand: Int32 widens losslessly to `f64`,
/// Double is reinterpreted from its stored bits. Boolean/Void are not mixed
/// numbers and read as NaN (the DFG reference does the same for `as_number`).
fn read_transfer_number(rep: &TransferRep, values: &[i32], doubles: &[u64], idx: usize) -> f64 {
    match rep {
        TransferRep::Int32 => values[idx] as f64,
        TransferRep::Double => f64::from_bits(doubles[idx]),
        TransferRep::Boolean | TransferRep::Void => f64::NAN,
    }
}

/// Canonicalize a double result exactly like `EvalValue::from_js_number` and
/// return the raw bits. Integral results in `i32` range become Int32-valued
/// doubles, so a later `from_js_number` re-normalizes them identically.
fn js_number_bits(x: f64) -> u64 {
    match EvalValue::from_js_number(x) {
        EvalValue::Int32(v) => (v as f64).to_bits(),
        EvalValue::Double(bits) => bits,
        _ => x.to_bits(),
    }
}

/// Execute a [`CheckedFtlTransfer`] directly using only its lowered nodes,
/// edges, fuel charge points, and exit descriptors (exact behavioral model of
/// the native FTL x86-64 boundary).
#[must_use]
pub fn evaluate_checked_transfer(
    transfer: &CheckedFtlTransfer,
    osr_pc: Option<usize>,
    entry_locals: &[EvalValue],
    args: &[EvalValue],
    fuel_budget: usize,
) -> TransferEvalResult {
    // 1. Entry argument Int32 guards (no fuel consumed on guard failure).
    if args.len() < transfer.num_parameters {
        return TransferEvalResult {
            outcome: TransferEvalOutcome::GuardFailed {
                param_index: args.len(),
            },
            vm_fuel_used: 0,
            remaining_fuel: fuel_budget,
            backedges: 0,
        };
    }
    let mut param_i32s = [0i32; MAX_TRANSFER_GPRS];
    for (idx, val) in args.iter().take(transfer.num_parameters).enumerate() {
        let EvalValue::Int32(v) = val else {
            return TransferEvalResult {
                outcome: TransferEvalOutcome::GuardFailed { param_index: idx },
                vm_fuel_used: 0,
                remaining_fuel: fuel_budget,
                backedges: 0,
            };
        };
        param_i32s[idx] = *v;
    }

    let mut values: Vec<i32> = vec![0; transfer.nodes.len()];
    let mut doubles: Vec<u64> = vec![0; transfer.nodes.len()];
    let mut phi_regs: [i32; MAX_TRANSFER_GPRS] = [0; MAX_TRANSFER_GPRS];
    let mut phi_double_regs: [u64; MAX_TRANSFER_GPRS] = [0; MAX_TRANSFER_GPRS];
    let mut remaining = fuel_budget;
    let mut backedges = 0usize;

    // 2. Select start block (entry block 0 or OSR loop-hint block).
    let (mut cur_block, skip_first_hint) = match osr_pc {
        None => (0usize, false),
        Some(pc) => {
            let Some((b_idx, blk)) = transfer
                .blocks
                .iter()
                .enumerate()
                .find(|(_, b)| b.loop_hint_pc == Some(pc))
            else {
                return TransferEvalResult {
                    outcome: TransferEvalOutcome::GuardFailed { param_index: 0 },
                    vm_fuel_used: 0,
                    remaining_fuel: fuel_budget,
                    backedges: 0,
                };
            };
            if entry_locals.len() != transfer.num_locals {
                return TransferEvalResult {
                    outcome: TransferEvalOutcome::GuardFailed { param_index: 0 },
                    vm_fuel_used: 0,
                    remaining_fuel: fuel_budget,
                    backedges: 0,
                };
            }
            for (slot, head_node) in blk.head_locals.iter().enumerate() {
                let Some(n_idx) = *head_node else {
                    continue;
                };
                match (&transfer.nodes[n_idx].rep, &entry_locals[slot]) {
                    (TransferRep::Int32, EvalValue::Int32(v)) => {
                        values[n_idx] = *v;
                        if let TransferOp::Phi { reg_index, .. } = transfer.nodes[n_idx].op {
                            phi_regs[reg_index as usize] = *v;
                        }
                    }
                    (TransferRep::Boolean, EvalValue::Boolean(b)) => {
                        let raw = i32::from(*b);
                        values[n_idx] = raw;
                        if let TransferOp::Phi { reg_index, .. } = transfer.nodes[n_idx].op {
                            phi_regs[reg_index as usize] = raw;
                        }
                    }
                    // Checked Int32-to-Double widening: an Int32 local imports
                    // exactly; a Double local must already be numeric.
                    (TransferRep::Double, EvalValue::Int32(v)) => {
                        let bits = (*v as f64).to_bits();
                        doubles[n_idx] = bits;
                        if let TransferOp::Phi { reg_index, .. } = transfer.nodes[n_idx].op {
                            phi_double_regs[reg_index as usize] = bits;
                        }
                    }
                    (TransferRep::Double, EvalValue::Double(bits)) => {
                        doubles[n_idx] = *bits;
                        if let TransferOp::Phi { reg_index, .. } = transfer.nodes[n_idx].op {
                            phi_double_regs[reg_index as usize] = *bits;
                        }
                    }
                    _ => {
                        return TransferEvalResult {
                            outcome: TransferEvalOutcome::GuardFailed { param_index: 0 },
                            vm_fuel_used: 0,
                            remaining_fuel: fuel_budget,
                            backedges: 0,
                        };
                    }
                }
            }
            // Seed any dominating constants / arguments in entry block 0.
            for n_idx in transfer.blocks[0].nodes.clone() {
                match transfer.nodes[n_idx].op {
                    TransferOp::GetArgument { param_index } => {
                        values[n_idx] = param_i32s[param_index as usize];
                    }
                    TransferOp::ConstInt32(v) => values[n_idx] = v,
                    TransferOp::ConstBool(b) => values[n_idx] = i32::from(b),
                    TransferOp::ConstDouble(bits) => doubles[n_idx] = bits,
                    _ => {}
                }
            }
            (b_idx, true)
        }
    };

    // Index exits by transfer node index for O(1) side-exit lookup.
    let mut exit_by_node: BTreeMap<usize, usize> = BTreeMap::new();
    for (e_idx, ex) in transfer.exits.iter().enumerate() {
        exit_by_node.insert(ex.node, e_idx);
    }

    let mut is_osr_first_block = skip_first_hint;

    loop {
        let blk = &transfer.blocks[cur_block];
        let mut next_block: Option<usize> = None;

        for n_idx in blk.nodes.clone() {
            let node = &transfer.nodes[n_idx];

            // Charge exact VM fuel steps before executing the node.
            for &step in &node.charges {
                if is_osr_first_block && !step.consumes && Some(step.pc as usize) == osr_pc {
                    // The interpreter already observed this entry `op_loop_hint`.
                    is_osr_first_block = false;
                    continue;
                }
                if step.consumes {
                    let Some(next_rem) = remaining.checked_sub(1) else {
                        return TransferEvalResult {
                            outcome: TransferEvalOutcome::BudgetExceeded {
                                pc: step.pc as usize,
                            },
                            vm_fuel_used: fuel_budget - remaining,
                            remaining_fuel: 0,
                            backedges,
                        };
                    };
                    remaining = next_rem;
                } else if remaining == 0 {
                    return TransferEvalResult {
                        outcome: TransferEvalOutcome::BudgetExceeded {
                            pc: step.pc as usize,
                        },
                        vm_fuel_used: fuel_budget,
                        remaining_fuel: 0,
                        backedges,
                    };
                }
            }

            let make_side_exit = |kind: ExitKind, rem_after_charge: usize| -> TransferEvalResult {
                // Mirror native `x86.rs`: refund 1 instruction so interpreter
                // re-executes the failing bytecode instruction once.
                let refunded = rem_after_charge.saturating_add(1).min(fuel_budget);
                let exit_index = exit_by_node.get(&n_idx).copied().unwrap_or(0);
                let recovered_locals = transfer
                    .exits
                    .get(exit_index)
                    .map(|ex| {
                        ex.live_locals
                            .iter()
                            .enumerate()
                            .filter_map(|(slot, opt_n)| {
                                let src = (*opt_n)?;
                                let val = match transfer.nodes[src].rep {
                                    TransferRep::Int32 => EvalValue::Int32(values[src]),
                                    TransferRep::Double => {
                                        EvalValue::from_js_number(f64::from_bits(doubles[src]))
                                    }
                                    TransferRep::Boolean => EvalValue::Boolean(values[src] != 0),
                                    TransferRep::Void => return None,
                                };
                                Some((slot as u32, val))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                TransferEvalResult {
                    outcome: TransferEvalOutcome::SideExit {
                        exit_index,
                        pc: node.origin.for_exit.0,
                        kind,
                        dfg_node: node.dfg_node,
                        recovered_locals,
                    },
                    vm_fuel_used: fuel_budget - refunded,
                    remaining_fuel: refunded,
                    backedges,
                }
            };

            let produced: Option<Produced> = match node.op {
                TransferOp::GetArgument { param_index } => {
                    Some(Produced::Int(param_i32s[param_index as usize]))
                }
                TransferOp::ConstInt32(v) => Some(Produced::Int(v)),
                TransferOp::ConstDouble(bits) => Some(Produced::Double(bits)),
                TransferOp::ConstBool(b) => Some(Produced::Int(i32::from(b))),
                TransferOp::Phi { reg_index, .. } => Some(match node.rep {
                    TransferRep::Double => Produced::Double(phi_double_regs[reg_index as usize]),
                    _ => Produced::Int(phi_regs[reg_index as usize]),
                }),
                TransferOp::CopyLocal(src) => Some(match node.rep {
                    TransferRep::Double => Produced::Double(doubles[src]),
                    _ => Produced::Int(values[src]),
                }),
                TransferOp::DoubleAdd(l, r) => {
                    let a = read_transfer_number(&transfer.nodes[l].rep, &values, &doubles, l);
                    let b = read_transfer_number(&transfer.nodes[r].rep, &values, &doubles, r);
                    Some(Produced::Double(js_number_bits(a + b)))
                }
                TransferOp::DoubleSub(l, r) => {
                    let a = read_transfer_number(&transfer.nodes[l].rep, &values, &doubles, l);
                    let b = read_transfer_number(&transfer.nodes[r].rep, &values, &doubles, r);
                    Some(Produced::Double(js_number_bits(a - b)))
                }
                TransferOp::DoubleMul(l, r) => {
                    let a = read_transfer_number(&transfer.nodes[l].rep, &values, &doubles, l);
                    let b = read_transfer_number(&transfer.nodes[r].rep, &values, &doubles, r);
                    Some(Produced::Double(js_number_bits(a * b)))
                }
                TransferOp::DoubleDiv(l, r) => {
                    let a = read_transfer_number(&transfer.nodes[l].rep, &values, &doubles, l);
                    let b = read_transfer_number(&transfer.nodes[r].rep, &values, &doubles, r);
                    Some(Produced::Double(js_number_bits(a / b)))
                }
                TransferOp::DoubleMod(l, r) => {
                    let a = read_transfer_number(&transfer.nodes[l].rep, &values, &doubles, l);
                    let b = read_transfer_number(&transfer.nodes[r].rep, &values, &doubles, r);
                    Some(Produced::Double(js_number_bits(a % b)))
                }
                TransferOp::DoubleNegate(v) => {
                    let a = read_transfer_number(&transfer.nodes[v].rep, &values, &doubles, v);
                    Some(Produced::Double(js_number_bits(-a)))
                }
                TransferOp::CheckedAdd(l, r) => match values[l].checked_add(values[r]) {
                    Some(v) => Some(Produced::Int(v)),
                    None => return make_side_exit(ExitKind::Overflow, remaining),
                },
                TransferOp::CheckedSub(l, r) => match values[l].checked_sub(values[r]) {
                    Some(v) => Some(Produced::Int(v)),
                    None => return make_side_exit(ExitKind::Overflow, remaining),
                },
                TransferOp::CheckedMul {
                    lhs,
                    rhs,
                    check_neg_zero,
                } => {
                    let (a, b) = (values[lhs], values[rhs]);
                    let Some(prod) = a.checked_mul(b) else {
                        return make_side_exit(ExitKind::Overflow, remaining);
                    };
                    if check_neg_zero && prod == 0 && (a < 0 || b < 0) {
                        return make_side_exit(ExitKind::NegativeZero, remaining);
                    }
                    Some(Produced::Int(prod))
                }
                TransferOp::CheckedNegate {
                    value,
                    check_neg_zero,
                } => {
                    let a = values[value];
                    if check_neg_zero && a == 0 {
                        return make_side_exit(ExitKind::NegativeZero, remaining);
                    }
                    match a.checked_neg() {
                        Some(v) => Some(Produced::Int(v)),
                        None => return make_side_exit(ExitKind::Overflow, remaining),
                    }
                }
                TransferOp::CheckedDiv {
                    lhs,
                    rhs,
                    check_neg_zero,
                } => {
                    let (a, b) = (values[lhs], values[rhs]);
                    if b == 0 || (a == i32::MIN && b == -1) || a % b != 0 {
                        return make_side_exit(ExitKind::Overflow, remaining);
                    }
                    let q = a / b;
                    if check_neg_zero && q == 0 && b < 0 {
                        return make_side_exit(ExitKind::NegativeZero, remaining);
                    }
                    Some(Produced::Int(q))
                }
                TransferOp::CheckedMod {
                    lhs,
                    rhs,
                    check_neg_zero,
                } => {
                    let (a, b) = (values[lhs], values[rhs]);
                    if b == 0 {
                        return make_side_exit(ExitKind::Overflow, remaining);
                    }
                    let rem = if a == i32::MIN && b == -1 { 0 } else { a % b };
                    if check_neg_zero && rem == 0 && a < 0 {
                        return make_side_exit(ExitKind::NegativeZero, remaining);
                    }
                    Some(Produced::Int(rem))
                }
                TransferOp::UInt32ToNumber(v) => {
                    let a = values[v];
                    if a < 0 {
                        return make_side_exit(ExitKind::Overflow, remaining);
                    }
                    Some(Produced::Int(a))
                }
                TransferOp::BitNot(v) => Some(Produced::Int(!values[v])),
                TransferOp::Bitwise(op, l, r) => Some(Produced::Int(match op {
                    BitOp::And => values[l] & values[r],
                    BitOp::Or => values[l] | values[r],
                    BitOp::Xor => values[l] ^ values[r],
                })),
                TransferOp::Shift(op, l, r) => {
                    let s = (values[r] as u32) & 0x1f;
                    Some(Produced::Int(match op {
                        ShiftOp::LShift => values[l].wrapping_shl(s),
                        ShiftOp::RShift => values[l].wrapping_shr(s),
                        ShiftOp::URShift => ((values[l] as u32).wrapping_shr(s)) as i32,
                    }))
                }
                TransferOp::LogicalNot(v) => {
                    let truthy = match transfer.nodes[v].rep {
                        TransferRep::Double => {
                            let d = f64::from_bits(doubles[v]);
                            d != 0.0 && !d.is_nan()
                        }
                        _ => values[v] != 0,
                    };
                    Some(Produced::Int(i32::from(!truthy)))
                }
                TransferOp::CompareRel(rel, l, r) => {
                    let a = read_transfer_number(&transfer.nodes[l].rep, &values, &doubles, l);
                    let b = read_transfer_number(&transfer.nodes[r].rep, &values, &doubles, r);
                    let res = match rel {
                        RelOp::Less => a < b,
                        RelOp::LessEq => a <= b,
                        RelOp::Greater => a > b,
                        RelOp::GreaterEq => a >= b,
                    };
                    Some(Produced::Int(i32::from(res)))
                }
                TransferOp::CompareStrictEq(l, r) | TransferOp::CompareEq(l, r) => {
                    let lr = transfer.nodes[l].rep;
                    let rr = transfer.nodes[r].rep;
                    let equal =
                        if lr == rr && matches!(lr, TransferRep::Boolean | TransferRep::Int32) {
                            values[l] == values[r]
                        } else {
                            let a = read_transfer_number(&lr, &values, &doubles, l);
                            let b = read_transfer_number(&rr, &values, &doubles, r);
                            a == b
                        };
                    Some(Produced::Int(i32::from(equal)))
                }
                TransferOp::Jump { target } => {
                    next_block = Some(target);
                    break;
                }
                TransferOp::Branch {
                    condition,
                    taken,
                    not_taken,
                } => {
                    let truthy = match transfer.nodes[condition].rep {
                        TransferRep::Double => {
                            let d = f64::from_bits(doubles[condition]);
                            d != 0.0 && !d.is_nan()
                        }
                        _ => values[condition] != 0,
                    };
                    next_block = Some(if truthy { taken } else { not_taken });
                    break;
                }
                TransferOp::Return(v) => {
                    let retval = match transfer.nodes[v].rep {
                        TransferRep::Int32 => EvalValue::Int32(values[v]),
                        TransferRep::Double => {
                            EvalValue::from_js_number(f64::from_bits(doubles[v]))
                        }
                        TransferRep::Boolean => EvalValue::Boolean(values[v] != 0),
                        TransferRep::Void => EvalValue::Undefined,
                    };
                    return TransferEvalResult {
                        outcome: TransferEvalOutcome::Return(retval),
                        vm_fuel_used: fuel_budget - remaining,
                        remaining_fuel: remaining,
                        backedges,
                    };
                }
            };

            match produced {
                Some(Produced::Int(v)) => values[n_idx] = v,
                Some(Produced::Double(bits)) => doubles[n_idx] = bits,
                None => {}
            }
        }

        let Some(target) = next_block else {
            return TransferEvalResult {
                outcome: TransferEvalOutcome::Return(EvalValue::Undefined),
                vm_fuel_used: fuel_budget - remaining,
                remaining_fuel: remaining,
                backedges,
            };
        };

        if target <= cur_block {
            backedges += 1;
        }
        // Snapshot all parallel edge sources before updating phi registers.
        let mut updates: Vec<(u8, Produced)> = Vec::new();
        for edge in &transfer.edges {
            if edge.from == cur_block && edge.to == target {
                let phi_rep = transfer.nodes[edge.phi].rep;
                let produced = if phi_rep == TransferRep::Double {
                    let bits = match transfer.nodes[edge.value].rep {
                        TransferRep::Int32 => (values[edge.value] as f64).to_bits(),
                        TransferRep::Double => doubles[edge.value],
                        _ => {
                            return TransferEvalResult {
                                outcome: TransferEvalOutcome::GuardFailed { param_index: 0 },
                                vm_fuel_used: 0,
                                remaining_fuel: fuel_budget,
                                backedges,
                            };
                        }
                    };
                    Produced::Double(bits)
                } else {
                    Produced::Int(values[edge.value])
                };
                updates.push((edge.phi_reg, produced));
            }
        }
        for (reg, val) in updates {
            match val {
                Produced::Int(v) => phi_regs[reg as usize] = v,
                Produced::Double(bits) => phi_double_regs[reg as usize] = bits,
            }
        }
        cur_block = target;
        is_osr_first_block = false;
    }
}
