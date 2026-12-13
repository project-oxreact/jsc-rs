// SPDX-License-Identifier: BSD-3-Clause
//! Whole numeric calls and linear call graphs at hot direct loop sites.
//! Intermediate results must be the complete argument list of the next
//! operation. Otherwise ordinary dispatch preserves the real frames.
use super::*;
use crate::baseline::wasm_native::{Arm, LoopCode, Schedule};
use crate::wasm_exec::Trap;

#[derive(Default)]
pub(super) struct GraphSite {
    heat: Cell<u8>,
    version: OnceCell<Option<Version>>,
}
struct Version {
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
            graph_entries,
            native_entries,
            native_branches,
            batched_backedges,
            native_traps
        );
    }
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
        let n = g.heat.get().saturating_add(1);
        g.heat.set(n);
        if n < 6 {
            return None;
        }
        let hot = caller.hot.as_ref()?;
        let v = g
            .version
            .get_or_init(|| self.compile_graph(plan, caller, funcs, space.imported()))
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
        let wrapper = if top.code.iter().any(|op| matches!(op, Op::Call { .. })) {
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
            if std::ptr::eq(f, caller)
                || !f.handlers.is_empty()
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
                || f.local_types.iter().any(|ty| !matches!(ty, 0x7c..=0x7f))
            {
                return None;
            }
            let sig = pool.types.get(f.type_id)?;
            for (result, count) in [(false, f.params), (true, f.results)] {
                for n in 0..count {
                    if matches!(sig.slot(result, n as usize)?.coarse(), ValueType::Ref(_)) {
                        return None;
                    }
                }
            }
            work += p.proc.len();
            cost += p.blocks.len();
            arms.push(Arm {
                selector: 0,
                immutable: p.immutable,
                proc: &p.proc,
                blocks: &p.blocks,
                params: f.params as usize,
                locals: f.locals as usize,
                results: f.results as usize,
            });
        }
        let left = pool.native.get().checked_sub(cost)?;
        pool.work.set(pool.work.get().checked_sub(work)?);
        let code = LoopCode::compile(
            &plan.proc,
            self.start,
            prefix,
            suffix,
            Schedule::Direct {
                bodies: &arms,
                wrapper: wrapper.is_some(),
            },
            &pool.memory,
            plan.immutable,
        )?;
        pool.native.set(left);
        Some(Version {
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
        let calls = exit.edges + 1;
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
