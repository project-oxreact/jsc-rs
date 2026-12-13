// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in lowering from validated, linked Wasm instructions to B3.
//!
//! A plan owns immutable SSA and frame recipes, never instance data. Each
//! block imports canonical slots and publishes parallel copies at its exit.
//! The runtime keeps ownership of fuel, traps, memory and host transitions.
//! Unsupported functions are declined before their first instruction.

mod execute;
mod scalar;

use crate::b3::{BlockId, GPR_COUNT, Origin, Procedure, Type, ValueId};
use crate::wasm_exec::{
    Signatures,
    compile::{Func, Op},
};
use crate::wasm_module::ValueType;
use std::cell::Cell;

const MAX_OPS: usize = 4096;
const MAX_NODES: usize = 8192;
const MODULE_BUDGET: usize = 65536;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub compiled_functions: usize,
    pub interpreted_functions: usize,
    pub blocks: usize,
    pub nodes: usize,
    pub ir_entries: u64,
}

pub(crate) fn report(funcs: &[Func]) -> Report {
    let mut out = Report::default();
    for f in funcs {
        if let Some(plan) = &f.plan {
            out.compiled_functions += 1;
            out.blocks += plan.proc.block_len();
            out.nodes += plan.proc.len();
            out.ir_entries = out.ir_entries.saturating_add(plan.ir_entries.get());
        } else {
            out.interpreted_functions += 1;
        }
    }
    out
}

pub(crate) fn install(funcs: &mut [Func], types: &Signatures) -> Report {
    let mut budget = MODULE_BUDGET;
    for f in funcs.iter_mut() {
        if let Some(left) = budget.checked_sub(f.code.len() + 1) {
            budget = left;
            if f.plan.is_none() {
                f.plan = lower(f, types).map(Box::new);
            }
        }
    }
    report(funcs)
}

pub(crate) struct Plan {
    proc: Procedure,
    block: Block,
    ir_entries: Cell<u64>,
}

impl std::fmt::Debug for Plan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("B3")
            .field("nodes", &self.proc.len())
            .finish()
    }
}

struct Block {
    id: BlockId,
    inputs: usize,
    outputs: Vec<ValueId>,
    next: usize,
    exit: Op,
}

fn scalar_type(ty: ValueType) -> Option<Type> {
    Some(match ty {
        ValueType::I32 => Type::Int32,
        ValueType::I64 => Type::Int64,
        ValueType::F32 => Type::Float,
        ValueType::F64 => Type::Double,
        ValueType::Ref(_) => return None,
    })
}

fn lower(f: &Func, types: &Signatures) -> Option<Plan> {
    let slots = f.params as usize + f.locals as usize;
    if slots > GPR_COUNT as usize || f.code.len() > MAX_OPS || !f.handlers.is_empty() {
        return None;
    }
    let sig = types.get(f.type_id)?;
    let mut input = Vec::new();
    for i in 0..f.params as usize {
        input.push(scalar_type(sig.slot(false, i)?.coarse())?);
    }
    for &ty in &f.local_types {
        input.push(match ty {
            0x7f => Type::Int32,
            0x7e => Type::Int64,
            0x7d => Type::Float,
            0x7c => Type::Double,
            _ => return None,
        });
    }
    let mut proc = Procedure::new();
    let id = proc.append_block();
    let mut frame = scalar::arguments(&mut proc, &input, Origin::bytecode(0))?;
    // Translation appends an implicit return even after unreachable.
    let end = f
        .code
        .iter()
        .position(|op| matches!(op, Op::Return | Op::Unreachable))?;
    let (&exit, body) = f.code[..=end].split_last()?;
    for (pc, &op) in body.iter().enumerate() {
        scalar::emit(&mut proc, &mut frame, op, Origin::bytecode(pc as u32))?;
    }
    let at = Origin::bytecode(body.len() as u32);
    match exit {
        Op::Return => {
            if frame.len() != slots + f.results as usize {
                return None;
            }
            for (i, &value) in frame[slots..].iter().enumerate() {
                if proc.value(value).ty() != scalar_type(sig.slot(true, i)?.coarse())? {
                    return None;
                }
            }
            proc.add_return(at, frame.get(slots).copied()).ok()?;
        }
        Op::Unreachable => {
            proc.add_oops(at);
        }
        _ => return None,
    }
    if proc.len() > MAX_NODES {
        return None;
    }
    for i in 0..proc.len() {
        proc.append_to_block(id, ValueId::new(i as u32)).ok()?;
    }
    proc.validate_block(id).ok()?;
    Some(Plan {
        proc,
        block: Block {
            id,
            inputs: slots,
            outputs: frame,
            next: end + 1,
            exit,
        },
        ir_entries: Cell::new(0),
    })
}
