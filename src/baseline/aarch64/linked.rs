// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/assembler/{ARM64Assembler.h,LinkBuffer.h}
//   Source/JavaScriptCore/jit/JITCodeMap.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Linked, non-executable ARM64 block format with literal pools and metadata.
//!
//! [`BlockBuilder`] composes a checked frame prologue/epilogue, mixed control
//! flow (forward/backward branches and labels), PC-relative literal loads, and
//! stack-map/origin/resume metadata into one data-only [`LinkedBlock`]. Literal
//! loads are patched during [`BlockBuilder::finish`] once the pool offset is
//! known; branches are resolved through the encoder's label resolver.
//!
//! The result is a plain `Vec<u8>` plus metadata. It is never mapped executable
//! and no host code runs. [`LinkedBlock::validate`] re-checks alignment, pool
//! layout, relocation ranges and literal displacements so a corrupted block is
//! rejected rather than accepted.

use std::collections::BTreeMap;
use std::fmt;

use super::double::Fpr;
use super::frame::{FrameError, FrameLayout, emit_epilogue, emit_prologue, emit_return};
use super::integer::{
    LabelId, RelocError, RelocKind, Relocation, SiteId, SiteRecord, checked_relocation,
};
use super::metadata::{
    BlockMetadata, MetadataError, PcOriginMap, ResumeEdge, ResumeEdgeTable, StackMapEntry,
    StackMapTable,
};
use super::{AArch64Encoder, Condition, EncodeError, Gpr, Label, LabelError, NOP};

/// Index into a block's literal pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LiteralId(pub u32);

/// Register used by a literal load.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiteralReg {
    Gpr(Gpr),
    Fpr(Fpr),
}

/// A recorded PC-relative literal load awaiting pool placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiteralRef {
    pub reg: LiteralReg,
    pub literal: LiteralId,
    pub site: SiteId,
    pub instruction_offset: usize,
}

/// Default word budget for one linked block.
pub const DEFAULT_MAX_WORDS: u32 = 1 << 16;

/// Check a PC-relative literal displacement (`(target - instruction) / 4`).
pub fn checked_literal_displacement(
    instruction_offset: usize,
    target_offset: usize,
) -> Result<i32, BlockError> {
    if !instruction_offset.is_multiple_of(4) || !target_offset.is_multiple_of(4) {
        return Err(BlockError::MisalignedLiteral {
            instruction_offset,
            target_offset,
        });
    }
    let diff =
        i64::try_from(target_offset).map_err(|_| BlockError::LiteralOutOfRange {
            instruction_offset,
            target_offset,
        })? - i64::try_from(instruction_offset).map_err(|_| BlockError::LiteralOutOfRange {
            instruction_offset,
            target_offset,
        })?;
    let imm19 = i32::try_from(diff / 4).map_err(|_| BlockError::LiteralOutOfRange {
        instruction_offset,
        target_offset,
    })?;
    if !(-(1 << 18)..(1 << 18)).contains(&imm19) {
        return Err(BlockError::LiteralOutOfRange {
            instruction_offset,
            target_offset,
        });
    }
    Ok(imm19)
}

fn ldr_literal_word(reg: LiteralReg, imm19: i32) -> Result<u32, BlockError> {
    if !(-(1 << 18)..(1 << 18)).contains(&imm19) {
        return Err(BlockError::LiteralDisplacementOutOfRange(imm19));
    }
    let (vector, rt) = match reg {
        LiteralReg::Gpr(gpr) => (0u32, u32::from(gpr.code())),
        LiteralReg::Fpr(fpr) => (1u32 << 26, u32::from(fpr.code())),
    };
    Ok(0x1800_0000 | (1 << 30) | vector | (((imm19 as u32) & 0x7ffff) << 5) | rt)
}

struct BranchRecord {
    site: SiteId,
    kind: RelocKind,
    site_offset: usize,
    target: LabelId,
}

/// Builder for one linked, non-executable ARM64 block.
pub struct BlockBuilder {
    enc: AArch64Encoder,
    frame: FrameLayout,
    max_words: u32,
    literals: Vec<u64>,
    literal_refs: Vec<LiteralRef>,
    sites: BTreeMap<u32, (usize, Option<usize>)>,
    next_label: u32,
    label_map: BTreeMap<u32, Label>,
    branches: Vec<BranchRecord>,
    resume_offsets: BTreeMap<u32, usize>,
    resume_edges: Vec<ResumeEdge>,
    stack_maps: Vec<StackMapEntry>,
}

impl BlockBuilder {
    #[must_use]
    pub fn new(frame: FrameLayout) -> Self {
        Self::with_limit(frame, DEFAULT_MAX_WORDS)
    }

    #[must_use]
    pub fn with_limit(frame: FrameLayout, max_words: u32) -> Self {
        Self {
            enc: AArch64Encoder::new(),
            frame,
            max_words,
            literals: Vec::new(),
            literal_refs: Vec::new(),
            sites: BTreeMap::new(),
            next_label: 0,
            label_map: BTreeMap::new(),
            branches: Vec::new(),
            resume_offsets: BTreeMap::new(),
            resume_edges: Vec::new(),
            stack_maps: Vec::new(),
        }
    }

    /// Direct encoder access for composing instruction words.
    pub fn encoder_mut(&mut self) -> &mut AArch64Encoder {
        &mut self.enc
    }

    /// Current code length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.enc.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.enc.is_empty()
    }

    pub fn emit_prologue(&mut self) -> Result<(), BlockError> {
        emit_prologue(&mut self.enc, &self.frame)?;
        Ok(())
    }

    pub fn emit_epilogue(&mut self) -> Result<(), BlockError> {
        emit_epilogue(&mut self.enc, &self.frame)?;
        Ok(())
    }

    pub fn emit_return(&mut self) {
        emit_return(&mut self.enc);
    }

    pub fn new_label(&mut self) -> Result<LabelId, BlockError> {
        let id = self.next_label;
        self.next_label = self
            .next_label
            .checked_add(1)
            .ok_or(BlockError::TooManyLabels)?;
        Ok(LabelId(id))
    }

    fn label_for(&mut self, id: LabelId) -> Label {
        if let Some(&label) = self.label_map.get(&id.0) {
            return label;
        }
        let label = self.enc.new_label();
        self.label_map.insert(id.0, label);
        label
    }

    pub fn bind(&mut self, label: LabelId) -> Result<(), BlockError> {
        let enc_label = self.label_for(label);
        match self.enc.label_bound_offset(enc_label) {
            Some(Some(_)) => Err(BlockError::DuplicateLabel(label)),
            Some(None) => {
                self.enc.bind_label(enc_label)?;
                Ok(())
            }
            None => Err(BlockError::UnboundLabel(label)),
        }
    }

    pub fn branch(&mut self, site: SiteId, target: LabelId) -> Result<(), BlockError> {
        let enc_label = self.label_for(target);
        let site_offset = self.enc.b_label(enc_label)?;
        self.branches.push(BranchRecord {
            site,
            kind: RelocKind::Branch26,
            site_offset,
            target,
        });
        Ok(())
    }

    pub fn cond_branch(
        &mut self,
        site: SiteId,
        condition: Condition,
        target: LabelId,
    ) -> Result<(), BlockError> {
        let enc_label = self.label_for(target);
        let site_offset = self.enc.b_cond_label(condition, enc_label)?;
        self.branches.push(BranchRecord {
            site,
            kind: RelocKind::Branch19,
            site_offset,
            target,
        });
        Ok(())
    }

    pub fn begin_site(&mut self, site: SiteId) -> Result<(), BlockError> {
        let offset = self.enc.len();
        if self.sites.insert(site.0, (offset, None)).is_some() {
            return Err(BlockError::DuplicateSite(site));
        }
        Ok(())
    }

    pub fn end_site(&mut self, site: SiteId) -> Result<(), BlockError> {
        let end = self.enc.len();
        let slot = self
            .sites
            .get_mut(&site.0)
            .ok_or(BlockError::UnknownSite(site))?;
        slot.1 = Some(end);
        Ok(())
    }

    pub fn set_resume_offset(&mut self, site: SiteId, bytecode_offset: usize) {
        self.resume_offsets.insert(site.0, bytecode_offset);
    }

    pub fn add_resume_edge(&mut self, edge: ResumeEdge) {
        self.resume_edges.push(edge);
    }

    pub fn add_stack_map(&mut self, entry: StackMapEntry) {
        self.stack_maps.push(entry);
    }

    fn literal_id(&mut self, value: u64) -> LiteralId {
        if let Some(index) = self.literals.iter().position(|&entry| entry == value) {
            return LiteralId(index as u32);
        }
        let id = LiteralId(self.literals.len() as u32);
        self.literals.push(value);
        id
    }

    fn emit_literal_load(
        &mut self,
        site: SiteId,
        reg: LiteralReg,
        value: u64,
    ) -> Result<LiteralId, BlockError> {
        let literal = self.literal_id(value);
        let instruction_offset = self.enc.len();
        let word = ldr_literal_word(reg, 0)?;
        self.enc.emit_instruction_word(word);
        self.literal_refs.push(LiteralRef {
            reg,
            literal,
            site,
            instruction_offset,
        });
        Ok(literal)
    }

    /// Emit `ldr xreg, [pc, #literal]` for an exact 64-bit value.
    pub fn load_gpr_literal(
        &mut self,
        site: SiteId,
        reg: Gpr,
        value: u64,
    ) -> Result<LiteralId, BlockError> {
        self.emit_literal_load(site, LiteralReg::Gpr(reg), value)
    }

    /// Emit `ldr dreg, [pc, #literal]` for exact IEEE bits.
    pub fn load_fpr_literal(
        &mut self,
        site: SiteId,
        reg: Fpr,
        bits: u64,
    ) -> Result<LiteralId, BlockError> {
        self.emit_literal_load(site, LiteralReg::Fpr(reg), bits)
    }

    /// Resolve branches, append the aligned literal pool, patch literal loads,
    /// and validate all metadata. No bytes are published or executed.
    pub fn finish(self) -> Result<LinkedBlock, BlockError> {
        let BlockBuilder {
            enc,
            frame,
            max_words,
            literals,
            literal_refs,
            sites,
            label_map,
            branches,
            resume_offsets,
            mut resume_edges,
            mut stack_maps,
            ..
        } = self;

        for (&id, &(_, end)) in &sites {
            if end.is_none() {
                return Err(BlockError::UnterminatedSite(SiteId(id)));
            }
        }
        for (&id, &label) in &label_map {
            if enc.label_bound_offset(label) == Some(None) {
                return Err(BlockError::UnboundLabel(LabelId(id)));
            }
        }

        let mut enc = enc;
        enc.resolve_labels()?;

        let mut relocations = Vec::with_capacity(branches.len());
        for record in branches {
            let label = *label_map
                .get(&record.target.0)
                .ok_or(BlockError::UnboundLabel(record.target))?;
            let target_offset = enc
                .label_bound_offset(label)
                .flatten()
                .ok_or(BlockError::UnboundLabel(record.target))?;
            checked_relocation(record.kind, record.site_offset, target_offset)?;
            relocations.push(Relocation {
                kind: record.kind,
                site: record.site,
                site_offset: record.site_offset,
                target_label: record.target,
                target_offset,
            });
        }

        let mut bytes = enc.into_bytes();
        while !bytes.len().is_multiple_of(8) {
            bytes.extend_from_slice(&NOP.to_le_bytes());
        }
        let pool_offset = bytes.len();
        for &value in &literals {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        for reference in &literal_refs {
            let target = pool_offset
                .checked_add(reference.literal.0 as usize * 8)
                .ok_or(BlockError::LiteralOutOfRange {
                    instruction_offset: reference.instruction_offset,
                    target_offset: pool_offset,
                })?;
            let imm19 = checked_literal_displacement(reference.instruction_offset, target)?;
            let word = ldr_literal_word(reference.reg, imm19)?;
            let end = reference.instruction_offset + 4;
            if end > pool_offset {
                return Err(BlockError::InvalidBlock(
                    "literal load instruction lies outside the code region",
                ));
            }
            bytes[reference.instruction_offset..end].copy_from_slice(&word.to_le_bytes());
        }

        let code_size = pool_offset;
        if (code_size / 4) as u64 > u64::from(max_words) {
            return Err(BlockError::TooLarge {
                words: (code_size / 4) as u32,
                max_words,
            });
        }

        let mut records = Vec::with_capacity(sites.len());
        for (&id, &(start, end)) in &sites {
            let end = end.expect("unterminated sites rejected above");
            records.push(SiteRecord {
                site: SiteId(id),
                byte_start: start,
                byte_end: end,
                words: ((end - start) / 4) as u32,
            });
        }

        let origins = PcOriginMap::from_sites_with_code_size(&records, &resume_offsets, code_size)?;
        resume_edges.sort_by_key(|edge| edge.byte_offset);
        let resumes = ResumeEdgeTable::new(resume_edges, code_size)?;
        stack_maps.sort_by_key(|entry| entry.byte_offset);
        let stack_map_table = StackMapTable::new(stack_maps, code_size)?;
        let metadata = BlockMetadata::new(origins, resumes, stack_map_table)?;

        let block = LinkedBlock {
            bytes,
            code_size,
            pool_offset,
            frame,
            metadata,
            relocations,
            literals,
            literal_refs,
        };
        block.validate()?;
        Ok(block)
    }
}

/// A linked, non-executable ARM64 block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedBlock {
    /// Code, alignment padding and literal pool bytes.
    pub bytes: Vec<u8>,
    /// Size of the code region (including padding, excluding the pool).
    pub code_size: usize,
    /// Offset of the 8-byte-aligned literal pool.
    pub pool_offset: usize,
    pub frame: FrameLayout,
    pub metadata: BlockMetadata,
    pub relocations: Vec<Relocation>,
    pub literals: Vec<u64>,
    pub literal_refs: Vec<LiteralRef>,
}

impl LinkedBlock {
    /// Code, padding and literal-pool bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Re-validate the block's layout, relocations and literal displacements.
    pub fn validate(&self) -> Result<(), BlockError> {
        if !self.bytes.len().is_multiple_of(4) {
            return Err(BlockError::InvalidBlock("block length is not word aligned"));
        }
        if !self.pool_offset.is_multiple_of(8) {
            return Err(BlockError::InvalidBlock(
                "literal pool is not 8-byte aligned",
            ));
        }
        if self.code_size != self.pool_offset {
            return Err(BlockError::InvalidBlock(
                "code size disagrees with pool offset",
            ));
        }
        if self.bytes.len() != self.pool_offset + self.literals.len() * 8 {
            return Err(BlockError::InvalidBlock(
                "literal pool length is inconsistent",
            ));
        }
        if self.metadata.code_size() != self.code_size {
            return Err(BlockError::InvalidBlock("metadata code size disagrees"));
        }
        if !self.frame.is_aligned() {
            return Err(BlockError::InvalidBlock("frame is not 16-byte aligned"));
        }
        for reloc in &self.relocations {
            // A target may equal the code size (a branch to the end of the block).
            if reloc.target_offset > self.code_size || reloc.site_offset >= self.code_size {
                return Err(BlockError::InvalidBlock(
                    "relocation lies outside the code region",
                ));
            }
            checked_relocation(reloc.kind, reloc.site_offset, reloc.target_offset)?;
        }
        for reference in &self.literal_refs {
            if reference.instruction_offset >= self.code_size {
                return Err(BlockError::InvalidBlock(
                    "literal load lies outside the code region",
                ));
            }
            let target = self
                .pool_offset
                .checked_add(reference.literal.0 as usize * 8)
                .ok_or(BlockError::InvalidBlock("literal index overflow"))?;
            if target + 8 > self.bytes.len() {
                return Err(BlockError::InvalidBlock(
                    "literal reference exceeds the pool",
                ));
            }
            checked_literal_displacement(reference.instruction_offset, target)?;
        }
        Ok(())
    }
}

/// Errors from linked-block construction and validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockError {
    Frame(FrameError),
    Encode(EncodeError),
    Label(LabelError),
    Metadata(MetadataError),
    Relocation(RelocError),
    UnboundLabel(LabelId),
    DuplicateLabel(LabelId),
    DuplicateSite(SiteId),
    UnknownSite(SiteId),
    UnterminatedSite(SiteId),
    TooManyLabels,
    TooLarge {
        words: u32,
        max_words: u32,
    },
    MisalignedLiteral {
        instruction_offset: usize,
        target_offset: usize,
    },
    LiteralDisplacementOutOfRange(i32),
    LiteralOutOfRange {
        instruction_offset: usize,
        target_offset: usize,
    },
    InvalidBlock(&'static str),
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame(error) => write!(f, "frame error: {error}"),
            Self::Encode(error) => write!(f, "AArch64 encode error: {error}"),
            Self::Label(error) => write!(f, "AArch64 label error: {error}"),
            Self::Metadata(error) => write!(f, "metadata error: {error}"),
            Self::Relocation(error) => write!(f, "relocation error: {error}"),
            Self::UnboundLabel(label) => write!(f, "label {} was never bound", label.0),
            Self::DuplicateLabel(label) => write!(f, "label {} was bound twice", label.0),
            Self::DuplicateSite(site) => write!(f, "site {} began twice", site.0),
            Self::UnknownSite(site) => write!(f, "site {} was never begun", site.0),
            Self::UnterminatedSite(site) => write!(f, "site {} was never ended", site.0),
            Self::TooManyLabels => f.write_str("too many labels"),
            Self::TooLarge { words, max_words } => {
                write!(f, "block uses {words} words, exceeding {max_words}")
            }
            Self::MisalignedLiteral {
                instruction_offset,
                target_offset,
            } => write!(
                f,
                "literal load at {instruction_offset:#x} to {target_offset:#x} is misaligned"
            ),
            Self::LiteralDisplacementOutOfRange(imm19) => {
                write!(
                    f,
                    "literal displacement {imm19} exceeds signed 19-bit range"
                )
            }
            Self::LiteralOutOfRange {
                instruction_offset,
                target_offset,
            } => write!(
                f,
                "literal load at {instruction_offset:#x} cannot reach {target_offset:#x}"
            ),
            Self::InvalidBlock(reason) => write!(f, "invalid linked block: {reason}"),
        }
    }
}

impl std::error::Error for BlockError {}

impl From<FrameError> for BlockError {
    fn from(error: FrameError) -> Self {
        Self::Frame(error)
    }
}

impl From<EncodeError> for BlockError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<LabelError> for BlockError {
    fn from(error: LabelError) -> Self {
        Self::Label(error)
    }
}

impl From<MetadataError> for BlockError {
    fn from(error: MetadataError) -> Self {
        Self::Metadata(error)
    }
}

impl From<RelocError> for BlockError {
    fn from(error: RelocError) -> Self {
        Self::Relocation(error)
    }
}
