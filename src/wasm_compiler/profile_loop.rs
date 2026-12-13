// SPDX-License-Identifier: BSD-3-Clause
//! A single sealed loop with guarded, profile-selected function bodies.
//! SSA scratch, branch accounting, saved prefix and argument vectors
//! occupy separate fixed slots. No table address reaches the emitter.
use super::bridge::body;
use super::*;

pub(crate) struct Arm<'a> {
    pub selector: u32,
    pub immutable: u16,
    pub proc: &'a Procedure,
    pub blocks: &'a BTreeMap<usize, Block>,
    pub params: usize,
    pub locals: usize,
    pub results: usize,
}
pub(crate) enum Schedule<'a> {
    Table(&'a [Arm<'a>]),
    Direct {
        bodies: &'a [Arm<'a>],
        wrapper: bool,
    },
}
pub(crate) struct LoopCode {
    admissions: u64,
    direct: bool,
    code: ExecutableBuffer,
    window: Option<Window>,
    cells: Cells,
    repeat_limit: u64,
    inputs: usize,
    words: usize,
    counts: usize,
    arms: usize,
    outputs: Vec<usize>,
    pending: Vec<usize>,
    call: (usize, Op),
    next: usize,
    fall: Op,
    taken: Op,
    blocks: usize,
    reuses: usize,
}
pub(crate) struct ExitState {
    pub next: usize,
    pub op: Op,
    pub edges: u64,
    pub hits: [u64; 4],
    pub miss: bool,
    pub fault: Option<(usize, usize, Trap)>,
    pub branches: u64,
}
impl LoopCode {
    pub(crate) fn compile(
        caller: &Procedure,
        pc: usize,
        prefix: &Block,
        suffix: &Block,
        schedule: Schedule<'_>,
        memory: &crate::wasm_exec::Memory,
        immutable: u16,
    ) -> Option<Self> {
        let (arms, direct, admissions) = match (schedule, prefix.exit) {
            (
                Schedule::Table(arms),
                Op::CallIndirect {
                    tail: false,
                    table: Some(_),
                    ..
                },
            ) if arms.len() >= 2 => (arms, false, 1),
            (Schedule::Direct { bodies, wrapper }, Op::Call { tail: false, .. })
                if wrapper || bodies.len() == 1 =>
            {
                (bodies, true, bodies.len() as u64 + u64::from(wrapper))
            }
            _ => return None,
        };
        if !(1..=4).contains(&arms.len())
            || prefix.inputs > 16
            || suffix.inputs > 16
            || suffix.switch_miss.is_some()
        {
            return None;
        }
        let (head, pending) = body(caller, prefix)?;
        let (tail, outputs) = body(caller, suffix)?;
        let Op::BrIf(branch) = suffix.exit else {
            return None;
        };
        if head.branch
            || !tail.branch
            || branch.target as usize != pc
            || outputs.len() != prefix.inputs
        {
            return None;
        }
        let edges = suffix.transfers.as_ref()?;
        let no = edges.no.as_ref()?;
        if edges.yes.sources.as_ref() != outputs || no.sources.as_ref() != outputs {
            return None;
        }
        let args = if direct {
            &pending[..]
        } else {
            pending.split_last()?.1
        };
        let saved = args.len().checked_sub(arms.first()?.params)?;
        if args.len() > 16 {
            return None;
        }
        let mut scratch = head.slots.max(tail.slots);
        let mut blocks = 2;
        for (index, arm) in arms.iter().enumerate() {
            let incoming = if direct && index > 0 {
                arms[index - 1].results
            } else {
                args.len() - saved
            };
            let last = !direct || index + 1 == arms.len();
            if arm.blocks.len() > 16
                || arm.proc.len() > 512
                || arm.params + arm.locals > 16
                || arm.params != incoming
                || arm.results > 16
                || (last && arm.results + saved != suffix.inputs)
                || arm.blocks.get(&0)?.inputs != arm.params + arm.locals
            {
                return None;
            }
            bounded(arm.blocks)?;
            blocks += arm.blocks.len();
            for b in arm.blocks.values() {
                scratch = scratch.max(arm.proc.block_values(b.id).len());
            }
        }
        if scratch > 512 || blocks > 32 {
            return None;
        }
        // All admitted targets use a single checked window, so writes by
        // one target are immediately visible to the next. An unprovable
        // or out-of-range union exits before executing the prefix.
        let mut cells = Cells::default();
        let mut bindings = BTreeMap::new();
        let mut span = None;
        let mut accesses = BTreeMap::new();
        for (index, arm) in arms.iter().enumerate() {
            for (&start, b) in arm.blocks {
                if matches!(b.exit, Op::GlobalGet(..) | Op::GlobalSet(..)) {
                    bindings.insert((index, start), cells.include(b.exit)?);
                }
                if matches!(b.exit, Op::Load { .. } | Op::Store { .. }) {
                    if memory.is_shared() || (direct && index > 0) {
                        return None;
                    }
                    let (merged, offset) = Span::include(span, arm.proc, b, arm.immutable)?;
                    span = Some(merged);
                    accesses.insert((index, start), offset);
                }
            }
        }
        let mut repeat_limit = MAX_REPEATS;
        if let Some(range) = &mut span
            && !range.bind(caller, prefix.outputs.get(saved..args.len())?, immutable)?
        {
            repeat_limit = 0;
        }
        let counts = scratch;
        let preserved = counts + 7;
        let scratch = preserved + saved;
        let mut link = Linker {
            enc: X86_64Encoder::new(),
            scratch,
            covered: BTreeSet::new(),
            jumps: vec![],
            exits: vec![],
        };
        let enc = &mut link.enc;
        enc.movq_mr(CTX_ARGS_PTR_OFFSET, Rdi, R8);
        enc.movq_mr(CTX_LOCALS_PTR_OFFSET, Rdi, R9);
        let header = enc.len();
        enc.append_raw_verified_fast_path(head.enc.bytes());
        let mut tests = vec![];
        if !direct {
            enc.movq_mr((*pending.last()? * 8) as i32, R9, Rax);
            for arm in arms {
                enc.cmpl_ir(arm.selector as i32, Rax);
                tests.push(enc.je_rel32());
            }
            // A missed selector owes no call tick. All earlier backedges are paid.
            enc.movl_i32r(4, Rax);
            enc.ret();
        }
        let mut joins = vec![];
        let mut reuses = head.reuses + tail.reuses;
        for (index, arm) in arms.iter().enumerate() {
            let enc = &mut link.enc;
            if direct {
                for jump in joins.drain(..) {
                    enc.patch_rel32(jump, enc.len()).ok()?;
                }
            } else {
                enc.patch_rel32(tests[index], enc.len()).ok()?;
            }
            let counter = ((counts + index) * 8) as i32;
            enc.movq_mr(counter, R9, Rax);
            enc.addq_ir(1, Rax);
            enc.movq_rm(Rax, counter, R9);
            enc.movq_i32m(index as i32, ((counts + 4) * 8) as i32, R9);
            if !direct || index == 0 {
                for (i, src) in args.iter().enumerate() {
                    let dst = if i < saved {
                        preserved + i
                    } else {
                        scratch + i - saved
                    };
                    enc.movq_mr((*src * 8) as i32, R9, Rax);
                    enc.movq_rm(Rax, (dst * 8) as i32, R9);
                }
            }
            let frame = arm.params + arm.locals;
            for i in arm.params..frame {
                enc.movq_i32m(0, ((scratch + i) * 8) as i32, R9);
            }
            enc.movq_rr(R9, R8);
            enc.addq_ir((scratch * 8) as i32, R8);
            let mut labels = BTreeMap::new();
            link.covered = arm.blocks.keys().copied().collect();
            let before = joins.len();
            for (&start, b) in arm.blocks {
                let (part, sources) = body(arm.proc, b)?;
                reuses += part.reuses;
                labels.insert(start, link.enc.len());
                link.enc.append_raw_verified_fast_path(part.enc.bytes());
                if let Some(transfers) = &b.transfers {
                    link.transfer(transfers, b, part.slots, part.branch, arm.blocks)?;
                } else if let Some(&slot) = bindings.get(&(index, start)) {
                    if b.next <= start {
                        return None;
                    }
                    link.global_edge(counts + 5 + slot, b, sources, part.slots, arm.blocks)?;
                } else if let Some(&at) = accesses.get(&(index, start)) {
                    link.memory_edge(span?, at, b, sources, part.slots, arm.blocks)?;
                } else {
                    if !matches!(b.exit, Op::Return) || sources.len() != frame + arm.results {
                        return None;
                    }
                    let enc = &mut link.enc;
                    // Intermediate results are the next body's entire
                    // input. Reconstruct the saved prefix only at the end.
                    let restore = if direct && index + 1 < arms.len() {
                        0
                    } else {
                        saved
                    };
                    for i in 0..restore {
                        enc.movq_mr(((preserved + i) * 8) as i32, R9, Rax);
                        enc.movq_rm(Rax, (i * 8) as i32, R8);
                    }
                    for (i, src) in sources[frame..].iter().enumerate() {
                        enc.movq_mr((*src * 8) as i32, R9, Rax);
                        enc.movq_rm(Rax, ((restore + i) * 8) as i32, R8);
                    }
                    joins.push(enc.jmp_rel32());
                }
            }
            if !link.exits.is_empty() || joins.len() == before {
                return None;
            }
            for (jump, dest) in link.jumps.drain(..) {
                link.enc.patch_rel32(jump, *labels.get(&dest)?).ok()?;
            }
        }
        let enc = &mut link.enc;
        for j in joins {
            enc.patch_rel32(j, enc.len()).ok()?;
        }
        enc.append_raw_verified_fast_path(tail.enc.bytes());
        repeat_edge(
            enc,
            header,
            caller.block_values(suffix.id).first()?.index(),
            scratch,
            &suffix.outputs,
        )?;
        enc.ret();
        if enc.len() > 65536 {
            return None;
        }
        let verified = VerifiedCode::from_compiler(link.enc.into_bytes(), vec![0]);
        Some(Self {
            code: ExecutableBuffer::map(&verified).ok()?,
            inputs: prefix.inputs,
            direct,
            admissions,
            repeat_limit,
            words: scratch + 16 + span.map_or(0, Span::words),
            window: span.map(|s| Window::new(s, memory)),
            cells,
            counts,
            arms: arms.len(),
            outputs,
            pending,
            call: (prefix.next, prefix.exit),
            next: suffix.next,
            fall: no.action,
            taken: edges.yes.action,
            blocks,
            reuses,
        })
    }
    pub(crate) fn window_report(&self, r: &mut Report) {
        if let Some(w) = &self.window {
            w.report(r);
        }
    }
    pub(crate) fn report(&self, r: &mut Report) {
        self.window_report(r);
        r.native_bytes += self.code.code_len();
        r.native_blocks += self.blocks;
        r.register_reuses += self.reuses;
    }
    pub(crate) fn run(
        &self,
        base: usize,
        stack: &mut Vec<u64>,
        words: &mut Vec<u64>,
        fuel: &mut u64,
        globals: &[std::rc::Rc<Cell<u64>>],
    ) -> Result<Option<ExitState>, Trap> {
        let inputs = stack.get(base..).ok_or(Trap::Inconsistent)?;
        if inputs.len() != self.inputs || *fuel == 0 {
            return Err(Trap::Inconsistent);
        }
        words.resize(self.words, 0);
        words[self.counts..self.counts + 5].fill(0);
        if *fuel < self.admissions {
            return Ok(None);
        }
        // Resolve against this activation every time. No callback or
        // suspension is reachable from the sealed native interval.
        let Some(publication) = self.cells.stage(globals, words, self.counts + 5) else {
            return Ok(None);
        };
        let allowance = ((*fuel - self.admissions) / (self.admissions + 1)).min(self.repeat_limit);
        let entry = Entry {
            offset: 0,
            cold: None,
            inputs: self.inputs,
        };
        let Some((status, left, branches)) = (Mapping {
            code: &self.code,
            window: self.window.as_ref(),
        })
        .invoke(&entry, inputs, words, allowance)?
        else {
            return Ok(None);
        };
        // Publish the last store even on a cold exit or numeric trap.
        publication.commit(words);
        let edges = allowance.checked_sub(left).ok_or(Trap::Inconsistent)?;
        let miss = status == 4;
        let calls = edges + u64::from(!miss);
        let hits: [u64; 4] = words[self.counts..self.counts + 4]
            .try_into()
            .map_err(|_| Trap::Inconsistent)?;

        let fault = if status & 2 != 0 {
            let arm = words[self.counts + 4] as usize;
            if arm >= self.arms {
                return Err(Trap::Inconsistent);
            }
            Some((
                arm,
                (status >> 2) as usize,
                if status & 3 == 2 {
                    Trap::DivisionByZero
                } else {
                    Trap::IntegerOverflow
                },
            ))
        } else {
            None
        };
        let entered = hits.iter().sum::<u64>();
        let expected = if self.direct {
            let last = fault.map_or(self.arms, |(index, _, _)| index + 1);
            edges * self.arms as u64 + last as u64
        } else {
            calls
        };
        if entered != expected || self.direct && miss {
            return Err(Trap::Inconsistent);
        }
        let wrappers = if self.direct {
            self.admissions - self.arms as u64
        } else {
            0
        };
        *fuel = fuel
            .checked_sub(edges + entered + wrappers * calls)
            .ok_or(Trap::Inconsistent)?;
        let (next, op, slots) = if miss {
            (self.call.0, self.call.1, &self.pending)
        } else {
            (
                self.next,
                if status == 0 { self.fall } else { self.taken },
                &self.outputs,
            )
        };
        if fault.is_none() {
            stack.truncate(base);
            stack.extend(slots.iter().map(|&i| words[i]));
        }
        Ok(Some(ExitState {
            next,
            op,
            edges,
            hits,
            miss,
            fault,
            branches: branches + calls - u64::from(fault.is_some()),
        }))
    }
}
