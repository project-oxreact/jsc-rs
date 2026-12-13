// SPDX-License-Identifier: BSD-3-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).

//! A bounded, independent AArch64 decoder and execution model for the words
//! this backend emits.
//!
//! The emulator reads `LoweredFunction::bytes` as little-endian instruction
//! words and interprets the subset the lowerer produces: add/sub immediate and
//! shifted register, logical shifted register, move-wide, multiply/divide,
//! shifts, compare/cset, `cbz`/`cbnz`, `b`/`b.cond`, `bl`, `ret`, `brk`, scalar
//! FP moves/conversions, and zero- or sign-extending GPR loads and stores. It
//! models two memory regions — a fixed stack below a separate linear-memory
//! image — so a wrong memory base or a missing bounds guard shows up as a trap
//! here. Calls, traps and `memory.grow` carry exact fuel, Wasm trap PCs, a call
//! stack and reconstructed locals/parameters for every frame. Hot loop
//! backedges enter a checked OSR region at the loop header; traps, step or
//! stack limits, growth failures and branches leaving the loop exit it with the
//! fault PC and recovered pre-instruction operands. `call_indirect` resolves
//! against a bounded caller-provided table with bounds, null and signature
//! checks before any target effect, selecting imported or defined functions.
//! Scalar globals live in a state region, host imports supply direct and
//! indirect results, and a mutable function table supports `table.get`,
//! `table.set`, `table.size`, `table.grow`, `table.fill`, overlap-safe
//! `table.copy`, passive `table.init` and `elem.drop` with a generation
//! checked by the indirect-call cache. [`Instance`] keeps memory, globals and
//! tables across repeat calls and start execution, while the older one-shot
//! entry points build a fresh instance per call. Runs report code size, table
//! size and dispatch counts. It executes no native code, allocates no
//! executable memory, and is bounded by a step and shared allocation limit.

use super::lower::{
    CallIndirectSite, CallSite, ExitKind, GrowthSite, LoweredFunction, MAX_TABLE_ENTRIES,
    ModulePlan, SaturatingOp, SaturatingSite, TableEntry, TableOp, TablePlan, TableSite, TrapKind,
    TrapSite, ValueLocation,
};
use crate::wasm_module::{ConstExpr, ValType};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Default maximum number of instructions one emulation may execute.
pub const DEFAULT_STEP_LIMIT: usize = 1_000_000;

/// Smallest stack region reserved for frames.
const MIN_STACK_BYTES: usize = 64 * 1024;
/// Hard upper bound on the modeled stack.
const MAX_STACK_BYTES: usize = 4 * 1024 * 1024;
/// Bound on recursive Wasm calls in the model.
const MAX_CALL_DEPTH: usize = 64;
/// Shared bound for linear memory plus table backing bytes.
const MAX_SHARED_BYTES: u64 = 64 * 1024 * 1024;

/// Loop backedges required before the model enters OSR.
pub const OSR_THRESHOLD: u32 = 3;

/// One caller-provided indirect-table entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableFunction {
    /// A defined function index in the module plan.
    Defined(u32),
    /// An imported function index in [`IndirectTable::imports`].
    Imported(u32),
}

/// A bounded imported function: signature and deterministic result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedFunction {
    pub params: Vec<ValType>,
    pub result: Option<ValType>,
    pub results: Vec<ValType>,
    pub value: i64,
    pub values: Vec<i64>,
}

/// A bounded caller-provided table for checked `call_indirect`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndirectTable {
    /// Table entries; `None` is a null element.
    pub entries: Vec<Option<TableFunction>>,
    /// Imported function signatures and results.
    pub imports: Vec<ImportedFunction>,
    /// Declared maximum size, if any.
    pub maximum: Option<u32>,
    /// Mutation generation, used to validate cached indirect calls.
    pub generation: u64,
    /// Passive element segments; `None` after `elem.drop`.
    pub elements: Vec<Option<Vec<Option<TableFunction>>>>,
}

/// One explicit imported global.
#[derive(Clone, Debug)]
pub struct HostGlobal {
    /// Declared value type.
    pub ty: ValType,
    /// Declared mutability.
    pub mutable: bool,
    /// Shared cell.
    pub cell: Rc<Cell<u64>>,
}

impl HostGlobal {
    /// Creates a host global cell.
    #[must_use]
    pub fn new(ty: ValType, mutable: bool, value: u64) -> Self {
        Self {
            ty,
            mutable,
            cell: Rc::new(Cell::new(value)),
        }
    }
}

/// Explicit host imports for a persistent instance.
#[derive(Clone, Debug, Default)]
pub struct HostImports {
    /// Imported functions in module order.
    pub functions: Vec<ImportedFunction>,
    /// Imported globals in module order.
    pub globals: Vec<HostGlobal>,
    /// Imported function table, if the module imports one.
    pub table: Option<Rc<RefCell<IndirectTable>>>,
}

/// Resource limits for a persistent instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceLimits {
    /// Maximum linear-memory capacity in bytes.
    pub memory_bytes: usize,
    /// Step budget for the start function.
    pub start_step_limit: usize,
}

impl Default for InstanceLimits {
    fn default() -> Self {
        Self {
            memory_bytes: 1 << 20,
            start_step_limit: 1_000_000,
        }
    }
}

/// Why an instance could not be created or started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstantiateError {
    /// Linking or start execution failed.
    Emu(EmuError),
    /// The host did not provide an imported function.
    MissingFunction { index: usize },
    /// The host did not provide an imported global.
    MissingGlobal { index: usize },
    /// An imported global's type or mutability does not match the module.
    GlobalType { index: usize },
    /// The module imports a table but no host table was supplied.
    MissingTable,
    /// The host table does not satisfy the declared limits.
    IncompatibleTable,
    /// The start function trapped or exceeded its budget.
    Start(EmuError),
    /// The requested memory capacity is below the module minimum.
    MemoryLimit { required: usize, limit: usize },
}

impl From<EmuError> for InstantiateError {
    fn from(error: EmuError) -> Self {
        Self::Emu(error)
    }
}

/// A persistent module instance with repeat calls and retained side effects.
pub struct Instance {
    plan: ModulePlan,
    memory: Vec<u8>,
    memory_len: usize,
    globals: Vec<Rc<Cell<u64>>>,
    table: Rc<RefCell<IndirectTable>>,
    start_ran: bool,
}

/// One validated indirect-call cache entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TableCacheEntry {
    generation: u64,
    index: u32,
    target: Option<TableFunction>,
}

/// One active Wasm call edge, for a trap report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallFrame {
    /// Callee defined-function index.
    pub callee: u32,
    /// Byte offset of the `bl` in the caller.
    pub pc: usize,
    /// Wasm offset of the `call` in the caller.
    pub wasm_offset: usize,
    /// Fuel consumed before the call.
    pub fuel: usize,
    /// Stack pointer at the call, which is the callee's frame top.
    pub caller_sp: u64,
    /// Original caller operands at the call, bottom to top.
    pub operands: Vec<(ValType, i64)>,
}

/// One reconstructed Wasm frame at a trap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredFrame {
    /// Defined-function index.
    pub function: u32,
    /// Wasm offset of the trap or the call that entered the next frame.
    pub wasm_pc: usize,
    /// Parameter values, in order.
    pub params: Vec<i64>,
    /// All local values, parameters first.
    pub locals: Vec<i64>,
    /// Types of [`Self::locals`].
    pub local_types: Vec<ValType>,
    /// Pre-call operands for a caller frame, or pre-instruction operands for
    /// the innermost frame.
    pub operands: Vec<(ValType, i64)>,
}

/// Why a checked OSR region was left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OsrExitReason {
    /// The step budget ran out.
    StepLimit,
    /// The call-depth or stack bound was reached.
    StackLimit,
    /// A Wasm trap.
    Trap(TrapKind),
    /// `memory.grow` could not extend the bounded memory.
    GrowthFailure,
    /// An indirect call is outside the checked subset.
    IndirectCall,
    /// The loop completed normally.
    LoopExit,
}

/// A checked OSR entry snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsrEntry {
    /// Loop header byte offset.
    pub loop_offset: usize,
    /// Wasm offset of the loop.
    pub wasm_offset: usize,
    /// Fuel at entry.
    pub fuel: usize,
    /// Reconstructed loop-header state.
    pub recovered: RecoveredState,
}

/// A checked OSR exit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OsrExit {
    /// Why the OSR region was left.
    pub reason: OsrExitReason,
    /// Loop header byte offset.
    pub loop_offset: usize,
    /// Wasm offset of the exit point.
    pub wasm_offset: usize,
    /// Fuel at exit.
    pub fuel: usize,
    /// Reconstructed state at the exit point.
    pub recovered: RecoveredState,
}

/// Dispatch counters for one bounded run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DispatchCounts {
    /// Machine instructions executed.
    pub instructions: usize,
    /// Direct calls executed.
    pub calls: usize,
    /// Taken branches.
    pub branches: usize,
    /// Branches to a loop header.
    pub loop_backedges: usize,
    /// OSR entries.
    pub osr_entries: usize,
    /// OSR exits.
    pub osr_exits: usize,
}

/// Reconstructed pre-instruction state at a trap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveredState {
    /// Frames from outermost to innermost.
    pub frames: Vec<RecoveredFrame>,
    /// Innermost pre-instruction operand stack, bottom to top.
    pub operands: Vec<(ValType, i64)>,
    /// Number of top operands consumed by the trapping instruction.
    pub consumed: u32,
}

/// Why a bounded host import call failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostCallFailureKind {
    /// No host import exists at the recorded index.
    Missing,
    /// The host import signature does not match the call site.
    Signature,
    /// The host provided the wrong number of result values.
    ResultCount,
}

/// Why emulation stopped without a normal return.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmuError {
    /// An instruction word is outside the modeled subset.
    Unsupported { pc: usize, word: u32 },
    /// A load or store left its region.
    OutOfBounds { pc: usize, address: u64, size: u64 },
    /// A division by zero reached the divider (the guard failed).
    DivisionByZero { pc: usize },
    /// The step limit was reached.
    StepLimit {
        pc: usize,
        wasm_offset: usize,
        function: u32,
    },
    /// The frame does not fit the bounded stack.
    StackTooLarge,
    /// `brk` with a matching trap site.
    Trap {
        pc: usize,
        wasm_offset: usize,
        kind: TrapKind,
        call_stack: Vec<CallFrame>,
        /// Instructions executed before the trap.
        fuel: usize,
        /// Reconstructed Wasm frames and operands at the trap.
        recovered: RecoveredState,
    },
    /// `brk` without a matching site.
    UnknownTrap {
        pc: usize,
        wasm_offset: usize,
        fuel: usize,
    },
    /// A call site has no callee in the supplied function list.
    MissingCallee { pc: usize, callee: usize },
    /// A call site's recorded signature does not match the callee.
    CallSignature { pc: usize },
    /// Recursive calls exceeded the model's depth bound.
    CallDepth {
        pc: usize,
        wasm_offset: usize,
        function: u32,
        recovered: RecoveredState,
    },
    /// The persistent global state does not match the module.
    GlobalState { expected: usize, found: usize },
    /// An entry argument count does not match the function signature.
    ArgumentCount { expected: usize, found: usize },
    /// An entry argument does not fit its declared type.
    ArgumentType {
        index: usize,
        expected: ValType,
        value: i64,
    },
    /// A bounded host import call failed before any effect.
    HostCallFailure {
        pc: usize,
        wasm_offset: usize,
        kind: HostCallFailureKind,
        recovered: RecoveredState,
    },
    /// The requested export is not a function export.
    MissingExport,
    /// A checked OSR region was left for a non-normal reason.
    OsrExit(OsrExit),
}

/// A normal return: the value in `x0` and the number of instructions run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emulation {
    /// `x0` at `ret`.
    pub value: u64,
    /// Instructions executed, including the prologue and epilogue.
    pub steps: usize,
    /// Direct calls executed.
    pub calls: usize,
    /// `d0` at `ret`, for f32/f64 results.
    pub fp_value: u64,
    /// All results, in declaration order.
    pub results: Vec<(ValType, i64)>,
    /// Linear-memory length at return, in bytes.
    pub memory_len: usize,
    /// Function-table length at return.
    pub table_len: u32,
    /// Function-table mutation generation at return.
    pub table_generation: u64,
    /// Entry-function code size, in AArch64 words.
    pub code_size: usize,
    /// Dispatch counters.
    pub dispatch: DispatchCounts,
    /// Last checked OSR entry, if any.
    pub last_osr_entry: Option<OsrEntry>,
    /// Last checked OSR exit, if any.
    pub last_osr_exit: Option<OsrExit>,
}

fn table_entry(entry: TableEntry) -> TableFunction {
    match entry {
        TableEntry::Defined(function) => TableFunction::Defined(function),
        TableEntry::Imported(function) => TableFunction::Imported(function),
    }
}

pub(crate) fn table_from_plan(plan: Option<&TablePlan>) -> IndirectTable {
    let mut table = IndirectTable::default();
    let Some(plan) = plan else {
        return table;
    };
    table.maximum = plan.maximum;
    table.entries = if plan.imported {
        vec![None; plan.initial as usize]
    } else {
        plan.entries
            .iter()
            .map(|entry| entry.map(table_entry))
            .collect()
    };
    if plan.imported {
        for segment in &plan.active {
            let start = segment.offset as usize;
            let end = start.saturating_add(segment.items.len());
            if end <= table.entries.len() {
                for (slot, item) in table.entries[start..end]
                    .iter_mut()
                    .zip(segment.items.iter())
                {
                    *slot = item.map(table_entry);
                }
            }
        }
    }
    table.elements = plan
        .passive
        .iter()
        .map(|segment| {
            segment
                .as_ref()
                .map(|items| items.iter().map(|item| item.map(table_entry)).collect())
        })
        .collect();
    table
}

/// Executes `lowered` with `args` (parameters after the memory base/length) and
/// a linear-memory image. Stores are written back to `linear`.
pub fn run(
    lowered: &LoweredFunction,
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_with_callees(lowered, &[], linear, args, step_limit)
}

/// Like [`run`], but resolves direct calls against `callees` (indexed by the
/// module's defined-function index).
pub fn run_with_callees(
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_with_callees_memory(lowered, callees, linear, linear.len(), args, step_limit)
}

/// Like [`run_with_callees`], but the caller supplies the initial linear-memory
/// length and the slice is treated as the maximum capacity. `memory.grow` may
/// extend the length up to the slice capacity; [`Emulation::memory_len`]
/// reports the final length.
pub fn run_with_callees_memory(
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let table = table_from_plan(lowered.table.as_ref());
    run_with_callees_memory_table(
        lowered,
        callees,
        &table,
        linear,
        initial_len,
        args,
        step_limit,
    )
}

/// Like [`run_with_callees_memory`], with a caller-provided indirect table.
pub fn run_with_callees_memory_table(
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    table: &IndirectTable,
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let mut table = table.clone();
    let mut globals = initial_globals(lowered);
    let mut final_len = initial_len;
    run_with_callees_memory_indexed(
        0,
        lowered,
        callees,
        &mut table,
        linear,
        &mut globals,
        initial_len,
        &mut final_len,
        args,
        step_limit,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_with_callees_memory_indexed(
    entry_index: u32,
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    table: &mut IndirectTable,
    linear: &mut [u8],
    globals: &mut [u64],
    initial_len: usize,
    final_len: &mut usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    check_arguments(lowered, args)?;
    if globals.len() != lowered.globals.len() {
        return Err(EmuError::GlobalState {
            expected: lowered.globals.len(),
            found: globals.len(),
        });
    }
    if initial_len > linear.len() {
        return Err(EmuError::OutOfBounds {
            pc: 0,
            address: initial_len as u64,
            size: 0,
        });
    }
    let max_linear_len = linear.len() as u64;
    let frame = lowered.layout.bytes as usize;
    let stack_bytes = frame
        .checked_add(4096)
        .ok_or(EmuError::StackTooLarge)?
        .max(MIN_STACK_BYTES)
        .next_multiple_of(16);
    if stack_bytes > MAX_STACK_BYTES {
        return Err(EmuError::StackTooLarge);
    }
    let state_bytes = lowered
        .globals
        .len()
        .checked_mul(8)
        .ok_or(EmuError::StackTooLarge)?
        .next_multiple_of(16);
    let linear_base = (stack_bytes + state_bytes) as u64;
    let state_base = stack_bytes as u64;
    let mut linear_len = initial_len as u64;
    let mut memory = vec![0u8; stack_bytes + state_bytes + linear.len()];
    memory[stack_bytes + state_bytes..][..initial_len].copy_from_slice(&linear[..initial_len]);
    for (index, &bits) in globals.iter().enumerate() {
        let offset = stack_bytes + index * 8;
        memory[offset..offset + 8].copy_from_slice(&bits.to_le_bytes());
    }

    let mut x = [0u64; 31];
    let mut fp = [0u64; 32];
    let mut sp = state_base;
    let mut nzcv = 0u8;
    x[0] = linear_base;
    x[1] = linear_len;
    x[24] = state_base;
    let mut integer_params = 0usize;
    let mut float_params = 0usize;
    for (&arg, &ty) in args.iter().zip(lowered.params.iter()) {
        match ty {
            ValType::I32 => {
                x[2 + integer_params] = u64::from(arg as u32);
                integer_params += 1;
            }
            ValType::I64 => {
                x[2 + integer_params] = arg as u64;
                integer_params += 1;
            }
            ValType::F32 | ValType::F64 => {
                fp[float_params] = arg as u64;
                float_params += 1;
            }
            _ => {}
        }
    }

    let mut steps = 0usize;
    let mut calls = 0usize;
    let mut dispatch = DispatchCounts::default();
    let mut last_osr_entry = None;
    let mut last_osr_exit = None;
    let mut call_stack = Vec::new();
    let mut table_cache = std::collections::BTreeMap::new();
    let outcome = execute_function(
        entry_index,
        lowered,
        entry_index,
        lowered,
        callees,
        table,
        &mut x,
        &mut fp,
        &mut sp,
        &mut nzcv,
        &mut memory,
        stack_bytes,
        linear_base,
        &mut linear_len,
        max_linear_len,
        step_limit,
        &mut steps,
        &mut calls,
        &mut dispatch,
        &mut last_osr_entry,
        &mut last_osr_exit,
        &mut call_stack,
        &mut table_cache,
        0,
    );
    for (index, global) in globals.iter_mut().enumerate() {
        let offset = stack_bytes + index * 8;
        *global = u64::from_le_bytes(
            memory[offset..offset + 8]
                .try_into()
                .expect("global slot is eight bytes"),
        );
    }
    *final_len = linear_len as usize;
    linear.copy_from_slice(&memory[linear_base as usize..]);
    outcome
}

fn initial_globals(lowered: &LoweredFunction) -> Vec<u64> {
    lowered
        .globals
        .iter()
        .map(|global| match global.init {
            ConstExpr::I32(value) => u64::from(value as u32),
            ConstExpr::I64(value) => value as u64,
            ConstExpr::F32(value) => u64::from(value),
            ConstExpr::F64(value) => value,
            _ => 0,
        })
        .collect()
}

/// Runs a function export from a module plan, checking the entry signature.
pub fn run_module(
    plan: &ModulePlan,
    export: &str,
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_module_memory(plan, export, linear, linear.len(), args, step_limit)
}

/// Like [`run_module`], but with an explicit initial linear-memory length.
pub fn run_module_memory(
    plan: &ModulePlan,
    export: &str,
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let index = plan.export_index(export).ok_or(EmuError::MissingExport)?;
    let function = plan.function(index).ok_or(EmuError::MissingExport)?;
    let mut table = table_from_plan(plan.table.as_ref());
    let mut globals = initial_globals(function);
    let mut final_len = initial_len;
    run_with_callees_memory_indexed(
        index,
        function,
        &plan.functions,
        &mut table,
        linear,
        &mut globals,
        initial_len,
        &mut final_len,
        args,
        step_limit,
    )
}

/// Like [`run_module_memory`], with a caller-provided indirect table.
pub fn run_module_memory_table(
    plan: &ModulePlan,
    export: &str,
    table: &IndirectTable,
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let mut table = table.clone();
    let index = plan.export_index(export).ok_or(EmuError::MissingExport)?;
    let function = plan.function(index).ok_or(EmuError::MissingExport)?;
    let mut globals = initial_globals(function);
    let mut final_len = initial_len;
    run_with_callees_memory_indexed(
        index,
        function,
        &plan.functions,
        &mut table,
        linear,
        &mut globals,
        initial_len,
        &mut final_len,
        args,
        step_limit,
    )
}

/// Runs a defined function from a module plan by index, checking its signature.
pub fn run_module_function(
    plan: &ModulePlan,
    index: u32,
    linear: &mut [u8],
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    run_module_function_memory(plan, index, linear, linear.len(), args, step_limit)
}

/// Like [`run_module_function`], but with an explicit initial memory length.
pub fn run_module_function_memory(
    plan: &ModulePlan,
    index: u32,
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let function = plan.function(index).ok_or(EmuError::MissingExport)?;
    let mut table = table_from_plan(plan.table.as_ref());
    let mut globals = initial_globals(function);
    let mut final_len = initial_len;
    run_with_callees_memory_indexed(
        index,
        function,
        &plan.functions,
        &mut table,
        linear,
        &mut globals,
        initial_len,
        &mut final_len,
        args,
        step_limit,
    )
}

/// Like [`run_module_memory`], with a caller-provided indirect table.
pub fn run_module_function_memory_table(
    plan: &ModulePlan,
    index: u32,
    table: &IndirectTable,
    linear: &mut [u8],
    initial_len: usize,
    args: &[i64],
    step_limit: usize,
) -> Result<Emulation, EmuError> {
    let function = plan.function(index).ok_or(EmuError::MissingExport)?;
    let mut table = table.clone();
    let mut globals = initial_globals(function);
    let mut final_len = initial_len;
    run_with_callees_memory_indexed(
        index,
        function,
        &plan.functions,
        &mut table,
        linear,
        &mut globals,
        initial_len,
        &mut final_len,
        args,
        step_limit,
    )
}

impl Instance {
    /// Creates an instance, applies active segments and runs the start
    /// function if the module has one.
    pub fn new(
        plan: ModulePlan,
        imports: HostImports,
        limits: InstanceLimits,
    ) -> Result<Self, InstantiateError> {
        let mut instance = Self::instantiate(plan, imports, limits)?;
        instance
            .start(limits.start_step_limit)
            .map_err(InstantiateError::Start)?;
        Ok(instance)
    }

    /// Creates an instance without running the start function.
    pub fn instantiate(
        plan: ModulePlan,
        imports: HostImports,
        limits: InstanceLimits,
    ) -> Result<Self, InstantiateError> {
        if imports.functions.len() < plan.imported_functions as usize {
            return Err(InstantiateError::MissingFunction {
                index: imports.functions.len(),
            });
        }
        let initial = plan
            .memory
            .map_or(0usize, |memory| memory.initial as usize * 65536);
        if initial > limits.memory_bytes {
            return Err(InstantiateError::MemoryLimit {
                required: initial,
                limit: limits.memory_bytes,
            });
        }
        let memory = vec![0u8; limits.memory_bytes.max(initial)];
        let mut globals = Vec::with_capacity(plan.globals.len());
        for (index, global) in plan.globals.iter().enumerate() {
            if global.imported {
                let host = imports
                    .globals
                    .get(index)
                    .ok_or(InstantiateError::MissingGlobal { index })?;
                if host.ty != global.ty || host.mutable != global.mutable {
                    return Err(InstantiateError::GlobalType { index });
                }
                globals.push(Rc::clone(&host.cell));
            } else {
                let bits = match global.init {
                    ConstExpr::I32(value) => u64::from(value as u32),
                    ConstExpr::I64(value) => value as u64,
                    ConstExpr::F32(value) => u64::from(value),
                    ConstExpr::F64(value) => value,
                    _ => 0,
                };
                globals.push(Rc::new(Cell::new(bits)));
            }
        }
        let table = if let Some(plan) = plan.table.as_ref() {
            if plan.imported {
                let host = imports
                    .table
                    .clone()
                    .ok_or(InstantiateError::MissingTable)?;
                let mut table = host.borrow_mut();
                if table.entries.len() < plan.initial as usize
                    || table.entries.len() > MAX_TABLE_ENTRIES as usize
                    || plan
                        .maximum
                        .is_some_and(|maximum| table.entries.len() > maximum as usize)
                {
                    return Err(InstantiateError::IncompatibleTable);
                }
                table.maximum = match (table.maximum, plan.maximum) {
                    (Some(left), Some(right)) => Some(left.min(right)),
                    (left, None) => left,
                    (None, right) => right,
                };
                if !table.imports.is_empty() && table.imports != imports.functions {
                    return Err(InstantiateError::IncompatibleTable);
                }
                table.imports = imports.functions.clone();
                for segment in &plan.active {
                    let start = segment.offset as usize;
                    let end = start
                        .checked_add(segment.items.len())
                        .ok_or(InstantiateError::IncompatibleTable)?;
                    let slots = table
                        .entries
                        .get_mut(start..end)
                        .ok_or(InstantiateError::IncompatibleTable)?;
                    for (slot, item) in slots.iter_mut().zip(segment.items.iter()) {
                        *slot = item.map(table_entry);
                    }
                }
                table.elements = passive_elements(plan);
                drop(table);
                host
            } else {
                let mut table = table_from_plan(Some(plan));
                table.imports = imports.functions.clone();
                Rc::new(RefCell::new(table))
            }
        } else {
            Rc::new(RefCell::new(IndirectTable {
                imports: imports.functions.clone(),
                ..Default::default()
            }))
        };
        Ok(Self {
            plan,
            memory,
            memory_len: initial,
            globals,
            table,
            start_ran: false,
        })
    }

    /// Runs the start function once, if present.
    pub fn start(&mut self, step_limit: usize) -> Result<(), EmuError> {
        if self.start_ran {
            return Ok(());
        }
        self.start_ran = true;
        if let Some(index) = self.plan.start {
            self.call_index(index, &[], step_limit)?;
        }
        Ok(())
    }

    /// Calls an exported function, retaining memory, global and table effects.
    pub fn call(
        &mut self,
        export: &str,
        args: &[i64],
        step_limit: usize,
    ) -> Result<Emulation, EmuError> {
        let index = self
            .plan
            .export_index(export)
            .ok_or(EmuError::MissingExport)?;
        self.call_index(index, args, step_limit)
    }

    /// Calls a defined function by index, retaining instance state.
    pub fn call_index(
        &mut self,
        index: u32,
        args: &[i64],
        step_limit: usize,
    ) -> Result<Emulation, EmuError> {
        let plan = &self.plan;
        let function = plan.function(index).ok_or(EmuError::MissingExport)?;
        let mut globals: Vec<u64> = self.globals.iter().map(|cell| cell.get()).collect();
        let mut final_len = self.memory_len;
        let mut table = self.table.borrow_mut();
        let outcome = run_with_callees_memory_indexed(
            index,
            function,
            &plan.functions,
            &mut table,
            &mut self.memory,
            &mut globals,
            self.memory_len,
            &mut final_len,
            args,
            step_limit,
        );
        for (cell, value) in self.globals.iter().zip(globals) {
            cell.set(value);
        }
        self.memory_len = final_len;
        outcome
    }

    /// Reads a scalar global by index.
    #[must_use]
    pub fn global(&self, index: usize) -> Option<u64> {
        self.globals.get(index).map(|cell| cell.get())
    }

    /// Function-table length.
    #[must_use]
    pub fn table_len(&self) -> u32 {
        self.table.borrow().entries.len() as u32
    }

    /// Function-table mutation generation.
    #[must_use]
    pub fn table_generation(&self) -> u64 {
        self.table.borrow().generation
    }

    /// Current linear-memory length.
    #[must_use]
    pub fn memory_len(&self) -> usize {
        self.memory_len
    }

    /// Mutable access to the instance's table.
    #[must_use]
    pub fn table(&self) -> Rc<RefCell<IndirectTable>> {
        Rc::clone(&self.table)
    }
}

fn passive_elements(plan: &TablePlan) -> Vec<Option<Vec<Option<TableFunction>>>> {
    plan.passive
        .iter()
        .map(|segment| {
            segment
                .as_ref()
                .map(|items| items.iter().map(|item| item.map(table_entry)).collect())
        })
        .collect()
}

fn check_arguments(function: &LoweredFunction, args: &[i64]) -> Result<(), EmuError> {
    if args.len() != function.params.len() {
        return Err(EmuError::ArgumentCount {
            expected: function.params.len(),
            found: args.len(),
        });
    }
    for (index, (&arg, &ty)) in args.iter().zip(function.params.iter()).enumerate() {
        match ty {
            ValType::I32 if arg < i64::from(i32::MIN) || arg > i64::from(i32::MAX) => {
                return Err(EmuError::ArgumentType {
                    index,
                    expected: ty,
                    value: arg,
                });
            }
            ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64 => {}
            _ => {
                return Err(EmuError::ArgumentType {
                    index,
                    expected: ty,
                    value: arg,
                });
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute_function(
    entry_index: u32,
    entry: &LoweredFunction,
    function_index: u32,
    lowered: &LoweredFunction,
    callees: &[LoweredFunction],
    table: &mut IndirectTable,
    x: &mut [u64; 31],
    fp: &mut [u64; 32],
    sp: &mut u64,
    nzcv: &mut u8,
    memory: &mut [u8],
    stack_bytes: usize,
    linear_base: u64,
    linear_len: &mut u64,
    max_linear_len: u64,
    step_limit: usize,
    steps: &mut usize,
    calls: &mut usize,
    dispatch: &mut DispatchCounts,
    last_osr_entry: &mut Option<OsrEntry>,
    last_osr_exit: &mut Option<OsrExit>,
    call_stack: &mut Vec<CallFrame>,
    table_cache: &mut std::collections::BTreeMap<(u32, usize), TableCacheEntry>,
    depth: usize,
) -> Result<Emulation, EmuError> {
    let mut pc = 0usize;
    let mut loop_counts: std::collections::BTreeMap<usize, u32> = std::collections::BTreeMap::new();
    let mut osr_stack: Vec<OsrState> = Vec::new();
    let mut boundary_state: Option<(usize, RecoveredState)> = None;
    loop {
        if !osr_stack.is_empty()
            && let Some(index) = lowered.code_offsets.iter().position(|&offset| offset == pc)
            && let Some(map) = lowered.instruction_maps.get(index)
        {
            let wasm_offset = lowered
                .instructions
                .get(index)
                .map_or(0, |instr| instr.wasm_offset);
            boundary_state = Some((
                pc,
                recover_with_map(
                    lowered,
                    function_index,
                    entry,
                    entry_index,
                    callees,
                    call_stack,
                    x,
                    fp,
                    *sp,
                    memory,
                    linear_base,
                    map,
                    wasm_offset,
                ),
            ));
        }
        if *steps >= step_limit {
            if let Some(state) = osr_stack.last() {
                let recovered = boundary_state
                    .as_ref()
                    .map(|(_, state)| state.clone())
                    .unwrap_or_else(|| {
                        let wasm_offset = lowered
                            .wasm_offset_at(pc)
                            .unwrap_or(state.loop_site.wasm_offset);
                        recover_without_operands(
                            function_index,
                            entry,
                            entry_index,
                            callees,
                            call_stack,
                            memory,
                            linear_base,
                            wasm_offset,
                        )
                    });
                let wasm_offset = recovered
                    .frames
                    .last()
                    .map_or(state.loop_site.wasm_offset, |frame| frame.wasm_pc);
                let exit = OsrExit {
                    reason: OsrExitReason::StepLimit,
                    loop_offset: state.loop_site.offset,
                    wasm_offset,
                    fuel: *steps,
                    recovered,
                };
                *last_osr_exit = Some(exit.clone());
                return Err(EmuError::OsrExit(exit));
            }
            return Err(EmuError::StepLimit {
                pc,
                wasm_offset: lowered.wasm_offset_at(pc).unwrap_or(0),
                function: function_index,
            });
        }
        while let Some(state) = osr_stack.last() {
            if state.loop_site.end_offset == usize::MAX
                || (pc >= state.loop_site.offset && pc < state.loop_site.end_offset)
            {
                break;
            }
            let state = osr_stack.pop().expect("checked above");
            dispatch.osr_exits += 1;
            let wasm_offset = lowered
                .wasm_offset_at(pc)
                .unwrap_or(state.loop_site.wasm_offset);
            let recovered = if pc == state.loop_site.end_offset {
                recover_with_map(
                    lowered,
                    function_index,
                    entry,
                    entry_index,
                    callees,
                    call_stack,
                    x,
                    fp,
                    *sp,
                    memory,
                    linear_base,
                    &state.loop_site.exit_stack_map,
                    wasm_offset,
                )
            } else {
                recover_without_operands(
                    function_index,
                    entry,
                    entry_index,
                    callees,
                    call_stack,
                    memory,
                    linear_base,
                    wasm_offset,
                )
            };
            *last_osr_exit = Some(OsrExit {
                reason: OsrExitReason::LoopExit,
                loop_offset: state.loop_site.offset,
                wasm_offset,
                fuel: *steps,
                recovered,
            });
        }
        *steps += 1;
        let Some(word_bytes) = lowered.bytes.get(pc..pc + 4) else {
            return Err(EmuError::Unsupported { pc, word: 0 });
        };
        let word = u32::from_le_bytes([word_bytes[0], word_bytes[1], word_bytes[2], word_bytes[3]]);
        let step = match execute(
            word,
            pc,
            x,
            fp,
            sp,
            nzcv,
            memory,
            stack_bytes,
            linear_base,
            *linear_len,
            &lowered.traps,
            &lowered.calls,
            &lowered.call_indirects,
            &lowered.saturations,
            &lowered.tables,
            &lowered.growths,
            call_stack,
        ) {
            Ok(step) => step,
            Err(mut error) => {
                if let EmuError::Trap {
                    pc,
                    wasm_offset,
                    kind,
                    fuel,
                    recovered,
                    ..
                } = &mut error
                {
                    *fuel = *steps;
                    *recovered = recover_state(
                        *pc,
                        *wasm_offset,
                        *kind,
                        lowered,
                        function_index,
                        entry,
                        entry_index,
                        callees,
                        call_stack,
                        x,
                        fp,
                        *sp,
                        memory,
                        linear_base,
                    );
                } else if let EmuError::UnknownTrap { fuel, .. } = &mut error {
                    *fuel = *steps;
                }
                if let Some(state) = osr_stack.last() {
                    if let EmuError::Trap {
                        wasm_offset,
                        kind,
                        fuel,
                        recovered,
                        ..
                    } = &error
                    {
                        let exit = OsrExit {
                            reason: OsrExitReason::Trap(*kind),
                            loop_offset: state.loop_site.offset,
                            wasm_offset: *wasm_offset,
                            fuel: *fuel,
                            recovered: recovered.clone(),
                        };
                        *last_osr_exit = Some(exit.clone());
                        return Err(EmuError::OsrExit(exit));
                    }
                    if matches!(error, EmuError::StackTooLarge) {
                        let wasm_offset = lowered
                            .wasm_offset_at(pc)
                            .unwrap_or(state.loop_site.wasm_offset);
                        let recovered = recover_without_operands(
                            function_index,
                            entry,
                            entry_index,
                            callees,
                            call_stack,
                            memory,
                            linear_base,
                            wasm_offset,
                        );
                        let exit = OsrExit {
                            reason: OsrExitReason::StackLimit,
                            loop_offset: state.loop_site.offset,
                            wasm_offset,
                            fuel: *steps,
                            recovered,
                        };
                        *last_osr_exit = Some(exit.clone());
                        return Err(EmuError::OsrExit(exit));
                    }
                }
                return Err(error);
            }
        };
        match step {
            Step::Next => pc += 4,
            Step::Branch(offset) => {
                let next = pc as i64 + offset;
                if next < 0 || next as usize + 4 > lowered.bytes.len() || next % 4 != 0 {
                    return Err(EmuError::Unsupported { pc, word });
                }
                let next = next as usize;
                while let Some(state) = osr_stack.last() {
                    if next >= state.loop_site.offset && next < state.loop_site.end_offset {
                        break;
                    }
                    let state = osr_stack.pop().expect("checked above");
                    dispatch.osr_exits += 1;
                    let recovered = boundary_state
                        .as_ref()
                        .map(|(_, state)| state.clone())
                        .unwrap_or_else(|| {
                            recover_without_operands(
                                function_index,
                                entry,
                                entry_index,
                                callees,
                                call_stack,
                                memory,
                                linear_base,
                                lowered
                                    .wasm_offset_at(pc)
                                    .unwrap_or(state.loop_site.wasm_offset),
                            )
                        });
                    let wasm_offset = recovered
                        .frames
                        .last()
                        .map_or(state.loop_site.wasm_offset, |frame| frame.wasm_pc);
                    *last_osr_exit = Some(OsrExit {
                        reason: OsrExitReason::LoopExit,
                        loop_offset: state.loop_site.offset,
                        wasm_offset,
                        fuel: *steps,
                        recovered,
                    });
                }
                dispatch.branches += 1;
                if let Some(loop_site) = lowered.loops.iter().find(|site| site.offset == next) {
                    dispatch.loop_backedges += 1;
                    let count = loop_counts.entry(next).or_insert(0);
                    *count += 1;
                    if *count >= OSR_THRESHOLD
                        && !osr_stack.iter().any(|state| state.loop_site.offset == next)
                    {
                        let recovered = recover_with_map(
                            lowered,
                            function_index,
                            entry,
                            entry_index,
                            callees,
                            call_stack,
                            x,
                            fp,
                            *sp,
                            memory,
                            linear_base,
                            &loop_site.stack_map,
                            loop_site.wasm_offset,
                        );
                        if recovered.operands.len() == loop_site.base as usize {
                            *last_osr_entry = Some(OsrEntry {
                                loop_offset: loop_site.offset,
                                wasm_offset: loop_site.wasm_offset,
                                fuel: *steps,
                                recovered,
                            });
                            osr_stack.push(OsrState {
                                loop_site: loop_site.clone(),
                            });
                            dispatch.osr_entries += 1;
                        }
                    }
                }
                pc = next;
            }
            Step::Call { site } => {
                let call_site = lowered.calls.get(site).ok_or(EmuError::MissingCallee {
                    pc,
                    callee: usize::MAX,
                })?;
                let callee = call_site.callee as usize;
                let arguments = call_site.arguments;
                let wasm_offset = call_site.wasm_offset;
                if let Some(imported_index) = call_site.imported {
                    let kind = match table.imports.get(imported_index as usize) {
                        None => Some(HostCallFailureKind::Missing),
                        Some(imported)
                            if imported.params != call_site.params
                                || imported.results != call_site.results =>
                        {
                            Some(HostCallFailureKind::Signature)
                        }
                        Some(imported) => {
                            if write_host_results(imported, &call_site.results, x, fp) {
                                None
                            } else {
                                Some(HostCallFailureKind::ResultCount)
                            }
                        }
                    };
                    if let Some(kind) = kind {
                        let recovered = recover_with_map(
                            lowered,
                            function_index,
                            entry,
                            entry_index,
                            callees,
                            call_stack,
                            x,
                            fp,
                            *sp,
                            memory,
                            linear_base,
                            &call_site.stack_map,
                            wasm_offset,
                        );
                        return Err(EmuError::HostCallFailure {
                            pc,
                            wasm_offset,
                            kind,
                            recovered,
                        });
                    }
                    *calls += 1;
                    dispatch.calls += 1;
                    pc += 4;
                    continue;
                }
                if depth >= MAX_CALL_DEPTH {
                    if let Some(state) = osr_stack.last() {
                        let recovered = recover_without_operands(
                            function_index,
                            entry,
                            entry_index,
                            callees,
                            call_stack,
                            memory,
                            linear_base,
                            wasm_offset,
                        );
                        let exit = OsrExit {
                            reason: OsrExitReason::StackLimit,
                            loop_offset: state.loop_site.offset,
                            wasm_offset,
                            fuel: *steps,
                            recovered,
                        };
                        *last_osr_exit = Some(exit.clone());
                        return Err(EmuError::OsrExit(exit));
                    }
                    let index = lowered
                        .code_offsets
                        .iter()
                        .rposition(|&offset| offset <= pc)
                        .unwrap_or(0);
                    let recovered = lowered
                        .instruction_maps
                        .get(index)
                        .map(|map| {
                            recover_with_map(
                                lowered,
                                function_index,
                                entry,
                                entry_index,
                                callees,
                                call_stack,
                                x,
                                fp,
                                *sp,
                                memory,
                                linear_base,
                                map,
                                wasm_offset,
                            )
                        })
                        .unwrap_or_else(|| {
                            recover_without_operands(
                                function_index,
                                entry,
                                entry_index,
                                callees,
                                call_stack,
                                memory,
                                linear_base,
                                wasm_offset,
                            )
                        });
                    return Err(EmuError::CallDepth {
                        pc,
                        wasm_offset,
                        function: function_index,
                        recovered,
                    });
                }
                let callee_function = callees
                    .get(callee)
                    .ok_or(EmuError::MissingCallee { pc, callee })?;
                if callee_function.params.len() as u32 != arguments
                    || callee_function.results != call_site.results
                {
                    return Err(EmuError::CallSignature { pc });
                }
                *calls += 1;
                dispatch.calls += 1;
                let operands = lowered
                    .calls
                    .iter()
                    .find(|site| site.offset == pc)
                    .map_or_else(Vec::new, |site| {
                        snapshot_direct_operands(lowered, site, x, fp, *sp, memory)
                    });
                call_stack.push(CallFrame {
                    callee: callee as u32,
                    pc,
                    wasm_offset,
                    fuel: *steps,
                    caller_sp: *sp,
                    operands,
                });
                let outcome = execute_function(
                    entry_index,
                    entry,
                    callee as u32,
                    callee_function,
                    callees,
                    table,
                    x,
                    fp,
                    sp,
                    nzcv,
                    memory,
                    stack_bytes,
                    linear_base,
                    linear_len,
                    max_linear_len,
                    step_limit,
                    steps,
                    calls,
                    dispatch,
                    last_osr_entry,
                    last_osr_exit,
                    call_stack,
                    table_cache,
                    depth + 1,
                );
                if let Err(error) = outcome {
                    if let Some(state) = osr_stack.last() {
                        let innermost =
                            call_stack.last().map_or(function_index, |call| call.callee);
                        let inner_wasm = call_stack
                            .last()
                            .map_or(wasm_offset, |call| call.wasm_offset);
                        let exit = match error {
                            EmuError::Trap {
                                kind,
                                wasm_offset,
                                fuel,
                                recovered,
                                ..
                            } => OsrExit {
                                reason: OsrExitReason::Trap(kind),
                                loop_offset: state.loop_site.offset,
                                wasm_offset,
                                fuel,
                                recovered,
                            },
                            EmuError::StepLimit {
                                pc: callee_pc,
                                wasm_offset: callee_wasm,
                                function,
                            } => {
                                let callee = callees.get(function as usize);
                                let recovered = callee
                                    .and_then(|callee| {
                                        let index = callee
                                            .code_offsets
                                            .iter()
                                            .rposition(|&offset| offset <= callee_pc)?;
                                        let map = callee.instruction_maps.get(index)?;
                                        Some(recover_with_map(
                                            callee,
                                            function,
                                            entry,
                                            entry_index,
                                            callees,
                                            call_stack,
                                            x,
                                            fp,
                                            *sp,
                                            memory,
                                            linear_base,
                                            map,
                                            callee_wasm,
                                        ))
                                    })
                                    .unwrap_or_else(|| {
                                        recover_without_operands(
                                            function,
                                            entry,
                                            entry_index,
                                            callees,
                                            call_stack,
                                            memory,
                                            linear_base,
                                            callee_wasm,
                                        )
                                    });
                                OsrExit {
                                    reason: OsrExitReason::StepLimit,
                                    loop_offset: state.loop_site.offset,
                                    wasm_offset: callee_wasm,
                                    fuel: *steps,
                                    recovered,
                                }
                            }
                            EmuError::CallDepth {
                                wasm_offset,
                                recovered,
                                ..
                            } => OsrExit {
                                reason: OsrExitReason::StackLimit,
                                loop_offset: state.loop_site.offset,
                                wasm_offset,
                                fuel: *steps,
                                recovered,
                            },
                            EmuError::StackTooLarge => {
                                let recovered = boundary_state
                                    .as_ref()
                                    .map(|(_, state)| state.clone())
                                    .unwrap_or_else(|| {
                                        recover_without_operands(
                                            innermost,
                                            entry,
                                            entry_index,
                                            callees,
                                            call_stack,
                                            memory,
                                            linear_base,
                                            inner_wasm,
                                        )
                                    });
                                let wasm_offset = recovered
                                    .frames
                                    .last()
                                    .map_or(inner_wasm, |frame| frame.wasm_pc);
                                OsrExit {
                                    reason: OsrExitReason::StackLimit,
                                    loop_offset: state.loop_site.offset,
                                    wasm_offset,
                                    fuel: *steps,
                                    recovered,
                                }
                            }
                            EmuError::OsrExit(exit) => {
                                *last_osr_exit = Some(exit.clone());
                                return Err(EmuError::OsrExit(exit));
                            }
                            other => return Err(other),
                        };
                        *last_osr_exit = Some(exit.clone());
                        return Err(EmuError::OsrExit(exit));
                    }
                    return Err(error);
                }
                call_stack.pop();
                pc += 4;
            }
            Step::CallIndirect { site: site_index } => {
                let site = &lowered.call_indirects[site_index];
                let index = x[0] as u32 as usize;
                let key = (function_index, site_index);
                let target = if index >= table.entries.len() {
                    None
                } else if let Some(cached) = table_cache.get(&key).copied()
                    && cached.generation == table.generation
                    && cached.index == index as u32
                {
                    cached.target
                } else {
                    let target = table.entries[index];
                    table_cache.insert(
                        key,
                        TableCacheEntry {
                            generation: table.generation,
                            index: index as u32,
                            target,
                        },
                    );
                    target
                };
                let failure = if index >= table.entries.len() {
                    Some(TrapKind::OutOfBoundsCallIndirect)
                } else if let Some(target) = target {
                    match target {
                        TableFunction::Defined(callee) => {
                            let callee_function = callees.get(callee as usize);
                            if callee_function.is_none_or(|callee| {
                                callee.params != site.params || callee.results != site.results
                            }) {
                                Some(TrapKind::BadSignature)
                            } else {
                                None
                            }
                        }
                        TableFunction::Imported(import) => {
                            let imported = table.imports.get(import as usize);
                            if imported.is_none_or(|imported| {
                                imported.params != site.params || imported.results != site.results
                            }) {
                                Some(TrapKind::BadSignature)
                            } else {
                                None
                            }
                        }
                    }
                } else {
                    Some(TrapKind::BadSignature)
                };
                if let Some(kind) = failure {
                    let recovered = recover_call_indirect_state(
                        lowered,
                        function_index,
                        entry,
                        entry_index,
                        callees,
                        call_stack,
                        x,
                        fp,
                        *sp,
                        memory,
                        linear_base,
                        site,
                    );
                    if let Some(state) = osr_stack.last() {
                        let exit = OsrExit {
                            reason: OsrExitReason::Trap(kind),
                            loop_offset: state.loop_site.offset,
                            wasm_offset: site.wasm_offset,
                            fuel: *steps,
                            recovered,
                        };
                        *last_osr_exit = Some(exit.clone());
                        return Err(EmuError::OsrExit(exit));
                    }
                    return Err(EmuError::Trap {
                        pc,
                        wasm_offset: site.wasm_offset,
                        kind,
                        call_stack: call_stack.to_vec(),
                        fuel: *steps,
                        recovered,
                    });
                }
                match target.expect("checked above") {
                    TableFunction::Imported(import) => {
                        let imported = &table.imports[import as usize];
                        let kind =
                            if imported.params != site.params || imported.results != site.results {
                                Some(HostCallFailureKind::Signature)
                            } else if !write_host_results(imported, &site.results, x, fp) {
                                Some(HostCallFailureKind::ResultCount)
                            } else {
                                None
                            };
                        if let Some(kind) = kind {
                            let recovered = recover_with_map(
                                lowered,
                                function_index,
                                entry,
                                entry_index,
                                callees,
                                call_stack,
                                x,
                                fp,
                                *sp,
                                memory,
                                linear_base,
                                &site.stack_map,
                                site.wasm_offset,
                            );
                            return Err(EmuError::HostCallFailure {
                                pc,
                                wasm_offset: site.wasm_offset,
                                kind,
                                recovered,
                            });
                        }
                        *calls += 1;
                        dispatch.calls += 1;
                        pc += 4;
                    }
                    TableFunction::Defined(callee) => {
                        let callee_function = &callees[callee as usize];
                        *calls += 1;
                        dispatch.calls += 1;
                        let operands =
                            snapshot_indirect_operands(lowered, site, x, fp, *sp, memory);
                        call_stack.push(CallFrame {
                            callee,
                            pc,
                            wasm_offset: site.wasm_offset,
                            fuel: *steps,
                            caller_sp: *sp,
                            operands,
                        });
                        x[0] = x[1];
                        x[1] = x[2];
                        let mut integer = 0usize;
                        for &ty in &site.params {
                            if matches!(ty, ValType::I32 | ValType::I64) {
                                x[2 + integer] = x[3 + integer];
                                integer += 1;
                            }
                        }
                        let outcome = execute_function(
                            entry_index,
                            entry,
                            callee,
                            callee_function,
                            callees,
                            table,
                            x,
                            fp,
                            sp,
                            nzcv,
                            memory,
                            stack_bytes,
                            linear_base,
                            linear_len,
                            max_linear_len,
                            step_limit,
                            steps,
                            calls,
                            dispatch,
                            last_osr_entry,
                            last_osr_exit,
                            call_stack,
                            table_cache,
                            depth + 1,
                        );
                        if let Err(error) = outcome {
                            if let Some(state) = osr_stack.last() {
                                let innermost =
                                    call_stack.last().map_or(function_index, |call| call.callee);
                                let inner_wasm = call_stack
                                    .last()
                                    .map_or(site.wasm_offset, |call| call.wasm_offset);
                                let exit = match error {
                                    EmuError::Trap {
                                        kind,
                                        wasm_offset,
                                        fuel,
                                        recovered,
                                        ..
                                    } => OsrExit {
                                        reason: OsrExitReason::Trap(kind),
                                        loop_offset: state.loop_site.offset,
                                        wasm_offset,
                                        fuel,
                                        recovered,
                                    },
                                    EmuError::OsrExit(exit) => {
                                        *last_osr_exit = Some(exit.clone());
                                        return Err(EmuError::OsrExit(exit));
                                    }
                                    EmuError::CallDepth {
                                        wasm_offset,
                                        recovered,
                                        ..
                                    } => OsrExit {
                                        reason: OsrExitReason::StackLimit,
                                        loop_offset: state.loop_site.offset,
                                        wasm_offset,
                                        fuel: *steps,
                                        recovered,
                                    },
                                    EmuError::StepLimit {
                                        pc: callee_pc,
                                        wasm_offset: callee_wasm,
                                        function,
                                    } => {
                                        let callee = callees.get(function as usize);
                                        let recovered = callee
                                            .and_then(|callee| {
                                                let index = callee
                                                    .code_offsets
                                                    .iter()
                                                    .rposition(|&offset| offset <= callee_pc)?;
                                                let map = callee.instruction_maps.get(index)?;
                                                Some(recover_with_map(
                                                    callee,
                                                    function,
                                                    entry,
                                                    entry_index,
                                                    callees,
                                                    call_stack,
                                                    x,
                                                    fp,
                                                    *sp,
                                                    memory,
                                                    linear_base,
                                                    map,
                                                    callee_wasm,
                                                ))
                                            })
                                            .unwrap_or_else(|| {
                                                recover_without_operands(
                                                    function,
                                                    entry,
                                                    entry_index,
                                                    callees,
                                                    call_stack,
                                                    memory,
                                                    linear_base,
                                                    callee_wasm,
                                                )
                                            });
                                        OsrExit {
                                            reason: OsrExitReason::StepLimit,
                                            loop_offset: state.loop_site.offset,
                                            wasm_offset: callee_wasm,
                                            fuel: *steps,
                                            recovered,
                                        }
                                    }
                                    EmuError::StackTooLarge => {
                                        let recovered = boundary_state
                                            .as_ref()
                                            .map(|(_, state)| state.clone())
                                            .unwrap_or_else(|| {
                                                recover_without_operands(
                                                    innermost,
                                                    entry,
                                                    entry_index,
                                                    callees,
                                                    call_stack,
                                                    memory,
                                                    linear_base,
                                                    inner_wasm,
                                                )
                                            });
                                        let wasm_offset = recovered
                                            .frames
                                            .last()
                                            .map_or(inner_wasm, |frame| frame.wasm_pc);
                                        OsrExit {
                                            reason: OsrExitReason::StackLimit,
                                            loop_offset: state.loop_site.offset,
                                            wasm_offset,
                                            fuel: *steps,
                                            recovered,
                                        }
                                    }
                                    other => return Err(other),
                                };
                                *last_osr_exit = Some(exit.clone());
                                return Err(EmuError::OsrExit(exit));
                            }
                            return Err(error);
                        }
                        call_stack.pop();
                        pc += 4;
                    }
                }
            }
            Step::Table { site } => {
                let site = &lowered.tables[site];
                let index_address =
                    sp.saturating_add(u64::from(lowered.layout.stack_offset(site.index_slot)));
                let index = read_u64(memory, index_address).unwrap_or(0) as u32;
                let value_address =
                    sp.saturating_add(u64::from(lowered.layout.stack_offset(site.value_slot)));
                let raw_value = read_u64(memory, value_address).unwrap_or(0);
                let count_address =
                    sp.saturating_add(u64::from(lowered.layout.stack_offset(site.count_slot)));
                let count = read_u64(memory, count_address).unwrap_or(0) as u32;
                if matches!(site.op, TableOp::Fill | TableOp::Copy | TableOp::Init) {
                    let needed = count as usize;
                    if needed > step_limit.saturating_sub(*steps) {
                        return Err(EmuError::StepLimit {
                            pc,
                            wasm_offset: site.wasm_offset,
                            function: function_index,
                        });
                    }
                    *steps = steps.saturating_add(needed);
                }
                let out_of_bounds = || {
                    let recovered = recover_with_map(
                        lowered,
                        function_index,
                        entry,
                        entry_index,
                        callees,
                        call_stack,
                        x,
                        fp,
                        *sp,
                        memory,
                        linear_base,
                        &site.stack_map,
                        site.wasm_offset,
                    );
                    EmuError::Trap {
                        pc,
                        wasm_offset: site.wasm_offset,
                        kind: TrapKind::OutOfBoundsTable,
                        call_stack: call_stack.to_vec(),
                        fuel: *steps,
                        recovered,
                    }
                };
                match site.op {
                    TableOp::Get => {
                        let Some(entry) = table.entries.get(index as usize) else {
                            return Err(out_of_bounds());
                        };
                        x[0] = encode_table_ref(*entry);
                    }
                    TableOp::Set => {
                        if index as usize >= table.entries.len() {
                            return Err(out_of_bounds());
                        }
                        table.entries[index as usize] = decode_table_ref(raw_value);
                        table.generation = table.generation.wrapping_add(1);
                    }
                    TableOp::Size => {
                        x[0] = u64::from(table.entries.len() as u32);
                    }
                    TableOp::Grow => {
                        let delta = read_u64(memory, index_address).unwrap_or(0) as u32;
                        let maximum = table
                            .maximum
                            .map_or(MAX_TABLE_ENTRIES, |maximum| maximum.min(MAX_TABLE_ENTRIES));
                        let old_len = table.entries.len() as u32;
                        let Some(new_len) = old_len.checked_add(delta) else {
                            x[0] = u64::from(u32::MAX);
                            pc += 4;
                            continue;
                        };
                        let table_bytes = u64::from(new_len).saturating_mul(8);
                        if new_len > maximum
                            || table_bytes.saturating_add(*linear_len) > MAX_SHARED_BYTES
                        {
                            x[0] = u64::from(u32::MAX);
                            pc += 4;
                            continue;
                        }
                        let fill = decode_table_ref(raw_value);
                        if delta != 0 {
                            table.entries.resize(new_len as usize, fill);
                            table.generation = table.generation.wrapping_add(1);
                        }
                        x[0] = u64::from(old_len);
                    }
                    TableOp::Fill => {
                        let end = index.checked_add(count);
                        if end.is_none_or(|end| end as usize > table.entries.len()) {
                            return Err(out_of_bounds());
                        }
                        let fill = decode_table_ref(raw_value);
                        table.entries[index as usize..end.unwrap() as usize].fill(fill);
                        if count != 0 {
                            table.generation = table.generation.wrapping_add(1);
                        }
                    }
                    TableOp::Copy => {
                        let source = raw_value as u32;
                        let source_end = source.checked_add(count);
                        let destination_end = index.checked_add(count);
                        if source_end.is_none_or(|end| end as usize > table.entries.len())
                            || destination_end.is_none_or(|end| end as usize > table.entries.len())
                        {
                            return Err(out_of_bounds());
                        }
                        table.entries.copy_within(
                            source as usize..source_end.unwrap() as usize,
                            index as usize,
                        );
                        if count != 0 {
                            table.generation = table.generation.wrapping_add(1);
                        }
                    }
                    TableOp::Init => {
                        let source = raw_value as u32;
                        let source_end = source.checked_add(count);
                        let destination_end = index.checked_add(count);
                        let segment = table
                            .elements
                            .get(site.segment as usize)
                            .and_then(Option::as_ref);
                        let Some(segment) = segment else {
                            if count == 0 {
                                pc += 4;
                                continue;
                            }
                            return Err(out_of_bounds());
                        };
                        if source_end.is_none_or(|end| end as usize > segment.len())
                            || destination_end.is_none_or(|end| end as usize > table.entries.len())
                        {
                            return Err(out_of_bounds());
                        }
                        let items = segment[source as usize..source_end.unwrap() as usize].to_vec();
                        table.entries[index as usize..destination_end.unwrap() as usize]
                            .copy_from_slice(&items);
                        if count != 0 {
                            table.generation = table.generation.wrapping_add(1);
                        }
                    }
                    TableOp::Drop => {
                        if let Some(segment) = table.elements.get_mut(site.segment as usize) {
                            *segment = None;
                        }
                    }
                }
                pc += 4;
            }
            Step::Saturating { site } => {
                let site = &lowered.saturations[site];
                let address =
                    sp.saturating_add(u64::from(lowered.layout.stack_offset(site.source_slot)));
                let raw = read_u64(memory, address).ok_or(EmuError::OutOfBounds {
                    pc,
                    address,
                    size: 8,
                })?;
                let value = match site.op {
                    SaturatingOp::I32F32S => {
                        u64::from(trunc_sat_i32_s(f64::from(f32::from_bits(raw as u32))) as u32)
                    }
                    SaturatingOp::I32F32U => {
                        u64::from(trunc_sat_i32_u(f64::from(f32::from_bits(raw as u32))))
                    }
                    SaturatingOp::I32F64S => u64::from(trunc_sat_i32_s(f64::from_bits(raw)) as u32),
                    SaturatingOp::I32F64U => u64::from(trunc_sat_i32_u(f64::from_bits(raw))),
                    SaturatingOp::I64F32S => {
                        trunc_sat_i64_s(f64::from(f32::from_bits(raw as u32))) as u64
                    }
                    SaturatingOp::I64F32U => trunc_sat_i64_u(f64::from(f32::from_bits(raw as u32))),
                    SaturatingOp::I64F64S => trunc_sat_i64_s(f64::from_bits(raw)) as u64,
                    SaturatingOp::I64F64U => trunc_sat_i64_u(f64::from_bits(raw)),
                };
                x[0] = value;
                pc += 4;
            }
            Step::Grow => {
                let delta = x[0] as u32 as u64;
                let old_pages = *linear_len / 65536;
                let new_len = delta
                    .checked_mul(65536)
                    .and_then(|growth| linear_len.checked_add(growth));
                if let Some(new_len) = new_len
                    && new_len <= max_linear_len
                    && new_len / 65536 <= 65536
                {
                    *linear_len = new_len;
                    x[0] = old_pages;
                    x[1] = new_len;
                } else {
                    if let Some(state) = osr_stack.last() {
                        let site = lowered.growths.iter().find(|site| site.offset == pc);
                        let wasm_offset = site.map_or(0, |site| site.wasm_offset);
                        let recovered = if let Some(site) = site {
                            recover_with_map(
                                lowered,
                                function_index,
                                entry,
                                entry_index,
                                callees,
                                call_stack,
                                x,
                                fp,
                                *sp,
                                memory,
                                linear_base,
                                &site.stack_map,
                                wasm_offset,
                            )
                        } else {
                            recover_without_operands(
                                function_index,
                                entry,
                                entry_index,
                                callees,
                                call_stack,
                                memory,
                                linear_base,
                                wasm_offset,
                            )
                        };
                        let exit = OsrExit {
                            reason: OsrExitReason::GrowthFailure,
                            loop_offset: state.loop_site.offset,
                            wasm_offset,
                            fuel: *steps,
                            recovered,
                        };
                        *last_osr_exit = Some(exit.clone());
                        return Err(EmuError::OsrExit(exit));
                    }
                    x[0] = u64::from(u32::MAX);
                    x[1] = *linear_len;
                }
                pc += 4;
            }
            Step::Return => {
                let mut results = Vec::with_capacity(lowered.results.len());
                let mut integers = 0usize;
                let mut floats = 0usize;
                for &ty in &lowered.results {
                    let value = match ty {
                        ValType::I32 => {
                            let value = x[integers] as u32 as i32;
                            integers += 1;
                            i64::from(value)
                        }
                        ValType::I64 => {
                            let value = x[integers] as i64;
                            integers += 1;
                            value
                        }
                        ValType::F32 => {
                            let value = fp[floats] as u32;
                            floats += 1;
                            i64::from(value)
                        }
                        ValType::F64 => {
                            let value = fp[floats] as i64;
                            floats += 1;
                            value
                        }
                        _ => 0,
                    };
                    results.push((ty, value));
                }
                return Ok(Emulation {
                    value: x[0],
                    fp_value: fp[0],
                    results,
                    steps: *steps,
                    calls: *calls,
                    memory_len: *linear_len as usize,
                    table_len: table.entries.len() as u32,
                    table_generation: table.generation,
                    code_size: lowered.code_words(),
                    dispatch: DispatchCounts {
                        instructions: *steps,
                        ..*dispatch
                    },
                    last_osr_entry: last_osr_entry.clone(),
                    last_osr_exit: last_osr_exit.clone(),
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn recover_frames(
    function_index: u32,
    entry: &LoweredFunction,
    entry_index: u32,
    callees: &[LoweredFunction],
    call_stack: &[CallFrame],
    memory: &[u8],
    linear_base: u64,
    wasm_offset: usize,
) -> Vec<RecoveredFrame> {
    let mut active = Vec::with_capacity(call_stack.len() + 1);
    active.push((entry_index, linear_base));
    for call in call_stack {
        active.push((call.callee, call.caller_sp));
    }
    let innermost = active
        .iter()
        .rposition(|(function, _)| *function == function_index)
        .unwrap_or_else(|| active.len().saturating_sub(1));

    let mut frames = Vec::with_capacity(active.len());
    for (index, &(function, caller_sp)) in active.iter().enumerate() {
        let frame_lowered = if function == entry_index {
            entry
        } else if let Some(function) = callees.get(function as usize) {
            function
        } else {
            continue;
        };
        let frame_base = caller_sp.saturating_sub(u64::from(frame_lowered.layout.bytes));
        let locals = (0..frame_lowered.layout.locals)
            .map(|local| {
                read_u64(
                    memory,
                    frame_base + u64::from(frame_lowered.layout.local_offset(local)),
                )
                .unwrap_or(0) as i64
            })
            .collect::<Vec<_>>();
        let params = locals
            .iter()
            .take(frame_lowered.params.len())
            .copied()
            .collect();
        let wasm_pc = if index == innermost {
            wasm_offset
        } else {
            call_stack.get(index).map_or(0, |call| call.wasm_offset)
        };
        let operands = if index == innermost {
            Vec::new()
        } else {
            call_stack
                .get(index)
                .map_or_else(Vec::new, |call| call.operands.clone())
        };
        frames.push(RecoveredFrame {
            function,
            wasm_pc,
            params,
            locals,
            local_types: frame_lowered.local_types.clone(),
            operands,
        });
    }
    frames
}

fn recover_operands(
    current: &LoweredFunction,
    stack_map: &super::lower::StackMap,
    x: &[u64; 31],
    fp: &[u64; 32],
    sp: u64,
    memory: &[u8],
) -> Vec<(ValType, i64)> {
    let layout = current.layout;
    stack_map
        .operands
        .iter()
        .zip(stack_map.operand_types.iter())
        .map(|(&location, &ty)| {
            let value = match location {
                ValueLocation::Register(code) => x[code as usize],
                ValueLocation::Fpr(code) => fp[code as usize],
                ValueLocation::Slot(index) => {
                    read_u64(memory, sp + u64::from(layout.stack_offset(index))).unwrap_or(0)
                }
                ValueLocation::Join(index) => {
                    read_u64(memory, sp + u64::from(layout.join_offset(index))).unwrap_or(0)
                }
                ValueLocation::Local(index) => {
                    read_u64(memory, sp + u64::from(layout.local_offset(index))).unwrap_or(0)
                }
            };
            let value = match ty {
                ValType::F32 => i64::from(value as u32),
                _ => value as i64,
            };
            (ty, value)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn recover_with_map(
    current: &LoweredFunction,
    function_index: u32,
    entry: &LoweredFunction,
    entry_index: u32,
    callees: &[LoweredFunction],
    call_stack: &[CallFrame],
    x: &[u64; 31],
    fp: &[u64; 32],
    sp: u64,
    memory: &[u8],
    linear_base: u64,
    stack_map: &super::lower::StackMap,
    wasm_offset: usize,
) -> RecoveredState {
    let frames = recover_frames(
        function_index,
        entry,
        entry_index,
        callees,
        call_stack,
        memory,
        linear_base,
        wasm_offset,
    );
    let operands = recover_operands(current, stack_map, x, fp, sp, memory);
    let mut frames = frames;
    if let Some(frame) = frames.last_mut() {
        frame.operands = operands.clone();
    }
    RecoveredState {
        frames,
        operands,
        consumed: stack_map.consumed,
    }
}

fn snapshot_direct_operands(
    current: &LoweredFunction,
    site: &CallSite,
    x: &[u64; 31],
    fp: &[u64; 32],
    sp: u64,
    memory: &[u8],
) -> Vec<(ValType, i64)> {
    let mut operands = recover_operands(current, &site.live_stack_map, x, fp, sp, memory);
    let start = site
        .stack_map
        .operand_types
        .len()
        .saturating_sub(site.arguments as usize);
    let mut integer = 0usize;
    let mut float = 0usize;
    for &ty in &site.stack_map.operand_types[start..] {
        match ty {
            ValType::I32 => {
                operands.push((ty, x[2 + integer] as u32 as i32 as i64));
                integer += 1;
            }
            ValType::I64 => {
                operands.push((ty, x[2 + integer] as i64));
                integer += 1;
            }
            ValType::F32 => {
                operands.push((ty, fp[float] as u32 as i64));
                float += 1;
            }
            ValType::F64 => {
                operands.push((ty, fp[float] as i64));
                float += 1;
            }
            _ => {}
        }
    }
    operands
}

fn snapshot_indirect_operands(
    current: &LoweredFunction,
    site: &CallIndirectSite,
    x: &[u64; 31],
    fp: &[u64; 32],
    sp: u64,
    memory: &[u8],
) -> Vec<(ValType, i64)> {
    let mut operands = recover_operands(current, &site.live_stack_map, x, fp, sp, memory);
    let mut integer = 0usize;
    let mut float = 0usize;
    for &ty in &site.params {
        match ty {
            ValType::I32 => {
                operands.push((ty, x[3 + integer] as u32 as i32 as i64));
                integer += 1;
            }
            ValType::I64 => {
                operands.push((ty, x[3 + integer] as i64));
                integer += 1;
            }
            ValType::F32 => {
                operands.push((ty, fp[float] as u32 as i64));
                float += 1;
            }
            ValType::F64 => {
                operands.push((ty, fp[float] as i64));
                float += 1;
            }
            _ => {}
        }
    }
    operands.push((ValType::I32, x[0] as u32 as i64));
    operands
}

#[allow(clippy::too_many_arguments)]
fn recover_call_indirect_state(
    current: &LoweredFunction,
    function_index: u32,
    entry: &LoweredFunction,
    entry_index: u32,
    callees: &[LoweredFunction],
    call_stack: &[CallFrame],
    x: &[u64; 31],
    fp: &[u64; 32],
    sp: u64,
    memory: &[u8],
    linear_base: u64,
    site: &CallIndirectSite,
) -> RecoveredState {
    let frames = recover_frames(
        function_index,
        entry,
        entry_index,
        callees,
        call_stack,
        memory,
        linear_base,
        site.wasm_offset,
    );
    let mut operands = recover_operands(current, &site.live_stack_map, x, fp, sp, memory);
    for (index, &ty) in site.params.iter().enumerate() {
        operands.push((ty, x[3 + index] as i64));
    }
    operands.push((ValType::I32, x[0] as u32 as i64));
    let mut frames = frames;
    if let Some(frame) = frames.last_mut() {
        frame.operands = operands.clone();
    }
    RecoveredState {
        frames,
        operands,
        consumed: site.arguments + 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn recover_without_operands(
    function_index: u32,
    entry: &LoweredFunction,
    entry_index: u32,
    callees: &[LoweredFunction],
    call_stack: &[CallFrame],
    memory: &[u8],
    linear_base: u64,
    wasm_offset: usize,
) -> RecoveredState {
    RecoveredState {
        frames: recover_frames(
            function_index,
            entry,
            entry_index,
            callees,
            call_stack,
            memory,
            linear_base,
            wasm_offset,
        ),
        operands: Vec::new(),
        consumed: 0,
    }
}

#[allow(clippy::too_many_arguments)]
fn recover_state(
    pc: usize,
    wasm_offset: usize,
    kind: TrapKind,
    current: &LoweredFunction,
    function_index: u32,
    entry: &LoweredFunction,
    entry_index: u32,
    callees: &[LoweredFunction],
    call_stack: &[CallFrame],
    x: &[u64; 31],
    fp: &[u64; 32],
    sp: u64,
    memory: &[u8],
    linear_base: u64,
) -> RecoveredState {
    let frames = recover_frames(
        function_index,
        entry,
        entry_index,
        callees,
        call_stack,
        memory,
        linear_base,
        wasm_offset,
    );
    let exit = current
        .exits
        .iter()
        .find(|exit| exit.offset == pc && exit.kind == ExitKind::Trap(kind));
    let (operands, consumed) = if let Some(exit) = exit {
        (
            recover_operands(current, &exit.stack_map, x, fp, sp, memory),
            exit.stack_map.consumed,
        )
    } else {
        (Vec::new(), 0)
    };
    let mut frames = frames;
    if let Some(frame) = frames.last_mut() {
        frame.operands = operands.clone();
    }
    RecoveredState {
        frames,
        operands,
        consumed,
    }
}

fn read_u64(memory: &[u8], offset: u64) -> Option<u64> {
    let start = usize::try_from(offset).ok()?;
    let bytes = memory.get(start..start.checked_add(8)?)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

struct OsrState {
    loop_site: super::lower::LoopSite,
}

enum Step {
    Next,
    Branch(i64),
    Call { site: usize },
    CallIndirect { site: usize },
    Saturating { site: usize },
    Table { site: usize },
    Grow,
    Return,
}

#[allow(clippy::too_many_arguments)]
fn execute(
    word: u32,
    pc: usize,
    x: &mut [u64; 31],
    fp: &mut [u64; 32],
    sp: &mut u64,
    nzcv: &mut u8,
    memory: &mut [u8],
    stack_bytes: usize,
    linear_base: u64,
    linear_len: u64,
    traps: &[TrapSite],
    calls: &[CallSite],
    call_indirects: &[CallIndirectSite],
    saturations: &[SaturatingSite],
    tables: &[TableSite],
    growths: &[GrowthSite],
    call_stack: &[CallFrame],
) -> Result<Step, EmuError> {
    if word == 0xd503_201f {
        return Ok(Step::Next); // nop
    }
    // ret
    if word & 0xffff_fc1f == 0xd65f_0000 {
        return Ok(Step::Return);
    }
    // brk
    if word & 0xffe0_001f == 0xd420_0000 {
        return match traps.iter().find(|site| site.offset == pc) {
            Some(site) => Err(EmuError::Trap {
                pc,
                wasm_offset: site.wasm_offset,
                kind: site.kind,
                call_stack: call_stack.to_vec(),
                fuel: 0,
                recovered: RecoveredState {
                    frames: Vec::new(),
                    operands: Vec::new(),
                    consumed: 0,
                },
            }),
            None => Err(EmuError::UnknownTrap {
                pc,
                wasm_offset: usize::MAX,
                fuel: 0,
            }),
        };
    }
    // b / bl
    if word & 0x7c00_0000 == 0x1400_0000 {
        if word & 0x8000_0000 != 0 {
            if let Some(site) = call_indirects.iter().position(|site| site.offset == pc) {
                return Ok(Step::CallIndirect { site });
            }
            if growths.iter().any(|site| site.offset == pc) {
                return Ok(Step::Grow);
            }
            if let Some(site) = saturations.iter().position(|site| site.offset == pc) {
                return Ok(Step::Saturating { site });
            }
            if let Some(site) = tables.iter().position(|site| site.offset == pc) {
                return Ok(Step::Table { site });
            }
            if let Some(site) = calls.iter().position(|site| site.offset == pc) {
                return Ok(Step::Call { site });
            }
            return Err(EmuError::Unsupported { pc, word }); // unrecorded bl
        }
        let offset = sign_extend(word & 0x03ff_ffff, 26) << 2;
        return Ok(Step::Branch(offset));
    }
    // cbz / cbnz
    if word & 0x7e00_0000 == 0x3400_0000 {
        let size = word >> 31;
        let nonzero = (word >> 24) & 1 == 1;
        let rt = word & 0x1f;
        let value = read_reg(x, *sp, rt, false);
        let zero = if size == 1 {
            value == 0
        } else {
            value as u32 == 0
        };
        let take = if nonzero { !zero } else { zero };
        if take {
            let offset = sign_extend((word >> 5) & 0x7ffff, 19) << 2;
            return Ok(Step::Branch(offset));
        }
        return Ok(Step::Next);
    }
    // b.cond
    if word & 0xff00_0000 == 0x5400_0000 {
        let offset = sign_extend((word >> 5) & 0x7ffff, 19) << 2;
        if condition(*nzcv, (word & 0xf) as u8) {
            return Ok(Step::Branch(offset));
        }
        return Ok(Step::Next);
    }
    if let Some(step) = execute_fp(word, x, fp, nzcv) {
        return Ok(step);
    }
    // add/sub immediate
    if word & 0x1f00_0000 == 0x1100_0000 {
        let sf = word >> 31;
        let sub = word >> 30 & 1 == 1;
        let set_flags = word >> 29 & 1 == 1;
        let shift = word >> 22 & 1;
        let imm = (word >> 10) & 0xfff;
        let imm = if shift == 1 { imm << 12 } else { imm };
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let operand = read_reg(x, *sp, rn, !set_flags);
        let (result, flags) = if sub {
            add_with_carry(operand, !u64::from(imm), 1, sf == 1)
        } else {
            add_with_carry(operand, u64::from(imm), 0, sf == 1)
        };
        if set_flags {
            *nzcv = flags;
            if rd != 31 {
                write_reg(x, sp, rd, result, false);
            }
        } else {
            write_reg(x, sp, rd, result, true);
            if rd == 31 && result > linear_base {
                return Err(EmuError::StackTooLarge);
            }
        }
        return Ok(Step::Next);
    }
    // add/sub shifted register
    if word & 0x1f00_0000 == 0x0b00_0000 {
        let sf = word >> 31;
        let sub = word >> 30 & 1 == 1;
        let set_flags = word >> 29 & 1 == 1;
        let shift = (word >> 22) & 3;
        let rm = (word >> 16) & 0x1f;
        let amount = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let rhs = shifted(read_reg(x, *sp, rm, false), shift, amount, sf == 1);
        let lhs = read_reg(x, *sp, rn, false);
        let (result, flags) = if sub {
            add_with_carry(lhs, !rhs, 1, sf == 1)
        } else {
            add_with_carry(lhs, rhs, 0, sf == 1)
        };
        if set_flags {
            *nzcv = flags;
            if rd != 31 {
                write_reg(x, sp, rd, result, false);
            }
        } else {
            write_reg(x, sp, rd, result, false);
        }
        return Ok(Step::Next);
    }
    // logical shifted register
    if word & 0x1f00_0000 == 0x0a00_0000 {
        let sf = word >> 31;
        let opc = (word >> 29) & 3;
        let shift = (word >> 22) & 3;
        let rm = (word >> 16) & 0x1f;
        let amount = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let rhs = shifted(read_reg(x, *sp, rm, false), shift, amount, sf == 1);
        let lhs = read_reg(x, *sp, rn, false);
        let result = match opc {
            0 => lhs & rhs,
            1 => lhs | rhs,
            2 => lhs ^ rhs,
            3 => {
                let result = lhs & rhs;
                let mask = if sf == 1 {
                    u64::MAX
                } else {
                    u64::from(u32::MAX)
                };
                *nzcv = flags_for(result & mask, sf == 1);
                if rd != 31 {
                    write_reg(x, sp, rd, result, false);
                }
                return Ok(Step::Next);
            }
            _ => unreachable!(),
        };
        write_reg(x, sp, rd, result, false);
        return Ok(Step::Next);
    }
    // move wide
    if word & 0x1f80_0000 == 0x1280_0000 {
        let sf = word >> 31;
        let opc = (word >> 29) & 3;
        let hw = (word >> 21) & 3;
        let imm = u64::from((word >> 5) & 0xffff) << (hw * 16);
        let rd = word & 0x1f;
        let mask = if sf == 1 {
            u64::MAX
        } else {
            u64::from(u32::MAX)
        };
        let value = match opc {
            0 => (!imm) & mask,
            2 => imm & mask,
            3 => (read_reg(x, *sp, rd, false) & !(0xffffu64 << (hw * 16))) | imm,
            _ => return Err(EmuError::Unsupported { pc, word }),
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // data-processing 2-source
    if word & 0x1fe0_0000 == 0x1ac0_0000 {
        let sf = word >> 31;
        let rm = (word >> 16) & 0x1f;
        let opcode = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let lhs = read_reg(x, *sp, rn, false);
        let rhs = read_reg(x, *sp, rm, false);
        let value = match opcode {
            0b000010 => {
                if rhs == 0 {
                    return Err(EmuError::DivisionByZero { pc });
                }
                if sf == 1 {
                    lhs / rhs
                } else {
                    u64::from((lhs as u32) / (rhs as u32))
                }
            }
            0b000011 => {
                if rhs == 0 {
                    return Err(EmuError::DivisionByZero { pc });
                }
                if sf == 1 {
                    (lhs as i64).wrapping_div(rhs as i64) as u64
                } else {
                    u64::from((lhs as i32).wrapping_div(rhs as i32) as u32)
                }
            }
            0b001000 => {
                if sf == 1 {
                    lhs.wrapping_shl(rhs as u32)
                } else {
                    u64::from((lhs as u32).wrapping_shl(rhs as u32 & 31))
                }
            }
            0b001001 => {
                if sf == 1 {
                    lhs.wrapping_shr(rhs as u32)
                } else {
                    u64::from((lhs as u32).wrapping_shr(rhs as u32 & 31))
                }
            }
            0b001010 => {
                if sf == 1 {
                    ((lhs as i64) >> (rhs as u32 & 63)) as u64
                } else {
                    u64::from(((lhs as i32) >> (rhs as u32 & 31)) as u32)
                }
            }
            _ => return Err(EmuError::Unsupported { pc, word }),
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // data-processing 3-source
    if word & 0x1f00_0000 == 0x1b00_0000 {
        let sf = word >> 31;
        let rm = (word >> 16) & 0x1f;
        let sub = word >> 15 & 1 == 1;
        let ra = (word >> 10) & 0x1f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let product = read_reg(x, *sp, rn, false).wrapping_mul(read_reg(x, *sp, rm, false));
        let accumulator = read_reg(x, *sp, ra, false);
        let value = if sub {
            accumulator.wrapping_sub(product)
        } else {
            accumulator.wrapping_add(product)
        };
        let value = if sf == 1 {
            value
        } else {
            u64::from(value as u32)
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // conditional select (csinc only)
    if word & 0x1fe0_0000 == 0x1a80_0000 {
        let sf = word >> 31;
        let rm = (word >> 16) & 0x1f;
        let cond = ((word >> 12) & 0xf) as u8;
        let op2 = (word >> 10) & 3;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        if op2 != 1 {
            return Err(EmuError::Unsupported { pc, word });
        }
        let value = if condition(*nzcv, cond) {
            read_reg(x, *sp, rn, false)
        } else {
            read_reg(x, *sp, rm, false).wrapping_add(1)
        };
        let value = if sf == 1 {
            value
        } else {
            u64::from(value as u32)
        };
        write_reg(x, sp, rd, value, false);
        return Ok(Step::Next);
    }
    // bitfield (the right-shift immediate form used by memory.size)
    if word & 0x1f00_0000 == 0x1300_0000 {
        let sf = word >> 31;
        let opc = (word >> 29) & 3;
        let immr = (word >> 16) & 0x3f;
        let imms = (word >> 10) & 0x3f;
        let rn = (word >> 5) & 0x1f;
        let rd = word & 0x1f;
        let bits = if sf == 1 { 64 } else { 32 };
        let value = read_reg(x, *sp, rn, false);
        if opc == 0 && immr == 0 && matches!(imms, 7 | 15 | 31) {
            let width = imms + 1;
            let shift = 64 - width;
            let result = ((value << shift) as i64 >> shift) as u64;
            let result = if sf == 1 {
                result
            } else {
                result & 0xffff_ffff
            };
            write_reg(x, sp, rd, result, false);
            return Ok(Step::Next);
        }
        if imms != bits - 1 {
            return Err(EmuError::Unsupported { pc, word });
        }
        let result = match opc {
            2 => value.wrapping_shr(immr),
            0 => {
                if sf == 1 {
                    ((value as i64) >> immr) as u64
                } else {
                    u64::from(((value as u32 as i32) >> immr) as u32)
                }
            }
            _ => return Err(EmuError::Unsupported { pc, word }),
        };
        write_reg(x, sp, rd, result, false);
        return Ok(Step::Next);
    }
    // FP load/store unsigned offset (V = 1)
    if word & 0x3b00_0000 == 0x3900_0000 && word & 0x0400_0000 != 0 {
        let size = (word >> 30) & 3;
        let opc = (word >> 22) & 3;
        if !matches!(size, 2 | 3) {
            return Err(EmuError::Unsupported { pc, word });
        }
        let imm = (word >> 10) & 0xfff;
        let offset = u64::from(imm) << size;
        let rn = (word >> 5) & 0x1f;
        let rt = word & 0x1f;
        let base = read_reg(x, *sp, rn, true);
        let address = base.wrapping_add(offset);
        let bytes = 1u64 << size;
        let start = checked_access(pc, address, bytes, stack_bytes, linear_base, linear_len)?;
        let end = start + bytes as usize;
        match opc {
            0 => {
                let value = fp[rt as usize];
                for (index, byte) in memory[start..end].iter_mut().enumerate() {
                    *byte = (value >> (8 * index)) as u8;
                }
            }
            1 => {
                let mut value = 0u64;
                for (index, &byte) in memory[start..end].iter().enumerate() {
                    value |= u64::from(byte) << (8 * index);
                }
                fp[rt as usize] = value;
            }
            _ => return Err(EmuError::Unsupported { pc, word }),
        }
        return Ok(Step::Next);
    }
    // load/store unsigned offset
    if word & 0x3b00_0000 == 0x3900_0000 && word & 0x0400_0000 == 0 {
        let size = (word >> 30) & 3;
        let opc = (word >> 22) & 3;
        let imm = (word >> 10) & 0xfff;
        let offset = u64::from(imm) << size;
        let rn = (word >> 5) & 0x1f;
        let rt = word & 0x1f;
        let base = read_reg(x, *sp, rn, true);
        access(
            pc,
            base.wrapping_add(offset),
            size,
            opc,
            rt,
            x,
            sp,
            memory,
            stack_bytes,
            linear_base,
            linear_len,
        )?;
        return Ok(Step::Next);
    }
    // load/store unscaled
    if word & 0x3b00_0000 == 0x3800_0000 && word & 0x0400_0000 == 0 {
        let size = (word >> 30) & 3;
        let opc = (word >> 22) & 3;
        let imm = sign_extend((word >> 12) & 0x1ff, 9) as u64;
        let rn = (word >> 5) & 0x1f;
        let rt = word & 0x1f;
        let base = read_reg(x, *sp, rn, true);
        access(
            pc,
            base.wrapping_add(imm),
            size,
            opc,
            rt,
            x,
            sp,
            memory,
            stack_bytes,
            linear_base,
            linear_len,
        )?;
        return Ok(Step::Next);
    }
    Err(EmuError::Unsupported { pc, word })
}

#[allow(clippy::too_many_arguments)]
fn access(
    pc: usize,
    address: u64,
    size: u32,
    opc: u32,
    rt: u32,
    x: &mut [u64; 31],
    sp: &mut u64,
    memory: &mut [u8],
    stack_bytes: usize,
    linear_base: u64,
    linear_len: u64,
) -> Result<(), EmuError> {
    let bytes = 1u64 << size;
    let start = checked_access(pc, address, bytes, stack_bytes, linear_base, linear_len)?;
    let end = start + bytes as usize;
    match opc {
        0 => {
            let value = read_reg(x, *sp, rt, false);
            for (index, byte) in memory[start..end].iter_mut().enumerate() {
                *byte = (value >> (8 * index)) as u8;
            }
        }
        1..=3 => {
            let mut raw = 0u64;
            for (index, &byte) in memory[start..end].iter().enumerate() {
                raw |= u64::from(byte) << (8 * index);
            }
            let value = match opc {
                1 => raw,
                2 => match size {
                    0 => u64::from(raw as u8 as i8 as i32 as u32),
                    1 => u64::from(raw as u16 as i16 as i32 as u32),
                    2 => raw as u32 as i32 as i64 as u64,
                    _ => return Err(EmuError::Unsupported { pc, word: opc }),
                },
                _ => match size {
                    0 => raw as u8 as i8 as i64 as u64,
                    1 => raw as u16 as i16 as i64 as u64,
                    _ => return Err(EmuError::Unsupported { pc, word: opc }),
                },
            };
            write_reg(x, sp, rt, value, false);
        }
        _ => {
            return Err(EmuError::Unsupported { pc, word: opc });
        }
    }
    Ok(())
}

fn encode_table_ref(entry: Option<TableFunction>) -> u64 {
    match entry {
        None => 0,
        Some(TableFunction::Defined(function)) => 0x4000_0000 | u64::from(function + 1),
        Some(TableFunction::Imported(function)) => 0x8000_0000 | u64::from(function + 1),
    }
}

fn decode_table_ref(value: u64) -> Option<TableFunction> {
    let value = value as u32;
    if value == 0 {
        return None;
    }
    if value & 0x8000_0000 != 0 {
        Some(TableFunction::Imported((value & 0x3fff_ffff) - 1))
    } else {
        Some(TableFunction::Defined((value & 0x3fff_ffff) - 1))
    }
}

fn write_host_results(
    imported: &ImportedFunction,
    results: &[ValType],
    x: &mut [u64; 31],
    fp: &mut [u64; 32],
) -> bool {
    let supplied = if imported.values.is_empty() {
        usize::from(!results.is_empty())
    } else {
        imported.values.len()
    };
    if supplied != results.len() {
        return false;
    }
    let mut integers = 0usize;
    let mut floats = 0usize;
    for (index, &ty) in results.iter().enumerate() {
        let value = imported
            .values
            .get(index)
            .copied()
            .unwrap_or(imported.value);
        match ty {
            ValType::I32 => {
                x[integers] = u64::from(value as u32);
                integers += 1;
            }
            ValType::I64 => {
                x[integers] = value as u64;
                integers += 1;
            }
            ValType::F32 => {
                fp[floats] = u64::from(value as u32);
                floats += 1;
            }
            ValType::F64 => {
                fp[floats] = value as u64;
                floats += 1;
            }
            _ => return false,
        }
    }
    true
}

fn trunc_sat_i32_s(value: f64) -> i32 {
    if value.is_nan() {
        0
    } else if value <= -2_147_483_648.0 {
        i32::MIN
    } else if value >= 2_147_483_648.0 {
        i32::MAX
    } else {
        value as i32
    }
}

fn trunc_sat_i32_u(value: f64) -> u32 {
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= 4_294_967_296.0 {
        u32::MAX
    } else {
        value as u32
    }
}

fn trunc_sat_i64_s(value: f64) -> i64 {
    if value.is_nan() {
        0
    } else if value <= -9_223_372_036_854_775_808.0 {
        i64::MIN
    } else if value >= 9_223_372_036_854_775_808.0 {
        i64::MAX
    } else {
        value as i64
    }
}

fn trunc_sat_i64_u(value: f64) -> u64 {
    if value.is_nan() || value <= 0.0 {
        0
    } else if value >= 18_446_744_073_709_551_616.0 {
        u64::MAX
    } else {
        value as u64
    }
}

fn checked_access(
    pc: usize,
    address: u64,
    bytes: u64,
    stack_bytes: usize,
    linear_base: u64,
    linear_len: u64,
) -> Result<usize, EmuError> {
    let linear_end = linear_base.saturating_add(linear_len);
    debug_assert!(stack_bytes as u64 <= linear_base);
    let valid = if address >= linear_base {
        address
            .checked_add(bytes)
            .is_some_and(|end| end <= linear_end)
    } else {
        address
            .checked_add(bytes)
            .is_some_and(|end| end <= linear_base)
    };
    if !valid {
        return Err(EmuError::OutOfBounds {
            pc,
            address,
            size: bytes,
        });
    }
    Ok(address as usize)
}

#[allow(clippy::too_many_arguments)]
fn execute_fp(word: u32, x: &mut [u64; 31], fp: &mut [u64; 32], nzcv: &mut u8) -> Option<Step> {
    let double = word & (1 << 22) != 0;
    let rn = ((word >> 5) & 0x1f) as usize;
    let rm = ((word >> 16) & 0x1f) as usize;
    let rd = (word & 0x1f) as usize;

    // FP two-source arithmetic.
    let two = word & 0xffe0_fc00;
    if matches!(
        two,
        0x1e20_2800
            | 0x1e60_2800
            | 0x1e20_3800
            | 0x1e60_3800
            | 0x1e20_0800
            | 0x1e60_0800
            | 0x1e20_1800
            | 0x1e60_1800
            | 0x1e20_4800
            | 0x1e60_4800
            | 0x1e20_5800
            | 0x1e60_5800
            | 0x1e20_6800
            | 0x1e60_6800
            | 0x1e20_7800
            | 0x1e60_7800
    ) {
        let lhs = fp[rn];
        let rhs = fp[rm];
        let result = if double {
            let lhs = f64::from_bits(lhs);
            let rhs = f64::from_bits(rhs);
            let value = match two {
                0x1e60_2800 => lhs + rhs,
                0x1e60_3800 => lhs - rhs,
                0x1e60_0800 => lhs * rhs,
                0x1e60_1800 => lhs / rhs,
                0x1e60_4800 => wasm_f64_max(lhs, rhs),
                0x1e60_5800 => wasm_f64_min(lhs, rhs),
                0x1e60_6800 => {
                    if lhs.is_nan() {
                        rhs
                    } else if rhs.is_nan() {
                        lhs
                    } else {
                        lhs.max(rhs)
                    }
                }
                0x1e60_7800 => {
                    if lhs.is_nan() {
                        rhs
                    } else if rhs.is_nan() {
                        lhs
                    } else {
                        lhs.min(rhs)
                    }
                }
                _ => return None,
            };
            value.to_bits()
        } else {
            let lhs = f32::from_bits(lhs as u32);
            let rhs = f32::from_bits(rhs as u32);
            let value = match two {
                0x1e20_2800 => lhs + rhs,
                0x1e20_3800 => lhs - rhs,
                0x1e20_0800 => lhs * rhs,
                0x1e20_1800 => lhs / rhs,
                0x1e20_4800 => wasm_f32_max(lhs, rhs),
                0x1e20_5800 => wasm_f32_min(lhs, rhs),
                0x1e20_6800 => {
                    if lhs.is_nan() {
                        rhs
                    } else if rhs.is_nan() {
                        lhs
                    } else {
                        lhs.max(rhs)
                    }
                }
                0x1e20_7800 => {
                    if lhs.is_nan() {
                        rhs
                    } else if rhs.is_nan() {
                        lhs
                    } else {
                        lhs.min(rhs)
                    }
                }
                _ => return None,
            };
            u64::from(value.to_bits())
        };
        fp[rd] = result;
        return Some(Step::Next);
    }

    // FP one-source operations.
    let one = word & 0xffff_fc00;
    let one_result = match one {
        0x1e20_c000 | 0x1e60_c000 => Some(0),
        0x1e21_4000 | 0x1e61_4000 => Some(1),
        0x1e21_c000 | 0x1e61_c000 => Some(2),
        0x1e24_4000 | 0x1e64_4000 => Some(3),
        0x1e24_c000 | 0x1e64_c000 => Some(4),
        0x1e25_4000 | 0x1e65_4000 => Some(5),
        0x1e25_c000 | 0x1e65_c000 => Some(6),
        _ => None,
    };
    if let Some(kind) = one_result {
        let source = fp[rn];
        let result = if double {
            let value = f64::from_bits(source);
            let value = match kind {
                0 => value.abs(),
                1 => -value,
                2 => value.sqrt(),
                3 => value.round_ties_even(),
                4 => value.ceil(),
                5 => value.floor(),
                _ => value.trunc(),
            };
            value.to_bits()
        } else {
            let value = f32::from_bits(source as u32);
            let value = match kind {
                0 => value.abs(),
                1 => -value,
                2 => value.sqrt(),
                3 => value.round_ties_even(),
                4 => value.ceil(),
                5 => value.floor(),
                _ => value.trunc(),
            };
            u64::from(value.to_bits())
        };
        fp[rd] = result;
        return Some(Step::Next);
    }

    // fcvt sD, dS / fcvt dD, sS
    if one == 0x1e62_4000 {
        fp[rd] = u64::from((f64::from_bits(fp[rn]) as f32).to_bits());
        return Some(Step::Next);
    }
    if one == 0x1e22_c000 {
        fp[rd] = f64::from(f32::from_bits(fp[rn] as u32)).to_bits();
        return Some(Step::Next);
    }

    // fcsel
    if word & 0xffe0_0c00 == 0x1e20_0c00 || word & 0xffe0_0c00 == 0x1e60_0c00 {
        let cond = ((word >> 12) & 0xf) as u8;
        let value = if condition(*nzcv, cond) {
            fp[rn]
        } else {
            fp[rm]
        };
        fp[rd] = value;
        return Some(Step::Next);
    }

    // fmov register-to-register.
    if one == 0x1e20_4000 {
        fp[rd] = fp[rn];
        return Some(Step::Next);
    }
    if one == 0x1e60_4000 {
        fp[rd] = fp[rn];
        return Some(Step::Next);
    }
    // fmov from GPR.
    if one == 0x1e27_0000 {
        fp[rd] = x[rn] & u64::from(u32::MAX);
        return Some(Step::Next);
    }
    if one == 0x9e67_0000 {
        fp[rd] = x[rn];
        return Some(Step::Next);
    }
    // fmov to GPR.
    if one == 0x1e26_0000 {
        if rd != 31 {
            x[rd] = fp[rn] & u64::from(u32::MAX);
        }
        return Some(Step::Next);
    }
    if one == 0x9e66_0000 {
        if rd != 31 {
            x[rd] = fp[rn];
        }
        return Some(Step::Next);
    }

    // scvtf / ucvtf.
    let source_is_64 = word >> 31 != 0;
    if matches!(one, 0x1e22_0000 | 0x9e22_0000 | 0x1e62_0000 | 0x9e62_0000) {
        let value = if source_is_64 {
            x[rn] as i64 as f64
        } else {
            (x[rn] as u32) as i32 as f64
        };
        fp[rd] = if double {
            value.to_bits()
        } else {
            u64::from((value as f32).to_bits())
        };
        return Some(Step::Next);
    }
    if matches!(one, 0x1e23_0000 | 0x9e23_0000 | 0x1e63_0000 | 0x9e63_0000) {
        let value = if source_is_64 {
            x[rn] as f64
        } else {
            (x[rn] as u32) as f64
        };
        fp[rd] = if double {
            value.to_bits()
        } else {
            u64::from((value as f32).to_bits())
        };
        return Some(Step::Next);
    }

    // fcvtzs / fcvtzu.
    if matches!(one, 0x1e38_0000 | 0x9e38_0000 | 0x1e78_0000 | 0x9e78_0000) {
        let value = if double {
            f64::from_bits(fp[rn])
        } else {
            f64::from(f32::from_bits(fp[rn] as u32))
        };
        let result = if source_is_64 {
            value as i64 as u64
        } else {
            u64::from(value as i32 as u32)
        };
        x[rd] = result;
        return Some(Step::Next);
    }
    if matches!(one, 0x1e39_0000 | 0x9e39_0000 | 0x1e79_0000 | 0x9e79_0000) {
        let value = if double {
            f64::from_bits(fp[rn])
        } else {
            f64::from(f32::from_bits(fp[rn] as u32))
        };
        let result = if source_is_64 {
            value as u64
        } else {
            u64::from(value as u32)
        };
        x[rd] = result;
        return Some(Step::Next);
    }

    // fcmp.
    if word & 0xffe0_7c1f == 0x1e20_2008 || word & 0xffe0_7c1f == 0x1e60_2008 {
        *nzcv = if double {
            fp_compare(fp[rn], 0.0f64.to_bits())
        } else {
            fp_compare_f32(fp[rn], u64::from(0.0f32.to_bits()))
        };
        return Some(Step::Next);
    }
    if word & 0xffe0_7c1f == 0x1e20_2000 || word & 0xffe0_7c1f == 0x1e60_2000 {
        *nzcv = if double {
            fp_compare(fp[rn], fp[rm])
        } else {
            fp_compare_f32(fp[rn], fp[rm])
        };
        return Some(Step::Next);
    }
    None
}

fn wasm_f32_min(lhs: f32, rhs: f32) -> f32 {
    if lhs.is_nan() || rhs.is_nan() {
        return f32::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() || rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.min(rhs)
}

fn wasm_f32_max(lhs: f32, rhs: f32) -> f32 {
    if lhs.is_nan() || rhs.is_nan() {
        return f32::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() && rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.max(rhs)
}

fn wasm_f64_min(lhs: f64, rhs: f64) -> f64 {
    if lhs.is_nan() || rhs.is_nan() {
        return f64::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() || rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.min(rhs)
}

fn wasm_f64_max(lhs: f64, rhs: f64) -> f64 {
    if lhs.is_nan() || rhs.is_nan() {
        return f64::NAN;
    }
    if lhs == 0.0 && rhs == 0.0 {
        return if lhs.is_sign_negative() && rhs.is_sign_negative() {
            -0.0
        } else {
            0.0
        };
    }
    lhs.max(rhs)
}

fn fp_compare_f32(lhs_bits: u64, rhs_bits: u64) -> u8 {
    let lhs = f32::from_bits(lhs_bits as u32);
    let rhs = f32::from_bits(rhs_bits as u32);
    if lhs.is_nan() || rhs.is_nan() {
        return 0b0011;
    }
    if lhs < rhs {
        0b1000
    } else if lhs == rhs {
        0b0110
    } else {
        0b0010
    }
}

fn fp_compare(lhs_bits: u64, rhs_bits: u64) -> u8 {
    let lhs = f64::from_bits(lhs_bits);
    let rhs = f64::from_bits(rhs_bits);
    if lhs.is_nan() || rhs.is_nan() {
        // N=0, Z=0, C=1, V=1 (unordered).
        return 0b0011;
    }
    if lhs < rhs {
        0b1000 // N=1, Z=0, C=0, V=0.
    } else if lhs == rhs {
        0b0110 // N=0, Z=1, C=1, V=0.
    } else {
        0b0010 // N=0, Z=0, C=1, V=0.
    }
}

fn read_reg(x: &[u64; 31], sp: u64, code: u32, allow_sp: bool) -> u64 {
    if code == 31 {
        if allow_sp { sp } else { 0 }
    } else {
        x[code as usize]
    }
}

fn write_reg(x: &mut [u64; 31], sp: &mut u64, code: u32, value: u64, allow_sp: bool) {
    if code == 31 {
        if allow_sp {
            *sp = value;
        }
    } else {
        x[code as usize] = value;
    }
}

fn shifted(value: u64, shift: u32, amount: u32, is64: bool) -> u64 {
    let amount = if is64 { amount & 63 } else { amount & 31 };
    match shift {
        0 => value.wrapping_shl(amount),
        1 => value.wrapping_shr(amount),
        2 => {
            if is64 {
                ((value as i64) >> amount) as u64
            } else {
                u64::from(((value as u32 as i32) >> amount) as u32)
            }
        }
        _ => value.rotate_right(amount),
    }
}

fn add_with_carry(lhs: u64, rhs: u64, carry: u64, is64: bool) -> (u64, u8) {
    if is64 {
        let (sum, c1) = lhs.overflowing_add(rhs);
        let (sum, c2) = sum.overflowing_add(carry);
        let carry_out = c1 || c2;
        let overflow = ((lhs ^ sum) & (rhs ^ sum) & (1 << 63)) != 0;
        (sum, flags(sum, carry_out, overflow, true))
    } else {
        let lhs = lhs as u32;
        let rhs = rhs as u32;
        let (sum, c1) = lhs.overflowing_add(rhs);
        let (sum, c2) = sum.overflowing_add(carry as u32);
        let carry_out = c1 || c2;
        let overflow = ((lhs ^ sum) & (rhs ^ sum) & (1 << 31)) != 0;
        (
            u64::from(sum),
            flags(u64::from(sum), carry_out, overflow, false),
        )
    }
}

fn flags(result: u64, carry: bool, overflow: bool, is64: bool) -> u8 {
    let sign = if is64 {
        result >> 63
    } else {
        (result >> 31) & 1
    };
    let zero = if is64 {
        result == 0
    } else {
        result as u32 == 0
    };
    (u8::from(sign != 0) << 3) | (u8::from(zero) << 2) | (u8::from(carry) << 1) | u8::from(overflow)
}

fn flags_for(result: u64, is64: bool) -> u8 {
    flags(result, false, false, is64)
}

fn condition(nzcv: u8, cond: u8) -> bool {
    let n = nzcv & 8 != 0;
    let z = nzcv & 4 != 0;
    let c = nzcv & 2 != 0;
    let v = nzcv & 1 != 0;
    match cond {
        0 => z,
        1 => !z,
        2 => c,
        3 => !c,
        4 => n,
        5 => !n,
        6 => v,
        7 => !v,
        8 => c && !z,
        9 => !c || z,
        10 => n == v,
        11 => n != v,
        12 => !z && n == v,
        13 => z || n != v,
        14 => true,
        _ => false,
    }
}

fn sign_extend(value: u32, bits: u32) -> i64 {
    let shift = 64 - bits;
    (((value as u64) << shift) as i64) >> shift
}
