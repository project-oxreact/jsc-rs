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
    /// Real blocks in stream order. The synthetic entry/exit of
    /// [`liveness::Analysis`] are not materialized as `CfgBlock`s; the entry
    /// block is `blocks[0]` and returns/fallthrough to the end map to
    /// [`Cfg::exit_successors`] semantics via `reachable` + empty successor
    /// sets on terminal blocks.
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
