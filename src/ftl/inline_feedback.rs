// SPDX-License-Identifier: BSD-3-Clause
//! A single guarded call of the first formal. The original object stays
//! rooted in the VM argument header. Only scalar arguments enter x86.
use super::*;
use crate::{
    bytecode::{self, Value::Register},
    compiler::Script,
};

#[derive(Clone, Copy)]
pub(in crate::ftl) struct Edge {
    pub(in crate::ftl) pc: usize,
    pub(in crate::ftl) copies: [(usize, usize); 2],
}

fn local(raw: i32) -> Option<usize> {
    match Vr::from_offset(raw)? {
        Vr::Local(slot) => Some(slot as usize),
        _ => None,
    }
}

impl Edge {
    /// Prove the callee chain formal -> binding -> call temporary.
    /// Both locals have one definition and one use, even considering
    /// implicit argument windows. No path can bypass either definition.
    pub(in crate::ftl) fn prove(script: &Script, index: usize) -> Option<Self> {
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
            copies: [(init.offset(), binding_slot), (copy, call_slot)],
        })
    }
}
