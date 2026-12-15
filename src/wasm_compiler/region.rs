// SPDX-License-Identifier: BSD-3-Clause
//! Link verified B3 bodies with local forward and budgeted loop edges.
//! Every entry reloads the context. Internal edges skip that prologue and
//! rebuild the successor's arguments in a disjoint part of scratch space.

use super::super::platform::CTX_EXIT_REASON_OFFSET;
use super::*;
#[path = "cells.rs"]
mod cells;
#[path = "window.rs"]
mod window;
use crate::wasm_compiler::{Block, Mask, Report, SLOTS, transfer::Edge};
use crate::wasm_exec::compile::Op;
use cells::Cells;
use std::collections::{BTreeMap, BTreeSet};
use window::{Span, Window};
#[path = "bridge.rs"]
mod bridge;
pub(crate) use bridge::{Bridge, Route};
#[path = "profile_loop.rs"]
mod profile_loop;
pub(crate) use profile_loop::{Arm, LoopCode, Schedule};

fn branch_targets(blocks: &BTreeMap<usize, Block>) -> BTreeSet<usize> {
    // Recover invariant addresses carried below a global access
    // only on an unambiguous fallthrough, never at a branch target.
    blocks
        .values()
        .filter_map(|b| b.transfers.as_ref().map(|e| (b, e)))
        .flat_map(|(b, e)| {
            std::iter::once(&e.yes)
                .chain(e.no.as_ref())
                .filter_map(move |edge| target(edge, b.next).map(|(pc, _)| pc))
        })
        .collect()
}
fn carried_global<'a>(
    blocks: &'a BTreeMap<usize, Block>,
    targets: &BTreeSet<usize>,
    pc: usize,
) -> Option<&'a Block> {
    blocks.range(..pc).next_back().map(|(_, b)| b).filter(|b| {
        b.next == pc
            && !targets.contains(&pc)
            && matches!(b.exit, Op::GlobalGet(..) | Op::GlobalSet(..))
    })
}
struct Entry {
    offset: usize,
    cold: Option<usize>,
    inputs: usize,
}
struct Exit {
    next: usize,
    action: Op,
    sources: Vec<usize>,
    handoff: bool,
}

pub(crate) struct Region {
    cells: Cells,
    cell_base: usize,
    cell_entries: Cell<u64>,
    alias_exits: Cell<u64>,
    code: ExecutableBuffer,
    window: Option<Window>,
    entries: BTreeMap<usize, Entry>,
    exits: Vec<Exit>,
    words: usize,
    reuses: usize,
    calls: Cell<u64>,
    handoffs: Cell<u64>,
    charged: Cell<u64>,
    decisions: Cell<u64>,
    faults: Cell<u64>,
}

fn target(edge: &Edge, next: usize) -> Option<(usize, bool)> {
    match edge.action {
        Op::Jump(t) => Some((t as usize, false)),
        Op::Br(b) => Some((b.target as usize, (b.target as usize) < next)),
        _ => None,
    }
}

// A synthetic switch PC can be numerically higher than a forward target.
// Prove that the graph with charged edges removed is acyclic independently
// of PC numbering, bounding execution even for an inconsistent edge plan.
fn bounded(blocks: &BTreeMap<usize, Block>) -> Option<()> {
    let mut remaining: BTreeSet<_> = blocks.keys().copied().collect();
    for _ in 0..blocks.len() {
        let pc = remaining
            .iter()
            .find(|&&pc| {
                let block = &blocks[&pc];
                if matches!(
                    block.exit,
                    Op::Load { .. } | Op::Store { .. } | Op::GlobalGet(..) | Op::GlobalSet(..)
                ) {
                    return !remaining.contains(&block.next);
                }
                let Some(edges) = &block.transfers else {
                    return true;
                };
                std::iter::once(&edges.yes).chain(&edges.no).all(|edge| {
                    target(edge, block.next)
                        .is_some_and(|(dest, paid)| paid || !remaining.contains(&dest))
                })
            })
            .copied()?;
        remaining.remove(&pc);
    }
    Some(())
}

struct Linker {
    enc: X86_64Encoder,
    jumps: Vec<(super::super::x86_64::BranchSite, usize)>,
    exits: Vec<Exit>,
    scratch: usize,
    covered: BTreeSet<usize>,
}

impl Linker {
    fn transfer(
        &mut self,
        edges: &crate::wasm_compiler::transfer::Transfers,
        block: &Block,
        slots: usize,
        branch: bool,
        blocks: &BTreeMap<usize, Block>,
    ) -> Option<()> {
        if edges.no.is_some() != branch {
            return None;
        }
        if let Some(no) = &edges.no {
            self.enc.movq_mr(CTX_EXIT_REASON_OFFSET, Rdi, Rcx);
            self.enc.addq_ir(1, Rcx);
            self.enc.movq_rm(Rcx, CTX_EXIT_REASON_OFFSET, Rdi);
            self.enc.testl_rr(Rax, Rax);
            let otherwise = self.enc.je_rel32();
            self.edge(&edges.yes, block.next, slots, blocks)?;
            self.enc.patch_rel32(otherwise, self.enc.len()).ok()?;
            self.edge(no, block.next, slots, blocks)?;
        } else {
            self.edge(&edges.yes, block.next, slots, blocks)?;
        }
        Some(())
    }

    // Guard failure has no effects. Run only the current SSA block and
    // publish its original terminal action, including the real fault PC.
    fn cold_entry(&mut self, block: &Block, body: &Body, sources: &[usize]) -> Option<usize> {
        let start = self.enc.len();
        self.enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
        self.enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        self.enc.append_raw_verified_fast_path(body.enc.bytes());
        if let Some(edges) = &block.transfers {
            if let Some(no) = &edges.no {
                self.enc.movq_i32m(1, CTX_EXIT_REASON_OFFSET, Rdi);
                self.enc.testl_rr(Rax, Rax);
                let yes = self.enc.jne_rel32();
                self.exit(block.next, no.action, &no.sources)?;
                self.enc.patch_rel32(yes, self.enc.len()).ok()?;
            }
            self.exit(block.next, edges.yes.action, &edges.yes.sources)?;
        } else {
            self.exit(block.next, block.exit, sources)?;
        }
        Some(start)
    }
    fn exit(&mut self, next: usize, action: Op, sources: &[usize]) -> Option<()> {
        let status = i32::try_from(self.exits.len()).ok()?.checked_mul(4)?;
        self.exits.push(Exit {
            next,
            action,
            sources: sources.to_vec(),
            handoff: false,
        });
        self.enc.movl_i32r(status, Rax);
        self.enc.ret();
        Some(())
    }

    fn edge(
        &mut self,
        edge: &Edge,
        next: usize,
        slots: usize,
        blocks: &BTreeMap<usize, Block>,
    ) -> Option<()> {
        let (dest, paid) = target(edge, next)?;
        if edge.sources.len() != blocks.get(&dest)?.inputs || edge.sources.len() > SLOTS {
            return None;
        }
        // Effects, calls and unsupported arithmetic remain independent
        // dispatch points. Return before charging a pending branch or
        // touching the successor, preserving its own admission guards.
        if !self.covered.contains(&dest) {
            self.exit(next, edge.action, &edge.sources)?;
            self.exits.last_mut()?.handoff = true;
            return Some(());
        }
        if paid {
            self.enc.movq_mr(CTX_BUDGET_OFFSET, Rdi, Rcx);
            self.enc.testq_rr(Rcx, Rcx);
            let go = self.enc.jne_rel32();
            // Return the original pending edge. Dispatch will either spend
            // its next tick or trap at the original Wasm branch instruction.
            self.exit(next, edge.action, &edge.sources)?;
            self.enc.patch_rel32(go, self.enc.len()).ok()?;
            self.enc.decq_r(Rcx);
            self.enc.movq_rm(Rcx, CTX_BUDGET_OFFSET, Rdi);
        }
        self.enc.movq_rr(R9, R8);
        self.enc.addq_ir((self.scratch * 8) as i32, R8);
        for (dst, &src) in edge.sources.iter().enumerate() {
            if src >= slots {
                return None;
            }
            self.enc.movq_mr((src * 8) as i32, R9, Rax);
            self.enc.movq_rm(Rax, (dst * 8) as i32, R8);
        }
        self.jumps.push((self.enc.jmp_rel32(), dest));
        Some(())
    }
}

impl Region {
    pub(crate) fn compile(
        proc: &Procedure,
        blocks: &BTreeMap<usize, Block>,
        immutable: Mask,
        memory: &crate::wasm_exec::Memory,
    ) -> Option<Self> {
        if blocks.len() > 32 || proc.len() > 1024 {
            return None;
        }
        bounded(blocks)?;
        let scratch = blocks
            .values()
            .map(|b| proc.block_values(b.id).len())
            .max()?;
        if scratch > 512 {
            return None;
        }
        let mut bodies = BTreeMap::new();
        let mut span = None;
        let mut accesses = BTreeMap::new();
        let mut cells = Cells::default();
        let mut bindings = BTreeMap::new();
        let targets = branch_targets(blocks);
        for (&pc, block) in blocks {
            let ids = proc.get_block_values(block.id)?;
            let Some(body) = Leaf::body(proc, ids, block.inputs, &block.outputs) else {
                continue;
            };
            if matches!(block.exit, Op::GlobalGet(..) | Op::GlobalSet(..)) {
                let Some(slot) = cells.include(block.exit) else {
                    continue;
                };
                bindings.insert(pc, slot);
            } else if block.transfers.is_none()
                && !matches!(block.exit, Op::Return | Op::Unreachable)
            {
                if memory.is_shared() {
                    continue;
                }
                let previous = carried_global(blocks, &targets, pc);
                let Some((merged, folded)) =
                    Span::include_forwarded(span, proc, block, immutable, previous)
                else {
                    continue;
                };
                accesses.insert(pc, folded);
                span = Some(merged);
            }
            bodies.insert(pc, body);
        }
        // One if/else diamond is already worth linking when the entire
        // callee can return without a runtime transition.
        let diamond = bodies.len() == blocks.len()
            && accesses.is_empty()
            && blocks.values().any(|b| matches!(b.exit, Op::IfFalse(_)));
        if !diamond
            && bodies.values().filter(|body| body.branch).count() + accesses.len() + bindings.len()
                < 2
        {
            return None;
        }
        let cell_base = scratch;
        let scratch = scratch + 2;
        let mut linker = Linker {
            covered: bodies.keys().copied().collect(),
            enc: X86_64Encoder::new(),
            jumps: Vec::new(),
            exits: Vec::new(),
            scratch,
        };
        let mut entries = BTreeMap::new();
        let mut labels = BTreeMap::new();
        let mut reuses = 0;
        for (pc, body) in bodies {
            let block = blocks.get(&pc)?;
            let ids = proc.get_block_values(block.id)?;
            let start = ids.first()?.index();
            let sources = block
                .outputs
                .iter()
                .map(|v| (v.index() - start) as usize)
                .collect::<Vec<_>>();
            let cold = if span.is_some() || !cells.is_empty() {
                Some(linker.cold_entry(block, &body, &sources)?)
            } else {
                None
            };
            reuses += body.reuses;
            entries.insert(
                pc,
                Entry {
                    cold,
                    offset: linker.enc.len(),
                    inputs: block.inputs,
                },
            );
            linker.enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
            linker.enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
            labels.insert(pc, linker.enc.len());
            linker.enc.append_raw_verified_fast_path(body.enc.bytes());
            if let Some(edges) = &block.transfers {
                linker.transfer(edges, block, body.slots, body.branch, blocks)?;
            } else if let Some(slot) = bindings.get(&pc) {
                linker.global_edge(cell_base + slot, block, sources, body.slots, blocks)?;
            } else if matches!(block.exit, Op::Load { .. } | Op::Store { .. }) {
                linker.memory_edge(
                    span?,
                    *accesses.get(&pc)?,
                    block,
                    sources,
                    body.slots,
                    blocks,
                )?;
            } else {
                linker.exit(block.next, block.exit, &sources)?;
            }
            if linker.enc.len() > 65536 {
                return None;
            }
        }
        for (fixup, target) in linker.jumps {
            linker.enc.patch_rel32(fixup, *labels.get(&target)?).ok()?;
        }
        let bytes = VerifiedCode::from_compiler(
            linker.enc.into_bytes(),
            entries
                .values()
                .flat_map(|e| e.cold.into_iter().chain([e.offset]))
                .collect(),
        );
        Some(Self {
            code: ExecutableBuffer::map(&bytes).ok()?,
            cells,
            cell_base,
            cell_entries: Cell::new(0),
            alias_exits: Cell::new(0),
            entries,
            exits: linker.exits,
            words: scratch + SLOTS + span.map_or(0, Span::words),
            window: span.map(|s| Window::new(s, memory)),
            reuses,
            calls: Cell::new(0),
            handoffs: Cell::new(0),
            charged: Cell::new(0),
            decisions: Cell::new(0),
            faults: Cell::new(0),
        })
    }

    // A paid edge, unsupported body, effect or non-returning terminal
    // leaves an exit other than Return. Such a callee needs real frames.
    pub(crate) fn returns_only(&self) -> bool {
        self.window.is_none()
            && self.cells.is_empty()
            && self.covers(0)
            && !self.exits.is_empty()
            && self
                .exits
                .iter()
                .all(|exit| matches!(exit.action, Op::Return))
    }
    pub(crate) fn block_count(&self) -> usize {
        self.entries.len()
    }
    pub(crate) fn covers(&self, pc: usize) -> bool {
        self.entries.contains_key(&pc)
    }
    pub(crate) fn report(&self, r: &mut Report) {
        if let Some(window) = &self.window {
            window.report(r);
        }
        r.native_blocks += self.entries.len();
        r.cell_entries = r.cell_entries.saturating_add(self.cell_entries.get());
        r.cell_exits = r.cell_exits.saturating_add(self.alias_exits.get());
        r.native_bytes += self.code.code_len();
        r.register_reuses += self.reuses;
        r.regions += 1;
        r.region_handoffs = r.region_handoffs.saturating_add(self.handoffs.get());
        r.region_entries = r.region_entries.saturating_add(self.calls.get());
        r.native_entries = r.native_entries.saturating_add(self.calls.get());
        r.native_branches = r.native_branches.saturating_add(self.decisions.get());
        r.batched_backedges = r.batched_backedges.saturating_add(self.charged.get());
        r.native_traps = r.native_traps.saturating_add(self.faults.get());
    }

    pub(crate) fn execute(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        storage: (&mut Vec<u64>, &[std::rc::Rc<Cell<u64>>]),
        site: &mut usize,
        fuel: &mut u64,
    ) -> Result<(usize, Op), Trap> {
        let (words, globals) = storage;
        let entry = self.entries.get(&pc).ok_or(Trap::Inconsistent)?;
        let inputs = stack.get(base..).ok_or(Trap::Inconsistent)?;
        if inputs.len() != entry.inputs {
            return Err(Trap::Inconsistent);
        }
        words.resize(self.words, 0);
        let allowance = (*fuel).min(MAX_REPEATS);
        let publication = self.cells.stage(globals, words, self.cell_base);
        // On an alias or unavailable cell the cold entry executes just
        // this block and publishes its original operation to dispatch.
        let cold;
        let (entry, window) = if publication.is_some() {
            if !self.cells.is_empty() {
                self.cell_entries
                    .set(self.cell_entries.get().saturating_add(1));
            }
            (entry, self.window.as_ref())
        } else {
            self.alias_exits
                .set(self.alias_exits.get().saturating_add(1));
            cold = Entry {
                offset: entry.cold.ok_or(Trap::Inconsistent)?,
                cold: None,
                inputs: entry.inputs,
            };
            (&cold, None)
        };
        let (status, left, branches) = Mapping {
            code: &self.code,
            window,
        }
        .invoke(entry, inputs, words, allowance)?
        .ok_or(Trap::Inconsistent)?;
        if let Some(p) = publication {
            p.commit(words);
        }
        let used = allowance.checked_sub(left).ok_or(Trap::Inconsistent)?;
        *fuel -= used;
        self.calls.set(self.calls.get().saturating_add(1));
        self.charged.set(self.charged.get().saturating_add(used));
        self.decisions
            .set(self.decisions.get().saturating_add(branches));
        if status & 2 != 0 {
            *site = (status >> 2) as usize;
            self.faults.set(self.faults.get().saturating_add(1));
            return Err(if status & 3 == 2 {
                Trap::DivisionByZero
            } else {
                Trap::IntegerOverflow
            });
        }
        let exit = self
            .exits
            .get((status >> 2) as usize)
            .ok_or(Trap::Inconsistent)?;
        if exit.handoff {
            self.handoffs.set(self.handoffs.get().saturating_add(1));
        }
        stack.truncate(base);
        stack.extend(exit.sources.iter().map(|&i| words[i]));
        Ok((exit.next, exit.action))
    }
}

// Both linked regions and sealed call paths use the same frame ABI.
struct Mapping<'a> {
    code: &'a ExecutableBuffer,
    window: Option<&'a Window>,
}
impl Mapping<'_> {
    fn invoke(
        &self,
        entry: &Entry,
        inputs: &[u64],
        words: &mut [u64],
        allowance: u64,
    ) -> Result<Option<(u64, u64, u64)>, Trap> {
        let invoke = |words: &mut [u64], offset| -> Result<_, Trap> {
            let mut frame = NativeFrameContext {
                locals_ptr: words.as_mut_ptr(),
                locals_len: words.len(),
                args_ptr: inputs.as_ptr(),
                args_len: inputs.len(),
                constants_ptr: std::ptr::null(),
                constants_len: 0,
                remaining_budget: allowance,
                exit_kind: 0,
                exit_pc: 0,
                exit_reason: 0,
                typed_ptr: std::ptr::null_mut(),
                inlined_calls: 0,
                property_bases_ptr: std::ptr::null(),
                property_values_ptr: std::ptr::null(),
                property_hits: 0,
                property_log_cursor: std::ptr::null_mut(),
                property_log_end: std::ptr::null_mut(),
                cells_ptr: std::ptr::null(),
                cells_len: 0,
                cell_data_ptr: std::ptr::null(),
                rope_nodes_ptr: std::ptr::null(),
                utf16_cache_ptr: std::ptr::null(),
                ascii_base: 0,
                empty_string_word: 0,
                string_methods_ptr: std::ptr::null(),
                global_this_word: 0,
                math_obj_word: 0,
                math_methods_ptr: std::ptr::null(),
                global_scope_mask: 0,
                math_intrinsic_hits: 0,
                math_lookup_hits: 0,
                math_scope_hits: 0,
                math_scope_fallbacks: 0,
            };
            let status = self
                .code
                .call(offset, &mut frame)
                .map_err(|_| Trap::Inconsistent)?;
            Ok((
                status,
                frame.remaining_budget,
                frame.exit_reason,
                frame.exit_pc,
                frame.exit_kind,
            ))
        };
        let (status, left, branches, accesses, narrow) = if let Some(window) = &self.window {
            match window.run(inputs, words, |words| invoke(words, entry.offset)) {
                Some(result) => result?,
                None => match entry.cold {
                    Some(off) => invoke(words, off)?,
                    None => return Ok(None),
                },
            }
        } else {
            invoke(words, entry.offset)?
        };
        if let Some(window) = &self.window {
            window.record(accesses, narrow);
        }
        Ok(Some((status, left, branches)))
    }
}
