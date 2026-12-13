// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{RegisterAtOffsetList.h,JITCodeMap.h}
//   Source/JavaScriptCore/bytecode/CodeOrigin.h
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Checked stack maps, PC origin maps and resume edges for ARM64 blocks.
//!
//! These are metadata only: they describe live registers and spill slots at
//! safepoints, map emitted byte offsets back to source bytecode, and record
//! resume origins for slow exits. They never allocate or publish code. The
//! constructors reject invalid registers, unaligned or out-of-frame spill
//! slots, duplicate or unsorted offsets, unknown sites and mismatched code
//! sizes before any metadata is accepted.
//!
//! [`PcOriginMap::from_sites`] consumes the [`SiteRecord`]s produced by the
//! integer and double lowerers, so the same map covers both.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use super::Gpr;
use super::double::Fpr;
use super::frame::FrameLayout;
use super::integer::{SiteId, SiteRecord};

/// A safepoint stack map: live registers and spilled roots at `byte_offset`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackMapEntry {
    pub byte_offset: usize,
    pub live_gprs: Vec<Gpr>,
    pub live_fprs: Vec<Fpr>,
    /// Absolute spill offsets from `sp` (validated against the frame layout).
    pub spill_slots: Vec<u32>,
}

impl StackMapEntry {
    pub fn new(
        byte_offset: usize,
        live_gprs: &[Gpr],
        live_fprs: &[Fpr],
        spill_slots: &[u32],
        layout: &FrameLayout,
    ) -> Result<Self, MetadataError> {
        if !byte_offset.is_multiple_of(4) {
            return Err(MetadataError::MisalignedOffset(byte_offset));
        }

        let mut gprs = BTreeSet::new();
        for &reg in live_gprs {
            if reg.is_sp() || reg.is_zr() {
                return Err(MetadataError::InvalidRegister(reg));
            }
            if !gprs.insert(reg.code()) {
                return Err(MetadataError::DuplicateRegister(reg));
            }
        }
        let mut fprs = BTreeSet::new();
        for &reg in live_fprs {
            if !fprs.insert(reg.code()) {
                return Err(MetadataError::DuplicateFpr(reg));
            }
        }

        let spill_start = layout.spill_offset;
        let spill_end = spill_start.saturating_add(layout.spill_bytes);
        let mut slots = BTreeSet::new();
        for &slot in spill_slots {
            if !slot.is_multiple_of(8) {
                return Err(MetadataError::MisalignedSpillSlot(slot));
            }
            if layout.spill_bytes == 0 || slot < spill_start || slot.saturating_add(8) > spill_end {
                return Err(MetadataError::SpillSlotOutOfFrame(slot));
            }
            if !slots.insert(slot) {
                return Err(MetadataError::DuplicateSpillSlot(slot));
            }
        }

        Ok(Self {
            byte_offset,
            live_gprs: live_gprs.to_vec(),
            live_fprs: live_fprs.to_vec(),
            spill_slots: spill_slots.to_vec(),
        })
    }
}

/// Sorted safepoint stack maps for a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackMapTable {
    pub entries: Vec<StackMapEntry>,
    pub code_size: usize,
}

impl StackMapTable {
    pub fn new(entries: Vec<StackMapEntry>, code_size: usize) -> Result<Self, MetadataError> {
        validate_code_size(code_size)?;
        let mut previous: Option<usize> = None;
        for entry in &entries {
            if !entry.byte_offset.is_multiple_of(4) {
                return Err(MetadataError::MisalignedOffset(entry.byte_offset));
            }
            if entry.byte_offset >= code_size {
                return Err(MetadataError::OffsetOutOfRange(entry.byte_offset));
            }
            if let Some(previous) = previous {
                if entry.byte_offset == previous {
                    return Err(MetadataError::DuplicateOffset(entry.byte_offset));
                }
                if entry.byte_offset < previous {
                    return Err(MetadataError::UnsortedOffsets);
                }
            }
            previous = Some(entry.byte_offset);
        }
        Ok(Self { entries, code_size })
    }

    #[must_use]
    pub fn at(&self, byte_offset: usize) -> Option<&StackMapEntry> {
        self.entries
            .binary_search_by_key(&byte_offset, |entry| entry.byte_offset)
            .ok()
            .map(|index| &self.entries[index])
    }
}

/// A mapping from an emitted byte offset to a source site and bytecode offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PcOrigin {
    pub byte_offset: usize,
    pub site: SiteId,
    pub bytecode_offset: usize,
}

/// Sorted PC-origin map for a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcOriginMap {
    pub entries: Vec<PcOrigin>,
    pub code_size: usize,
}

impl PcOriginMap {
    pub fn new(entries: Vec<PcOrigin>, code_size: usize) -> Result<Self, MetadataError> {
        validate_code_size(code_size)?;
        let mut previous: Option<usize> = None;
        let mut sites = BTreeSet::new();
        for entry in &entries {
            if !entry.byte_offset.is_multiple_of(4) {
                return Err(MetadataError::MisalignedOffset(entry.byte_offset));
            }
            if entry.byte_offset >= code_size {
                return Err(MetadataError::OffsetOutOfRange(entry.byte_offset));
            }
            if !sites.insert(entry.site.0) {
                return Err(MetadataError::DuplicateSite(entry.site));
            }
            if let Some(previous) = previous {
                if entry.byte_offset == previous {
                    return Err(MetadataError::DuplicateOffset(entry.byte_offset));
                }
                if entry.byte_offset < previous {
                    return Err(MetadataError::UnsortedOffsets);
                }
            }
            previous = Some(entry.byte_offset);
        }
        Ok(Self { entries, code_size })
    }

    /// Build an origin map from lowerer site records and their resume offsets,
    /// deriving the code size from the largest site end.
    pub fn from_sites(
        sites: &[SiteRecord],
        resume_offsets: &BTreeMap<u32, usize>,
    ) -> Result<Self, MetadataError> {
        let code_size = sites.iter().map(|site| site.byte_end).max().unwrap_or(0);
        Self::from_sites_with_code_size(sites, resume_offsets, code_size)
    }

    /// Build an origin map from site records with an explicit block code size.
    pub fn from_sites_with_code_size(
        sites: &[SiteRecord],
        resume_offsets: &BTreeMap<u32, usize>,
        code_size: usize,
    ) -> Result<Self, MetadataError> {
        let mut entries = Vec::with_capacity(sites.len());
        for site in sites {
            let bytecode_offset = *resume_offsets
                .get(&site.site.0)
                .ok_or(MetadataError::UnknownSite(site.site))?;
            entries.push(PcOrigin {
                byte_offset: site.byte_start,
                site: site.site,
                bytecode_offset,
            });
        }
        entries.sort_by_key(|entry| entry.byte_offset);
        Self::new(entries, code_size)
    }

    #[must_use]
    pub fn site_at(&self, byte_offset: usize) -> Option<SiteId> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.byte_offset <= byte_offset)
            .map(|entry| entry.site)
    }

    #[must_use]
    pub fn contains_site(&self, site: SiteId) -> bool {
        self.entries.iter().any(|entry| entry.site == site)
    }
}

/// A resume origin for a slow exit at `byte_offset`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResumeEdge {
    pub site: SiteId,
    pub bytecode_offset: usize,
    pub byte_offset: usize,
}

/// Sorted resume edges for a block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeEdgeTable {
    pub edges: Vec<ResumeEdge>,
    pub code_size: usize,
}

impl ResumeEdgeTable {
    pub fn new(edges: Vec<ResumeEdge>, code_size: usize) -> Result<Self, MetadataError> {
        validate_code_size(code_size)?;
        let mut previous: Option<usize> = None;
        let mut sites = BTreeSet::new();
        for edge in &edges {
            if !edge.byte_offset.is_multiple_of(4) {
                return Err(MetadataError::MisalignedOffset(edge.byte_offset));
            }
            if edge.byte_offset >= code_size {
                return Err(MetadataError::OffsetOutOfRange(edge.byte_offset));
            }
            if !sites.insert(edge.site.0) {
                return Err(MetadataError::DuplicateSite(edge.site));
            }
            if let Some(previous) = previous {
                if edge.byte_offset == previous {
                    return Err(MetadataError::DuplicateOffset(edge.byte_offset));
                }
                if edge.byte_offset < previous {
                    return Err(MetadataError::UnsortedOffsets);
                }
            }
            previous = Some(edge.byte_offset);
        }
        Ok(Self { edges, code_size })
    }
}

/// Cross-validated stack maps, origins and resume edges for one block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockMetadata {
    pub origins: PcOriginMap,
    pub resumes: ResumeEdgeTable,
    pub stack_maps: StackMapTable,
}

impl BlockMetadata {
    pub fn new(
        origins: PcOriginMap,
        resumes: ResumeEdgeTable,
        stack_maps: StackMapTable,
    ) -> Result<Self, MetadataError> {
        let code_size = origins.code_size;
        if resumes.code_size != code_size || stack_maps.code_size != code_size {
            return Err(MetadataError::CodeSizeMismatch {
                origins: code_size,
                resumes: resumes.code_size,
                stack_maps: stack_maps.code_size,
            });
        }

        for edge in &resumes.edges {
            if !origins.contains_site(edge.site) {
                return Err(MetadataError::UnknownSite(edge.site));
            }
        }

        for entry in &stack_maps.entries {
            if origins.site_at(entry.byte_offset).is_none() {
                return Err(MetadataError::UncoveredStackMap(entry.byte_offset));
            }
        }

        Ok(Self {
            origins,
            resumes,
            stack_maps,
        })
    }

    #[must_use]
    pub const fn code_size(&self) -> usize {
        self.origins.code_size
    }
}

fn validate_code_size(code_size: usize) -> Result<(), MetadataError> {
    if !code_size.is_multiple_of(4) {
        return Err(MetadataError::CodeSizeMisaligned(code_size));
    }
    Ok(())
}

/// Errors from metadata construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataError {
    InvalidRegister(Gpr),
    DuplicateRegister(Gpr),
    DuplicateFpr(Fpr),
    MisalignedOffset(usize),
    OffsetOutOfRange(usize),
    UnsortedOffsets,
    DuplicateOffset(usize),
    DuplicateSite(SiteId),
    UnknownSite(SiteId),
    CodeSizeMismatch {
        origins: usize,
        resumes: usize,
        stack_maps: usize,
    },
    CodeSizeMisaligned(usize),
    MisalignedSpillSlot(u32),
    SpillSlotOutOfFrame(u32),
    DuplicateSpillSlot(u32),
    UncoveredStackMap(usize),
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRegister(reg) => write!(f, "invalid live register {reg}"),
            Self::DuplicateRegister(reg) => write!(f, "live register {reg} appears twice"),
            Self::DuplicateFpr(reg) => write!(f, "live FPR {reg} appears twice"),
            Self::MisalignedOffset(offset) => {
                write!(f, "metadata offset {offset:#x} is not 4-byte aligned")
            }
            Self::OffsetOutOfRange(offset) => {
                write!(f, "metadata offset {offset:#x} is outside the code")
            }
            Self::UnsortedOffsets => f.write_str("metadata offsets are not sorted"),
            Self::DuplicateOffset(offset) => {
                write!(f, "metadata offset {offset:#x} appears twice")
            }
            Self::DuplicateSite(site) => write!(f, "site {} appears twice", site.0),
            Self::UnknownSite(site) => write!(f, "site {} has no PC origin", site.0),
            Self::CodeSizeMismatch {
                origins,
                resumes,
                stack_maps,
            } => write!(
                f,
                "metadata code sizes differ: origins {origins}, resumes {resumes}, stack maps {stack_maps}"
            ),
            Self::CodeSizeMisaligned(size) => {
                write!(f, "code size {size} is not 4-byte aligned")
            }
            Self::MisalignedSpillSlot(slot) => {
                write!(f, "spill slot {slot} is not 8-byte aligned")
            }
            Self::SpillSlotOutOfFrame(slot) => {
                write!(f, "spill slot {slot} is outside the frame spill area")
            }
            Self::DuplicateSpillSlot(slot) => write!(f, "spill slot {slot} appears twice"),
            Self::UncoveredStackMap(offset) => {
                write!(f, "stack map at {offset:#x} has no PC origin")
            }
        }
    }
}

impl std::error::Error for MetadataError {}
