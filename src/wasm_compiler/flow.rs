// SPDX-License-Identifier: BSD-3-Clause
//! Construct reachable blocks with a worklist. Each incoming edge must
//! supply exactly the same typed slot layout, including loop backedges.
//! Each outgoing transfer records a typed parallel copy for its chosen edge.

use super::*;
use crate::wasm_exec::compile::Branch;
use std::collections::{BTreeSet, VecDeque};

/// Where construction stood when it gave up.
#[derive(Default)]
pub(super) struct At {
    instruction: Option<(usize, Op)>,
    limit: Option<Decline>,
}

impl At {
    pub(super) fn decline(self) -> Decline {
        match (self.limit, self.instruction) {
            (Some(why), _) => why,
            (None, Some((pc, op))) => Decline::Instruction {
                pc,
                name: super::report::name(op),
            },
            (None, None) => Decline::Graph,
        }
    }
}

#[derive(Default)]
struct Entries {
    layouts: BTreeMap<usize, (BlockId, Vec<Slot>)>,
    pending: VecDeque<usize>,
}

impl Entries {
    fn edge(
        &mut self,
        p: &mut Procedure,
        pc: usize,
        layout: Vec<Slot>,
        at: &mut At,
    ) -> Option<BlockId> {
        if let Some((id, expected)) = self.layouts.get(&pc) {
            return (layout == *expected).then_some(*id);
        }
        if layout.len() > SLOTS {
            at.limit = Some(Decline::Slots);
            return None;
        }
        if self.layouts.len() >= 256 {
            at.limit = Some(Decline::Graph);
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

/// Whether the instruction is part of a block's straight line. Every other one
/// ends the block: branches and calls by shaping the graph, the rest as a step
/// that the dispatcher performs.
fn straight(op: Op) -> bool {
    match op {
        Op::Const(_)
        | Op::RefIsNull
        | Op::Number(..)
        | Op::VectorHalf(_)
        | Op::LocalGet(_)
        | Op::LocalSet(_)
        | Op::LocalTee(_)
        | Op::Drop
        | Op::Select => true,
        // These have no B3 form with WebAssembly's exact results.
        Op::Numeric(n) => {
            !matches!(n, 0x90 | 0x9e | 0x98 | 0xa6 | 0xa8..=0xab | 0xae..=0xb1 | 0xb5 | 0xba)
        }
        _ => false,
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn low_slots(count: usize) -> Mask {
    u32::try_from(count)
        .ok()
        .and_then(|count| (1 as Mask).checked_shl(count))
        .map_or(Mask::MAX, |bit| bit - 1)
}

pub(super) fn graph(
    f: &Func,
    sig: &crate::wasm_exec::Signature,
    input: Vec<Slot>,
    ctx: &Context<'_>,
    at_fault: &mut At,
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
    entries.edge(&mut proc, 0, input, at_fault)?;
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
            at_fault.instruction = Some((pc, op));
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
            if !straight(op) {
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
        at_fault.instruction = Some((pc.saturating_sub(1), exit));
        match exit {
            Op::Return => {
                // A vector result is two words here, as in the frame.
                if !sig
                    .coarse(true)
                    .into_iter()
                    .map(slot)
                    .eq(layout.get(slots..)?.iter().copied())
                {
                    return None;
                }
                proc.add_return(at, frame.get(slots).copied()).ok()?;
            }
            // The dispatcher raises, and nothing follows in this block.
            Op::Unreachable | Op::Throw { .. } | Op::ThrowRef | Op::Rethrow(_) => {
                proc.add_oops(at);
            }
            Op::BrOnNull { .. } | Op::BrOnCast { .. } => {
                if layout.last() != Some(&Slot::Reference) {
                    return None;
                }
                let mut popped = layout.clone();
                popped.pop()?;
                // Which operands each way keeps. The dispatcher performs the
                // test; the graph only needs both successors and their shapes.
                let (branch, taken, fall) = match exit {
                    Op::BrOnNull {
                        branch,
                        non_null: false,
                    } => (branch, popped, layout),
                    Op::BrOnNull {
                        branch,
                        non_null: true,
                    } => (branch, layout, popped),
                    Op::BrOnCast { branch, .. } => (branch, layout.clone(), layout),
                    _ => return None,
                };
                let yes = entries.edge(
                    &mut proc,
                    branch.target as usize,
                    slide(taken, slots, branch)?,
                    at_fault,
                )?;
                let no = entries.edge(&mut proc, pc, fall, at_fault)?;
                let any = proc.add_const32(at, 0);
                proc.add_branch(at, any).ok()?;
                proc.set_branch(id, yes, no).ok()?;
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
                let to = entries.edge(&mut proc, target as usize, layout, at_fault)?;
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
                    at_fault,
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
                                at_fault,
                            )?,
                            Op::Br(other),
                        )
                    } else {
                        let synthetic = f.code.len() + (offset + case) as usize;
                        cases.insert(synthetic, (pc - 1, case + 1));
                        (
                            entries.edge(&mut proc, synthetic, layout, at_fault)?,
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
                let fall = entries.edge(&mut proc, pc, layout.clone(), at_fault)?;
                let (yes, no) = match exit {
                    Op::IfFalse(t) => {
                        (fall, entries.edge(&mut proc, t as usize, layout, at_fault)?)
                    }
                    Op::BrIf(b) => (
                        entries.edge(
                            &mut proc,
                            b.target as usize,
                            slide(layout, slots, b)?,
                            at_fault,
                        )?,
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
                    let to = entries.edge(&mut proc, pc, layout, at_fault)?;
                    proc.add_jump(at);
                    proc.set_jump(id, to).ok()?;
                }
            }
            _ => {
                if let Some(roots) = effects::step(f, pc.checked_sub(1)?, exit, &mut layout)? {
                    if roots.len < slots {
                        return None;
                    }
                    safepoints.insert(pc, roots);
                }
                if layout.len() < slots {
                    return None;
                }
                let to = entries.edge(&mut proc, pc, layout, at_fault)?;
                proc.add_jump(at);
                proc.set_jump(id, to).ok()?;
            }
        }
        if proc.len() > MAX_NODES {
            at_fault.limit = Some(Decline::Graph);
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
    let immutable = f.code.iter().fold(low_slots(slots), |mask, op| match op {
        Op::LocalSet(i) | Op::LocalTee(i) => mask & !(1 as Mask).checked_shl(*i).unwrap_or(0),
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
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        unemitted: BTreeMap::new(),
        proc,
        blocks,
        ir_entries: Cell::new(0),
        safepoints,
    })
}
