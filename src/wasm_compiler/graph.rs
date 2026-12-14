// SPDX-License-Identifier: BSD-3-Clause
//! Whole numeric calls, short chains and diamonds at hot direct loop sites.
//! Intermediate results must be the complete argument list of the next
//! operation. Otherwise ordinary dispatch preserves the real frames.
use super::*;
use crate::baseline::wasm_native::{Arm, LoopCode, Schedule};
use crate::wasm_exec::Trap;

#[derive(Default)]
pub(super) struct GraphSite {
    heat: Cell<u32>,
    version: OnceCell<Option<Version>>,
}
struct Version {
    diamond: bool,
    functions: Vec<(usize, u64)>,
    wrapper: Option<(usize, u64)>,
    peak: usize,
    code: LoopCode,
    stats: Cell<Report>,
}
pub(crate) struct Guarded<'a> {
    v: &'a Version,
    funcs: &'a [Func],
    original: &'a Plan,
    hot: &'a Hot,
    space: crate::wasm_exec::transition::Space<'a>,
}
impl GraphSite {
    pub(super) fn report(&self, out: &mut Report) {
        let Some(Some(v)) = self.version.get() else {
            return;
        };
        v.code.report(out);
        let s = v.stats.get();
        out.direct_sites += 1;
        macro_rules! carry{($($f:ident),*)=>{$(out.$f=out.$f.saturating_add(s.$f);)*}}
        carry!(
            direct_calls,
            direct_misses,
            graph_calls,
            diamond_entries,
            diamond_exits,
            graph_entries,
            native_entries,
            native_branches,
            batched_backedges,
            native_traps
        );
    }
}
// Unsupported arms remain genuine Wasm calls. In particular a grow
// or an import must be free to replace storage or reenter the VM.
fn eligible(f: &Func) -> bool {
    !(!f.handlers.is_empty()
        || f.code.len() > 64
        || !f.code.iter().all(|&op| {
            infallible(op)
                || matches!(
                    op,
                    Op::Numeric(0x6d..=0x70 | 0x80 | 0x82)
                        | Op::Br(_)
                        | Op::BrIf(_)
                        | Op::IfFalse(_)
                        | Op::BrTable { .. }
                        | Op::Jump(_)
                        | Op::Return
                        | Op::Load { .. }
                        | Op::Store { .. }
                        | Op::GlobalGet(..)
                        | Op::GlobalSet(..)
                )
        })
        || f.local_types.iter().any(|ty| !matches!(ty, 0x7c..=0x7f)))
}
fn diamond_candidate(f: &Func) -> bool {
    f.code.len() <= 64
        && f.code.iter().any(|op| matches!(op, Op::IfFalse(_)))
        && f.code.iter().any(|op| matches!(op, Op::Call { .. }))
}
impl Site {
    pub(super) fn graph<'a>(
        &'a self,
        plan: &'a Plan,
        caller: &'a Func,
        funcs: &'a [Func],
        space: crate::wasm_exec::transition::Space<'a>,
        capacity: (usize, usize),
    ) -> Option<Guard<'a>> {
        let g = &self.graph;
        let hot = caller.hot.as_ref()?;
        let v = if let Some(installed) = g.version.get() {
            installed
        } else {
            let n = g.heat.get().saturating_add(1);
            g.heat.set(n);
            if n < 6 {
                return None;
            }
            // The caller only starts counting here after the wrapper
            // tiers up. A balanced diamond needs another threshold of
            // calls for both arms to have a chance to publish a plan.
            // Avoid permanently caching a miss during this interval.
            if n <= hot.pool.threshold
                && n < u32::MAX
                && diamond_candidate(funcs.get(self.function.checked_sub(space.imported())?)?)
            {
                return None;
            }
            g.version
                .get_or_init(|| self.compile_graph(plan, caller, funcs, space.imported()))
        }
        .as_ref()?;
        if v.peak > capacity.0
            || capacity.1 < 1 + usize::from(v.wrapper.is_some())
            || !v
                .functions
                .iter()
                .chain(&v.wrapper)
                .all(|&(i, generation)| {
                    funcs.get(i).is_some_and(|f| {
                        f.generation.get() == generation
                            && f.hot
                                .as_ref()
                                .is_some_and(|h| Rc::ptr_eq(&h.pool, &hot.pool))
                    })
                })
        {
            return None;
        }
        Some(Guard::Graph(Guarded {
            v,
            funcs,
            original: plan,
            space,
            hot,
        }))
    }
    fn compile_graph(
        &self,
        plan: &Plan,
        caller: &Func,
        funcs: &[Func],
        imported: usize,
    ) -> Option<Version> {
        let pool = &caller.hot.as_ref()?.pool;
        let prefix = plan.blocks.get(&self.start)?;
        let suffix = plan.blocks.get(&prefix.next)?;
        if caller.code.len() > 256
            || suffix.next <= prefix.next
            || !matches!(suffix.exit, Op::BrIf(_))
            || !caller
                .code
                .get(self.start..self.call)?
                .iter()
                .chain(caller.code.get(prefix.next..suffix.next.checked_sub(1)?)?)
                .copied()
                .all(infallible)
        {
            return None;
        }
        let index = self.function.checked_sub(imported)?;
        let top = funcs.get(index)?;
        if top.code.len() > 64 || !top.handlers.is_empty() {
            return None;
        }
        let mut peak = self
            .peak_before
            .checked_add(top.locals as usize)?
            .checked_add(top.max_height as usize)?;
        let mut functions = Vec::new();
        let mut arms_taken = vec![];
        let top_plan = top.plan.try_borrow().ok()?;
        let mut diamond = None;
        let wrapper = if diamond_candidate(top) {
            // A pure predicate, two calls of the original parameters and
            // one typed join. A cold arm can return to the original call
            // without duplicating an effect or consuming its admission.
            let plan = top_plan.as_ref()?;
            let predicate = plan.blocks.get(&0)?;
            let Op::IfFalse(other) = predicate.exit else {
                return None;
            };
            let other = other as usize;
            let end = other.checked_sub(1)?;
            let Op::Jump(join) = *top.code.get(end)? else {
                return None;
            };
            let join = join as usize;
            let post = plan.blocks.get(&join)?;
            let pure =
                |op: &Op| infallible(*op) && !matches!(op, Op::LocalSet(_) | Op::LocalTee(_));
            if top.locals != 0
                || !matches!(post.exit, Op::Return)
                || !top
                    .code
                    .get(..predicate.next.checked_sub(1)?)?
                    .iter()
                    .all(pure)
                || !top
                    .code
                    .get(join..post.next.checked_sub(1)?)?
                    .iter()
                    .all(pure)
            {
                return None;
            }
            let live = predicate.outputs.len().checked_sub(top.params as usize)?;
            let sig = pool.types.get(top.type_id)?;
            for (result, count) in [(false, top.params), (true, top.results)] {
                for n in 0..count {
                    if matches!(sig.slot(result, n as usize)?.coarse()?, ValueType::Ref(_)) {
                        return None;
                    }
                }
            }
            for (bit, range) in [(1, predicate.next..end), (0, other..join)] {
                let [
                    args @ ..,
                    Op::Call {
                        function,
                        tail: false,
                        params,
                    },
                ] = top.code.get(range)?
                else {
                    return None;
                };
                if *params != top.params
                    || args.len() != top.params as usize
                    || !args
                        .iter()
                        .enumerate()
                        .all(|(i, op)| matches!(op,Op::LocalGet(n) if *n as usize==i))
                {
                    return None;
                }
                let Some(nested) = (*function as usize).checked_sub(imported) else {
                    continue;
                };
                let f = funcs.get(nested)?;
                if nested == index
                    || std::ptr::eq(caller, f)
                    || !eligible(f)
                    || f.plan.try_borrow().ok()?.is_none()
                {
                    continue;
                }
                peak = peak.max(
                    self.peak_before
                        .checked_add(live)?
                        .checked_add(f.params as usize)?
                        .checked_add(f.locals as usize)?
                        .checked_add(f.max_height as usize)?,
                );
                functions.push((nested, f.generation.get()));
                arms_taken.push(bit);
            }
            if functions.is_empty() {
                return None;
            }
            diamond = Some((&plan.proc, predicate, post));
            Some((index, top.generation.get()))
        } else if top.code.iter().any(|op| matches!(op, Op::Call { .. })) {
            let [body @ .., Op::Return] = top.code.as_slice() else {
                return None;
            };
            let (forward, calls) = body.split_at_checked(top.params as usize)?;
            if top.locals != 0
                || !(1..=4).contains(&calls.len())
                || !forward
                    .iter()
                    .enumerate()
                    .all(|(i, op)| matches!(op,Op::LocalGet(x) if *x as usize==i))
            {
                return None;
            }
            for op in calls {
                let Op::Call {
                    function,
                    tail: false,
                    ..
                } = *op
                else {
                    return None;
                };
                let nested = (function as usize).checked_sub(imported)?;
                let f = funcs.get(nested)?;
                if nested == index {
                    return None;
                }
                peak = peak.max(
                    self.peak_before
                        .checked_add(f.params as usize)?
                        .checked_add(f.locals as usize)?
                        .checked_add(f.max_height as usize)?,
                );
                functions.push((nested, f.generation.get()));
            }
            Some((index, top.generation.get()))
        } else {
            functions.push((index, top.generation.get()));
            None
        };
        let installed = functions
            .iter()
            .map(|&(i, _)| funcs[i].plan.try_borrow().ok())
            .collect::<Option<Vec<_>>>()?;
        let mut arms = vec![];
        let mut cost = 2;
        let mut work =
            plan.proc.block_values(prefix.id).len() + plan.proc.block_values(suffix.id).len();
        for (&(i, _), published) in functions.iter().zip(&installed) {
            let f = &funcs[i];
            let p = published.as_ref()?;
            if std::ptr::eq(f, caller) || !eligible(f) {
                return None;
            }
            let sig = pool.types.get(f.type_id)?;
            for (result, count) in [(false, f.params), (true, f.results)] {
                for n in 0..count {
                    if matches!(sig.slot(result, n as usize)?.coarse()?, ValueType::Ref(_)) {
                        return None;
                    }
                }
            }
            work += p.proc.len();
            cost += p.blocks.len();
            arms.push(Arm {
                selector: arms_taken.get(arms.len()).copied().unwrap_or(0),
                immutable: p.immutable,
                proc: &p.proc,
                blocks: &p.blocks,
                params: f.params as usize,
                locals: f.locals as usize,
                results: f.results as usize,
            });
        }
        let schedule = if let Some((proc, predicate, join)) = diamond {
            work += proc.block_values(predicate.id).len() + proc.block_values(join.id).len();
            cost += 2;
            Schedule::Diamond {
                bodies: &arms,
                proc,
                predicate,
                join,
            }
        } else {
            Schedule::Direct {
                bodies: &arms,
                wrapper: wrapper.is_some(),
            }
        };
        let left = pool.native.get().checked_sub(cost)?;
        pool.work.set(pool.work.get().checked_sub(work)?);
        let code = LoopCode::compile(
            &plan.proc,
            self.start,
            prefix,
            suffix,
            schedule,
            &pool.memory,
            plan.immutable,
        )?;
        pool.native.set(left);
        Some(Version {
            diamond: diamond.is_some(),
            functions,
            wrapper,
            peak,
            code,
            stats: Cell::default(),
        })
    }
}
impl Guarded<'_> {
    pub(super) fn run(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        scratch: &mut Scratch,
        site: &mut usize,
        fuel: &mut u64,
    ) -> Result<(usize, Op, u64), Trap> {
        let v = self.v;
        let mut stats = v.stats.get();
        let Some(exit) = v
            .code
            .run(base, stack, &mut scratch.words, fuel, self.space.1)?
        else {
            stats.direct_misses = stats.direct_misses.saturating_add(1);
            v.stats.set(stats);
            let (next, op) = self
                .original
                .execute(pc, base, stack, scratch, site, fuel)?;
            return Ok((next, op, 0));
        };
        let calls = exit.edges + u64::from(!exit.miss);
        if v.diamond {
            stats.diamond_entries = stats.diamond_entries.saturating_add(1);
            stats.diamond_exits = stats.diamond_exits.saturating_add(u64::from(exit.miss));
        }
        stats.direct_calls = stats.direct_calls.saturating_add(calls);
        stats.graph_entries = stats.graph_entries.saturating_add(1);
        stats.graph_calls = stats
            .graph_calls
            .saturating_add(exit.hits.iter().sum::<u64>() + calls * u64::from(v.wrapper.is_some()));
        stats.native_entries = stats.native_entries.saturating_add(1);
        stats.native_branches = stats.native_branches.saturating_add(exit.branches);
        stats.native_traps = stats
            .native_traps
            .saturating_add(u64::from(exit.fault.is_some()));
        stats.batched_backedges = stats.batched_backedges.saturating_add(exit.edges);
        v.stats.set(stats);
        for (&(i, _), n) in v.functions.iter().zip(exit.hits) {
            if let Some(h) = &self.funcs[i].hot {
                h.update(|p| p.entries = p.entries.saturating_add(n));
            }
        }
        if let Some((i, _)) = v.wrapper
            && let Some(h) = &self.funcs[i].hot
        {
            h.update(|p| p.entries = p.entries.saturating_add(calls));
            if exit.fault.is_some() {
                h.cool();
            }
        }
        if let Some((index, at, trap)) = exit.fault {
            *site = at;
            scratch.fault_function = Some(v.functions[index].0);
            self.hot.repeated(exit.edges);
            return Err(trap);
        }
        Ok((exit.next, exit.op, exit.edges))
    }
}
