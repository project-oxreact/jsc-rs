// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in lowering from validated, linked Wasm instructions to B3.
//!
//! A plan owns immutable SSA and frame recipes, never instance data. Each
//! block imports canonical slots and publishes parallel copies at its exit.
//! The runtime keeps ownership of fuel, traps, memory and host transitions:
//! an instruction with no B3 form ends its block and is performed by the
//! shared dispatcher. A function is refused only as a whole, before its first
//! instruction, and the reason is kept for [`FunctionReport`].

mod effects;
mod hot;
mod report;
pub(crate) use hot::{Hot, configure};
pub use hot::{OsrPoint, Profile, TrapPoint};
pub use report::{Decline, FunctionReport, FunctionTier};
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

use crate::b3::{BlockId, Origin, Procedure, Type, ValueId};
use crate::wasm_exec::{
    Signatures,
    compile::{Func, Op},
};
use crate::wasm_module::ValueType;
use std::cell::Cell;

/// The most parameter, local and operand slots a block passes on.
pub(crate) const SLOTS: usize = 64;
/// A set of those slots.
pub(crate) type Mask = u64;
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
pub(crate) use report::functions;
pub(crate) fn report(funcs: &[Func]) -> Report {
    let mut out = Report::default();
    for f in funcs {
        if let Some(plan) = f.plan.borrow().as_ref() {
            plan.tally(&mut out);
        } else {
            out.interpreted_functions += 1;
        }
    }
    out
}

impl Plan {
    /// Adds what was emitted for one function and what of it has run.
    fn tally(&self, out: &mut Report) {
        out.compiled_functions += 1;
        out.blocks += self.proc.block_len();
        out.nodes += self.proc.len();
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        for leaf in self.native.values() {
            out.leaf(leaf);
        }
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        if let Some(region) = &self.region {
            region.report(out);
        }
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        for site in self.indirect.values() {
            site.report(out);
        }
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        for site in self.direct.values() {
            site.report(out);
        }
        out.safepoints += self.safepoints.len();
        out.ir_entries = out.ir_entries.saturating_add(self.ir_entries.get());
    }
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
            f.declined.replace(Some(Decline::Budget));
            continue;
        };
        work = left;
        match lower(f, ctx) {
            Ok(plan) => {
                let Some(left) = nodes.checked_sub(plan.proc.len()) else {
                    f.declined.replace(Some(Decline::Budget));
                    break;
                };
                nodes = left;
                *f.plan.get_mut() = Some(Box::new(plan));
            }
            Err(why) => {
                f.declined.replace(Some(why));
            }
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
                let why = crate::baseline::wasm_native::Leaf::refusal(
                    &plan.proc,
                    block.id,
                    block.inputs,
                    &block.outputs,
                );
                plan.unemitted.insert(pc, why);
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
    immutable: Mask,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    region: Option<crate::baseline::wasm_native::Region>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    direct: BTreeMap<usize, hot::direct::Site>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    indirect: BTreeMap<usize, hot::indirect::Site>,
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    native: BTreeMap<usize, crate::baseline::wasm_native::Leaf>,
    /// Blocks with no machine code of their own, and why.
    #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
    unemitted: BTreeMap<usize, String>,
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
    mask: Mask,
}
impl Roots {
    fn new(slots: &[Slot]) -> Option<Self> {
        if slots.len() > SLOTS {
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

    /// Why the block at `_pc` runs in the portable evaluator.
    fn evaluated_reason(&self, _pc: usize) -> String {
        #[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
        {
            self.unemitted
                .get(&_pc)
                .cloned()
                .unwrap_or_else(|| "allowance".to_string())
        }
        #[cfg(not(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64")))]
        {
            "no-backend".to_string()
        }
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
/// How many instructions a loop needs for each one it sends to the dispatcher
/// before machine code around them pays for entering and leaving it. Measured
/// in release shells: a loop of 11 instructions with one atomic ran 5% slower
/// compiled than interpreted, one of 16 ran 7% faster.
const INSTRUCTIONS_PER_STEP: usize = 12;

/// Whether every innermost loop, or the whole body if there is none, hands the
/// dispatcher so much that compiling it would slow it down. Loads, stores and
/// calls are not counted: they have faster paths of their own.
fn step_bound(f: &Func) -> bool {
    let step = |op: &Op| {
        matches!(
            op,
            Op::VectorSelect
                | Op::Simd(_)
                | Op::SimdLane { .. }
                | Op::SimdLoad { .. }
                | Op::SimdStore { .. }
                | Op::SimdAccessLane { .. }
                | Op::VectorGlobalGet(_)
                | Op::VectorGlobalSet(_)
                | Op::Atomic { .. }
                | Op::Wide(_)
                | Op::Gc(_)
                | Op::TypeCheck { .. }
                | Op::BrOnNull { .. }
                | Op::BrOnCast { .. }
                | Op::RefEq
                | Op::RefNonNull
                | Op::RefI31
                | Op::I31Get { .. }
                | Op::Throw { .. }
                | Op::ThrowRef
                | Op::Rethrow(_)
        )
    };
    // The instructions from each loop's head to its backward branch.
    let mut loops = Vec::new();
    for (pc, op) in f.code.iter().enumerate() {
        let mut back = |target: u32| {
            if target as usize <= pc {
                loops.push((target as usize, pc));
            }
        };
        match *op {
            Op::Br(b) | Op::BrIf(b) => back(b.target),
            Op::Jump(target) | Op::IfFalse(target) => back(target),
            Op::BrOnNull { branch, .. } | Op::BrOnCast { branch, .. } => back(branch.target),
            Op::BrTable { start, count } => (0..=count)
                .filter_map(|i| f.targets.get(start as usize + i as usize))
                .for_each(|b| back(b.target)),
            _ => {}
        }
    }
    let inner: Vec<_> = loops
        .iter()
        .filter(|&&(start, end)| {
            !loops
                .iter()
                .any(|&(s, e)| (s, e) != (start, end) && s >= start && e <= end)
        })
        .copied()
        .collect();
    let dense = |start: usize, end: usize| {
        f.code.get(start..=end).is_some_and(|code| {
            code.iter().filter(|op| step(op)).count() * INSTRUCTIONS_PER_STEP > code.len()
        })
    };
    if inner.is_empty() {
        return f.code.len().checked_sub(1).is_some_and(|end| dense(0, end));
    }
    inner.iter().all(|&(start, end)| dense(start, end))
}

fn lower(f: &Func, ctx: &Context<'_>) -> Result<Plan, Decline> {
    if f.params as usize + f.locals as usize > SLOTS {
        return Err(Decline::Slots);
    }
    if f.code.len() > MAX_OPS {
        return Err(Decline::Code);
    }
    if f.targets.len() > 256 {
        return Err(Decline::Targets);
    }
    let sig = ctx.types.of(f.type_id).ok_or(Decline::Signature)?;
    let mut input: Vec<_> = sig.coarse(false).into_iter().map(slot).collect();
    for &ty in &f.local_types {
        input.push(match ty {
            0x7f => Slot::Number(Type::Int32),
            // A vector local is two slots, each a word.
            0x7e | 0x7b => Slot::Number(Type::Int64),
            0x7d => Slot::Number(Type::Float),
            0x7c => Slot::Number(Type::Double),
            // Every other value type a local may declare is a reference.
            _ => Slot::Reference,
        });
    }
    let mut at = flow::At::default();
    flow::graph(f, &sig, input, ctx, &mut at).ok_or_else(|| at.decline())
}
