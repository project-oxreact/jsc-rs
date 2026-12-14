// SPDX-License-Identifier: BSD-3-Clause
//! Bytecode offsets are block-relative, including width prefixes. Text
//! coordinates are relative to the owning script or module. The VM retains
//! captures, extra actual arguments and pending exceptions independently.

use super::{BlockLayout, LinkedSite};
use crate::baseline::safepoint::{Layout, MapError, RootMap, Slot};
use crate::bytecode::{DecodeError, instructions};
use crate::interpreter::FIRST_ARGUMENT;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;

mod effects;
mod origin;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    Decode(DecodeError),
    Invalid(usize),
    Unsupported(usize),
    Limit,
    Frame(MapError),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Decode(err) => write!(f, "{err}"),
            Self::Invalid(pc) => write!(f, "invalid layout at byte {pc}"),
            Self::Unsupported(pc) => write!(f, "unsupported frame operation at byte {pc}"),
            Self::Limit => f.write_str("tier map work limit exceeded"),
            Self::Frame(err) => write!(f, "invalid baseline frame ({err:?})"),
        }
    }
}

impl std::error::Error for LinkError {}

impl From<DecodeError> for LinkError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourcePoint {
    /// Zero-based UTF-16 offset and one-based line and UTF-16 column.
    pub offset: usize,
    pub line: usize,
    pub column: usize,
}

/// Registers use the engine's signed numbering. Negative registers are
/// locals (!reg is the slot). Non-negative inputs are arguments or header
/// words. Constant pool references need no frame storage.
#[derive(Debug, PartialEq, Eq)]
pub struct TierSite<'a> {
    pub instruction: LinkedSite<'a>,
    pub location: Option<SourcePoint>,
    pub fallthrough: Option<usize>,
    pub out_of_line: bool,
    /// Innermost applicable unwind edge, with the exception destination.
    pub handler: Option<(usize, i32)>,
    pub uses: Vec<i32>,
    /// Explicit writes on normal completion. Entry initializes the frame.
    pub defs: Vec<i32>,
    pub live_in: Vec<i32>,
    pub reachable: bool,
}

impl TierSite<'_> {
    pub fn is_backedge(&self) -> bool {
        self.instruction
            .branch_target
            .is_some_and(|pc| pc <= self.instruction.pc.start)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct TierMap<'a> {
    pub sites: Vec<TierSite<'a>>,
    /// Disjoint byte ranges for each virtual register's before-use set.
    /// A PC within an instruction is never a legal entry point.
    pub live_ranges: BTreeMap<i32, Vec<Range<usize>>>,
    pub captured: &'a [usize],
    locals: usize,
    parameters: usize,
    dynamic_scope: bool,
    aliased_arguments: bool,
}

impl<'a> TierMap<'a> {
    pub fn at(&self, pc: usize) -> Option<&TierSite<'a>> {
        self.sites
            .binary_search_by_key(&pc, |s| s.instruction.pc.start)
            .ok()
            .map(|i| &self.sites[i])
    }

    /// All checkpoints in the same instruction share the source origin.
    /// Register maps, unlike source lookups, are for instruction entry only.
    pub fn origin(&self, pc: usize, checkpoint: usize) -> Option<(&'a str, SourcePoint)> {
        let site = self.at(pc)?;
        site.instruction.opcode.checkpoint_names().get(checkpoint)?;
        Some((site.instruction.source_id?, site.location?))
    }

    /// Convert to the Baseline owner's materialized-frame map. Retain the
    /// frame header, aliased formals and lexical captures even when dead
    /// in local dataflow. Extra actuals remain in VM-managed storage.
    /// Direct eval can observe runtime-selected bindings, so the consumer
    /// must retain that frame instead of using a reduced map.
    pub fn root_map(&self, pc: usize) -> Result<RootMap, LinkError> {
        let site = self
            .at(pc)
            .filter(|s| s.reachable)
            .ok_or(LinkError::Invalid(pc))?;
        if self.dynamic_scope {
            return Err(LinkError::Unsupported(pc));
        }
        let layout = Layout::new(self.locals, FIRST_ARGUMENT + self.parameters, 0)
            .map_err(LinkError::Frame)?;
        let pinned = if self.aliased_arguments {
            FIRST_ARGUMENT + self.parameters
        } else {
            FIRST_ARGUMENT
        };
        let mut slots: Vec<_> = (0..pinned).map(Slot::Argument).collect();
        for &reg in &site.live_in {
            if reg < 0 {
                slots.push(Slot::Local((!reg) as usize));
            } else if reg >= pinned as i32 {
                slots.push(Slot::Argument(reg as usize));
            }
        }
        for &slot in self.captured {
            if site.live_in.binary_search(&!(slot as i32)).is_err() {
                slots.push(Slot::Local(slot));
            }
        }
        RootMap::new(layout, &slots).map_err(LinkError::Frame)
    }
}

fn charge(left: &mut usize, amount: usize) -> Result<(), LinkError> {
    *left = left.checked_sub(amount).ok_or(LinkError::Limit)?;
    Ok(())
}

impl<'a> BlockLayout<'a> {
    /// Create an isolated analysis. Charge the caller's work budget for
    /// bytecode, source indexing, graph edges and propagated registers.
    /// Invalid jumps, unknown effects or exhaustion publish no partial map.
    pub fn tier_map(&self, mut work: usize) -> Result<TierMap<'a>, LinkError> {
        charge(&mut work, self.bytes.len())?;
        charge(&mut work, self.captured.len())?;
        if self.locals > i32::MAX as usize
            || self.parameters > crate::bytecode::FIRST_CONSTANT_REGISTER as usize - FIRST_ARGUMENT
            || self.captured.iter().any(|&n| n >= self.locals)
            || self.captured.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(LinkError::Invalid(0));
        }
        let mut linked = self.linked_sites()?;
        let mut origins = origin::Origins::new(self, &mut work)?;
        let mut sites = Vec::with_capacity(linked.len());
        for (mut instruction, op) in linked.drain(..).zip(instructions(self.bytes)) {
            let pc = instruction.pc.start;
            let op = op?;
            let jump = self.out_of_line.get(&pc);
            if jump.is_some()
                && (jump == Some(&0)
                    || !op
                        .operands()
                        .any(|v| v.value == crate::bytecode::Value::BranchOffset(0)))
            {
                return Err(LinkError::Invalid(pc));
            }
            let location = origins.resolve(&mut instruction)?;
            let action = effects::decode(self, op, &mut work)?;
            let fallthrough = (!matches!(
                instruction.opcode.name,
                "op_ret" | "op_jmp" | "op_throw" | "op_throw_static_error" | "op_unreachable"
            ))
            .then_some(instruction.pc.end);
            let mut handler = None;
            if action.may_throw {
                for h in &self.handlers {
                    charge(&mut work, 1)?;
                    if h.protected.contains(&pc) {
                        handler = Some((h.target, h.binding));
                        break;
                    }
                }
            }
            sites.push(TierSite {
                instruction,
                location,
                fallthrough,
                handler,
                out_of_line: jump.is_some(),
                uses: action.uses,
                defs: action.defs,
                live_in: Vec::new(),
                reachable: false,
            });
        }
        if sites.is_empty()
            || sites.iter().filter(|s| s.out_of_line).count() != self.out_of_line.len()
        {
            return Err(LinkError::Invalid(0));
        }
        let index = |pc| {
            sites
                .binary_search_by_key(&pc, |s| s.instruction.pc.start)
                .map_err(|_| LinkError::Invalid(pc))
        };
        for range in self.ranges {
            index(range.bytecode.start as usize)?;
            if range.bytecode.end as usize != self.bytes.len() {
                index(range.bytecode.end as usize)?;
            }
        }
        for h in &self.handlers {
            index(h.protected.start)?;
            if h.protected.end != self.bytes.len() {
                index(h.protected.end)?;
            }
            index(h.target)?;
            if h.protected.start > h.protected.end
                || h.temporaries.end > self.locals
                || h.temporaries.start > h.temporaries.end
                || h.binding >= 0
                || (!h.binding) as usize >= self.locals
            {
                return Err(LinkError::Invalid(h.target));
            }
        }
        let mut edges = Vec::with_capacity(sites.len());
        let mut predecessors = vec![Vec::new(); sites.len()];
        for (i, site) in sites.iter().enumerate() {
            let next = [
                site.instruction.branch_target,
                site.fallthrough,
                site.handler.map(|h| h.0),
            ];
            let mut targets = [None; 3];
            for (j, target) in next.into_iter().enumerate() {
                if let Some(pc) = target {
                    let to = index(pc)?;
                    targets[j] = Some(to);
                    predecessors[to].push(i);
                }
            }
            edges.push(targets);
        }
        solve(&mut sites, &edges, &predecessors, &mut work)?;
        let mut live_ranges: BTreeMap<i32, Vec<Range<usize>>> = BTreeMap::new();
        for site in &sites {
            for &reg in &site.live_in {
                let ranges = live_ranges.entry(reg).or_default();
                let pc = &site.instruction.pc;
                if let Some(last) = ranges.last_mut().filter(|r| r.end == pc.start) {
                    last.end = pc.end;
                } else {
                    ranges.push(pc.clone());
                }
            }
        }
        let aliased_arguments = sites.iter().any(|s| {
            matches!(
                s.instruction.opcode.name,
                "op_create_direct_arguments"
                    | "op_get_from_arguments"
                    | "op_put_to_arguments"
                    | "op_get_argument"
            )
        });
        Ok(TierMap {
            aliased_arguments,
            sites,
            live_ranges,
            captured: self.captured,
            locals: self.locals,
            parameters: self.parameters,
            dynamic_scope: !self.eval_sites.is_empty(),
        })
    }
}

fn solve(
    sites: &mut [TierSite<'_>],
    edges: &[[Option<usize>; 3]],
    predecessors: &[Vec<usize>],
    work: &mut usize,
) -> Result<(), LinkError> {
    let mut stack = vec![0];
    while let Some(i) = stack.pop() {
        if !std::mem::replace(&mut sites[i].reachable, true) {
            stack.extend(edges[i].iter().flatten());
        }
    }
    let mut queued: Vec<_> = sites.iter().map(|s| s.reachable).collect();
    let mut queue: VecDeque<_> = (0..sites.len()).rev().filter(|&i| queued[i]).collect();
    while let Some(i) = queue.pop_front() {
        queued[i] = false;
        let site = &sites[i];
        charge(work, 1 + site.uses.len())?;
        let mut live: BTreeSet<_> = site.uses.iter().copied().collect();
        for (edge, &to) in edges[i].iter().enumerate() {
            let Some(to) = to else { continue };
            charge(work, 1 + sites[to].live_in.len())?;
            // A throw bypasses the normal destination write. The unwinder
            // defines the catch binding before running its first instruction.
            live.extend(sites[to].live_in.iter().copied().filter(|&r| {
                if edge == 2 {
                    site.handler.is_none_or(|(_, dst)| dst != r)
                } else {
                    !(r < 0 && site.instruction.opcode.name == "op_enter")
                        && !site.defs.contains(&r)
                }
            }));
        }
        // The transfer is monotone from the empty set.
        if live.len() != site.live_in.len() {
            sites[i].live_in = live.into_iter().collect();
            for &pred in &predecessors[i] {
                if sites[pred].reachable && !queued[pred] {
                    queued[pred] = true;
                    queue.push_back(pred);
                }
            }
        }
    }
    Ok(())
}
