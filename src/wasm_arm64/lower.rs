// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/wasm/WasmFunctionParser.h (the instruction subset and
// trap conditions) and assembler/ARM64Assembler.h (through
// `src/wasm_arm64/encoder.rs`). Complete upstream notices are retained there
// and in `src/wasm_arm64/WEBKIT-LICENSES`.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).

//! Checked lowering of a validated Wasm function to AArch64 words.
//!
//! This is a small direct backend. It decodes a bounded, validated subset —
//! i32/i64 constants, locals, wrapping arithmetic, bitwise/shift, comparisons,
//! division/remainder with zero traps, `drop`, `select`, `return`,
//! `unreachable`, value-carrying structured control flow with multi-depth
//! branches, zero/sign-extending narrow loads and stores, `memory.size`,
//! `memory.grow`, direct calls to defined functions, and a bounded
//! scalar-`f64` conversion subset (`f64.const`, i32/i64 conversions in both
//! directions, checked truncation traps, and reinterpretations) — and emits
//! AArch64 through [`super::encoder`] and [`super::fp`] with a
//! [`super::frame`] layout and simple integer/FP register allocators that spill
//! the oldest live operand. [`ModulePlan`] lowers every defined function,
//! checks call signatures and records exports for guarded dispatch. Calls
//! follow the frame contract (`x0`/`x1` memory base/length, `x2`..`x7`
//! arguments, `x0` result), spill caller-saved live operands, and record a
//! [`CallSite`] plus precise [`ExitSite`]s with live-value stack maps. The
//! memory length lives in caller-visible `x26`, so growth survives a call. It
//! does not allocate executable memory or run native code.
//!
//! `f64` locals are supported, but `f64` parameters, results, block results,
//! `select`, loads/stores and arithmetic are outside this milestone, as are
//! `f32`, block parameters/multi-value blocks, imported direct calls, more than
//! six arguments, multiple results, references, globals, table mutation and
//! `br_table`. They are reported as [`LowerError::Unsupported`] rather than
//! mis-lowered.

use core::fmt;

use super::encoder::{
    AArch64Encoder, Condition, DataSize, EncodeError, Gpr, Label, LogicalOp, MemOp, MemSize, Shift,
    madd_msub_word,
};
use super::fp::{
    Fpr, fabs_word, fadd_word, fcmp_word, fcmp_zero_word, fcvtzs_word, fcvtzu_word, fdiv_word,
    fmax_word, fmin_word, fmov_from_gpr_word, fmov_reg_word, fmov_to_gpr_word, fmul_word,
    fneg_word, frintm_word, frintn_word, frintp_word, frintz_word, fsqrt_word, fsub_word,
    load_fp_slot, scvtf_word, store_fp_slot, ucvtf_word,
};
use super::frame::{
    ALLOCATABLE, FrameLayout, MEMORY_BASE, MEMORY_LEN, RETURN, SCRATCH0, SCRATCH1, emit_epilogue,
    emit_prologue, load_slot, store_slot,
};
use crate::wasm::Reader;
use crate::wasm_module::{ExternalKind, Module, ValType};

/// The largest number of locals this bounded backend accepts.
pub const MAX_LOCALS: usize = 1024;

/// Why a validated function could not be lowered by this backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LowerError {
    /// The function uses an instruction or type outside this bounded subset.
    Unsupported(&'static str),
    /// The body did not decode consistently (a validator bug or a stale body).
    Invalid(&'static str),
    /// An AArch64 word could not be encoded.
    Encode(EncodeError),
    /// An indirect call is outside the checked subset.
    IndirectCall { wasm_offset: usize },
}

impl fmt::Display for LowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LowerError::Unsupported(what) => {
                write!(f, "unsupported by the ARM64 Wasm backend: {what}")
            }
            LowerError::Invalid(what) => write!(f, "invalid Wasm body: {what}"),
            LowerError::Encode(error) => write!(f, "AArch64 encoding failed: {error}"),
            LowerError::IndirectCall { wasm_offset } => {
                write!(
                    f,
                    "indirect call at body offset {wasm_offset} is unsupported"
                )
            }
        }
    }
}

impl std::error::Error for LowerError {}

impl From<EncodeError> for LowerError {
    fn from(error: EncodeError) -> Self {
        LowerError::Encode(error)
    }
}

/// A trap the lowered code can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrapKind {
    /// `unreachable`.
    Unreachable,
    /// Integer division or remainder by zero.
    IntegerDivideByZero,
    /// Signed division of the minimum value by -1.
    IntegerOverflow,
    /// A memory access outside the memory.
    OutOfBoundsMemory,
    /// A float-to-integer truncation of a NaN or an out-of-range value.
    OutOfBoundsTrunc,
    /// `call_indirect` with an index outside the table.
    OutOfBoundsCallIndirect,
    /// `call_indirect` of a null entry or a function of another signature.
    BadSignature,
}

/// One emitted trap site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrapSite {
    /// Byte offset of the trap instruction in [`LoweredFunction::bytes`].
    pub offset: usize,
    /// Offset of the Wasm instruction that can trap, in the function body.
    pub wasm_offset: usize,
    /// What the trap means.
    pub kind: TrapKind,
}

/// Where a live Wasm value sits at a call or exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueLocation {
    /// A general-purpose register number.
    Register(u8),
    /// An operand-stack spill slot.
    Slot(u32),
    /// A branch-join slot.
    Join(u32),
    /// A scalar floating-point register number.
    Fpr(u8),
    /// A local or parameter slot.
    Local(u32),
}

/// The pre-instruction operand state at a call, trap, return, growth or loop
/// header. `operands` is ordered bottom to top; the top `consumed` values are
/// the ones the instruction removes. `locals` lists every local/parameter slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackMap {
    pub operands: Vec<ValueLocation>,
    pub operand_types: Vec<ValType>,
    pub consumed: u32,
    pub locals: Vec<ValueLocation>,
}

/// One direct call site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    /// Byte offset of the `bl` in [`LoweredFunction::bytes`].
    pub offset: usize,
    /// Offset of the Wasm `call` in the function body.
    pub wasm_offset: usize,
    /// Callee index among the module's defined functions.
    pub callee: u32,
    /// Number of Wasm arguments.
    pub arguments: u32,
    /// Result type, if any.
    pub result: Option<ValType>,
    /// Pre-call operand state, including the arguments.
    pub stack_map: StackMap,
    /// Live operand state at the `bl`, after arguments and caller-saved spills.
    pub live_stack_map: StackMap,
}

/// One `memory.grow` helper call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrowthSite {
    /// Byte offset of the `bl` in [`LoweredFunction::bytes`].
    pub offset: usize,
    /// Offset of the Wasm `memory.grow` in the function body.
    pub wasm_offset: usize,
    /// Pre-growth operand state, including the delta.
    pub stack_map: StackMap,
    /// Live operand state at the helper `bl`, after the delta and spills.
    pub live_stack_map: StackMap,
}

/// One checked `call_indirect` site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallIndirectSite {
    /// Byte offset of the helper `bl` in [`LoweredFunction::bytes`].
    pub offset: usize,
    /// Offset of the Wasm `call_indirect` in the function body.
    pub wasm_offset: usize,
    /// Type index immediate.
    pub type_index: u32,
    /// Table index immediate.
    pub table_index: u32,
    /// Number of Wasm arguments, excluding the table index.
    pub arguments: u32,
    /// Parameter types from the type index.
    pub params: Vec<ValType>,
    /// Result type, if any.
    pub result: Option<ValType>,
    /// Pre-instruction operand state, including arguments and table index.
    pub stack_map: StackMap,
    /// Live state at the helper `bl`, after argument/table-index spills.
    pub live_stack_map: StackMap,
}

/// One loop header, for checked OSR entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopSite {
    /// Decoded instruction index of the first loop-body instruction.
    pub instruction: usize,
    /// Decoded instruction index of the loop's `End`.
    pub end_instruction: usize,
    /// Byte offset of the loop header in [`LoweredFunction::bytes`].
    pub offset: usize,
    /// Byte offset just after the loop in [`LoweredFunction::bytes`].
    pub end_offset: usize,
    /// Offset of the Wasm `loop` in the function body.
    pub wasm_offset: usize,
    /// Operand-stack height at the header.
    pub base: u32,
    /// Pre-instruction operand and local state at the header.
    pub stack_map: StackMap,
    /// Operand and local state just after the loop.
    pub exit_stack_map: StackMap,
}

/// Why a function left its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExitKind {
    /// A normal return through the epilogue.
    Return,
    /// A trap.
    Trap(TrapKind),
}

/// One precise exit, with the live values at that point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitSite {
    /// Byte offset of the `ret` or trap instruction.
    pub offset: usize,
    /// Whether this is a return or a trap.
    pub kind: ExitKind,
    /// Pre-instruction operand state at the exit.
    pub stack_map: StackMap,
}

/// The operation of one decoded instruction. The subset is intentionally
/// small; unsupported opcodes never produce an [`Instr`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    LocalGet(u32),
    LocalSet(u32),
    LocalTee(u32),
    I32Const(i32),
    I64Const(i64),
    I32Add,
    I32Sub,
    I32Mul,
    I32DivS,
    I32DivU,
    I32RemS,
    I32RemU,
    I32And,
    I32Or,
    I32Xor,
    I32Shl,
    I32ShrS,
    I32ShrU,
    I32Eqz,
    I32Eq,
    I32Ne,
    I32LtS,
    I32LtU,
    I32GtS,
    I32GtU,
    I32LeS,
    I32LeU,
    I32GeS,
    I32GeU,
    I64Add,
    I64Sub,
    I64Mul,
    I64DivS,
    I64DivU,
    I64RemS,
    I64RemU,
    I64And,
    I64Or,
    I64Xor,
    I64Shl,
    I64ShrS,
    I64ShrU,
    I64Eqz,
    I64Eq,
    I64Ne,
    I64LtS,
    I64LtU,
    I64GtS,
    I64GtU,
    I64LeS,
    I64LeU,
    I64GeS,
    I64GeU,
    Drop,
    Unreachable,
    Return,
    /// A block; `end` is the instruction after its `End`.
    Block {
        end: usize,
    },
    /// A loop; `start` is its first body instruction, `end` the instruction
    /// after its `End`.
    Loop {
        start: usize,
        end: usize,
    },
    /// An `if`; `else_target` is its `Else` (or synthetic else) and `end` the
    /// instruction after its `End`.
    If {
        else_target: usize,
        end: usize,
    },
    /// The `else` of an `if`; `end` is the instruction after the `End`.
    Else {
        end: usize,
        base: u32,
        result: Option<ValType>,
        join: u32,
        /// Whether the then arm reaches this point.
        fallthrough: bool,
    },
    /// Closes a block, loop or if.
    End {
        base: u32,
        result: Option<ValType>,
        join: u32,
        /// Whether the current arm reaches the end.
        fallthrough: bool,
        /// Whether any arm reaches the end.
        live: bool,
    },
    /// Unconditional branch to `target`, carrying `value` in join slot `join`.
    /// `base` is the innermost control's operand base.
    Br {
        target: usize,
        value: Option<ValType>,
        join: u32,
        base: u32,
        target_base: u32,
    },
    /// Conditional branch to `target`; the condition is the top operand and
    /// `value` is carried in join slot `join`.
    BrIf {
        target: usize,
        value: Option<ValType>,
        join: u32,
        target_base: u32,
    },
    /// `select`, choosing the first operand when the condition is nonzero.
    Select(ValType),
    /// A direct call to a defined function.
    Call {
        callee: u32,
        arguments: u32,
        result: Option<ValType>,
    },
    /// A checked indirect call through a bounded table.
    CallIndirect {
        type_index: u32,
        table_index: u32,
        arguments: u32,
        result: Option<ValType>,
    },
    /// A guarded load; the pointer is the top operand.
    Load {
        size: MemSize,
        op: MemOp,
        result: ValType,
        offset: u32,
    },
    /// A guarded store; the value is above the pointer.
    Store {
        size: MemSize,
        value: ValType,
        offset: u32,
    },
    /// `memory.size` for the single memory.
    MemorySize,
    /// `memory.grow` for the single memory.
    MemoryGrow,
    /// An exact `f32` bit pattern.
    F32Const(u32),
    /// Scalar f32 arithmetic and unary operations.
    F32Add,
    F32Sub,
    F32Mul,
    F32Div,
    F32Min,
    F32Max,
    F32Abs,
    F32Neg,
    F32Sqrt,
    F32Ceil,
    F32Floor,
    F32Trunc,
    F32Nearest,
    /// Scalar f32 comparisons, producing i32.
    F32Eq,
    F32Ne,
    F32Lt,
    F32Gt,
    F32Le,
    F32Ge,
    /// An exact `f64` bit pattern.
    F64Const(u64),
    /// Scalar f64 arithmetic and unary operations.
    F64Add,
    F64Sub,
    F64Mul,
    F64Div,
    F64Min,
    F64Max,
    F64Abs,
    F64Neg,
    F64Sqrt,
    F64Ceil,
    F64Floor,
    F64Trunc,
    F64Nearest,
    /// Scalar f64 comparisons, producing i32.
    F64Eq,
    F64Ne,
    F64Lt,
    F64Gt,
    F64Le,
    F64Ge,
    /// Signed/unsigned integer-to-`f64` conversions.
    F64ConvertI32S,
    F64ConvertI32U,
    F64ConvertI64S,
    F64ConvertI64U,
    /// Checked `f64`-to-integer truncations.
    I32TruncF64S,
    I32TruncF64U,
    I64TruncF64S,
    I64TruncF64U,
    /// Bit-preserving reinterpretations.
    I64ReinterpretF64,
    F64ReinterpretI64,
    I32ReinterpretF32,
    F32ReinterpretI32,
    /// f32/f64 conversions and integer truncations.
    F32ConvertI32S,
    F32ConvertI32U,
    F32ConvertI64S,
    F32ConvertI64U,
    I32TruncF32S,
    I32TruncF32U,
    I64TruncF32S,
    I64TruncF32U,
    F32DemoteF64,
    F64PromoteF32,
}

impl Op {
    /// The decoded instruction index of the matching `End`, for loop sites.
    const fn end_instruction(self) -> Option<usize> {
        match self {
            Op::Loop { end, .. } => Some(end - 1),
            _ => None,
        }
    }

    /// The value type this instruction produces, or `None` for a void op.
    #[must_use]
    pub const fn result(self) -> Option<ValType> {
        match self {
            Op::LocalGet(_) => None, // replaced by the decoded local type
            Op::I32Const(_)
            | Op::I32Add
            | Op::I32Sub
            | Op::I32Mul
            | Op::I32DivS
            | Op::I32DivU
            | Op::I32RemS
            | Op::I32RemU
            | Op::I32And
            | Op::I32Or
            | Op::I32Xor
            | Op::I32Shl
            | Op::I32ShrS
            | Op::I32ShrU => Some(ValType::I32),
            Op::I64Const(_)
            | Op::I64Add
            | Op::I64Sub
            | Op::I64Mul
            | Op::I64DivS
            | Op::I64DivU
            | Op::I64RemS
            | Op::I64RemU
            | Op::I64And
            | Op::I64Or
            | Op::I64Xor
            | Op::I64Shl
            | Op::I64ShrS
            | Op::I64ShrU => Some(ValType::I64),
            Op::I32Eqz
            | Op::I32Eq
            | Op::I32Ne
            | Op::I32LtS
            | Op::I32LtU
            | Op::I32GtS
            | Op::I32GtU
            | Op::I32LeS
            | Op::I32LeU
            | Op::I32GeS
            | Op::I32GeU
            | Op::I64Eqz
            | Op::I64Eq
            | Op::I64Ne
            | Op::I64LtS
            | Op::I64LtU
            | Op::I64GtS
            | Op::I64GtU
            | Op::I64LeS
            | Op::I64LeU
            | Op::I64GeS
            | Op::I64GeU => Some(ValType::I32),
            Op::LocalSet(_)
            | Op::LocalTee(_)
            | Op::Drop
            | Op::Unreachable
            | Op::Return
            | Op::Block { .. }
            | Op::Loop { .. }
            | Op::If { .. }
            | Op::Else { .. }
            | Op::End { .. }
            | Op::Br { .. }
            | Op::BrIf { .. }
            | Op::Store { .. } => None,
            Op::Select(ty) => Some(ty),
            Op::Call { result, .. } | Op::CallIndirect { result, .. } => result,
            Op::Load { result, .. } => Some(result),
            Op::MemorySize | Op::MemoryGrow | Op::I32TruncF64S | Op::I32TruncF64U => {
                Some(ValType::I32)
            }
            Op::I64TruncF64S | Op::I64TruncF64U | Op::I64ReinterpretF64 => Some(ValType::I64),
            Op::F32Const(_)
            | Op::F32Add
            | Op::F32Sub
            | Op::F32Mul
            | Op::F32Div
            | Op::F32Min
            | Op::F32Max
            | Op::F32Abs
            | Op::F32Neg
            | Op::F32Sqrt
            | Op::F32Ceil
            | Op::F32Floor
            | Op::F32Trunc
            | Op::F32Nearest
            | Op::F32ConvertI32S
            | Op::F32ConvertI32U
            | Op::F32ConvertI64S
            | Op::F32ConvertI64U
            | Op::F32ReinterpretI32
            | Op::F64PromoteF32 => Some(ValType::F32),
            Op::F32Eq | Op::F32Ne | Op::F32Lt | Op::F32Gt | Op::F32Le | Op::F32Ge => {
                Some(ValType::I32)
            }
            Op::I32TruncF32S | Op::I32TruncF32U | Op::I32ReinterpretF32 => Some(ValType::I32),
            Op::I64TruncF32S | Op::I64TruncF32U => Some(ValType::I64),
            Op::F32DemoteF64 => Some(ValType::F32),
            Op::F64Const(_)
            | Op::F64ConvertI32S
            | Op::F64ConvertI32U
            | Op::F64ConvertI64S
            | Op::F64ConvertI64U
            | Op::F64ReinterpretI64
            | Op::F64Add
            | Op::F64Sub
            | Op::F64Mul
            | Op::F64Div
            | Op::F64Min
            | Op::F64Max
            | Op::F64Abs
            | Op::F64Neg
            | Op::F64Sqrt
            | Op::F64Ceil
            | Op::F64Floor
            | Op::F64Trunc
            | Op::F64Nearest => Some(ValType::F64),
            Op::F64Eq | Op::F64Ne | Op::F64Lt | Op::F64Gt | Op::F64Le | Op::F64Ge => {
                Some(ValType::I32)
            }
        }
    }
}

/// One decoded instruction with its body offset and, when it produces a value,
/// that value's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instr {
    pub op: Op,
    /// Type produced by the instruction, or `None`.
    pub result: Option<ValType>,
    /// Offset of the opcode in the function body.
    pub wasm_offset: usize,
}

/// A lowered function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweredFunction {
    /// Little-endian AArch64 code.
    pub bytes: Vec<u8>,
    /// Frame the code was emitted for.
    pub layout: FrameLayout,
    /// Parameter types, in order.
    pub params: Vec<ValType>,
    /// Local types, parameters first.
    pub local_types: Vec<ValType>,
    /// Result type, if any.
    pub result: Option<ValType>,
    /// Decoded instructions, for the reference evaluator and tests.
    pub instructions: Vec<Instr>,
    /// Byte offset of each decoded instruction's first machine word.
    pub code_offsets: Vec<usize>,
    /// Pre-instruction operand and local state for each decoded instruction.
    pub instruction_maps: Vec<StackMap>,
    /// Emitted trap sites.
    pub traps: Vec<TrapSite>,
    /// Emitted direct call sites.
    pub calls: Vec<CallSite>,
    /// Emitted checked indirect call sites.
    pub call_indirects: Vec<CallIndirectSite>,
    /// Emitted `memory.grow` helper sites.
    pub growths: Vec<GrowthSite>,
    /// Emitted loop headers.
    pub loops: Vec<LoopSite>,
    /// Precise returns and traps with live-value maps.
    pub exits: Vec<ExitSite>,
    /// Highest operand-stack depth seen.
    pub max_stack: u32,
    /// Register-to-slot spills emitted while lowering.
    pub spills: u32,
}

impl LoweredFunction {
    /// Number of emitted AArch64 words.
    #[must_use]
    pub fn code_words(&self) -> usize {
        self.bytes.len() / 4
    }

    /// Wasm offset of the decoded instruction containing machine byte `pc`.
    #[must_use]
    pub fn wasm_offset_at(&self, pc: usize) -> Option<usize> {
        let index = self.code_offsets.iter().rposition(|&offset| offset <= pc)?;
        self.instructions.get(index).map(|instr| instr.wasm_offset)
    }
}

/// A module-level dispatch plan: every defined function plus its function
/// exports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModulePlan {
    /// Lowered defined functions, indexed by defined-function index.
    pub functions: Vec<LoweredFunction>,
    /// Function exports, in module order.
    pub exports: Vec<ExportEntry>,
}

/// One exported Wasm function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportEntry {
    /// Export name.
    pub name: String,
    /// Defined-function index.
    pub function: u32,
}

impl ModulePlan {
    /// Returns the lowered function at a defined-function index.
    #[must_use]
    pub fn function(&self, index: u32) -> Option<&LoweredFunction> {
        self.functions.get(index as usize)
    }

    /// Returns the lowered function exported under `name`.
    #[must_use]
    pub fn export(&self, name: &str) -> Option<&LoweredFunction> {
        self.export_index(name)
            .and_then(|index| self.function(index))
    }

    /// Total emitted code size across defined functions, in words.
    #[must_use]
    pub fn code_size(&self) -> usize {
        self.functions.iter().map(LoweredFunction::code_words).sum()
    }

    /// Returns the defined-function index exported under `name`.
    #[must_use]
    pub fn export_index(&self, name: &str) -> Option<u32> {
        self.exports
            .iter()
            .find(|export| export.name == name)
            .map(|export| export.function)
    }
}

/// Lowers every defined function and records its function exports. Each call
/// site is checked against the callee's signature before the plan is returned.
pub fn lower_module(module: &Module<'_>, bytes: &[u8]) -> Result<ModulePlan, LowerError> {
    let mut functions = Vec::with_capacity(module.function_bodies.len());
    for index in 0..module.function_bodies.len() {
        functions.push(lower_function(module, bytes, index)?);
    }
    for caller in &functions {
        for call in &caller.calls {
            let callee = functions
                .get(call.callee as usize)
                .ok_or(LowerError::Invalid("call target out of range"))?;
            if call.arguments as usize != callee.params.len() {
                return Err(LowerError::Invalid("call argument count mismatch"));
            }
            if call.result != callee.result {
                return Err(LowerError::Invalid("call result type mismatch"));
            }
        }
    }
    let mut exports = Vec::new();
    for export in &module.exports {
        if export.kind != ExternalKind::Func {
            continue;
        }
        let index = export.index as usize;
        if index < module.imported_function_count {
            continue;
        }
        let defined = index - module.imported_function_count;
        if defined >= functions.len() {
            return Err(LowerError::Invalid("export target out of range"));
        }
        exports.push(ExportEntry {
            name: export.name.to_string(),
            function: defined as u32,
        });
    }
    Ok(ModulePlan { functions, exports })
}

/// Lowers function `index` (among the module's own functions) of an already
/// parsed and validated module. `bytes` must be the input `module` came from.
pub fn lower_function(
    module: &Module<'_>,
    bytes: &[u8],
    index: usize,
) -> Result<LoweredFunction, LowerError> {
    let body = module
        .function_bodies
        .get(index)
        .and_then(|range| bytes.get(range.clone()))
        .ok_or(LowerError::Invalid("function body is outside the module"))?;
    let function_type = module
        .function_types
        .get(module.imported_function_count + index)
        .and_then(|&ty| module.type_signatures.get(ty as usize))
        .ok_or(LowerError::Invalid("function has no signature"))?;
    let params = &function_type.params;
    let results = &function_type.results;
    if results.len() > 1 {
        return Err(LowerError::Unsupported("multiple results"));
    }
    let mut locals = Vec::with_capacity(params.len());
    for &param in params {
        locals.push(lowerable(param)?);
    }
    let result = results.first().copied().map(lowerable).transpose()?;

    let mut reader = Reader::new(body);
    let groups = reader
        .parse_var_uint32()
        .ok_or(LowerError::Invalid("local groups count"))?;
    for _ in 0..groups {
        let count = reader
            .parse_var_uint32()
            .ok_or(LowerError::Invalid("local count"))?;
        let ty = local_type(&mut reader)?;
        let total = locals.len() as u64 + u64::from(count);
        if total > MAX_LOCALS as u64 {
            return Err(LowerError::Unsupported("too many locals"));
        }
        locals.extend(std::iter::repeat_n(ty, count as usize));
    }

    let callees = (0..module.function_bodies.len())
        .map(|index| {
            let type_index = module
                .function_types
                .get(module.imported_function_count + index)
                .copied()
                .ok_or(LowerError::Invalid("function type missing"))?;
            let signature = module
                .type_signatures
                .get(type_index as usize)
                .ok_or(LowerError::Invalid("function signature missing"))?;
            Ok(FunctionSig {
                params: signature.params.clone(),
                results: signature.results.clone(),
            })
        })
        .collect::<Result<Vec<_>, LowerError>>()?;
    let types = module
        .type_signatures
        .iter()
        .map(|signature| FunctionSig {
            params: signature.params.clone(),
            results: signature.results.clone(),
        })
        .collect::<Vec<_>>();
    let (instructions, max_stack, join_slots, reachable) = decode(
        &mut reader,
        &locals,
        result,
        &callees,
        &types,
        module.imported_function_count,
    )?;
    let layout = FrameLayout::with_joins(locals.len() as u32, max_stack, join_slots);
    let mut enc = AArch64Encoder::new();
    emit_prologue(&mut enc, &layout)?;
    check_numeric_params(params)?;
    let mut integer_params = 0u8;
    let mut float_params = 0u8;
    for (index, &param) in params.iter().enumerate() {
        let slot = layout.local_offset(index as u32);
        match param {
            ValType::I32 | ValType::I64 => {
                let reg = Gpr::new(2 + integer_params)
                    .ok_or(LowerError::Unsupported("more than six integer parameters"))?;
                store_slot(&mut enc, &layout, slot, reg)?;
                integer_params += 1;
            }
            ValType::F32 | ValType::F64 => {
                let fpr = Fpr::new(float_params)
                    .ok_or(LowerError::Unsupported("more than eight float parameters"))?;
                let size = if param == ValType::F32 {
                    MemSize::W
                } else {
                    MemSize::X
                };
                store_fp_slot(&mut enc, &layout, slot, fpr, size)?;
                float_params += 1;
            }
            _ => return Err(LowerError::Unsupported("non-numeric parameter")),
        }
    }
    let mut emitter = Emitter {
        enc,
        layout,
        result,
        values: Vec::new(),
        free: ALLOCATABLE.iter().rev().copied().collect(),
        free_fp: [
            Fpr::D7,
            Fpr::D6,
            Fpr::D5,
            Fpr::D4,
            Fpr::D3,
            Fpr::D2,
            Fpr::D1,
            Fpr::D0,
        ]
        .into_iter()
        .collect(),
        traps: Vec::new(),
        calls: Vec::new(),
        call_indirects: Vec::new(),
        growths: Vec::new(),
        loops: Vec::new(),
        exits: Vec::new(),
        spills: 0,
        labels: std::collections::BTreeMap::new(),
    };
    let mut code_offsets = Vec::with_capacity(instructions.len());
    let mut instruction_maps = Vec::with_capacity(instructions.len());
    for (index, instr) in instructions.iter().enumerate() {
        code_offsets.push(emitter.enc.len());
        instruction_maps.push(emitter.stack_map(0));
        emitter.emit(index, instr)?;
    }
    if reachable {
        emitter.finish(result, reachable)?;
    }
    emitter
        .enc
        .resolve_labels()
        .map_err(|_| LowerError::Invalid("branch labels"))?;
    Ok(LoweredFunction {
        bytes: emitter.enc.into_bytes(),
        layout,
        params: params.to_vec(),
        local_types: locals.clone(),
        result,
        instructions,
        code_offsets,
        instruction_maps,
        traps: emitter.traps,
        calls: emitter.calls,
        call_indirects: emitter.call_indirects,
        growths: emitter.growths,
        loops: emitter.loops,
        exits: emitter.exits,
        max_stack,
        spills: emitter.spills,
    })
}

fn lowerable(value: ValType) -> Result<ValType, LowerError> {
    match value {
        ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64 => Ok(value),
        _ => Err(LowerError::Unsupported("non-numeric value type")),
    }
}

fn local_type(reader: &mut Reader<'_>) -> Result<ValType, LowerError> {
    let byte = reader
        .parse_int7()
        .ok_or(LowerError::Invalid("local type"))?;
    match byte {
        -1 => Ok(ValType::I32),
        -2 => Ok(ValType::I64),
        -3 => Ok(ValType::F32),
        -4 => Ok(ValType::F64),
        _ => Err(LowerError::Unsupported("unsupported local type")),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ControlKind {
    Block,
    Loop,
    If,
    Else,
}

struct Control {
    kind: ControlKind,
    /// Index of the `Block`/`Loop`/`If` instruction.
    index: usize,
    /// Operand-stack height at entry.
    base: usize,
    /// Declared result type.
    result: Option<ValType>,
    /// Dedicated frame slot branches write the result to.
    join: u32,
    /// For an `if`, whether the then arm reaches the `else`.
    then_reachable: bool,
    /// Whether a branch targets this control's end.
    end_targeted: bool,
}

struct FunctionSig {
    params: Vec<ValType>,
    results: Vec<ValType>,
}

fn block_result(block_type: i8) -> Result<Option<ValType>, LowerError> {
    match block_type {
        -64 => Ok(None),
        -1 => Ok(Some(ValType::I32)),
        -2 => Ok(Some(ValType::I64)),
        -3 => Ok(Some(ValType::F32)),
        -4 => Ok(Some(ValType::F64)),
        _ => Err(LowerError::Unsupported("unsupported block type")),
    }
}

fn patch_control_end(op: &mut Op, target: usize) {
    match op {
        Op::Block { end } | Op::Loop { end, .. } | Op::If { end, .. } => *end = target,
        _ => {}
    }
}

fn decode(
    reader: &mut Reader<'_>,
    locals: &[ValType],
    result: Option<ValType>,
    callees: &[FunctionSig],
    types: &[FunctionSig],
    imported_functions: usize,
) -> Result<(Vec<Instr>, u32, u32, bool), LowerError> {
    let mut stack: Vec<ValType> = Vec::new();
    let mut instructions: Vec<Instr> = Vec::new();
    let mut controls: Vec<Control> = Vec::new();
    let mut pending: Vec<(usize, usize)> = Vec::new();
    let mut max_stack = 0u32;
    let mut joins = 0u32;
    let mut reachable = true;
    loop {
        let offset = reader.offset();
        let opcode = reader
            .parse_uint8()
            .ok_or(LowerError::Invalid("missing end"))?;
        if opcode == 0x0b {
            let Some(control) = controls.pop() else {
                if reachable {
                    if let Some(expected) = result {
                        pop(&mut stack, expected)?;
                    }
                    if !stack.is_empty() {
                        return Err(LowerError::Invalid("extra values at function end"));
                    }
                }
                break;
            };
            let arity = usize::from(control.result.is_some());
            let fallthrough = reachable;
            if fallthrough {
                if stack.len() != control.base + arity {
                    return Err(LowerError::Invalid("block stack height"));
                }
                if let Some(expected) = control.result
                    && stack.last() != Some(&expected)
                {
                    return Err(LowerError::Invalid("block result type"));
                }
            }
            let end_index = instructions.len();
            let target = if control.kind == ControlKind::If {
                // An `if` without an `else` and without a result: a synthetic
                // else lets the false arm skip the then body.
                let target = end_index + 2;
                if let Op::If { else_target, .. } = &mut instructions[control.index].op {
                    *else_target = end_index;
                }
                instructions.push(Instr {
                    op: Op::Else {
                        end: target,
                        base: control.base as u32,
                        result: control.result,
                        join: control.join,
                        fallthrough,
                    },
                    result: None,
                    wasm_offset: offset,
                });
                instructions.push(Instr {
                    op: Op::End {
                        base: control.base as u32,
                        result: control.result,
                        join: control.join,
                        fallthrough: true,
                        live: true,
                    },
                    result: None,
                    wasm_offset: offset,
                });
                target
            } else {
                let target = end_index + 1;
                patch_control_end(&mut instructions[control.index].op, target);
                if let Op::If { else_target, .. } = instructions[control.index].op
                    && let Some(else_instr) = instructions.get_mut(else_target)
                    && let Op::Else { end, .. } = &mut else_instr.op
                {
                    *end = target;
                }
                let live = fallthrough || control.end_targeted || control.then_reachable;
                instructions.push(Instr {
                    op: Op::End {
                        base: control.base as u32,
                        result: control.result,
                        join: control.join,
                        fallthrough,
                        live,
                    },
                    result: None,
                    wasm_offset: offset,
                });
                target
            };
            let closed_index = controls.len();
            for &(instr_index, control_index) in &pending {
                if control_index == closed_index {
                    match &mut instructions[instr_index].op {
                        Op::Br { target: site, .. } | Op::BrIf { target: site, .. } => {
                            *site = target;
                        }
                        _ => {}
                    }
                }
            }
            pending.retain(|&(_, control_index)| control_index != closed_index);
            let live = if control.kind == ControlKind::If {
                // The synthetic else makes the false arm live.
                true
            } else {
                fallthrough || control.end_targeted || control.then_reachable
            };
            reachable = live;
            stack.truncate(control.base);
            if live && let Some(ty) = control.result {
                stack.push(ty);
            }
            max_stack = max_stack.max(stack.len() as u32);
            continue;
        }
        if opcode == 0x05 {
            let Some(control) = controls.last_mut() else {
                return Err(LowerError::Invalid("else without if"));
            };
            if control.kind != ControlKind::If {
                return Err(LowerError::Invalid("else without if"));
            }
            let arity = usize::from(control.result.is_some());
            let fallthrough = reachable;
            if fallthrough {
                if stack.len() != control.base + arity {
                    return Err(LowerError::Invalid("else stack height"));
                }
                if let Some(expected) = control.result
                    && stack.last() != Some(&expected)
                {
                    return Err(LowerError::Invalid("else result type"));
                }
            }
            control.kind = ControlKind::Else;
            control.then_reachable = fallthrough;
            let (index, base, result, join) =
                (control.index, control.base, control.result, control.join);
            let else_index = instructions.len();
            if let Op::If { else_target, .. } = &mut instructions[index].op {
                *else_target = else_index;
            }
            instructions.push(Instr {
                op: Op::Else {
                    end: usize::MAX,
                    base: base as u32,
                    result,
                    join,
                    fallthrough,
                },
                result: None,
                wasm_offset: offset,
            });
            reachable = true;
            stack.truncate(base);
            continue;
        }
        if matches!(opcode, 0x02..=0x04) {
            if !reachable {
                return Err(LowerError::Unsupported("control after branch"));
            }
            if opcode == 0x04 {
                pop(&mut stack, ValType::I32)?;
            }
            let block_type = reader
                .parse_int7()
                .ok_or(LowerError::Invalid("block type"))?;
            let declared = block_result(block_type)?;
            let kind = match opcode {
                0x02 => ControlKind::Block,
                0x03 => ControlKind::Loop,
                _ => ControlKind::If,
            };
            let index = instructions.len();
            let base = stack.len();
            let join = joins;
            joins += 1;
            let op = match kind {
                ControlKind::Block => Op::Block { end: usize::MAX },
                ControlKind::Loop => Op::Loop {
                    start: index + 1,
                    end: usize::MAX,
                },
                ControlKind::If => Op::If {
                    else_target: usize::MAX,
                    end: usize::MAX,
                },
                ControlKind::Else => unreachable!(),
            };
            instructions.push(Instr {
                op,
                result: None,
                wasm_offset: offset,
            });
            controls.push(Control {
                kind,
                index,
                base,
                result: declared,
                join,
                then_reachable: false,
                end_targeted: false,
            });
            continue;
        }
        if !reachable {
            skip_dead(reader, opcode)?;
            continue;
        }
        if matches!(opcode, 0x0c | 0x0d) {
            let depth = reader
                .parse_var_uint32()
                .ok_or(LowerError::Invalid("branch depth"))? as usize;
            if depth >= controls.len() {
                return Err(LowerError::Invalid("branch depth out of range"));
            }
            let target_index = controls.len() - 1 - depth;
            let (kind, target_base, target_result, target_join, target_start) = {
                let control = &controls[target_index];
                (
                    control.kind,
                    control.base,
                    control.result,
                    control.join,
                    control.index + 1,
                )
            };
            let arity = if kind == ControlKind::Loop {
                0
            } else {
                usize::from(target_result.is_some())
            };
            if opcode == 0x0d {
                pop(&mut stack, ValType::I32)?;
            }
            if stack.len() < arity {
                return Err(LowerError::Invalid("branch stack underflow"));
            }
            if arity == 1
                && let Some(expected) = target_result
                && stack.last() != Some(&expected)
            {
                return Err(LowerError::Invalid("branch value type"));
            }
            let value = if arity == 1 { target_result } else { None };
            let target = if kind == ControlKind::Loop {
                target_start
            } else {
                controls[target_index].end_targeted = true;
                usize::MAX
            };
            let current_base = controls.last().map_or(0, |control| control.base as u32);
            let instruction_index = instructions.len();
            instructions.push(Instr {
                op: if opcode == 0x0d {
                    Op::BrIf {
                        target,
                        value,
                        join: target_join,
                        target_base: target_base as u32,
                    }
                } else {
                    Op::Br {
                        target,
                        value,
                        join: target_join,
                        base: current_base,
                        target_base: target_base as u32,
                    }
                },
                result: None,
                wasm_offset: offset,
            });
            if target == usize::MAX {
                pending.push((instruction_index, target_index));
            }
            if opcode == 0x0c {
                reachable = false;
            }
            continue;
        }
        let instr = match opcode {
            0x00 => {
                reachable = false;
                Instr {
                    op: Op::Unreachable,
                    result: None,
                    wasm_offset: offset,
                }
            }
            0x01 => continue,
            0x0f => {
                if let Some(expected) = result {
                    pop(&mut stack, expected)?;
                }
                reachable = false;
                Instr {
                    op: Op::Return,
                    result: None,
                    wasm_offset: offset,
                }
            }
            0x11 => {
                let type_index = reader
                    .parse_var_uint32()
                    .ok_or(LowerError::Invalid("call_indirect type"))?;
                let table_index = reader
                    .parse_var_uint32()
                    .ok_or(LowerError::Invalid("call_indirect table"))?;
                if table_index != 0 {
                    return Err(LowerError::Unsupported("multiple tables"));
                }
                let signature = types
                    .get(type_index as usize)
                    .ok_or(LowerError::Invalid("call_indirect type out of range"))?;
                check_numeric_params(&signature.params)?;
                if signature.results.len() > 1 {
                    return Err(LowerError::Unsupported("multiple call_indirect results"));
                }
                pop(&mut stack, ValType::I32)?;
                for &param in signature.params.iter().rev() {
                    pop(&mut stack, param)?;
                }
                let result = signature.results.first().copied();
                if let Some(ty) = result {
                    stack.push(ty);
                }
                Instr {
                    op: Op::CallIndirect {
                        type_index,
                        table_index,
                        arguments: signature.params.len() as u32,
                        result,
                    },
                    result,
                    wasm_offset: offset,
                }
            }
            0x13 => {
                let _ = reader.parse_var_uint32();
                let _ = reader.parse_var_uint32();
                return Err(LowerError::IndirectCall {
                    wasm_offset: offset,
                });
            }
            0x10 => {
                let index = reader
                    .parse_var_uint32()
                    .ok_or(LowerError::Invalid("call target"))?
                    as usize;
                if index < imported_functions {
                    return Err(LowerError::Unsupported("imported function call"));
                }
                let defined = index - imported_functions;
                let signature = callees
                    .get(defined)
                    .ok_or(LowerError::Invalid("call target out of range"))?;
                check_numeric_params(&signature.params)?;
                if signature.results.len() > 1 {
                    return Err(LowerError::Unsupported("multiple call results"));
                }
                for &param in signature.params.iter().rev() {
                    pop(&mut stack, param)?;
                }
                let result = signature.results.first().copied();
                if let Some(ty) = result {
                    stack.push(ty);
                }
                Instr {
                    op: Op::Call {
                        callee: defined as u32,
                        arguments: signature.params.len() as u32,
                        result,
                    },
                    result,
                    wasm_offset: offset,
                }
            }
            0x1a => {
                stack.pop().ok_or(LowerError::Invalid("drop underflow"))?;
                Instr {
                    op: Op::Drop,
                    result: None,
                    wasm_offset: offset,
                }
            }
            0x1b | 0x1c => {
                let ty = if opcode == 0x1c {
                    let count = reader
                        .parse_var_uint32()
                        .ok_or(LowerError::Invalid("typed select count"))?;
                    if count != 1 {
                        return Err(LowerError::Unsupported("typed select arity"));
                    }
                    local_type(reader)?
                } else {
                    ValType::I32
                };
                pop(&mut stack, ValType::I32)?;
                let rhs = stack.pop().ok_or(LowerError::Invalid("select underflow"))?;
                let lhs = stack.pop().ok_or(LowerError::Invalid("select underflow"))?;
                if lhs != rhs {
                    return Err(LowerError::Invalid("select type mismatch"));
                }
                let ty = if opcode == 0x1b { lhs } else { ty };
                if !matches!(
                    ty,
                    ValType::I32 | ValType::I64 | ValType::F32 | ValType::F64
                ) {
                    return Err(LowerError::Unsupported("select type"));
                }
                stack.push(ty);
                Instr {
                    op: Op::Select(ty),
                    result: Some(ty),
                    wasm_offset: offset,
                }
            }
            0x20..=0x22 => {
                let index = reader
                    .parse_var_uint32()
                    .ok_or(LowerError::Invalid("local index"))?;
                let ty = *locals
                    .get(index as usize)
                    .ok_or(LowerError::Invalid("local index out of range"))?;
                let op = match opcode {
                    0x20 => {
                        stack.push(ty);
                        Op::LocalGet(index)
                    }
                    0x21 => {
                        pop(&mut stack, ty)?;
                        Op::LocalSet(index)
                    }
                    _ => {
                        pop(&mut stack, ty)?;
                        stack.push(ty);
                        Op::LocalTee(index)
                    }
                };
                Instr {
                    op,
                    result: (opcode == 0x20).then_some(ty),
                    wasm_offset: offset,
                }
            }
            0x41 => {
                let value = reader
                    .parse_var_int32()
                    .ok_or(LowerError::Invalid("i32.const"))?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::I32Const(value),
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0x42 => {
                let value = reader
                    .parse_var_int64()
                    .ok_or(LowerError::Invalid("i64.const"))?;
                stack.push(ValType::I64);
                Instr {
                    op: Op::I64Const(value),
                    result: Some(ValType::I64),
                    wasm_offset: offset,
                }
            }
            0x43 => {
                let bits = reader
                    .parse_uint32()
                    .ok_or(LowerError::Invalid("f32.const"))?;
                stack.push(ValType::F32);
                Instr {
                    op: Op::F32Const(bits),
                    result: Some(ValType::F32),
                    wasm_offset: offset,
                }
            }
            0xa8 => {
                pop(&mut stack, ValType::F32)?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::I32TruncF32S,
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0xa9 => {
                pop(&mut stack, ValType::F32)?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::I32TruncF32U,
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0xae => {
                pop(&mut stack, ValType::F32)?;
                stack.push(ValType::I64);
                Instr {
                    op: Op::I64TruncF32S,
                    result: Some(ValType::I64),
                    wasm_offset: offset,
                }
            }
            0xaf => {
                pop(&mut stack, ValType::F32)?;
                stack.push(ValType::I64);
                Instr {
                    op: Op::I64TruncF32U,
                    result: Some(ValType::I64),
                    wasm_offset: offset,
                }
            }
            0xb2 => {
                pop(&mut stack, ValType::I32)?;
                stack.push(ValType::F32);
                Instr {
                    op: Op::F32ConvertI32S,
                    result: Some(ValType::F32),
                    wasm_offset: offset,
                }
            }
            0xb3 => {
                pop(&mut stack, ValType::I32)?;
                stack.push(ValType::F32);
                Instr {
                    op: Op::F32ConvertI32U,
                    result: Some(ValType::F32),
                    wasm_offset: offset,
                }
            }
            0xb4 => {
                pop(&mut stack, ValType::I64)?;
                stack.push(ValType::F32);
                Instr {
                    op: Op::F32ConvertI64S,
                    result: Some(ValType::F32),
                    wasm_offset: offset,
                }
            }
            0xb5 => {
                pop(&mut stack, ValType::I64)?;
                stack.push(ValType::F32);
                Instr {
                    op: Op::F32ConvertI64U,
                    result: Some(ValType::F32),
                    wasm_offset: offset,
                }
            }
            0xb6 => {
                pop(&mut stack, ValType::F64)?;
                stack.push(ValType::F32);
                Instr {
                    op: Op::F32DemoteF64,
                    result: Some(ValType::F32),
                    wasm_offset: offset,
                }
            }
            0xbb => {
                pop(&mut stack, ValType::F32)?;
                stack.push(ValType::F64);
                Instr {
                    op: Op::F64PromoteF32,
                    result: Some(ValType::F64),
                    wasm_offset: offset,
                }
            }
            0xbc => {
                pop(&mut stack, ValType::F32)?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::I32ReinterpretF32,
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0xbe => {
                pop(&mut stack, ValType::I32)?;
                stack.push(ValType::F32);
                Instr {
                    op: Op::F32ReinterpretI32,
                    result: Some(ValType::F32),
                    wasm_offset: offset,
                }
            }
            0x28..=0x3e => {
                let mem_offset = memarg(reader)?;
                if let Some((size, op, result)) = load_info(opcode) {
                    pop(&mut stack, ValType::I32)?;
                    stack.push(result);
                    Instr {
                        op: Op::Load {
                            size,
                            op,
                            result,
                            offset: mem_offset,
                        },
                        result: Some(result),
                        wasm_offset: offset,
                    }
                } else if let Some((size, value)) = store_info(opcode) {
                    pop(&mut stack, value)?;
                    pop(&mut stack, ValType::I32)?;
                    Instr {
                        op: Op::Store {
                            size,
                            value,
                            offset: mem_offset,
                        },
                        result: None,
                        wasm_offset: offset,
                    }
                } else {
                    return Err(LowerError::Unsupported("floating-point load or store"));
                }
            }
            0x3f => {
                let index = reader
                    .parse_var_uint32()
                    .ok_or(LowerError::Invalid("memory index"))?;
                if index != 0 {
                    return Err(LowerError::Unsupported("multiple memories"));
                }
                stack.push(ValType::I32);
                Instr {
                    op: Op::MemorySize,
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0x40 => {
                let index = reader
                    .parse_var_uint32()
                    .ok_or(LowerError::Invalid("memory index"))?;
                if index != 0 {
                    return Err(LowerError::Unsupported("multiple memories"));
                }
                pop(&mut stack, ValType::I32)?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::MemoryGrow,
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            opcode if (0x5b..=0x60).contains(&opcode) || (0x8b..=0x97).contains(&opcode) => {
                decode_f32_numeric(opcode, &mut stack, offset)?
            }
            opcode if (0x61..=0x66).contains(&opcode) || (0x99..=0xa6).contains(&opcode) => {
                decode_f64_numeric(opcode, &mut stack, offset)?
            }
            0x44 => {
                let bits = reader
                    .parse_uint64()
                    .ok_or(LowerError::Invalid("f64.const"))?;
                stack.push(ValType::F64);
                Instr {
                    op: Op::F64Const(bits),
                    result: Some(ValType::F64),
                    wasm_offset: offset,
                }
            }
            0xaa => {
                pop(&mut stack, ValType::F64)?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::I32TruncF64S,
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0xab => {
                pop(&mut stack, ValType::F64)?;
                stack.push(ValType::I32);
                Instr {
                    op: Op::I32TruncF64U,
                    result: Some(ValType::I32),
                    wasm_offset: offset,
                }
            }
            0xb0 => {
                pop(&mut stack, ValType::F64)?;
                stack.push(ValType::I64);
                Instr {
                    op: Op::I64TruncF64S,
                    result: Some(ValType::I64),
                    wasm_offset: offset,
                }
            }
            0xb1 => {
                pop(&mut stack, ValType::F64)?;
                stack.push(ValType::I64);
                Instr {
                    op: Op::I64TruncF64U,
                    result: Some(ValType::I64),
                    wasm_offset: offset,
                }
            }
            0xb7 => {
                pop(&mut stack, ValType::I32)?;
                stack.push(ValType::F64);
                Instr {
                    op: Op::F64ConvertI32S,
                    result: Some(ValType::F64),
                    wasm_offset: offset,
                }
            }
            0xb8 => {
                pop(&mut stack, ValType::I32)?;
                stack.push(ValType::F64);
                Instr {
                    op: Op::F64ConvertI32U,
                    result: Some(ValType::F64),
                    wasm_offset: offset,
                }
            }
            0xb9 => {
                pop(&mut stack, ValType::I64)?;
                stack.push(ValType::F64);
                Instr {
                    op: Op::F64ConvertI64S,
                    result: Some(ValType::F64),
                    wasm_offset: offset,
                }
            }
            0xba => {
                pop(&mut stack, ValType::I64)?;
                stack.push(ValType::F64);
                Instr {
                    op: Op::F64ConvertI64U,
                    result: Some(ValType::F64),
                    wasm_offset: offset,
                }
            }
            0xbd => {
                pop(&mut stack, ValType::F64)?;
                stack.push(ValType::I64);
                Instr {
                    op: Op::I64ReinterpretF64,
                    result: Some(ValType::I64),
                    wasm_offset: offset,
                }
            }
            0xbf => {
                pop(&mut stack, ValType::I64)?;
                stack.push(ValType::F64);
                Instr {
                    op: Op::F64ReinterpretI64,
                    result: Some(ValType::F64),
                    wasm_offset: offset,
                }
            }
            opcode => decode_numeric(opcode, &mut stack, offset)?,
        };
        max_stack = max_stack.max(stack.len() as u32);
        instructions.push(instr);
    }
    Ok((instructions, max_stack, joins, reachable))
}

fn memarg(reader: &mut Reader<'_>) -> Result<u32, LowerError> {
    let alignment = reader
        .parse_var_uint32()
        .ok_or(LowerError::Invalid("memory alignment"))?;
    if alignment & 0x40 != 0 {
        let index = reader
            .parse_var_uint32()
            .ok_or(LowerError::Invalid("memory index"))?;
        if index != 0 {
            return Err(LowerError::Unsupported("multiple memories"));
        }
    }
    let offset = reader
        .parse_var_uint64()
        .ok_or(LowerError::Invalid("memory offset"))?;
    if offset > u64::from(u32::MAX) {
        return Err(LowerError::Unsupported("64-bit memory offset"));
    }
    Ok(offset as u32)
}

fn skip_dead(reader: &mut Reader<'_>, opcode: u8) -> Result<(), LowerError> {
    match opcode {
        0x00 | 0x01 | 0x0f | 0x1a => Ok(()),
        0x0c | 0x0d | 0x20..=0x22 => {
            let _ = reader.parse_var_uint32();
            Ok(())
        }
        0x28..=0x3e => {
            let _ = memarg(reader);
            Ok(())
        }
        0x3f | 0x40 => {
            let _ = reader.parse_var_uint32();
            Ok(())
        }
        0x10 => {
            let _ = reader.parse_var_uint32();
            Ok(())
        }
        0x11 | 0x13 => {
            let _ = reader.parse_var_uint32();
            let _ = reader.parse_var_uint32();
            Ok(())
        }
        0x1b => Ok(()),
        0x1c => {
            let count = reader.parse_var_uint32().unwrap_or(0);
            for _ in 0..count {
                let _ = reader.parse_int7();
            }
            Ok(())
        }
        0x41 => {
            let _ = reader.parse_var_int32();
            Ok(())
        }
        0x43 => {
            let _ = reader.parse_uint32();
            Ok(())
        }
        0x44 => {
            let _ = reader.parse_uint64();
            Ok(())
        }
        0xaa..=0xbf => Ok(()),
        0x42 => {
            let _ = reader.parse_var_int64();
            Ok(())
        }
        opcode if (0x45..=0x8a).contains(&opcode) => Ok(()),
        _ => Err(LowerError::Unsupported("instruction after branch")),
    }
}

fn load_info(opcode: u8) -> Option<(MemSize, MemOp, ValType)> {
    Some(match opcode {
        0x28 => (MemSize::W, MemOp::Load, ValType::I32),
        0x29 => (MemSize::X, MemOp::Load, ValType::I64),
        0x2a => (MemSize::W, MemOp::Load, ValType::F32),
        0x2b => (MemSize::X, MemOp::Load, ValType::F64),
        0x2c => (MemSize::B, MemOp::LoadSigned, ValType::I32),
        0x2d => (MemSize::B, MemOp::Load, ValType::I32),
        0x2e => (MemSize::H, MemOp::LoadSigned, ValType::I32),
        0x2f => (MemSize::H, MemOp::Load, ValType::I32),
        0x30 => (MemSize::B, MemOp::LoadSignedTo64, ValType::I64),
        0x31 => (MemSize::B, MemOp::Load, ValType::I64),
        0x32 => (MemSize::H, MemOp::LoadSignedTo64, ValType::I64),
        0x33 => (MemSize::H, MemOp::Load, ValType::I64),
        0x34 => (MemSize::W, MemOp::LoadSigned, ValType::I64),
        0x35 => (MemSize::W, MemOp::Load, ValType::I64),
        _ => return None,
    })
}

fn store_info(opcode: u8) -> Option<(MemSize, ValType)> {
    Some(match opcode {
        0x36 => (MemSize::W, ValType::I32),
        0x37 => (MemSize::X, ValType::I64),
        0x38 => (MemSize::W, ValType::F32),
        0x39 => (MemSize::X, ValType::F64),
        0x3a => (MemSize::B, ValType::I32),
        0x3b => (MemSize::H, ValType::I32),
        0x3c => (MemSize::B, ValType::I64),
        0x3d => (MemSize::H, ValType::I64),
        0x3e => (MemSize::W, ValType::I64),
        _ => return None,
    })
}

fn check_numeric_params(params: &[ValType]) -> Result<(), LowerError> {
    let mut integers = 0usize;
    let mut floats = 0usize;
    for &ty in params {
        match ty {
            ValType::I32 | ValType::I64 => integers += 1,
            ValType::F32 | ValType::F64 => floats += 1,
            _ => return Err(LowerError::Unsupported("non-numeric parameter")),
        }
    }
    if integers > 6 || floats > 8 {
        return Err(LowerError::Unsupported("too many parameters"));
    }
    Ok(())
}

fn decode_f32_numeric(
    opcode: u8,
    stack: &mut Vec<ValType>,
    offset: usize,
) -> Result<Instr, LowerError> {
    use Op::*;
    let (op, operand, result, unary) = match opcode {
        0x5b => (F32Eq, ValType::F32, ValType::I32, false),
        0x5c => (F32Ne, ValType::F32, ValType::I32, false),
        0x5d => (F32Lt, ValType::F32, ValType::I32, false),
        0x5e => (F32Gt, ValType::F32, ValType::I32, false),
        0x5f => (F32Le, ValType::F32, ValType::I32, false),
        0x60 => (F32Ge, ValType::F32, ValType::I32, false),
        0x8b => (F32Abs, ValType::F32, ValType::F32, true),
        0x8c => (F32Neg, ValType::F32, ValType::F32, true),
        0x8d => (F32Ceil, ValType::F32, ValType::F32, true),
        0x8e => (F32Floor, ValType::F32, ValType::F32, true),
        0x8f => (F32Trunc, ValType::F32, ValType::F32, true),
        0x90 => (F32Nearest, ValType::F32, ValType::F32, true),
        0x91 => (F32Sqrt, ValType::F32, ValType::F32, true),
        0x92 => (F32Add, ValType::F32, ValType::F32, false),
        0x93 => (F32Sub, ValType::F32, ValType::F32, false),
        0x94 => (F32Mul, ValType::F32, ValType::F32, false),
        0x95 => (F32Div, ValType::F32, ValType::F32, false),
        0x96 => (F32Min, ValType::F32, ValType::F32, false),
        0x97 => (F32Max, ValType::F32, ValType::F32, false),
        _ => return Err(LowerError::Unsupported("f32.copysign")),
    };
    if unary {
        pop(stack, operand)?;
    } else {
        pop(stack, operand)?;
        pop(stack, operand)?;
    }
    stack.push(result);
    Ok(Instr {
        op,
        result: Some(result),
        wasm_offset: offset,
    })
}

fn decode_f64_numeric(
    opcode: u8,
    stack: &mut Vec<ValType>,
    offset: usize,
) -> Result<Instr, LowerError> {
    use Op::*;
    let (op, operand, result, unary) = match opcode {
        0x61 => (F64Eq, ValType::F64, ValType::I32, false),
        0x62 => (F64Ne, ValType::F64, ValType::I32, false),
        0x63 => (F64Lt, ValType::F64, ValType::I32, false),
        0x64 => (F64Gt, ValType::F64, ValType::I32, false),
        0x65 => (F64Le, ValType::F64, ValType::I32, false),
        0x66 => (F64Ge, ValType::F64, ValType::I32, false),
        0x99 => (F64Abs, ValType::F64, ValType::F64, true),
        0x9a => (F64Neg, ValType::F64, ValType::F64, true),
        0x9b => (F64Ceil, ValType::F64, ValType::F64, true),
        0x9c => (F64Floor, ValType::F64, ValType::F64, true),
        0x9d => (F64Trunc, ValType::F64, ValType::F64, true),
        0x9e => (F64Nearest, ValType::F64, ValType::F64, true),
        0x9f => (F64Sqrt, ValType::F64, ValType::F64, true),
        0xa0 => (F64Add, ValType::F64, ValType::F64, false),
        0xa1 => (F64Sub, ValType::F64, ValType::F64, false),
        0xa2 => (F64Mul, ValType::F64, ValType::F64, false),
        0xa3 => (F64Div, ValType::F64, ValType::F64, false),
        0xa4 => (F64Min, ValType::F64, ValType::F64, false),
        0xa5 => (F64Max, ValType::F64, ValType::F64, false),
        _ => return Err(LowerError::Unsupported("f64.copysign")),
    };
    if unary {
        pop(stack, operand)?;
    } else {
        pop(stack, operand)?;
        pop(stack, operand)?;
    }
    stack.push(result);
    Ok(Instr {
        op,
        result: Some(result),
        wasm_offset: offset,
    })
}

fn decode_numeric(
    opcode: u8,
    stack: &mut Vec<ValType>,
    offset: usize,
) -> Result<Instr, LowerError> {
    use Op::*;
    let (op, operand, result) = match opcode {
        0x45 => (I32Eqz, Some(ValType::I32), Some(ValType::I32)),
        0x46 => (I32Eq, Some(ValType::I32), Some(ValType::I32)),
        0x47 => (I32Ne, Some(ValType::I32), Some(ValType::I32)),
        0x48 => (I32LtS, Some(ValType::I32), Some(ValType::I32)),
        0x49 => (I32LtU, Some(ValType::I32), Some(ValType::I32)),
        0x4a => (I32GtS, Some(ValType::I32), Some(ValType::I32)),
        0x4b => (I32GtU, Some(ValType::I32), Some(ValType::I32)),
        0x4c => (I32LeS, Some(ValType::I32), Some(ValType::I32)),
        0x4d => (I32LeU, Some(ValType::I32), Some(ValType::I32)),
        0x4e => (I32GeS, Some(ValType::I32), Some(ValType::I32)),
        0x4f => (I32GeU, Some(ValType::I32), Some(ValType::I32)),
        0x50 => (I64Eqz, Some(ValType::I64), Some(ValType::I32)),
        0x51 => (I64Eq, Some(ValType::I64), Some(ValType::I32)),
        0x52 => (I64Ne, Some(ValType::I64), Some(ValType::I32)),
        0x53 => (I64LtS, Some(ValType::I64), Some(ValType::I32)),
        0x54 => (I64LtU, Some(ValType::I64), Some(ValType::I32)),
        0x55 => (I64GtS, Some(ValType::I64), Some(ValType::I32)),
        0x56 => (I64GtU, Some(ValType::I64), Some(ValType::I32)),
        0x57 => (I64LeS, Some(ValType::I64), Some(ValType::I32)),
        0x58 => (I64LeU, Some(ValType::I64), Some(ValType::I32)),
        0x59 => (I64GeS, Some(ValType::I64), Some(ValType::I32)),
        0x5a => (I64GeU, Some(ValType::I64), Some(ValType::I32)),
        0x6a => (I32Add, Some(ValType::I32), Some(ValType::I32)),
        0x6b => (I32Sub, Some(ValType::I32), Some(ValType::I32)),
        0x6c => (I32Mul, Some(ValType::I32), Some(ValType::I32)),
        0x6d => (I32DivS, Some(ValType::I32), Some(ValType::I32)),
        0x6e => (I32DivU, Some(ValType::I32), Some(ValType::I32)),
        0x6f => (I32RemS, Some(ValType::I32), Some(ValType::I32)),
        0x70 => (I32RemU, Some(ValType::I32), Some(ValType::I32)),
        0x71 => (I32And, Some(ValType::I32), Some(ValType::I32)),
        0x72 => (I32Or, Some(ValType::I32), Some(ValType::I32)),
        0x73 => (I32Xor, Some(ValType::I32), Some(ValType::I32)),
        0x74 => (I32Shl, Some(ValType::I32), Some(ValType::I32)),
        0x75 => (I32ShrS, Some(ValType::I32), Some(ValType::I32)),
        0x76 => (I32ShrU, Some(ValType::I32), Some(ValType::I32)),
        0x7c => (I64Add, Some(ValType::I64), Some(ValType::I64)),
        0x7d => (I64Sub, Some(ValType::I64), Some(ValType::I64)),
        0x7e => (I64Mul, Some(ValType::I64), Some(ValType::I64)),
        0x7f => (I64DivS, Some(ValType::I64), Some(ValType::I64)),
        0x80 => (I64DivU, Some(ValType::I64), Some(ValType::I64)),
        0x81 => (I64RemS, Some(ValType::I64), Some(ValType::I64)),
        0x82 => (I64RemU, Some(ValType::I64), Some(ValType::I64)),
        0x83 => (I64And, Some(ValType::I64), Some(ValType::I64)),
        0x84 => (I64Or, Some(ValType::I64), Some(ValType::I64)),
        0x85 => (I64Xor, Some(ValType::I64), Some(ValType::I64)),
        0x86 => (I64Shl, Some(ValType::I64), Some(ValType::I64)),
        0x87 => (I64ShrS, Some(ValType::I64), Some(ValType::I64)),
        0x88 => (I64ShrU, Some(ValType::I64), Some(ValType::I64)),
        _ => return Err(LowerError::Unsupported("numeric opcode")),
    };
    let unary = matches!(op, I32Eqz | I64Eqz);
    if unary {
        pop(stack, operand.unwrap())?;
    } else {
        pop(stack, operand.unwrap())?;
        pop(stack, operand.unwrap())?;
    }
    stack.push(result.unwrap());
    Ok(Instr {
        op,
        result,
        wasm_offset: offset,
    })
}

fn pop(stack: &mut Vec<ValType>, expected: ValType) -> Result<(), LowerError> {
    match stack.pop() {
        Some(actual) if actual == expected => Ok(()),
        Some(_) => Err(LowerError::Invalid("operand type mismatch")),
        None => Err(LowerError::Invalid("operand stack underflow")),
    }
}

#[derive(Clone, Copy, Debug)]
enum Location {
    Reg(Gpr),
    /// An operand-stack spill slot.
    Slot(u32),
    /// A branch-join slot.
    Join(u32),
    /// A scalar floating-point register.
    Fpr(Fpr),
}

#[derive(Clone, Copy, Debug)]
struct Value {
    ty: ValType,
    loc: Location,
}

struct Emitter {
    enc: AArch64Encoder,
    layout: FrameLayout,
    result: Option<ValType>,
    values: Vec<Value>,
    free: Vec<Gpr>,
    free_fp: Vec<Fpr>,
    traps: Vec<TrapSite>,
    calls: Vec<CallSite>,
    call_indirects: Vec<CallIndirectSite>,
    growths: Vec<GrowthSite>,
    loops: Vec<LoopSite>,
    exits: Vec<ExitSite>,
    spills: u32,
    labels: std::collections::BTreeMap<usize, Label>,
}

impl Emitter {
    fn size(ty: ValType) -> DataSize {
        match ty {
            ValType::I64 => DataSize::X,
            _ => DataSize::W,
        }
    }

    fn alloc(&mut self) -> Result<Gpr, LowerError> {
        if let Some(reg) = self.free.pop() {
            return Ok(reg);
        }
        let Some(position) = self
            .values
            .iter()
            .position(|value| matches!(value.loc, Location::Reg(_)))
        else {
            return Err(LowerError::Invalid("no register to spill"));
        };
        let Location::Reg(reg) = self.values[position].loc else {
            unreachable!()
        };
        let slot = self.layout.stack_offset(position as u32);
        store_slot(&mut self.enc, &self.layout, slot, reg)?;
        self.values[position].loc = Location::Slot(position as u32);
        self.spills += 1;
        self.free.push(reg);
        self.free
            .pop()
            .ok_or(LowerError::Invalid("spill did not free a register"))
    }

    fn free(&mut self, loc: Location) {
        match loc {
            Location::Reg(reg) => self.free.push(reg),
            Location::Fpr(fpr) => self.free_fp.push(fpr),
            Location::Slot(_) | Location::Join(_) => {}
        }
    }

    fn pop(&mut self) -> Result<Value, LowerError> {
        self.values
            .pop()
            .ok_or(LowerError::Invalid("value stack underflow"))
    }

    fn push(&mut self, ty: ValType, reg: Gpr) {
        self.push_location(ty, Location::Reg(reg));
    }

    fn push_location(&mut self, ty: ValType, loc: Location) {
        self.values.push(Value { ty, loc });
    }

    fn alloc_fpr(&mut self) -> Result<Fpr, LowerError> {
        if let Some(fpr) = self.free_fp.pop() {
            return Ok(fpr);
        }
        let Some(position) = self
            .values
            .iter()
            .position(|value| matches!(value.loc, Location::Fpr(_)))
        else {
            return Err(LowerError::Invalid("no floating-point register to spill"));
        };
        let Location::Fpr(fpr) = self.values[position].loc else {
            unreachable!()
        };
        let slot = self.layout.stack_offset(position as u32);
        store_fp_slot(&mut self.enc, &self.layout, slot, fpr, MemSize::X)?;
        self.values[position].loc = Location::Slot(position as u32);
        self.spills += 1;
        self.free_fp.push(fpr);
        self.free_fp.pop().ok_or(LowerError::Invalid(
            "spill did not free a floating-point register",
        ))
    }

    fn emit(&mut self, index: usize, instr: &Instr) -> Result<(), LowerError> {
        let op = instr.op;
        match op {
            Op::LocalGet(index) => {
                let ty = instr.result.ok_or(LowerError::Invalid("local.get type"))?;
                let slot = self.layout.local_offset(index);
                if matches!(ty, ValType::F32 | ValType::F64) {
                    let size = if ty == ValType::F32 {
                        MemSize::W
                    } else {
                        MemSize::X
                    };
                    let fpr = self.alloc_fpr()?;
                    load_fp_slot(&mut self.enc, &self.layout, slot, fpr, size)?;
                    self.push_location(ty, Location::Fpr(fpr));
                } else {
                    let reg = self.alloc()?;
                    load_slot(&mut self.enc, &self.layout, slot, reg)?;
                    self.push(ty, reg);
                }
            }
            Op::LocalSet(index) => {
                let value = self.pop()?;
                let slot = self.layout.local_offset(index);
                if matches!(value.ty, ValType::F32 | ValType::F64) {
                    let size = if value.ty == ValType::F32 {
                        MemSize::W
                    } else {
                        MemSize::X
                    };
                    let fpr = self.value_fpr(value, Fpr::D30)?;
                    store_fp_slot(&mut self.enc, &self.layout, slot, fpr, size)?;
                } else {
                    let reg = self.value_reg(value, SCRATCH0)?;
                    store_slot(&mut self.enc, &self.layout, slot, reg)?;
                }
                self.free(value.loc);
            }
            Op::LocalTee(index) => {
                let value = *self
                    .values
                    .last()
                    .ok_or(LowerError::Invalid("tee underflow"))?;
                let slot = self.layout.local_offset(index);
                if matches!(value.ty, ValType::F32 | ValType::F64) {
                    let size = if value.ty == ValType::F32 {
                        MemSize::W
                    } else {
                        MemSize::X
                    };
                    let fpr = self.value_fpr(value, Fpr::D30)?;
                    store_fp_slot(&mut self.enc, &self.layout, slot, fpr, size)?;
                } else {
                    let reg = self.value_reg(value, SCRATCH0)?;
                    store_slot(&mut self.enc, &self.layout, slot, reg)?;
                }
            }
            Op::I32Const(value) => {
                let reg = self.alloc()?;
                self.enc.materialize_u32(value as u32, reg);
                self.push(ValType::I32, reg);
            }
            Op::I64Const(value) => {
                let reg = self.alloc()?;
                self.enc.materialize_u64(value as u64, reg);
                self.push(ValType::I64, reg);
            }
            Op::Drop => {
                let value = self.pop()?;
                self.free(value.loc);
            }
            Op::Unreachable => {
                let stack_map = self.stack_map(0);
                let offset = self.enc.len();
                self.enc.brk(0);
                self.record_trap(offset, instr.wasm_offset, TrapKind::Unreachable, stack_map);
            }
            Op::Return => {
                self.emit_return()?;
            }
            Op::I32Eqz | Op::I64Eqz => {
                let value = self.pop()?;
                let size = Self::size(value.ty);
                let src = self.value_reg(value, SCRATCH0)?;
                self.enc.cmp_imm(size, src, 0, 0)?;
                let dst = self.alloc()?;
                self.enc.emit_instruction_word(super::encoder::cset_word(
                    DataSize::W,
                    dst,
                    Condition::Eq,
                )?);
                self.free(value.loc);
                self.push(ValType::I32, dst);
            }
            op if is_compare(op) => {
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let size = Self::size(lhs.ty);
                let lhs_reg = self.value_reg(lhs, SCRATCH0)?;
                let rhs_reg = self.value_reg(rhs, SCRATCH1)?;
                self.enc.cmp_reg(size, lhs_reg, rhs_reg, Shift::Lsl, 0)?;
                let dst = self.alloc()?;
                self.enc.emit_instruction_word(super::encoder::cset_word(
                    DataSize::W,
                    dst,
                    compare_condition(op),
                )?);
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push(ValType::I32, dst);
            }
            op if is_binary(op) => {
                let stack_map = self.stack_map(2);
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let size = Self::size(lhs.ty);
                let lhs_reg = self.value_reg(lhs, SCRATCH0)?;
                let rhs_reg = self.value_reg(rhs, SCRATCH1)?;
                let dst = self.alloc()?;
                self.emit_binary(
                    op,
                    size,
                    dst,
                    lhs_reg,
                    rhs_reg,
                    instr.wasm_offset,
                    stack_map,
                )?;
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push(lhs.ty, dst);
            }
            Op::Block { .. } => {}
            Op::Loop { start, .. } => {
                let stack_map = self.stack_map(0);
                let label = self.label_for(start)?;
                let offset = self
                    .enc
                    .bind_label(label)
                    .map_err(|_| LowerError::Invalid("loop label"))?;
                self.loops.push(LoopSite {
                    instruction: start,
                    end_instruction: op.end_instruction().unwrap_or(usize::MAX),
                    offset,
                    end_offset: usize::MAX,
                    wasm_offset: instr.wasm_offset,
                    base: self.values.len() as u32,
                    stack_map,
                    exit_stack_map: self.stack_map(0),
                });
            }
            Op::If { else_target, .. } => {
                let condition = self.pop()?;
                let reg = self.value_reg(condition, SCRATCH0)?;
                let label = self.label_for(else_target)?;
                self.enc
                    .cbz_label(DataSize::W, reg, label)
                    .map_err(|_| LowerError::Invalid("if branch"))?;
                self.free(condition.loc);
            }
            Op::Else {
                end,
                base,
                result,
                join,
                fallthrough,
            } => {
                if fallthrough && let Some(expected) = result {
                    let value = *self
                        .values
                        .last()
                        .ok_or(LowerError::Invalid("else result"))?;
                    if value.ty != expected {
                        return Err(LowerError::Invalid("else result type"));
                    }
                    let offset = self.layout.join_offset(join);
                    self.store_value(value, offset)?;
                }
                self.truncate(base as usize)?;
                let end_label = self.label_for(end)?;
                self.enc
                    .b_label(end_label)
                    .map_err(|_| LowerError::Invalid("else branch"))?;
                let else_label = self.label_for(index)?;
                self.enc
                    .bind_label(else_label)
                    .map_err(|_| LowerError::Invalid("else label"))?;
            }
            Op::End {
                base,
                result,
                join,
                fallthrough,
                live,
            } => {
                if fallthrough && let Some(expected) = result {
                    let value = *self
                        .values
                        .last()
                        .ok_or(LowerError::Invalid("end result"))?;
                    if value.ty != expected {
                        return Err(LowerError::Invalid("end result type"));
                    }
                    let offset = self.layout.join_offset(join);
                    self.store_value(value, offset)?;
                }
                self.truncate(base as usize)?;
                if live && let Some(ty) = result {
                    self.values.push(Value {
                        ty,
                        loc: Location::Join(join),
                    });
                }
                let exit_stack_map = self.stack_map(0);
                let label = self.label_for(index + 1)?;
                let offset = self
                    .enc
                    .bind_label(label)
                    .map_err(|_| LowerError::Invalid("end label"))?;
                if let Some(loop_site) = self
                    .loops
                    .iter_mut()
                    .find(|site| site.end_instruction == index)
                {
                    loop_site.end_offset = offset;
                    loop_site.exit_stack_map = exit_stack_map;
                }
            }
            Op::Br {
                target,
                value,
                join,
                base,
                ..
            } => {
                if value.is_some() {
                    let carried = *self
                        .values
                        .last()
                        .ok_or(LowerError::Invalid("branch value"))?;
                    let offset = self.layout.join_offset(join);
                    self.store_value(carried, offset)?;
                }
                self.truncate(base as usize)?;
                let label = self.label_for(target)?;
                self.enc
                    .b_label(label)
                    .map_err(|_| LowerError::Invalid("branch"))?;
            }
            Op::BrIf {
                target,
                value,
                join,
                ..
            } => {
                let condition = self.pop()?;
                let condition_reg = self.value_reg(condition, SCRATCH1)?;
                if value.is_some() {
                    let carried = *self
                        .values
                        .last()
                        .ok_or(LowerError::Invalid("branch value"))?;
                    let offset = self.layout.join_offset(join);
                    self.store_value(carried, offset)?;
                }
                let label = self.label_for(target)?;
                self.enc
                    .cbnz_label(DataSize::W, condition_reg, label)
                    .map_err(|_| LowerError::Invalid("conditional branch"))?;
                self.free(condition.loc);
            }
            Op::Select(ty) if matches!(ty, ValType::F32 | ValType::F64) => {
                let condition = self.pop()?;
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let size = if ty == ValType::F32 {
                    MemSize::W
                } else {
                    MemSize::X
                };
                let destination = self.alloc_fpr()?;
                let condition_reg = self.value_reg(condition, SCRATCH0)?;
                self.enc.cmp_imm(DataSize::W, condition_reg, 0, 0)?;
                let lhs_fpr = self.value_fpr(lhs, Fpr::D30)?;
                let rhs_fpr = self.value_fpr(rhs, Fpr::D31)?;
                self.enc.emit_instruction_word(super::fp::fcsel_word(
                    size,
                    destination,
                    lhs_fpr,
                    rhs_fpr,
                    Condition::Ne.bits(),
                ));
                self.free(condition.loc);
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push_location(ty, Location::Fpr(destination));
            }
            Op::Select(ty) => {
                let condition = self.pop()?;
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let size = Self::size(ty);
                let destination = self.alloc()?;
                let condition_reg = self.value_reg(condition, SCRATCH0)?;
                let choose_rhs = self.enc.new_label();
                let done = self.enc.new_label();
                self.enc
                    .cbz_label(DataSize::W, condition_reg, choose_rhs)
                    .map_err(|_| LowerError::Invalid("select branch"))?;
                let lhs_reg = self.value_reg(lhs, SCRATCH1)?;
                let rhs_reg = self.value_reg(rhs, SCRATCH0)?;
                self.enc.mov_reg(size, destination, lhs_reg);
                self.enc
                    .b_label(done)
                    .map_err(|_| LowerError::Invalid("select branch"))?;
                self.enc
                    .bind_label(choose_rhs)
                    .map_err(|_| LowerError::Invalid("select label"))?;
                self.enc.mov_reg(size, destination, rhs_reg);
                self.enc
                    .bind_label(done)
                    .map_err(|_| LowerError::Invalid("select label"))?;
                self.free(condition.loc);
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push(ty, destination);
            }
            Op::CallIndirect {
                type_index,
                table_index,
                arguments,
                result,
            } => {
                let count = arguments as usize;
                if self.values.len() < count + 1 {
                    return Err(LowerError::Invalid("call_indirect operands"));
                }
                let stack_map = self.stack_map(arguments + 1);
                let start = self.values.len() - count - 1;
                let params: Vec<ValType> = self.values[start..start + count]
                    .iter()
                    .map(|value| value.ty)
                    .collect();

                let table_value = self.pop()?;
                let table_reg = self.value_reg(table_value, SCRATCH1)?;
                let table_slot = self.layout.stack_offset((start + count) as u32);
                store_slot(&mut self.enc, &self.layout, table_slot, table_reg)?;
                self.free(table_value.loc);

                for (index, &ty) in params.iter().enumerate() {
                    let position = start + index;
                    let value = self.values[position];
                    let slot = self.layout.stack_offset(position as u32);
                    if matches!(ty, ValType::F32 | ValType::F64) {
                        let size = if ty == ValType::F32 {
                            MemSize::W
                        } else {
                            MemSize::X
                        };
                        let fpr = self.value_fpr(value, Fpr::D30)?;
                        store_fp_slot(&mut self.enc, &self.layout, slot, fpr, size)?;
                    } else {
                        let reg = self.value_reg(value, SCRATCH1)?;
                        store_slot(&mut self.enc, &self.layout, slot, reg)?;
                    }
                    self.free(value.loc);
                }
                self.values.truncate(start);
                self.spill_caller_saved()?;
                let live_stack_map = self.stack_map(0);

                let table_slot = self.layout.stack_offset((start + count) as u32);
                load_slot(&mut self.enc, &self.layout, table_slot, RETURN)?;
                self.enc.mov_reg(DataSize::X, Gpr::X1, MEMORY_BASE);
                self.enc.mov_reg(DataSize::X, Gpr::X2, MEMORY_LEN);
                let mut integer_args = 0u8;
                let mut float_args = 0u8;
                for (index, &ty) in params.iter().enumerate() {
                    let slot = self.layout.stack_offset((start + index) as u32);
                    match ty {
                        ValType::I32 | ValType::I64 => {
                            let reg = Gpr::new(3 + integer_args).ok_or(LowerError::Unsupported(
                                "more than six integer call_indirect arguments",
                            ))?;
                            load_slot(&mut self.enc, &self.layout, slot, reg)?;
                            integer_args += 1;
                        }
                        ValType::F32 | ValType::F64 => {
                            let fpr = Fpr::new(float_args).ok_or(LowerError::Unsupported(
                                "more than eight float call_indirect arguments",
                            ))?;
                            let size = if ty == ValType::F32 {
                                MemSize::W
                            } else {
                                MemSize::X
                            };
                            load_fp_slot(&mut self.enc, &self.layout, slot, fpr, size)?;
                            float_args += 1;
                        }
                        _ => {
                            return Err(LowerError::Unsupported(
                                "non-numeric call_indirect argument",
                            ));
                        }
                    }
                }

                let label = self.enc.new_label();
                let offset = self
                    .enc
                    .bl_label(label)
                    .map_err(|_| LowerError::Invalid("call_indirect branch"))?;
                self.enc
                    .bind_label(label)
                    .map_err(|_| LowerError::Invalid("call_indirect label"))?;
                self.call_indirects.push(CallIndirectSite {
                    offset,
                    wasm_offset: instr.wasm_offset,
                    type_index,
                    table_index,
                    arguments,
                    params,
                    result,
                    stack_map,
                    live_stack_map,
                });
                if let Some(ty) = result {
                    if matches!(ty, ValType::F32 | ValType::F64) {
                        let size = if ty == ValType::F32 {
                            MemSize::W
                        } else {
                            MemSize::X
                        };
                        let destination = self.alloc_fpr()?;
                        self.enc.emit_instruction_word(super::fp::fmov_reg_word(
                            size,
                            destination,
                            Fpr::D0,
                        ));
                        self.push_location(ty, Location::Fpr(destination));
                    } else {
                        let destination = self.alloc()?;
                        self.enc.mov_reg(Self::size(ty), destination, RETURN);
                        self.push(ty, destination);
                    }
                }
            }
            Op::Call {
                callee,
                arguments,
                result,
            } => {
                let count = arguments as usize;
                if count > self.values.len() {
                    return Err(LowerError::Invalid("call arguments"));
                }
                let stack_map = self.stack_map(arguments);
                let start = self.values.len() - count;
                let arg_types: Vec<ValType> = self.values[start..start + count]
                    .iter()
                    .map(|value| value.ty)
                    .collect();
                for (index, &ty) in arg_types.iter().enumerate() {
                    let position = start + index;
                    let value = self.values[position];
                    let slot = self.layout.stack_offset(position as u32);
                    if matches!(ty, ValType::F32 | ValType::F64) {
                        let size = if ty == ValType::F32 {
                            MemSize::W
                        } else {
                            MemSize::X
                        };
                        let fpr = self.value_fpr(value, Fpr::D30)?;
                        store_fp_slot(&mut self.enc, &self.layout, slot, fpr, size)?;
                    } else {
                        let reg = self.value_reg(value, SCRATCH1)?;
                        store_slot(&mut self.enc, &self.layout, slot, reg)?;
                    }
                    self.free(value.loc);
                }
                self.values.truncate(start);
                self.spill_caller_saved()?;
                let live_stack_map = self.stack_map(0);
                self.enc.mov_reg(DataSize::X, RETURN, MEMORY_BASE);
                self.enc.mov_reg(DataSize::X, Gpr::X1, MEMORY_LEN);
                let mut integer_args = 0u8;
                let mut float_args = 0u8;
                for (index, &ty) in arg_types.iter().enumerate() {
                    let slot = self.layout.stack_offset((start + index) as u32);
                    match ty {
                        ValType::I32 | ValType::I64 => {
                            let reg = Gpr::new(2 + integer_args).ok_or(LowerError::Unsupported(
                                "more than six integer call arguments",
                            ))?;
                            load_slot(&mut self.enc, &self.layout, slot, reg)?;
                            integer_args += 1;
                        }
                        ValType::F32 | ValType::F64 => {
                            let fpr = Fpr::new(float_args).ok_or(LowerError::Unsupported(
                                "more than eight float call arguments",
                            ))?;
                            let size = if ty == ValType::F32 {
                                MemSize::W
                            } else {
                                MemSize::X
                            };
                            load_fp_slot(&mut self.enc, &self.layout, slot, fpr, size)?;
                            float_args += 1;
                        }
                        _ => return Err(LowerError::Unsupported("non-numeric call argument")),
                    }
                }
                let label = self.enc.new_label();
                let offset = self
                    .enc
                    .bl_label(label)
                    .map_err(|_| LowerError::Invalid("call branch"))?;
                self.enc
                    .bind_label(label)
                    .map_err(|_| LowerError::Invalid("call label"))?;
                self.calls.push(CallSite {
                    offset,
                    wasm_offset: instr.wasm_offset,
                    callee,
                    arguments,
                    result,
                    stack_map,
                    live_stack_map,
                });
                if let Some(ty) = result {
                    if matches!(ty, ValType::F32 | ValType::F64) {
                        let size = if ty == ValType::F32 {
                            MemSize::W
                        } else {
                            MemSize::X
                        };
                        let destination = self.alloc_fpr()?;
                        self.enc.emit_instruction_word(super::fp::fmov_reg_word(
                            size,
                            destination,
                            Fpr::D0,
                        ));
                        self.push_location(ty, Location::Fpr(destination));
                    } else {
                        let destination = self.alloc()?;
                        self.enc.mov_reg(Self::size(ty), destination, RETURN);
                        self.push(ty, destination);
                    }
                }
            }
            Op::Load {
                size,
                op: mem_op,
                result,
                offset,
            } => {
                let stack_map = self.stack_map(1);
                let pointer = self.pop()?;
                let pointer_reg = self.value_reg(pointer, SCRATCH0)?;
                let (address, access_offset) =
                    self.memory_guard(pointer_reg, offset, size, instr.wasm_offset, stack_map)?;
                if matches!(result, ValType::F32 | ValType::F64) {
                    let destination = self.alloc_fpr()?;
                    let word = super::fp::fp_load_store_unsigned_word(
                        size,
                        mem_op,
                        destination,
                        address,
                        access_offset,
                    )?;
                    self.enc.emit_instruction_word(word);
                    self.free(pointer.loc);
                    self.free(Location::Reg(address));
                    self.push_location(result, Location::Fpr(destination));
                } else {
                    let destination = self.alloc()?;
                    self.enc.load_store_unsigned(
                        size,
                        mem_op,
                        destination,
                        address,
                        access_offset,
                    )?;
                    self.free(pointer.loc);
                    self.free(Location::Reg(address));
                    self.push(result, destination);
                }
            }
            Op::Store {
                size,
                value: value_type,
                offset,
            } => {
                let stack_map = self.stack_map(2);
                let value = self.pop()?;
                let pointer = self.pop()?;
                if matches!(value_type, ValType::F32 | ValType::F64) {
                    let value_fpr = self.value_fpr(value, Fpr::D30)?;
                    let pointer_reg = self.value_reg(pointer, SCRATCH1)?;
                    let (address, access_offset) =
                        self.memory_guard(pointer_reg, offset, size, instr.wasm_offset, stack_map)?;
                    let word = super::fp::fp_load_store_unsigned_word(
                        size,
                        MemOp::Store,
                        value_fpr,
                        address,
                        access_offset,
                    )?;
                    self.enc.emit_instruction_word(word);
                    self.free(value.loc);
                    self.free(pointer.loc);
                    self.free(Location::Reg(address));
                } else {
                    let value_reg = self.value_reg(value, SCRATCH0)?;
                    let pointer_reg = self.value_reg(pointer, SCRATCH1)?;
                    let (address, access_offset) =
                        self.memory_guard(pointer_reg, offset, size, instr.wasm_offset, stack_map)?;
                    self.enc.load_store_unsigned(
                        size,
                        MemOp::Store,
                        value_reg,
                        address,
                        access_offset,
                    )?;
                    self.free(value.loc);
                    self.free(pointer.loc);
                    self.free(Location::Reg(address));
                }
            }
            Op::MemorySize => {
                let destination = self.alloc()?;
                self.enc
                    .shift_imm(DataSize::X, Shift::Lsr, destination, MEMORY_LEN, 16)?;
                self.push(ValType::I32, destination);
            }
            Op::MemoryGrow => {
                let stack_map = self.stack_map(1);
                let delta = self.pop()?;
                let delta_reg = self.value_reg(delta, SCRATCH0)?;
                self.spill_caller_saved()?;
                self.enc.mov_reg(DataSize::W, RETURN, delta_reg);
                self.enc.mov_reg(DataSize::X, Gpr::X1, MEMORY_LEN);
                self.free(delta.loc);
                let live_stack_map = self.stack_map(0);
                let label = self.enc.new_label();
                let offset = self
                    .enc
                    .bl_label(label)
                    .map_err(|_| LowerError::Invalid("growth branch"))?;
                self.enc
                    .bind_label(label)
                    .map_err(|_| LowerError::Invalid("growth label"))?;
                self.growths.push(GrowthSite {
                    offset,
                    wasm_offset: instr.wasm_offset,
                    stack_map,
                    live_stack_map,
                });
                self.enc.mov_reg(DataSize::X, MEMORY_LEN, Gpr::X1);
                let destination = self.alloc()?;
                self.enc.mov_reg(DataSize::W, destination, RETURN);
                self.push(ValType::I32, destination);
            }
            Op::F32Const(bits) => {
                let destination = self.alloc_fpr()?;
                self.enc.materialize_u32(bits, SCRATCH0);
                self.enc.emit_instruction_word(fmov_from_gpr_word(
                    MemSize::W,
                    destination,
                    SCRATCH0,
                ));
                self.push_location(ValType::F32, Location::Fpr(destination));
            }
            op if matches!(
                op,
                Op::F32Add | Op::F32Sub | Op::F32Mul | Op::F32Div | Op::F32Min | Op::F32Max
            ) =>
            {
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let lhs_fpr = self.value_fpr(lhs, Fpr::D30)?;
                let rhs_fpr = self.value_fpr(rhs, Fpr::D31)?;
                let destination = self.alloc_fpr()?;
                if matches!(op, Op::F32Min | Op::F32Max) {
                    let nan = Fpr::D29;
                    self.enc.materialize_u32(f32::NAN.to_bits(), SCRATCH0);
                    self.enc
                        .emit_instruction_word(fmov_from_gpr_word(MemSize::W, nan, SCRATCH0));
                    let nan_label = self.enc.new_label();
                    let done = self.enc.new_label();
                    self.enc
                        .emit_instruction_word(fcmp_word(MemSize::W, lhs_fpr, lhs_fpr));
                    self.enc
                        .b_cond_label(Condition::Vs, nan_label)
                        .map_err(|_| LowerError::Invalid("f32 min/max NaN"))?;
                    self.enc
                        .emit_instruction_word(fcmp_word(MemSize::W, rhs_fpr, rhs_fpr));
                    self.enc
                        .b_cond_label(Condition::Vs, nan_label)
                        .map_err(|_| LowerError::Invalid("f32 min/max NaN"))?;
                    let word = if op == Op::F32Min {
                        fmin_word(MemSize::W, destination, lhs_fpr, rhs_fpr)
                    } else {
                        fmax_word(MemSize::W, destination, lhs_fpr, rhs_fpr)
                    };
                    self.enc.emit_instruction_word(word);
                    self.enc
                        .b_label(done)
                        .map_err(|_| LowerError::Invalid("f32 min/max branch"))?;
                    self.enc
                        .bind_label(nan_label)
                        .map_err(|_| LowerError::Invalid("f32 min/max NaN label"))?;
                    self.enc
                        .emit_instruction_word(fmov_reg_word(MemSize::W, destination, nan));
                    self.enc
                        .bind_label(done)
                        .map_err(|_| LowerError::Invalid("f32 min/max done label"))?;
                } else {
                    let word = match op {
                        Op::F32Add => fadd_word(MemSize::W, destination, lhs_fpr, rhs_fpr),
                        Op::F32Sub => fsub_word(MemSize::W, destination, lhs_fpr, rhs_fpr),
                        Op::F32Mul => fmul_word(MemSize::W, destination, lhs_fpr, rhs_fpr),
                        Op::F32Div => fdiv_word(MemSize::W, destination, lhs_fpr, rhs_fpr),
                        _ => unreachable!(),
                    };
                    self.enc.emit_instruction_word(word);
                }
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push_location(ValType::F32, Location::Fpr(destination));
            }
            op if matches!(
                op,
                Op::F32Abs
                    | Op::F32Neg
                    | Op::F32Sqrt
                    | Op::F32Ceil
                    | Op::F32Floor
                    | Op::F32Trunc
                    | Op::F32Nearest
            ) =>
            {
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                let destination = self.alloc_fpr()?;
                let word = match op {
                    Op::F32Abs => fabs_word(MemSize::W, destination, source_fpr),
                    Op::F32Neg => fneg_word(MemSize::W, destination, source_fpr),
                    Op::F32Sqrt => fsqrt_word(MemSize::W, destination, source_fpr),
                    Op::F32Ceil => frintp_word(MemSize::W, destination, source_fpr),
                    Op::F32Floor => frintm_word(MemSize::W, destination, source_fpr),
                    Op::F32Trunc => frintz_word(MemSize::W, destination, source_fpr),
                    Op::F32Nearest => frintn_word(MemSize::W, destination, source_fpr),
                    _ => unreachable!(),
                };
                self.enc.emit_instruction_word(word);
                self.free(source.loc);
                self.push_location(ValType::F32, Location::Fpr(destination));
            }
            op if matches!(
                op,
                Op::F32Eq | Op::F32Ne | Op::F32Lt | Op::F32Gt | Op::F32Le | Op::F32Ge
            ) =>
            {
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let lhs_fpr = self.value_fpr(lhs, Fpr::D30)?;
                let rhs_fpr = self.value_fpr(rhs, Fpr::D31)?;
                self.enc
                    .emit_instruction_word(fcmp_word(MemSize::W, lhs_fpr, rhs_fpr));
                let destination = self.alloc()?;
                let condition = match op {
                    Op::F32Eq => Condition::Eq,
                    Op::F32Ne => Condition::Ne,
                    Op::F32Lt => Condition::Mi,
                    Op::F32Gt => Condition::Gt,
                    Op::F32Le => Condition::Ls,
                    Op::F32Ge => Condition::Ge,
                    _ => unreachable!(),
                };
                self.enc.emit_instruction_word(super::encoder::cset_word(
                    DataSize::W,
                    destination,
                    condition,
                )?);
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push(ValType::I32, destination);
            }
            Op::F32ConvertI32S | Op::F32ConvertI32U | Op::F32ConvertI64S | Op::F32ConvertI64U => {
                let source = self.pop()?;
                let source_reg = self.value_reg(source, SCRATCH0)?;
                let destination = self.alloc_fpr()?;
                let word = match op {
                    Op::F32ConvertI32S => scvtf_word(false, false, destination, source_reg),
                    Op::F32ConvertI32U => ucvtf_word(false, false, destination, source_reg),
                    Op::F32ConvertI64S => scvtf_word(false, true, destination, source_reg),
                    Op::F32ConvertI64U => ucvtf_word(false, true, destination, source_reg),
                    _ => unreachable!(),
                };
                self.enc.emit_instruction_word(word);
                self.free(source.loc);
                self.push_location(ValType::F32, Location::Fpr(destination));
            }
            Op::I32TruncF32S | Op::I32TruncF32U | Op::I64TruncF32S | Op::I64TruncF32U => {
                let stack_map = self.stack_map(1);
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                self.enc
                    .emit_instruction_word(frintz_word(MemSize::W, Fpr::D31, source_fpr));
                self.emit_truncation_check_f32(op, instr.wasm_offset, stack_map)?;
                let destination = self.alloc()?;
                let dest64 = matches!(op, Op::I64TruncF32S | Op::I64TruncF32U);
                let word = if matches!(op, Op::I32TruncF32S | Op::I64TruncF32S) {
                    fcvtzs_word(dest64, false, destination, Fpr::D31)
                } else {
                    fcvtzu_word(dest64, false, destination, Fpr::D31)
                };
                self.enc.emit_instruction_word(word);
                self.free(source.loc);
                let ty = if dest64 { ValType::I64 } else { ValType::I32 };
                self.push(ty, destination);
            }
            Op::F32DemoteF64 => {
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                let destination = self.alloc_fpr()?;
                self.enc
                    .emit_instruction_word(super::fp::fcvt_s_from_d_word(destination, source_fpr));
                self.free(source.loc);
                self.push_location(ValType::F32, Location::Fpr(destination));
            }
            Op::F64PromoteF32 => {
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                let destination = self.alloc_fpr()?;
                self.enc
                    .emit_instruction_word(super::fp::fcvt_d_from_s_word(destination, source_fpr));
                self.free(source.loc);
                self.push_location(ValType::F64, Location::Fpr(destination));
            }
            Op::I32ReinterpretF32 => {
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                let destination = self.alloc()?;
                self.enc.emit_instruction_word(fmov_to_gpr_word(
                    MemSize::W,
                    destination,
                    source_fpr,
                ));
                self.free(source.loc);
                self.push(ValType::I32, destination);
            }
            Op::F32ReinterpretI32 => {
                let source = self.pop()?;
                let source_reg = self.value_reg(source, SCRATCH0)?;
                let destination = self.alloc_fpr()?;
                self.enc.emit_instruction_word(fmov_from_gpr_word(
                    MemSize::W,
                    destination,
                    source_reg,
                ));
                self.free(source.loc);
                self.push_location(ValType::F32, Location::Fpr(destination));
            }
            op if matches!(
                op,
                Op::F64Add | Op::F64Sub | Op::F64Mul | Op::F64Div | Op::F64Min | Op::F64Max
            ) =>
            {
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let lhs_fpr = self.value_fpr(lhs, Fpr::D30)?;
                let rhs_fpr = self.value_fpr(rhs, Fpr::D31)?;
                let destination = self.alloc_fpr()?;
                if matches!(op, Op::F64Min | Op::F64Max) {
                    let nan = Fpr::D29;
                    self.enc.materialize_u64(f64::NAN.to_bits(), SCRATCH0);
                    self.enc
                        .emit_instruction_word(fmov_from_gpr_word(MemSize::X, nan, SCRATCH0));
                    let nan_label = self.enc.new_label();
                    let done = self.enc.new_label();
                    self.enc
                        .emit_instruction_word(fcmp_word(MemSize::X, lhs_fpr, lhs_fpr));
                    self.enc
                        .b_cond_label(Condition::Vs, nan_label)
                        .map_err(|_| LowerError::Invalid("f64 min/max NaN"))?;
                    self.enc
                        .emit_instruction_word(fcmp_word(MemSize::X, rhs_fpr, rhs_fpr));
                    self.enc
                        .b_cond_label(Condition::Vs, nan_label)
                        .map_err(|_| LowerError::Invalid("f64 min/max NaN"))?;
                    let word = if op == Op::F64Min {
                        fmin_word(MemSize::X, destination, lhs_fpr, rhs_fpr)
                    } else {
                        fmax_word(MemSize::X, destination, lhs_fpr, rhs_fpr)
                    };
                    self.enc.emit_instruction_word(word);
                    self.enc
                        .b_label(done)
                        .map_err(|_| LowerError::Invalid("f64 min/max branch"))?;
                    self.enc
                        .bind_label(nan_label)
                        .map_err(|_| LowerError::Invalid("f64 min/max NaN label"))?;
                    self.enc
                        .emit_instruction_word(fmov_reg_word(MemSize::X, destination, nan));
                    self.enc
                        .bind_label(done)
                        .map_err(|_| LowerError::Invalid("f64 min/max done label"))?;
                } else {
                    let word = match op {
                        Op::F64Add => fadd_word(MemSize::X, destination, lhs_fpr, rhs_fpr),
                        Op::F64Sub => fsub_word(MemSize::X, destination, lhs_fpr, rhs_fpr),
                        Op::F64Mul => fmul_word(MemSize::X, destination, lhs_fpr, rhs_fpr),
                        Op::F64Div => fdiv_word(MemSize::X, destination, lhs_fpr, rhs_fpr),
                        _ => unreachable!(),
                    };
                    self.enc.emit_instruction_word(word);
                }
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push_location(ValType::F64, Location::Fpr(destination));
            }
            op if matches!(
                op,
                Op::F64Abs
                    | Op::F64Neg
                    | Op::F64Sqrt
                    | Op::F64Ceil
                    | Op::F64Floor
                    | Op::F64Trunc
                    | Op::F64Nearest
            ) =>
            {
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                let destination = self.alloc_fpr()?;
                let word = match op {
                    Op::F64Abs => fabs_word(MemSize::X, destination, source_fpr),
                    Op::F64Neg => fneg_word(MemSize::X, destination, source_fpr),
                    Op::F64Sqrt => fsqrt_word(MemSize::X, destination, source_fpr),
                    Op::F64Ceil => frintp_word(MemSize::X, destination, source_fpr),
                    Op::F64Floor => frintm_word(MemSize::X, destination, source_fpr),
                    Op::F64Trunc => frintz_word(MemSize::X, destination, source_fpr),
                    Op::F64Nearest => frintn_word(MemSize::X, destination, source_fpr),
                    _ => unreachable!(),
                };
                self.enc.emit_instruction_word(word);
                self.free(source.loc);
                self.push_location(ValType::F64, Location::Fpr(destination));
            }
            op if matches!(
                op,
                Op::F64Eq | Op::F64Ne | Op::F64Lt | Op::F64Gt | Op::F64Le | Op::F64Ge
            ) =>
            {
                let rhs = self.pop()?;
                let lhs = self.pop()?;
                let lhs_fpr = self.value_fpr(lhs, Fpr::D30)?;
                let rhs_fpr = self.value_fpr(rhs, Fpr::D31)?;
                self.enc
                    .emit_instruction_word(fcmp_word(MemSize::X, lhs_fpr, rhs_fpr));
                let destination = self.alloc()?;
                let condition = match op {
                    Op::F64Eq => Condition::Eq,
                    Op::F64Ne => Condition::Ne,
                    Op::F64Lt => Condition::Mi,
                    Op::F64Gt => Condition::Gt,
                    Op::F64Le => Condition::Ls,
                    Op::F64Ge => Condition::Ge,
                    _ => unreachable!(),
                };
                self.enc.emit_instruction_word(super::encoder::cset_word(
                    DataSize::W,
                    destination,
                    condition,
                )?);
                self.free(lhs.loc);
                self.free(rhs.loc);
                self.push(ValType::I32, destination);
            }
            Op::F64Const(bits) => {
                let destination = self.alloc_fpr()?;
                self.enc.materialize_u64(bits, SCRATCH0);
                self.enc.emit_instruction_word(fmov_from_gpr_word(
                    MemSize::X,
                    destination,
                    SCRATCH0,
                ));
                self.push_location(ValType::F64, Location::Fpr(destination));
            }
            Op::F64ConvertI32S | Op::F64ConvertI32U | Op::F64ConvertI64S | Op::F64ConvertI64U => {
                let source = self.pop()?;
                let source_reg = self.value_reg(source, SCRATCH0)?;
                let destination = self.alloc_fpr()?;
                let word = match op {
                    Op::F64ConvertI32S => scvtf_word(true, false, destination, source_reg),
                    Op::F64ConvertI32U => ucvtf_word(true, false, destination, source_reg),
                    Op::F64ConvertI64S => scvtf_word(true, true, destination, source_reg),
                    Op::F64ConvertI64U => ucvtf_word(true, true, destination, source_reg),
                    _ => unreachable!(),
                };
                self.enc.emit_instruction_word(word);
                self.free(source.loc);
                self.push_location(ValType::F64, Location::Fpr(destination));
            }
            Op::I32TruncF64S | Op::I32TruncF64U | Op::I64TruncF64S | Op::I64TruncF64U => {
                let stack_map = self.stack_map(1);
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                self.enc
                    .emit_instruction_word(frintz_word(MemSize::X, Fpr::D31, source_fpr));
                self.emit_truncation_check(op, instr.wasm_offset, stack_map)?;
                let destination = self.alloc()?;
                let word = match op {
                    Op::I32TruncF64S => fcvtzs_word(false, true, destination, Fpr::D31),
                    Op::I32TruncF64U => fcvtzu_word(false, true, destination, Fpr::D31),
                    Op::I64TruncF64S => fcvtzs_word(true, true, destination, Fpr::D31),
                    Op::I64TruncF64U => fcvtzu_word(true, true, destination, Fpr::D31),
                    _ => unreachable!(),
                };
                self.enc.emit_instruction_word(word);
                self.free(source.loc);
                let ty = if matches!(op, Op::I32TruncF64S | Op::I32TruncF64U) {
                    ValType::I32
                } else {
                    ValType::I64
                };
                self.push(ty, destination);
            }
            Op::I64ReinterpretF64 => {
                let source = self.pop()?;
                let source_fpr = self.value_fpr(source, Fpr::D30)?;
                let destination = self.alloc()?;
                self.enc.emit_instruction_word(fmov_to_gpr_word(
                    MemSize::X,
                    destination,
                    source_fpr,
                ));
                self.free(source.loc);
                self.push(ValType::I64, destination);
            }
            Op::F64ReinterpretI64 => {
                let source = self.pop()?;
                let source_reg = self.value_reg(source, SCRATCH0)?;
                let destination = self.alloc_fpr()?;
                self.enc.emit_instruction_word(fmov_from_gpr_word(
                    MemSize::X,
                    destination,
                    source_reg,
                ));
                self.free(source.loc);
                self.push_location(ValType::F64, Location::Fpr(destination));
            }
            _ => return Err(LowerError::Unsupported("instruction")),
        }
        Ok(())
    }

    fn location_of(value: &Value) -> ValueLocation {
        match value.loc {
            Location::Reg(reg) => ValueLocation::Register(reg.code()),
            Location::Slot(index) => ValueLocation::Slot(index),
            Location::Join(index) => ValueLocation::Join(index),
            Location::Fpr(fpr) => ValueLocation::Fpr(fpr.code()),
        }
    }

    fn stack_map(&self, consumed: u32) -> StackMap {
        StackMap {
            operands: self.values.iter().map(Self::location_of).collect(),
            operand_types: self.values.iter().map(|value| value.ty).collect(),
            consumed,
            locals: (0..self.layout.locals).map(ValueLocation::Local).collect(),
        }
    }

    /// Spills every live value held in a caller-saved register so a callee may
    /// clobber `x0`..`x15`.
    fn spill_caller_saved(&mut self) -> Result<(), LowerError> {
        for position in 0..self.values.len() {
            match self.values[position].loc {
                Location::Reg(reg) if reg.code() <= 15 => {
                    let slot = self.layout.stack_offset(position as u32);
                    store_slot(&mut self.enc, &self.layout, slot, reg)?;
                    self.values[position].loc = Location::Slot(position as u32);
                    self.spills += 1;
                    self.free.push(reg);
                }
                Location::Fpr(fpr) => {
                    let slot = self.layout.stack_offset(position as u32);
                    store_fp_slot(&mut self.enc, &self.layout, slot, fpr, MemSize::X)?;
                    self.values[position].loc = Location::Slot(position as u32);
                    self.spills += 1;
                    self.free_fp.push(fpr);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn record_trap(
        &mut self,
        offset: usize,
        wasm_offset: usize,
        kind: TrapKind,
        stack_map: StackMap,
    ) {
        self.traps.push(TrapSite {
            offset,
            wasm_offset,
            kind,
        });
        self.exits.push(ExitSite {
            offset,
            kind: ExitKind::Trap(kind),
            stack_map,
        });
    }

    /// Checks the value in `d31` against the truncation range for `op` and
    /// branches to a recorded trap on NaN or out of range.
    fn emit_truncation_check_f32(
        &mut self,
        op: Op,
        wasm_offset: usize,
        stack_map: StackMap,
    ) -> Result<(), LowerError> {
        let (lower, upper) = match op {
            Op::I32TruncF32S => (Some(0xcf00_0000), 0x4f00_0000),
            Op::I32TruncF32U => (None, 0x4f80_0000),
            Op::I64TruncF32S => (Some(0xdf00_0000), 0x5f00_0000),
            Op::I64TruncF32U => (None, 0x5f80_0000),
            _ => return Err(LowerError::Unsupported("truncation")),
        };
        let trap = self.enc.new_label();
        let ok = self.enc.new_label();
        self.enc
            .emit_instruction_word(fcmp_word(MemSize::W, Fpr::D31, Fpr::D31));
        self.enc
            .b_cond_label(Condition::Vs, trap)
            .map_err(|_| LowerError::Invalid("truncation NaN branch"))?;
        if let Some(lower) = lower {
            self.enc.materialize_u32(lower, SCRATCH0);
            self.enc
                .emit_instruction_word(fmov_from_gpr_word(MemSize::W, Fpr::D30, SCRATCH0));
            self.enc
                .emit_instruction_word(fcmp_word(MemSize::W, Fpr::D31, Fpr::D30));
            self.enc
                .b_cond_label(Condition::Lt, trap)
                .map_err(|_| LowerError::Invalid("truncation lower bound"))?;
        } else {
            self.enc
                .emit_instruction_word(fcmp_zero_word(MemSize::W, Fpr::D31));
            self.enc
                .b_cond_label(Condition::Lt, trap)
                .map_err(|_| LowerError::Invalid("truncation lower bound"))?;
        }
        self.enc.materialize_u32(upper, SCRATCH0);
        self.enc
            .emit_instruction_word(fmov_from_gpr_word(MemSize::W, Fpr::D30, SCRATCH0));
        self.enc
            .emit_instruction_word(fcmp_word(MemSize::W, Fpr::D31, Fpr::D30));
        self.enc
            .b_cond_label(Condition::Ge, trap)
            .map_err(|_| LowerError::Invalid("truncation upper bound"))?;
        self.enc
            .b_label(ok)
            .map_err(|_| LowerError::Invalid("truncation branch"))?;
        self.enc
            .bind_label(trap)
            .map_err(|_| LowerError::Invalid("truncation trap label"))?;
        let offset = self.enc.len();
        self.enc.brk(0);
        self.record_trap(offset, wasm_offset, TrapKind::OutOfBoundsTrunc, stack_map);
        self.enc
            .bind_label(ok)
            .map_err(|_| LowerError::Invalid("truncation ok label"))?;
        Ok(())
    }

    fn emit_truncation_check(
        &mut self,
        op: Op,
        wasm_offset: usize,
        stack_map: StackMap,
    ) -> Result<(), LowerError> {
        let (lower, upper) = match op {
            Op::I32TruncF64S => (Some(0xc1e0_0000_0000_0000), 0x41e0_0000_0000_0000),
            Op::I32TruncF64U => (None, 0x41f0_0000_0000_0000),
            Op::I64TruncF64S => (Some(0xc3e0_0000_0000_0000), 0x43e0_0000_0000_0000),
            Op::I64TruncF64U => (None, 0x43f0_0000_0000_0000),
            _ => return Err(LowerError::Unsupported("truncation")),
        };
        let trap = self.enc.new_label();
        let ok = self.enc.new_label();
        self.enc
            .emit_instruction_word(fcmp_word(MemSize::X, Fpr::D31, Fpr::D31));
        self.enc
            .b_cond_label(Condition::Vs, trap)
            .map_err(|_| LowerError::Invalid("truncation NaN branch"))?;
        if let Some(lower) = lower {
            self.enc.materialize_u64(lower, SCRATCH0);
            self.enc
                .emit_instruction_word(fmov_from_gpr_word(MemSize::X, Fpr::D30, SCRATCH0));
            self.enc
                .emit_instruction_word(fcmp_word(MemSize::X, Fpr::D31, Fpr::D30));
            self.enc
                .b_cond_label(Condition::Lt, trap)
                .map_err(|_| LowerError::Invalid("truncation lower bound"))?;
        } else {
            self.enc
                .emit_instruction_word(fcmp_zero_word(MemSize::X, Fpr::D31));
            self.enc
                .b_cond_label(Condition::Lt, trap)
                .map_err(|_| LowerError::Invalid("truncation lower bound"))?;
        }
        self.enc.materialize_u64(upper, SCRATCH0);
        self.enc
            .emit_instruction_word(fmov_from_gpr_word(MemSize::X, Fpr::D30, SCRATCH0));
        self.enc
            .emit_instruction_word(fcmp_word(MemSize::X, Fpr::D31, Fpr::D30));
        self.enc
            .b_cond_label(Condition::Ge, trap)
            .map_err(|_| LowerError::Invalid("truncation upper bound"))?;
        self.enc
            .b_label(ok)
            .map_err(|_| LowerError::Invalid("truncation branch"))?;
        self.enc
            .bind_label(trap)
            .map_err(|_| LowerError::Invalid("truncation trap label"))?;
        let offset = self.enc.len();
        self.enc.brk(0);
        self.record_trap(offset, wasm_offset, TrapKind::OutOfBoundsTrunc, stack_map);
        self.enc
            .bind_label(ok)
            .map_err(|_| LowerError::Invalid("truncation ok label"))?;
        Ok(())
    }

    fn store_value(&mut self, value: Value, offset: u32) -> Result<(), LowerError> {
        if matches!(value.ty, ValType::F32 | ValType::F64) {
            let size = if value.ty == ValType::F32 {
                MemSize::W
            } else {
                MemSize::X
            };
            let fpr = self.value_fpr(value, Fpr::D30)?;
            store_fp_slot(&mut self.enc, &self.layout, offset, fpr, size)?;
        } else {
            let reg = self.value_reg(value, SCRATCH0)?;
            store_slot(&mut self.enc, &self.layout, offset, reg)?;
        }
        Ok(())
    }

    fn value_reg(&mut self, value: Value, scratch: Gpr) -> Result<Gpr, LowerError> {
        match value.loc {
            Location::Reg(reg) => Ok(reg),
            Location::Slot(index) => {
                let slot = self.layout.stack_offset(index);
                load_slot(&mut self.enc, &self.layout, slot, scratch)?;
                Ok(scratch)
            }
            Location::Join(index) => {
                let slot = self.layout.join_offset(index);
                load_slot(&mut self.enc, &self.layout, slot, scratch)?;
                Ok(scratch)
            }
            Location::Fpr(_) => Err(LowerError::Invalid("expected an integer operand")),
        }
    }

    fn value_fpr(&mut self, value: Value, scratch: Fpr) -> Result<Fpr, LowerError> {
        match value.loc {
            Location::Fpr(fpr) => Ok(fpr),
            Location::Slot(index) => {
                let slot = self.layout.stack_offset(index);
                let size = if value.ty == ValType::F32 {
                    MemSize::W
                } else {
                    MemSize::X
                };
                load_fp_slot(&mut self.enc, &self.layout, slot, scratch, size)?;
                Ok(scratch)
            }
            Location::Join(index) => {
                let slot = self.layout.join_offset(index);
                let size = if value.ty == ValType::F32 {
                    MemSize::W
                } else {
                    MemSize::X
                };
                load_fp_slot(&mut self.enc, &self.layout, slot, scratch, size)?;
                Ok(scratch)
            }
            Location::Reg(_) => Err(LowerError::Invalid("expected an f64 operand")),
        }
    }

    /// Frees every operand at or above `base`, keeping the values below it.
    fn truncate(&mut self, base: usize) -> Result<(), LowerError> {
        if base > self.values.len() {
            return Err(LowerError::Invalid("value stack underflow"));
        }
        let drained: Vec<Value> = self.values.drain(base..).collect();
        for value in drained {
            self.free(value.loc);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_binary(
        &mut self,
        op: Op,
        size: DataSize,
        dst: Gpr,
        lhs: Gpr,
        rhs: Gpr,
        wasm_offset: usize,
        stack_map: StackMap,
    ) -> Result<(), LowerError> {
        match op {
            Op::I32Add | Op::I64Add => {
                self.enc.add_reg(size, dst, lhs, rhs, Shift::Lsl, 0)?;
            }
            Op::I32Sub | Op::I64Sub => {
                self.enc.sub_reg(size, dst, lhs, rhs, Shift::Lsl, 0)?;
            }
            Op::I32Mul | Op::I64Mul => {
                self.enc.mul(size, dst, lhs, rhs);
            }
            Op::I32And | Op::I64And => {
                self.enc.logical_shifted(
                    size,
                    LogicalOp::And,
                    dst,
                    lhs,
                    rhs,
                    Shift::Lsl,
                    0,
                    false,
                )?;
            }
            Op::I32Or | Op::I64Or => {
                self.enc.logical_shifted(
                    size,
                    LogicalOp::Orr,
                    dst,
                    lhs,
                    rhs,
                    Shift::Lsl,
                    0,
                    false,
                )?;
            }
            Op::I32Xor | Op::I64Xor => {
                self.enc.logical_shifted(
                    size,
                    LogicalOp::Eor,
                    dst,
                    lhs,
                    rhs,
                    Shift::Lsl,
                    0,
                    false,
                )?;
            }
            Op::I32Shl | Op::I64Shl => {
                self.enc.shift_reg(size, Shift::Lsl, dst, lhs, rhs)?;
            }
            Op::I32ShrS | Op::I64ShrS => {
                self.enc.shift_reg(size, Shift::Asr, dst, lhs, rhs)?;
            }
            Op::I32ShrU | Op::I64ShrU => {
                self.enc.shift_reg(size, Shift::Lsr, dst, lhs, rhs)?;
            }
            Op::I32DivS | Op::I64DivS | Op::I32DivU | Op::I64DivU => {
                self.zero_check(size, rhs, wasm_offset, stack_map.clone())?;
                let signed = matches!(op, Op::I32DivS | Op::I64DivS);
                if signed {
                    self.overflow_check(size, lhs, rhs, wasm_offset, stack_map)?;
                }
                self.enc.divide(size, signed, dst, lhs, rhs);
            }
            Op::I32RemS | Op::I64RemS | Op::I32RemU | Op::I64RemU => {
                self.zero_check(size, rhs, wasm_offset, stack_map)?;
                let signed = matches!(op, Op::I32RemS | Op::I64RemS);
                let quotient = self.alloc()?;
                self.enc.divide(size, signed, quotient, lhs, rhs);
                self.enc
                    .emit_instruction_word(madd_msub_word(size, dst, quotient, rhs, lhs, true));
                self.free(Location::Reg(quotient));
            }
            _ => return Err(LowerError::Unsupported("binary op")),
        }
        Ok(())
    }

    /// Computes `memory_base + pointer + offset` into a fresh register and
    /// checks that the whole access is within `memory_len`, trapping otherwise.
    /// Returns the address and the end address (both caller-freed).
    /// Checks that `pointer + offset + width - 1` is inside the current memory
    /// and returns `(base + pointer, access_offset)`. The offset is folded into
    /// the access when it is aligned and encodable, otherwise it is added to
    /// the address.
    fn memory_guard(
        &mut self,
        pointer: Gpr,
        offset: u32,
        size: MemSize,
        wasm_offset: usize,
        stack_map: StackMap,
    ) -> Result<(Gpr, i64), LowerError> {
        let boundary = u64::from(offset) + u64::from(size.bytes()) - 1;
        let ok = self.enc.new_label();
        if boundary == 0 {
            self.enc
                .cmp_reg(DataSize::X, pointer, MEMORY_LEN, Shift::Lsl, 0)?;
            self.enc
                .b_cond_label(Condition::Lo, ok)
                .map_err(|_| LowerError::Invalid("memory guard"))?;
        } else {
            let limit = self.alloc()?;
            if boundary <= u64::from(u32::MAX) {
                let boundary = boundary as u32;
                if boundary <= 0xfff {
                    self.enc.add_imm(DataSize::X, limit, pointer, boundary, 0)?;
                } else if boundary & 0xfff == 0 && boundary >> 12 <= 0xfff {
                    self.enc
                        .add_imm(DataSize::X, limit, pointer, boundary >> 12, 12)?;
                } else {
                    self.enc.materialize_u32(boundary, limit);
                    self.enc
                        .add_reg(DataSize::X, limit, pointer, limit, Shift::Lsl, 0)?;
                }
            } else {
                self.enc.materialize_u64(boundary, limit);
                self.enc
                    .add_reg(DataSize::X, limit, pointer, limit, Shift::Lsl, 0)?;
            }
            self.enc
                .cmp_reg(DataSize::X, limit, MEMORY_LEN, Shift::Lsl, 0)?;
            self.enc
                .b_cond_label(Condition::Lo, ok)
                .map_err(|_| LowerError::Invalid("memory guard"))?;
            self.free(Location::Reg(limit));
        }
        let trap_offset = self.enc.len();
        self.enc.brk(0);
        self.record_trap(
            trap_offset,
            wasm_offset,
            TrapKind::OutOfBoundsMemory,
            stack_map,
        );
        self.enc
            .bind_label(ok)
            .map_err(|_| LowerError::Invalid("memory guard label"))?;

        let address = self.alloc()?;
        self.enc
            .add_reg(DataSize::X, address, MEMORY_BASE, pointer, Shift::Lsl, 0)?;
        let width = i64::from(size.bytes());
        let offset = i64::from(offset);
        let access_offset = if offset != 0 && offset % width == 0 && offset / width <= 0xfff {
            offset
        } else {
            if offset != 0 {
                if offset <= 0xfff {
                    self.enc
                        .add_imm(DataSize::X, address, address, offset as u32, 0)?;
                } else {
                    let displacement = self.alloc()?;
                    self.enc.materialize_u32(offset as u32, displacement);
                    self.enc
                        .add_reg(DataSize::X, address, address, displacement, Shift::Lsl, 0)?;
                    self.free(Location::Reg(displacement));
                }
            }
            0
        };
        Ok((address, access_offset))
    }

    /// Rejects `INT_MIN / -1`, which traps in Wasm but is defined in AArch64.
    fn overflow_check(
        &mut self,
        size: DataSize,
        lhs: Gpr,
        rhs: Gpr,
        wasm_offset: usize,
        stack_map: StackMap,
    ) -> Result<(), LowerError> {
        let ok = self.enc.new_label();
        let temp = self.alloc()?;
        match size {
            DataSize::W => {
                self.enc.materialize_u32(i32::MIN as u32, temp);
                self.enc.cmp_reg(size, lhs, temp, Shift::Lsl, 0)?;
                self.enc
                    .b_cond_label(Condition::Ne, ok)
                    .map_err(|_| LowerError::Invalid("branch"))?;
                self.enc.materialize_u32(u32::MAX, temp);
            }
            DataSize::X => {
                self.enc.materialize_u64(i64::MIN as u64, temp);
                self.enc.cmp_reg(size, lhs, temp, Shift::Lsl, 0)?;
                self.enc
                    .b_cond_label(Condition::Ne, ok)
                    .map_err(|_| LowerError::Invalid("branch"))?;
                self.enc.materialize_u64(u64::MAX, temp);
            }
        }
        self.enc.cmp_reg(size, rhs, temp, Shift::Lsl, 0)?;
        self.enc
            .b_cond_label(Condition::Ne, ok)
            .map_err(|_| LowerError::Invalid("branch"))?;
        let offset = self.enc.len();
        self.enc.brk(0);
        self.record_trap(offset, wasm_offset, TrapKind::IntegerOverflow, stack_map);
        self.enc
            .bind_label(ok)
            .map_err(|_| LowerError::Invalid("label"))?;
        self.free(Location::Reg(temp));
        Ok(())
    }

    fn zero_check(
        &mut self,
        size: DataSize,
        divisor: Gpr,
        wasm_offset: usize,
        stack_map: StackMap,
    ) -> Result<(), LowerError> {
        let ok = self.enc.new_label();
        self.enc.cmp_imm(size, divisor, 0, 0)?;
        self.enc
            .b_cond_label(Condition::Ne, ok)
            .map_err(|_| LowerError::Invalid("branch"))?;
        let offset = self.enc.len();
        self.enc.brk(0);
        self.record_trap(
            offset,
            wasm_offset,
            TrapKind::IntegerDivideByZero,
            stack_map,
        );
        self.enc
            .bind_label(ok)
            .map_err(|_| LowerError::Invalid("label"))?;
        Ok(())
    }

    fn emit_return(&mut self) -> Result<(), LowerError> {
        let stack_map = self.stack_map(u32::from(self.result.is_some()));
        if let Some(result_type) = self.result
            && let Some(value) = self.values.last().copied()
        {
            if matches!(result_type, ValType::F32 | ValType::F64) {
                let size = if result_type == ValType::F32 {
                    MemSize::W
                } else {
                    MemSize::X
                };
                let source = self.value_fpr(value, Fpr::D0)?;
                if source != Fpr::D0 {
                    self.enc
                        .emit_instruction_word(super::fp::fmov_reg_word(size, Fpr::D0, source));
                }
            } else {
                let size = Self::size(value.ty);
                match value.loc {
                    Location::Reg(reg) => {
                        self.enc.mov_reg(size, RETURN, reg);
                    }
                    Location::Slot(index) => {
                        let slot = self.layout.stack_offset(index);
                        load_slot(&mut self.enc, &self.layout, slot, RETURN)?;
                    }
                    Location::Join(index) => {
                        let slot = self.layout.join_offset(index);
                        load_slot(&mut self.enc, &self.layout, slot, RETURN)?;
                    }
                    Location::Fpr(_) => {
                        return Err(LowerError::Invalid("integer result in an fpr"));
                    }
                }
            }
        }
        emit_epilogue(&mut self.enc, &self.layout)?;
        let offset = self.enc.len().saturating_sub(4);
        self.exits.push(ExitSite {
            offset,
            kind: ExitKind::Return,
            stack_map,
        });
        Ok(())
    }

    fn finish(&mut self, result: Option<ValType>, reachable: bool) -> Result<(), LowerError> {
        if reachable && let Some(expected) = result {
            let value = self
                .values
                .last()
                .copied()
                .ok_or(LowerError::Invalid("missing result"))?;
            if value.ty != expected {
                return Err(LowerError::Invalid("result type mismatch"));
            }
        }
        self.emit_return()
    }

    fn label_for(&mut self, index: usize) -> Result<Label, LowerError> {
        if let Some(&label) = self.labels.get(&index) {
            return Ok(label);
        }
        let label = self.enc.new_label();
        self.labels.insert(index, label);
        Ok(label)
    }
}

fn is_compare(op: Op) -> bool {
    matches!(
        op,
        Op::I32Eq
            | Op::I32Ne
            | Op::I32LtS
            | Op::I32LtU
            | Op::I32GtS
            | Op::I32GtU
            | Op::I32LeS
            | Op::I32LeU
            | Op::I32GeS
            | Op::I32GeU
            | Op::I64Eq
            | Op::I64Ne
            | Op::I64LtS
            | Op::I64LtU
            | Op::I64GtS
            | Op::I64GtU
            | Op::I64LeS
            | Op::I64LeU
            | Op::I64GeS
            | Op::I64GeU
    )
}

fn compare_condition(op: Op) -> Condition {
    match op {
        Op::I32Eq | Op::I64Eq => Condition::Eq,
        Op::I32Ne | Op::I64Ne => Condition::Ne,
        Op::I32LtS | Op::I64LtS => Condition::Lt,
        Op::I32LtU | Op::I64LtU => Condition::Lo,
        Op::I32GtS | Op::I64GtS => Condition::Gt,
        Op::I32GtU | Op::I64GtU => Condition::Hi,
        Op::I32LeS | Op::I64LeS => Condition::Le,
        Op::I32LeU | Op::I64LeU => Condition::Ls,
        Op::I32GeS | Op::I64GeS => Condition::Ge,
        Op::I32GeU | Op::I64GeU => Condition::Hs,
        _ => Condition::Eq,
    }
}

fn is_binary(op: Op) -> bool {
    matches!(
        op,
        Op::I32Add
            | Op::I32Sub
            | Op::I32Mul
            | Op::I32DivS
            | Op::I32DivU
            | Op::I32RemS
            | Op::I32RemU
            | Op::I32And
            | Op::I32Or
            | Op::I32Xor
            | Op::I32Shl
            | Op::I32ShrS
            | Op::I32ShrU
            | Op::I64Add
            | Op::I64Sub
            | Op::I64Mul
            | Op::I64DivS
            | Op::I64DivU
            | Op::I64RemS
            | Op::I64RemU
            | Op::I64And
            | Op::I64Or
            | Op::I64Xor
            | Op::I64Shl
            | Op::I64ShrS
            | Op::I64ShrU
    )
}
