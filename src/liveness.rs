// Adapted from WebKit Source/JavaScriptCore/bytecode/BytecodeBasicBlock.cpp,
// BytecodeLivenessAnalysis.cpp and BytecodeLivenessAnalysisInlines.h.
// See liveness/WEBKIT-LICENSES for complete original notices and terms.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).

//! Backward liveness for single-checkpoint JS bytecode without exception
//! handlers or debugger-injected scope uses. [`supports`] defines the subset.
//! It includes scalar expressions, direct property access, all BoundLabel
//! branches, loop hints, entry and return. Unsupported instructions are errors
//! even if control cannot reach them.
//!
//! Sets contain JSC local numbers: register -1 is loc0, -2 is loc1, etc.
//! Nonnegative registers (including arguments and constants) are always live
//! and excluded from those sets. Sparse sets avoid allocating a whole frame
//! when only a few high-numbered temporaries appear.
//!
//! ```
//! use jsc_rs::{bytecode::Value::Register, emitter::Emitter, liveness::{Frame, analyze}};
//! let mut e = Emitter::new();
//! e.emit(135, &[])?; // enter
//! let ret = e.emit(107, &[Register(-1)])?;
//! let graph = analyze(&e.finish()?, Frame { num_vars: 1, num_callee_locals: 2 })?;
//! assert!(graph.at(ret.offset()).unwrap().before_use.contains(&0));
//! assert!(graph.at(0).unwrap().before_use.is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::bytecode::{DecodeError, Opcode, instructions};
use crate::emitter::Bytecode;
use std::collections::BTreeSet;
use std::ops::Range;

mod effects;
use effects::Control;
pub use effects::supports;
pub(crate) fn decode_operation(
    ins: crate::bytecode::Instruction<'_>,
    frame: Frame,
    out: &mut impl FnMut(usize) -> Option<i32>,
) -> Result<Operation, Error> {
    effects::decode(ins, frame, out)
}

pub type Locals = BTreeSet<u32>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    /// Number of locals initialized by op_enter.
    pub num_vars: u32,
    /// Includes temporaries in addition to num_vars.
    pub num_callee_locals: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Decode(DecodeError),
    InvalidFrame(Frame),
    LocalOutOfRange {
        offset: usize,
        local: u32,
    },
    Unsupported {
        offset: usize,
        opcode: &'static Opcode,
    },
    SchemaMismatch {
        offset: usize,
        opcode: &'static Opcode,
    },
}

impl From<DecodeError> for Error {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Decode(e) => e.fmt(f),
            Self::InvalidFrame(frame) => write!(f, "invalid local counts {frame:?}"),
            Self::LocalOutOfRange { offset, local } => {
                write!(f, "loc{local} at byte {offset} exceeds the frame")
            }
            Self::Unsupported { offset, opcode } => {
                write!(f, "unsupported {} at byte {offset}", opcode.name)
            }
            Self::SchemaMismatch { offset, opcode } => write!(
                f,
                "unexpected operand layout for {} at byte {offset}",
                opcode.name
            ),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug)]
pub struct Operation {
    pub offset: usize,
    pub opcode: &'static Opcode,
    /// Sorted, unique local inputs.
    pub uses: Vec<u32>,
    /// Empty, one destination or the variables initialized by op_enter.
    pub defs: Range<u32>,
    /// Absolute byte offset, including any target width prefix.
    pub target: Option<usize>,
    control: Control,
}

impl Operation {
    fn kill(&self, live: &mut Locals) {
        match self.defs.len() {
            0 => {}
            1 => {
                live.remove(&self.defs.start);
            }
            _ => live.retain(|local| !self.defs.contains(local)),
        }
    }

    fn step_back(&self, live: &mut Locals) {
        // A register can be both an input and a destination of this instruction.
        self.kill(live);
        live.extend(&self.uses);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Entry,
    Code,
    Exit,
}

#[derive(Debug)]
pub struct Block {
    pub kind: BlockKind,
    pub bytes: Range<usize>,
    pub operations: Vec<Operation>,
    /// Indices in [`Analysis::blocks`], sorted and unique.
    pub predecessors: Vec<usize>,
    pub successors: Vec<usize>,
    pub reachable: bool,
    pub live_in: Locals,
    pub live_out: Locals,
}

impl Block {
    fn new(kind: BlockKind, start: usize) -> Self {
        Self {
            kind,
            bytes: start..start,
            operations: vec![],
            predecessors: vec![],
            successors: vec![],
            reachable: false,
            live_in: Locals::new(),
            live_out: Locals::new(),
        }
    }
}

#[derive(Debug)]
pub struct Analysis {
    blocks: Vec<Block>,
}

/// Three distinct points in forward execution order.
#[derive(Debug)]
pub struct Point<'a> {
    pub operation: &'a Operation,
    pub before_use: Locals,
    /// JSC AfterUse, after reading inputs but before writing destinations.
    pub after_use: Locals,
    /// Conventional live-out, after writing destinations.
    pub live_out: Locals,
}

impl Analysis {
    /// Synthetic entry, real blocks in stream order, then synthetic exit.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Containing real block, including offsets within a multi-byte instruction.
    pub fn block_at(&self, offset: usize) -> Option<&Block> {
        let index = self.blocks.partition_point(|b| b.bytes.end <= offset);
        self.blocks.get(index)
    }

    /// Query an exact instruction start. Replay just the suffix of its block
    /// from the converged live-out, as in computeLocalLivenessForInstruction.
    pub fn at(&self, offset: usize) -> Option<Point<'_>> {
        let block = self.block_at(offset)?;
        let index = block
            .operations
            .binary_search_by_key(&offset, |op| op.offset)
            .ok()?;
        let operation = &block.operations[index];
        let mut live_out = block.live_out.clone();
        for op in block.operations[index + 1..].iter().rev() {
            op.step_back(&mut live_out);
        }
        let mut after_use = live_out.clone();
        operation.kill(&mut after_use);
        let mut before_use = after_use.clone();
        before_use.extend(&operation.uses);
        Some(Point {
            operation,
            before_use,
            after_use,
            live_out,
        })
    }
}

/// Analyze the instructions and out-of-line jump map returned by the emitter.
pub fn analyze(code: &Bytecode, frame: Frame) -> Result<Analysis, Error> {
    analyze_bytes(&code.bytes, frame, |at| code.out_of_line.get(&at).copied())
}

/// Analyze a borrowed stream. The callback returns a signed displacement
/// for each zero label slot, keyed by the instruction's byte offset.
pub fn analyze_bytes(
    bytes: &[u8],
    frame: Frame,
    mut out_of_line: impl FnMut(usize) -> Option<i32>,
) -> Result<Analysis, Error> {
    if frame.num_vars > frame.num_callee_locals || frame.num_callee_locals > 1 << 31 {
        return Err(Error::InvalidFrame(frame));
    }
    let mut targets = BTreeSet::new();
    let mut ops = Vec::new();
    for item in instructions(bytes) {
        let op = effects::decode(item?, frame, &mut out_of_line)?;
        if let Some(target) = op.target {
            targets.insert(target);
        }
        ops.push(op);
    }

    // Preserve the block after every terminator, even if it has no incoming
    // edge. Targets are resolved only against real instruction boundaries.
    let mut blocks = Vec::new();
    let mut current = Block::new(BlockKind::Entry, 0);
    let mut leader = true;
    for op in ops {
        if leader || targets.contains(&op.offset) {
            current.bytes.end = op.offset;
            blocks.push(current);
            current = Block::new(BlockKind::Code, op.offset);
        }
        leader = op.control != Control::Next;
        current.operations.push(op);
    }
    current.bytes.end = bytes.len();
    blocks.push(current);
    blocks.push(Block::new(BlockKind::Exit, bytes.len()));
    link(&mut blocks)?;
    solve(&mut blocks);
    Ok(Analysis { blocks })
}

fn link(blocks: &mut [Block]) -> Result<(), Error> {
    let exit = blocks.len() - 1;
    blocks[0].successors.push(1);
    for i in 1..exit {
        let last = blocks[i]
            .operations
            .last()
            .expect("each code block starts with its leader");
        let mut successors = Vec::new();
        if let Some(target) = last.target {
            let index = blocks[1..exit]
                .binary_search_by_key(&target, |b| b.bytes.start)
                .map_err(|_| DecodeError::NotInstructionBoundary {
                    offset: last.offset,
                    target,
                })?;
            successors.push(index + 1);
        }
        match last.control {
            Control::Terminal => successors.push(exit),
            Control::Next | Control::Conditional => successors.push(i + 1),
            Control::Jump => {}
        }
        successors.sort_unstable();
        successors.dedup();
        blocks[i].successors = successors;
    }
    for i in 0..exit {
        for edge in 0..blocks[i].successors.len() {
            let successor = blocks[i].successors[edge];
            blocks[successor].predecessors.push(i);
        }
    }

    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        if !blocks[i].reachable {
            blocks[i].reachable = true;
            stack.extend(&blocks[i].successors);
        }
    }
    Ok(())
}

fn solve(blocks: &mut [Block]) {
    // Start with a reverse sweep of all components. Only predecessors of
    // changed inputs need another pass, including the block itself on a loop.
    let mut work: Vec<_> = (0..blocks.len()).collect();
    let mut queued = vec![true; blocks.len()];
    while let Some(i) = work.pop() {
        queued[i] = false;
        let mut live = Locals::new();
        for &next in &blocks[i].successors {
            live.extend(&blocks[next].live_in);
        }
        let block = &mut blocks[i];
        block.live_out.clone_from(&live);
        if block.kind != BlockKind::Code {
            continue;
        }
        for op in block.operations.iter().rev() {
            op.step_back(&mut live);
        }
        if live != block.live_in {
            block.live_in = live;
            for &prev in &block.predecessors {
                if !queued[prev] {
                    queued[prev] = true;
                    work.push(prev);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
