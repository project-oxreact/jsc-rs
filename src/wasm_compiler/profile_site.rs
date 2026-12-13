// SPDX-License-Identifier: BSD-3-Clause
//! Profile one native loop header and retain only its current mapping.
use super::*;
use crate::baseline::wasm_native::{Arm, LoopCode, Schedule};

struct Version {
    targets: Vec<Stamp>,
    epoch: (u64, u64),
    code: LoopCode,
}
#[derive(Default)]
pub(super) struct ProfileSite {
    heat: Cell<[Option<(Stamp, u16)>; WAYS]>,
    code: RefCell<Option<Rc<Version>>>,
    attempts: Cell<u8>,
    samples: Cell<u16>,
    disabled: Cell<bool>,
    stats: Cell<Report>,
}
impl ProfileSite {
    pub(super) fn report(&self, r: &mut Report) {
        if let Some(v) = self.code.borrow().as_ref() {
            v.code.report(r);
        }
        let s = self.stats.get();
        macro_rules! carry{($($f:ident),*)=>{$(r.$f=r.$f.saturating_add(s.$f);)*}}
        carry!(
            native_entries,
            native_branches,
            native_traps,
            batched_backedges,
            profile_entries,
            profile_calls,
            profile_exits,
            profile_versions,
            profile_retired,
            profile_checks,
            native_memory_entries,
            native_narrow_entries,
            relocation_exits,
            window_checks,
            window_accesses,
            window_misses
        );
    }
    pub(super) fn observe(&self, stamp: Stamp) {
        if stamp.wrapper.is_some() || self.disabled.get() {
            return;
        }
        let mut heat = self.heat.get();
        let i = heat
            .iter()
            .position(|slot| slot.is_some_and(|(s, _)| s.selector == stamp.selector))
            .or_else(|| heat.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                heat.iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.map(|(_, n)| n))
                    .unwrap()
                    .0
            });
        let n = heat[i].filter(|(s, _)| *s == stamp).map_or(0, |(_, n)| n);
        heat[i] = Some((stamp, n.saturating_add(1)));
        self.heat.set(heat);
        self.samples.set(self.samples.get().saturating_add(1));
    }
    fn update(&self, op: impl FnOnce(&mut Report)) {
        let mut stats = self.stats.get();
        op(&mut stats);
        self.stats.set(stats);
    }
    fn discard(&self) {
        if let Some(v) = self.code.borrow_mut().take() {
            self.update(|s| {
                v.code.window_report(s);
                s.profile_retired += 1
            });
        }
    }
    fn retire(&self) {
        self.discard();
        self.samples.set(0);
        self.heat.set([None; WAYS]);
    }
}
impl Dispatch<'_> {
    fn epoch(&self) -> (u64, u64) {
        (self.pool.memory.generation(), self.pool.turn.get())
    }
    fn live(&self, s: Stamp) -> bool {
        self.table.observe_call(s.selector)
            == Some((s.version, Some(s.function + self.space.imported())))
            && self.funcs.get(s.function).is_some_and(|f| {
                f.generation.get() == s.generation
                    && f.type_id == self.site.ty
                    && f.hot
                        .as_ref()
                        .is_some_and(|h| std::ptr::eq(h.pool.as_ref(), self.pool))
            })
    }
    fn compile_loop(&self, pc: usize, targets: Vec<Stamp>) -> Option<Version> {
        let prefix = self.plan.blocks.get(&pc)?;
        let suffix = self.plan.blocks.get(&prefix.next)?;
        if self.caller.code.len() > 256
            || suffix.next <= prefix.next
            || !self
                .caller
                .code
                .get(pc..prefix.next.checked_sub(1)?)?
                .iter()
                .chain(
                    self.caller
                        .code
                        .get(prefix.next..suffix.next.checked_sub(1)?)?,
                )
                .copied()
                .all(safe_prefix)
        {
            return None;
        }
        let installed = targets
            .iter()
            .map(|s| self.funcs[s.function].plan.try_borrow().ok())
            .collect::<Option<Vec<_>>>()?;
        let mut arms = Vec::new();
        let mut cost = 2;
        let mut work = self.plan.proc.block_values(prefix.id).len()
            + self.plan.proc.block_values(suffix.id).len();
        for (stamp, p) in targets.iter().zip(&installed) {
            let f = &self.funcs[stamp.function];
            let plan = p.as_ref()?;
            cost += plan.blocks.len();
            work += plan.proc.len();
            arms.push(Arm {
                selector: stamp.selector,
                immutable: plan.immutable,
                proc: &plan.proc,
                blocks: &plan.blocks,
                params: f.params as usize,
                locals: f.locals as usize,
                results: f.results as usize,
            });
        }
        let left = self.pool.native.get().checked_sub(cost)?;
        self.pool.work.set(self.pool.work.get().checked_sub(work)?);
        let code = LoopCode::compile(
            &self.plan.proc,
            pc,
            prefix,
            suffix,
            Schedule::Table(&arms),
            &self.pool.memory,
            self.plan.immutable,
        )?;
        self.pool.native.set(left);
        Some(Version {
            targets,
            epoch: self.epoch(),
            code,
        })
    }
    fn selected(&self, pc: usize) -> Option<Rc<Version>> {
        let p = &self.site.profile;
        if p.disabled.get() {
            return None;
        }
        if let Some(v) = p.code.borrow().as_ref().cloned() {
            p.update(|s| {
                s.profile_checks = s.profile_checks.saturating_add(v.targets.len() as u64)
            });
            if v.epoch == self.epoch() && v.targets.iter().all(|s| self.live(*s)) {
                return Some(v);
            }
        }
        if p.code.borrow().is_some() {
            p.retire();
            return None;
        }
        if p.samples.get() < 12 || p.attempts.get() >= 6 {
            return None;
        }
        let mut list = p.heat.get();
        list.sort_by_key(|s| std::cmp::Reverse(s.map_or(0, |(_, n)| n)));
        let targets: Vec<_> = list
            .into_iter()
            .flatten()
            .filter(|(_, n)| *n >= 2)
            .map(|(s, _)| s)
            .filter(|s| self.live(*s))
            .collect();
        if targets.len() < 2 {
            p.samples.set(0);
            return None;
        }
        p.attempts.set(p.attempts.get() + 1);
        let Some(v) = self.compile_loop(pc, targets) else {
            p.disabled.set(true);
            return None;
        };
        p.update(|s| s.profile_versions += 1);
        let v = Rc::new(v);
        *p.code.borrow_mut() = Some(v.clone());
        Some(v)
    }
    pub(super) fn run_selected(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        scratch: &mut Scratch,
        origin: &mut usize,
        fuel: &mut u64,
    ) -> Result<Option<(usize, Op, u64)>, Trap> {
        let Some(v) = self.selected(pc) else {
            return Ok(None);
        };
        let peak = self.plan.blocks[&pc].outputs.len() - 1;
        for stamp in &v.targets {
            let f = &self.funcs[stamp.function];
            if peak
                .saturating_add(f.locals as usize)
                .saturating_add(f.max_height as usize)
                > self.capacity.0
            {
                return Ok(None);
            }
        }
        let Some(exit) = v
            .code
            .run(base, stack, &mut scratch.words, fuel, self.space.1)?
        else {
            return Ok(None);
        };
        let calls = exit.hits.iter().sum::<u64>();
        let profile = &self.site.profile;
        profile.update(|r| {
            r.native_entries = r.native_entries.saturating_add(1);
            r.profile_entries = r.profile_entries.saturating_add(1);
            r.profile_calls = r.profile_calls.saturating_add(calls);
            r.profile_exits = r.profile_exits.saturating_add(u64::from(exit.miss));
            r.native_branches = r.native_branches.saturating_add(exit.branches);
            r.native_traps = r
                .native_traps
                .saturating_add(u64::from(exit.fault.is_some()));
            r.batched_backedges = r.batched_backedges.saturating_add(exit.edges);
        });
        self.site
            .guards
            .set(self.site.guards.get().saturating_add(calls));
        for (s, n) in v.targets.iter().zip(exit.hits) {
            if n != 0 {
                self.record(&self.funcs[s.function], n);
            }
        }
        if let Some((i, at, trap)) = exit.fault {
            *origin = at;
            scratch.fault_function = Some(v.targets[i].function);
            if let Some(h) = &self.caller.hot {
                h.repeated(exit.edges);
            }
            return Err(trap);
        }
        if exit.miss {
            let selector = *stack.last().ok_or(Trap::Inconsistent)? as u32;
            // The machine already published the complete pending call. Learn
            // about the new slot, but never run its argument prefix again.
            if let Some((stamp, _)) = self.target(selector, peak, scratch) {
                profile.observe(stamp);
                if profile
                    .heat
                    .get()
                    .iter()
                    .flatten()
                    .any(|(s, n)| *s == stamp && *n >= 2)
                {
                    profile.discard();
                }
            }
            bump(&self.site.misses);
        }
        Ok(Some((exit.next, exit.op, exit.edges)))
    }
}
