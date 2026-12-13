// SPDX-License-Identifier: BSD-3-Clause
//! Guarded specialization of independent direct call sites. Its alternate B3 body
//! owns a copy of pure callee operations and a separate sealed mapping.
//! No instance, callee address or borrowed host state enters generated code.

use super::*;
use std::cell::OnceCell;
use std::collections::BTreeSet;

pub(crate) struct Site {
    start: usize,
    call: usize,
    function: usize,
    peak_before: usize,
    cache: OnceCell<Option<Specialization>>,
}
struct Specialization {
    generation: u64,
    type_id: u32,
    plan: Box<Plan>,
    calls: Cell<u64>,
    misses: Cell<u64>,
}

impl Site {
    pub(crate) fn find(blocks: &BTreeMap<usize, Block>) -> BTreeMap<usize, Self> {
        // Each site may retain a separately lowered caller. Keep a fixed
        // per-function cap in addition to the shared work and mapping pools.
        blocks
            .iter()
            .filter_map(|(&start, b)| {
                let Op::Call {
                    function,
                    tail: false,
                    ..
                } = b.exit
                else {
                    return None;
                };
                Some((
                    start,
                    Site {
                        start,
                        call: b.next.checked_sub(1)?,
                        function: function as usize,
                        peak_before: b.outputs.len(),
                        cache: OnceCell::new(),
                    },
                ))
            })
            .take(8)
            .collect()
    }

    pub(crate) fn report(&self, out: &mut Report) {
        if let Some(Some(code)) = self.cache.get() {
            out.direct_sites += 1;
            out.direct_calls = out.direct_calls.saturating_add(code.calls.get());
            out.direct_misses = out.direct_misses.saturating_add(code.misses.get());
            out.nodes += code.plan.proc.len();
            out.blocks += code.plan.proc.block_len();
            for leaf in code.plan.native.values() {
                out.leaf(leaf);
            }
        }
    }
}

fn infallible(op: Op) -> bool {
    matches!(op,Op::LocalGet(_)|Op::LocalSet(_)|Op::LocalTee(_)|Op::Number(..)|Op::Select|Op::Drop|
        Op::Numeric(0x45..=0x6c|0x71..=0x7e|0x83..=0xa7|0xac|0xad|0xb2..=0xc4))
}

pub(crate) fn splice(
    proc: &mut Procedure,
    frame: &mut Vec<ValueId>,
    callee: &Func,
    at: Origin,
    refs: &mut BTreeSet<ValueId>,
) -> Option<()> {
    let base = frame.len().checked_sub(callee.params as usize)?;
    let mut nested = frame.split_off(base);
    let (&last, body) = callee.code.split_last()?;
    if !matches!(last, Op::Return) || callee.local_types.len() != callee.locals as usize {
        return None;
    }
    // Mirror enter(): locals start at zero on every invocation, including
    // repeated iterations of the same machine-code body.
    for &ty in &callee.local_types {
        let ty = match ty {
            0x7f => ValueType::I32,
            0x7e => ValueType::I64,
            0x7d => ValueType::F32,
            0x7c => ValueType::F64,
            _ => return None,
        };
        scalar::emit(proc, &mut nested, Op::Number(0, ty), at, refs)?;
    }
    let slots = nested.len();
    for &op in body {
        if !infallible(op) {
            return None;
        }
        scalar::emit(proc, &mut nested, op, at, refs)?;
    }
    if nested.len() != slots + callee.results as usize {
        return None;
    }
    frame.extend_from_slice(&nested[slots..]);
    Some(())
}

impl Hot {
    fn specialize(&self, site: &Site, caller: &Func, callee: &Func) -> Option<Specialization> {
        let pool = &self.pool;
        if caller.code.len() > 128
            || callee.code.len() > 24
            || pool.native.get() == 0
            || !callee.handlers.is_empty()
        {
            return None;
        }
        pool.work.set(
            pool.work
                .get()
                .checked_sub(caller.code.len() + callee.code.len() + 1)?,
        );
        let ctx = Context {
            types: &pool.types,
            functions: &pool.functions,
            inline: Some((site.call, callee)),
        };
        let mut plan = lower(caller, &ctx)?;
        let block = plan.blocks.get(&site.start)?;
        // A synthetic jump to the next leader has no terminal instruction
        // in the original bytecode. Check the entire prefix in that case.
        let end = if matches!(block.exit,Op::Jump(t) if t as usize==block.next) {
            block.next
        } else {
            block.next.checked_sub(1)?
        };
        if end <= site.call
            || !matches!(
                block.exit,
                Op::BrIf(_) | Op::Return | Op::Jump(_) | Op::Br(_) | Op::IfFalse(_)
            )
            || block.switch_miss.is_some()
        {
            return None;
        }
        for (i, &op) in caller.code.get(site.start..end)?.iter().enumerate() {
            if i + site.start != site.call && !infallible(op) {
                return None;
            }
        }
        let left = pool.nodes.get().checked_sub(plan.proc.len())?;
        let leaf = compile_leaf(&plan.proc, site.start, block)?;
        plan.native.insert(site.start, leaf);
        pool.nodes.set(left);
        pool.native.set(pool.native.get() - 1);
        Some(Specialization {
            generation: callee.generation.get(),
            type_id: callee.type_id,
            plan: Box::new(plan),
            calls: Cell::new(0),
            misses: Cell::new(0),
        })
    }
}

pub(crate) struct Guard<'a> {
    code: &'a Specialization,
    callee: &'a Hot,
}

impl Plan {
    pub(crate) fn direct<'a>(
        &'a self,
        pc: usize,
        funcs: &'a [Func],
        caller: &Func,
        imported: usize,
        capacity: usize,
    ) -> Option<Guard<'a>> {
        let site = self.direct.get(&pc)?;
        let callee = funcs.get(site.function.checked_sub(imported)?)?;
        if std::ptr::eq(caller, callee) || callee.plan.borrow().is_none() {
            return None;
        }
        let hot = caller.hot.as_ref()?;
        let code = site
            .cache
            .get_or_init(|| hot.specialize(site, caller, callee))
            .as_ref()?;
        if callee.generation.get() != code.generation
            || callee.type_id != code.type_id
            || site
                .peak_before
                .saturating_add(callee.locals as usize)
                .saturating_add(callee.max_height as usize)
                > capacity
        {
            code.misses.set(code.misses.get().saturating_add(1));
            return None;
        }
        Some(Guard {
            code,
            callee: callee.hot.as_ref()?,
        })
    }
}

impl Guard<'_> {
    pub(crate) fn run(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        scratch: &mut Scratch,
        site: &mut usize,
        fuel: &mut u64,
    ) -> Result<(usize, Op, u64), crate::wasm_exec::Trap> {
        // The first call costs one. A native repeat pays both the taken
        // edge and the next call. At the budget boundary the normal
        // dispatcher handles the pending branch and any later admission.
        let available = (*fuel - 1) / 2;
        let mut left = available;
        let (next, exit) = self
            .code
            .plan
            .execute(pc, base, stack, scratch, site, &mut left)?;
        let edges = available - left;
        let calls = edges + 1;
        *fuel -= calls + edges;
        self.code
            .calls
            .set(self.code.calls.get().saturating_add(calls));
        self.callee
            .update(|p| p.entries = p.entries.saturating_add(calls));
        Ok((next, exit, edges))
    }
}
