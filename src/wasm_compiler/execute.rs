// SPDX-License-Identifier: BSD-3-Clause
//! Portable execution of the lowered SSA. Evaluate in program order,
//! including unused trapping operations. No interpreter PC is consulted
//! between the block entry and the recovery boundary.

use super::{Plan, scalar};
use crate::b3::{Opcode::*, Value, ValueId};
use crate::wasm_exec::{Trap, compile::Op, numeric};

impl Plan {
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    #[inline(never)]
    pub(crate) fn execute(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        scratch: &mut super::Scratch,
        site: &mut usize,
        _fuel: &mut u64,
    ) -> Result<(usize, Op), Trap> {
        self.execute_bound(pc, base, stack, (scratch, &[]), site, _fuel)
    }
    #[inline(never)]
    pub(crate) fn execute_bound(
        &self,
        pc: usize,
        base: usize,
        stack: &mut Vec<u64>,
        storage: (&mut super::Scratch, &[std::rc::Rc<std::cell::Cell<u64>>]),
        site: &mut usize,
        _fuel: &mut u64,
    ) -> Result<(usize, Op), Trap> {
        let (scratch, _globals) = storage;
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        if let Some(region) = &self.region
            && region.covers(pc)
        {
            return region.execute(pc, base, stack, (&mut scratch.words, _globals), site, _fuel);
        }
        let block = self.blocks.get(&pc).ok_or(Trap::Inconsistent)?;
        if stack.len().checked_sub(base) != Some(block.inputs) {
            return Err(Trap::Inconsistent);
        }
        let ids = self.proc.block_values(block.id);
        let start = ids[0].index();
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        let decision = if let Some(leaf) = self.native.get(&pc) {
            leaf.execute(&stack[base..], &mut scratch.words, site, _fuel)?
        } else {
            self.evaluate(ids, &stack[base..], scratch, site)?;
            None
        };
        #[cfg(not(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64")))]
        let decision: Option<bool> = {
            self.evaluate(ids, &stack[base..], scratch, site)?;
            None
        };
        let words = &scratch.words;
        let terminal = self.proc.value(*ids.last().ok_or(Trap::Inconsistent)?);
        stack.truncate(base);
        if let Some(edges) = &block.transfers {
            let edge = match &edges.no {
                Some(no)
                    if !decision.unwrap_or_else(|| {
                        words[(terminal.child(0).index() - start) as usize] != 0
                    }) =>
                {
                    no
                }
                _ => &edges.yes,
            };
            stack.extend(edge.sources.iter().map(|&i| words[i]));
            // The shared branch still charges the original PC. Its
            // validated height now describes an already normalized stack.
            return Ok((block.next, edge.action));
        }
        stack.extend(
            block
                .outputs
                .iter()
                .map(|id| words[(id.index() - start) as usize]),
        );
        Ok((block.next, block.exit))
    }

    fn evaluate(
        &self,
        ids: &[ValueId],
        inputs: &[u64],
        scratch: &mut super::Scratch,
        site: &mut usize,
    ) -> Result<(), Trap> {
        self.ir_entries.set(self.ir_entries.get().saturating_add(1));
        let start = ids[0].index();
        let super::Scratch { words, args, .. } = scratch;
        words.clear();
        words.reserve(ids.len());
        for &id in ids {
            let v = self.proc.value(id);
            let read = |i: usize| words[(v.child(i).index() - start) as usize];
            let word = match v.opcode() {
                Const32 => u64::from(v.as_const32().ok_or(Trap::Inconsistent)? as u32),
                Const64 => v.as_const64().ok_or(Trap::Inconsistent)? as u64,
                ConstFloat => u64::from(v.as_const_float().ok_or(Trap::Inconsistent)?.to_bits()),
                ConstDouble => v.as_const_double().ok_or(Trap::Inconsistent)?.to_bits(),
                ArgumentReg => {
                    inputs[v.as_argument_reg().ok_or(Trap::Inconsistent)?.index() as usize]
                }
                BitwiseCast => read(0),
                Trunc => u64::from(read(0) as u32),
                Select => {
                    if read(0) != 0 {
                        read(1)
                    } else {
                        read(2)
                    }
                }
                Branch | Jump | Return | Oops => break,
                _ => self
                    .operation(v, args, |child| words[(child.index() - start) as usize])
                    .inspect_err(|_| {
                        if let Some(pc) = v.origin().bytecode_index() {
                            *site = pc as usize;
                        }
                    })?,
            };
            words.push(word);
        }
        Ok(())
    }

    fn operation(
        &self,
        v: &Value,
        args: &mut Vec<u64>,
        read: impl Fn(ValueId) -> u64,
    ) -> Result<u64, Trap> {
        let ty = self.proc.value(v.child(0)).ty();
        let op = scalar::semantics(v.opcode(), ty).ok_or(Trap::Inconsistent)?;
        args.clear();
        args.extend(v.children().iter().copied().map(read));
        numeric::execute(op, args)?;
        args.pop().ok_or(Trap::Inconsistent)
    }
}
