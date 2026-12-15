// Adapted from WebKit Source/JavaScriptCore/bytecompiler/{BytecodeGenerator.cpp,
// BytecodeGeneratorInlines.h,Label.h}, bytecode/InstructionStream.h,
// bytecode/UnlinkedMetadataTableInlines.h and DerivedSources/BytecodeStructs.h.
// See emitter/WEBKIT-LICENSES for complete notices, terms and source paths.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).

//! Emit little-endian JS instructions for the pinned JSCOnly build.
//!
//! [`Emitter`] allocates metadata IDs per opcode. The compiler supplies
//! registers, identifiers and profile indices. Use [`encode`] for a single
//! instruction with explicit metadata. Both accept [`Value`]s in schema order.
//!
//! ```
//! use jsc_rs::bytecode::{GET_BY_ID, Value::*};
//! use jsc_rs::emitter::{Emitter, opcode_id};
//! let mut emitter = Emitter::new();
//! let done = emitter.new_label();
//! emitter.branch(opcode_id("op_jfalse").unwrap(), &[Register(7)], done)?;
//! emitter.emit(GET_BY_ID, &[Register(-6), Register(6), Unsigned(0), Unsigned(1)])?;
//! emitter.bind(done)?;
//! emitter.emit(opcode_id("op_ret").unwrap(), &[Register(6)])?;
//! let code = emitter.finish()?;
//! assert_eq!(code.metadata_counts[GET_BY_ID as usize], 1);
//! # Ok::<(), jsc_rs::emitter::EmitError>(())
//! ```

use crate::bytecode::{
    DecodeError, Instruction, METADATA_COUNT, OPCODES, Opcode, OperandKind, Value, Width,
    decode_at, instructions, validate_branches,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) mod cache;
mod encoding;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmitError {
    InvalidOpcode(u8),
    OperandCount {
        opcode: u8,
        expected: usize,
        actual: usize,
    },
    InvalidOperand {
        opcode: u8,
        field: &'static str,
        value: Value,
    },
    NotBranch(u8),
    ForeignHandle,
    AlreadyBound(Label),
    Unbound(Label),
    InvalidPatch {
        offset: usize,
        slot: usize,
    },
    ZeroJump,
    JumpTooFar,
    StreamTooLarge,
    InvalidStream(DecodeError),
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "bytecode emission failed: {self:?}")
    }
}

impl std::error::Error for EmitError {}

/// Look up an instruction by generated name. Width prefixes are writer-owned.
pub fn opcode_id(name: &str) -> Option<u8> {
    OPCODES
        .iter()
        .find(|op| op.name == name && !op.is_prefix())
        .map(|op| op.id)
}

fn opcode(id: u8) -> Result<&'static Opcode, EmitError> {
    OPCODES
        .get(usize::from(id))
        .filter(|op| !op.is_prefix())
        .ok_or(EmitError::InvalidOpcode(id))
}

fn check_count(opcode: u8, expected: usize, actual: usize) -> Result<(), EmitError> {
    if expected != actual {
        return Err(EmitError::OperandCount {
            opcode,
            expected,
            actual,
        });
    }
    Ok(())
}

/// Encode one instruction, including any metadataID and literal branch slot.
/// A zero displacement here is a placeholder for an external jump table.
/// Like JSC `Fits<int>`, compact signed integers use two's complement. The
/// generated reader zero-extends compact int fields (unlike registers and
/// labels). Request Wide32 to preserve a negative int through that reader.
/// A literal zero in an OperandTypes pair requires at least Wide16 here,
/// since JSC reserves a zero nibble for the unknown type.
pub fn encode(id: u8, operands: &[Value], minimum: Width) -> Result<Vec<u8>, EmitError> {
    let op = opcode(id)?;
    check_count(id, op.operands.len(), operands.len())?;
    let mut bytes = Vec::with_capacity(op.size(minimum));
    encoding::write(&mut bytes, op, operands.iter().copied(), minimum)?;
    Ok(bytes)
}

/// A position returned by emission. Only its original emitter may patch it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Site {
    owner: u64,
    offset: usize,
}

impl Site {
    pub fn offset(self) -> usize {
        self.offset
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Label {
    owner: u64,
    index: usize,
}

struct Fixup {
    start: usize,
    slot_start: usize,
    width: Width,
}

#[derive(Default)]
struct LabelState {
    target: Option<usize>,
    pending: Vec<Fixup>,
}

/// Unlinked instructions and the side data owned by the emitter.
#[derive(Debug)]
pub struct Bytecode {
    pub bytes: Vec<u8>,
    /// Instruction start -> signed displacement for a zero BoundLabel slot.
    pub out_of_line: BTreeMap<usize, i32>,
    /// Number of metadata entries, indexed by JS opcode ID.
    pub metadata_counts: [u32; METADATA_COUNT],
}

pub struct Emitter {
    owner: u64,
    code: Bytecode,
    labels: Vec<LabelState>,
}

impl Default for Emitter {
    fn default() -> Self {
        static NEXT_OWNER: AtomicU64 = AtomicU64::new(0);
        Self {
            owner: NEXT_OWNER.fetch_add(1, Ordering::Relaxed),
            code: Bytecode {
                bytes: Vec::new(),
                out_of_line: BTreeMap::new(),
                metadata_counts: [0; METADATA_COUNT],
            },
            labels: Vec::new(),
        }
    }
}

impl Emitter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn position(&self) -> usize {
        self.code.bytes.len()
    }

    pub fn new_label(&mut self) -> Label {
        let index = self.labels.len();
        self.labels.push(LabelState::default());
        Label {
            owner: self.owner,
            index,
        }
    }

    fn label_state(&mut self, label: Label) -> Result<&mut LabelState, EmitError> {
        if label.owner != self.owner {
            return Err(EmitError::ForeignHandle);
        }
        Ok(&mut self.labels[label.index])
    }

    /// Bind to the next instruction. Forward jumps never move later sites.
    pub fn bind(&mut self, label: Label) -> Result<(), EmitError> {
        let target = self.position();
        let state = self.label_state(label)?;
        if state.target.is_some() {
            return Err(EmitError::AlreadyBound(label));
        }
        // The earliest forward jump has the largest displacement. Check
        // before changing the label or patching any of its users.
        if state
            .pending
            .first()
            .is_some_and(|fix| target - fix.start > i32::MAX as usize)
        {
            return Err(EmitError::JumpTooFar);
        }
        state.target = Some(target);
        for fix in std::mem::take(&mut state.pending) {
            let delta = (target - fix.start) as i32;
            if let Some(bits) = encoding::pack(
                OperandKind::BoundLabel,
                Value::BranchOffset(delta),
                fix.width,
            ) {
                self.write_slot(fix.slot_start, fix.width, bits);
            } else {
                // The original slot already contains the zero sentinel.
                self.code.out_of_line.insert(fix.start, delta);
            }
        }
        Ok(())
    }

    /// Emit the smallest fitting instruction. Omit the trailing metadataID.
    /// For numeric branches, supply the displacement from the instruction start.
    pub fn emit(&mut self, id: u8, operands: &[Value]) -> Result<Site, EmitError> {
        self.emit_with_min_width(id, operands, Width::Narrow)
    }

    /// Reserve extra operand space for a later in-place patch.
    pub fn emit_with_min_width(
        &mut self,
        id: u8,
        operands: &[Value],
        minimum: Width,
    ) -> Result<Site, EmitError> {
        let op = opcode(id)?;
        if operands.contains(&Value::BranchOffset(0)) {
            return Err(EmitError::ZeroJump);
        }
        self.append(op, operands, None, minimum)
            .map(|(site, _)| site)
    }

    /// Emit a branch, omitting targetLabel and any metadataID. A known
    /// backward displacement participates in width selection. A forward
    /// displacement is patched by [`Self::bind`] once its target is known.
    pub fn branch(&mut self, id: u8, operands: &[Value], label: Label) -> Result<Site, EmitError> {
        let op = opcode(id)?;
        let Some(slot) = op
            .operands
            .iter()
            .position(|s| s.kind == OperandKind::BoundLabel)
        else {
            return Err(EmitError::NotBranch(id));
        };
        // Generated label arguments precede only the implicit metadata ID.
        debug_assert_eq!(slot + 1 + usize::from(op.has_metadata()), op.operands.len());
        let start = self.position();
        let target = self.label_state(label)?.target;
        let delta = match target {
            Some(to) if to == start => return Err(EmitError::ZeroJump),
            Some(to) => {
                i32::try_from(to as i64 - start as i64).map_err(|_| EmitError::JumpTooFar)?
            }
            None => 0,
        };
        let (site, width) = self.append(op, operands, Some(delta), Width::Narrow)?;
        if target.is_none() {
            let slot_start = self.position() - (op.operands.len() - slot) * width as usize;
            self.labels[label.index].pending.push(Fixup {
                start,
                slot_start,
                width,
            });
        }
        Ok(site)
    }

    fn append(
        &mut self,
        op: &Opcode,
        operands: &[Value],
        branch: Option<i32>,
        minimum: Width,
    ) -> Result<(Site, Width), EmitError> {
        let metadata = self.code.metadata_counts.get(usize::from(op.id)).copied();
        let count =
            op.operands.len() - usize::from(metadata.is_some()) - usize::from(branch.is_some());
        check_count(op.id, count, operands.len())?;
        let values = operands
            .iter()
            .copied()
            .chain(branch.map(Value::BranchOffset))
            .chain(metadata.map(Value::Unsigned));
        let site = Site {
            owner: self.owner,
            offset: self.position(),
        };
        let width = encoding::write(&mut self.code.bytes, op, values, minimum)?;
        // Commit once, after all width trials and operand checks succeed.
        if let Some(count) = self.code.metadata_counts.get_mut(usize::from(op.id)) {
            *count += 1;
        }
        Ok((site, width))
    }

    fn write_slot(&mut self, start: usize, width: Width, bits: u32) {
        let size = width as usize;
        self.code.bytes[start..start + size].copy_from_slice(&bits.to_le_bytes()[..size]);
    }

    /// Replace a non-label, non-metadata operand without changing width.
    /// A value that cannot fit leaves the instruction unchanged.
    pub fn patch(&mut self, site: Site, slot: usize, value: Value) -> Result<(), EmitError> {
        if site.owner != self.owner {
            return Err(EmitError::ForeignHandle);
        }
        let offset = site.offset;
        let ins = decode_at(&self.code.bytes, offset).map_err(EmitError::InvalidStream)?;
        let op = ins.opcode();
        let width = ins.width();
        let spec = op
            .operands
            .get(slot)
            .filter(|s| s.kind != OperandKind::BoundLabel && s.name != "metadataID")
            .ok_or(EmitError::InvalidPatch { offset, slot })?;
        let bits = encoding::pack(spec.kind, value, width).ok_or(EmitError::InvalidOperand {
            opcode: op.id,
            field: spec.name,
            value,
        })?;
        let start = ins.next_offset() - (op.operands.len() - slot) * width as usize;
        self.write_slot(start, width, bits);
        Ok(())
    }

    /// Point each branch that lands on `jmp` at where that jump goes, so a
    /// chain of jumps costs one dispatch. Widths are already chosen; a
    /// displacement that no longer fits moves out of line.
    fn thread_jumps(&mut self) -> Result<(), DecodeError> {
        let mut moved = Vec::new();
        let code = &self.code;
        let target_of =
            |op: Instruction<'_>| op.branch_target(|at| code.out_of_line.get(&at).copied());
        for op in instructions(&code.bytes) {
            let op = op?;
            let Some(first) = target_of(op)? else {
                continue;
            };
            let mut target = first;
            // A cycle of jumps has no end, so follow only a short chain.
            for _ in 0..8 {
                let next = decode_at(&code.bytes, target)?;
                if next.opcode().name != "op_jmp" {
                    break;
                }
                match target_of(next)? {
                    Some(to) if to != op.offset() => target = to,
                    _ => break,
                }
            }
            let slot = op
                .opcode()
                .operands
                .iter()
                .position(|spec| spec.kind == OperandKind::BoundLabel);
            if let Some(slot) = slot
                && target != first
                && let Ok(delta) = i32::try_from(target as i64 - op.offset() as i64)
            {
                let from_end = (op.opcode().operands.len() - slot) * op.width() as usize;
                moved.push((op.offset(), op.next_offset() - from_end, op.width(), delta));
            }
        }
        for (start, slot_start, width, delta) in moved {
            let value = Value::BranchOffset(delta);
            if let Some(bits) = encoding::pack(OperandKind::BoundLabel, value, width) {
                self.write_slot(slot_start, width, bits);
                self.code.out_of_line.remove(&start);
            } else {
                self.write_slot(slot_start, width, 0);
                self.code.out_of_line.insert(start, delta);
            }
        }
        Ok(())
    }

    /// Reject unresolved labels and targets outside the stream or between
    /// instructions. Switch tables belong to the enclosing code block.
    pub fn finish(mut self) -> Result<Bytecode, EmitError> {
        if let Some(index) = self
            .labels
            .iter()
            .position(|state| !state.pending.is_empty())
        {
            return Err(EmitError::Unbound(Label {
                owner: self.owner,
                index,
            }));
        }
        validate_branches(&self.code.bytes, |at| {
            self.code.out_of_line.get(&at).copied()
        })
        .map_err(EmitError::InvalidStream)?;
        // Only after validation, so a bad target is reported as it was written.
        self.thread_jumps().map_err(EmitError::InvalidStream)?;
        Ok(self.code)
    }
}

#[cfg(test)]
mod tests;
