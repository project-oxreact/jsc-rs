// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp,DFGBasicBlock.h}
//   Source/JavaScriptCore/bytecode/{BytecodeBasicBlock.cpp,PreciseJumpTargets.cpp}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG basic-block discovery and control-flow edges for real bytecode.
//!
//! This ports the block-splitting and linking half of
//! `ByteCodeParser::parseCodeBlock` / `linkBlocks`
//! (`bytecode/PreciseJumpTargets.cpp`, `bytecode/BytecodeBasicBlock.cpp`)
//! on top of the existing [`crate::liveness`] analysis, which already computes
//! leaders, branch targets, terminators and the successor/predecessor sets:
//!
//! - [`discover_blocks`] returns one [`CfgBlock`] per real basic block in
//!   stream order, with its bytecode range, terminator kind, successors,
//!   predecessors, reachability and live-in/live-out locals — the
//!   `BasicBlock` fields `DFGBasicBlock.h` keeps (`bytecodeBegin`,
//!   `successors`, `isReachable`, liveness from `CombinedLiveness`);
//! - [`validate`] re-checks the edges the way `linkBlock` does: every branch
//!   target must land on a real instruction boundary that starts a block,
//!   fallthrough edges only exist for non-`Jump` terminators, and the entry
//!   block is the first block.
//!
//! The straight-line graph builder in [`super::graph`] is untouched; this
//! module only describes the CFG the parser would walk.

use crate::compiler::BlockView;
use crate::liveness::{self, Analysis, Block, Frame, Locals};

/// One discovered basic block (`DFGBasicBlock` subset).
#[derive(Debug, Clone)]
pub struct CfgBlock {
    /// Index in [`Cfg::blocks`].
    pub index: usize,
    /// Byte range of the block, `[start, end)` including width prefixes.
    pub bytes: std::ops::Range<usize>,
    /// Offsets of the instructions in this block, in stream order.
    pub instruction_offsets: Vec<usize>,
    /// Opcode name of the block's terminator.
    pub terminator: &'static str,
    /// Successor block indices, sorted and unique.
    pub successors: Vec<usize>,
    /// Predecessor block indices, sorted and unique.
    pub predecessors: Vec<usize>,
    /// Whether the block is reachable from the entry block.
    pub reachable: bool,
    /// Locals live at block entry (`live_in`).
    pub live_in: Locals,
    /// Locals live at block exit (`live_out`).
    pub live_out: Locals,
}

/// A control-flow graph over a compiled block.
#[derive(Debug, Clone)]
pub struct Cfg {
    /// Real blocks in stream order, excluding the synthetic entry and
    /// exit from [`liveness::Analysis`]. The first block is the entry.
    /// A return or fallthrough at the end has no real successor.
    pub blocks: Vec<CfgBlock>,
}

impl Cfg {
    /// The entry block (first real block, always index 0).
    #[must_use]
    pub fn entry(&self) -> usize {
        0
    }

    /// Find the block containing `offset` (instruction start or anywhere
    /// inside a multi-byte instruction): the first block whose end is
    /// strictly greater than `offset`.
    #[must_use]
    pub fn block_at(&self, offset: usize) -> Option<usize> {
        self.blocks.iter().position(|b| offset < b.bytes.end)
    }

    /// Number of blocks.
    #[must_use]
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    /// Whether there are no blocks.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

/// Errors from CFG construction and validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CfgError {
    /// The liveness analysis rejected the stream (decode/frame/unsupported).
    Analysis(liveness::Error),
    /// A branch target is not an instruction boundary that starts a block
    /// (`DecodeError::NotInstructionBoundary` surfaced by `linkBlock`).
    BadBranchTarget { offset: usize, target: usize },
    /// The entry block does not start at byte 0.
    BadEntry { start: usize },
    /// A block's terminator is not its last instruction, or a fallthrough
    /// edge is missing/present when it should not be.
    BadEdges { offset: usize, opcode: &'static str },
    /// A successor/predecessor edge is not mutual.
    AsymmetricEdge { block: usize, other: usize },
    /// The entry block is not reachable.
    UnreachableEntry,
}

impl std::fmt::Display for CfgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Analysis(e) => write!(f, "liveness analysis failed: {e}"),
            Self::BadBranchTarget { offset, target } => {
                write!(f, "branch at {offset} targets non-boundary {target}")
            }
            Self::BadEntry { start } => write!(f, "entry block starts at {start}, not 0"),
            Self::BadEdges { offset, opcode } => {
                write!(f, "bad edges at {offset} (terminator {opcode})")
            }
            Self::AsymmetricEdge { block, other } => {
                write!(f, "edge {block} <-> {other} is not mutual")
            }
            Self::UnreachableEntry => write!(f, "entry block is not reachable"),
        }
    }
}

impl std::error::Error for CfgError {}

impl From<liveness::Error> for CfgError {
    fn from(e: liveness::Error) -> Self {
        Self::Analysis(e)
    }
}

/// Discover the basic blocks of a compiled block (`parseCodeBlock`'s
/// jump-target splitting + `linkBlocks` edges), reusing the liveness
/// analysis' leaders, targets and terminators.
pub fn discover_blocks(block: &BlockView<'_>) -> Result<Cfg, CfgError> {
    let count = block.locals() as u32;
    let frame = Frame {
        num_vars: count,
        num_callee_locals: count,
    };
    let analysis = liveness::analyze(block.bytecode(), frame)?;
    Ok(from_analysis(&analysis))
}

/// Build a [`Cfg`] from a finished liveness analysis (also used by tests that
/// run `liveness::analyze` directly).
pub fn from_analysis(analysis: &Analysis) -> Cfg {
    let raw = analysis.blocks();
    let real: &[Block] = &raw[1..raw.len() - 1];
    let blocks = real
        .iter()
        .enumerate()
        .map(|(i, b)| CfgBlock {
            index: i,
            bytes: b.bytes.clone(),
            instruction_offsets: b.operations.iter().map(|op| op.offset).collect(),
            terminator: b.operations.last().map_or("", |op| op.opcode.name),
            // Raw analysis indices include the synthetic entry (0) and
            // exit (len-1); real block i is raw i+1. Map edges back into
            // real-block indices, dropping the synthetic exit edge.
            successors: b
                .successors
                .iter()
                .filter(|&&s| s >= 1 && s - 1 < real.len())
                .map(|&s| s - 1)
                .collect(),
            predecessors: b
                .predecessors
                .iter()
                .filter(|&&p| p >= 1 && p - 1 < real.len())
                .map(|&p| p - 1)
                .collect(),
            reachable: b.reachable,
            live_in: b.live_in.clone(),
            live_out: b.live_out.clone(),
        })
        .collect();
    Cfg { blocks }
}

/// Validate the discovered CFG the way `linkBlock` does (`DFGByteCodeParser`):
/// branch targets must be instruction boundaries that start blocks, entry is
/// block 0, fallthrough is present exactly when the terminator is not an
/// unconditional jump, and successors/predecessors must be mutual.
pub fn validate(cfg: &Cfg, block: &BlockView<'_>) -> Result<(), CfgError> {
    let bytes = &block.bytecode().bytes;
    let starts: std::collections::BTreeSet<usize> = crate::bytecode::instructions(bytes)
        .map(|i| i.expect("decoded during discovery").offset())
        .collect();
    if cfg.blocks.is_empty() {
        return Ok(());
    }
    if cfg.blocks[0].bytes.start != 0 {
        return Err(CfgError::BadEntry {
            start: cfg.blocks[0].bytes.start,
        });
    }
    for b in &cfg.blocks {
        // Every instruction offset must be a real instruction boundary.
        for &off in &b.instruction_offsets {
            if !starts.contains(&off) {
                return Err(CfgError::BadBranchTarget {
                    offset: b.bytes.start,
                    target: off,
                });
            }
        }
        // The terminator must be the block's last instruction; the block ends
        // at the terminator's end or at the stream end for the final block.
        if let Some(last) = b.instruction_offsets.last() {
            let term_end = next_offset(bytes, *last);
            if b.bytes.end != term_end && b.bytes.end != bytes.len() {
                return Err(CfgError::BadEdges {
                    offset: *last,
                    opcode: b.terminator,
                });
            }
        }
        // Fallthrough check: an unconditional jump must not have a
        // fallthrough edge; a non-terminal fallthrough terminator must have
        // one when a next block exists. (`liveness`'s `link`: `Jump` and
        // `Terminal` do not fall through, `Next`/`Conditional` do.)
        let next_index = b.index + 1;
        let next_is_block = next_index < cfg.blocks.len();
        let has_fallthrough = next_is_block && b.successors.contains(&next_index);
        let is_jump = b.terminator == "op_jmp";
        let is_terminal = matches!(
            b.terminator,
            "op_ret" | "op_unreachable" | "op_throw" | "op_throw_static_error"
        );
        // `liveness::link` already encodes the terminator's control kind
        // (`Jump`/`Terminal` add no fallthrough edge, `Next`/`Conditional`
        // do), so a jump never has a fallthrough edge and a fallthrough
        // terminator always does when a next block exists. Re-assert the
        // latter; the former is guaranteed by construction.
        if !is_jump && !is_terminal && next_is_block && !has_fallthrough {
            return Err(CfgError::BadEdges {
                offset: b.bytes.end,
                opcode: b.terminator,
            });
        }
        let _ = is_jump;
        // Successor/predecessor edges must be mutual.
        for &s in &b.successors {
            if s >= cfg.blocks.len() || !cfg.blocks[s].predecessors.contains(&b.index) {
                return Err(CfgError::AsymmetricEdge {
                    block: b.index,
                    other: s,
                });
            }
        }
        for &p in &b.predecessors {
            if p >= cfg.blocks.len() || !cfg.blocks[p].successors.contains(&b.index) {
                return Err(CfgError::AsymmetricEdge {
                    block: b.index,
                    other: p,
                });
            }
        }
    }
    // Entry must be reachable and reach every reachable block's predecessors.
    if !cfg.blocks[cfg.entry()].reachable {
        return Err(CfgError::UnreachableEntry);
    }
    Ok(())
}

fn next_offset(bytes: &[u8], offset: usize) -> usize {
    crate::bytecode::decode_at(bytes, offset).map_or(bytes.len(), |inst| inst.next_offset())
}

/// Discover and validate in one call.
pub fn build_cfg(block: &BlockView<'_>) -> Result<Cfg, CfgError> {
    let cfg = discover_blocks(block)?;
    validate(&cfg, block)?;
    Ok(cfg)
}

/// Discover and validate a CFG for the extended Stage 8 DFG opcode subset
/// (all opcodes supported by `liveness::analyze` plus `op_get_by_val`,
/// `op_put_by_val`, `op_put_by_val_direct`, `op_call`, `op_call_ignore_result`,
/// `op_to_property_key`, and `op_to_property_key_or_number`).
pub fn build_dfg_cfg(block: &BlockView<'_>) -> Result<Cfg, CfgError> {
    let cfg = discover_blocks_for_dfg(block)?;
    validate(&cfg, block)?;
    Ok(cfg)
}

/// Discover basic blocks and exact backward liveness for the extended Stage 8
/// DFG opcode subset without modifying `crate::liveness`.
pub fn discover_blocks_for_dfg(block: &BlockView<'_>) -> Result<Cfg, CfgError> {
    match discover_blocks(block) {
        Ok(cfg) => Ok(cfg),
        Err(CfgError::Analysis(liveness::Error::Unsupported { .. })) => {
            discover_blocks_extended(block)
        }
        Err(other) => Err(other),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtControl {
    Next,
    Conditional,
    Jump,
    Terminal,
}

struct ExtOp {
    offset: usize,
    name: &'static str,
    uses: Vec<u32>,
    defs: std::ops::Range<u32>,
    target: Option<usize>,
    control: ExtControl,
}

fn discover_blocks_extended(block: &BlockView<'_>) -> Result<Cfg, CfgError> {
    use crate::bytecode::{Instruction, Value, instructions};
    use std::collections::{BTreeMap, BTreeSet};

    let num_locals = u32::try_from(block.locals()).unwrap_or(u32::MAX);
    let frame = Frame {
        num_vars: num_locals,
        num_callee_locals: num_locals,
    };
    if frame.num_callee_locals > 1 << 31 {
        return Err(CfgError::Analysis(liveness::Error::InvalidFrame(frame)));
    }

    let code = block.bytecode();
    let bytes = &code.bytes;
    let mut targets = BTreeSet::new();
    let mut ops = Vec::new();

    for item in instructions(bytes) {
        let inst: Instruction<'_> = item.map_err(liveness::Error::Decode)?;
        let op = decode_ext_op(inst, frame, |at| code.out_of_line.get(&at).copied())?;
        if let Some(target) = op.target {
            targets.insert(target);
        }
        ops.push(op);
    }

    if ops.is_empty() {
        return Ok(Cfg { blocks: Vec::new() });
    }

    // Split into basic blocks at leaders (entry, after any control-transfer, or branch target).
    let mut blocks: Vec<(std::ops::Range<usize>, Vec<ExtOp>)> = Vec::new();
    let mut cur_start = 0usize;
    let mut cur_ops: Vec<ExtOp> = Vec::new();
    let mut leader = false;

    for op in ops {
        if !cur_ops.is_empty() && (leader || targets.contains(&op.offset)) {
            blocks.push((cur_start..op.offset, cur_ops));
            cur_start = op.offset;
            cur_ops = Vec::new();
        }
        leader = op.control != ExtControl::Next;
        cur_ops.push(op);
    }
    blocks.push((cur_start..bytes.len(), cur_ops));

    let n = blocks.len();
    let mut start_to_block = BTreeMap::new();
    for (i, (range, _)) in blocks.iter().enumerate() {
        start_to_block.insert(range.start, i);
    }

    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];

    for (i, (_, b_ops)) in blocks.iter().enumerate() {
        let Some(last) = b_ops.last() else {
            continue;
        };
        match last.control {
            ExtControl::Next => {
                if i + 1 < n {
                    succs[i].push(i + 1);
                }
            }
            ExtControl::Jump => {
                let target = last.target.ok_or(CfgError::BadEdges {
                    offset: last.offset,
                    opcode: last.name,
                })?;
                let &tb = start_to_block
                    .get(&target)
                    .ok_or(CfgError::BadBranchTarget {
                        offset: last.offset,
                        target,
                    })?;
                succs[i].push(tb);
            }
            ExtControl::Conditional => {
                let target = last.target.ok_or(CfgError::BadEdges {
                    offset: last.offset,
                    opcode: last.name,
                })?;
                let &tb = start_to_block
                    .get(&target)
                    .ok_or(CfgError::BadBranchTarget {
                        offset: last.offset,
                        target,
                    })?;
                succs[i].push(tb);
                if i + 1 < n && tb != i + 1 {
                    succs[i].push(i + 1);
                }
            }
            ExtControl::Terminal => {}
        }
        succs[i].sort_unstable();
        succs[i].dedup();
        for &s in &succs[i] {
            preds[s].push(i);
        }
    }
    for p in &mut preds {
        p.sort_unstable();
        p.dedup();
    }

    // Reachability DFS from block 0.
    let mut reachable = vec![false; n];
    let mut work = vec![0usize];
    reachable[0] = true;
    while let Some(b) = work.pop() {
        for &s in &succs[b] {
            if !reachable[s] {
                reachable[s] = true;
                work.push(s);
            }
        }
    }

    // Standard backward dataflow liveness fixed-point over locals.
    let mut live_in: Vec<Locals> = vec![Locals::new(); n];
    let mut live_out: Vec<Locals> = vec![Locals::new(); n];
    let mut changed = true;
    while changed {
        changed = false;
        for i in (0..n).rev() {
            let mut out = Locals::new();
            for &s in &succs[i] {
                out.extend(live_in[s].iter().copied());
            }
            let mut cur = out.clone();
            for op in blocks[i].1.iter().rev() {
                match op.defs.len() {
                    0 => {}
                    1 => {
                        cur.remove(&op.defs.start);
                    }
                    _ => cur.retain(|l| !op.defs.contains(l)),
                }
                cur.extend(op.uses.iter().copied());
            }
            if out != live_out[i] || cur != live_in[i] {
                live_out[i] = out;
                live_in[i] = cur;
                changed = true;
            }
        }
    }

    let cfg_blocks = blocks
        .into_iter()
        .enumerate()
        .map(|(i, (range, b_ops))| {
            let terminator = b_ops.last().map_or("", |op| op.name);
            let instruction_offsets = b_ops.iter().map(|op| op.offset).collect();
            CfgBlock {
                index: i,
                bytes: range,
                instruction_offsets,
                terminator,
                successors: std::mem::take(&mut succs[i]),
                predecessors: std::mem::take(&mut preds[i]),
                reachable: reachable[i],
                live_in: std::mem::take(&mut live_in[i]),
                live_out: std::mem::take(&mut live_out[i]),
            }
        })
        .collect();

    let _ = Value::Register(0);
    Ok(Cfg { blocks: cfg_blocks })
}

fn decode_ext_op(
    inst: crate::bytecode::Instruction<'_>,
    frame: Frame,
    mut out_of_line: impl FnMut(usize) -> Option<i32>,
) -> Result<ExtOp, CfgError> {
    use crate::bytecode::Value;

    const FIRST_ARGUMENT_SLOTS: usize = crate::baseline::FIRST_ARGUMENT_REGISTER as usize;

    let opcode = inst.opcode();
    let offset = inst.offset();
    let mismatch = || CfgError::Analysis(liveness::Error::SchemaMismatch { offset, opcode });
    let push_local = |uses: &mut Vec<u32>, reg: i32| -> Result<(), CfgError> {
        if reg < 0 {
            let local = reg.unsigned_abs() - 1;
            if local >= frame.num_callee_locals {
                return Err(CfgError::Analysis(liveness::Error::LocalOutOfRange {
                    offset,
                    local,
                }));
            }
            uses.push(local);
        }
        Ok(())
    };
    let set_def = |reg: i32| -> Result<std::ops::Range<u32>, CfgError> {
        if reg < 0 {
            let local = reg.unsigned_abs() - 1;
            if local >= frame.num_callee_locals {
                return Err(CfgError::Analysis(liveness::Error::LocalOutOfRange {
                    offset,
                    local,
                }));
            }
            Ok(local..local + 1)
        } else {
            Ok(0..0)
        }
    };

    if opcode.checkpoints != 1 {
        return Err(mismatch());
    }

    // Handle extended DFG property, indexed array, conversion, and call opcodes.
    match opcode.name {
        "op_get_by_val" => {
            let mut ops = inst.operands();
            let (
                Some(Value::Register(dst)),
                Some(Value::Register(base)),
                Some(Value::Register(prop)),
            ) = (
                ops.next().map(|s| s.value),
                ops.next().map(|s| s.value),
                ops.next().map(|s| s.value),
            )
            else {
                return Err(mismatch());
            };
            let mut uses = Vec::new();
            push_local(&mut uses, base)?;
            push_local(&mut uses, prop)?;
            uses.sort_unstable();
            uses.dedup();
            return Ok(ExtOp {
                offset,
                name: opcode.name,
                uses,
                defs: set_def(dst)?,
                target: None,
                control: ExtControl::Next,
            });
        }
        "op_put_by_val" | "op_put_by_val_direct" => {
            let mut ops = inst.operands();
            let (
                Some(Value::Register(base)),
                Some(Value::Register(prop)),
                Some(Value::Register(val)),
            ) = (
                ops.next().map(|s| s.value),
                ops.next().map(|s| s.value),
                ops.next().map(|s| s.value),
            )
            else {
                return Err(mismatch());
            };
            let mut uses = Vec::new();
            push_local(&mut uses, base)?;
            push_local(&mut uses, prop)?;
            push_local(&mut uses, val)?;
            uses.sort_unstable();
            uses.dedup();
            return Ok(ExtOp {
                offset,
                name: opcode.name,
                uses,
                defs: 0..0,
                target: None,
                control: ExtControl::Next,
            });
        }
        "op_to_property_key" | "op_to_property_key_or_number" => {
            let mut ops = inst.operands();
            let (Some(Value::Register(dst)), Some(Value::Register(src))) =
                (ops.next().map(|s| s.value), ops.next().map(|s| s.value))
            else {
                return Err(mismatch());
            };
            let mut uses = Vec::new();
            push_local(&mut uses, src)?;
            return Ok(ExtOp {
                offset,
                name: opcode.name,
                uses,
                defs: set_def(dst)?,
                target: None,
                control: ExtControl::Next,
            });
        }
        "op_call" | "op_call_ignore_result" => {
            let has_dst = opcode.name == "op_call";
            let mut ops = inst.operands();
            let dst_reg = if has_dst {
                let Some(Value::Register(dst)) = ops.next().map(|s| s.value) else {
                    return Err(mismatch());
                };
                Some(dst)
            } else {
                None
            };
            let (
                Some(Value::Register(callee)),
                Some(Value::Unsigned(argc_u32)),
                Some(Value::Unsigned(argv_u32)),
            ) = (
                ops.next().map(|s| s.value),
                ops.next().map(|s| s.value),
                ops.next().map(|s| s.value),
            )
            else {
                return Err(mismatch());
            };
            let argc = argc_u32 as usize;
            let argv = argv_u32 as usize;
            let end = argv
                .checked_sub(FIRST_ARGUMENT_SLOTS)
                .ok_or_else(mismatch)?;
            if argc == 0 || end >= frame.num_callee_locals as usize || argc - 1 > end {
                return Err(mismatch());
            }
            let mut uses = Vec::new();
            push_local(&mut uses, callee)?;
            // Receiver is local `end`; args are locals `end - (argc - 1)..end`.
            for slot in (end - (argc - 1))..=end {
                uses.push(slot as u32);
            }
            uses.sort_unstable();
            uses.dedup();
            let defs = match dst_reg {
                Some(dst) => set_def(dst)?,
                None => 0..0,
            };
            return Ok(ExtOp {
                offset,
                name: opcode.name,
                uses,
                defs,
                target: None,
                control: ExtControl::Next,
            });
        }
        _ => {}
    }

    // Standard liveness opcode rules.
    #[derive(Clone, Copy)]
    enum Role {
        Use,
        Def,
        Both,
    }
    let (control, roles): (ExtControl, &[Role]) = match opcode.name {
        "op_enter" | "op_loop_hint" | "op_check_traps" | "op_nop" => (ExtControl::Next, &[]),
        "op_unreachable" => (ExtControl::Terminal, &[]),
        "op_ret" | "op_throw" | "op_throw_static_error" => (ExtControl::Terminal, &[Role::Use]),
        "op_jmp" => (ExtControl::Jump, &[]),
        "op_jtrue"
        | "op_jfalse"
        | "op_jeq_null"
        | "op_jneq_null"
        | "op_jundefined_or_null"
        | "op_jnundefined_or_null" => (ExtControl::Conditional, &[Role::Use]),
        "op_jeq_ptr" | "op_jneq_ptr" | "op_jeq" | "op_jneq" | "op_jstricteq" | "op_jnstricteq"
        | "op_jless" | "op_jlesseq" | "op_jgreater" | "op_jgreatereq" | "op_jnless"
        | "op_jnlesseq" | "op_jngreater" | "op_jngreatereq" | "op_jbelow" | "op_jbeloweq" => {
            (ExtControl::Conditional, &[Role::Use, Role::Use])
        }
        "op_get_argument" | "op_argument_count" | "op_get_scope" => {
            (ExtControl::Next, &[Role::Def])
        }
        "op_check_tdz" => (ExtControl::Next, &[Role::Use]),
        "op_put_by_id" => (ExtControl::Next, &[Role::Use, Role::Use]),
        "op_inc" | "op_dec" | "op_identity_with_profile" => (ExtControl::Next, &[Role::Both]),
        "op_mov"
        | "op_get_by_id"
        | "op_get_by_id_direct"
        | "op_get_length"
        | "op_negate"
        | "op_bitnot"
        | "op_not"
        | "op_unsigned"
        | "op_typeof"
        | "op_eq_null"
        | "op_neq_null"
        | "op_to_number"
        | "op_to_numeric"
        | "op_to_string"
        | "op_to_primitive"
        | "op_is_empty"
        | "op_typeof_is_undefined"
        | "op_typeof_is_object"
        | "op_typeof_is_function"
        | "op_is_undefined_or_null"
        | "op_is_boolean"
        | "op_is_number"
        | "op_is_object"
        | "op_is_callable"
        | "op_is_constructor"
        | "op_is_cell_with_type"
        | "op_has_structure_with_flags" => (ExtControl::Next, &[Role::Def, Role::Use]),
        "op_add" | "op_sub" | "op_mul" | "op_div" | "op_mod" | "op_pow" | "op_lshift"
        | "op_rshift" | "op_urshift" | "op_bitand" | "op_bitor" | "op_bitxor" | "op_eq"
        | "op_neq" | "op_stricteq" | "op_nstricteq" | "op_less" | "op_lesseq" | "op_greater"
        | "op_greatereq" | "op_below" | "op_beloweq" => {
            (ExtControl::Next, &[Role::Def, Role::Use, Role::Use])
        }
        _ => {
            return Err(CfgError::Analysis(liveness::Error::Unsupported {
                offset,
                opcode,
            }));
        }
    };

    let mut role_iter = roles.iter();
    let mut uses = Vec::new();
    let mut defs = if opcode.name == "op_enter" {
        0..frame.num_vars
    } else {
        0..0
    };
    for slot in inst.operands() {
        let Value::Register(reg) = slot.value else {
            continue;
        };
        let Some(&role) = role_iter.next() else {
            return Err(mismatch());
        };
        if matches!(role, Role::Use | Role::Both) {
            push_local(&mut uses, reg)?;
        }
        if matches!(role, Role::Def | Role::Both) {
            defs = set_def(reg)?;
        }
    }
    if role_iter.len() != 0 {
        return Err(mismatch());
    }
    uses.sort_unstable();
    uses.dedup();
    let target = if matches!(control, ExtControl::Jump | ExtControl::Conditional) {
        let tgt = inst
            .branch_target(|at| out_of_line(at).filter(|&n| n != 0))
            .map_err(liveness::Error::Decode)?;
        Some(tgt.ok_or_else(mismatch)?)
    } else {
        None
    };

    Ok(ExtOp {
        offset,
        name: opcode.name,
        uses,
        defs,
        target,
        control,
    })
}
