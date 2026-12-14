// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGOSRExit.h,DFGAvailabilityMap.h,
//     DFGNodeOrigin.h,DFGPlan.cpp}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Checked OSR recovery descriptors and explicit invalidation lifecycle for
//! Stage 8 DFG plans.
//!
//! Mirrors `DFGOSRExit.h` and `DFGAvailabilityMap.h` purely in IR metadata:
//! - Every speculative edge (`UseKind != Untyped`), `Check` node, checked
//!   overflow node (`ArithAdd`/`ArithSub`/`ArithMul`/`ArithDiv`/`ArithNegate`/
//!   `UInt32ToNumber` with `CheckOverflow` / `CheckOverflowAndNegativeZero`),
//!   and negative-zero check carries an explicit [`OsrExitDescriptor`] with
//!   its [`NodeOrigin`], [`ExitKind`], [`SpeculationGuardKind`], and
//!   live-register [`ValueRecovery`] map for resuming in the interpreter;
//! - [`validate_osr_table`] verifies that every exit descriptor has
//!   `exit_ok == true`, a valid resume bytecode offset, and live dominating
//!   value-recovery sources;
//! - [`CompiledDfgPlan`] pairs the original and transformed graphs with the
//!   validated OSR table, a frozen snapshot of the block's profile bits, and
//!   an explicit [`CompilationState`] (`Valid` vs `Invalidated`) supporting
//!   profile-drift detection, exit-feedback invalidation, and generation-bumped
//!   recompilation.

use super::arith_mode::{should_check_negative_zero, should_check_overflow};
use super::graph::ConstantValue;
use super::heap::{ArrayMode, CalleeId, DfgProfileData, PrototypeChainId, StructureId};
use super::ir::{
    BlockId, ByteOffset, GraphBudget, IrBuildError, IrOp, NodeId, NodeOrigin, SkippedSite,
    SsaBuildOutcome, SsaGraph, UseKind, VReg, build_ssa_graph_or_skip, build_ssa_graph_with_budget,
};
use super::plan::{DfgPlan, ExitKind, ExitProfile, PlanError, PlanReport};
use super::speculated_type::SpeculatedType;
use crate::baseline::VirtualRegister;
use crate::compiler::BlockView;
use std::collections::BTreeMap;
use std::fmt;

/// The concrete runtime guard that can trigger an OSR exit at a DFG node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpeculationGuardKind {
    /// Edge representation / type speculation check (`UseKind`).
    UseKindCheck { edge: NodeId, expected: UseKind },
    /// Hardware Int32 overflow check (`CheckOverflow` / `CheckOverflowAndNegativeZero`).
    Int32Overflow,
    /// Negative-zero check (`CheckOverflowAndNegativeZero`).
    NegativeZero,
    /// Int32 division exactness / divide-by-zero check (`b == 0 || a % b != 0`).
    Int32DivExactness,
    /// Object hidden-class / prototype-chain watchpoint guard (`CheckStructure`).
    StructureCheck {
        base: NodeId,
        expected: StructureId,
        prototype_chain: Option<PrototypeChainId>,
    },
    /// Dense array indexing-type / shape guard (`CheckArray`).
    ArrayCheck { base: NodeId, expected: ArrayMode },
    /// Dense array index bounds check (`CheckInBounds`).
    BoundsCheck { index: NodeId, length: NodeId },
    /// Dense array hole check (`CheckNotHole` or hole-checking `GetByVal`/`PutByVal`).
    HoleCheck { node: NodeId },
    /// Monomorphic callee identity guard (`CheckFunction`).
    FunctionCheck { callee: NodeId, expected: CalleeId },
    /// Generic effectful site (`GetById`/`PutById`/`GetByVal`/`PutByVal`/`Call`)
    /// that may throw or bail out to the interpreter on unsupported re-entry.
    ExceptionOrReentry { node: NodeId },
}

/// How one live bytecode register is reconstructed on OSR exit (`ValueRecovery`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueRecovery {
    /// Value comes from a live, dominating SSA node.
    NodeValue(NodeId),
    /// Value is a frozen constant.
    Constant(ConstantValue),
    /// Value comes directly from an incoming call-frame argument register.
    Argument(VReg),
}

/// Checked OSR exit descriptor attached to one speculative guard on a node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsrExitDescriptor {
    /// Exiting node ID in the transformed [`SsaGraph`].
    pub node: NodeId,
    /// Block containing `node`.
    pub block: BlockId,
    /// Semantic & resume bytecode origin (`exit_ok` must be true).
    pub origin: NodeOrigin,
    /// Classification of this exit (`Overflow`, `NegativeZero`, `BadType`, `Int52Overflow`).
    pub exit_kind: ExitKind,
    /// Specific guard predicate that triggers this exit.
    pub guard: SpeculationGuardKind,
    /// Live bytecode register recovery map `(VReg, ValueRecovery)` valid right
    /// BEFORE `node` executes at `origin.for_exit`.
    pub live_recovery: Vec<(VReg, ValueRecovery)>,
}

/// Collection of all checked OSR exit descriptors for a transformed [`SsaGraph`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OsrExitTable {
    pub descriptors: Vec<OsrExitDescriptor>,
}

impl OsrExitTable {
    /// Find all OSR exit descriptors attached to `node`.
    #[must_use]
    pub fn descriptors_for(&self, node: NodeId) -> Vec<&OsrExitDescriptor> {
        self.descriptors.iter().filter(|d| d.node == node).collect()
    }

    /// Find the first OSR exit descriptor for `(node, exit_kind)`.
    #[must_use]
    pub fn find(&self, node: NodeId, exit_kind: ExitKind) -> Option<&OsrExitDescriptor> {
        self.descriptors
            .iter()
            .find(|d| d.node == node && d.exit_kind == exit_kind)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.descriptors.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.descriptors.is_empty()
    }
}

/// Validation failure for [`validate_osr_table`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsrValidationError {
    ExitNotAllowed {
        node: NodeId,
        origin: ByteOffset,
    },
    DeadExitingNode {
        node: NodeId,
    },
    WrongBlock {
        node: NodeId,
        recorded: BlockId,
        actual: BlockId,
    },
    DeadRecoveryNode {
        exiting_node: NodeId,
        recovery_node: NodeId,
    },
    RecoveryDominanceViolation {
        exiting_node: NodeId,
        exiting_block: BlockId,
        recovery_node: NodeId,
        recovery_block: BlockId,
    },
    ResumeOffsetOutOfRange {
        node: NodeId,
        for_exit: ByteOffset,
        bytecode_end: usize,
    },
}

impl fmt::Display for OsrValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ExitNotAllowed { node, origin } => write!(
                f,
                "OSR exit on node {} at {} has exit_ok == false",
                node.0, origin.0
            ),
            Self::DeadExitingNode { node } => {
                write!(f, "OSR exit references dead node {}", node.0)
            }
            Self::WrongBlock {
                node,
                recorded,
                actual,
            } => write!(
                f,
                "OSR exit for node {} claims block {} but node is in block {}",
                node.0, recorded.0, actual.0
            ),
            Self::DeadRecoveryNode {
                exiting_node,
                recovery_node,
            } => write!(
                f,
                "OSR exit on node {} recovers dead node {}",
                exiting_node.0, recovery_node.0
            ),
            Self::RecoveryDominanceViolation {
                exiting_node,
                exiting_block,
                recovery_node,
                recovery_block,
            } => write!(
                f,
                "OSR exit on node {} (block {}) recovers non-dominating node {} (block {})",
                exiting_node.0, exiting_block.0, recovery_node.0, recovery_block.0
            ),
            Self::ResumeOffsetOutOfRange {
                node,
                for_exit,
                bytecode_end,
            } => write!(
                f,
                "OSR exit on node {} has for_exit {} beyond bytecode end {}",
                node.0, for_exit.0, bytecode_end
            ),
        }
    }
}

impl std::error::Error for OsrValidationError {}

/// Compute and validate the [`OsrExitTable`] for a transformed [`SsaGraph`].
pub fn build_osr_exit_descriptors(graph: &SsaGraph) -> Result<OsrExitTable, OsrValidationError> {
    let n_blocks = graph.blocks.len();
    let mut table = OsrExitTable::default();
    if n_blocks == 0 {
        return Ok(table);
    }

    // Dominator-tree preorder so each block inherits its immediate dominator's
    // live VReg availability map.
    let mut order = Vec::with_capacity(n_blocks);
    let mut stack = vec![0usize];
    while let Some(b) = stack.pop() {
        order.push(b);
        for &kid in graph.dominators.idom_children(b).iter().rev() {
            stack.push(kid);
        }
    }

    let mut tail_avail: Vec<Option<BTreeMap<i32, (VReg, ValueRecovery)>>> = vec![None; n_blocks];
    for b_idx in order {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let bid = BlockId(b_idx as u32);
        let mut avail: BTreeMap<i32, (VReg, ValueRecovery)> = if b_idx == 0 {
            initial_entry_availability(graph)
        } else {
            let idom = graph.dominators.idom(b_idx);
            tail_avail[idom].clone().unwrap_or_default()
        };

        let mut aliases: Vec<&super::ir::MovAlias> = graph
            .mov_aliases
            .iter()
            .filter(|alias| alias.block == bid)
            .collect();
        aliases.sort_by_key(|alias| alias.offset.0);
        let mut alias_index = 0;
        let mut hoisted_defs: Vec<&super::ir::HoistedVRegDef> = graph
            .hoisted_vreg_defs
            .iter()
            .filter(|hdef| hdef.block == bid)
            .collect();
        hoisted_defs.sort_by_key(|hdef| hdef.offset.0);
        let mut hdef_index = 0;
        for &nid in &graph.blocks[b_idx].nodes {
            let node = graph.node(nid);
            let exit_pos = node.origin.for_exit.0;
            replay_aliases_and_hoisted_defs(
                graph,
                &aliases,
                &mut alias_index,
                &hoisted_defs,
                &mut hdef_index,
                exit_pos,
                &mut avail,
            );
            if !node.alive {
                continue;
            }
            // Capture pre-node availability for OSR exits triggered BEFORE this
            // node commits its definition.
            let mut guards: Vec<(ExitKind, SpeculationGuardKind)> = Vec::new();
            node.op.for_each_edge(|edge| {
                if !matches!(edge.use_kind, UseKind::Untyped | UseKind::KnownInt32) {
                    guards.push((
                        ExitKind::BadType,
                        SpeculationGuardKind::UseKindCheck {
                            edge: edge.node,
                            expected: edge.use_kind,
                        },
                    ));
                }
            });
            if should_check_overflow(node.arith_mode) {
                guards.push((ExitKind::Overflow, SpeculationGuardKind::Int32Overflow));
            }
            if should_check_negative_zero(node.arith_mode) {
                guards.push((ExitKind::NegativeZero, SpeculationGuardKind::NegativeZero));
            }
            if matches!(
                node.op,
                IrOp::ArithDiv(l, r)
                    if matches!(l.use_kind, UseKind::Int32 | UseKind::KnownInt32)
                        && matches!(r.use_kind, UseKind::Int32 | UseKind::KnownInt32)
            ) {
                guards.push((ExitKind::Overflow, SpeculationGuardKind::Int32DivExactness));
            }
            match &node.op {
                IrOp::CheckStructure {
                    base,
                    expected,
                    prototype_chain,
                } => {
                    guards.push((
                        ExitKind::BadCache,
                        SpeculationGuardKind::StructureCheck {
                            base: base.node,
                            expected: *expected,
                            prototype_chain: *prototype_chain,
                        },
                    ));
                }
                IrOp::CheckArray { base, array_mode } => {
                    guards.push((
                        ExitKind::BadIndexingType,
                        SpeculationGuardKind::ArrayCheck {
                            base: base.node,
                            expected: *array_mode,
                        },
                    ));
                }
                IrOp::CheckInBounds { index, length } => {
                    guards.push((
                        ExitKind::OutOfBounds,
                        SpeculationGuardKind::BoundsCheck {
                            index: index.node,
                            length: length.node,
                        },
                    ));
                }
                IrOp::CheckNotHole(_) => {
                    guards.push((
                        ExitKind::Hole,
                        SpeculationGuardKind::HoleCheck { node: nid },
                    ));
                }
                IrOp::CheckFunction { callee, expected } => {
                    guards.push((
                        ExitKind::BadFunction,
                        SpeculationGuardKind::FunctionCheck {
                            callee: callee.node,
                            expected: *expected,
                        },
                    ));
                }
                IrOp::GetByVal { array_mode, .. } | IrOp::PutByVal { array_mode, .. } => {
                    if array_mode.is_dense() && array_mode.is_in_bounds() {
                        if array_mode.hole_check_required {
                            guards.push((
                                ExitKind::Hole,
                                SpeculationGuardKind::HoleCheck { node: nid },
                            ));
                        }
                    } else {
                        guards.push((
                            ExitKind::Exception,
                            SpeculationGuardKind::ExceptionOrReentry { node: nid },
                        ));
                    }
                }
                IrOp::GetById { .. } | IrOp::PutById { .. } | IrOp::Call { .. } => {
                    guards.push((
                        ExitKind::Exception,
                        SpeculationGuardKind::ExceptionOrReentry { node: nid },
                    ));
                }
                _ => {}
            }

            if !guards.is_empty() {
                let live_recovery: Vec<(VReg, ValueRecovery)> = avail.values().copied().collect();
                for (exit_kind, guard) in guards {
                    table.descriptors.push(OsrExitDescriptor {
                        node: nid,
                        block: bid,
                        origin: node.origin,
                        exit_kind,
                        guard,
                        live_recovery: live_recovery.clone(),
                    });
                }
            }

            // Update live VReg availability after node executes.
            if let Some(vreg) = node.def_vreg
                && !matches!(vreg, VirtualRegister::Constant(_))
            {
                let rec = match &node.op {
                    IrOp::JSConstant(cv) => ValueRecovery::Constant(*cv),
                    IrOp::GetArgument { vreg: av } => ValueRecovery::Argument(*av),
                    _ => ValueRecovery::NodeValue(nid),
                };
                avail.insert(vreg.offset(), (vreg, rec));
            }
        }
        replay_aliases_and_hoisted_defs(
            graph,
            &aliases,
            &mut alias_index,
            &hoisted_defs,
            &mut hdef_index,
            usize::MAX,
            &mut avail,
        );
        tail_avail[b_idx] = Some(avail);
    }

    validate_osr_table(graph, &table)?;
    Ok(table)
}

fn initial_entry_availability(graph: &SsaGraph) -> BTreeMap<i32, (VReg, ValueRecovery)> {
    let mut init = BTreeMap::new();
    for l in 0..graph.num_locals {
        let vr = VirtualRegister::Local(l as u32);
        init.insert(
            vr.offset(),
            (vr, ValueRecovery::Constant(ConstantValue::Undefined)),
        );
    }
    let this_vr = VirtualRegister::Argument(5);
    init.insert(
        this_vr.offset(),
        (this_vr, ValueRecovery::Argument(this_vr)),
    );
    for p in 0..graph.num_parameters {
        let vr = VirtualRegister::Argument(6 + p as u32);
        init.insert(vr.offset(), (vr, ValueRecovery::Argument(vr)));
    }
    init
}

/// Compute the live `VReg -> ValueRecovery` availability map valid immediately
/// before `target_block` executes (inherited from its strict dominator chain).
///
/// Used by Loop OSR entry seeding so each dominating SSA node is seeded from
/// the interpreter virtual register that actually holds it at `target_block`
/// entry (including through `op_mov` aliases), rather than from a stale
/// `def_vreg` that was later overwritten.
pub(super) fn availability_at_block_entry(
    graph: &SsaGraph,
    target_block: BlockId,
) -> BTreeMap<i32, (VReg, ValueRecovery)> {
    let mut avail = initial_entry_availability(graph);
    if target_block == BlockId(0) || target_block.index() >= graph.blocks.len() {
        return avail;
    }
    let mut chain = Vec::new();
    let mut cur = graph.dominators.idom(target_block.index());
    while cur < graph.blocks.len() && cur != target_block.index() {
        chain.push(cur);
        if cur == 0 {
            break;
        }
        let next = graph.dominators.idom(cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    chain.reverse();

    for b_idx in chain {
        if !graph.blocks[b_idx].reachable {
            continue;
        }
        let bid = BlockId(b_idx as u32);
        let mut aliases: Vec<&super::ir::MovAlias> = graph
            .mov_aliases
            .iter()
            .filter(|alias| alias.block == bid)
            .collect();
        aliases.sort_by_key(|alias| alias.offset.0);
        let mut alias_index = 0;
        let mut hoisted_defs: Vec<&super::ir::HoistedVRegDef> = graph
            .hoisted_vreg_defs
            .iter()
            .filter(|hdef| hdef.block == bid)
            .collect();
        hoisted_defs.sort_by_key(|hdef| hdef.offset.0);
        let mut hdef_index = 0;
        for &nid in &graph.blocks[b_idx].nodes {
            let node = graph.node(nid);
            replay_aliases_and_hoisted_defs(
                graph,
                &aliases,
                &mut alias_index,
                &hoisted_defs,
                &mut hdef_index,
                node.origin.for_exit.0,
                &mut avail,
            );
            if !node.alive {
                continue;
            }
            if let Some(vreg) = node.def_vreg
                && !matches!(vreg, VirtualRegister::Constant(_))
            {
                let rec = match &node.op {
                    IrOp::JSConstant(cv) => ValueRecovery::Constant(*cv),
                    IrOp::GetArgument { vreg: av } => ValueRecovery::Argument(*av),
                    _ => ValueRecovery::NodeValue(nid),
                };
                avail.insert(vreg.offset(), (vreg, rec));
            }
        }
        replay_aliases_and_hoisted_defs(
            graph,
            &aliases,
            &mut alias_index,
            &hoisted_defs,
            &mut hdef_index,
            usize::MAX,
            &mut avail,
        );
    }
    avail
}

fn replay_aliases_and_hoisted_defs(
    graph: &SsaGraph,
    aliases: &[&super::ir::MovAlias],
    alias_index: &mut usize,
    hoisted_defs: &[&super::ir::HoistedVRegDef],
    hdef_index: &mut usize,
    limit: usize,
    avail: &mut BTreeMap<i32, (VReg, ValueRecovery)>,
) {
    loop {
        let next_alias = aliases
            .get(*alias_index)
            .filter(|a| a.offset.0 < limit)
            .map(|a| a.offset.0);
        let next_hdef = hoisted_defs
            .get(*hdef_index)
            .filter(|h| h.offset.0 < limit)
            .map(|h| h.offset.0);
        let pick_alias = match (next_alias, next_hdef) {
            (None, None) => break,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (Some(a), Some(h)) => a < h,
        };
        if pick_alias {
            let alias = aliases[*alias_index];
            *alias_index += 1;
            if let Some(&(_, recovery)) = avail.get(&alias.src.offset()) {
                avail.insert(alias.dst.offset(), (alias.dst, recovery));
            }
        } else {
            let hdef = hoisted_defs[*hdef_index];
            *hdef_index += 1;
            if let Some(rec) = recovery_for_hoisted_node(graph, hdef.node) {
                avail.insert(hdef.vreg.offset(), (hdef.vreg, rec));
            }
        }
    }
}

fn recovery_for_hoisted_node(graph: &SsaGraph, mut nid: NodeId) -> Option<ValueRecovery> {
    for _ in 0..16 {
        let node = graph.node(nid);
        if !node.alive {
            return None;
        }
        match &node.op {
            IrOp::Identity(edge) => nid = edge.node,
            IrOp::JSConstant(cv) => return Some(ValueRecovery::Constant(*cv)),
            IrOp::GetArgument { vreg } => return Some(ValueRecovery::Argument(*vreg)),
            _ => return Some(ValueRecovery::NodeValue(nid)),
        }
    }
    None
}

/// Validate every [`OsrExitDescriptor`] in `table` against `graph`.
pub fn validate_osr_table(
    graph: &SsaGraph,
    table: &OsrExitTable,
) -> Result<(), OsrValidationError> {
    let bytecode_end = graph
        .blocks
        .iter()
        .map(|b| b.bytecode_range.end)
        .max()
        .unwrap_or(0);
    // Precompute (block, position) for every alive node in reachable blocks.
    let mut placement: Vec<Option<(BlockId, usize)>> = vec![None; graph.nodes.len()];
    for b in &graph.blocks {
        if !b.reachable {
            continue;
        }
        for (pos, &nid) in b.nodes.iter().enumerate() {
            if nid.index() < placement.len() && graph.nodes[nid.index()].alive {
                placement[nid.index()] = Some((b.id, pos));
            }
        }
    }

    for desc in &table.descriptors {
        if !desc.origin.exit_ok {
            return Err(OsrValidationError::ExitNotAllowed {
                node: desc.node,
                origin: desc.origin.for_exit,
            });
        }
        if bytecode_end > 0 && desc.origin.for_exit.0 >= bytecode_end {
            return Err(OsrValidationError::ResumeOffsetOutOfRange {
                node: desc.node,
                for_exit: desc.origin.for_exit,
                bytecode_end,
            });
        }
        let Some((actual_block, exit_pos)) = placement.get(desc.node.index()).copied().flatten()
        else {
            return Err(OsrValidationError::DeadExitingNode { node: desc.node });
        };
        if actual_block != desc.block {
            return Err(OsrValidationError::WrongBlock {
                node: desc.node,
                recorded: desc.block,
                actual: actual_block,
            });
        }
        for &(_, rec) in &desc.live_recovery {
            if let ValueRecovery::NodeValue(rid) = rec {
                let Some((rec_block, rec_pos)) = placement.get(rid.index()).copied().flatten()
                else {
                    return Err(OsrValidationError::DeadRecoveryNode {
                        exiting_node: desc.node,
                        recovery_node: rid,
                    });
                };
                if rec_block == actual_block {
                    if rec_pos >= exit_pos {
                        return Err(OsrValidationError::RecoveryDominanceViolation {
                            exiting_node: desc.node,
                            exiting_block: actual_block,
                            recovery_node: rid,
                            recovery_block: rec_block,
                        });
                    }
                } else if !graph
                    .dominators
                    .dominates(rec_block.index(), actual_block.index())
                {
                    return Err(OsrValidationError::RecoveryDominanceViolation {
                        exiting_node: desc.node,
                        exiting_block: actual_block,
                        recovery_node: rid,
                        recovery_block: rec_block,
                    });
                }
            }
        }
    }
    Ok(())
}

/// Explicit reason why a [`CompiledDfgPlan`] became invalidated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidationReason {
    /// A speculative OSR exit fired during execution.
    OsrExitObserved { origin: ByteOffset, kind: ExitKind },
    /// A live `BinaryArithProfile` slot observed new operand/result bits since compile time.
    ProfileDrift {
        site_offset: ByteOffset,
        old_bits: u16,
        new_bits: u16,
    },
    /// Compilation generation no longer matches the owning block's active generation.
    GenerationMismatch { expected: u64, actual: u64 },
    /// Explicit watchpoint / assumption invalidation.
    WatchpointFired { label: &'static str },
    /// A cached object structure transitioned on a property write/addition.
    StructureTransition {
        structure: StructureId,
        property: String,
    },
    /// A prototype-chain watchpoint was invalidated by mutating a prototype object.
    PrototypeChainMutated { chain: PrototypeChainId },
    /// An array indexing mode transitioned (e.g. Int32 -> Double/Contiguous/Generic).
    ArrayModeTransition {
        site_offset: ByteOffset,
        from: ArrayMode,
        to: ArrayMode,
    },
    /// A monomorphic call site observed a different callee target.
    CallTargetChanged {
        site_offset: ByteOffset,
        expected: CalleeId,
    },
}

/// Lifecycle state of a [`CompiledDfgPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompilationState {
    Valid {
        generation: u64,
    },
    Invalidated {
        generation: u64,
        reasons: Vec<InvalidationReason>,
    },
}

/// Error from compiling a [`CompiledDfgPlan`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanCompileError {
    Build(IrBuildError),
    Plan(PlanError),
    Osr(OsrValidationError),
}

impl fmt::Display for PlanCompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(e) => write!(f, "build: {e}"),
            Self::Plan(e) => write!(f, "plan: {e}"),
            Self::Osr(e) => write!(f, "osr: {e}"),
        }
    }
}

impl std::error::Error for PlanCompileError {}

/// Outcome of non-failing compilation that reports unsupported sites explicitly.
#[derive(Debug, Clone)]
pub enum CompileOutcome {
    Compiled(Box<CompiledDfgPlan>),
    Skipped {
        skipped_site: SkippedSite,
        error: PlanCompileError,
    },
}

/// End-to-end Stage 8 DFG analysis artifact: original parsed SSA graph,
/// transformed post-`DFGPlan` SSA graph, validated OSR exit recovery table,
/// profile snapshot, and explicit invalidation/recompilation state.
#[derive(Debug, Clone)]
pub struct CompiledDfgPlan {
    pub original_graph: SsaGraph,
    pub transformed_graph: SsaGraph,
    pub report: PlanReport,
    pub osr_table: OsrExitTable,
    pub exit_profile: ExitProfile,
    pub profiles: DfgProfileData,
    pub profile_snapshot: Vec<(usize, u16)>,
    pub state: CompilationState,
    pub generation: u64,
}

impl CompiledDfgPlan {
    /// Compile a `BlockView` through `build_ssa_graph` -> `DfgPlan::run` ->
    /// `build_osr_exit_descriptors` at generation `1` without inline-cache profiles.
    pub fn compile(
        block: &BlockView<'_>,
        exit_profile: ExitProfile,
        argument_predictions: BTreeMap<i32, SpeculatedType>,
        budget: GraphBudget,
    ) -> Result<Self, PlanCompileError> {
        Self::compile_generation(
            block,
            DfgProfileData::empty(),
            exit_profile,
            argument_predictions,
            budget,
            1,
        )
    }

    /// Compile a `BlockView` with explicit property, array, and call inline-cache profiles.
    pub fn compile_with_profiles(
        block: &BlockView<'_>,
        profiles: DfgProfileData,
        exit_profile: ExitProfile,
        argument_predictions: BTreeMap<i32, SpeculatedType>,
        budget: GraphBudget,
    ) -> Result<Self, PlanCompileError> {
        Self::compile_generation(
            block,
            profiles,
            exit_profile,
            argument_predictions,
            budget,
            1,
        )
    }

    /// Compile or explicitly report a [`SkippedSite`] when the block contains
    /// unsupported bytecodes or exceeds budgets.
    #[must_use]
    pub fn compile_or_skip(
        block: &BlockView<'_>,
        exit_profile: ExitProfile,
        argument_predictions: BTreeMap<i32, SpeculatedType>,
        budget: GraphBudget,
    ) -> CompileOutcome {
        Self::compile_or_skip_with_profiles(
            block,
            DfgProfileData::empty(),
            exit_profile,
            argument_predictions,
            budget,
        )
    }

    /// Compile with explicit inline-cache profiles or report a [`SkippedSite`].
    #[must_use]
    pub fn compile_or_skip_with_profiles(
        block: &BlockView<'_>,
        profiles: DfgProfileData,
        exit_profile: ExitProfile,
        argument_predictions: BTreeMap<i32, SpeculatedType>,
        budget: GraphBudget,
    ) -> CompileOutcome {
        match build_ssa_graph_or_skip(block, budget) {
            SsaBuildOutcome::Skipped {
                skipped_site,
                error,
            } => CompileOutcome::Skipped {
                skipped_site,
                error: PlanCompileError::Build(error),
            },
            SsaBuildOutcome::Built(original) => {
                let mut transformed = (*original).clone();
                let plan = DfgPlan {
                    exit_profile: exit_profile.clone(),
                    profiles: profiles.clone(),
                    argument_predictions,
                    validate_each_phase: true,
                };
                let report = match plan.run(&mut transformed) {
                    Ok(r) => r,
                    Err(e) => {
                        return CompileOutcome::Skipped {
                            skipped_site: SkippedSite {
                                offset: ByteOffset(0),
                                opcode: "<plan>",
                                block: None,
                                reason: super::ir::SkipReason::Invalidated {
                                    detail: e.to_string(),
                                },
                            },
                            error: PlanCompileError::Plan(e),
                        };
                    }
                };
                let osr_table = match build_osr_exit_descriptors(&transformed) {
                    Ok(t) => t,
                    Err(e) => {
                        return CompileOutcome::Skipped {
                            skipped_site: SkippedSite {
                                offset: ByteOffset(0),
                                opcode: "<osr>",
                                block: None,
                                reason: super::ir::SkipReason::Invalidated {
                                    detail: e.to_string(),
                                },
                            },
                            error: PlanCompileError::Osr(e),
                        };
                    }
                };
                let profile_snapshot = block
                    .arithmetic_profiles()
                    .iter()
                    .map(|p| (p.offset(), p.bits()))
                    .collect();
                CompileOutcome::Compiled(Box::new(Self {
                    original_graph: *original,
                    transformed_graph: transformed,
                    report,
                    osr_table,
                    exit_profile,
                    profiles,
                    profile_snapshot,
                    state: CompilationState::Valid { generation: 1 },
                    generation: 1,
                }))
            }
        }
    }

    fn compile_generation(
        block: &BlockView<'_>,
        profiles: DfgProfileData,
        exit_profile: ExitProfile,
        argument_predictions: BTreeMap<i32, SpeculatedType>,
        budget: GraphBudget,
        generation: u64,
    ) -> Result<Self, PlanCompileError> {
        let original_graph =
            build_ssa_graph_with_budget(block, budget).map_err(PlanCompileError::Build)?;
        let mut transformed_graph = original_graph.clone();
        let plan = DfgPlan {
            exit_profile: exit_profile.clone(),
            profiles: profiles.clone(),
            argument_predictions,
            validate_each_phase: true,
        };
        let report = plan
            .run(&mut transformed_graph)
            .map_err(PlanCompileError::Plan)?;
        let osr_table =
            build_osr_exit_descriptors(&transformed_graph).map_err(PlanCompileError::Osr)?;
        let profile_snapshot = block
            .arithmetic_profiles()
            .iter()
            .map(|p| (p.offset(), p.bits()))
            .collect();
        Ok(Self {
            original_graph,
            transformed_graph,
            report,
            osr_table,
            exit_profile,
            profiles,
            profile_snapshot,
            state: CompilationState::Valid { generation },
            generation,
        })
    }

    /// Whether this compilation artifact is still valid.
    #[must_use]
    pub const fn is_valid(&self) -> bool {
        matches!(self.state, CompilationState::Valid { .. })
    }

    /// Explicitly invalidate this plan with `reason`. When `reason` is
    /// [`InvalidationReason::OsrExitObserved`], the exit site is also recorded
    /// in `exit_profile` so [`Self::recompile`] drops the failing speculation.
    pub fn invalidate(&mut self, reason: InvalidationReason) {
        if let InvalidationReason::OsrExitObserved { origin, kind } = reason {
            self.exit_profile.record(origin, kind);
        }
        match &mut self.state {
            CompilationState::Valid { generation } => {
                self.state = CompilationState::Invalidated {
                    generation: *generation,
                    reasons: vec![reason],
                };
            }
            CompilationState::Invalidated { reasons, .. } => {
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            }
        }
    }

    /// Check whether any live `BinaryArithProfile` slot on `block` has drifted
    /// from the snapshot taken at compile time; if so, invalidate this plan.
    pub fn check_profile_drift(&mut self, block: &BlockView<'_>) -> bool {
        let drifts: Vec<InvalidationReason> = self
            .profile_snapshot
            .iter()
            .zip(block.arithmetic_profiles().iter())
            .filter_map(|(&(site_offset, old_bits), live)| {
                let new_bits = live.bits();
                (new_bits != old_bits).then_some(InvalidationReason::ProfileDrift {
                    site_offset: ByteOffset(site_offset),
                    old_bits,
                    new_bits,
                })
            })
            .collect();
        let drifted = !drifts.is_empty();
        for reason in drifts {
            self.invalidate(reason);
        }
        drifted
    }

    /// Invalidate this plan if any structure/prototype guard depends on `chain`,
    /// recording `BadCache` on all dependent origins so recompilation drops the
    /// stale prototype specialization.
    pub fn invalidate_prototype_chain(&mut self, chain: PrototypeChainId) -> bool {
        let dependent_origins: Vec<ByteOffset> = self
            .osr_table
            .descriptors
            .iter()
            .filter_map(|d| match d.guard {
                SpeculationGuardKind::StructureCheck {
                    prototype_chain: Some(c),
                    ..
                } if c == chain => Some(d.origin.semantic),
                _ => None,
            })
            .collect();
        if dependent_origins.is_empty() {
            return false;
        }
        for origin in dependent_origins {
            self.exit_profile.record(origin, ExitKind::BadCache);
        }
        self.invalidate(InvalidationReason::PrototypeChainMutated { chain });
        true
    }

    /// Invalidate this plan if any `CheckStructure` / `GetByOffset` / `PutByOffset`
    /// node depends on `structure`, recording `BadCache` on dependent origins so
    /// recompilation falls back cleanly.
    pub fn invalidate_structure(&mut self, structure: StructureId, property: &str) -> bool {
        let dependent_origins: Vec<ByteOffset> = self
            .transformed_graph
            .nodes
            .iter()
            .filter_map(|n| {
                if !n.alive {
                    return None;
                }
                match &n.op {
                    IrOp::CheckStructure { expected, .. } if *expected == structure => {
                        Some(n.origin.semantic)
                    }
                    IrOp::GetByOffset {
                        structure: s,
                        prototype_holder,
                        ..
                    } if *s == structure || *prototype_holder == Some(structure) => {
                        Some(n.origin.semantic)
                    }
                    IrOp::PutByOffset { structure: s, .. } if *s == structure => {
                        Some(n.origin.semantic)
                    }
                    _ => None,
                }
            })
            .collect();
        if dependent_origins.is_empty() {
            return false;
        }
        for origin in dependent_origins {
            self.exit_profile.record(origin, ExitKind::BadCache);
        }
        self.invalidate(InvalidationReason::StructureTransition {
            structure,
            property: property.to_owned(),
        });
        true
    }

    /// Recompile into the next generation (`self.generation + 1`) carrying the
    /// accumulated [`ExitProfile`] and [`DfgProfileData`] forward so previously
    /// failing speculations are relaxed.
    pub fn recompile(
        &self,
        block: &BlockView<'_>,
        argument_predictions: BTreeMap<i32, SpeculatedType>,
    ) -> Result<Self, PlanCompileError> {
        Self::compile_generation(
            block,
            self.profiles.clone(),
            self.exit_profile.clone(),
            argument_predictions,
            self.original_graph.budget,
            self.generation.saturating_add(1),
        )
    }

    /// Recompile into the next generation with updated inline-cache profiles.
    pub fn recompile_with_profiles(
        &self,
        block: &BlockView<'_>,
        profiles: DfgProfileData,
        argument_predictions: BTreeMap<i32, SpeculatedType>,
    ) -> Result<Self, PlanCompileError> {
        Self::compile_generation(
            block,
            profiles,
            self.exit_profile.clone(),
            argument_predictions,
            self.original_graph.budget,
            self.generation.saturating_add(1),
        )
    }
}
