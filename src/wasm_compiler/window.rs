// SPDX-License-Identifier: BSD-3-Clause
//! A short interval over one invariant address expression. The i32
//! expression wraps first. The Wasm memarg and access width never wrap.
//! Generated instructions only touch constant offsets in scratch.
use super::*;
use crate::baseline::platform::{CTX_EXIT_KIND_OFFSET, CTX_EXIT_PC_OFFSET};
use crate::wasm_compiler::{Mask, SLOTS};
use crate::wasm_exec::Memory;

const LIMIT: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Base {
    slot: Option<usize>,
    add: u32,
}

impl Base {
    fn fold(proc: &Procedure, mut id: ValueId, immutable: Mask) -> Option<Self> {
        let mut add = 0u32;
        for _ in 0..8 {
            let v = proc.get_value(id)?;
            match v.opcode() {
                Const32 => {
                    return Some(Self {
                        slot: None,
                        add: add.wrapping_add(v.as_const32()? as u32),
                    });
                }
                Add | Sub if v.ty() == Type::Int32 => {
                    let c = proc.get_value(v.child(1))?.as_const32()? as u32;
                    add = if v.opcode() == Add {
                        add.wrapping_add(c)
                    } else {
                        add.wrapping_sub(c)
                    };
                    id = v.child(0);
                }
                Trunc => {
                    let arg = proc.get_value(v.child(0))?;
                    let slot = arg.as_argument_reg()?.index() as usize;
                    if immutable & (1 as Mask).checked_shl(slot as u32)? == 0 {
                        return None;
                    }
                    return Some(Self {
                        slot: Some(slot),
                        add,
                    });
                }
                _ => return None,
            }
        }
        None
    }
    fn address(self, args: &[u64], bias: u32) -> Option<usize> {
        let value = match self.slot {
            Some(i) => *args.get(i)? as u32,
            None => 0,
        };
        Some(value.wrapping_add(bias).wrapping_add(self.add) as usize)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Span {
    caller_add: u32,
    base: Base,
    max_add: u32,
    first: usize,
    end: usize,
    writes: bool,
}
impl Span {
    pub(super) fn include_forwarded(
        old: Option<Self>,
        proc: &Procedure,
        b: &Block,
        immutable: Mask,
        previous: Option<&Block>,
    ) -> Option<(Self, usize)> {
        let (store, width, _) = WordAccess::template(b.exit)?;
        let addr = *b
            .outputs
            .get(b.outputs.len().checked_sub(1 + usize::from(store))?)?;
        let base = Base::fold(proc, addr, immutable).or_else(|| {
            // A read-modify-write may carry a duplicate of its address
            // under a load or global operation. Follow only a proven single predecessor and
            // only the slots below its operands, never a loaded result.
            let previous = previous?;
            let carried = Base::fold(proc, addr, Mask::MAX)?;
            let consumed = match previous.exit {
                Op::GlobalGet(..) => 0,
                Op::GlobalSet(..) => 1,
                op => 1 + usize::from(WordAccess::template(op)?.0),
            };
            let kept = previous.outputs.len().checked_sub(consumed)?;
            let source = *previous.outputs.get(..kept)?.get(carried.slot?)?;
            let mut base = Base::fold(proc, source, immutable)?;
            base.add = base.add.wrapping_add(carried.add);
            Some(base)
        })?;
        let offset = offset(b.exit)?.checked_add(base.add as usize)?;
        let mut span = Self {
            caller_add: 0,
            base,
            max_add: base.add,
            first: offset,
            end: offset.checked_add(width)?,
            writes: store,
        };
        if let Some(prior) = old {
            if base.slot != prior.base.slot {
                return None;
            }
            span.base.add = span.base.add.min(prior.base.add);
            span.max_add = span.max_add.max(prior.max_add);
            span.first = span.first.min(prior.first);
            span.end = span.end.max(prior.end);
            span.writes |= prior.writes;
        }
        (span.end - span.first <= LIMIT).then_some((span, offset))
    }
    // The caller and callee perform separate wrapping i32 additions.
    // Bind the current frame, and require a fresh window after each
    // backedge if the base can change (including loop-carried operands).
    pub(super) fn bind(
        &mut self,
        caller: &Procedure,
        args: &[ValueId],
        immutable: Mask,
    ) -> Option<bool> {
        if let Some(i) = self.base.slot {
            let base = Base::fold(caller, *args.get(i)?, Mask::MAX)?;
            self.caller_add = base.add;
            self.base.slot = base.slot;
            if let Some(slot) = base.slot {
                return Some(immutable & (1 as Mask).checked_shl(slot as u32)? != 0);
            }
        }
        Some(true)
    }
    pub(super) fn words(self) -> usize {
        (self.end - self.first).div_ceil(8)
    }
}

fn offset(op: Op) -> Option<usize> {
    match op {
        Op::Load { offset, .. } | Op::Store { offset, .. } => Some(offset as usize),
        _ => None,
    }
}

pub(super) struct Window {
    span: Span,
    memory: Memory,
    generation: Cell<Option<u64>>,
    checks: Cell<u64>,
    misses: Cell<u64>,
    changes: Cell<u64>,
    accesses: Cell<u64>,
    narrow: Cell<u64>,
}
impl Window {
    pub(super) fn new(span: Span, memory: &Memory) -> Self {
        Self {
            span,
            memory: memory.clone(),
            generation: Cell::new(None),
            checks: Cell::new(0),
            misses: Cell::new(0),
            changes: Cell::new(0),
            accesses: Cell::new(0),
            narrow: Cell::new(0),
        }
    }
    pub(super) fn report(&self, r: &mut Report) {
        r.window_checks = r.window_checks.saturating_add(self.checks.get());
        r.window_misses = r.window_misses.saturating_add(self.misses.get());
        r.window_accesses = r.window_accesses.saturating_add(self.accesses.get());
        r.native_memory_entries = r.native_memory_entries.saturating_add(self.accesses.get());
        r.native_narrow_entries = r.native_narrow_entries.saturating_add(self.narrow.get());
        r.relocation_exits = r.relocation_exits.saturating_add(self.changes.get());
    }
    pub(super) fn record(&self, accesses: u64, narrow: u64) {
        self.accesses
            .set(self.accesses.get().saturating_add(accesses));
        self.narrow.set(self.narrow.get().saturating_add(narrow));
    }
    pub(super) fn run<T>(
        &self,
        args: &[u64],
        words: &mut [u64],
        run: impl FnOnce(&mut [u64]) -> T,
    ) -> Option<T> {
        self.checks.set(self.checks.get().saturating_add(1));
        let base = self.span.base.address(args, self.span.caller_add)?;
        // Fold additions only if all i32 expressions lie on the same
        // side of the wrapping point. The memarg is added *after* that
        // check, and can independently carry beyond the end of memory.
        let min = self.span.base.add;
        if (base as u32).checked_add(self.span.max_add - min).is_none() {
            self.misses.set(self.misses.get().saturating_add(1));
            return None;
        }
        let range = base.checked_add(self.span.first - min as usize)?
            ..base.checked_add(self.span.end - min as usize)?;
        let start = words.len().checked_sub(self.span.words())?;
        // The borrow never crosses a call, growth, or safepoint. Always
        // reload even when a callback changed bytes without growing.
        let result = self.memory.checked_region(range, |bytes, generation| {
            if self
                .generation
                .replace(Some(generation))
                .is_some_and(|g| g != generation)
            {
                self.changes.set(self.changes.get().saturating_add(1));
            }
            for (word, src) in words[start..].iter_mut().zip(bytes.chunks(8)) {
                let mut buf = [0; 8];
                buf[..src.len()].copy_from_slice(src);
                *word = u64::from_le_bytes(buf);
            }
            let result = run(words);
            // A trap or a budget exit must publish the stores preceding it.
            if self.span.writes {
                for (word, dst) in words[start..].iter().zip(bytes.chunks_mut(8)) {
                    dst.copy_from_slice(&word.to_le_bytes()[..dst.len()]);
                }
            }
            result
        });
        if result.is_none() {
            self.misses.set(self.misses.get().saturating_add(1));
        }
        result
    }
}

impl Linker {
    pub(super) fn memory_edge(
        &mut self,
        span: Span,
        folded: usize,
        block: &Block,
        mut sources: Vec<usize>,
        slots: usize,
        blocks: &BTreeMap<usize, Block>,
    ) -> Option<()> {
        let (store, width, encoding) = WordAccess::template(block.exit)?;
        let pos = folded.checked_sub(span.first)?;
        if pos + width > span.end - span.first || slots >= self.scratch {
            return None;
        }
        if store {
            let value = sources.pop()?;
            if value >= slots {
                return None;
            }
            self.enc.movq_mr((value * 8) as i32, R9, Rax);
        }
        sources.pop()?;
        let disp = i32::try_from((self.scratch + SLOTS) * 8 + pos).ok()?;
        // The checked interval is already in fixed scratch slots.
        // Encode its displacement once; keep the frame base unchanged
        // throughout a mixed-width loop. Only transform the closed
        // [r9] forms from WordAccess, never an input-supplied opcode.
        if width < 8 {
            let (&modrm, opcode) = encoding.split_last()?;
            if modrm != 0x01 {
                return None;
            }
            self.enc.append_raw_verified_fast_path(opcode);
            self.enc.append_raw_verified_fast_path(&[0x81]);
            self.enc.append_raw_verified_fast_path(&disp.to_le_bytes());
        } else if store {
            self.enc.movq_rm(Rax, disp, R9);
        } else {
            self.enc.movq_mr(disp, R9, Rax);
        }
        if !store {
            // The unused terminal slot holds the load's typed result.
            self.enc.movq_rm(Rax, (slots * 8) as i32, R9);
            sources.push(slots);
        }
        for counter in [
            Some(CTX_EXIT_PC_OFFSET),
            (width < 8).then_some(CTX_EXIT_KIND_OFFSET),
        ]
        .into_iter()
        .flatten()
        {
            self.enc.movq_mr(counter, Rdi, Rcx);
            self.enc.addq_ir(1, Rcx);
            self.enc.movq_rm(Rcx, counter, Rdi);
        }
        self.edge(
            &Edge {
                action: Op::Jump(block.next.try_into().ok()?),
                sources: sources.into_boxed_slice(),
            },
            block.next,
            slots + 1,
            blocks,
        )
    }
}
