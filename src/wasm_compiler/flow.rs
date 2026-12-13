// SPDX-License-Identifier: BSD-3-Clause
//! Construct reachable blocks with a worklist. Each incoming edge must
//! supply exactly the same typed slot layout, including loop backedges.
//! The runtime's parallel slide implements the edge copies for br/br_if.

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
    let mut leaders = BTreeSet::new();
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
        let mut pc = start;
        let (exit, at) = loop {
            let at = Origin::bytecode(pc as u32);
            if pc > start && leaders.contains(&pc) {
                break (Op::Jump(pc as u32), at);
            }
            let op = *f.code.get(pc)?;
            pc += 1;
            if matches!(
                op,
                Op::Return
                    | Op::Unreachable
                    | Op::Call { .. }
                    | Op::CallIndirect { .. }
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
        match exit {
            Op::Return => {
                if layout.len() != slots + f.results as usize {
                    return None;
                }
                for (i, &ty) in layout[slots..].iter().enumerate() {
                    if ty != slot(sig.slot(true, i)?.coarse()) {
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
                    _ => effects::memory(exit, &mut layout)?,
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
        blocks.insert(
            start,
            Block {
                id,
                inputs: input.len(),
                outputs: frame,
                next: pc,
                exit,
            },
        );
    }
    proc.recompute_predecessors();
    for id in proc.blocks() {
        proc.validate_block(id).ok()?;
    }
    Some(Plan {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        native: BTreeMap::new(),
        proc,
        blocks,
        ir_entries: Cell::new(0),
        safepoints,
    })
}
