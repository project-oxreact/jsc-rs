// SPDX-License-Identifier: BSD-3-Clause
//! Checked adapter from optimized Stage 8 DFG integer loops
//! ([`CheckedFtlTransfer`]) directly into the existing opt-in FTL B3/x86-64
//! native boundary.
//!
//! # Provenance & Safety Contract
//! - Consumes `CheckedFtlTransfer` directly (derived from the optimized
//!   `CompiledDfgPlan::transformed_graph` and verified against `OsrExitTable`).
//!   It never takes a `Script` or `BlockView` and never reparses bytecode.
//! - Re-verifies `transfer.verify_invariants()` before building `ftl::Source`,
//!   attaches the exact `TransferStep` fuel charges onto the first B3 value of
//!   each transfer node, cross-checks `Lowered`'s side-exit local maps against
//!   `transfer.exits`, and proves OSR-entry slot initialization directly over
//!   the lowered `Procedure` before enabling `run_osr` for any loop header.
//! - If any check fails or the host platform does not support native x86-64
//!   code emission, compilation refuses cleanly and the caller retains explicit
//!   interpreter fallback.

use super::{
    ACTIVE, Block, CodeOrigin, Completion, FIRST, Flow, Incoming, K, Lowered, NativeError,
    NativeFunction, Node, Reason, Rep, Scalar, Source, Vr, b3, lower,
    native::{Checked, Step},
};
use crate::baseline::ftl_x86::Image;
use crate::dfg::{
    CheckedFtlTransfer, CompiledTransferCode, DfgEntry, DfgFrame, ExitKind, LooseEqKind, NodeId,
    StrictEqKind, TransferCompiler, TransferOp, TransferRefusal, TransferRep, TransferRun,
};
use crate::interpreter::RuntimeValue;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;

/// Observable counters for [`FtlNativeTransferCompiler`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NativeTransferStats {
    pub compilations: usize,
    pub refusals: usize,
    pub total_code_bytes: usize,
    pub native_entries: usize,
    pub native_backedges: usize,
    pub native_osr_entries: usize,
    pub native_guard_exits: usize,
    pub native_side_exits: usize,
    pub native_budget_exits: usize,
    pub native_osr_fallbacks: usize,
}

/// Native x86-64 image compiled directly from a verified [`CheckedFtlTransfer`],
/// carrying provenance back to DFG [`NodeId`]s and the mathematically proven
/// set of Loop OSR entry offsets.
pub struct CompiledNativeTransfer {
    native: NativeFunction,
    transfer_node_by_source: Vec<Option<usize>>,
    dfg_node_by_transfer: Vec<NodeId>,
    osr_safe_pcs: BTreeSet<usize>,
}

impl CompiledNativeTransfer {
    /// Underlying sealed native FTL function.
    #[must_use]
    pub fn native(&self) -> &NativeFunction {
        &self.native
    }

    /// Lowered B3 procedure and exit metadata produced from the DFG transfer.
    #[must_use]
    pub fn lowered(&self) -> &Lowered {
        self.native.lowered()
    }

    /// Size of the sealed executable machine code buffer in bytes.
    #[must_use]
    pub fn code_size(&self) -> usize {
        self.native.code_size()
    }

    /// Bytecode offsets proven safe for native Loop OSR entry (`run_osr`).
    #[must_use]
    pub fn osr_safe_pcs(&self) -> &BTreeSet<usize> {
        &self.osr_safe_pcs
    }

    fn dfg_node_for_source(&self, source_node: usize) -> Option<NodeId> {
        let t_idx = (*self.transfer_node_by_source.get(source_node)?)?;
        self.dfg_node_by_transfer.get(t_idx).copied()
    }
}

/// Compile a verified [`CheckedFtlTransfer`] directly through `ftl::lower::emit`
/// and `ftl_x86::Image::compile` without reparsing bytecode.
pub fn compile_checked_transfer(
    transfer: &CheckedFtlTransfer,
    stop: &AtomicBool,
) -> Result<CompiledNativeTransfer, NativeError> {
    transfer
        .verify_invariants()
        .map_err(|_| NativeError::InvalidPlan)?;

    let BuiltSource {
        source,
        source_charges,
        transfer_node_by_source,
    } = build_ftl_source(transfer)?;

    // DFG has its own exit proofs and transfers every charged site.
    let code = lower::emit(source, stop, false)?;
    let charges = attach_b3_charges(&code, &source_charges)?;
    verify_lowered_exit_maps(transfer, &code, &transfer_node_by_source)?;
    let osr_safe_pcs = prove_osr_safe_pcs(transfer, &code, &charges);

    let checked = Checked::from_transfer_charges(code, charges)?;
    let image = Image::compile(checked, stop)?;
    let native = NativeFunction::from_checked_image(0, image);

    Ok(CompiledNativeTransfer {
        native,
        transfer_node_by_source,
        dfg_node_by_transfer: transfer.nodes.iter().map(|n| n.dfg_node).collect(),
        osr_safe_pcs,
    })
}

/// [`TransferCompiler`] that lowers verified [`CheckedFtlTransfer`] graphs into
/// real x86-64 native code via the existing opt-in FTL native boundary.
#[derive(Debug, Default)]
pub struct FtlNativeTransferCompiler {
    stats: Rc<RefCell<NativeTransferStats>>,
}

impl FtlNativeTransferCompiler {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Shared handle for reading [`NativeTransferStats`] while owned by
    /// [`crate::dfg::CheckedTransferBackend`].
    #[must_use]
    pub fn stats_handle(&self) -> Rc<RefCell<NativeTransferStats>> {
        self.stats.clone()
    }
}

struct NativeTransferHandle {
    compiled: CompiledNativeTransfer,
    stats: Rc<RefCell<NativeTransferStats>>,
}

impl TransferCompiler for FtlNativeTransferCompiler {
    fn compile_transfer(
        &mut self,
        transfer: &CheckedFtlTransfer,
    ) -> Result<Box<dyn CompiledTransferCode>, TransferRefusal> {
        match compile_checked_transfer(transfer, &ACTIVE) {
            Ok(compiled) => {
                {
                    let mut s = self.stats.borrow_mut();
                    s.compilations += 1;
                    s.total_code_bytes += compiled.code_size();
                }
                Ok(Box::new(NativeTransferHandle {
                    compiled,
                    stats: self.stats.clone(),
                }))
            }
            Err(_) => {
                self.stats.borrow_mut().refusals += 1;
                Err(TransferRefusal::InvalidPlan)
            }
        }
    }
}

impl CompiledTransferCode for NativeTransferHandle {
    fn execute_transfer(
        &mut self,
        entry: DfgEntry,
        transfer: &CheckedFtlTransfer,
        frame: &mut DfgFrame<'_>,
        budget: usize,
    ) -> TransferRun {
        let formal = frame.arguments.get(FIRST as usize..).unwrap_or(&[]);
        if formal.len() < transfer.num_parameters {
            self.stats.borrow_mut().native_guard_exits += 1;
            return TransferRun::GuardFailed;
        }
        let args = &formal[..transfer.num_parameters];

        let native_result = match entry {
            DfgEntry::FunctionEntry => self.compiled.native().run(args, budget, &ACTIVE),
            DfgEntry::OsrLoop { bytecode_offset } => {
                if !self.compiled.osr_safe_pcs().contains(&bytecode_offset) {
                    self.stats.borrow_mut().native_osr_fallbacks += 1;
                    return TransferRun::Unsupported;
                }
                self.compiled
                    .native()
                    .run_osr(bytecode_offset, frame.locals, args, budget, &ACTIVE)
            }
        };

        match native_result {
            Ok(run) => {
                let mut s = self.stats.borrow_mut();
                s.native_entries += run.entries;
                s.native_backedges += run.backedges;
                if matches!(entry, DfgEntry::OsrLoop { .. }) {
                    s.native_osr_entries += 1;
                }
                match run.completion {
                    Completion::Return(scalar) => TransferRun::Return {
                        value: RuntimeValue::Scalar(scalar.boxed()),
                        remaining_budget: run.remaining,
                    },
                    Completion::Guard(_) => {
                        s.native_guard_exits += 1;
                        TransferRun::GuardFailed
                    }
                    Completion::Budget { pc } => {
                        s.native_budget_exits += 1;
                        TransferRun::BudgetExceeded { pc }
                    }
                    Completion::Exit(snapshot) => {
                        let site = snapshot.site();
                        let Some(dfg_node) = self.compiled.dfg_node_for_source(site.node) else {
                            return TransferRun::Unsupported;
                        };
                        let kind = match site.reason {
                            Reason::NegativeZero => ExitKind::NegativeZero,
                            Reason::Overflow | Reason::DivisionByZero | Reason::Inexact => {
                                ExitKind::Overflow
                            }
                        };
                        let mut recovered = Vec::new();
                        for (slot, saved) in snapshot.saved().iter().enumerate() {
                            if let Some((_, scalar)) = saved {
                                recovered.push((
                                    Vr::Local(slot as u32),
                                    RuntimeValue::Scalar(scalar.boxed()),
                                ));
                            }
                        }
                        s.native_side_exits += 1;
                        TransferRun::SideExit {
                            pc: site.origin.offset,
                            kind,
                            dfg_node,
                            recovered,
                            remaining_budget: run.remaining,
                        }
                    }
                    Completion::Cancelled => TransferRun::Unsupported,
                }
            }
            Err(NativeError::OsrLocal(_)) => {
                self.stats.borrow_mut().native_guard_exits += 1;
                TransferRun::GuardFailed
            }
            Err(NativeError::MissingOsr(_)) => {
                self.stats.borrow_mut().native_osr_fallbacks += 1;
                TransferRun::Unsupported
            }
            Err(_) => TransferRun::Unsupported,
        }
    }
}

struct BuiltSource {
    source: Source,
    source_charges: Vec<Vec<Step>>,
    transfer_node_by_source: Vec<Option<usize>>,
}

fn map_rep(rep: TransferRep) -> Rep {
    match rep {
        TransferRep::Int32 => Rep::Int32,
        TransferRep::Boolean => Rep::Boolean,
        TransferRep::Void => Rep::Void,
    }
}

fn is_rematerializable(op: TransferOp) -> bool {
    matches!(
        op,
        TransferOp::ConstInt32(_) | TransferOp::ConstBool(_) | TransferOp::GetArgument { .. }
    )
}

fn collect_op_children(op: TransferOp, out: &mut Vec<usize>) {
    match op {
        TransferOp::GetArgument { .. }
        | TransferOp::ConstInt32(_)
        | TransferOp::ConstBool(_)
        | TransferOp::Phi { .. }
        | TransferOp::Jump { .. } => {}
        TransferOp::CopyLocal(x)
        | TransferOp::CheckedNegate { value: x, .. }
        | TransferOp::UInt32ToNumber(x)
        | TransferOp::BitNot(x)
        | TransferOp::LogicalNot(x)
        | TransferOp::Branch { condition: x, .. }
        | TransferOp::Return(x) => out.push(x),
        TransferOp::CheckedAdd(a, b)
        | TransferOp::CheckedSub(a, b)
        | TransferOp::CheckedMul { lhs: a, rhs: b, .. }
        | TransferOp::CheckedDiv { lhs: a, rhs: b, .. }
        | TransferOp::CheckedMod { lhs: a, rhs: b, .. }
        | TransferOp::Bitwise(_, a, b)
        | TransferOp::Shift(_, a, b)
        | TransferOp::CompareRel(_, a, b)
        | TransferOp::CompareStrictEq(a, b)
        | TransferOp::CompareEq(a, b) => {
            out.push(a);
            out.push(b);
        }
    }
}

fn build_ftl_source(transfer: &CheckedFtlTransfer) -> Result<BuiltSource, NativeError> {
    let mut owner_block = vec![0usize; transfer.nodes.len()];
    for (b_idx, block) in transfer.blocks.iter().enumerate() {
        for t_idx in block.nodes.clone() {
            owner_block[t_idx] = b_idx;
        }
    }

    let mut nodes: Vec<Node> = Vec::with_capacity(transfer.nodes.len());
    let mut reps: Vec<Rep> = Vec::with_capacity(transfer.nodes.len());
    let mut literals: Vec<Option<Scalar>> = Vec::with_capacity(transfer.nodes.len());
    let mut phis: HashMap<usize, b3::Reg> = HashMap::new();
    let mut source_charges: Vec<Vec<Step>> = Vec::with_capacity(transfer.nodes.len());
    let mut transfer_node_by_source: Vec<Option<usize>> = Vec::with_capacity(transfer.nodes.len());
    let mut blocks: Vec<Block> = Vec::with_capacity(transfer.blocks.len());

    let mut orig_to_source: Vec<Option<usize>> = vec![None; transfer.nodes.len()];
    let mut block_remats: Vec<HashMap<usize, usize>> = Vec::with_capacity(transfer.blocks.len());
    let mut child_buf = Vec::new();

    for (b_idx, t_block) in transfer.blocks.iter().enumerate() {
        let block_start = nodes.len();

        // Collect cross-block pure Constant/GetArgument operands used inside
        // this block (or on outgoing Upsilon edges) so Loop OSR entry into this
        // block always initializes those scratch slots locally.
        let mut remat_list: Vec<usize> = Vec::new();
        let mut remat_seen: HashSet<usize> = HashSet::new();
        for t_idx in t_block.nodes.clone() {
            let t_node = &transfer.nodes[t_idx];
            if matches!(t_node.op, TransferOp::Phi { .. }) {
                continue;
            }
            child_buf.clear();
            collect_op_children(t_node.op, &mut child_buf);
            for &child in &child_buf {
                if owner_block[child] != b_idx
                    && is_rematerializable(transfer.nodes[child].op)
                    && remat_seen.insert(child)
                {
                    remat_list.push(child);
                }
            }
        }
        for edge in &transfer.edges {
            if edge.from == b_idx
                && owner_block[edge.value] != b_idx
                && is_rematerializable(transfer.nodes[edge.value].op)
                && remat_seen.insert(edge.value)
            {
                remat_list.push(edge.value);
            }
        }

        // 1. Emit block-head Phis first (must carry zero fuel charges).
        let mut first_body_t_idx: Option<usize> = None;
        for t_idx in t_block.nodes.clone() {
            let t_node = &transfer.nodes[t_idx];
            if let TransferOp::Phi { reg_index, vreg } = t_node.op {
                let reg = b3::Reg::gpr(reg_index).ok_or(NativeError::InvalidPlan)?;
                let src_idx = nodes.len();
                phis.insert(src_idx, reg);
                nodes.push(Node {
                    kind: K::GetLocal,
                    origin: CodeOrigin {
                        offset: t_node.origin.for_exit.0,
                    },
                    def: Some(vreg),
                    children: Vec::new(),
                    prediction: None,
                });
                reps.push(map_rep(t_node.rep));
                literals.push(None);
                source_charges.push(Vec::new());
                transfer_node_by_source.push(Some(t_idx));
                orig_to_source[t_idx] = Some(src_idx);
            } else if first_body_t_idx.is_none() {
                first_body_t_idx = Some(t_idx);
            }
        }

        // If this block starts with a loop-hint OSR safepoint, locate the node
        // carrying the leading non-consuming `op_loop_hint` check and hoist that
        // check onto the very first non-Phi node emitted in this block (either
        // `remat_list[0]` or `first_body_t_idx`). Every node skipped before
        // `hint_owner` has empty charges and cannot side-exit, so checking
        // budget before those pure nodes preserves exact fuel/exit semantics
        // while ensuring `run_osr` executes every rematerialized and pure value
        // in the loop header.
        let mut peeled_hint: Option<(usize, Step)> = None;
        if let Some(hint_pc) = t_block.loop_hint_pc {
            for t_idx in t_block.nodes.clone() {
                let t_node = &transfer.nodes[t_idx];
                if matches!(t_node.op, TransferOp::Phi { .. }) {
                    continue;
                }
                if let Some(first_step) = t_node.charges.first().copied() {
                    if !first_step.consumes && first_step.pc as usize == hint_pc {
                        let needs_move = !remat_list.is_empty() || first_body_t_idx != Some(t_idx);
                        if needs_move {
                            peeled_hint = Some((
                                t_idx,
                                Step {
                                    pc: first_step.pc,
                                    consumes: false,
                                },
                            ));
                        }
                    }
                    break;
                }
            }
        }

        // 2. Emit per-block rematerialized Constant/GetArgument copies.
        let mut hint_attached = false;
        let mut local_remat: HashMap<usize, usize> = HashMap::with_capacity(remat_list.len());
        for (idx, orig_t_idx) in remat_list.into_iter().enumerate() {
            let orig_node = &transfer.nodes[orig_t_idx];
            let (kind, def, lit) = match orig_node.op {
                TransferOp::ConstInt32(n) => (K::Constant, None, Some(Scalar::Int32(n))),
                TransferOp::ConstBool(b) => (K::Constant, None, Some(Scalar::Boolean(b))),
                TransferOp::GetArgument { param_index } => (
                    K::GetArgument,
                    Some(Vr::Argument(FIRST + param_index)),
                    None,
                ),
                _ => return Err(NativeError::InvalidPlan),
            };
            let src_idx = nodes.len();
            nodes.push(Node {
                kind,
                origin: CodeOrigin {
                    offset: t_block.origin.0,
                },
                def,
                children: Vec::new(),
                prediction: None,
            });
            reps.push(map_rep(orig_node.rep));
            literals.push(lit);
            let step_vec = if idx == 0
                && let Some((_, step)) = peeled_hint
            {
                hint_attached = true;
                vec![step]
            } else {
                Vec::new()
            };
            source_charges.push(step_vec);
            transfer_node_by_source.push(None);
            local_remat.insert(orig_t_idx, src_idx);
        }

        // 3. Emit the block's body and terminator nodes directly from `CheckedFtlTransfer`.
        let mut flow: Option<Flow> = None;
        for t_idx in t_block.nodes.clone() {
            let t_node = &transfer.nodes[t_idx];
            if matches!(t_node.op, TransferOp::Phi { .. }) {
                continue;
            }
            let resolve = |child: usize| -> Result<usize, NativeError> {
                if let Some(&remat) = local_remat.get(&child) {
                    return Ok(remat);
                }
                orig_to_source
                    .get(child)
                    .copied()
                    .flatten()
                    .ok_or(NativeError::InvalidPlan)
            };

            let (kind, children, def, lit) = match t_node.op {
                TransferOp::GetArgument { param_index } => {
                    if t_node.def_local.is_some() {
                        return Err(NativeError::InvalidPlan);
                    }
                    (
                        K::GetArgument,
                        Vec::new(),
                        Some(Vr::Argument(FIRST + param_index)),
                        None,
                    )
                }
                TransferOp::ConstInt32(n) => (
                    K::Constant,
                    Vec::new(),
                    t_node.def_local.map(Vr::Local),
                    Some(Scalar::Int32(n)),
                ),
                TransferOp::ConstBool(b) => (
                    K::Constant,
                    Vec::new(),
                    t_node.def_local.map(Vr::Local),
                    Some(Scalar::Boolean(b)),
                ),
                TransferOp::CopyLocal(src) => (
                    K::GetLocal,
                    vec![resolve(src)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CheckedAdd(a, b) => (
                    K::ValueAdd,
                    vec![resolve(a)?, resolve(b)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CheckedSub(a, b) => (
                    K::ValueSub,
                    vec![resolve(a)?, resolve(b)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CheckedMul { lhs, rhs, .. } => (
                    K::ValueMul,
                    vec![resolve(lhs)?, resolve(rhs)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CheckedNegate { value, .. } => (
                    K::ValueNegate,
                    vec![resolve(value)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CheckedDiv { lhs, rhs, .. } => (
                    K::ValueDiv,
                    vec![resolve(lhs)?, resolve(rhs)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CheckedMod { lhs, rhs, .. } => (
                    K::ValueMod,
                    vec![resolve(lhs)?, resolve(rhs)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::UInt32ToNumber(x) => (
                    K::UInt32ToNumber,
                    vec![resolve(x)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::BitNot(x) => (
                    K::ValueBitNot,
                    vec![resolve(x)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::Bitwise(op, a, b) => (
                    K::ValueBitwise(op),
                    vec![resolve(a)?, resolve(b)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::Shift(op, a, b) => (
                    K::ValueShift(op),
                    vec![resolve(a)?, resolve(b)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::LogicalNot(x) => (
                    K::LogicalNot,
                    vec![resolve(x)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CompareRel(op, a, b) => (
                    K::Relational(op),
                    vec![resolve(a)?, resolve(b)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CompareStrictEq(a, b) => (
                    K::StrictEq(StrictEqKind::StrictEq),
                    vec![resolve(a)?, resolve(b)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::CompareEq(a, b) => (
                    K::LooseEqual(LooseEqKind::Eq),
                    vec![resolve(a)?, resolve(b)?],
                    t_node.def_local.map(Vr::Local),
                    None,
                ),
                TransferOp::Jump { target } => {
                    flow = Some(Flow::Jump(target));
                    (K::Return, Vec::new(), None, None)
                }
                TransferOp::Branch {
                    condition,
                    taken,
                    not_taken,
                } => {
                    flow = Some(Flow::Branch {
                        yes: taken,
                        no: not_taken,
                    });
                    (K::Return, vec![resolve(condition)?], None, None)
                }
                TransferOp::Return(val) => {
                    flow = Some(Flow::Return);
                    (K::Return, vec![resolve(val)?], None, None)
                }
                TransferOp::Phi { .. } => return Err(NativeError::InvalidPlan),
            };

            let skip_first = matches!(peeled_hint, Some((owner, _)) if owner == t_idx);
            let mut steps: Vec<Step> = Vec::new();
            if !hint_attached
                && first_body_t_idx == Some(t_idx)
                && let Some((_, step)) = peeled_hint
            {
                steps.push(step);
                hint_attached = true;
            }
            steps.extend(
                t_node
                    .charges
                    .iter()
                    .skip(usize::from(skip_first))
                    .map(|s| Step {
                        pc: s.pc,
                        consumes: s.consumes,
                    }),
            );

            let src_idx = nodes.len();
            nodes.push(Node {
                kind,
                origin: CodeOrigin {
                    offset: t_node.origin.for_exit.0,
                },
                def,
                children,
                prediction: None,
            });
            reps.push(map_rep(t_node.rep));
            literals.push(lit);
            source_charges.push(steps);
            transfer_node_by_source.push(Some(t_idx));
            orig_to_source[t_idx] = Some(src_idx);
        }

        let head: Vec<Option<usize>> = t_block
            .head_locals
            .iter()
            .map(|slot| {
                slot.map(|t_idx| orig_to_source[t_idx].ok_or(NativeError::InvalidPlan))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()?;

        blocks.push(Block {
            origin: CodeOrigin {
                offset: t_block.origin.0,
            },
            nodes: block_start..nodes.len(),
            head,
            flow: flow.ok_or(NativeError::InvalidPlan)?,
        });
        block_remats.push(local_remat);
    }

    let mut incoming = Vec::with_capacity(transfer.edges.len());
    for edge in &transfer.edges {
        let value = block_remats[edge.from]
            .get(&edge.value)
            .copied()
            .or(orig_to_source[edge.value])
            .ok_or(NativeError::InvalidPlan)?;
        let phi = orig_to_source[edge.phi].ok_or(NativeError::InvalidPlan)?;
        incoming.push(Incoming {
            from: edge.from,
            to: edge.to,
            value,
            phi,
        });
    }

    Ok(BuiltSource {
        source: Source {
            blocks,
            incoming,
            phis,
            nodes,
            reps,
            literals,
            signature: vec![Rep::Int32; transfer.num_parameters],
            locals: transfer.num_locals,
        },
        source_charges,
        transfer_node_by_source,
    })
}

fn attach_b3_charges(
    code: &Lowered,
    source_charges: &[Vec<Step>],
) -> Result<Vec<Vec<Step>>, NativeError> {
    let p = code.procedure();
    let mut charges = vec![Vec::new(); p.len()];
    let mut attached = vec![false; source_charges.len()];

    for block in p.blocks() {
        for &id in p.block_values(block) {
            let (src_node, _) = code.origin(id).ok_or(NativeError::InvalidPlan)?;
            if !attached[src_node] && !source_charges[src_node].is_empty() {
                charges[id.index() as usize].extend_from_slice(&source_charges[src_node]);
                attached[src_node] = true;
            }
        }
    }

    for (src_node, steps) in source_charges.iter().enumerate() {
        if !steps.is_empty() && !attached[src_node] {
            return Err(NativeError::InvalidPlan);
        }
    }

    Ok(charges)
}

fn verify_lowered_exit_maps(
    transfer: &CheckedFtlTransfer,
    code: &Lowered,
    transfer_node_by_source: &[Option<usize>],
) -> Result<(), NativeError> {
    let mut exit_by_transfer: HashMap<usize, usize> = HashMap::with_capacity(transfer.exits.len());
    for (idx, exit) in transfer.exits.iter().enumerate() {
        exit_by_transfer.insert(exit.node, idx);
    }

    for site in code.exits() {
        let t_idx = (*transfer_node_by_source
            .get(site.node)
            .ok_or(NativeError::InvalidPlan)?)
        .ok_or(NativeError::InvalidPlan)?;
        let &exit_idx = exit_by_transfer
            .get(&t_idx)
            .ok_or(NativeError::InvalidPlan)?;
        let expected = &transfer.exits[exit_idx];
        if site.origin.offset != expected.origin.for_exit.0 {
            return Err(NativeError::InvalidPlan);
        }
        let lowered_map = code
            .site_local_map(site.node)
            .ok_or(NativeError::InvalidPlan)?;
        if lowered_map.len() != expected.live_locals.len() {
            return Err(NativeError::InvalidPlan);
        }
        for (actual_slot, expected_slot) in lowered_map.iter().zip(&expected.live_locals) {
            if actual_slot.is_some() != expected_slot.is_some() {
                return Err(NativeError::InvalidPlan);
            }
        }
    }

    Ok(())
}

fn prove_osr_safe_pcs(
    transfer: &CheckedFtlTransfer,
    code: &Lowered,
    charges: &[Vec<Step>],
) -> BTreeSet<usize> {
    let mut safe_pcs = BTreeSet::new();
    let p = code.procedure();
    let blocks: Vec<_> = p.blocks().collect();

    for (b_idx, t_block) in transfer.blocks.iter().enumerate() {
        let Some(hint_pc) = t_block.loop_hint_pc else {
            continue;
        };
        let header = blocks[b_idx];
        let Some(safepoint) = code.block_entry(header) else {
            continue;
        };
        if safepoint.origin.offset != hint_pc {
            continue;
        }
        let header_vals = p.block_values(header);
        let Some(hint_pos) = header_vals.iter().position(|&id| {
            charges[id.index() as usize]
                .iter()
                .any(|step| !step.consumes && step.pc as usize == hint_pc)
        }) else {
            continue;
        };

        // Collect every block reachable from `header`.
        let mut reachable: HashSet<b3::BlockId> = HashSet::new();
        let mut work = VecDeque::new();
        reachable.insert(header);
        work.push_back(header);
        while let Some(cur) = work.pop_front() {
            if let Some(succs) = p.successors_of(cur) {
                for &succ in succs {
                    if reachable.insert(succ) {
                        work.push_back(succ);
                    }
                }
            }
        }

        // Every ValueId guaranteed to be initialized on `run_osr(hint_pc, ...)`:
        // 1. Live locals imported by `osr::Sites::import` via `block_entry(header)`.
        // 2. Values defined at or after `hint_pos` inside `header`.
        // 3. Values defined inside any other reachable block.
        let mut available: HashSet<b3::ValueId> = HashSet::new();
        for (val, _) in safepoint.locals.iter().flatten() {
            available.insert(*val);
        }
        for &val in &header_vals[hint_pos..] {
            available.insert(val);
        }
        for &blk in &reachable {
            if blk != header {
                for &val in p.block_values(blk) {
                    available.insert(val);
                }
            }
        }

        // Verify every operand, outgoing Upsilon edge source, and side-exit
        // local recovery value reachable from `header` is in `available`.
        let mut ok = true;
        for &blk in &reachable {
            let vals = p.block_values(blk);
            let start = if blk == header { hint_pos } else { 0 };
            for &val in &vals[start..] {
                for &child in p.value(val).children() {
                    if !available.contains(&child) {
                        ok = false;
                        break;
                    }
                }
                if !ok {
                    break;
                }
            }
            if !ok {
                break;
            }
            if let Some(succs) = p.successors_of(blk) {
                for &succ in succs {
                    for edge in code.transfers(blk, succ) {
                        if !available.contains(&edge.source) {
                            ok = false;
                            break;
                        }
                    }
                    if !ok {
                        break;
                    }
                }
            }
            if !ok {
                break;
            }
        }

        if ok {
            let reachable_vals: HashSet<b3::ValueId> = reachable
                .iter()
                .flat_map(|&blk| {
                    let vals = p.block_values(blk);
                    let start = if blk == header { hint_pos } else { 0 };
                    vals[start..].iter().copied()
                })
                .collect();
            for site in code.exits() {
                if reachable_vals.contains(&site.value) {
                    let Some(map) = code.site_local_map(site.node) else {
                        ok = false;
                        break;
                    };
                    if map.iter().flatten().any(|val| !available.contains(val)) {
                        ok = false;
                        break;
                    }
                }
            }
        }

        if ok {
            safe_pcs.insert(hint_pc);
        }
    }

    safe_pcs
}
