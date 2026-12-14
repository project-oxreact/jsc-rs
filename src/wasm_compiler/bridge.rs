// SPDX-License-Identifier: BSD-3-Clause
//! A guarded local call with no observable intermediate stops. Copy only
//! verified scalar bodies into one sealed mapping. The prefix below the
//! arguments survives in private slots disjoint from both SSA scratch and
//! the next block's input vector. No machine call stack or code pointer
//! links the two procedures.
use super::*;

pub(crate) struct Route<'a> {
    pub caller: &'a Procedure,
    pub nested: bool,
    pub memory: &'a crate::wasm_exec::Memory,
    pub immutable: (Mask, Mask),
    pub pc: usize,
    pub prefix: &'a Block,
    pub suffix: &'a Block,
    pub callee: &'a Procedure,
    pub blocks: &'a BTreeMap<usize, Block>,
    pub params: usize,
    pub locals: usize,
    pub results: usize,
}

pub(crate) struct Bridge {
    code: ExecutableBuffer,
    admissions: u64,
    repeat_limit: u64,
    window: Option<Window>,
    inputs: usize,
    words: usize,
    outputs: Box<[usize]>,
    next: usize,
    fall: Op,
    taken: Option<Op>,
    blocks: usize,
    reuses: usize,
    entries: Cell<u64>,
    calls: Cell<u64>,
    branches: Cell<u64>,
    faults: Cell<u64>,
}

pub(super) fn body(proc: &Procedure, b: &Block) -> Option<(Body, Vec<usize>)> {
    body_forwarded(proc, b, Handoff::default())
}
pub(super) fn body_forwarded(
    proc: &Procedure,
    b: &Block,
    handoff: Handoff<'_>,
) -> Option<(Body, Vec<usize>)> {
    let ids = proc.get_block_values(b.id)?;
    let first = ids.first()?.index();
    let body = Leaf::body_forwarded(proc, ids, b.inputs, &b.outputs, handoff, &mut None)?;
    let mut slots = Vec::new();
    for value in &b.outputs {
        let src = value.index().checked_sub(first)? as usize;
        if src >= body.slots {
            return None;
        }
        slots.push(src);
    }
    Some((body, slots))
}

impl Bridge {
    pub(crate) fn compile(route: Route<'_>) -> Option<Self> {
        let Route {
            caller,
            nested,
            memory,
            immutable,
            pc,
            prefix,
            suffix,
            callee,
            blocks,
            params,
            locals,
            results,
        } = route;
        if blocks.len() > 16
            || callee.len() > 512
            || !matches!(
                prefix.exit,
                Op::CallIndirect {
                    table: Some(_),
                    tail: false,
                    ..
                }
            )
        {
            return None;
        }
        bounded(blocks)?;
        let (head, mut args) = body(caller, prefix)?;
        args.pop()?; // selector was guarded by the caller
        let saved = args.len().checked_sub(params)?;
        let frame = params.checked_add(locals)?;
        if head.branch
            || args.len() > 16
            || frame > 16
            || blocks.get(&0)?.inputs != frame
            || suffix.inputs != saved + results
            || suffix.inputs > 16
            || suffix.switch_miss.is_some()
        {
            return None;
        }
        let (tail, outputs) = body(caller, suffix)?;
        let (fall, taken) = match suffix.exit {
            Op::Return if !tail.branch => (Op::Return, None),
            Op::BrIf(b)
                if tail.branch && b.target as usize == pc && outputs.len() == prefix.inputs =>
            {
                let edges = suffix.transfers.as_ref()?;
                let no = edges.no.as_ref()?;
                if edges.yes.sources.as_ref() != outputs || no.sources.as_ref() != outputs {
                    return None;
                }
                (no.action, Some(edges.yes.action))
            }
            _ => return None,
        };
        let scratch = blocks
            .values()
            .map(|b| callee.block_values(b.id).len())
            .max()?
            .max(head.slots)
            .max(tail.slots);
        if scratch > 512 || prefix.inputs > 16 {
            return None;
        }
        let mut span = None;
        let mut accesses = BTreeMap::new();
        let linear = blocks
            .values()
            .all(|b| matches!(b.exit, Op::Load { .. } | Op::Store { .. } | Op::Return));
        for (&start, b) in blocks {
            if matches!(b.exit, Op::Load { .. } | Op::Store { .. }) {
                if memory.is_shared() {
                    return None;
                }
                let previous = if linear {
                    blocks
                        .range(..start)
                        .next_back()
                        .map(|(_, b)| b)
                        .filter(|b| b.next == start)
                } else {
                    None
                };
                let (merged, pos) =
                    Span::include_forwarded(span, callee, b, immutable.1, previous)?;
                span = Some(merged);
                accesses.insert(start, pos);
            }
        }
        let mut repeat_limit = MAX_REPEATS;
        if let Some(range) = &mut span
            && !range.bind(
                caller,
                prefix.outputs.get(saved..saved + params)?,
                immutable.0,
            )?
        {
            repeat_limit = 0;
        }
        // [SSA | preserved prefix | next frame (16) | memory window]
        let preserved = scratch;
        let scratch = scratch + saved;
        let mut link = Linker {
            enc: X86_64Encoder::new(),
            scratch,
            covered: blocks.keys().copied().collect(),
            exits: Vec::new(),
            jumps: Vec::new(),
        };
        let enc = &mut link.enc;
        enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
        enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        let header = enc.len();
        enc.append_raw_verified_fast_path(head.enc.bytes());
        for (i, src) in args.into_iter().enumerate() {
            let dst = if i < saved {
                preserved + i
            } else {
                scratch + i - saved
            };
            enc.movq_mr((src * 8) as i32, R9, Rax);
            enc.movq_rm(Rax, (dst * 8) as i32, R9);
        }
        for i in params..frame {
            enc.movq_i32m(0, ((scratch + i) * 8) as i32, R9);
        }
        enc.movq_rr(R9, R8);
        enc.addq_ir((scratch * 8) as i32, R8);
        let mut labels = BTreeMap::new();
        let mut joins = Vec::new();
        let mut reuses = head.reuses + tail.reuses;
        // Key zero must be the first body; fall through into its arguments.
        for (&start, b) in blocks {
            let (part, sources) = body(callee, b)?;
            reuses += part.reuses;
            labels.insert(start, link.enc.len());
            link.enc.append_raw_verified_fast_path(part.enc.bytes());
            if let Some(edges) = &b.transfers {
                link.transfer(edges, b, part.slots, part.branch, blocks)?;
            } else if let Some(&offset) = accesses.get(&start) {
                link.memory_edge(span?, offset, b, sources, part.slots, blocks)?;
            } else {
                if !matches!(b.exit, Op::Return) || sources.len() != frame + results {
                    return None;
                }
                let enc = &mut link.enc;
                for i in 0..saved {
                    enc.movq_mr(((preserved + i) * 8) as i32, R9, Rax);
                    enc.movq_rm(Rax, (i * 8) as i32, R8);
                }
                for (i, &src) in sources[frame..].iter().enumerate() {
                    enc.movq_mr((src * 8) as i32, R9, Rax);
                    enc.movq_rm(Rax, ((saved + i) * 8) as i32, R8);
                }
                joins.push(enc.jmp_rel32());
            }
        }
        // All paths must reach a return. This rejects every callee budget
        // exit, backedge, runtime effect or uncovered transfer.
        if !link.exits.is_empty() || joins.is_empty() {
            return None;
        }
        let enc = &mut link.enc;
        for (jump, to) in link.jumps {
            enc.patch_rel32(jump, *labels.get(&to)?).ok()?;
        }
        for jump in joins {
            enc.patch_rel32(jump, enc.len()).ok()?;
        }
        enc.append_raw_verified_fast_path(tail.enc.bytes());
        if taken.is_some() {
            let first = caller.block_values(suffix.id).first()?.index();
            repeat_edge(enc, header, first, scratch, &suffix.outputs)?;
        }
        enc.ret();
        if enc.len() > 65536 {
            return None;
        }
        let verified = VerifiedCode::from_compiler(link.enc.into_bytes(), vec![0]);
        Some(Self {
            code: ExecutableBuffer::map(&verified).ok()?,
            inputs: prefix.inputs,
            admissions: 1 + u64::from(nested),
            repeat_limit,
            words: scratch + SLOTS + span.map_or(0, Span::words),
            window: span.map(|s| Window::new(s, memory)),
            outputs: outputs.into_boxed_slice(),
            next: suffix.next,
            fall,
            taken,
            blocks: blocks.len() + 2,
            reuses,
            entries: Cell::new(0),
            calls: Cell::new(0),
            branches: Cell::new(0),
            faults: Cell::new(0),
        })
    }

    pub(crate) fn report(&self, r: &mut Report) {
        if let Some(w) = &self.window {
            w.report(r);
        }
        r.native_blocks += self.blocks;
        r.native_traps = r.native_traps.saturating_add(self.faults.get());
        r.native_bytes += self.code.code_len();
        r.register_reuses += self.reuses;
        r.native_entries = r.native_entries.saturating_add(self.entries.get());
        r.indirect_bridge_entries = r.indirect_bridge_entries.saturating_add(self.entries.get());
        r.indirect_bridge_calls = r.indirect_bridge_calls.saturating_add(self.calls.get());
        r.native_branches = r.native_branches.saturating_add(self.branches.get());
        r.batched_backedges = r
            .batched_backedges
            .saturating_add(self.calls.get().saturating_sub(self.entries.get()));
    }

    pub(crate) fn execute(
        &self,
        base: usize,
        stack: &mut Vec<u64>,
        words: &mut Vec<u64>,
        fuel: &mut u64,
        origin: &mut usize,
    ) -> Result<Option<(usize, Op, u64)>, Trap> {
        let inputs = stack.get(base..).ok_or(Trap::Inconsistent)?;
        if inputs.len() != self.inputs || *fuel == 0 {
            return Err(Trap::Inconsistent);
        }
        words.resize(self.words, 0);
        // The first iteration requires all frame admissions. Each repeat
        // additionally pays a backedge. Partial admission goes through
        // the actual wrapper, preserving its depth, fuel and fault site.
        if *fuel < self.admissions {
            return Ok(None);
        }
        let budget = ((*fuel - self.admissions) / (self.admissions + 1)).min(self.repeat_limit);
        let entry = Entry {
            offset: 0,
            inputs: self.inputs,
            cold: None,
        };
        let Some((status, left, branches)) = (Mapping {
            code: &self.code,
            window: self.window.as_ref(),
        })
        .invoke(&entry, inputs, words, budget)?
        else {
            return Ok(None);
        };
        let edges = budget.checked_sub(left).ok_or(Trap::Inconsistent)?;
        let calls = edges + 1;
        *fuel -= self.admissions * calls + edges;
        self.entries.set(self.entries.get().saturating_add(1));
        self.calls.set(self.calls.get().saturating_add(calls));
        let fault = status & 2 != 0;
        let completed = calls - u64::from(fault);
        self.branches.set(
            self.branches
                .get()
                .saturating_add(branches + if self.taken.is_some() { completed } else { 0 }),
        );
        // Prefix and continuation cannot trap. Even an incomplete call
        // has consumed its admission tick. All prior iterations finished.
        if fault {
            *origin = (status >> 2) as usize;
            self.faults.set(self.faults.get().saturating_add(1));
            return Err(if status & 3 == 2 {
                Trap::DivisionByZero
            } else {
                Trap::IntegerOverflow
            });
        }
        let action = match status {
            0 => self.fall,
            1 => self.taken.ok_or(Trap::Inconsistent)?,
            _ => return Err(Trap::Inconsistent),
        };
        stack.truncate(base);
        stack.extend(self.outputs.iter().map(|&i| words[i]));
        Ok(Some((self.next, action, edges)))
    }
}
