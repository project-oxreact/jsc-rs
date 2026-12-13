// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in lowering from validated, linked Wasm instructions to B3.
//!
//! A plan owns immutable SSA and frame recipes, never instance data. Each
//! block imports canonical slots and publishes parallel copies at its exit.
//! The runtime keeps ownership of fuel, traps, memory and host transitions.
//! Unsupported functions are declined before their first instruction.

mod effects;
mod hot;
pub(crate) use hot::{Hot, configure};
pub use hot::{OsrPoint, Profile, TrapPoint};
mod execute;

/// Owned by one dispatch turn. Reused across loop backedges and dropped
/// before the VM or an embedding callback can take control.
#[derive(Default)]
pub(crate) struct Scratch {
    words: Vec<u64>,
    args: Vec<u64>,
}

mod flow;
mod scalar;
use std::collections::BTreeMap;

use crate::b3::{BlockId, GPR_COUNT, Origin, Procedure, Type, ValueId};
use crate::wasm_exec::{
    Signatures,
    compile::{Func, Op},
};
use crate::wasm_module::ValueType;
use std::cell::Cell;

const MAX_OPS: usize = 4096;
const MAX_NODES: usize = 8192;
// Cap both the work spent inspecting bodies and the resident graph
// size. Small loops with many block arguments can expand substantially.
const MODULE_BUDGET: usize = 65536;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub compiled_functions: usize,
    pub interpreted_functions: usize,
    pub blocks: usize,
    pub nodes: usize,
    pub native_blocks: usize,
    pub native_bytes: usize,
    pub native_entries: u64,
    pub native_branches: u64,
    pub native_traps: u64,
    /// Separate sealed word-access stubs, in addition to native SSA blocks.
    pub native_memory_entries: u64,
    pub relocation_exits: u64,
    pub register_reuses: usize,
    pub ir_entries: u64,
    pub safepoints: usize,
}

pub(crate) fn report(funcs: &[Func]) -> Report {
    let mut out = Report::default();
    for f in funcs {
        if let Some(plan) = f.plan.borrow().as_ref() {
            out.compiled_functions += 1;
            out.blocks += plan.proc.block_len();
            out.nodes += plan.proc.len();
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            for leaf in plan.native.values() {
                out.native_blocks += 1;
                out.native_branches = out.native_branches.saturating_add(leaf.branches.get());
                out.native_traps = out.native_traps.saturating_add(leaf.traps.get());
                out.register_reuses += leaf.reuses;
                out.native_memory_entries = out
                    .native_memory_entries
                    .saturating_add(leaf.memory_entries.get());
                out.relocation_exits = out.relocation_exits.saturating_add(leaf.relocations.get());
                out.native_bytes += leaf.bytes();
                out.native_entries = out.native_entries.saturating_add(leaf.entries.get());
            }
            out.safepoints += plan.safepoints.len();
            out.ir_entries = out.ir_entries.saturating_add(plan.ir_entries.get());
        } else {
            out.interpreted_functions += 1;
        }
    }
    out
}

pub(crate) fn install(funcs: &mut [Func], types: &Signatures, imports: &[u32]) -> Report {
    install_bounded(funcs, types, imports, MODULE_BUDGET)
}

pub(crate) fn install_bounded(
    funcs: &mut [Func],
    types: &Signatures,
    imports: &[u32],
    budget: usize,
) -> Report {
    let functions: Vec<_> = imports
        .iter()
        .copied()
        .chain(funcs.iter().map(|f| f.type_id))
        .collect();
    let ctx = Context {
        types,
        functions: &functions,
    };
    install_with_budget(funcs, &ctx, budget.min(MODULE_BUDGET));
    report(funcs)
}

fn install_with_budget(funcs: &mut [Func], ctx: &Context<'_>, budget: usize) {
    let mut work = budget;
    let mut nodes = budget.saturating_sub(
        funcs
            .iter()
            .filter_map(|f| f.plan.borrow().as_ref().map(|p| p.proc.len()))
            .sum(),
    );
    for f in funcs {
        if nodes == 0 || work == 0 {
            break;
        }
        if f.plan.get_mut().is_some() {
            continue;
        }
        let Some(left) = work.checked_sub(f.code.len() + 1) else {
            continue;
        };
        work = left;
        if let Some(plan) = lower(f, ctx) {
            let Some(left) = nodes.checked_sub(plan.proc.len()) else {
                break;
            };
            nodes = left;
            *f.plan.get_mut() = Some(Box::new(plan));
        }
    }
}

#[cfg(feature = "baseline-jit")]
pub(crate) fn emit_native(funcs: &mut [Func]) -> Report {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        // Limit both RX pages and code size. Unsupported blocks remain SSA.
        let mut available = 128;
        for plan in funcs.iter_mut().filter_map(|f| f.plan.get_mut().as_mut()) {
            emit_leaves(plan, &mut available);
        }
    }
    report(funcs)
}
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn emit_leaves(plan: &mut Plan, available: &mut usize) {
    for (&pc, block) in &plan.blocks {
        if *available == 0 {
            break;
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = plan.native.entry(pc) {
            let Some(leaf) = crate::baseline::wasm_native::Leaf::compile(
                &plan.proc,
                block.id,
                block.inputs,
                &block.outputs,
                block.exit,
            ) else {
                continue;
            };
            entry.insert(leaf);
        }
        *available -= 1;
    }
}
pub(crate) struct Plan {
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    native: BTreeMap<usize, crate::baseline::wasm_native::Leaf>,
    proc: Procedure,
    blocks: BTreeMap<usize, Block>,
    ir_entries: Cell<u64>,
    safepoints: BTreeMap<usize, Roots>,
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
    // A switch keeps the selector for the next test, then consumes it
    // exactly once when a case or the default takes a real Wasm edge.
    switch_miss: Option<Op>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Number(Type),
    Reference,
}
impl Slot {
    fn physical(self) -> Type {
        match self {
            Self::Number(ty) => ty,
            Self::Reference => Type::Int64,
        }
    }
}
fn slot(ty: ValueType) -> Slot {
    Slot::Number(match ty {
        ValueType::I32 => Type::Int32,
        ValueType::I64 => Type::Int64,
        ValueType::F32 => Type::Float,
        ValueType::F64 => Type::Double,
        ValueType::Ref(_) => return Slot::Reference,
    })
}

struct Context<'a> {
    types: &'a Signatures,
    functions: &'a [u32],
}

/// Only describes the surviving prefix below the consumed arguments.
/// Slots beyond it (e.g. an unresolved VM table access) remain conservative.
#[derive(Clone, Copy)]
pub(crate) struct Roots {
    len: usize,
    mask: u16,
}
impl Roots {
    fn new(slots: &[Slot]) -> Option<Self> {
        if slots.len() > 16 {
            return None;
        }
        let mut mask = 0;
        for (i, &ty) in slots.iter().enumerate() {
            if ty == Slot::Reference {
                mask |= 1 << i;
            }
        }
        Some(Self {
            len: slots.len(),
            mask,
        })
    }
    pub(crate) fn trace(self, index: usize) -> bool {
        index >= self.len || self.mask & (1 << index) != 0
    }
}

impl Plan {
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    pub(crate) fn leaf(&self, pc: usize) -> Option<&crate::baseline::wasm_native::Leaf> {
        self.native.get(&pc)
    }

    pub(crate) fn is_native(&self, _pc: usize) -> bool {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        {
            self.native.contains_key(&_pc)
        }
        #[cfg(not(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64")))]
        {
            false
        }
    }

    pub(crate) fn roots(&self, resume: usize) -> Option<Roots> {
        self.safepoints.get(&resume).copied()
    }
}
fn lower(f: &Func, ctx: &Context<'_>) -> Option<Plan> {
    let slots = f.params as usize + f.locals as usize;
    if slots > GPR_COUNT as usize
        || f.code.len() > MAX_OPS
        || f.targets.len() > 256
        || !f.handlers.is_empty()
    {
        return None;
    }
    let sig = ctx.types.get(f.type_id)?;
    let mut input = Vec::new();
    for i in 0..f.params as usize {
        input.push(slot(sig.slot(false, i)?.coarse()));
    }
    for &ty in &f.local_types {
        input.push(Slot::Number(match ty {
            0x7f => Type::Int32,
            0x7e => Type::Int64,
            0x7d => Type::Float,
            0x7c => Type::Double,
            0x63 | 0x64 | 0x69 | 0x74 | 0x6f | 0x70 => {
                input.push(Slot::Reference);
                continue;
            }
            _ => return None,
        }));
    }
    flow::graph(f, &sig, input, ctx)
}
