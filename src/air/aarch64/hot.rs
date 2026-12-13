// SPDX-License-Identifier: BSD-3-Clause
//! Bounded hot block layout over a linked model.
//!
//! Edge weights choose which successor should follow a block. A conditional
//! whose hot edge becomes the next block is inverted so the hot path falls
//! through and the cold edge gets an explicit branch. This module only
//! decodes the linked model and reports a plan and metrics; it emits no
//! bytes and creates no executable memory.

use std::collections::{BTreeMap, BTreeSet};

use super::decoder::{Decoded, decode_word};
use super::link::Linked;

/// One weighted successor edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeWeight {
    pub from: u32,
    pub to: u32,
    pub weight: u32,
}

/// Bounds for a hot layout pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotOptions {
    pub max_blocks: u32,
    pub max_words: u32,
}

impl Default for HotOptions {
    fn default() -> Self {
        Self {
            max_blocks: 1 << 12,
            max_words: 1 << 20,
        }
    }
}

/// One block in the hot layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotBlockPlan {
    pub block: u32,
    pub index: u32,
    pub successors: Vec<u32>,
    /// The conditional branch target before inversion, if any.
    pub branch_target: Option<u32>,
    /// The implicit fallthrough successor before inversion, if any.
    pub fallthrough: Option<u32>,
    pub hot: Option<u32>,
    pub cold: Option<u32>,
    pub inverted: bool,
    pub cold_fallback: bool,
}

/// Counts for one bounded hot layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotMetrics {
    pub block_words: usize,
    pub code_bytes: usize,
    pub total_bytes: usize,
    pub fallthroughs: usize,
    pub jumps: usize,
    pub branches: usize,
    pub inversions: usize,
    pub cold_fallbacks: usize,
    pub veneers: usize,
}

/// A bounded hot layout plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HotLayout {
    pub order: Vec<u32>,
    pub blocks: Vec<HotBlockPlan>,
    pub metrics: HotMetrics,
}

/// Why a hot layout was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotError {
    Empty,
    TooManyBlocks { count: usize, max: u32 },
    TooManyWords { words: usize, max: u32 },
    UnknownBlock(u32),
    UnknownEdge { from: u32, to: u32 },
    UnknownTarget(u32),
    DuplicateBlock(u32),
}

impl std::fmt::Display for HotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "the linked model has no blocks"),
            Self::TooManyBlocks { count, max } => {
                write!(f, "block count {count} exceeds the bound {max}")
            }
            Self::TooManyWords { words, max } => {
                write!(f, "word count {words} exceeds the bound {max}")
            }
            Self::UnknownBlock(block) => write!(f, "edge names unknown block {block}"),
            Self::UnknownEdge { from, to } => write!(f, "no edge {from} -> {to}"),
            Self::UnknownTarget(block) => write!(f, "block {block} branches to no block"),
            Self::DuplicateBlock(block) => write!(f, "block {block} appears twice"),
        }
    }
}

impl std::error::Error for HotError {}

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn code_end(linked: &Linked) -> usize {
    let total = linked.words();
    linked
        .veneers
        .iter()
        .map(|veneer| veneer.veneer_word)
        .chain(linked.tail_veneers.iter().map(|veneer| veneer.veneer_word))
        .chain(linked.local_veneers.iter().map(|veneer| veneer.veneer_word))
        .chain(linked.literals.iter().map(|literal| literal.word))
        .chain(linked.tables.iter().map(|table| table.base_word))
        .min()
        .unwrap_or(total)
}

fn block_of(linked: &Linked, word: usize) -> Option<usize> {
    let byte = word.checked_mul(4)?;
    let target = u32::try_from(byte).ok()?;
    linked.blocks.iter().position(|offset| *offset == target)
}

fn local_target(linked: &Linked, word: usize) -> Option<u32> {
    linked
        .local_veneers
        .iter()
        .find(|veneer| veneer.branch_word == word)
        .map(|veneer| veneer.target_block)
}

fn branch_target(linked: &Linked, word: usize, offset: i64) -> Result<u32, HotError> {
    let target = i64::try_from(word)
        .ok()
        .and_then(|word| word.checked_mul(4))
        .and_then(|byte| byte.checked_add(offset))
        .ok_or(HotError::UnknownTarget(word as u32))?;
    if target < 0 || target % 4 != 0 {
        return Err(HotError::UnknownTarget(word as u32));
    }
    let target_word = usize::try_from(target / 4).map_err(|_| HotError::UnknownTarget(0))?;
    if let Some(block) = block_of(linked, target_word) {
        return Ok(block as u32);
    }
    local_target(linked, word).ok_or(HotError::UnknownTarget(target_word as u32))
}

fn successors(linked: &Linked) -> Result<Vec<HotBlockPlan>, HotError> {
    let stream = words(&linked.bytes);
    let end = code_end(linked);
    let mut plans = Vec::with_capacity(linked.blocks.len());
    for (index, offset) in linked.blocks.iter().enumerate() {
        let start = (*offset as usize) / 4;
        let stop = linked
            .blocks
            .get(index + 1)
            .map_or(end, |next| (*next as usize) / 4);
        if start >= end || stop < start || stop > stream.len() {
            return Err(HotError::UnknownBlock(index as u32));
        }
        let mut plan = HotBlockPlan {
            block: index as u32,
            index: 0,
            successors: Vec::new(),
            branch_target: None,
            fallthrough: None,
            hot: None,
            cold: None,
            inverted: false,
            cold_fallback: false,
        };
        if start < stop {
            match decode_word(stream[stop - 1]) {
                Ok(Decoded::Branch { offset }) => {
                    plan.successors
                        .push(branch_target(linked, stop - 1, offset)?);
                }
                Ok(Decoded::BranchCond { offset, .. }) | Ok(Decoded::Cbz { offset, .. }) => {
                    let target = branch_target(linked, stop - 1, offset)?;
                    plan.branch_target = Some(target);
                    plan.successors.push(target);
                    if index + 1 < linked.blocks.len() {
                        plan.fallthrough = Some((index + 1) as u32);
                        plan.successors.push((index + 1) as u32);
                    }
                }
                Ok(Decoded::Ret) | Ok(Decoded::Br { .. }) => {}
                _ if index + 1 < linked.blocks.len() => {
                    plan.fallthrough = Some((index + 1) as u32);
                    plan.successors.push((index + 1) as u32);
                }
                _ => {}
            }
        }
        plan.successors.sort_unstable();
        plan.successors.dedup();
        plans.push(plan);
    }
    Ok(plans)
}

/// Enumerate the block edges visible in a linked model.
pub fn hot_edges(linked: &Linked) -> Result<Vec<(u32, u32)>, HotError> {
    let plans = successors(linked)?;
    Ok(plans
        .iter()
        .flat_map(|plan| plan.successors.iter().map(|to| (plan.block, *to)))
        .collect())
}

/// Build a bounded hot layout from linked blocks and edge weights.
pub fn hot_layout(
    linked: &Linked,
    weights: &[EdgeWeight],
    options: HotOptions,
) -> Result<HotLayout, HotError> {
    if linked.blocks.is_empty() {
        return Err(HotError::Empty);
    }
    if linked.blocks.len() > options.max_blocks as usize {
        return Err(HotError::TooManyBlocks {
            count: linked.blocks.len(),
            max: options.max_blocks,
        });
    }
    if linked.words() > options.max_words as usize {
        return Err(HotError::TooManyWords {
            words: linked.words(),
            max: options.max_words,
        });
    }
    let mut plans = successors(linked)?;
    let edges: BTreeSet<(u32, u32)> = plans
        .iter()
        .flat_map(|plan| plan.successors.iter().map(|to| (plan.block, *to)))
        .collect();
    let mut frequency: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for edge in weights {
        if edge.from as usize >= plans.len() || edge.to as usize >= plans.len() {
            return Err(HotError::UnknownBlock(edge.from.max(edge.to)));
        }
        if !edges.contains(&(edge.from, edge.to)) {
            return Err(HotError::UnknownEdge {
                from: edge.from,
                to: edge.to,
            });
        }
        *frequency.entry((edge.from, edge.to)).or_insert(0) += edge.weight;
    }
    for plan in &mut plans {
        if plan.successors.len() == 1 {
            plan.hot = Some(plan.successors[0]);
        } else if plan.successors.len() >= 2 {
            let mut sorted = plan.successors.clone();
            sorted.sort_by_key(|to| {
                (
                    std::cmp::Reverse(frequency.get(&(plan.block, *to)).copied().unwrap_or(0)),
                    *to,
                )
            });
            plan.hot = Some(sorted[0]);
            plan.cold = Some(sorted[1]);
        }
    }

    let mut order = Vec::with_capacity(plans.len());
    let mut placed = BTreeSet::new();
    order.push(0u32);
    placed.insert(0usize);
    while order.len() < plans.len() {
        let current = *order.last().unwrap() as usize;
        let mut next = plans[current]
            .hot
            .into_iter()
            .chain(plans[current].cold)
            .map(|block| block as usize)
            .find(|block| !placed.contains(block));
        if next.is_none() {
            next = (0..plans.len())
                .filter(|block| !placed.contains(block))
                .max_by_key(|block| {
                    let incoming = frequency
                        .iter()
                        .filter(|((_, to), _)| *to as usize == *block)
                        .map(|(_, weight)| *weight)
                        .max()
                        .unwrap_or(0);
                    (incoming, std::cmp::Reverse(*block))
                });
        }
        let Some(next) = next else {
            return Err(HotError::DuplicateBlock(current as u32));
        };
        order.push(next as u32);
        placed.insert(next);
    }
    let mut index_of = vec![0u32; plans.len()];
    for (index, block) in order.iter().enumerate() {
        index_of[*block as usize] = index as u32;
        plans[*block as usize].index = index as u32;
    }

    let mut metrics = HotMetrics {
        block_words: 0,
        code_bytes: 0,
        total_bytes: linked.bytes.len(),
        fallthroughs: 0,
        jumps: 0,
        branches: 0,
        inversions: 0,
        cold_fallbacks: 0,
        veneers: linked.veneers.len() + linked.tail_veneers.len() + linked.local_veneers.len(),
    };
    let end = code_end(linked);
    for (index, plan) in plans.iter_mut().enumerate() {
        let start = (linked.blocks[index] as usize) / 4;
        let stop = linked
            .blocks
            .get(index + 1)
            .map_or(end, |next| (*next as usize) / 4);
        metrics.block_words += stop.saturating_sub(start);
        let next = order.get(plan.index as usize + 1).copied();
        if plan.successors.is_empty() {
            continue;
        }
        if plan.successors.len() == 1 {
            if next == plan.hot {
                metrics.fallthroughs += 1;
            } else {
                metrics.jumps += 1;
                metrics.branches += 1;
            }
            continue;
        }
        let hot_next = next == plan.hot;
        let cold_next = next == plan.cold;
        if hot_next {
            metrics.fallthroughs += 1;
            if plan.branch_target == plan.hot {
                plan.inverted = true;
                plan.cold_fallback = true;
                metrics.inversions += 1;
                metrics.cold_fallbacks += 1;
                metrics.jumps += 1;
                metrics.branches += 2;
            } else {
                metrics.jumps += 1;
                metrics.branches += 1;
            }
        } else if cold_next {
            metrics.fallthroughs += 1;
            if plan.branch_target == plan.cold {
                plan.inverted = true;
                metrics.inversions += 1;
            }
            metrics.jumps += 1;
            metrics.branches += 1;
        } else {
            plan.cold_fallback = true;
            metrics.jumps += 2;
            metrics.branches += 2;
            metrics.cold_fallbacks += 1;
        }
    }
    metrics.code_bytes = metrics.block_words * 4;
    Ok(HotLayout {
        order,
        blocks: plans,
        metrics,
    })
}
