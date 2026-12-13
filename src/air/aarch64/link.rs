// SPDX-License-Identifier: BSD-3-Clause
//! Layout, branch relaxation and metadata remapping for emitted ARM64 code.
//!
//! Lowering emits a linked block layout with byte offsets. This pass reads
//! the emitted branch words, threads through one-instruction trampolines,
//! cancels or inverts branches that target the fallthrough block, and
//! rewrites the surviving branch displacements after deletion. It also
//! remaps origin, stack-map, register-location and relocation records from
//! old word indices to the compacted layout.
//!
//! The pass is deliberately a post-pass over the checked byte stream: the
//! encoder remains the only place that produces instruction words, and the
//! decoder is the only place that reads them. No code is executed and no
//! executable memory is created.

use std::collections::{BTreeMap, BTreeSet};

use super::decoder::{Decoded, decode_word};
use super::encoding::{Condition, adr, b, b_cond, bl, br, cbz, invert, ldr_literal};
use super::lower::{AdrRecord, LinkedJumpTable};

/// One instruction origin in the emitted word stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    pub word: usize,
    pub bytecode_index: u32,
}

/// A slow-exit stack map at one word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackMap {
    pub word: usize,
    pub live: Vec<i32>,
}

/// A register-to-slot location at one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegisterLocation {
    pub word: usize,
    pub register: u32,
    pub slot: i32,
}

/// What a relocation names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelocationKind {
    /// A `bl` word that needs a 26-bit displacement.
    Call26,
    /// A tail `b` word that needs a 26-bit displacement.
    Tail26,
    /// The displacement of a literal load (19-bit word offset).
    Literal19,
    /// An 8-byte literal holding an absolute symbol address.
    Absolute64,
}

/// A relocation attached to one word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relocation {
    pub word: usize,
    pub symbol: u32,
    pub kind: RelocationKind,
}

/// Input to the layout pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkInput {
    pub bytes: Vec<u8>,
    /// Byte offset of each block label, in layout order.
    pub blocks: Vec<u32>,
    pub origins: Vec<Origin>,
    pub stack_maps: Vec<StackMap>,
    pub register_locations: Vec<RegisterLocation>,
    pub relocations: Vec<Relocation>,
    pub calls: Vec<DirectCall>,
    pub tail_calls: Vec<DirectCall>,
    pub tables: Vec<LinkedJumpTable>,
    pub adrs: Vec<AdrRecord>,
}

/// One direct call that may need a veneer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirectCall {
    pub word: usize,
    pub symbol: u32,
    /// An external symbol has no local displacement, so it always gets a
    /// literal veneer. A local symbol keeps its direct call.
    pub external: bool,
}

/// A call veneer that was emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VeneerRecord {
    pub call_word: usize,
    pub veneer_word: usize,
    pub symbol: u32,
}

/// A local trampoline for an unconditional branch or tail edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalVeneerRecord {
    pub branch_word: usize,
    pub veneer_word: usize,
    pub target_block: u32,
}

/// A literal-pool slot that holds a symbol address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiteralRecord {
    pub word: usize,
    pub symbol: u32,
}

impl LinkInput {
    #[must_use]
    pub fn new(bytes: Vec<u8>, blocks: Vec<u32>) -> Self {
        Self {
            bytes,
            blocks,
            origins: Vec::new(),
            stack_maps: Vec::new(),
            register_locations: Vec::new(),
            relocations: Vec::new(),
            calls: Vec::new(),
            tail_calls: Vec::new(),
            tables: Vec::new(),
            adrs: Vec::new(),
        }
    }

    #[must_use]
    pub fn from_lowering(lowering: &super::lower::Lowering) -> Self {
        let mut input = Self::new(lowering.bytes.clone(), lowering.block_offsets.clone());
        input.tables = lowering.tables.clone();
        input.adrs = lowering.adrs.clone();
        input
    }
}

/// Bounds used while relaxing conditional branches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkOptions {
    /// Maximum absolute conditional-branch distance in words.
    pub conditional_range_words: u32,
    /// Maximum absolute unconditional-branch distance in words.
    pub branch_range_words: u32,
}

impl Default for LinkOptions {
    fn default() -> Self {
        Self {
            conditional_range_words: 1 << 18,
            branch_range_words: 1 << 25,
        }
    }
}

/// How one branch was handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchForm {
    Compact,
    Deleted,
    Inverted,
    Retargeted,
    Expanded,
    Trampolined,
}

/// One branch result in final word order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BranchRecord {
    pub word: usize,
    pub form: BranchForm,
}

/// Output of the layout pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    pub bytes: Vec<u8>,
    pub blocks: Vec<u32>,
    pub origins: Vec<Origin>,
    pub stack_maps: Vec<StackMap>,
    pub register_locations: Vec<RegisterLocation>,
    pub relocations: Vec<Relocation>,
    pub branches: Vec<BranchRecord>,
    pub veneers: Vec<VeneerRecord>,
    pub tail_veneers: Vec<VeneerRecord>,
    pub local_veneers: Vec<LocalVeneerRecord>,
    pub literals: Vec<LiteralRecord>,
    pub tables: Vec<LinkedJumpTable>,
    pub adrs: Vec<AdrRecord>,
}

impl Linked {
    /// Number of emitted words, including literal slots.
    #[must_use]
    pub fn words(&self) -> usize {
        self.bytes.len() / 4
    }
}

/// One bounded final-layout island.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Island {
    pub start_word: usize,
    pub end_word: usize,
    pub blocks: Vec<u32>,
}

/// The branch class crossing an island boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandEdgeKind {
    Branch,
    Conditional,
    CompareZero,
}

/// A branch whose source and target blocks are in different islands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IslandEdge {
    pub word: usize,
    pub from_block: u32,
    pub to_block: u32,
    pub kind: IslandEdgeKind,
}

/// Bounded islands and the branch edges crossing them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IslandPlan {
    pub islands: Vec<Island>,
    pub cross_edges: Vec<IslandEdge>,
}

/// Why an island partition failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandError {
    TooLarge { block: u32, words: usize },
    Limit(usize),
    Invalid(usize),
}

impl std::fmt::Display for IslandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { block, words } => {
                write!(
                    f,
                    "block {block} spans {words} words, over the island bound"
                )
            }
            Self::Limit(count) => write!(f, "island count {count} exceeds the bound"),
            Self::Invalid(word) => write!(f, "island metadata is inconsistent at word {word}"),
        }
    }
}

impl std::error::Error for IslandError {}

/// A link failure or an island partition failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IslandLinkError {
    Link(LinkError),
    Island(IslandError),
}

impl From<LinkError> for IslandLinkError {
    fn from(error: LinkError) -> Self {
        Self::Link(error)
    }
}

impl From<IslandError> for IslandLinkError {
    fn from(error: IslandError) -> Self {
        Self::Island(error)
    }
}

impl std::fmt::Display for IslandLinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Link(error) => write!(f, "{error}"),
            Self::Island(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for IslandLinkError {}

/// Why a link failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// The byte stream is not a whole number of words.
    Length(usize),
    /// A block offset is unaligned or outside the stream.
    Block(u32),
    /// Two blocks share one offset, or block offsets are not increasing.
    BlockOrder,
    /// An origin, stack map, register location, or relocation has no word.
    Metadata(usize),
    /// A branch target is not a block label.
    UnknownTarget { word: usize, target: u32 },
    /// A branch word could not be decoded as a block branch.
    NotBranch(usize),
    /// A trampoline chain loops without reaching a real block.
    ThreadCycle(u32),
    /// A relocation was attached to a word the pass deleted.
    RelocationDeleted(usize),
    /// A branch displacement does not fit even after inversion.
    BranchTooFar { word: usize, distance: i64 },
    /// A branch word has a form this pass cannot rewrite.
    Unsupported(usize),
    /// A direct-call record does not point at a `bl` word.
    NotCall(usize),
    /// A tail-call record does not point at a `b` word.
    NotTailCall(usize),
    /// A recorded branch or veneer does not decode to the expected form.
    BranchMismatch(usize),
    /// A jump-table entry or ADR record does not match its final target.
    TableMismatch(usize),
    /// A branch displacement points before the start of the stream.
    NegativeTarget { word: usize, offset: i64 },
    /// A block ends in a conditional branch with no explicit fallthrough
    /// branch, so it cannot be reordered safely.
    LayoutLoneConditional(u32),
    /// A block has a branch before its terminator, so reordering is unsafe.
    LayoutInnerBranch(u32),
    /// A block falls through without an explicit branch, so reordering is
    /// unsafe.
    LayoutImplicitFallthrough(u32),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Length(bytes) => write!(f, "code length {bytes} is not a multiple of 4"),
            Self::Block(offset) => {
                write!(f, "block offset {offset} is unaligned or outside the code")
            }
            Self::BlockOrder => write!(f, "block offsets are not unique and increasing"),
            Self::Metadata(word) => write!(f, "metadata word {word} is outside the code"),
            Self::UnknownTarget { word, target } => {
                write!(
                    f,
                    "word {word} branches to {target:#x}, which is not a block label"
                )
            }
            Self::NotBranch(word) => write!(f, "word {word} is not a block branch"),
            Self::ThreadCycle(block) => write!(f, "trampoline thread loops at block {block}"),
            Self::RelocationDeleted(word) => {
                write!(f, "relocation at deleted word {word} cannot be remapped")
            }
            Self::BranchTooFar { word, distance } => {
                write!(f, "word {word} branch distance {distance} does not fit")
            }
            Self::Unsupported(word) => {
                write!(f, "word {word} is not a branch this pass can rewrite")
            }
            Self::NotCall(word) => write!(f, "word {word} is not a direct call"),
            Self::NotTailCall(word) => write!(f, "word {word} is not a tail call"),
            Self::BranchMismatch(word) => {
                write!(f, "branch or veneer at word {word} has an unexpected form")
            }
            Self::TableMismatch(word) => {
                write!(
                    f,
                    "jump table or ADR at word {word} has an unexpected target"
                )
            }
            Self::NegativeTarget { word, offset } => {
                write!(
                    f,
                    "word {word} branch offset {offset} points before the stream"
                )
            }
            Self::LayoutLoneConditional(block) => {
                write!(f, "block {block} has a lone conditional branch")
            }
            Self::LayoutInnerBranch(block) => {
                write!(f, "block {block} has a branch before its terminator")
            }
            Self::LayoutImplicitFallthrough(block) => {
                write!(f, "block {block} falls through without an explicit branch")
            }
        }
    }
}

impl std::error::Error for LinkError {}

/// The range class of a branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchClass {
    Branch,
    Conditional,
    CompareZero,
}

/// The selected form for one branch distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchPlan {
    Compact,
    Expanded,
    Veneer,
    TooFar,
}

/// Choose a branch form from a byte distance.
#[must_use]
pub fn plan_branch(class: BranchClass, distance: i64) -> BranchPlan {
    if distance % 4 != 0 {
        return BranchPlan::TooFar;
    }
    let words = distance / 4;
    let near_cond = (-(1i64 << 18)..(1i64 << 18)).contains(&words);
    let near_branch = (-(1i64 << 25)..(1i64 << 25)).contains(&words);
    match class {
        BranchClass::Branch => {
            if near_branch {
                BranchPlan::Compact
            } else {
                BranchPlan::Veneer
            }
        }
        BranchClass::Conditional | BranchClass::CompareZero => {
            if near_cond {
                BranchPlan::Compact
            } else if near_branch {
                BranchPlan::Expanded
            } else {
                BranchPlan::Veneer
            }
        }
    }
}

/// The two-word form for a conditional branch outside `b.cond` range:
/// an inverted condition skips one word, then an unconditional branch
/// reaches the original target.
pub fn conditional_expansion(
    condition: Condition,
    from_word: usize,
    target_word: usize,
) -> Result<[u32; 2], LinkError> {
    let skip = b_cond(invert(condition), 8).map_err(|_| LinkError::BranchTooFar {
        word: from_word,
        distance: 8,
    })?;
    let distance = (target_word as i64 - (from_word as i64 + 1)) * 4;
    let far = b(distance).map_err(|_| LinkError::BranchTooFar {
        word: from_word,
        distance,
    })?;
    Ok([skip, far])
}

#[derive(Clone, Copy)]
enum SiteKind {
    Branch,
    Cond(Condition),
    Cbz {
        register: u8,
        width: u32,
        non_zero: bool,
    },
}

#[derive(Clone, Copy)]
struct Site {
    word: usize,
    kind: SiteKind,
    target: usize,
}

fn word_count(bytes: &[u8]) -> Result<usize, LinkError> {
    if !bytes.len().is_multiple_of(4) {
        return Err(LinkError::Length(bytes.len()));
    }
    Ok(bytes.len() / 4)
}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .collect()
}

fn encode_bytes(words: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes
}

fn block_of(blocks: &[u32], target: u32) -> Option<usize> {
    blocks.iter().position(|offset| *offset == target)
}

fn block_end(blocks: &[u32], index: usize, end: usize) -> usize {
    blocks
        .get(index + 1)
        .map_or(end, |offset| (*offset as usize) / 4)
}

fn branch_target(word: usize, offset: i64) -> Result<usize, LinkError> {
    if offset % 4 != 0 {
        return Err(LinkError::Unsupported(word));
    }
    let target = (word as i64)
        .checked_add(offset / 4)
        .ok_or(LinkError::NegativeTarget { word, offset })?;
    if target < 0 {
        return Err(LinkError::NegativeTarget { word, offset });
    }
    usize::try_from(target).map_err(|_| LinkError::Unsupported(word))
}

fn validate_indices(input: &LinkInput, words: usize) -> Result<(), LinkError> {
    for origin in &input.origins {
        if origin.word >= words {
            return Err(LinkError::Metadata(origin.word));
        }
    }
    for map in &input.stack_maps {
        if map.word >= words {
            return Err(LinkError::Metadata(map.word));
        }
    }
    for location in &input.register_locations {
        if location.word >= words {
            return Err(LinkError::Metadata(location.word));
        }
    }
    for relocation in &input.relocations {
        if relocation.word >= words {
            return Err(LinkError::Metadata(relocation.word));
        }
    }
    for call in &input.calls {
        if call.word >= words {
            return Err(LinkError::NotCall(call.word));
        }
    }
    for call in &input.tail_calls {
        if call.word >= words {
            return Err(LinkError::NotTailCall(call.word));
        }
    }
    for table in &input.tables {
        if table.base_word >= words {
            return Err(LinkError::Metadata(table.base_word));
        }
        for &(word, target) in &table.entries {
            if word >= words {
                return Err(LinkError::Metadata(word));
            }
            if target as usize >= input.blocks.len() {
                return Err(LinkError::Metadata(target as usize));
            }
        }
    }
    for adr in &input.adrs {
        if adr.word >= words {
            return Err(LinkError::Metadata(adr.word));
        }
        if adr.table as usize >= input.tables.len() {
            return Err(LinkError::Metadata(adr.table as usize));
        }
    }
    Ok(())
}

fn trampoline_target(
    blocks: &[u32],
    words: &[u32],
    index: usize,
    code_end: usize,
) -> Result<Option<usize>, LinkError> {
    let start = (blocks[index] as usize) / 4;
    let end = block_end(blocks, index, code_end);
    if end != start + 1 {
        return Ok(None);
    }
    match decode_word(words[start]) {
        Ok(Decoded::Branch { offset }) => {
            let target_word = branch_target(start, offset)?;
            let target =
                u32::try_from(target_word * 4).map_err(|_| LinkError::Unsupported(start))?;
            Ok(block_of(blocks, target))
        }
        _ => Ok(None),
    }
}

fn collect_sites(
    blocks: &[u32],
    words: &[u32],
    code_end: usize,
    allow_unknown: bool,
) -> Result<BTreeMap<usize, Site>, LinkError> {
    let mut sites = BTreeMap::new();
    for block in 0..blocks.len() {
        let start = (blocks[block] as usize) / 4;
        let end = block_end(blocks, block, code_end);
        for (word, &instruction) in words.iter().enumerate().take(end).skip(start) {
            let kind = match decode_word(instruction) {
                Ok(Decoded::Branch { .. }) => SiteKind::Branch,
                Ok(Decoded::BranchCond { condition, .. }) => SiteKind::Cond(
                    condition_from_bits(condition).ok_or(LinkError::Unsupported(word))?,
                ),
                Ok(Decoded::Cbz {
                    register,
                    width,
                    non_zero,
                    ..
                }) => SiteKind::Cbz {
                    register,
                    width,
                    non_zero,
                },
                _ => continue,
            };
            let offset = match decode_word(instruction) {
                Ok(Decoded::Branch { offset })
                | Ok(Decoded::BranchCond { offset, .. })
                | Ok(Decoded::Cbz { offset, .. }) => offset,
                _ => return Err(LinkError::NotBranch(word)),
            };
            let target_word = branch_target(word, offset)?;
            let target =
                u32::try_from(target_word * 4).map_err(|_| LinkError::Unsupported(word))?;
            let Some(target_block) = block_of(blocks, target) else {
                if allow_unknown {
                    continue;
                }
                return Err(LinkError::UnknownTarget { word, target });
            };
            sites.insert(
                word,
                Site {
                    word,
                    kind,
                    target: target_block,
                },
            );
        }
    }
    Ok(sites)
}

fn condition_from_bits(bits: u8) -> Option<Condition> {
    Some(match bits {
        0x0 => Condition::Eq,
        0x1 => Condition::Ne,
        0x2 => Condition::Cs,
        0x3 => Condition::Cc,
        0x4 => Condition::Mi,
        0x5 => Condition::Pl,
        0x6 => Condition::Vs,
        0x7 => Condition::Vc,
        0x8 => Condition::Hi,
        0x9 => Condition::Ls,
        0xa => Condition::Ge,
        0xb => Condition::Lt,
        0xc => Condition::Gt,
        0xd => Condition::Le,
        0xe => Condition::Al,
        0xf => Condition::Nv,
        _ => return None,
    })
}

/// Re-encode one existing branch instruction against a new target word.
pub(crate) fn reencode_branch(
    instruction: u32,
    from_word: usize,
    target_word: usize,
) -> Result<u32, LinkError> {
    let distance = i64::try_from(target_word)
        .ok()
        .and_then(|target| {
            i64::try_from(from_word)
                .ok()
                .and_then(|from| target.checked_sub(from))
        })
        .and_then(|words| words.checked_mul(4))
        .ok_or(LinkError::BranchTooFar {
            word: from_word,
            distance: i64::MAX,
        })?;
    let word = match decode_word(instruction) {
        Ok(Decoded::Branch { .. }) => b(distance),
        Ok(Decoded::BranchCond { condition, .. }) => {
            let condition =
                condition_from_bits(condition).ok_or(LinkError::Unsupported(from_word))?;
            b_cond(condition, distance)
        }
        Ok(Decoded::Cbz {
            register,
            width,
            non_zero,
            ..
        }) => cbz(register, distance, width, non_zero),
        _ => return Err(LinkError::NotBranch(from_word)),
    };
    word.map_err(|_| LinkError::BranchTooFar {
        word: from_word,
        distance,
    })
}

fn encode_site(site: Site, word: usize, target_word: usize) -> Result<u32, LinkError> {
    let distance = (target_word as i64 - word as i64) * 4;
    match site.kind {
        SiteKind::Branch => b(distance).map_err(|_| LinkError::BranchTooFar {
            word: site.word,
            distance,
        }),
        SiteKind::Cond(condition) => {
            b_cond(condition, distance).map_err(|_| LinkError::BranchTooFar {
                word: site.word,
                distance,
            })
        }
        SiteKind::Cbz {
            register,
            width,
            non_zero,
        } => cbz(register, distance, width, non_zero).map_err(|_| LinkError::BranchTooFar {
            word: site.word,
            distance,
        }),
    }
}

/// Validate every record in a finished link against the final word stream.
pub fn validate_linked(linked: &Linked) -> Result<(), LinkError> {
    let words = word_count(&linked.bytes)?;
    for block in &linked.blocks {
        if *block % 4 != 0 || (*block as usize) / 4 >= words {
            return Err(LinkError::Block(*block));
        }
    }
    for origin in &linked.origins {
        if origin.word >= words {
            return Err(LinkError::Metadata(origin.word));
        }
    }
    for map in &linked.stack_maps {
        if map.word >= words {
            return Err(LinkError::Metadata(map.word));
        }
    }
    for location in &linked.register_locations {
        if location.word >= words {
            return Err(LinkError::Metadata(location.word));
        }
    }
    for relocation in &linked.relocations {
        if relocation.word >= words {
            return Err(LinkError::Metadata(relocation.word));
        }
    }
    for veneer in linked.veneers.iter().chain(&linked.tail_veneers) {
        if veneer.call_word >= words || veneer.veneer_word >= words {
            return Err(LinkError::Metadata(
                veneer.call_word.max(veneer.veneer_word),
            ));
        }
    }
    for veneer in &linked.local_veneers {
        if veneer.branch_word >= words || veneer.veneer_word >= words {
            return Err(LinkError::Metadata(
                veneer.branch_word.max(veneer.veneer_word),
            ));
        }
    }
    for literal in &linked.literals {
        if literal.word + 1 >= words {
            return Err(LinkError::Metadata(literal.word));
        }
    }
    for table in &linked.tables {
        if table.base_word >= words {
            return Err(LinkError::Metadata(table.base_word));
        }
        for &(word, target) in &table.entries {
            if word + 1 >= words {
                return Err(LinkError::Metadata(word));
            }
            if target as usize >= linked.blocks.len() {
                return Err(LinkError::Metadata(target as usize));
            }
        }
    }
    for adr in &linked.adrs {
        if adr.word >= words {
            return Err(LinkError::Metadata(adr.word));
        }
        if adr.table as usize >= linked.tables.len() {
            return Err(LinkError::Metadata(adr.table as usize));
        }
    }
    Ok(())
}

fn rewrite_tables<F: Fn(usize) -> usize, G: Fn(u32) -> u32>(
    tables: Vec<LinkedJumpTable>,
    remap: F,
    target_block: G,
    blocks: &[u32],
    words: &mut [u32],
) -> Result<Vec<LinkedJumpTable>, LinkError> {
    tables
        .into_iter()
        .map(|table| {
            let base = remap(table.base_word);
            let entries = table
                .entries
                .into_iter()
                .map(|(word, target)| {
                    let entry = remap(word);
                    if entry + 1 >= words.len() {
                        return Err(LinkError::Metadata(word));
                    }
                    let target = target_block(target);
                    if target as usize >= blocks.len() {
                        return Err(LinkError::Metadata(target as usize));
                    }
                    let target_word = (blocks[target as usize] as usize) / 4;
                    let value = (target_word as i64 - base as i64) * 4;
                    words[entry] = value as u32;
                    words[entry + 1] = (value >> 32) as u32;
                    Ok((entry, target))
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(LinkedJumpTable {
                base_word: base,
                entries,
            })
        })
        .collect()
}

fn rewrite_adrs<F: Fn(usize) -> usize>(
    adrs: Vec<AdrRecord>,
    remap: F,
    tables: &[LinkedJumpTable],
    words: &mut [u32],
) -> Result<Vec<AdrRecord>, LinkError> {
    adrs.into_iter()
        .map(|record| {
            let word = remap(record.word);
            let table = tables
                .get(record.table as usize)
                .ok_or(LinkError::Unsupported(record.word))?;
            let dst = match decode_word(words[word]) {
                Ok(Decoded::Adr { dst, .. }) => dst,
                _ => return Err(LinkError::Unsupported(record.word)),
            };
            let offset = (table.base_word as i64 - word as i64) * 4;
            words[word] = adr(dst, offset).map_err(|_| LinkError::BranchTooFar {
                word,
                distance: offset,
            })?;
            Ok(AdrRecord {
                word,
                table: record.table,
            })
        })
        .collect()
}

fn require_block_target(blocks: &[u32], word: usize, offset: i64) -> Result<(), LinkError> {
    let target_word = branch_target(word, offset)?;
    let target = u32::try_from(target_word * 4).map_err(|_| LinkError::BranchMismatch(word))?;
    if block_of(blocks, target).is_none() {
        return Err(LinkError::BranchMismatch(word));
    }
    Ok(())
}

/// Check every recorded branch against the final instruction stream.
pub fn verify_branch_forms(linked: &Linked) -> Result<(), LinkError> {
    validate_linked(linked)?;
    let stream = words(&linked.bytes);
    let call_words: BTreeSet<usize> = linked
        .veneers
        .iter()
        .chain(&linked.tail_veneers)
        .map(|veneer| veneer.call_word)
        .collect();
    for record in &linked.branches {
        if record.word >= stream.len() {
            return Err(LinkError::Metadata(record.word));
        }
        if call_words.contains(&record.word) {
            continue;
        }
        let word = record.word;
        match record.form {
            BranchForm::Deleted => continue,
            BranchForm::Compact | BranchForm::Retargeted | BranchForm::Inverted => {
                let offset = match decode_word(stream[word]) {
                    Ok(Decoded::Branch { offset })
                    | Ok(Decoded::BranchCond { offset, .. })
                    | Ok(Decoded::Cbz { offset, .. }) => offset,
                    _ => return Err(LinkError::BranchMismatch(word)),
                };
                require_block_target(&linked.blocks, word, offset)?;
            }
            BranchForm::Expanded => {
                let skip_ok = match decode_word(stream[word]) {
                    Ok(Decoded::BranchCond { offset, .. }) | Ok(Decoded::Cbz { offset, .. }) => {
                        offset == 8
                    }
                    _ => false,
                };
                if !skip_ok {
                    return Err(LinkError::BranchMismatch(word));
                }
                let Some(&next) = stream.get(word + 1) else {
                    return Err(LinkError::BranchMismatch(word));
                };
                let Ok(Decoded::Branch { offset }) = decode_word(next) else {
                    return Err(LinkError::BranchMismatch(word));
                };
                require_block_target(&linked.blocks, word + 1, offset)?;
            }
            BranchForm::Trampolined => {
                let Ok(Decoded::Branch { offset }) = decode_word(stream[word]) else {
                    return Err(LinkError::BranchMismatch(word));
                };
                let target_word = branch_target(word, offset)?;
                let veneer = linked
                    .local_veneers
                    .iter()
                    .find(|veneer| veneer.branch_word == word)
                    .ok_or(LinkError::BranchMismatch(word))?;
                if target_word * 4 != veneer.veneer_word * 4 {
                    return Err(LinkError::BranchMismatch(word));
                }
                let Ok(Decoded::Branch { offset }) = decode_word(stream[veneer.veneer_word]) else {
                    return Err(LinkError::BranchMismatch(veneer.veneer_word));
                };
                let target = u32::try_from(branch_target(veneer.veneer_word, offset)? * 4)
                    .map_err(|_| LinkError::BranchMismatch(veneer.veneer_word))?;
                if block_of(&linked.blocks, target) != Some(veneer.target_block as usize) {
                    return Err(LinkError::BranchMismatch(veneer.veneer_word));
                }
            }
        }
    }
    for veneer in &linked.local_veneers {
        if veneer.branch_word >= stream.len() || veneer.veneer_word >= stream.len() {
            return Err(LinkError::Metadata(
                veneer.branch_word.max(veneer.veneer_word),
            ));
        }
        let Ok(Decoded::Branch { offset }) = decode_word(stream[veneer.branch_word]) else {
            return Err(LinkError::BranchMismatch(veneer.branch_word));
        };
        if branch_target(veneer.branch_word, offset)? != veneer.veneer_word {
            return Err(LinkError::BranchMismatch(veneer.branch_word));
        }
        let Ok(Decoded::Branch { offset }) = decode_word(stream[veneer.veneer_word]) else {
            return Err(LinkError::BranchMismatch(veneer.veneer_word));
        };
        let target = u32::try_from(branch_target(veneer.veneer_word, offset)? * 4)
            .map_err(|_| LinkError::BranchMismatch(veneer.veneer_word))?;
        if block_of(&linked.blocks, target) != Some(veneer.target_block as usize) {
            return Err(LinkError::BranchMismatch(veneer.veneer_word));
        }
    }
    Ok(())
}

/// Check direct-call, tail-call and literal veneers against the stream.
pub fn verify_veneers(linked: &Linked) -> Result<(), LinkError> {
    validate_linked(linked)?;
    let stream = words(&linked.bytes);
    for (veneers, direct) in [(&linked.veneers, true), (&linked.tail_veneers, false)] {
        for veneer in veneers {
            let target = match decode_word(stream[veneer.call_word]) {
                Ok(Decoded::Bl { offset }) if direct => branch_target(veneer.call_word, offset)?,
                Ok(Decoded::Branch { offset }) if !direct => {
                    branch_target(veneer.call_word, offset)?
                }
                _ => return Err(LinkError::BranchMismatch(veneer.call_word)),
            };
            if target != veneer.veneer_word {
                return Err(LinkError::BranchMismatch(veneer.call_word));
            }
            if veneer.veneer_word + 1 >= stream.len() {
                return Err(LinkError::BranchMismatch(veneer.veneer_word));
            }
            let literal_word = match decode_word(stream[veneer.veneer_word]) {
                Ok(Decoded::LoadLiteral { offset, .. }) => {
                    let target = veneer.veneer_word as i64 * 4 + offset;
                    usize::try_from(target / 4)
                        .map_err(|_| LinkError::BranchMismatch(veneer.veneer_word))?
                }
                _ => return Err(LinkError::BranchMismatch(veneer.veneer_word)),
            };
            if !matches!(
                decode_word(stream[veneer.veneer_word + 1]),
                Ok(Decoded::Br { .. })
            ) {
                return Err(LinkError::BranchMismatch(veneer.veneer_word + 1));
            }
            if !linked
                .literals
                .iter()
                .any(|literal| literal.word == literal_word && literal.symbol == veneer.symbol)
            {
                return Err(LinkError::BranchMismatch(literal_word));
            }
        }
    }
    Ok(())
}

/// Check jump-table entries and ADR records against the final block layout.
pub fn verify_tables(linked: &Linked) -> Result<(), LinkError> {
    validate_linked(linked)?;
    let stream = words(&linked.bytes);
    for table in &linked.tables {
        if table.base_word % 2 != 0 {
            return Err(LinkError::TableMismatch(table.base_word));
        }
        for &(entry, target) in &table.entries {
            if entry + 1 >= stream.len() || target as usize >= linked.blocks.len() {
                return Err(LinkError::Metadata(entry));
            }
            let value = u64::from(stream[entry]) | (u64::from(stream[entry + 1]) << 32);
            let expected = linked.blocks[target as usize] as i64 - table.base_word as i64 * 4;
            if value as i64 != expected {
                return Err(LinkError::TableMismatch(entry));
            }
        }
    }
    for adr in &linked.adrs {
        if adr.word >= stream.len() {
            return Err(LinkError::Metadata(adr.word));
        }
        let table = linked
            .tables
            .get(adr.table as usize)
            .ok_or(LinkError::TableMismatch(adr.word))?;
        let Ok(Decoded::Adr { offset, .. }) = decode_word(stream[adr.word]) else {
            return Err(LinkError::TableMismatch(adr.word));
        };
        let target = adr.word as i64 * 4 + offset;
        if target != table.base_word as i64 * 4 {
            return Err(LinkError::TableMismatch(adr.word));
        }
    }
    Ok(())
}

/// Partition the final block layout into bounded islands.
pub fn plan_islands(linked: &Linked, max_words: u32) -> Result<IslandPlan, IslandError> {
    validate_linked(linked).map_err(|_| IslandError::Limit(0))?;
    let total_words = linked.bytes.len() / 4;
    let code_end = linked
        .tables
        .first()
        .map_or(total_words, |table| table.base_word)
        .min(
            linked
                .veneers
                .iter()
                .map(|veneer| veneer.call_word.min(veneer.veneer_word))
                .chain(
                    linked
                        .tail_veneers
                        .iter()
                        .map(|veneer| veneer.call_word.min(veneer.veneer_word)),
                )
                .chain(linked.local_veneers.iter().map(|veneer| veneer.branch_word))
                .chain(linked.local_veneers.iter().map(|veneer| veneer.veneer_word))
                .chain(linked.literals.iter().map(|literal| literal.word))
                .min()
                .unwrap_or(total_words),
        );
    let count = linked.blocks.len();
    let ranges: Vec<(usize, usize)> = (0..count)
        .map(|block| {
            let start = (linked.blocks[block] as usize) / 4;
            let end = linked
                .blocks
                .get(block + 1)
                .map_or(code_end, |offset| (*offset as usize) / 4);
            (start, end.max(start))
        })
        .collect();
    let mut islands = Vec::new();
    let mut current: Vec<u32> = Vec::new();
    let mut start = 0usize;
    let mut end = 0usize;
    for (block, &(block_start, block_end)) in ranges.iter().enumerate() {
        let len = block_end.saturating_sub(block_start);
        if len > max_words as usize {
            return Err(IslandError::TooLarge {
                block: block as u32,
                words: len,
            });
        }
        if !current.is_empty() && block_end.saturating_sub(start) > max_words as usize {
            islands.push(Island {
                start_word: start,
                end_word: end,
                blocks: std::mem::take(&mut current),
            });
            start = block_start;
        }
        if current.is_empty() {
            start = block_start;
        }
        current.push(block as u32);
        end = block_end;
    }
    if !current.is_empty() {
        islands.push(Island {
            start_word: start,
            end_word: end,
            blocks: current,
        });
    }
    let island_of = |block: usize| -> usize {
        islands
            .iter()
            .position(|island| island.blocks.contains(&(block as u32)))
            .unwrap_or(0)
    };
    let sites = collect_sites(&linked.blocks, &words(&linked.bytes), code_end, true)
        .map_err(|_| IslandError::Limit(0))?;
    let mut cross_edges = Vec::new();
    for site in sites.values() {
        let from = ranges
            .iter()
            .position(|&(start, end)| site.word >= start && site.word < end)
            .unwrap_or(0);
        if island_of(from) != island_of(site.target) {
            let kind = match site.kind {
                SiteKind::Branch => IslandEdgeKind::Branch,
                SiteKind::Cond(_) => IslandEdgeKind::Conditional,
                SiteKind::Cbz { .. } => IslandEdgeKind::CompareZero,
            };
            cross_edges.push(IslandEdge {
                word: site.word,
                from_block: from as u32,
                to_block: site.target as u32,
                kind,
            });
        }
    }
    Ok(IslandPlan {
        islands,
        cross_edges,
    })
}

/// Check that an island plan covers every block exactly once and that every
/// cross edge decodes to the recorded branch and block targets.
pub fn validate_islands(linked: &Linked, plan: &IslandPlan) -> Result<(), IslandError> {
    validate_linked(linked).map_err(|_| IslandError::Limit(0))?;
    let total_words = linked.bytes.len() / 4;
    if plan.islands.is_empty() {
        return Err(IslandError::Invalid(0));
    }
    let mut seen = BTreeSet::new();
    let mut previous_end = 0usize;
    for island in &plan.islands {
        if island.start_word > island.end_word
            || island.end_word > total_words
            || island.start_word < previous_end
        {
            return Err(IslandError::Invalid(island.start_word));
        }
        previous_end = island.end_word;
        for block in &island.blocks {
            if *block as usize >= linked.blocks.len() || !seen.insert(*block) {
                return Err(IslandError::Invalid(*block as usize));
            }
        }
    }
    if seen.len() != linked.blocks.len() {
        return Err(IslandError::Invalid(seen.len()));
    }
    let stream = words(&linked.bytes);
    for edge in &plan.cross_edges {
        if edge.word >= stream.len() {
            return Err(IslandError::Invalid(edge.word));
        }
        let instruction =
            decode_word(stream[edge.word]).map_err(|_| IslandError::Invalid(edge.word))?;
        let (kind, offset) = match instruction {
            Decoded::Branch { offset } => (IslandEdgeKind::Branch, offset),
            Decoded::BranchCond { offset, .. } => (IslandEdgeKind::Conditional, offset),
            Decoded::Cbz { offset, .. } => (IslandEdgeKind::CompareZero, offset),
            _ => return Err(IslandError::Invalid(edge.word)),
        };
        if kind != edge.kind {
            return Err(IslandError::Invalid(edge.word));
        }
        let target_word =
            branch_target(edge.word, offset).map_err(|_| IslandError::Invalid(edge.word))?;
        let target = u32::try_from(target_word * 4).map_err(|_| IslandError::Invalid(edge.word))?;
        if block_of(&linked.blocks, target) != Some(edge.to_block as usize) {
            return Err(IslandError::Invalid(edge.word));
        }
        if edge.from_block as usize >= linked.blocks.len() {
            return Err(IslandError::Invalid(edge.word));
        }
        let source = plan
            .islands
            .iter()
            .find(|island| edge.word >= island.start_word && edge.word < island.end_word)
            .ok_or(IslandError::Invalid(edge.word))?;
        if !source.blocks.contains(&edge.from_block) || source.blocks.contains(&edge.to_block) {
            return Err(IslandError::Invalid(edge.word));
        }
    }
    Ok(())
}

/// Link a procedure and partition the final code into bounded islands.
pub fn link_islands(
    input: LinkInput,
    options: LinkOptions,
    max_words: u32,
) -> Result<(Linked, IslandPlan), IslandLinkError> {
    let linked = link_with_options(input, options)?;
    let plan = plan_islands(&linked, max_words)?;
    validate_islands(&linked, &plan)?;
    Ok((linked, plan))
}

/// Reorder blocks to give every multi-successor block a fallthrough edge.
///
/// A block that ends in `cond T; b F` is placed before `F` when possible, so
/// the later link pass can delete the unconditional branch. A block with a
/// single successor is placed before that successor. The pass rewrites all
/// branch displacements and remaps metadata and call records. A lone
/// conditional branch is refused because reordering it would change its
/// implicit fallthrough.
pub fn layout_blocks(input: LinkInput) -> Result<LinkInput, LinkError> {
    let word_total = word_count(&input.bytes)?;
    validate_indices(&input, word_total)?;
    if input.blocks.is_empty() {
        return Err(LinkError::BlockOrder);
    }
    for (index, offset) in input.blocks.iter().enumerate() {
        if !offset.is_multiple_of(4) || (*offset as usize) / 4 >= word_total {
            return Err(LinkError::Block(*offset));
        }
        if index > 0 && *offset <= input.blocks[index - 1] {
            return Err(LinkError::BlockOrder);
        }
    }
    let words = words(&input.bytes);
    let code_end = input
        .tables
        .first()
        .map_or(words.len(), |table| table.base_word);
    let sites = collect_sites(&input.blocks, &words, code_end, false)?;
    let count = input.blocks.len();
    let ranges: Vec<(usize, usize)> = (0..count)
        .map(|block| {
            (
                (input.blocks[block] as usize) / 4,
                block_end(&input.blocks, block, code_end),
            )
        })
        .collect();
    for (block, &(start, end)) in ranges.iter().enumerate() {
        if end <= start {
            continue;
        }
        let last = end - 1;
        for word in start..end {
            if sites.contains_key(&word) && word != last && word != last.saturating_sub(1) {
                return Err(LinkError::LayoutInnerBranch(block as u32));
            }
        }
    }
    let mut successors: Vec<Vec<usize>> = Vec::with_capacity(count);
    for (block, &(start, end)) in ranges.iter().enumerate() {
        if end <= start {
            successors.push(Vec::new());
            continue;
        }
        let last = end - 1;
        let last_site = sites.get(&last).copied();
        let previous_site = if last > start {
            sites.get(&(last - 1)).copied()
        } else {
            None
        };
        if last_site.is_none() && previous_site.is_some() {
            return Err(LinkError::LayoutInnerBranch(block as u32));
        }
        let next = if let Some(site) = last_site {
            if matches!(site.kind, SiteKind::Branch) {
                if let Some(previous) = previous_site {
                    if matches!(previous.kind, SiteKind::Cond(_) | SiteKind::Cbz { .. }) {
                        vec![previous.target, site.target]
                    } else {
                        vec![site.target]
                    }
                } else {
                    vec![site.target]
                }
            } else {
                return Err(LinkError::LayoutLoneConditional(block as u32));
            }
        } else if matches!(
            decode_word(words[last]),
            Ok(Decoded::Ret) | Ok(Decoded::Br { .. })
        ) {
            Vec::new()
        } else if block + 1 < count {
            return Err(LinkError::LayoutImplicitFallthrough(block as u32));
        } else {
            Vec::new()
        };
        successors.push(next);
    }

    let mut order = Vec::with_capacity(count);
    let mut placed = BTreeSet::new();
    order.push(0usize);
    placed.insert(0usize);
    let mut current = 0usize;
    while order.len() < count {
        let mut next = None;
        if let Some(&second) = successors[current].get(1)
            && !placed.contains(&second)
        {
            next = Some(second);
        }
        if next.is_none() {
            next = successors[current]
                .iter()
                .copied()
                .find(|target| !placed.contains(target));
        }
        let next = next
            .or_else(|| (0..count).find(|block| !placed.contains(block)))
            .ok_or(LinkError::BlockOrder)?;
        order.push(next);
        placed.insert(next);
        current = next;
    }

    let prologue = (input.blocks[0] as usize) / 4;
    let mut new_words = words[..prologue].to_vec();
    let mut new_old: Vec<usize> = (0..prologue).collect();
    let mut old_to_new = vec![0usize; words.len()];
    for (index, slot) in old_to_new.iter_mut().take(prologue).enumerate() {
        *slot = index;
    }
    let mut block_new = vec![0u32; count];
    let mut new_blocks = Vec::with_capacity(count);
    let mut new_id_of_old = vec![0u32; count];
    for &block in &order {
        new_id_of_old[block] = new_blocks.len() as u32;
        let (start, end) = ranges[block];
        block_new[block] = u32::try_from(new_words.len() * 4)
            .map_err(|_| LinkError::Block(input.blocks[block]))?;
        new_blocks.push(block_new[block]);
        for old in start..end {
            old_to_new[old] = new_words.len();
            new_old.push(old);
            new_words.push(words[old]);
        }
    }
    for old in code_end..words.len() {
        old_to_new[old] = new_words.len();
        new_old.push(old);
        new_words.push(words[old]);
    }
    for word in 0..new_words.len() {
        let Some(site) = sites.get(&new_old[word]).copied() else {
            continue;
        };
        let target_word = (block_new[site.target] as usize) / 4;
        new_words[word] = encode_site(
            Site {
                word,
                kind: site.kind,
                target: site.target,
            },
            word,
            target_word,
        )?;
    }

    let remap = |word: usize| -> usize { old_to_new[word] };
    let tables = rewrite_tables(
        input.tables,
        remap,
        |target| new_id_of_old[target as usize],
        &new_blocks,
        &mut new_words,
    )?;
    let adrs = rewrite_adrs(input.adrs, remap, &tables, &mut new_words)?;
    let origins = input
        .origins
        .into_iter()
        .map(|origin| Origin {
            word: remap(origin.word),
            bytecode_index: origin.bytecode_index,
        })
        .collect();
    let stack_maps = input
        .stack_maps
        .into_iter()
        .map(|map| StackMap {
            word: remap(map.word),
            live: map.live,
        })
        .collect();
    let register_locations = input
        .register_locations
        .into_iter()
        .map(|location| RegisterLocation {
            word: remap(location.word),
            register: location.register,
            slot: location.slot,
        })
        .collect();
    let relocations = input
        .relocations
        .into_iter()
        .map(|relocation| Relocation {
            word: remap(relocation.word),
            symbol: relocation.symbol,
            kind: relocation.kind,
        })
        .collect();
    let calls = input
        .calls
        .into_iter()
        .map(|call| DirectCall {
            word: remap(call.word),
            symbol: call.symbol,
            external: call.external,
        })
        .collect();
    let tail_calls = input
        .tail_calls
        .into_iter()
        .map(|call| DirectCall {
            word: remap(call.word),
            symbol: call.symbol,
            external: call.external,
        })
        .collect();

    Ok(LinkInput {
        bytes: encode_bytes(&new_words),
        blocks: new_blocks,
        origins,
        stack_maps,
        register_locations,
        relocations,
        calls,
        tail_calls,
        tables,
        adrs,
    })
}

/// Run the layout pass, then the compaction and fixup pass.
pub fn link_layout(input: LinkInput) -> Result<Linked, LinkError> {
    link(layout_blocks(input)?)
}

fn expand_site(site: Site, from: usize, target: usize) -> Result<[u32; 2], LinkError> {
    match site.kind {
        SiteKind::Cond(condition) => conditional_expansion(condition, from, target),
        SiteKind::Cbz {
            register,
            width,
            non_zero,
        } => {
            let skip = cbz(register, 8, width, !non_zero).map_err(|_| LinkError::BranchTooFar {
                word: site.word,
                distance: 8,
            })?;
            let distance = (target as i64 - (from as i64 + 1)) * 4;
            let far = b(distance).map_err(|_| LinkError::BranchTooFar {
                word: site.word,
                distance,
            })?;
            Ok([skip, far])
        }
        SiteKind::Branch => Err(LinkError::Unsupported(site.word)),
    }
}

/// Expand conditional branches outside `options`'s compact range.
///
/// This runs on a linked stream, after the branch fixup pass. The inserted
/// pair is an inverted conditional that skips an unconditional branch; all
/// block offsets, metadata, veneers, literals and relocation records are
/// remapped from the old word stream to the expanded one.
pub fn relax_linked(linked: Linked, options: LinkOptions) -> Result<Linked, LinkError> {
    let word_total = word_count(&linked.bytes)?;
    if linked.blocks.is_empty() {
        return Err(LinkError::BlockOrder);
    }
    for offset in &linked.blocks {
        if *offset % 4 != 0 || (*offset as usize) / 4 >= word_total {
            return Err(LinkError::Block(*offset));
        }
    }
    let words = words(&linked.bytes);
    let code_end = linked
        .tables
        .first()
        .map_or(words.len(), |table| table.base_word);
    let sites = collect_sites(&linked.blocks, &words, code_end, true)?;
    let cap = i64::from(options.conditional_range_words);
    let mut expanded = BTreeSet::new();
    for site in sites.values() {
        if matches!(site.kind, SiteKind::Branch) {
            continue;
        }
        let target = (linked.blocks[site.target] as usize) / 4;
        let distance = (target as i64 - site.word as i64).abs();
        if distance > cap {
            expanded.insert(site.word);
        }
    }
    let branch_cap = i64::from(options.branch_range_words);
    let mut far_branches = Vec::new();
    for site in sites.values() {
        if matches!(site.kind, SiteKind::Branch) {
            let target = (linked.blocks[site.target] as usize) / 4;
            let distance = (target as i64 - site.word as i64).abs();
            if distance > branch_cap {
                far_branches.push((site.word, site.target));
            }
        }
    }
    let far_words: BTreeSet<usize> = far_branches.iter().map(|(word, _)| *word).collect();
    if expanded.is_empty() && far_branches.is_empty() {
        return Ok(linked);
    }
    let mut prefix = vec![0usize; words.len() + 1];
    for word in 0..words.len() {
        prefix[word + 1] = prefix[word] + usize::from(expanded.contains(&word));
    }
    let remap = |word: usize| word + prefix[word];
    let mut new_words = Vec::with_capacity(words.len() + expanded.len());
    for (word, instruction) in words.iter().copied().enumerate() {
        if expanded.contains(&word) {
            let site = sites[&word];
            let target_old = (linked.blocks[site.target] as usize) / 4;
            new_words.extend_from_slice(&expand_site(site, remap(word), remap(target_old))?);
        } else {
            new_words.push(instruction);
        }
    }
    for site in sites.values() {
        if expanded.contains(&site.word) || far_words.contains(&site.word) {
            continue;
        }
        let word = remap(site.word);
        let target = remap((linked.blocks[site.target] as usize) / 4);
        new_words[word] = encode_site(*site, word, target)?;
    }
    let blocks = linked
        .blocks
        .iter()
        .map(|offset| {
            let word = (*offset as usize) / 4;
            u32::try_from(remap(word) * 4).map_err(|_| LinkError::Block(*offset))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let tables = rewrite_tables(
        linked.tables,
        remap,
        |target| target,
        &blocks,
        &mut new_words,
    )?;
    let adrs = rewrite_adrs(linked.adrs, remap, &tables, &mut new_words)?;
    let origins = linked
        .origins
        .into_iter()
        .map(|origin| Origin {
            word: remap(origin.word),
            bytecode_index: origin.bytecode_index,
        })
        .collect();
    let stack_maps = linked
        .stack_maps
        .into_iter()
        .map(|map| StackMap {
            word: remap(map.word),
            live: map.live,
        })
        .collect();
    let register_locations = linked
        .register_locations
        .into_iter()
        .map(|location| RegisterLocation {
            word: remap(location.word),
            register: location.register,
            slot: location.slot,
        })
        .collect();
    let relocations = linked
        .relocations
        .into_iter()
        .map(|relocation| Relocation {
            word: remap(relocation.word),
            symbol: relocation.symbol,
            kind: relocation.kind,
        })
        .collect();
    let veneers = linked
        .veneers
        .into_iter()
        .map(|veneer| VeneerRecord {
            call_word: remap(veneer.call_word),
            veneer_word: remap(veneer.veneer_word),
            symbol: veneer.symbol,
        })
        .collect();
    let tail_veneers = linked
        .tail_veneers
        .into_iter()
        .map(|veneer| VeneerRecord {
            call_word: remap(veneer.call_word),
            veneer_word: remap(veneer.veneer_word),
            symbol: veneer.symbol,
        })
        .collect();
    let literals = linked
        .literals
        .into_iter()
        .map(|literal| LiteralRecord {
            word: remap(literal.word),
            symbol: literal.symbol,
        })
        .collect();
    let mut local_veneers: Vec<LocalVeneerRecord> = linked
        .local_veneers
        .into_iter()
        .map(|veneer| LocalVeneerRecord {
            branch_word: remap(veneer.branch_word),
            veneer_word: remap(veneer.veneer_word),
            target_block: veneer.target_block,
        })
        .collect();
    let mut trampolines: BTreeMap<usize, usize> = BTreeMap::new();
    for &(old_word, target) in &far_branches {
        let branch_word = remap(old_word);
        let veneer_word = if let Some(&word) = trampolines.get(&target) {
            word
        } else {
            let word = new_words.len();
            new_words.push(0);
            let target_word = (blocks[target] as usize) / 4;
            let distance = (target_word as i64 - word as i64) * 4;
            new_words[word] = b(distance).map_err(|_| LinkError::BranchTooFar {
                word: branch_word,
                distance,
            })?;
            trampolines.insert(target, word);
            word
        };
        let distance = (veneer_word as i64 - branch_word as i64) * 4;
        new_words[branch_word] = b(distance).map_err(|_| LinkError::BranchTooFar {
            word: branch_word,
            distance,
        })?;
        local_veneers.push(LocalVeneerRecord {
            branch_word,
            veneer_word,
            target_block: target as u32,
        });
    }
    let mut branches: Vec<BranchRecord> = linked
        .branches
        .into_iter()
        .filter(|branch| !expanded.contains(&branch.word) && !far_words.contains(&branch.word))
        .map(|branch| BranchRecord {
            word: remap(branch.word),
            form: branch.form,
        })
        .collect();
    for word in &expanded {
        branches.push(BranchRecord {
            word: remap(*word),
            form: BranchForm::Expanded,
        });
    }
    for (word, _) in &far_branches {
        branches.push(BranchRecord {
            word: remap(*word),
            form: BranchForm::Trampolined,
        });
    }
    branches.sort_by_key(|record| record.word);
    let linked = Linked {
        bytes: encode_bytes(&new_words),
        blocks,
        origins,
        stack_maps,
        register_locations,
        relocations,
        branches,
        veneers,
        tail_veneers,
        local_veneers,
        literals,
        tables,
        adrs,
    };
    validate_linked(&linked)?;
    Ok(linked)
}

/// Link with explicit relaxation bounds.
pub fn link_with_options(input: LinkInput, options: LinkOptions) -> Result<Linked, LinkError> {
    relax_linked(link_compact(input)?, options)
}

/// Link one emitted procedure layout with the production branch ranges.
pub fn link(input: LinkInput) -> Result<Linked, LinkError> {
    link_with_options(input, LinkOptions::default())
}

fn link_compact(input: LinkInput) -> Result<Linked, LinkError> {
    let word_total = word_count(&input.bytes)?;
    validate_indices(&input, word_total)?;
    if input.blocks.is_empty() {
        return Err(LinkError::BlockOrder);
    }
    for (index, offset) in input.blocks.iter().enumerate() {
        if *offset % 4 != 0 || (*offset as usize) / 4 >= word_total {
            return Err(LinkError::Block(*offset));
        }
        if index > 0 && *offset <= input.blocks[index - 1] {
            return Err(LinkError::BlockOrder);
        }
    }
    let words = words(&input.bytes);
    let code_end = input
        .tables
        .first()
        .map_or(words.len(), |table| table.base_word);
    let mut blocks = input.blocks.clone();
    let mut sites = collect_sites(&blocks, &words, code_end, false)?;

    // Thread one-instruction trampoline blocks.
    let mut threaded = BTreeSet::new();
    for site in sites.values_mut() {
        let mut target = site.target;
        let mut seen = BTreeSet::new();
        loop {
            if !seen.insert(target) {
                return Err(LinkError::ThreadCycle(target as u32));
            }
            let Some(next) = trampoline_target(&blocks, &words, target, code_end)? else {
                break;
            };
            target = next;
            threaded.insert(site.word);
        }
        site.target = target;
    }

    // Cancel or invert branches that target the fallthrough block.
    let mut deleted = BTreeSet::new();
    let mut forms: BTreeMap<usize, BranchForm> = BTreeMap::new();
    for (block_index, _) in blocks.iter().enumerate() {
        let start = (blocks[block_index] as usize) / 4;
        let end = block_end(&blocks, block_index, code_end);
        if end <= start {
            continue;
        }
        let last_word = end - 1;
        let next_block = block_index + 1;
        let last = sites.get(&last_word).copied();
        if let Some(last) = last {
            match last.kind {
                SiteKind::Branch if last.target == next_block => {
                    deleted.insert(last_word);
                    forms.insert(last_word, BranchForm::Deleted);
                    continue;
                }
                SiteKind::Cond(_) | SiteKind::Cbz { .. } if last.target == next_block => {
                    // Both paths reach the fallthrough block; the condition
                    // has no observable effect.
                    deleted.insert(last_word);
                    forms.insert(last_word, BranchForm::Deleted);
                    continue;
                }
                _ => {}
            }
            if end >= start + 2
                && last.kind_is_branch()
                && let Some(mut previous) = sites.get(&(end - 2)).copied()
                && previous.target == next_block
                && !matches!(
                    previous.kind,
                    SiteKind::Branch | SiteKind::Cond(Condition::Al | Condition::Nv)
                )
            {
                // The inverted branch now reaches the old unconditional target.
                previous.kind = invert_site(previous.kind);
                previous.target = last.target;
                sites.insert(previous.word, previous);
                forms.insert(previous.word, BranchForm::Inverted);
                deleted.insert(last_word);
                forms.insert(last_word, BranchForm::Deleted);
            }
        }
    }

    let mut old_to_new = Vec::with_capacity(words.len());
    let mut removed = 0usize;
    for word in 0..words.len() {
        if deleted.contains(&word) {
            // A deleted word's metadata moves to the next surviving word.
            old_to_new.push(word - removed);
            removed += 1;
        } else {
            old_to_new.push(word - removed);
        }
    }
    let new_word_total = words.len() - removed;
    if new_word_total > 0 {
        let last = new_word_total - 1;
        for index in &mut old_to_new {
            *index = (*index).min(last);
        }
    }
    let mut new_words = Vec::with_capacity(new_word_total);
    for (word, instruction) in words.iter().copied().enumerate() {
        if !deleted.contains(&word) {
            new_words.push(instruction);
        }
    }
    for offset in &mut blocks {
        let word = (*offset as usize) / 4;
        *offset = u32::try_from(old_to_new[word] * 4).map_err(|_| LinkError::Block(*offset))?;
    }

    // Rewrite every surviving branch against the compacted layout.
    for site in sites.values().copied() {
        if deleted.contains(&site.word) {
            continue;
        }
        let word = old_to_new[site.word];
        let target = (blocks[site.target] as usize) / 4;
        let encoded = encode_site(site, word, target)?;
        new_words[word] = encoded;
        forms
            .entry(site.word)
            .or_insert(if threaded.contains(&site.word) {
                BranchForm::Retargeted
            } else {
                BranchForm::Compact
            });
    }

    let remap = |word: usize| -> usize { old_to_new[word] };
    let tables = rewrite_tables(
        input.tables,
        remap,
        |target| target,
        &blocks,
        &mut new_words,
    )?;
    let adrs = rewrite_adrs(input.adrs, remap, &tables, &mut new_words)?;
    let origins = input
        .origins
        .into_iter()
        .map(|origin| Origin {
            word: remap(origin.word),
            bytecode_index: origin.bytecode_index,
        })
        .collect();
    let stack_maps = input
        .stack_maps
        .into_iter()
        .map(|map| StackMap {
            word: remap(map.word),
            live: map.live,
        })
        .collect();
    let register_locations = input
        .register_locations
        .into_iter()
        .map(|location| RegisterLocation {
            word: remap(location.word),
            register: location.register,
            slot: location.slot,
        })
        .collect();
    let mut relocations = input
        .relocations
        .into_iter()
        .map(|relocation| {
            if deleted.contains(&relocation.word) {
                return Err(LinkError::RelocationDeleted(relocation.word));
            }
            Ok(Relocation {
                word: remap(relocation.word),
                symbol: relocation.symbol,
                kind: relocation.kind,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut branches: Vec<BranchRecord> = forms
        .into_iter()
        .map(|(word, form)| BranchRecord {
            word: old_to_new[word],
            form,
        })
        .collect();
    branches.sort_by_key(|record| record.word);

    let mut veneers = Vec::new();
    let mut literals = Vec::new();
    let mut veneer_map: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for call in input.calls {
        if deleted.contains(&call.word) {
            return Err(LinkError::RelocationDeleted(call.word));
        }
        let call_word = old_to_new[call.word];
        if call_word >= new_words.len() {
            return Err(LinkError::NotCall(call.word));
        }
        if !matches!(decode_word(new_words[call_word]), Ok(Decoded::Bl { .. })) {
            return Err(LinkError::NotCall(call.word));
        }
        if !call.external {
            continue;
        }
        let (veneer_word, _) =
            if let Some(&(veneer_word, literal_word)) = veneer_map.get(&call.symbol) {
                let distance = (veneer_word as i64 - call_word as i64) * 4;
                if plan_branch(BranchClass::Branch, distance) == BranchPlan::Compact {
                    (veneer_word, literal_word)
                } else {
                    return Err(LinkError::BranchTooFar {
                        word: call_word,
                        distance,
                    });
                }
            } else {
                let veneer_word = new_words.len();
                let distance = (veneer_word as i64 - call_word as i64) * 4;
                if plan_branch(BranchClass::Branch, distance) != BranchPlan::Compact {
                    return Err(LinkError::BranchTooFar {
                        word: call_word,
                        distance,
                    });
                }
                let ldr_word = new_words.len();
                new_words.push(ldr_literal(16, 8).map_err(|_| LinkError::Unsupported(call_word))?);
                new_words.push(br(16).map_err(|_| LinkError::Unsupported(call_word))?);
                let literal_word = new_words.len();
                new_words.push(0);
                new_words.push(0);
                literals.push(LiteralRecord {
                    word: literal_word,
                    symbol: call.symbol,
                });
                relocations.push(Relocation {
                    word: ldr_word,
                    symbol: call.symbol,
                    kind: RelocationKind::Literal19,
                });
                relocations.push(Relocation {
                    word: literal_word,
                    symbol: call.symbol,
                    kind: RelocationKind::Absolute64,
                });
                veneer_map.insert(call.symbol, (veneer_word, literal_word));
                (veneer_word, literal_word)
            };
        let distance = (veneer_word as i64 - call_word as i64) * 4;
        new_words[call_word] = bl(distance).map_err(|_| LinkError::BranchTooFar {
            word: call_word,
            distance,
        })?;
        relocations.push(Relocation {
            word: call_word,
            symbol: call.symbol,
            kind: RelocationKind::Call26,
        });
        veneers.push(VeneerRecord {
            call_word,
            veneer_word,
            symbol: call.symbol,
        });
    }

    let mut tail_veneers = Vec::new();
    let mut tail_veneer_map: BTreeMap<u32, (usize, usize)> = BTreeMap::new();
    for call in input.tail_calls {
        if deleted.contains(&call.word) {
            return Err(LinkError::RelocationDeleted(call.word));
        }
        let call_word = old_to_new[call.word];
        if call_word >= new_words.len() {
            return Err(LinkError::NotTailCall(call.word));
        }
        if !matches!(
            decode_word(new_words[call_word]),
            Ok(Decoded::Branch { .. })
        ) {
            return Err(LinkError::NotTailCall(call.word));
        }
        if !call.external {
            continue;
        }
        let (veneer_word, _) =
            if let Some(&(veneer_word, literal_word)) = tail_veneer_map.get(&call.symbol) {
                let distance = (veneer_word as i64 - call_word as i64) * 4;
                if plan_branch(BranchClass::Branch, distance) == BranchPlan::Compact {
                    (veneer_word, literal_word)
                } else {
                    return Err(LinkError::BranchTooFar {
                        word: call_word,
                        distance,
                    });
                }
            } else {
                let veneer_word = new_words.len();
                let distance = (veneer_word as i64 - call_word as i64) * 4;
                if plan_branch(BranchClass::Branch, distance) != BranchPlan::Compact {
                    return Err(LinkError::BranchTooFar {
                        word: call_word,
                        distance,
                    });
                }
                let ldr_word = new_words.len();
                new_words.push(ldr_literal(16, 8).map_err(|_| LinkError::Unsupported(call_word))?);
                new_words.push(br(16).map_err(|_| LinkError::Unsupported(call_word))?);
                let literal_word = new_words.len();
                new_words.push(0);
                new_words.push(0);
                literals.push(LiteralRecord {
                    word: literal_word,
                    symbol: call.symbol,
                });
                relocations.push(Relocation {
                    word: ldr_word,
                    symbol: call.symbol,
                    kind: RelocationKind::Literal19,
                });
                relocations.push(Relocation {
                    word: literal_word,
                    symbol: call.symbol,
                    kind: RelocationKind::Absolute64,
                });
                tail_veneer_map.insert(call.symbol, (veneer_word, literal_word));
                (veneer_word, literal_word)
            };
        let distance = (veneer_word as i64 - call_word as i64) * 4;
        new_words[call_word] = b(distance).map_err(|_| LinkError::BranchTooFar {
            word: call_word,
            distance,
        })?;
        relocations.push(Relocation {
            word: call_word,
            symbol: call.symbol,
            kind: RelocationKind::Tail26,
        });
        tail_veneers.push(VeneerRecord {
            call_word,
            veneer_word,
            symbol: call.symbol,
        });
    }

    let linked = Linked {
        bytes: encode_bytes(&new_words),
        blocks,
        origins,
        stack_maps,
        register_locations,
        relocations,
        branches,
        veneers,
        tail_veneers,
        local_veneers: Vec::new(),
        literals,
        tables,
        adrs,
    };
    validate_linked(&linked)?;
    Ok(linked)
}

impl Site {
    fn kind_is_branch(self) -> bool {
        matches!(self.kind, SiteKind::Branch)
    }
}

fn invert_site(kind: SiteKind) -> SiteKind {
    match kind {
        SiteKind::Cond(condition) => SiteKind::Cond(invert(condition)),
        SiteKind::Cbz {
            register,
            width,
            non_zero,
        } => SiteKind::Cbz {
            register,
            width,
            non_zero: !non_zero,
        },
        SiteKind::Branch => SiteKind::Branch,
    }
}
