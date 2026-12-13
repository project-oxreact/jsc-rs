// SPDX-License-Identifier: BSD-3-Clause
//! Before-use root sets at exact bytecode boundaries in validated Baseline
//! blocks. The normal CFG is sufficient only for blocks without handlers
//! and eval. Calls include the VM's implicit reversed receiver/argument area.
//! A refusal always means keep the whole materialized frame.

use super::{Layout, MapError, RootMap, Slot};
use crate::baseline::FIRST_ARGUMENT_REGISTER;
use crate::bytecode::{Instruction, Value, instructions};
use crate::compiler::BlockView;
use crate::liveness;
use std::ops::Range;

const MAX_POINTS: usize = 2048;
const MAX_WORDS: usize = 32768;
const MAX_TRANSFERS: usize = 65536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    Limit,
    Unsupported(usize),
    Invalid(usize),
    Map(MapError),
}

impl From<MapError> for PlanError {
    fn from(error: MapError) -> Self {
        Self::Map(error)
    }
}

struct Step {
    uses: RootMap,
    defs: Range<u32>,
    target: Option<usize>,
    falls_through: bool,
}

/// A sorted table indexed by bytecode PC. There is no map for the
/// interior of an instruction or a machine address.
#[derive(Debug)]
pub struct FramePlan {
    // The same live set may occur at multiple, non-adjacent PCs.
    points: Box<[(u32, u16)]>,
    maps: Box<[RootMap]>,
}

impl FramePlan {
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn allocations(&self) -> usize {
        2 + self
            .maps
            .iter()
            .filter(|m| matches!(m.bits, super::Bits::Wide(_)))
            .count()
    }

    #[cfg(feature = "baseline-jit")]
    pub(crate) fn metadata_bytes(&self) -> usize {
        size_of_val(&*self.points)
            + size_of_val(&*self.maps)
            + self
                .maps
                .iter()
                .map(|m| match &m.bits {
                    super::Bits::Inline(_) => 0,
                    super::Bits::Wide(words) => size_of_val(&**words),
                })
                .sum::<usize>()
    }

    /// Build for a Baseline-validated block with normal successors only.
    /// Header and receiver slots are always retained. Blocks that touch
    /// aliased arguments keep every formal. Extra actuals stay with the VM.
    pub fn build(block: BlockView<'_>) -> Result<Self, PlanError> {
        let args = block
            .parameters()
            .checked_add(FIRST_ARGUMENT_REGISTER as usize)
            .ok_or(PlanError::Limit)?;
        let layout = Layout::new(block.locals(), args, 0)?;
        let mut base = RootMap::new(layout, &[])?;
        for i in 0..FIRST_ARGUMENT_REGISTER as usize {
            base.insert(Slot::Argument(i))?;
        }
        let mut points = Vec::new();
        let mut steps = Vec::new();
        let mut next_pc = 0;
        let mut aliased = false;
        for item in instructions(&block.bytecode().bytes) {
            if points.len() >= MAX_POINTS || (points.len() + 1) * base.bits.len() > MAX_WORDS {
                return Err(PlanError::Limit);
            }
            let ins = item.map_err(|_| PlanError::Invalid(next_pc))?;
            next_pc = ins.next_offset();
            aliased |= matches!(
                ins.opcode().name,
                "op_get_from_arguments" | "op_put_to_arguments" | "op_get_argument"
            );
            steps.push(decode(block, ins, &base)?);
            points.push((ins.offset(), base.clone()));
        }
        if points.is_empty() {
            return Err(PlanError::Invalid(0));
        }
        for (i, step) in steps.iter_mut().enumerate() {
            if aliased {
                for i in FIRST_ARGUMENT_REGISTER as usize..args {
                    step.uses.insert(Slot::Argument(i))?;
                }
            }
            if step.falls_through && i + 1 == points.len() {
                return Err(PlanError::Invalid(points[i].0));
            }
            if let Some(pc) = step.target {
                step.target = Some(
                    points
                        .binary_search_by_key(&pc, |p| p.0)
                        .map_err(|_| PlanError::Invalid(pc))?,
                );
            }
        }

        // One backwards pass suffices for straight-line code. Iterate back
        // edges to convergence under a hard work limit. Never publish a
        // partially converged plan.
        let mut left = MAX_TRANSFERS;
        let mut scratch = base;
        loop {
            let mut changed = false;
            for (i, step) in steps.iter().enumerate().rev() {
                left = left.checked_sub(1).ok_or(PlanError::Limit)?;
                scratch.bits.fill(0);
                for succ in [step.falls_through.then_some(i + 1), step.target]
                    .into_iter()
                    .flatten()
                {
                    scratch.union(&points[succ].1);
                }
                if step.defs.len() > 1 {
                    // op_enter kills locals, never incoming arguments,
                    // even when both banks share a bitmap word.
                    let words = usize::from(layout.locals) / 64;
                    scratch.bits[..words].fill(0);
                    scratch.bits[words] &= u64::MAX << (layout.locals % 64);
                } else if !step.defs.is_empty() {
                    let dst = step.defs.start as usize;
                    scratch.bits[dst / 64] &= !(1 << (dst % 64));
                }
                scratch.union(&step.uses);
                if scratch != points[i].1 {
                    changed = true;
                    std::mem::swap(&mut scratch, &mut points[i].1);
                }
            }
            if !changed {
                break;
            }
        }
        Self::freeze(points)
    }

    // Intern only after the fixpoint. Group equal bitsets using a bounded
    // sort rather than cloning masks into a lookup table. All points in
    // this block have exactly the same layout.
    fn freeze(mut states: Vec<(usize, RootMap)>) -> Result<Self, PlanError> {
        const {
            assert!(MAX_POINTS <= u16::MAX as usize);
        }
        states.sort_unstable_by(|a, b| a.1.bits.cmp(&b.1.bits));
        let mut maps = Vec::new();
        let mut points = Vec::with_capacity(states.len());
        for (pc, map) in states {
            if maps.last() != Some(&map) {
                maps.push(map);
            }
            points.push((
                u32::try_from(pc).map_err(|_| PlanError::Limit)?,
                (maps.len() - 1) as u16,
            ));
        }
        points.sort_unstable_by_key(|p| p.0);
        Ok(Self {
            points: points.into_boxed_slice(),
            maps: maps.into_boxed_slice(),
        })
    }

    #[must_use]
    pub fn at(&self, pc: usize) -> Option<&RootMap> {
        self.points
            .binary_search_by_key(&u32::try_from(pc).ok()?, |p| p.0)
            .ok()
            .map(|i| &self.maps[usize::from(self.points[i].1)])
    }
}

impl RootMap {
    fn union(&mut self, other: &Self) {
        for (word, &bits) in self.bits.iter_mut().zip(other.bits.iter()) {
            *word |= bits;
        }
    }
}

fn decode(block: BlockView<'_>, ins: Instruction<'_>, base: &RootMap) -> Result<Step, PlanError> {
    let pc = ins.offset();
    let name = ins.opcode().name;
    let mut step = Step {
        uses: base.clone(),
        defs: 0..0,
        target: None,
        falls_through: !matches!(
            name,
            "op_ret" | "op_throw" | "op_throw_static_error" | "op_jmp" | "op_unreachable"
        ),
    };
    // Baseline only writes local destinations. Argument operands
    // are incoming values and can remain live across loop backedges.
    for operand in ins.operands() {
        if let Value::Register(reg) = operand.value
            && let Some(crate::baseline::VirtualRegister::Argument(offset)) =
                crate::baseline::VirtualRegister::from_offset(reg)
        {
            step.uses.insert(Slot::Argument(offset as usize))?;
        }
    }
    let bad = PlanError::Invalid(pc);
    let count = base.layout.locals as u32;
    if liveness::supports(ins.opcode().id) {
        let op = liveness::decode_operation(
            ins,
            liveness::Frame {
                num_vars: count,
                num_callee_locals: count,
            },
            &mut |at| block.bytecode().out_of_line.get(&at).copied(),
        )
        .map_err(|_| bad)?;
        for local in op.uses {
            step.uses.insert(Slot::Local(local as usize))?;
        }
        step.defs = op.defs;
        step.target = op.target;
        return Ok(step);
    }

    // VM handoffs have extra operands absent from the numeric analyzer.
    // Scope hops are nonzero for compiled sites, so the owner is another
    // activation. Environment re-entry is a no-op for eligible frames.
    let (writes, inputs): (bool, &[usize]) = match name {
        "op_call" => {
            let unsigned = |i| match ins.operands().nth(i).map(|op| op.value) {
                Some(Value::Unsigned(v)) => Ok(v as usize),
                _ => Err(bad),
            };
            let n = unsigned(2)?;
            let last = unsigned(3)?
                .checked_sub(FIRST_ARGUMENT_REGISTER as usize)
                .ok_or(bad)?;
            if n == 0 || last >= usize::from(base.layout.locals) || n > last + 1 {
                return Err(bad);
            }
            for i in last + 1 - n..=last {
                step.uses.insert(Slot::Local(i))?;
            }
            (true, &[1])
        }
        "op_get_by_val" => (true, &[1, 2]),
        "op_put_by_val" | "op_put_by_val_direct" => (false, &[0, 1, 2]),
        "op_get_from_scope" => (true, &[]),
        "op_put_to_scope" => (false, &[2]),
        "op_get_from_arguments" => (true, &[1]),
        "op_put_to_arguments" => (false, &[0, 2]),
        "op_create_lexical_environment" => (false, &[]),
        "op_throw" | "op_throw_static_error" => (false, &[0]),
        _ => return Err(PlanError::Unsupported(pc)),
    };
    if writes {
        let reg = ins.register(0).ok_or(bad)?;
        let dst = (!reg) as u32;
        if dst >= count {
            return Err(bad);
        }
        step.defs = dst..dst + 1;
    }
    for &i in inputs {
        let reg = ins.register(i).ok_or(bad)?;
        if reg < 0 {
            step.uses.insert(Slot::Local((!reg) as usize))?;
        }
    }
    Ok(step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::compile;

    #[test]
    fn exact_live_in_at_call_and_resume_includes_reversed_receiver_window() {
        let source =
            "function outer(f, x, n){let keep=x.a;for(var i=0;i<n;i++){keep=f(x,keep)}return keep}";
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let block = script.function_block(0).unwrap();
        let plan = FramePlan::build(block).unwrap();
        let mut seen = false;
        for ins in instructions(&block.bytecode().bytes).map(Result::unwrap) {
            let map = plan.at(ins.offset()).unwrap();
            if ins.size() > 1 {
                assert!(plan.at(ins.offset() + 1).is_none());
            }
            if ins.opcode().name != "op_call" {
                continue;
            }
            seen = true;
            let count = ins.operands().nth(2).unwrap().raw as usize;
            let end =
                ins.operands().nth(3).unwrap().raw as usize - FIRST_ARGUMENT_REGISTER as usize;
            assert_eq!(count, 3);
            for slot in end + 1 - count..=end {
                assert!(map.contains(Slot::Local(slot)));
            }
            let result = Slot::Local((!ins.register(0).unwrap()) as usize);
            assert!(plan.at(ins.next_offset()).unwrap().contains(result));
        }
        assert!(seen);
    }

    #[test]
    fn loop_and_guard_maps_agree_with_independent_numeric_liveness() {
        let source = "function sum(x){ var n=0; while(x>0){n+=x; x--} return n; }";
        let script = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        let block = script.function_block(0).unwrap();
        let count = block.locals() as u32;
        let reference = liveness::analyze(
            block.bytecode(),
            liveness::Frame {
                num_vars: count,
                num_callee_locals: count,
            },
        )
        .unwrap();
        let plan = FramePlan::build(block).unwrap();
        for &(pc, _) in &plan.points {
            let map = plan.at(pc as usize).unwrap();
            let point = reference.at(pc as usize).unwrap();
            for local in 0..count {
                assert_eq!(
                    map.contains(Slot::Local(local as usize)),
                    point.before_use.contains(&local),
                    "slot {local} at {pc}"
                );
            }
        }
    }

    #[test]
    fn enter_preserves_incoming_reads_and_unused_formals_die() {
        let script = compile(
            &"function choose(a,b){return b}"
                .encode_utf16()
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let block = script.function_block(0).unwrap();
        let plan = FramePlan::build(block).unwrap();
        let map = plan.at(0).unwrap();
        assert!(map.contains(Slot::Argument(7)));
        assert!(map.contains(Slot::Argument(5)));
        let last = plan.at(plan.points.last().unwrap().0 as usize).unwrap();
        assert!(!last.contains(Slot::Argument(6)));
    }

    #[test]
    fn immutable_sites_share_equal_narrow_and_wide_maps() {
        for n in [4, 64, 65, 511] {
            let layout = Layout::new(n, 0, 0).unwrap();
            let a = RootMap::new(layout, &[Slot::Local(n - 1)]).unwrap();
            let b = RootMap::new(layout, &[Slot::Local(0)]).unwrap();
            let plan = FramePlan::freeze(vec![(1, a.clone()), (4, b.clone()), (7, a)]).unwrap();
            assert_eq!(plan.maps.len(), 2);
            assert!(std::ptr::eq(plan.at(1).unwrap(), plan.at(7).unwrap()));
            assert_eq!(plan.at(4), Some(&b));
            assert!(plan.at(2).is_none());
            assert!(plan.at(usize::MAX).is_none());
        }
    }

    #[test]
    fn refuse_oversize_without_decoding_or_publishing_partial_maps() {
        let script = compile(&"1".encode_utf16().collect::<Vec<_>>()).unwrap();
        let block = script.entry_block();
        let huge = BlockView::new(
            block.bytecode(),
            block.constants(),
            usize::MAX,
            1,
            block.arithmetic_profiles(),
        );
        assert!(matches!(
            FramePlan::build(huge),
            Err(PlanError::Map(MapError::Limit))
        ));
    }
}
