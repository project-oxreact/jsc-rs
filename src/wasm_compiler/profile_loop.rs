// SPDX-License-Identifier: BSD-3-Clause
//! A single sealed loop with guarded, profile-selected function bodies.
//! SSA scratch, branch accounting, saved prefix and argument vectors
//! occupy separate fixed slots. No table address reaches the emitter.
use super::bridge::body;
use super::*;

pub(crate) struct Arm<'a> {
    pub selector: u32,
    pub immutable: Mask,
    pub proc: &'a Procedure,
    pub blocks: &'a BTreeMap<usize, Block>,
    pub params: usize,
    pub locals: usize,
    pub results: usize,
}
pub(crate) enum Schedule<'a> {
    Table(&'a [Arm<'a>]),
    Diamond {
        bodies: &'a [Arm<'a>],
        proc: &'a Procedure,
        predicate: &'a Block,
        join: &'a Block,
    },
    Direct {
        bodies: &'a [Arm<'a>],
        wrapper: bool,
    },
}
// A single proven return block can expose SSA output slots directly
// to its successor. Parallel moves that would clobber an unread input
// still go through the separate arguments area.
fn forwarding(from: &Arm<'_>, to: &Arm<'_>) -> Option<(Vec<Option<usize>>, bool)> {
    let mut ends = from
        .blocks
        .values()
        .filter(|b| matches!(b.exit, Op::Return));
    let ret = ends.next()?;
    if ends.next().is_some() || from.results != to.params {
        return None;
    }
    let values = ret.outputs.get(from.params + from.locals..)?;
    if values.len() != to.params {
        return None;
    }
    let ids = from.proc.get_block_values(ret.id)?;
    let start = ids.first()?.index();
    let entry = to.proc.get_block_values(to.blocks.get(&0)?.id)?;
    let mut sources = vec![None; values.len()];
    for (at, id) in entry.iter().enumerate() {
        if let Some(reg) = to.proc.get_value(*id)?.as_argument_reg() {
            let dst = reg.index() as usize;
            if dst >= to.params {
                continue;
            }
            let src = values.get(dst)?.index().checked_sub(start)? as usize;
            if src >= ids.len() - 1 {
                return None;
            }
            if src >= at {
                sources[dst] = Some(src);
            }
        }
    }
    let register = matches!(sources.as_slice(),[Some(i)] if *i+2==ids.len())
        && to
            .proc
            .get_value(*entry.first()?)?
            .as_argument_reg()
            .is_some_and(|r| r.index() == 0);
    Some((sources, register))
}
pub(crate) struct LoopCode {
    transfers: [(u8, u8, bool); 4],
    registers: Cell<u64>,
    forwarded: Cell<u64>,
    copied: Cell<u64>,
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
        immutable: Mask,
    ) -> Option<Self> {
        let mut diamond = None;
        let (arms, direct, admissions) = match (schedule, prefix.exit) {
            (
                Schedule::Table(arms),
                Op::CallIndirect {
                    tail: false,
                    table: Some(_),
                    ..
                },
            ) if arms.len() >= 2 => (arms, false, 1),
            (
                Schedule::Diamond {
                    bodies,
                    proc,
                    predicate,
                    join,
                },
                Op::Call { tail: false, .. },
            ) if bodies.len() <= 2 => {
                let (test, live) = body(proc, predicate)?;
                let (finish, values) = body(proc, join)?;
                if !test.branch
                    || finish.branch
                    || !matches!(join.exit, Op::Return)
                    || join.inputs > 16
                    || predicate.inputs != bodies.first()?.params
                    || live.len() < predicate.inputs
                {
                    return None;
                }
                diamond = Some((test, live, finish, values, join.inputs));
                (bodies, false, 2)
            }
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
        let args = if direct || diamond.is_some() {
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
        if let Some((test, _, finish, values, _)) = &diamond {
            blocks += 2;
            scratch = scratch.max(test.slots).max(finish.slots);
            if values.len().checked_sub(arms.first()?.params)? + saved != suffix.inputs {
                return None;
            }
        }
        for (index, arm) in arms.iter().enumerate() {
            let incoming = if direct && index > 0 {
                arms[index - 1].results
            } else {
                args.len() - saved
            };
            let last = !direct || index + 1 == arms.len();
            let result_layout = if let Some((_, live, _, _, join_inputs)) = &diamond {
                live.len() + arm.results == *join_inputs
            } else {
                !last || arm.results + saved == suffix.inputs
            };
            if arm.blocks.len() > 16
                || arm.proc.len() > 512
                || arm.params + arm.locals > 16
                || arm.params != incoming
                || arm.results > 16
                || !result_layout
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
            let targets = branch_targets(arm.blocks);
            for (&start, b) in arm.blocks {
                if matches!(b.exit, Op::GlobalGet(..) | Op::GlobalSet(..)) {
                    bindings.insert((index, start), cells.include(b.exit)?);
                }
                if matches!(b.exit, Op::Load { .. } | Op::Store { .. }) {
                    if memory.is_shared() || (direct && index > 0) {
                        return None;
                    }
                    let (merged, offset) = Span::include_forwarded(
                        span,
                        arm.proc,
                        b,
                        arm.immutable,
                        carried_global(arm.blocks, &targets, start),
                    )?;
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
        let mut transfers = [(0, 0, false); 4];
        let mut forwarding_map: [Vec<Option<usize>>; 4] = Default::default();
        if direct {
            for (i, pair) in arms.windows(2).enumerate() {
                let (src, register) = forwarding(&pair[0], &pair[1]).unwrap_or_default();
                let reused = src.iter().flatten().count();
                transfers[i + 1] = (reused as u8, (pair[1].params - reused) as u8, register);
                forwarding_map[i + 1] = src;
            }
        }
        let counts = scratch;
        let preserved = counts + 7;
        // Keep both the unevaluated call boundary and the condition's
        // live stack below the result slots. The original arguments are
        // available even after the predicate overwrites SSA scratch.
        let retained = preserved + args.len();
        let scratch = if let Some((_, live, ..)) = &diamond {
            retained + live.len()
        } else {
            preserved + saved
        };
        let resume = if diamond.is_some() {
            (preserved..retained).collect()
        } else {
            pending.clone()
        };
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
            if let Some((test, live, ..)) = &diamond {
                for (i, src) in args.iter().enumerate() {
                    enc.movq_mr((*src * 8) as i32, R9, Rax);
                    enc.movq_rm(Rax, ((preserved + i) * 8) as i32, R9);
                    if i >= saved {
                        enc.movq_rm(Rax, ((scratch + i - saved) * 8) as i32, R9);
                    }
                }
                enc.movq_rr(R9, R8);
                enc.addq_ir((scratch * 8) as i32, R8);
                enc.append_raw_verified_fast_path(test.enc.bytes());
                for (i, src) in live.iter().enumerate() {
                    enc.movq_mr((*src * 8) as i32, R9, Rcx);
                    enc.movq_rm(Rcx, ((retained + i) * 8) as i32, R9);
                }
            } else {
                enc.movq_mr((*pending.last()? * 8) as i32, R9, Rax);
            }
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
            // Only a selector needs a dynamic tally. A direct edge
            // traverses every callee in order until a trapping instruction.
            if !direct {
                let counter = ((counts + index) * 8) as i32;
                enc.movq_mr(counter, R9, Rcx);
                enc.addq_ir(1, Rcx);
                enc.movq_rm(Rcx, counter, R9);
            }
            if diamond.is_none() && (!direct || index == 0) {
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
            // Each linked return already has the shared arguments base.
            if !direct || index == 0 {
                enc.movq_rr(R9, R8);
                enc.addq_ir((scratch * 8) as i32, R8);
            }
            let mut labels = BTreeMap::new();
            link.covered = arm.blocks.keys().copied().collect();
            let mut returns = false;
            for (&start, b) in arm.blocks {
                let handoff = Handoff {
                    sources: if start == 0 {
                        &forwarding_map[index]
                    } else {
                        &[]
                    },
                    take_rax: start == 0 && transfers[index].2,
                    leave_rax: matches!(b.exit, Op::Return)
                        && transfers.get(index + 1).is_some_and(|t| t.2),
                };
                let (part, sources) = super::bridge::body_forwarded(arm.proc, b, handoff)?;
                reuses += part.reuses;
                labels.insert(start, link.enc.len());
                if part.traps {
                    link.enc
                        .movq_i32m(index as i32, ((counts + 4) * 8) as i32, R9);
                }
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
                    let restore = if let Some((_, live, ..)) = &diamond {
                        live.len()
                    } else if direct && index + 1 < arms.len() {
                        0
                    } else {
                        saved
                    };
                    let from = if diamond.is_some() {
                        retained
                    } else {
                        preserved
                    };
                    for i in 0..restore {
                        enc.movq_mr(((from + i) * 8) as i32, R9, Rax);
                        enc.movq_rm(Rax, (i * 8) as i32, R8);
                    }
                    for (i, src) in sources[frame..].iter().enumerate() {
                        if direct
                            && index + 1 < arms.len()
                            && let Some(&Some(word)) = forwarding_map[index + 1].get(i)
                        {
                            if word != *src {
                                return None;
                            }
                            continue;
                        }
                        enc.movq_mr((*src * 8) as i32, R9, Rax);
                        enc.movq_rm(Rax, ((restore + i) * 8) as i32, R8);
                    }
                    returns = true;
                    // A final return can fall directly into its successor.
                    if !direct || start != *arm.blocks.last_key_value()?.0 {
                        joins.push(enc.jmp_rel32());
                    }
                }
            }
            if !link.exits.is_empty() || !returns {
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
        if let Some((test, _, finish, values, _)) = diamond {
            reuses += test.reuses + finish.reuses;
            enc.append_raw_verified_fast_path(finish.enc.bytes());
            for i in 0..saved {
                enc.movq_mr(((preserved + i) * 8) as i32, R9, Rax);
                enc.movq_rm(Rax, (i * 8) as i32, R8);
            }
            for (i, src) in values[arms.first()?.params..].iter().enumerate() {
                enc.movq_mr((*src * 8) as i32, R9, Rax);
                enc.movq_rm(Rax, ((saved + i) * 8) as i32, R8);
            }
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
            transfers,
            registers: Cell::new(0),
            forwarded: Cell::new(0),
            copied: Cell::new(0),
            code: ExecutableBuffer::map(&verified).ok()?,
            inputs: prefix.inputs,
            direct,
            admissions,
            repeat_limit,
            words: scratch + SLOTS + span.map_or(0, Span::words),
            window: span.map(|s| Window::new(s, memory)),
            cells,
            counts,
            arms: arms.len(),
            outputs,
            pending: resume,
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
        r.register_results = r.register_results.saturating_add(self.registers.get());
        r.forwarded_results = r.forwarded_results.saturating_add(self.forwarded.get());
        r.copied_results = r.copied_results.saturating_add(self.copied.get());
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
        // Taken backedges prove one full traversal apiece. Charge the
        // final iteration only through its faulting arm, inclusive.
        let hits: [u64; 4] = if self.direct {
            if miss {
                return Err(Trap::Inconsistent);
            }
            let last = fault.map_or(self.arms, |(i, _, _)| i + 1);
            std::array::from_fn(|i| {
                if i >= self.arms {
                    0
                } else {
                    edges + u64::from(i < last)
                }
            })
        } else {
            words[self.counts..self.counts + 4]
                .try_into()
                .map_err(|_| Trap::Inconsistent)?
        };
        if self.direct && self.arms > 1 {
            let mut reused = 0;
            let mut copied = 0;
            let mut registers = 0;
            for (&n, &(reuse, copy, register)) in
                hits.iter().zip(&self.transfers).take(self.arms).skip(1)
            {
                registers += n * u64::from(register);
                reused += n * u64::from(reuse);
                copied += n * u64::from(copy);
            }
            self.registers
                .set(self.registers.get().saturating_add(registers));
            self.forwarded
                .set(self.forwarded.get().saturating_add(reused));
            self.copied.set(self.copied.get().saturating_add(copied));
        }
        let entered = hits.iter().sum::<u64>();
        if !self.direct && entered != calls {
            return Err(Trap::Inconsistent);
        }
        let wrappers = if self.direct {
            self.admissions - self.arms as u64
        } else {
            self.admissions - 1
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
            branches: branches + calls - u64::from(fault.is_some())
                + if !self.direct && self.admissions == 2 {
                    edges + 1
                } else {
                    0
                },
        }))
    }
}
