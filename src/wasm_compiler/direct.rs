// SPDX-License-Identifier: BSD-3-Clause
//! Guarded specialization of independent direct call sites. Its alternate B3 body
//! owns scalar callee operations and a separate sealed mapping.
//! No instance, callee address or borrowed host state enters generated code.

use super::*;
#[path = "graph.rs"]
mod graph;
use std::cell::OnceCell;
use std::collections::BTreeSet;

pub(crate) struct Site {
    graph: graph::GraphSite,
    start: usize,
    call: usize,
    function: usize,
    peak_before: usize,
    cache: OnceCell<Option<Specialization>>,
}
enum Access {
    Read {
        memory: crate::wasm_exec::Memory,
        slot: usize,
        offset: u32,
    },
    Store {
        memory: crate::wasm_exec::Memory,
        offset: u32,
    },
}

struct Specialization {
    access: Option<Access>,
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
                        graph: Default::default(),
                    },
                ))
            })
            .take(8)
            .collect()
    }

    pub(crate) fn report(&self, out: &mut Report) {
        self.graph.report(out);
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

pub(super) fn infallible(op: Op) -> bool {
    matches!(op,Op::LocalGet(_)|Op::LocalSet(_)|Op::LocalTee(_)|Op::Number(..)|Op::Select|Op::Drop|
        Op::Numeric(0x45..=0x6c|0x71..=0x7e|0x83..=0xa7|0xac|0xad|0xb2..=0xc4))
}

pub(crate) fn splice(
    proc: &mut Procedure,
    frame: &mut Vec<ValueId>,
    callee: &Func,
    at: Origin,
    refs: &mut BTreeSet<ValueId>,
    inputs: usize,
) -> Option<()> {
    let base = frame.len().checked_sub(callee.params as usize)?;
    let mut nested = frame.split_off(base);
    let (&last, body) = callee.code.split_last()?;
    if !matches!(last, Op::Return) || callee.local_types.len() != callee.locals as usize {
        return None;
    }
    if let [Op::LocalGet(0), effect @ Op::Load { .. }] = body {
        // A successful guard supplies the typed invariant result in a
        // private machine slot. It is never part of a published Wasm frame.
        if callee.params != 1 || callee.locals != 0 || callee.results != 1 {
            return None;
        }
        let mut types = vec![Slot::Number(Type::Int32)];
        effects::memory(*effect, &mut types)?;
        let ty = types.first()?.physical();
        let mut result =
            proc.add_argument_reg(at, crate::b3::Reg::slot(u8::try_from(inputs).ok()?));
        if matches!(ty, Type::Int32 | Type::Float) {
            result = proc.add_trunc(at, result).ok()?;
        }
        if ty.is_float() {
            result = proc.add_bitwise_cast(at, result).ok()?;
        }
        frame.push(result);
        return Some(());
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
        // A write is never repeated speculatively. Compile the caller
        // through its argument prefix, stopping exactly at the real call.
        let store = match callee.code.as_slice() {
            [
                Op::LocalGet(0),
                Op::LocalGet(1),
                effect @ Op::Store { offset, .. },
                Op::Return,
            ] if callee.params == 2
                && callee.results == 0
                && callee.locals == 0
                && !pool.memory.is_shared() =>
            {
                Some((*effect, *offset))
            }
            _ => None,
        };
        let ctx = Context {
            types: &pool.types,
            functions: &pool.functions,
            inline: store.is_none().then_some((site.call, callee)),
        };
        let mut plan = lower(caller, &ctx).ok()?;
        let block = plan.blocks.get_mut(&site.start)?;
        // A synthetic jump to the next leader has no terminal instruction
        // in the original bytecode. Check the entire prefix in that case.
        let end = if matches!(block.exit,Op::Jump(t) if t as usize==block.next) {
            block.next
        } else {
            block.next.checked_sub(1)?
        };
        let supported = if store.is_some() {
            end == site.call && matches!(block.exit, Op::Call { tail: false, .. })
        } else {
            end > site.call
                && matches!(
                    block.exit,
                    Op::BrIf(_) | Op::Return | Op::Jump(_) | Op::Br(_) | Op::IfFalse(_)
                )
        };
        if !supported || block.switch_miss.is_some() {
            return None;
        }
        for (i, &op) in caller.code.get(site.start..end)?.iter().enumerate() {
            if i + site.start != site.call && !infallible(op) {
                return None;
            }
        }
        let left = pool.nodes.get().checked_sub(plan.proc.len())?;
        let mut access = None;
        let leaf = if let Some((effect, offset)) = store {
            access = Some(Access::Store {
                memory: pool.memory.clone(),
                offset,
            });
            crate::baseline::wasm_native::Leaf::compile(
                &plan.proc,
                block.id,
                block.inputs,
                &block.outputs,
                effect,
                false,
            )?
        } else if let [
            Op::LocalGet(0),
            effect @ Op::Load { offset, .. },
            Op::Return,
        ] = callee.code.as_slice()
        {
            // The prefix and suffix have been checked infallible. The last
            // instruction before the call must forward an immutable local.
            let Op::LocalGet(local) = *caller.code.get(site.call.checked_sub(1)?)? else {
                return None;
            };
            if site.start >= site.call
                || plan.immutable & (1 as Mask).checked_shl(local)? == 0
                || pool.memory.is_shared()
            {
                return None;
            }
            let extra = plan
                .proc
                .get_block_values(block.id)?
                .iter()
                .copied()
                .find(|&id| {
                    plan.proc
                        .value(id)
                        .as_argument_reg()
                        .is_some_and(|reg| reg.index() as usize == block.inputs)
                })?;
            let mut outputs = block.outputs.clone();
            outputs.push(extra);
            block.inputs += 1;
            access = Some(Access::Read {
                memory: pool.memory.clone(),
                slot: local as usize,
                offset: *offset,
            });
            crate::baseline::wasm_native::Leaf::compile(
                &plan.proc,
                block.id,
                block.inputs,
                &outputs,
                *effect,
                matches!(block.exit,Op::BrIf(b) if b.target as usize==site.start),
            )?
        } else {
            compile_leaf(&plan.proc, site.start, block)?
        };
        plan.native.insert(site.start, leaf);
        pool.nodes.set(left);
        pool.native.set(pool.native.get() - 1);
        Some(Specialization {
            access,
            generation: callee.generation.get(),
            type_id: callee.type_id,
            plan: Box::new(plan),
            calls: Cell::new(0),
            misses: Cell::new(0),
        })
    }
}

pub(crate) enum Guard<'a> {
    Direct(Direct<'a>),
    Graph(graph::Guarded<'a>),
    Indirect(indirect::Dispatch<'a>),
}

pub(crate) struct Direct<'a> {
    original: &'a Plan,
    code: &'a Specialization,
    callee: &'a Hot,
}

impl Plan {
    pub(crate) fn direct<'a>(
        &'a self,
        pc: usize,
        funcs: &'a [Func],
        caller: &'a Func,
        space: crate::wasm_exec::transition::Space<'a>,
        capacity: (usize, usize),
    ) -> Option<Guard<'a>> {
        if let Some(site) = self.indirect.get(&pc)
            && self.native.contains_key(&pc)
        {
            return Some(Guard::Indirect(indirect::Dispatch::new(
                self, site, funcs, caller, space, capacity,
            )?));
        }
        let site = self.direct.get(&pc)?;
        let callee = funcs.get(site.function.checked_sub(space.imported())?)?;
        if std::ptr::eq(caller, callee) || callee.plan.borrow().is_none() {
            return None;
        }
        let hot = caller.hot.as_ref()?;
        let Some(code) = site
            .cache
            .get_or_init(|| hot.specialize(site, caller, callee))
            .as_ref()
        else {
            return site.graph(self, caller, funcs, space, capacity);
        };
        if callee.generation.get() != code.generation
            || callee.type_id != code.type_id
            || site
                .peak_before
                .saturating_add(callee.locals as usize)
                .saturating_add(callee.max_height as usize)
                > capacity.0
        {
            code.misses.set(code.misses.get().saturating_add(1));
            return None;
        }
        Some(Guard::Direct(Direct {
            original: self,
            code,
            callee: callee.hot.as_ref()?,
        }))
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
        match self {
            Self::Graph(g) => g.run(pc, base, stack, scratch, site, fuel),
            Self::Direct(g) => g.run(pc, base, stack, scratch, site, fuel),
            Self::Indirect(g) => g.run(pc, base, stack, scratch, site, fuel),
        }
    }
}
impl Direct<'_> {
    pub(crate) fn run(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        scratch: &mut Scratch,
        site: &mut usize,
        fuel: &mut u64,
    ) -> Result<(usize, Op, u64), crate::wasm_exec::Trap> {
        if let Some(Access::Read {
            memory,
            slot,
            offset,
        }) = &self.code.access
        {
            let load = || {
                let addr = *stack.get(base.checked_add(*slot)?)? as u32;
                let leaf = self.code.plan.leaf(pc)?;
                let width = leaf.access_width()?;
                let start = (addr as usize).checked_add(*offset as usize)?;
                memory.checked_region(start..start.checked_add(width)?, |bytes, generation| {
                    let mut checked = [0; 8];
                    checked[..width].copy_from_slice(bytes);
                    leaf.access(&mut checked, generation, None)
                })
            };
            if let Some(bits) = load().transpose()?.flatten() {
                stack.push(bits);
            } else {
                // No charge or frame mutation yet. The real call checks
                // depth, charges fuel and reports a fault in the callee.
                self.code
                    .misses
                    .set(self.code.misses.get().saturating_add(1));
                let (next, exit) = self
                    .original
                    .execute(pc, base, stack, scratch, site, fuel)?;
                return Ok((next, exit, 0));
            }
        }
        // The first call costs one. A native repeat pays both the taken
        // edge and the next call. At the budget boundary the normal
        // dispatcher handles the pending branch and any later admission.
        let available = (*fuel - 1) / 2;
        let mut left = available;
        let (next, mut exit) = self
            .code
            .plan
            .execute(pc, base, stack, scratch, site, &mut left)?;
        if let Some(Access::Store { memory, offset }) = &self.code.access {
            // The original prefix has already published the arguments.
            // A miss must dispatch that pending call, never replay the prefix.
            let leaf = self
                .code
                .plan
                .leaf(pc)
                .ok_or(crate::wasm_exec::Trap::Inconsistent)?;
            let width = leaf
                .access_width()
                .ok_or(crate::wasm_exec::Trap::Inconsistent)?;
            let [.., address, value] = stack.as_slice() else {
                return Err(crate::wasm_exec::Trap::Inconsistent);
            };
            let start = (*address as u32) as usize + *offset as usize;
            let stored = memory
                .checked_region(start..start + width, |bytes, generation| {
                    let mut checked = [0; 8];
                    let result = leaf.access(&mut checked, generation, Some(*value))?;
                    if result.is_some() {
                        bytes.copy_from_slice(&checked[..width]);
                    }
                    Ok::<_, crate::wasm_exec::Trap>(result.is_some())
                })
                .transpose()?
                .unwrap_or(false);
            if !stored {
                self.code
                    .misses
                    .set(self.code.misses.get().saturating_add(1));
                return Ok((next, exit, 0));
            }
            stack.truncate(stack.len() - 2);
            exit = Op::Jump(next as u32);
        }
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
