// SPDX-License-Identifier: BSD-3-Clause
//! Guard local function tables at a published Wasm call boundary. Nothing
//! in the cache owns a code pointer, borrowed table slot or live VM frame.
use super::*;
use crate::wasm_exec::{Table, Trap};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    selector: u32,
    function: usize,
    generation: u64,
}
#[derive(Default)]
pub(crate) struct Site {
    table: usize,
    ty: u32,
    version: Cell<Option<(u64, u64, u64)>>,
    targets: Cell<[Option<Stamp>; 2]>,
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
        r.indirect_sites += 1;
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
    imported: usize,
    capacity: usize,
}
impl<'a> Dispatch<'a> {
    pub(super) fn new(
        plan: &'a Plan,
        site: &'a Site,
        funcs: &'a [Func],
        caller: &'a Func,
        imported: usize,
        capacity: usize,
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
            imported,
            capacity,
        })
    }

    fn target(&self, selector: u32, peak: usize) -> Option<&'a Func> {
        let site = self.site;
        bump(&site.guards);
        // Copy only an index and a version under the same short borrow.
        // In particular never retain the borrow over a slow VM call.
        let (version, index) = self.table.observe_call(selector)?;
        let epoch = (version, self.pool.memory.generation(), self.pool.turn.get());
        if site
            .version
            .replace(Some(epoch))
            .is_some_and(|v| v != epoch)
        {
            site.targets.set([None; 2]);
            bump(&site.invalidations);
        }
        let function = index?.checked_sub(self.imported)?;
        let callee = self.funcs.get(function)?;
        if std::ptr::eq(self.caller, callee) || callee.type_id != site.ty || callee.hot.is_none() {
            return None;
        }
        // Wasm checks the selected entry and signature before opening the
        // frame. On any admission miss the untouched selector still exists.
        if peak
            .checked_add(callee.locals as usize)?
            .checked_add(callee.max_height as usize)?
            > self.capacity
        {
            return None;
        }
        let stamp = Stamp {
            selector,
            function,
            generation: callee.generation.get(),
        };
        let targets = site.targets.get();
        if targets.contains(&Some(stamp)) {
            return Some(callee);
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
        if callee.code.len() > 64
            || !(leaf || full)
            || !callee.code.iter().all(|&op| {
                direct::infallible(op)
                    || matches!(
                        op,
                        Op::Return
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
        let sig = self.pool.types.get(site.ty)?;
        for (result, count) in [(false, callee.params), (true, callee.results)] {
            for i in 0..count {
                if matches!(sig.slot(result, i as usize)?.coarse(), ValueType::Ref(_)) {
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
        site.targets.set([Some(stamp), targets[0]]);
        // First observation runs the normal call and establishes the site.
        None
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
        let (next, exit) = self.plan.execute(pc, base, stack, scratch, origin, fuel)?;
        let selector = *stack.last().ok_or(Trap::Inconsistent)? as u32;
        let top = stack.len().checked_sub(1).ok_or(Trap::Inconsistent)?;
        let peak = top.checked_sub(base).ok_or(Trap::Inconsistent)?;
        let Some(callee) = self.target(selector, peak) else {
            bump(&self.site.misses);
            return Ok((next, exit, 0));
        };
        let published = callee.plan.borrow();
        let plan = published.as_ref().ok_or(Trap::Inconsistent)?;
        let start = top
            .checked_sub(callee.params as usize)
            .ok_or(Trap::Inconsistent)?;
        let locals = top + callee.locals as usize;
        // The outer dispatch already guarded call depth and positive fuel.
        // No eligible callee has effects or an observable fault after entry.
        *fuel = fuel.checked_sub(1).ok_or(Trap::OutOfFuel)?;
        stack.truncate(top);
        stack.resize(locals, 0);
        let (_, terminal) = plan.execute(0, start, stack, scratch, origin, fuel)?;
        if !matches!(terminal, Op::Return) || stack.len() != locals + callee.results as usize {
            return Err(Trap::Inconsistent);
        }
        stack.copy_within(locals.., start);
        stack.truncate(start + callee.results as usize);
        if plan.region.is_some() {
            bump(&self.site.regions);
        }
        bump(&self.site.calls);
        if let Some(h) = &callee.hot {
            h.update(|p| p.entries = p.entries.saturating_add(1));
        }
        Ok((next, Op::Jump(next as u32), 0))
    }
}
