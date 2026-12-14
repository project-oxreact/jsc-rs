// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. For WebKit notices, source paths and
// complete license terms see bytecode/WEBKIT-LICENSES and bytecode/schema.rs.

//! Bounded reader for the little-endian JSCOnly JS instruction stream.
//!
//! The schema is pinned to the WebKit revision in NOTICE. Regenerate with
//! `python3 src/bytecode/generate.py /path/to/release/JavaScriptCore/DerivedSources`.
//! Reading checks instruction framing. It does not validate enum domains,
//! constant pool entries, profile IDs or other references into a code block.
//!
//! ```
//! use jsc_rs::bytecode::{decode_at, GET_BY_ID};
//! let bytes = [GET_BY_ID, 255, 0, 3, 2, 1];
//! let instruction = decode_at(&bytes, 0).unwrap();
//! assert_eq!(instruction.as_get_by_id().unwrap().dst, -1);
//! assert_eq!(instruction.next_offset(), bytes.len());
//! ```

mod operand;
pub use operand::{FIRST_CONSTANT_REGISTER, Operand, OperandKind, OperandSpec, Value};

// Keep the generated schema close to the field lists in BytecodeStructs.h.
macro_rules! opcode {
    ($id:literal, $op:ident, $checkpoints:literal $(, $name:ident: $kind:ident)*) => {
        Opcode {
            id: $id,
            name: stringify!($op),
            checkpoints: $checkpoints,
            operands: &[$(OperandSpec {
                name: stringify!($name),
                kind: OperandKind::$kind,
            }),*],
        }
    };
}

mod schema;
pub use schema::{GET_BY_ID, METADATA_COUNT, OPCODES, WIDE16, WIDE32};

/// Operand width in bytes. The JS opcode itself always occupies one byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Width {
    Narrow = 1,
    Wide16 = 2,
    Wide32 = 4,
}

impl Width {
    fn header_size(self) -> usize {
        if self == Self::Narrow { 1 } else { 2 }
    }
}

/// One row of `FOR_EACH_BYTECODE_ID`, indexed by its ID in [`OPCODES`].
#[derive(Debug, PartialEq, Eq)]
pub struct Opcode {
    pub id: u8,
    pub name: &'static str,
    /// Includes the initial execution step, even without extra checkpoints.
    pub checkpoints: u8,
    pub operands: &'static [OperandSpec],
}

impl Opcode {
    pub fn is_prefix(&self) -> bool {
        matches!(self.id, WIDE16 | WIDE32)
    }

    /// Execution steps in the order used by JSC's BytecodeIndex.
    /// A width prefix is framing only. Instructions without a Checkpoints
    /// enum have a single unnamed step, represented here as "entry".
    pub fn checkpoint_names(&self) -> &'static [&'static str] {
        if self.is_prefix() {
            return &[];
        }
        schema::CHECKPOINT_NAMES
            .get(usize::from(self.id))
            .copied()
            .unwrap_or(&["entry"])
    }

    pub fn has_metadata(&self) -> bool {
        usize::from(self.id) < METADATA_COUNT
    }

    /// Encoded byte length, including any prefix (bytecode/Instruction.h).
    pub fn size(&self, width: Width) -> usize {
        width.header_size() + self.operands.len() * width as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    Truncated {
        offset: usize,
        needed: usize,
        available: usize,
    },
    UnknownOpcode {
        offset: usize,
        id: u8,
    },
    NestedPrefix {
        offset: usize,
        id: u8,
    },
    MissingJumpOffset {
        offset: usize,
    },
    TargetOutOfBounds {
        offset: usize,
        displacement: i32,
    },
    NotInstructionBoundary {
        offset: usize,
        target: usize,
    },
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Self::Truncated {
                offset,
                needed,
                available,
            } => write!(
                f,
                "instruction at {offset} requires {needed} bytes, only {available} available"
            ),
            Self::UnknownOpcode { offset, id } => write!(f, "unknown JS opcode {id} at {offset}"),
            Self::NestedPrefix { offset, id } => {
                write!(f, "nested width prefix {id} in instruction at {offset}")
            }
            Self::MissingJumpOffset { offset } => {
                write!(f, "missing out-of-line jump offset for branch at {offset}")
            }
            Self::TargetOutOfBounds {
                offset,
                displacement,
            } => write!(
                f,
                "branch at {offset} jumps outside the stream by displacement {displacement}"
            ),
            Self::NotInstructionBoundary { offset, target } => write!(
                f,
                "branch at {offset} targets byte {target} inside an instruction"
            ),
        }
    }
}

impl std::error::Error for DecodeError {}

/// A complete instruction borrowed from the stream, including its prefix.
#[derive(Debug, Clone, Copy)]
pub struct Instruction<'a> {
    opcode: &'static Opcode,
    width: Width,
    offset: usize,
    bytes: &'a [u8],
    stream_len: usize,
}

/// Read at a caller-supplied byte offset. All errors report the instruction start.
pub fn decode_at(stream: &[u8], offset: usize) -> Result<Instruction<'_>, DecodeError> {
    let rest = stream.get(offset..).unwrap_or_default();
    let truncated = |needed| DecodeError::Truncated {
        offset,
        needed,
        available: rest.len(),
    };
    let width = match *rest.first().ok_or_else(|| truncated(1))? {
        WIDE16 => Width::Wide16,
        WIDE32 => Width::Wide32,
        _ => Width::Narrow,
    };
    let header = width.header_size();
    let id = *rest.get(header - 1).ok_or_else(|| truncated(header))?;
    let opcode = OPCODES
        .get(usize::from(id))
        .ok_or(DecodeError::UnknownOpcode { offset, id })?;
    if opcode.is_prefix() {
        return Err(DecodeError::NestedPrefix { offset, id });
    }
    let size = opcode.size(width);
    let bytes = rest.get(..size).ok_or_else(|| truncated(size))?;
    Ok(Instruction {
        opcode,
        width,
        offset,
        bytes,
        stream_len: stream.len(),
    })
}

/// Walk the stream once, stopping at the first framing error.
pub fn instructions(stream: &[u8]) -> impl Iterator<Item = Result<Instruction<'_>, DecodeError>> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        if offset == stream.len() {
            return None;
        }
        let result = decode_at(stream, offset);
        offset = result.as_ref().map_or(stream.len(), |op| op.next_offset());
        Some(result)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetById {
    pub dst: i32,
    pub base: i32,
    pub property: u32,
    pub value_profile: u32,
    pub metadata_id: u32,
}

impl<'a> Instruction<'a> {
    pub fn opcode(self) -> &'static Opcode {
        self.opcode
    }

    pub fn width(self) -> Width {
        self.width
    }

    pub fn offset(self) -> usize {
        self.offset
    }

    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }

    pub fn size(self) -> usize {
        self.bytes.len()
    }

    pub fn next_offset(self) -> usize {
        self.offset + self.size()
    }

    /// Decode only the slots consumed by the caller, in generated order.
    pub fn operands(self) -> impl ExactSizeIterator<Item = Operand> + DoubleEndedIterator + 'a {
        let body = &self.bytes[self.width.header_size()..];
        self.opcode
            .operands
            .iter()
            .zip(body.chunks_exact(self.width as usize))
            .map(|(spec, bytes)| spec.decode(bytes))
    }

    /// Decode one virtual register without materializing a general operand.
    /// decode_at already checked the entire instruction against its schema.
    #[inline]
    pub(crate) fn register(self, index: usize) -> Option<i32> {
        if self.opcode.operands.get(index)?.kind != OperandKind::VirtualRegister {
            return None;
        }
        let start = self.width.header_size() + index * self.width as usize;
        let bytes = &self.bytes[start..];
        Some(match self.width {
            Width::Narrow => operand::register_offset(i32::from(bytes[0] as i8), 16),
            Width::Wide16 => {
                operand::register_offset(i32::from(i16::from_le_bytes([bytes[0], bytes[1]])), 64)
            }
            Width::Wide32 => i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
        })
    }

    pub fn metadata_id(self) -> Option<u32> {
        if !self.opcode.has_metadata() {
            return None;
        }
        Some(self.operands().next_back()?.raw)
    }

    pub fn as_get_by_id(self) -> Option<GetById> {
        if self.opcode.id != GET_BY_ID {
            return None;
        }
        let mut slots = self.operands();
        let Value::Register(dst) = slots.next()?.value else {
            return None;
        };
        let Value::Register(base) = slots.next()?.value else {
            return None;
        };
        Some(GetById {
            dst,
            base,
            property: slots.next()?.raw,
            value_profile: slots.next()?.raw,
            metadata_id: slots.next()?.raw,
        })
    }

    /// Resolve a BoundLabel relative to the start of the instruction, prefix
    /// included. Zero requests the code block's out-of-line displacement at
    /// this offset (bytecode/PreciseJumpTargetsInlines.h). Non-label opcodes
    /// return None, including switches whose targets live in separate tables.
    /// Checks stream bounds only. See [`validate_branches`] for boundaries.
    pub fn branch_target(
        self,
        out_of_line: impl FnOnce(usize) -> Option<i32>,
    ) -> Result<Option<usize>, DecodeError> {
        let Some(mut displacement) = self.operands().find_map(|op| match op.value {
            Value::BranchOffset(delta) => Some(delta),
            _ => None,
        }) else {
            return Ok(None);
        };
        let offset = self.offset;
        if displacement == 0 {
            displacement = out_of_line(offset).ok_or(DecodeError::MissingJumpOffset { offset })?;
        }
        offset
            .checked_add_signed(displacement as isize)
            .filter(|&target| target < self.stream_len)
            .map(Some)
            .ok_or(DecodeError::TargetOutOfBounds {
                offset,
                displacement,
            })
    }
}

/// Verify framing and all BoundLabel destinations in two linear passes.
/// The callback supplies relative displacements only for zero label slots.
pub fn validate_branches(
    stream: &[u8],
    mut out_of_line: impl FnMut(usize) -> Option<i32>,
) -> Result<(), DecodeError> {
    let mut starts = vec![false; stream.len()];
    for op in instructions(stream) {
        starts[op?.offset()] = true;
    }
    for op in instructions(stream) {
        let op = op?;
        let offset = op.offset();
        if let Some(target) = op.branch_target(&mut out_of_line)?
            && !starts[target]
        {
            return Err(DecodeError::NotInstructionBoundary { offset, target });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
