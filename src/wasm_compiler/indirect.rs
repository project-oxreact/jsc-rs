// SPDX-License-Identifier: BSD-3-Clause
//! Guard local function tables at a published Wasm call boundary. Nothing
//! in the cache owns a code pointer, borrowed table slot or live VM frame.
use super::*;
use crate::baseline::wasm_native::{Bridge, Route};
use std::cell::{OnceCell, RefCell};
const WAYS: usize = 4;
#[path = "profile_site.rs"]
mod profile_site;
use crate::wasm_exec::transition::{Recipe, Space};
#[derive(Clone, Copy)]
struct Binding {
    selector: u32,
    version: u64,
    index: usize,
    epoch: u64,
    recipe: Recipe,
}

enum Selector {
    Constant(u32),
    Local(usize),
}
struct Linked {
    wrapper: Option<(usize, u64)>,
    function: usize,
    generation: u64,
    code: Option<Rc<Bridge>>,
}
fn safe_prefix(op: Op) -> bool {
    direct::infallible(op) || matches!(op, Op::Const(0))
}
fn selector(plan: &Plan, pc: usize, caller: &Func) -> Option<Selector> {
    let b = plan.blocks.get(&pc)?;
    // Table inspection cannot move before a possibly trapping prefix.
    if caller.code.len() > 256
        || !caller
            .code
            .get(pc..b.next.checked_sub(1)?)?
            .iter()
            .copied()
            .all(safe_prefix)
    {
        return None;
    }
    let v = plan.proc.get_value(*b.outputs.last()?)?;
    if let Some(value) = v.as_const32() {
        return Some(Selector::Constant(value as u32));
    }
    if v.opcode() != crate::b3::Opcode::Trunc {
        return None;
    }
    let slot = plan.proc.get_value(v.child(0))?.as_argument_reg()?.index() as usize;
    (plan.immutable & (1 as Mask).checked_shl(slot as u32)? != 0).then_some(Selector::Local(slot))
}

use crate::wasm_exec::{Table, Trap};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    wrapper: Option<(usize, u64)>,
    bridge_only: bool,
    selector: u32,
    version: u64,
    function: usize,
    generation: u64,
}
#[derive(Default)]
pub(crate) struct Site {
    profile: profile_site::ProfileSite,
    table: usize,
    selector: OnceCell<Option<Selector>>,
    links: RefCell<[Option<Linked>; WAYS]>,
    evictions: Cell<u64>,
    vm: [Cell<Option<Binding>>; WAYS],
    next_vm: Cell<usize>,
    resolved: Cell<u64>,
    hits: Cell<u64>,
    retired: RefCell<Option<Box<Report>>>,
    ty: u32,
    version: Cell<Option<(u64, u64)>>,
    targets: Cell<[Option<Stamp>; WAYS]>,
    guards: Cell<u64>,
    misses: Cell<u64>,
    invalidations: Cell<u64>,
    calls: Cell<u64>,
    regions: Cell<u64>,
}
fn bump(cell: &Cell<u64>) {
    cell.set(cell.get().saturating_add(1));
}
impl Site {
    pub(crate) fn find(blocks: &BTreeMap<usize, Block>) -> BTreeMap<usize, Self> {
        blocks
            .iter()
            .filter_map(|(&pc, b)| {
                let Op::CallIndirect {
                    tail: false,
                    table: Some(table),
                    ty,
                    ..
                } = b.exit
                else {
                    return None;
                };
                Some((
                    pc,
                    Self {
                        table: table as usize,
                        ty,
                        ..Default::default()
                    },
                ))
            })
            .take(8)
            .collect()
    }
    pub(crate) fn report(&self, r: &mut Report) {
        self.profile.report(r);
        for code in self
            .links
            .borrow()
            .iter()
            .flatten()
            .filter_map(|link| link.code.as_ref())
        {
            code.report(r);
        }
        if let Some(old) = self.retired.borrow().as_deref() {
            macro_rules! carry{($($field:ident),*)=>{$(r.$field=r.$field.saturating_add(old.$field);)*}}
            carry!(
                native_entries,
                indirect_bridge_entries,
                indirect_bridge_calls,
                native_branches,
                batched_backedges,
                native_traps,
                native_memory_entries,
                native_narrow_entries,
                window_checks,
                window_misses,
                window_accesses,
                relocation_exits
            );
        }
        r.indirect_evictions = r.indirect_evictions.saturating_add(self.evictions.get());
        r.indirect_sites += 1;
        r.indirect_vm_hits = r.indirect_vm_hits.saturating_add(self.hits.get());
        r.indirect_vm_resolutions = r
            .indirect_vm_resolutions
            .saturating_add(self.resolved.get());
        r.indirect_regions = r.indirect_regions.saturating_add(self.regions.get());
        r.indirect_guards = r.indirect_guards.saturating_add(self.guards.get());
        r.indirect_calls = r.indirect_calls.saturating_add(self.calls.get());
        r.indirect_invalidations = r
            .indirect_invalidations
            .saturating_add(self.invalidations.get());
        r.indirect_misses = r.indirect_misses.saturating_add(self.misses.get());
    }
}

pub(crate) struct Dispatch<'a> {
    plan: &'a Plan,
    site: &'a Site,
    table: &'a Table,
    funcs: &'a [Func],
    caller: &'a Func,
    pool: &'a Pool,
    space: Space<'a>,
    capacity: (usize, usize),
}
impl<'a> Dispatch<'a> {
    pub(super) fn new(
        plan: &'a Plan,
        site: &'a Site,
        funcs: &'a [Func],
        caller: &'a Func,
        space: Space<'a>,
        capacity: (usize, usize),
    ) -> Option<Self> {
        let pool = &caller.hot.as_ref()?.pool;
        let table = pool.tables.get(site.table)?.as_ref()?;
        Some(Self {
            plan,
            site,
            table,
            funcs,
            caller,
            pool,
            space,
            capacity,
        })
    }

    fn resolve(&self, selector: u32, version: u64, index: usize) -> Option<Recipe> {
        let epoch = self.space.epoch(index)?;
        let s = self.site;
        let mut free = None;
        for cell in &s.vm {
            if let Some(hit) = cell.get() {
                if hit.selector != selector {
                    continue;
                }
                if (hit.version, hit.index, hit.epoch) == (version, index, epoch) {
                    bump(&s.hits);
                    return Some(hit.recipe);
                }
                cell.set(None);
                bump(&s.invalidations);
            }
            free = Some(cell);
        }
        let recipe = self.space.resolve(index, self.funcs.len(), s.ty)?;
        let cell = free.unwrap_or_else(|| {
            let i = s.next_vm.get();
            s.next_vm.set((i + 1) % WAYS);
            &s.vm[i]
        });
        cell.set(Some(Binding {
            selector,
            version,
            index,
            epoch,
            recipe,
        }));
        bump(&s.resolved);
        Some(recipe)
    }

    fn target(
        &self,
        selector: u32,
        peak: usize,
        scratch: &mut Scratch,
    ) -> Option<(Stamp, &'a Func)> {
        let site = self.site;
        bump(&site.guards);
        // Copy only an index and a version under the same short borrow.
        // In particular never retain the borrow over a slow VM call.
        let (version, index) = self.table.observe_call(selector)?;
        let epoch = (self.pool.memory.generation(), self.pool.turn.get());
        if site
            .version
            .replace(Some(epoch))
            .is_some_and(|v| v != epoch)
        {
            site.targets.set([None; WAYS]);
            bump(&site.invalidations);
        }
        // A write to another slot cannot displace a hot target. Include
        // the publication stamp to distinguish a remove/reinsert of the same function.
        let mut targets = site.targets.get();
        let way = targets
            .iter()
            .position(|v| v.is_some_and(|t| t.selector == selector));
        if let Some(i) = way
            && targets[i].is_some_and(|t| t.version != version)
        {
            targets[i] = None;
            site.targets.set(targets);
            bump(&site.invalidations);
        }
        let index = index?;
        let imported = self.space.imported();
        if index < imported || index - imported >= self.funcs.len() {
            scratch.handoff = self.resolve(selector, version, index);
            return None;
        }
        let function = index - imported;
        let callee = self.funcs.get(function)?;
        if std::ptr::eq(self.caller, callee) || callee.type_id != site.ty || callee.hot.is_none() {
            return None;
        }
        // Wasm checks the selected entry and signature before opening the
        // frame. On any admission miss the untouched selector still exists.
        if peak
            .checked_add(callee.locals as usize)?
            .checked_add(callee.max_height as usize)?
            > self.capacity.0
        {
            return None;
        }
        // A forwarding frame has no effects or live locals of its own.
        // Its arguments still occupy slots below the inner operands. Undo
        // neither admission on failure: if either check cannot be proven,
        // dispatch opens each real frame in order on the remaining budget.
        let (function, callee, wrapper) = if let [
            forward @ ..,
            Op::Call {
                function: inner,
                tail: false,
                ..
            },
            Op::Return,
        ] = callee.code.as_slice()
        {
            if self.capacity.1 < 2
                || callee.locals != 0
                || !callee.handlers.is_empty()
                || forward.len() != callee.params as usize
                || forward.len() > 16
                || !forward
                    .iter()
                    .enumerate()
                    .all(|(i, op)| matches!(op,Op::LocalGet(j) if *j as usize==i))
                || callee.plan.try_borrow().ok()?.is_none()
            {
                return None;
            }
            let nested = (*inner as usize).checked_sub(imported)?;
            let body = self.funcs.get(nested)?;
            if nested == function
                || std::ptr::eq(body, self.caller)
                || body.hot.is_none()
                || body.type_id != site.ty
                || peak
                    .checked_add(forward.len())?
                    .checked_add(body.locals as usize)?
                    .checked_add(body.max_height as usize)?
                    > self.capacity.0
            {
                return None;
            }
            (nested, body, Some((function, callee.generation.get())))
        } else {
            (function, callee, None)
        };
        let mut stamp = Stamp {
            wrapper,
            bridge_only: way.and_then(|i| targets[i]).is_some_and(|t| t.bridge_only),
            selector,
            version,
            function,
            generation: callee.generation.get(),
        };
        if let Some(i) = way
            && targets[i] == Some(stamp)
        {
            if i != 0 {
                targets[..=i].rotate_right(1);
                site.targets.set(targets);
            }
            return Some((stamp, callee));
        }
        let installed = callee.plan.try_borrow().ok()?;
        let plan = installed.as_ref()?;
        let full = plan
            .region
            .as_ref()
            .is_some_and(|region| region.returns_only());
        let leaf = plan.blocks.len() == 1
            && plan.native.contains_key(&0)
            && matches!(plan.blocks.get(&0)?.exit, Op::Return);
        if callee.code.len() > 64 {
            return None;
        }
        stamp.bridge_only = wrapper.is_some()
            || callee.code.iter().any(|op| {
                matches!(
                    op,
                    Op::Load { .. } | Op::Store { .. } | Op::GlobalGet(..) | Op::GlobalSet(..)
                )
            });
        if !(leaf || full || stamp.bridge_only)
            || !callee.code.iter().all(|&op| {
                direct::infallible(op)
                    || matches!(
                        op,
                        Op::Return
                            | Op::Load { .. }
                            | Op::Store { .. }
                            | Op::GlobalGet(..)
                            | Op::GlobalSet(..)
                            | Op::Numeric(0x6d..=0x70 | 0x80 | 0x82)
                            | Op::Br(_)
                            | Op::BrIf(_)
                            | Op::Jump(_)
                            | Op::BrTable { .. }
                            | Op::IfFalse(_)
                    )
            })
        {
            return None;
        }
        let sig = self.pool.types.of(site.ty)?;
        for (result, count) in [(false, callee.params), (true, callee.results)] {
            for i in 0..count {
                if matches!(sig.slot(result, i as usize)?.coarse()?, ValueType::Ref(_)) {
                    return None;
                }
            }
        }
        if callee
            .local_types
            .iter()
            .any(|ty| !matches!(ty, 0x7c..=0x7f))
        {
            return None;
        }
        let victim = way
            .or_else(|| targets.iter().position(Option::is_none))
            .unwrap_or_else(|| {
                bump(&site.evictions);
                WAYS - 1
            });
        targets[..=victim].rotate_right(1);
        targets[0] = Some(stamp);
        site.targets.set(targets);
        // First observation runs the normal call and establishes the site.
        None
    }

    fn build(&self, pc: usize, callee: &Func, nested: bool) -> Option<Bridge> {
        let prefix = self.plan.blocks.get(&pc)?;
        let suffix = self.plan.blocks.get(&prefix.next)?;
        if self.caller.code.len() > 256 || suffix.next <= prefix.next {
            return None;
        }
        let installed = callee.plan.try_borrow().ok()?;
        let plan = installed.as_ref()?;
        let cost = plan.blocks.len().checked_add(2)?;
        let remaining = self.pool.native.get().checked_sub(cost)?;
        let work = plan.proc.len()
            + self.plan.proc.block_values(prefix.id).len()
            + self.plan.proc.block_values(suffix.id).len();
        self.pool.work.set(self.pool.work.get().checked_sub(work)?);
        // Calls, table writes and possible traps require the real frame.
        // Only duplicate the two straight-line segments around this site.
        if !self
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
        let code = Bridge::compile(Route {
            nested,
            caller: &self.plan.proc,
            memory: &self.pool.memory,
            immutable: (self.plan.immutable, plan.immutable),
            pc,
            prefix,
            suffix,
            callee: &plan.proc,
            blocks: &plan.blocks,
            params: callee.params as usize,
            locals: callee.locals as usize,
            results: callee.results as usize,
        })?;
        self.pool.native.set(remaining);
        Some(code)
    }

    fn bridge(&self, pc: usize, stamp: Stamp, callee: &Func) -> Option<Rc<Bridge>> {
        // Code is independent of the table address. Hold it only for
        // this invocation and require a freshly checked stamp on every hit.
        let mut links = self.site.links.borrow_mut();
        if let Some(i) = links.iter().position(|l| {
            l.as_ref().is_some_and(|l| {
                (l.function, l.generation, l.wrapper)
                    == (stamp.function, stamp.generation, stamp.wrapper)
            })
        }) {
            if i != 0 {
                links[..=i].rotate_right(1);
            }
            return links[0].as_ref()?.code.clone();
        }
        let code = self.build(pc, callee, stamp.wrapper.is_some()).map(Rc::new);
        if let Some(code) = links[WAYS - 1].as_ref().and_then(|l| l.code.as_ref()) {
            code.report(
                self.site
                    .retired
                    .borrow_mut()
                    .get_or_insert_with(Default::default),
            );
        }
        links.rotate_right(1);
        links[0] = Some(Linked {
            function: stamp.function,
            wrapper: stamp.wrapper,
            generation: stamp.generation,
            code: code.clone(),
        });
        code
    }

    pub(super) fn run(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        scratch: &mut Scratch,
        origin: &mut usize,
        fuel: &mut u64,
    ) -> Result<(usize, Op, u64), Trap> {
        let hint = self
            .site
            .selector
            .get_or_init(|| selector(self.plan, pc, self.caller));
        let early = match hint {
            Some(Selector::Constant(s)) => Some(*s),
            Some(Selector::Local(i)) => {
                Some(*stack.get(base + *i).ok_or(Trap::Inconsistent)? as u32)
            }
            None => None,
        };
        if early.is_none()
            && let Some(result) = self.run_selected(pc, base, stack, scratch, origin, fuel)?
        {
            return Ok(result);
        }
        let guarded = if let Some(value) = early {
            let peak = self.plan.blocks[&pc]
                .outputs
                .len()
                .checked_sub(1)
                .ok_or(Trap::Inconsistent)?;
            Some(self.target(value, peak, scratch))
        } else {
            None
        };
        if let Some(Some((stamp, callee))) = guarded
            && let Some(code) = self.bridge(pc, stamp, callee)
        {
            let before = *fuel;
            let result = code.execute(base, stack, &mut scratch.words, fuel, origin);
            // A failed range guard has not published any effects or spent
            // fuel. Resume at the original prefix and open the real frame.
            if !matches!(result, Ok(None)) {
                let edges = (before - *fuel) / (2 + u64::from(stamp.wrapper.is_some()));
                if let Some((idx, _)) = stamp.wrapper
                    && let Some(h) = &self.funcs[idx].hot
                {
                    h.update(|p| p.entries = p.entries.saturating_add(edges + 1));
                    if result.is_err() {
                        h.cool();
                    }
                }
                self.record(callee, edges + 1);
                if result.is_err() {
                    scratch.fault_function = Some(stamp.function);
                    if let Some(h) = &self.caller.hot {
                        h.repeated(edges);
                    }
                }
                return result?.ok_or(Trap::Inconsistent);
            }
        }
        let (next, exit) = self.plan.execute(pc, base, stack, scratch, origin, fuel)?;
        let selector = *stack.last().ok_or(Trap::Inconsistent)? as u32;
        let top = stack.len().checked_sub(1).ok_or(Trap::Inconsistent)?;
        let peak = top.checked_sub(base).ok_or(Trap::Inconsistent)?;
        let Some((stamp, callee)) = guarded.unwrap_or_else(|| self.target(selector, peak, scratch))
        else {
            if scratch.handoff.is_none() {
                bump(&self.site.misses);
            }
            return Ok((next, exit, 0));
        };
        if early.is_none() {
            self.site.profile.observe(stamp);
        }
        if stamp.bridge_only {
            bump(&self.site.misses);
            return Ok((next, exit, 0));
        }
        let published = callee.plan.borrow();
        let plan = published.as_ref().ok_or(Trap::Inconsistent)?;
        let start = top
            .checked_sub(callee.params as usize)
            .ok_or(Trap::Inconsistent)?;
        let locals = top + callee.locals as usize;
        // The outer dispatch already guarded call depth and positive fuel.
        // A fault here belongs to the callee, after admission.
        *fuel = fuel.checked_sub(1).ok_or(Trap::OutOfFuel)?;
        stack.truncate(top);
        stack.resize(locals, 0);
        self.record(callee, 1);
        let (_, terminal) = plan
            .execute(0, start, stack, scratch, origin, fuel)
            .inspect_err(|_| scratch.fault_function = Some(stamp.function))?;
        if !matches!(terminal, Op::Return) || stack.len() != locals + callee.results as usize {
            return Err(Trap::Inconsistent);
        }
        stack.copy_within(locals.., start);
        stack.truncate(start + callee.results as usize);
        Ok((next, Op::Jump(next as u32), 0))
    }

    fn record(&self, callee: &Func, calls: u64) {
        self.site
            .calls
            .set(self.site.calls.get().saturating_add(calls));
        if callee
            .plan
            .borrow()
            .as_ref()
            .is_some_and(|p| p.region.is_some())
        {
            self.site
                .regions
                .set(self.site.regions.get().saturating_add(calls));
        }
        if let Some(h) = &callee.hot {
            h.update(|p| p.entries = p.entries.saturating_add(calls));
        }
    }
}
