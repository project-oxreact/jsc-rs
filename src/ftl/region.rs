// SPDX-License-Identifier: BSD-3-Clause
//! Alternate root for an already running activation. Only bytecode
//! reachable from this precise hint can execute. The synthetic import
//! block is private to lowering and has no observable instructions.
use super::*;
use crate::{
    bytecode::{
        Value::{BranchOffset, Register},
        Width, decode_at,
    },
    compiler::{BlockView, Script},
    emitter::{self, Bytecode, Emitter, opcode_id},
    liveness,
};

#[derive(Default)]
pub(super) struct Loops(HashMap<(usize, usize), Option<Region>>);
struct Region {
    versions: select::Versions,
    code: Bytecode,
    base: usize,
    live: Vec<u32>,
}

impl Loops {
    pub(super) fn run(
        &mut self,
        script: &Script,
        index: usize,
        pc: usize,
        locals: &[RuntimeValue],
        budget: usize,
        stats: &mut Stats,
    ) -> Option<Result<NativeRun, NativeError>> {
        let key = (index, pc);
        if self.0.len() >= 32 && !self.0.contains_key(&key) {
            return None;
        }
        let view = native::eligible_view(script, index).ok()?;
        let region = self
            .0
            .entry(key)
            .or_insert_with(|| {
                let result = Region::prepare(view, pc);
                stats.loop_refusals += usize::from(result.is_none());
                result
            })
            .as_mut()?;
        let mut inputs = Vec::with_capacity(region.live.len());
        for &slot in &region.live {
            // Never borrow an object, convert a value or import dead slots.
            let word = locals.get(slot as usize)?.as_scalar()?;
            if !(word.is_number() || word.is_boolean()) || !word.is_well_formed() {
                return None;
            }
            inputs.push(RuntimeValue::Scalar(word));
        }
        let base = region.base;
        let block = BlockView::new(
            &region.code,
            view.constants(),
            view.locals(),
            inputs.len(),
            view.arithmetic_profiles(),
        );
        let before = stats.compiled;
        let result = region.versions.run(
            &inputs,
            stats,
            |sig, widen| {
                let mut plan = prepare_typed_block(block, sig, &ACTIVE)?;
                // The root imports and its jump have no JS effect. Every other
                // origin, including a deopt target, names the original stream.
                for (i, b) in plan.0.blocks.iter_mut().enumerate() {
                    let restore = |origin: CodeOrigin| -> Result<CodeOrigin, NativeError> {
                        if i == 0 {
                            Ok(CodeOrigin::new(pc))
                        } else {
                            Ok(CodeOrigin::new(
                                origin
                                    .offset
                                    .checked_sub(base)
                                    .ok_or(NativeError::InvalidPlan)?,
                            ))
                        }
                    };
                    b.origin = restore(b.origin)?;
                    for n in &mut plan.0.nodes[b.nodes.clone()] {
                        n.origin = restore(n.origin)?;
                    }
                }
                native::seal(view, index, plan, &ACTIVE, widen, true)
            },
            |f| f.run(&inputs, budget, &ACTIVE),
        );
        stats.loop_versions += stats.compiled - before;
        if matches!(result, Some(Ok(_))) {
            stats.loop_entries += 1;
        }
        result
    }
}

impl Region {
    fn prepare(view: BlockView<'_>, pc: usize) -> Option<Self> {
        let src = view.bytecode();
        if src.bytes.len() > 8192
            || view.locals() > MAX_LOCALS
            || decode_at(&src.bytes, pc).ok()?.opcode().name != "op_loop_hint"
        {
            return None;
        }
        // Keep displacements exact. Masking is limited to instructions
        // proven unreachable from the new root, even on a backedge.
        let mut bytes = vec![opcode_id("op_nop")?; src.bytes.len()];
        let mut visited = vec![false; bytes.len()];
        let mut pending = vec![pc];
        let mut branches = 0;
        while let Some(offset) = pending.pop() {
            if std::mem::replace(visited.get_mut(offset)?, true) {
                continue;
            }
            let ins = decode_at(&src.bytes, offset).ok()?;
            let op = ins.opcode().name;
            if ins.operands().any(|operand| {
                matches!(operand.value, Register(raw) if matches!(Vr::from_offset(raw), Some(Vr::Argument(_))))
            }) {
                return None;
            }
            // Only controls understood by the FTL bridge are traversed.
            if !liveness::supports(ins.opcode().id) || op == "op_enter" {
                return None;
            }
            bytes[offset..ins.next_offset()].copy_from_slice(ins.bytes());
            if let Some(to) = ins
                .branch_target(|at| src.out_of_line.get(&at).copied())
                .ok()?
            {
                if !matches!(op, "op_jmp" | "op_jtrue" | "op_jfalse") {
                    return None;
                }
                branches += 1;
                if branches > 250 {
                    return None;
                }
                pending.push(to);
            }
            if !matches!(op, "op_jmp" | "op_ret") {
                pending.push(ins.next_offset());
            }
        }
        let count = view.locals() as u32;
        let analysis = liveness::analyze_bytes(
            &bytes,
            liveness::Frame {
                num_vars: count,
                num_callee_locals: count,
            },
            |at| src.out_of_line.get(&at).copied(),
        )
        .ok()?;
        let live: Vec<_> = analysis.at(pc)?.before_use.into_iter().collect();
        if live.len() > b3::GPR_COUNT as usize {
            return None;
        }
        let mut root = Emitter::new();
        for (reg, &slot) in live.iter().enumerate() {
            root.emit(
                opcode_id("op_mov")?,
                &[
                    Register(Vr::Local(slot).offset()),
                    Register((FIRST + reg as u32) as i32),
                ],
            )
            .ok()?;
        }
        let mut code = root.finish().ok()?;
        let jump =
            |n| emitter::encode(opcode_id("op_jmp")?, &[BranchOffset(n)], Width::Wide32).ok();
        let delta = i32::try_from(pc + jump(1)?.len()).ok()?;
        code.bytes.extend(jump(delta)?);
        let base = code.bytes.len();
        code.bytes.extend(bytes);
        for (&offset, &target) in &src.out_of_line {
            if *visited.get(offset)? {
                code.out_of_line.insert(base + offset, target);
            }
        }
        Some(Self {
            versions: select::Versions::default(),
            code,
            base,
            live,
        })
    }
}
