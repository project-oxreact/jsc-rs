// SPDX-License-Identifier: BSD-3-Clause
//! Guard the first formal or a selection of the first two. Each object stays
//! rooted in the VM argument header. Only scalar arguments enter x86.
use super::*;
use crate::{
    bytecode::{self, Value::Register},
    compiler::Script,
};

#[derive(Clone, Copy)]
pub(in crate::ftl) struct Edge {
    pub(in crate::ftl) pc: usize,
    shape: Shape,
}

#[derive(Clone, Copy)]
enum Shape {
    Fixed([(usize, usize); 2]),
    Select { mask: u64, callee: usize },
}

fn local(raw: i32) -> Option<usize> {
    match Vr::from_offset(raw)? {
        Vr::Local(slot) => Some(slot as usize),
        _ => None,
    }
}

impl Edge {
    pub(in crate::ftl) fn prove(script: &Script, index: usize) -> Option<Self> {
        Self::fixed(script, index).or_else(|| Self::pair(script, index))
    }

    /// Prove the callee chain formal -> binding -> call temporary.
    /// Both locals have one definition and one use, even considering
    /// implicit argument windows. No path can bypass either definition.
    fn fixed(script: &Script, index: usize) -> Option<Self> {
        let (pc, temp) = script.inline_register(index)?;
        let view = script.function_block(index)?;
        if view.parameters() == 0 || view.locals() > MAX_LOCALS {
            return None;
        }
        let bytes = view.bytecode();
        let mut iter = bytecode::instructions(&bytes.bytes);
        let start = iter.next()?.ok()?;
        let init = iter.next()?.ok()?;
        if start.opcode().name != "op_enter"
            || init.opcode().name != "op_mov"
            || init.register(1)? != FIRST as i32
        {
            return None;
        }
        let binding = init.register(0)?;
        let call_slot = local(temp)?;
        let binding_slot = local(binding)?;
        if binding == temp || binding_slot >= view.locals() || call_slot >= view.locals() {
            return None;
        }
        let mut copy = None;
        let mut targets = Vec::new();
        let mut called = false;
        for item in iter.take(MAX_BODY - 2) {
            let ins = item.ok()?;
            let at = ins.offset();
            let name = ins.opcode().name;
            if name == "op_mov" && ins.register(0)? == temp && ins.register(1)? == binding {
                if at >= pc || copy.replace(at).is_some() {
                    return None;
                }
                continue;
            }
            if name == "op_call" {
                if at != pc || ins.register(1)? != temp || copy.is_none() {
                    return None;
                }
                let count = ins.operands().nth(2)?.raw as usize;
                let end = (ins.operands().nth(3)?.raw as usize).checked_sub(FIRST as usize)?;
                let window = end.checked_sub(count.checked_sub(1)?)?..=end;
                if window.contains(&binding_slot) || window.contains(&call_slot) {
                    return None;
                }
                called = true;
            }
            for (i, o) in ins.operands().enumerate() {
                if let Register(raw) = o.value
                    && !(at == pc && i == 1)
                    && [FIRST as i32, binding, temp].contains(&raw)
                {
                    return None;
                }
            }
            if matches!(name, "op_jmp" | "op_jtrue" | "op_jfalse") {
                targets.push(
                    ins.branch_target(|pos| bytes.out_of_line.get(&pos).copied())
                        .ok()??,
                );
            }
            if name == "op_ret" {
                break;
            }
        }
        let copy = copy?;
        if !called
            || targets
                .iter()
                .any(|&target| target <= init.offset() || (target > copy && target <= pc))
        {
            return None;
        }
        Some(Self {
            pc,
            shape: Shape::Fixed([(init.offset(), binding_slot), (copy, call_slot)]),
        })
    }

    pub(in crate::ftl) fn width(self) -> usize {
        match self.shape {
            Shape::Fixed(_) => 1,
            Shape::Select { .. } => 2,
        }
    }
    pub(super) fn erased(self, pc: usize) -> bool {
        matches!(self.shape,Shape::Fixed(copies) if copies.iter().any(|&(at,_)|at==pc))
    }

    // A two-bit set records the possible callback origins for each
    // local. Compute over all predecessors, including loop backedges,
    // then verify every writer and reader of any marked register.
    fn pair(script: &Script, index: usize) -> Option<Self> {
        let (pc, operand) = script.inline_register(index)?;
        let callee = local(operand)?;
        let view = script.function_block(index)?;
        if view.locals() > 64 || view.parameters() < 2 {
            return None;
        }
        let mut ops = Vec::new();
        for ins in bytecode::instructions(&view.bytecode().bytes).take(MAX_BODY) {
            let ins = ins.ok()?;
            let end = ins.opcode().name == "op_ret";
            ops.push(ins);
            if end {
                break;
            }
        }
        let mut tags = [0u8; 64];
        let tag = |tags: &[u8; 64], raw: i32| match Vr::from_offset(raw)? {
            Vr::Local(i) => tags.get(i as usize).copied(),
            Vr::Argument(i) if i == FIRST => Some(1),
            Vr::Argument(i) if i == FIRST + 1 => Some(2),
            _ => Some(0),
        };
        // At most two additions to each register, then a fixed point.
        for _ in 0..=128 {
            let mut changed = false;
            for op in &ops {
                if op.opcode().name != "op_mov" {
                    continue;
                }
                let bits = tag(&tags, op.register(1)?)?;
                let dst = tags.get_mut(local(op.register(0)?)?)?;
                changed |= bits & !*dst != 0;
                *dst |= bits;
            }
            if !changed {
                break;
            }
        }
        if *tags.get(callee)? != 3 {
            return None;
        }
        let mut seen = false;
        for op in &ops {
            match op.opcode().name {
                "op_mov" => {
                    if (tag(&tags, op.register(0)?)? == 0) != (tag(&tags, op.register(1)?)? == 0) {
                        return None;
                    }
                }
                "op_call" => {
                    if op.offset() != pc
                        || op.register(1)? != operand
                        || tag(&tags, op.register(0)?)? != 0
                    {
                        return None;
                    }
                    let argc = op.operands().nth(2)?.raw as usize;
                    let end = (op.operands().nth(3)?.raw as usize).checked_sub(FIRST as usize)?;
                    let start = end.checked_sub(argc.checked_sub(1)?)?;
                    if tags.get(start..=end)?.iter().any(|&bits| bits != 0) {
                        return None;
                    }
                    seen = true;
                }
                _ => {
                    for operand in op.operands() {
                        if let Register(raw) = operand.value
                            && tag(&tags, raw)? != 0
                        {
                            return None;
                        }
                    }
                }
            }
        }
        let mask = tags
            .iter()
            .enumerate()
            .fold(0, |m, (slot, &t)| m | (u64::from(t != 0) << slot));
        seen.then_some(Self {
            pc,
            shape: Shape::Select { mask, callee },
        })
    }

    pub(in crate::ftl) fn import(
        self,
        locals: &[RuntimeValue],
        args: &[RuntimeValue],
    ) -> Option<Vec<RuntimeValue>> {
        let mut flat = locals.to_vec();
        match self.shape {
            Shape::Fixed(copies) => {
                if locals.get(copies[0].1) != args.first() {
                    return None;
                }
            }
            Shape::Select { mask, .. } => {
                for (i, x) in flat.iter_mut().enumerate() {
                    if mask & (1 << i) == 0 {
                        continue;
                    }
                    if let Some(arg) = args[..2].iter().position(|f| f == x) {
                        *x = RuntimeValue::Scalar(crate::values::ValueBits::from_bool(arg == 1));
                    } else if *x != RuntimeValue::Scalar(crate::values::ValueBits::UNDEFINED) {
                        return None;
                    }
                }
            }
        }
        Some(flat)
    }

    pub(super) fn restore(
        self,
        pc: usize,
        locals: &mut Vec<(usize, Scalar)>,
        selected: Option<usize>,
    ) -> Result<Vec<(usize, usize)>> {
        let mut objects = Vec::new();
        match self.shape {
            Shape::Fixed(copies) => {
                for (at, slot) in copies {
                    if at < pc {
                        objects.push((slot, 0));
                    }
                }
            }
            Shape::Select { mask, callee } => {
                for &(i, x) in locals.iter() {
                    if mask & (1 << i) != 0 {
                        let Scalar::Boolean(right) = x else {
                            return Err(Error::Invalid);
                        };
                        objects.push((i, usize::from(right)));
                    }
                }
                locals.retain(|&(i, _)| mask & (1 << i) == 0);
                if let Some(arg) = selected {
                    objects.push((callee, arg));
                }
            }
        }
        Ok(objects)
    }
}
