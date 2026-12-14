// SPDX-License-Identifier: BSD-3-Clause
//! Construct reachable blocks with a worklist. Each incoming edge must
//! supply exactly the same typed slot layout, including loop backedges.
//! Each outgoing transfer records a typed parallel copy for its chosen edge.

use super::*;
use crate::wasm_exec::compile::Branch;
use std::collections::{BTreeSet, VecDeque};

#[derive(Default)]
struct Entries {
    layouts: BTreeMap<usize, (BlockId, Vec<Slot>)>,
    pending: VecDeque<usize>,
}

impl Entries {
    fn edge(&mut self, p: &mut Procedure, pc: usize, layout: Vec<Slot>) -> Option<BlockId> {
        if let Some((id, expected)) = self.layouts.get(&pc) {
            return (layout == *expected).then_some(*id);
        }
        if layout.len() > GPR_COUNT as usize || self.layouts.len() >= 256 {
            return None;
        }
        let id = p.append_block();
        self.layouts.insert(pc, (id, layout));
        self.pending.push_back(pc);
        Some(id)
    }
}

fn slide(mut types: Vec<Slot>, slots: usize, b: Branch) -> Option<Vec<Slot>> {
    let src = types.len().checked_sub(b.keep as usize)?;
    let dst = slots.checked_add(b.height as usize)?;
    if dst > src {
        return None;
    }
    types.copy_within(src.., dst);
    types.truncate(dst + b.keep as usize);
    Some(types)
}

pub(super) fn graph(
    f: &Func,
    sig: &crate::wasm_exec::Signature,
    input: Vec<Slot>,
    ctx: &Context<'_>,
) -> Option<Plan> {
    let mut leaders: BTreeSet<usize> = f.targets.iter().map(|b| b.target as usize).collect();
    // Synthetic comparison blocks have private PCs beyond the function.
    // Keep the real post-switch PC for fuel accounting and recovery.
    let mut cases = BTreeMap::<usize, (usize, u32)>::new();
    for &op in &f.code {
        match op {
            Op::Jump(t) | Op::IfFalse(t) => {
                leaders.insert(t as usize);
            }
            Op::Br(b) | Op::BrIf(b) => {
                leaders.insert(b.target as usize);
            }
            _ => {}
        }
    }
    let slots = input.len();
    let mut proc = Procedure::new();
    let mut entries = Entries::default();
    let mut blocks = BTreeMap::new();
    let mut safepoints = BTreeMap::new();
    entries.edge(&mut proc, 0, input)?;
    while let Some(start) = entries.pending.pop_front() {
        let (id, input) = entries.layouts.get(&start)?.clone();
        let first = proc.len();
        let mut frame = scalar::arguments(&mut proc, &input, Origin::bytecode(start as u32))?;
        let mut refs: BTreeSet<_> = frame
            .iter()
            .copied()
            .zip(&input)
            .filter_map(|(id, &ty)| (ty == Slot::Reference).then_some(id))
            .collect();
        let (mut pc, case) = cases.get(&start).copied().unwrap_or((start, 0));
        let mut switch_miss = None;
        let (mut exit, at) = loop {
            let at = Origin::bytecode(pc as u32);
            if pc > start && leaders.contains(&pc) {
                break (Op::Jump(pc as u32), at);
            }
            let op = *f.code.get(pc)?;
            pc += 1;
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            if let Some((call, callee)) = ctx.inline
                && call == pc - 1
            {
                hot::direct::splice(&mut proc, &mut frame, callee, at, &mut refs, input.len())?;
                // The following call needs its own generation, depth and
                // fuel checks. Its original block starts at this exact PC.
                if matches!(
                    f.code.get(pc),
                    Some(Op::Call { .. } | Op::CallIndirect { .. })
                ) {
                    break (Op::Jump(pc as u32), at);
                }
                continue;
            }
            if matches!(
                op,
                Op::Return
                    | Op::Unreachable
                    | Op::Call { .. }
                    | Op::CallIndirect { .. }
                    | Op::BrTable{..}
                    | Op::Br(_)
                    | Op::BrIf(_)
                    | Op::IfFalse(_)
                    | Op::Jump(_)
                    | Op::Load { .. }
                    | Op::Store { .. }
                    | Op::MemoryGrow
                    | Op::MemorySize
                    | Op::MemoryCopy
                    | Op::MemoryFill
                    | Op::MemoryInit(_)
                    | Op::DataDrop(_)
            |Op::GlobalGet(..)|Op::GlobalSet(..)|Op::ImportedFunctionGlobal{..}
            |Op::TableGet(_)|Op::TableSet(_)|Op::TableSize(_)|Op::TableGrow(_)
            |Op::TableFill(_)|Op::TableCopy{..}|Op::TableInit{..}|Op::ElemDrop(_)
                    | Op::TruncSat(_)
                    | Op::Numeric(0x90|0x9e|0x98|0xa6|0xa8..=0xab|0xae..=0xb1|0xb3|0xb5|0xb8|0xba)
            ) {
                break (op, at);
            }
            scalar::emit(&mut proc, &mut frame, op, at, &mut refs)?;
        };
        let mut layout: Vec<_> = frame
            .iter()
            .map(|&v| {
                if refs.contains(&v) {
                    Slot::Reference
                } else {
                    Slot::Number(proc.value(v).ty())
                }
            })
            .collect();
        let outgoing = layout.clone();
        match exit {
            Op::Return => {
                if layout.len() != slots + f.results as usize {
                    return None;
                }
                for (i, &ty) in layout[slots..].iter().enumerate() {
                    if ty != slot(sig.slot(true, i)?.coarse()?) {
                        return None;
                    }
                }
                proc.add_return(at, frame.get(slots).copied()).ok()?;
            }
            Op::Unreachable => {
                proc.add_oops(at);
            }
            Op::Jump(_) | Op::Br(_) => {
                let target = match exit {
                    Op::Jump(t) => t,
                    Op::Br(b) => {
                        layout = slide(layout, slots, b)?;
                        b.target
                    }
                    _ => return None,
                };
                let to = entries.edge(&mut proc, target as usize, layout)?;
                proc.add_jump(at);
                proc.set_jump(id, to).ok()?;
            }
            Op::BrTable {
                start: offset,
                count,
            } => {
                if count > 64 || case > count || layout.last() != Some(&Slot::Number(Type::Int32)) {
                    return None;
                }
                let mut popped = layout.clone();
                popped.pop()?;
                let b = *f.targets.get((offset + case) as usize)?;
                let hit = entries.edge(
                    &mut proc,
                    b.target as usize,
                    slide(popped.clone(), slots, b)?,
                )?;
                if count == 0 {
                    frame.pop()?;
                    exit = Op::Br(b);
                    proc.add_jump(at);
                    proc.set_jump(id, hit).ok()?;
                } else {
                    let (miss, action) = if case + 1 == count {
                        let other = *f.targets.get((offset + count) as usize)?;
                        (
                            entries.edge(
                                &mut proc,
                                other.target as usize,
                                slide(popped, slots, other)?,
                            )?,
                            Op::Br(other),
                        )
                    } else {
                        let synthetic = f.code.len() + (offset + case) as usize;
                        cases.insert(synthetic, (pc - 1, case + 1));
                        (
                            entries.edge(&mut proc, synthetic, layout)?,
                            Op::Jump(synthetic as u32),
                        )
                    };
                    let imm = proc.add_const32(at, case as i32);
                    let cond = proc
                        .add_compare(crate::b3::Opcode::Equal, at, *frame.last()?, imm)
                        .ok()?;
                    proc.add_branch(at, cond).ok()?;
                    proc.set_branch(id, hit, miss).ok()?;
                    exit = Op::BrIf(b);
                    switch_miss = Some(action);
                }
            }
            Op::IfFalse(_) | Op::BrIf(_) => {
                if layout.pop()? != Slot::Number(Type::Int32) {
                    return None;
                }
                let cond = frame.pop()?;
                let fall = entries.edge(&mut proc, pc, layout.clone())?;
                let (yes, no) = match exit {
                    Op::IfFalse(t) => (fall, entries.edge(&mut proc, t as usize, layout)?),
                    Op::BrIf(b) => (
                        entries.edge(&mut proc, b.target as usize, slide(layout, slots, b)?)?,
                        fall,
                    ),
                    _ => return None,
                };
                proc.add_branch(at, cond).ok()?;
                proc.set_branch(id, yes, no).ok()?;
            }
            Op::Call { .. } | Op::CallIndirect { .. } => {
                let (tail, roots) = effects::call(ctx, exit, &mut layout)?;
                if tail {
                    // The shared tail transfer replaces this frame completely.
                    proc.add_return(at, None).ok()?;
                } else {
                    if roots.len < slots {
                        return None;
                    }
                    safepoints.insert(pc, roots);
                    let to = entries.edge(&mut proc, pc, layout)?;
                    proc.add_jump(at);
                    proc.set_jump(id, to).ok()?;
                }
            }
            _ => {
                match exit {
                    Op::Numeric(_) | Op::TruncSat(_) => effects::numeric(exit, &mut layout)?,
                    Op::Load { .. }
                    | Op::Store { .. }
                    | Op::MemorySize
                    | Op::MemoryGrow
                    | Op::MemoryInit(_)
                    | Op::MemoryCopy
                    | Op::MemoryFill
                    | Op::DataDrop(_) => effects::memory(exit, &mut layout)?,
                    _ => {
                        if let Some(roots) = effects::resource(exit, &mut layout)? {
                            if roots.len < slots {
                                return None;
                            }
                            safepoints.insert(pc, roots);
                        }
                    }
                }
                if layout.len() < slots {
                    return None;
                }
                let to = entries.edge(&mut proc, pc, layout)?;
                proc.add_jump(at);
                proc.set_jump(id, to).ok()?;
            }
        }
        if proc.len() > MAX_NODES {
            return None;
        }
        for i in first..proc.len() {
            proc.append_to_block(id, proc.value_id(i as u32)).ok()?;
        }
        let mut block = Block {
            id,
            inputs: input.len(),
            outputs: frame,
            next: pc,
            switch_miss,
            exit,
            transfers: None,
        };
        block.transfers =
            transfer::Transfers::build(&block, slots, &outgoing, &entries.layouts, &proc)?;
        blocks.insert(start, block);
    }
    proc.recompute_predecessors();
    for id in proc.blocks() {
        proc.validate_block(id).ok()?;
    }
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    let immutable = f
        .code
        .iter()
        .fold(((1u32 << slots) - 1) as u16, |mask, op| match op {
            Op::LocalSet(i) | Op::LocalTee(i) => mask & !1u16.checked_shl(*i).unwrap_or(0),
            _ => mask,
        });
    Some(Plan {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        immutable,
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        region: None,
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        direct: hot::direct::Site::find(&blocks),
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        indirect: hot::indirect::Site::find(&blocks),
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        native: BTreeMap::new(),
        proc,
        blocks,
        ir_entries: Cell::new(0),
        safepoints,
    })
}
