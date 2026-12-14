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
    // A fused numeric callee has no materialized frame. Publish its
    // function index only on a terminating native fault, never on a yield.
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    pub(crate) fault_function: Option<usize>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    pub(crate) handoff: Option<crate::wasm_exec::transition::Recipe>,
    args: Vec<u64>,
}

mod flow;
mod scalar;
pub(crate) mod transfer;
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
    /// Calls into mapped block entry points.
    pub native_entries: u64,
    /// Sealed mappings spanning multiple Wasm blocks, and invocations thereof.
    pub regions: usize,
    pub region_entries: u64,
    /// Transfers from a region to a separately dispatched block.
    pub region_handoffs: u64,
    /// Additional loop transfers executed without returning to Rust.
    pub batched_backedges: u64,
    pub native_branches: u64,
    pub native_traps: u64,
    pub direct_sites: usize,
    pub graph_entries: u64,
    pub graph_calls: u64,
    /// Intermediate result words consumed in place across graph edges.
    pub forwarded_results: u64,
    /// Subset of forwarded words passed without a scratch round trip.
    pub register_results: u64,
    /// Intermediate result words sent through the ordinary argument vector.
    pub copied_results: u64,
    pub diamond_entries: u64,
    pub diamond_exits: u64,
    pub direct_calls: u64,
    pub direct_misses: u64,
    pub indirect_sites: usize,
    pub indirect_guards: u64,
    pub profile_versions: u64,
    pub profile_retired: u64,
    pub profile_entries: u64,
    pub profile_calls: u64,
    pub profile_exits: u64,
    pub profile_checks: u64,
    pub indirect_evictions: u64,
    pub indirect_vm_hits: u64,
    pub indirect_vm_resolutions: u64,
    pub indirect_misses: u64,
    pub indirect_invalidations: u64,
    pub indirect_calls: u64,
    pub indirect_regions: u64,
    pub indirect_bridge_entries: u64,
    pub indirect_bridge_calls: u64,
    /// Separate sealed word-access stubs, in addition to native SSA blocks.
    pub native_memory_entries: u64,
    pub native_narrow_entries: u64,
    pub relocation_exits: u64,
    /// One validated window can serve many native loads and stores.
    pub window_checks: u64,
    pub cell_entries: u64,
    pub cell_exits: u64,
    pub window_misses: u64,
    pub window_accesses: u64,
    pub register_reuses: usize,
    pub ir_entries: u64,
    pub safepoints: usize,
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
impl Report {
    fn leaf(&mut self, leaf: &crate::baseline::wasm_native::Leaf) {
        self.native_blocks += 1;
        self.batched_backedges = self.batched_backedges.saturating_add(leaf.repeats.get());
        self.native_branches = self.native_branches.saturating_add(leaf.branches.get());
        self.native_traps = self.native_traps.saturating_add(leaf.traps.get());
        self.register_reuses += leaf.reuses;
        self.native_memory_entries = self
            .native_memory_entries
            .saturating_add(leaf.memory_entries.get());
        self.native_narrow_entries = self
            .native_narrow_entries
            .saturating_add(leaf.narrow_entries.get());
        self.relocation_exits = self.relocation_exits.saturating_add(leaf.relocations.get());
        self.native_bytes += leaf.bytes();
        self.native_entries = self.native_entries.saturating_add(leaf.entries.get());
    }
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
                out.leaf(leaf);
            }
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            if let Some(region) = &plan.region {
                region.report(&mut out);
            }
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            for site in plan.indirect.values() {
                site.report(&mut out);
            }
            #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
            for site in plan.direct.values() {
                site.report(&mut out);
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
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        inline: None,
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
pub(crate) fn emit_native(funcs: &mut [Func], _memory: &crate::wasm_exec::Memory) -> Report {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    emit_bounded(funcs, 128, _memory);
    report(funcs)
}
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn emit_bounded(
    funcs: &mut [Func],
    mut available: usize,
    memory: &crate::wasm_exec::Memory,
) {
    // Keep the same cap on native blocks when several share one mapping.
    for plan in funcs.iter_mut().filter_map(|f| f.plan.get_mut().as_mut()) {
        emit_leaves(plan, &mut available, memory);
    }
}
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn emit_leaves(plan: &mut Plan, available: &mut usize, memory: &crate::wasm_exec::Memory) {
    if *available == 0 {
        return;
    }
    if plan.region.is_none() && plan.native.is_empty() && plan.blocks.len() <= *available {
        plan.region = crate::baseline::wasm_native::Region::compile(
            &plan.proc,
            &plan.blocks,
            plan.immutable,
            memory,
        );
    }
    if let Some(region) = &plan.region {
        *available = available.saturating_sub(region.block_count());
    }
    for (&pc, block) in &plan.blocks {
        if plan.region.as_ref().is_some_and(|r| r.covers(pc)) {
            continue;
        }
        if *available == 0 {
            break;
        }
        if let std::collections::btree_map::Entry::Vacant(entry) = plan.native.entry(pc) {
            let Some(leaf) = compile_leaf(&plan.proc, pc, block) else {
                continue;
            };
            entry.insert(leaf);
        }
        *available -= 1;
    }
}
#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
fn compile_leaf(
    proc: &Procedure,
    pc: usize,
    block: &Block,
) -> Option<crate::baseline::wasm_native::Leaf> {
    crate::baseline::wasm_native::Leaf::compile(
        proc,
        block.id,
        block.inputs,
        &block.outputs,
        block.exit,
        block.switch_miss.is_none() && matches!(block.exit,Op::BrIf(b) if b.target as usize==pc),
    )
}
pub(crate) struct Plan {
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    immutable: u16,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    region: Option<crate::baseline::wasm_native::Region>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    direct: BTreeMap<usize, hot::direct::Site>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    indirect: BTreeMap<usize, hot::indirect::Site>,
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

pub(crate) struct Block {
    pub(crate) id: BlockId,
    pub(crate) inputs: usize,
    pub(crate) outputs: Vec<ValueId>,
    pub(crate) next: usize,
    pub(crate) exit: Op,
    // A switch keeps the selector for the next test, then consumes it
    // exactly once when a case or the default takes a real Wasm edge.
    pub(crate) switch_miss: Option<Op>,
    pub(crate) transfers: Option<transfer::Transfers>,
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
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    inline: Option<(usize, &'a Func)>,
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
            self.region.as_ref().is_some_and(|r| r.covers(_pc)) || self.native.contains_key(&_pc)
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
        input.push(slot(sig.slot(false, i)?.coarse()?));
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
