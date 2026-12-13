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
use super::encoding::{Condition, b, b_cond, bl, br, cbz, invert, ldr_literal};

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
    /// A `bl`/`b` word that needs a 26-bit displacement.
    Call26,
    /// A literal load that needs a 19-bit word displacement.
    Literal19,
    /// Absolute address stored in a two-word veneer literal.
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
        }
    }

    #[must_use]
    pub fn from_lowering(lowering: &super::lower::Lowering) -> Self {
        Self::new(lowering.bytes.clone(), lowering.block_offsets.clone())
    }
}

/// How one branch was handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchForm {
    Compact,
    Deleted,
    Inverted,
    Retargeted,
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
    pub literals: Vec<LiteralRecord>,
}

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

fn block_end(blocks: &[u32], index: usize, words: usize) -> usize {
    blocks
        .get(index + 1)
        .map_or(words, |offset| (*offset as usize) / 4)
}

fn trampoline_target(
    blocks: &[u32],
    words: &[u32],
    index: usize,
) -> Result<Option<usize>, LinkError> {
    let start = (blocks[index] as usize) / 4;
    let end = block_end(blocks, index, words.len());
    if end != start + 1 {
        return Ok(None);
    }
    match decode_word(words[start]) {
        Ok(Decoded::Branch { offset }) => {
            let target = u32::try_from(start as i64 * 4 + offset)
                .map_err(|_| LinkError::Unsupported(start))?;
            Ok(block_of(blocks, target))
        }
        _ => Ok(None),
    }
}

fn collect_sites(blocks: &[u32], words: &[u32]) -> Result<BTreeMap<usize, Site>, LinkError> {
    let mut sites = BTreeMap::new();
    for (word, instruction) in words.iter().copied().enumerate() {
        let kind = match decode_word(instruction) {
            Ok(Decoded::Branch { .. }) => SiteKind::Branch,
            Ok(Decoded::BranchCond { condition, .. }) => {
                SiteKind::Cond(condition_from_bits(condition).ok_or(LinkError::Unsupported(word))?)
            }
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
        let target =
            u32::try_from(word as i64 * 4 + offset).map_err(|_| LinkError::Unsupported(word))?;
        let target_block =
            block_of(blocks, target).ok_or(LinkError::UnknownTarget { word, target })?;
        sites.insert(
            word,
            Site {
                word,
                kind,
                target: target_block,
            },
        );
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

/// Link one emitted procedure layout.
pub fn link(input: LinkInput) -> Result<Linked, LinkError> {
    let word_total = word_count(&input.bytes)?;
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
    let records = input
        .origins
        .iter()
        .map(|v| v.word)
        .chain(input.stack_maps.iter().map(|v| v.word))
        .chain(input.register_locations.iter().map(|v| v.word))
        .chain(input.relocations.iter().map(|v| v.word));
    for word in records {
        if word >= word_total {
            return Err(LinkError::Metadata(word));
        }
    }
    for call in &input.calls {
        if call.word >= word_total {
            return Err(LinkError::NotCall(call.word));
        }
    }
    let words = words(&input.bytes);
    let mut blocks = input.blocks.clone();
    let mut sites = collect_sites(&blocks, &words)?;

    // Thread one-instruction trampoline blocks.
    let mut threaded = BTreeSet::new();
    for site in sites.values_mut() {
        let mut target = site.target;
        let mut seen = BTreeSet::new();
        loop {
            if !seen.insert(target) {
                return Err(LinkError::ThreadCycle(target as u32));
            }
            let Some(next) = trampoline_target(&blocks, &words, target)? else {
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
        let end = block_end(&blocks, block_index, words.len());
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
        let veneer_word = new_words.len();
        let distance = (veneer_word as i64 - call_word as i64) * 4;
        if plan_branch(BranchClass::Branch, distance) != BranchPlan::Compact {
            return Err(LinkError::BranchTooFar {
                word: call_word,
                distance,
            });
        }
        new_words[call_word] = bl(distance).map_err(|_| LinkError::BranchTooFar {
            word: call_word,
            distance,
        })?;
        new_words.push(ldr_literal(16, 8).map_err(|_| LinkError::Unsupported(call_word))?);
        // BL at the original call site already supplied the return PC.
        new_words.push(br(16).map_err(|_| LinkError::Unsupported(call_word))?);
        let literal_word = new_words.len();
        new_words.push(0);
        new_words.push(0);
        veneers.push(VeneerRecord {
            call_word,
            veneer_word,
            symbol: call.symbol,
        });
        literals.push(LiteralRecord {
            word: literal_word,
            symbol: call.symbol,
        });
        relocations.push(Relocation {
            word: literal_word,
            symbol: call.symbol,
            kind: RelocationKind::Absolute64,
        });
    }

    Ok(Linked {
        bytes: encode_bytes(&new_words),
        blocks,
        origins,
        stack_maps,
        register_locations,
        relocations,
        branches,
        veneers,
        literals,
    })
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
