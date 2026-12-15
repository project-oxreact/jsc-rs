// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/bytecode/{PreciseJumpTargetsInlines.h,CodeBlock.cpp}
//   Source/JavaScriptCore/jit/{JIT.cpp,JITCall.cpp,JITArithmetic.cpp,JITOpcodes.cpp,AssemblyHelpers.h}
//   Source/JavaScriptCore/llint/LowLevelInterpreter64.asm
//   Source/JavaScriptCore/dfg/DFGOSRExit.cpp
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! End-to-end analysis and compilation of real frontend script blocks.
//!
//! This module consumes a [`BlockView`] produced by the Rust frontend, decodes
//! its JSC bytecode with the pinned schema, classifies widths, arithmetic
//! feedback and control edges, computes CFG liveness, infers a bounded scalar
//! type for each virtual register, and (in later sections) emits a linked,
//! non-executable ARM64 block. Unsupported opcodes and effects are reported
//! explicitly rather than silently miscompiled.
//!
//! The analysis is bounded: instruction counts, branch targets and iteration
//! counts are checked, and only scalar `JSValue` constants (int32, double,
//! boolean, null, undefined) are accepted.
//!
//! # Emission contract
//!
//! [`compile_block`] lowers the analyzed subset into a leaf-frame [`LinkedBlock`].
//! Arguments arrive in `x0..x7`, the result leaves in `x0`, `x27` must hold
//! `JSValue::NumberTag`, and `x28` holds the remaining backedge budget on
//! entry; the block never writes either control register. Integer operations
//! use checked `adds`/`subs`/`smull` with overflow slow exits; unknown operands
//! use a guarded Int32 fast path with tag-check slow exits. Double operations
//! decode and re-encode the `JSVALUE64` double offset (`1 << 49`) around scalar
//! FP arithmetic. Virtual registers are assigned to `x9..x15` by liveness with
//! spill slots for the remainder; independent move runs use parallel-move
//! scheduling. Values live on both sides of a call are placed in saved
//! callee-saved registers or slots, and parameters that leave their argument
//! register do so in entry-edge moves after the prologue. Allocation runs over
//! the whole CFG, so joins and loop backedges share the same interference
//! graph and slot pool. Every slow exit records a stack map, a resume edge and a source
//! PC. The linked block is data only and is never mapped executable.
//!
//! # Numeric mixtures
//!
//! Values inferred as [`ValueKind::Number`] (or left [`ValueKind::Unknown`])
//! may be a tagged Int32 or an encoded Double at runtime. Arithmetic and
//! relational operators guard the tags, keep the exact Int32 fast path with an
//! overflow slow exit, and convert both sides to doubles otherwise. Division
//! always converts to doubles, matching JavaScript's IEEE result including
//! infinities and signed zero. The double
//! path compares with `fcmp`, so `-0 == 0`, `NaN != NaN` and ordered relational
//! comparisons match JavaScript. Every slow exit records a [`TypedStackMap`]
//! with the live values' homes and inferred kinds.
//!
//! Bitwise operators, shifts, `++`/`--`, `~`, `-` and the checked
//! `op_to_number`/`op_to_numeric`/`op_unsigned` conversions keep an exact
//! Int32 fast path and take a recorded slow exit when the operand is not in
//! the fast path's domain, rather than silently truncating a double.
//!
//! # Frame and spill slots
//!
//! The longest-lived virtual registers stay in the seven home registers. The
//! remaining values are coloured onto spill slots by an interference graph
//! built from per-instruction `live_in`/`live_out`; two values share a slot
//! only when they are never live at the same instruction. Because a block's
//! `live_out` is the union of its successors' `live_in`, the same proof covers
//! branch edges. [`CompiledScriptBlock::slot_reuse_is_sound`] re-checks the
//! invariant, and typed stack maps name the exact slot of every live value.
//!
//! # Loops and OSR
//!
//! Each natural loop backedge decrements `x28` and side-exits with
//! [`ScriptSlowExitKind::BudgetExceeded`] when it reaches zero; the resume PC is
//! the loop header. [`CompiledScriptBlock::osr_entries`] records each header's
//! compiled entry and precise live state, and
//! [`CompiledScriptBlock::side_exit_state`] returns the exact live homes, kinds,
//! resume PC and reason for any slow or budget exit.
//!
//! # Indexed access
//!
//! `op_get_by_val`/`op_put_by_val` become branch handoffs to a shared access
//! stub. Dynamic numeric keys are lowered through checked
//! `op_to_property_key`/`op_to_property_key_or_number` conversions, with the
//! surrounding `op_is_object`/`op_jundefined_or_null` fast-path tests emitted
//! locally; non-numeric or callable-key helpers take recorded slow exits. [`AccessHandoffSite`] records the bytecode PC, resume PC, base/key/value
//! operands and the destination home; [`CompiledScriptBlock::access_resume`]
//! returns the compiled re-entry and a post-access live set whose loaded value
//! is typed [`ValueKind::Unknown`]. A descriptor plan or the shared interpreter
//! may clobber caller-saved registers, so values live on both sides of the
//! access are allocated to saved callee registers or spill slots.
//!
//! # Calls and recovery
//!
//! A supported `op_call`/`op_call_ignore_result` emits a branch to a shared call
//! handoff stub: [`CallHandoffSite`] records the source PC, the bytecode resume
//! PC, the callee/argv/argc operands and the destination home. The dispatcher
//! resumes the compiled block at [`CompiledScriptBlock::resume_entry`] after the
//! VM completes the call. [`ScriptExecution`] mirrors the existing
//! `NativeExecution` seam (`Return`, `SlowExit`, `CallHandoff`, `BudgetExceeded`)
//! so slow exits and call handoffs can be recovered without native publication.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::bytecode::{DecodeError, FIRST_CONSTANT_REGISTER, Value, Width, instructions};
use crate::compiler::BlockView;
use crate::interpreter::RuntimeValue;
use crate::values::{NOT_CELL_MASK, ValueBits};

use super::integer::SiteId;

// Pinned opcode IDs for the supported subset (`bytecode/schema.rs`).
const OP_ENTER: u8 = 135;
const OP_MOV: u8 = 147;
const OP_GET_ARGUMENT: u8 = 52;
const OP_ADD: u8 = 161;
const OP_SUB: u8 = 164;
const OP_MUL: u8 = 162;
const OP_DIV: u8 = 163;
const OP_LESS: u8 = 152;
const OP_LESSEQ: u8 = 153;
const OP_GREATER: u8 = 154;
const OP_GREATEREQ: u8 = 155;
const OP_EQ: u8 = 148;
const OP_NEQ: u8 = 149;
const OP_STRICTEQ: u8 = 150;
const OP_NSTRICTEQ: u8 = 151;
const OP_JMP: u8 = 72;
const OP_JTRUE: u8 = 73;
const OP_JFALSE: u8 = 74;
const OP_JEQ: u8 = 80;
const OP_JNEQ: u8 = 82;
const OP_JSTRICTEQ: u8 = 81;
const OP_JNSTRICTEQ: u8 = 83;
const OP_JLESS: u8 = 84;
const OP_JLESSEQ: u8 = 85;
const OP_JGREATER: u8 = 86;
const OP_JGREATEREQ: u8 = 87;
const OP_JNLESS: u8 = 88;
const OP_JNLESSEQ: u8 = 89;
const OP_JNGREATER: u8 = 90;
const OP_JNGREATEREQ: u8 = 91;
const OP_JUNDEFINED_OR_NULL: u8 = 77;
const OP_IS_OBJECT: u8 = 180;
const OP_IS_CALLABLE: u8 = 181;
const OP_THROW_STATIC_ERROR: u8 = 117;
const OP_TO_PROPERTY_KEY: u8 = 110;
const OP_TO_PROPERTY_KEY_OR_NUMBER: u8 = 111;
const OP_RET: u8 = 107;
const OP_LOOP_HINT: u8 = 94;
const OP_CHECK_TRAPS: u8 = 125;
const OP_GET_BY_VAL: u8 = 39;
const OP_PUT_BY_VAL: u8 = 40;
const OP_PUT_BY_VAL_DIRECT: u8 = 41;
const OP_CALL: u8 = 27;
const OP_CALL_IGNORE_RESULT: u8 = 28;
const OP_BITAND: u8 = 165;
const OP_BITOR: u8 = 166;
const OP_BITXOR: u8 = 167;
const OP_LSHIFT: u8 = 168;
const OP_RSHIFT: u8 = 169;
const OP_URSHIFT: u8 = 160;
const OP_BITNOT: u8 = 193;
const OP_INC: u8 = 183;
const OP_DEC: u8 = 184;
const OP_NEGATE: u8 = 185;
const OP_TO_NUMBER: u8 = 191;
const OP_TO_NUMERIC: u8 = 192;
const OP_UNSIGNED: u8 = 194;

/// Which block of a compiled script is being analyzed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockClass {
    Entry,
    Function(u32),
}

/// Bytecode widths observed in a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WidthsUsed {
    pub narrow: bool,
    pub wide16: bool,
    pub wide32: bool,
}

impl WidthsUsed {
    fn record(&mut self, width: Width) {
        match width {
            Width::Narrow => self.narrow = true,
            Width::Wide16 => self.wide16 = true,
            Width::Wide32 => self.wide32 = true,
        }
    }

    #[must_use]
    pub const fn is_mixed(self) -> bool {
        (self.narrow as u8 + self.wide16 as u8 + self.wide32 as u8) > 1
    }
}

/// Static classification of one frontend block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptBlockInfo {
    pub class: BlockClass,
    pub locals: usize,
    pub parameters: usize,
    pub constants: usize,
    pub instructions: usize,
    pub widths: WidthsUsed,
    pub arithmetic_profiles: usize,
    pub profiles_used: usize,
    pub branches: usize,
    pub loops: usize,
}

/// Bounded scalar type inferred for a virtual register.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueKind {
    Int32,
    Double,
    Boolean,
    Null,
    Undefined,
    /// A numeric value that may be Int32 or Double at runtime.
    Number,
    /// Unknown at compile time; numeric operations use guarded fast paths.
    Unknown,
    /// Not a supported scalar (string, object, BigInt, symbol, ...).
    NonNumber,
}

impl ValueKind {
    #[must_use]
    pub const fn is_falsey_constant(self) -> Option<bool> {
        match self {
            Self::Boolean => None,
            Self::Null | Self::Undefined => Some(true),
            _ => None,
        }
    }
}

/// Documented effect that forced a block to be rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnsupportedEffect {
    Call,
    PropertyAccess,
    Allocation,
    Exception,
    TypeConversion,
    GlobalAccess,
    Other,
}

impl fmt::Display for UnsupportedEffect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Call => "call",
            Self::PropertyAccess => "property access",
            Self::Allocation => "allocation",
            Self::Exception => "exception",
            Self::TypeConversion => "type conversion",
            Self::GlobalAccess => "global/scope access",
            Self::Other => "other",
        })
    }
}

/// One unsupported opcode or effect with its bytecode location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedOp {
    pub offset: usize,
    pub opcode: &'static str,
    pub effect: UnsupportedEffect,
    pub reason: &'static str,
}

/// One basic block of the decoded bytecode stream, in instruction indices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BasicBlockInfo {
    pub start: usize,
    pub end: usize,
    pub successors: Vec<usize>,
}

/// A natural loop backedge discovered from the CFG.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopInfo {
    /// Instruction index of the loop header (branch target).
    pub header: usize,
    pub header_offset: usize,
    /// Instruction index of the backedge branch.
    pub backedge: usize,
    pub backedge_offset: usize,
    /// Values live at the header and therefore carried across the backedge.
    pub live: BTreeSet<i32>,
}

/// Result of decoding and analyzing one block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptAnalysis {
    pub info: ScriptBlockInfo,
    pub kinds: BTreeMap<i32, ValueKind>,
    pub live_in: Vec<BTreeSet<i32>>,
    pub live_out: Vec<BTreeSet<i32>>,
    /// Registers defined by each instruction.
    pub defs: Vec<BTreeSet<i32>>,
    /// Branch edges as `(source instruction index, target instruction index)`.
    pub branch_edges: Vec<(usize, usize)>,
    /// Basic blocks in instruction-index ranges.
    pub blocks: Vec<BasicBlockInfo>,
    /// Natural loop backedges with the header live set.
    pub loops: Vec<LoopInfo>,
    /// Values live on both sides of a call, which must survive the VM call.
    pub call_live: BTreeSet<i32>,
    /// Values live on both sides of an indexed access, which must survive the
    /// plan or shared-interpreter fallback.
    pub access_live: BTreeSet<i32>,
    pub arithmetic_feedback: Vec<(usize, u32)>,
    pub unsupported: Vec<UnsupportedOp>,
}

/// Errors from script-block analysis or compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptError {
    Decode(DecodeError),
    Unsupported(Vec<UnsupportedOp>),
    UnsupportedBranch { offset: usize },
    InvalidConstant { index: u32, reason: &'static str },
    InvalidRegister { offset: usize, register: i32 },
    UnsupportedValue { offset: usize, reason: &'static str },
    TooLarge { limit: usize },
    Frame(super::frame::FrameError),
    Encode(EncodeError),
    Block(super::linked::BlockError),
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Decode(error) => write!(f, "bytecode decode error: {error}"),
            Self::Unsupported(ops) => {
                let first = ops
                    .first()
                    .map(|op| format!("{} at {} ({})", op.opcode, op.offset, op.effect))
                    .unwrap_or_else(|| "none".to_owned());
                write!(f, "{} unsupported operation(s): {first}", ops.len())
            }
            Self::UnsupportedBranch { offset } => {
                write!(f, "unsupported branch form at {offset}")
            }
            Self::InvalidConstant { index, reason } => {
                write!(f, "constant {index} is not supported: {reason}")
            }
            Self::InvalidRegister { offset, register } => {
                write!(f, "invalid register {register} at {offset}")
            }
            Self::UnsupportedValue { offset, reason } => {
                write!(f, "unsupported value at {offset}: {reason}")
            }
            Self::TooLarge { limit } => write!(f, "block exceeds the {limit}-instruction bound"),
            Self::Frame(error) => write!(f, "frame error: {error}"),
            Self::Encode(error) => write!(f, "AArch64 encode error: {error}"),
            Self::Block(error) => write!(f, "linked block error: {error}"),
        }
    }
}

impl std::error::Error for ScriptError {}

impl From<DecodeError> for ScriptError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

impl From<super::frame::FrameError> for ScriptError {
    fn from(error: super::frame::FrameError) -> Self {
        Self::Frame(error)
    }
}

impl From<EncodeError> for ScriptError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<super::linked::BlockError> for ScriptError {
    fn from(error: super::linked::BlockError) -> Self {
        Self::Block(error)
    }
}

const MAX_INSTRUCTIONS: usize = 4096;

#[derive(Debug, Clone)]
struct DecodedOp {
    offset: usize,
    width: Width,
    opcode: u8,
    name: &'static str,
    operands: Vec<Value>,
    branch_target: Option<usize>,
    size: usize,
}

fn decode_ops(block: BlockView<'_>) -> Result<Vec<DecodedOp>, ScriptError> {
    let stream = &block.bytecode().bytes;
    let mut ops = Vec::new();
    for instruction in instructions(stream) {
        let instruction = instruction?;
        if ops.len() >= MAX_INSTRUCTIONS {
            return Err(ScriptError::TooLarge {
                limit: MAX_INSTRUCTIONS,
            });
        }
        let branch_target = instruction
            .branch_target(|offset| block.bytecode().out_of_line.get(&offset).copied())
            .map_err(|_| ScriptError::UnsupportedBranch {
                offset: instruction.offset(),
            })?;
        let operands: Vec<Value> = instruction
            .operands()
            .map(|operand| operand.value)
            .collect();
        ops.push(DecodedOp {
            offset: instruction.offset(),
            width: instruction.width(),
            opcode: instruction.opcode().id,
            name: instruction.opcode().name,
            operands,
            branch_target,
            size: instruction.size(),
        });
    }
    Ok(ops)
}

fn register(operands: &[Value], index: usize) -> Option<i32> {
    match operands.get(index)? {
        Value::Register(offset) => Some(*offset),
        _ => None,
    }
}

fn unsigned(operands: &[Value], index: usize) -> Option<u32> {
    match operands.get(index)? {
        Value::Unsigned(value) => Some(*value),
        _ => None,
    }
}

fn constant_index(register: i32) -> Option<u32> {
    (register >= FIRST_CONSTANT_REGISTER).then(|| (register - FIRST_CONSTANT_REGISTER) as u32)
}

fn constant_value(block: BlockView<'_>, index: u32) -> Result<ValueBits, ScriptError> {
    match block.constants().get(index as usize) {
        Some(RuntimeValue::Scalar(word)) => Ok(*word),
        Some(_) => Err(ScriptError::InvalidConstant {
            index,
            reason: "non-scalar constant",
        }),
        None => Err(ScriptError::InvalidConstant {
            index,
            reason: "constant index out of bounds",
        }),
    }
}

fn constant_kind(word: ValueBits) -> ValueKind {
    if word.is_int32() {
        ValueKind::Int32
    } else if word.is_boolean() {
        ValueKind::Boolean
    } else if word == ValueBits::NULL {
        ValueKind::Null
    } else if word == ValueBits::UNDEFINED {
        ValueKind::Undefined
    } else if word.is_double() {
        ValueKind::Double
    } else {
        ValueKind::NonNumber
    }
}

fn classify_effect(opcode: u8) -> UnsupportedEffect {
    match opcode {
        OP_CHECK_TRAPS | 116 | 117 => UnsupportedEffect::Exception,
        11 | 22 | 38 | 39 | 40 | 41 | 49 | 56 | 58 | 61 | 62 | 63 | 64 | 65 | 66 | 67 | 68 | 69
        | 70 | 71 => UnsupportedEffect::PropertyAccess,
        12 | 14 | 27 | 28 | 15 | 0 | 1 | 2 | 4 => UnsupportedEffect::Call,
        20 | 21 | 26 | 33 | 34 | 35 | 144 | 146 => UnsupportedEffect::Allocation,
        30 | 31 | 32 | 128 | 136 => UnsupportedEffect::GlobalAccess,
        183 | 184 | 185 | 186 | 188 | 191 | 192 | 194 | 160 | 165 | 166 | 167 | 168 | 169 => {
            UnsupportedEffect::TypeConversion
        }
        _ => UnsupportedEffect::Other,
    }
}

fn is_supported(opcode: u8) -> bool {
    matches!(
        opcode,
        OP_ENTER
            | OP_MOV
            | OP_GET_ARGUMENT
            | OP_ADD
            | OP_SUB
            | OP_MUL
            | OP_DIV
            | OP_LESS
            | OP_LESSEQ
            | OP_GREATER
            | OP_GREATEREQ
            | OP_EQ
            | OP_NEQ
            | OP_STRICTEQ
            | OP_NSTRICTEQ
            | OP_JMP
            | OP_JTRUE
            | OP_JFALSE
            | OP_JEQ
            | OP_JNEQ
            | OP_JSTRICTEQ
            | OP_JNSTRICTEQ
            | OP_JLESS
            | OP_JLESSEQ
            | OP_JGREATER
            | OP_JGREATEREQ
            | OP_JNLESS
            | OP_JNLESSEQ
            | OP_JNGREATER
            | OP_JNGREATEREQ
            | OP_JUNDEFINED_OR_NULL
            | OP_IS_OBJECT
            | OP_IS_CALLABLE
            | OP_THROW_STATIC_ERROR
            | OP_TO_PROPERTY_KEY
            | OP_TO_PROPERTY_KEY_OR_NUMBER
            | OP_RET
            | OP_LOOP_HINT
            | OP_GET_BY_VAL
            | OP_PUT_BY_VAL
            | OP_PUT_BY_VAL_DIRECT
            | OP_CALL
            | OP_CALL_IGNORE_RESULT
            | OP_BITAND
            | OP_BITOR
            | OP_BITXOR
            | OP_LSHIFT
            | OP_RSHIFT
            | OP_URSHIFT
            | OP_BITNOT
            | OP_INC
            | OP_DEC
            | OP_NEGATE
            | OP_TO_NUMBER
            | OP_TO_NUMERIC
            | OP_UNSIGNED
    )
}

/// Classify one block: widths, frame bounds, profiles and control edges.
pub fn classify_block(
    block: BlockView<'_>,
    class: BlockClass,
) -> Result<ScriptBlockInfo, ScriptError> {
    let ops = decode_ops(block)?;
    let mut widths = WidthsUsed::default();
    let mut branches = 0usize;
    let mut loops = 0usize;
    let mut profiles_used = 0usize;
    for op in &ops {
        widths.record(op.width);
        if matches!(op.opcode, OP_ADD | OP_SUB | OP_MUL) && unsigned(&op.operands, 3).is_some() {
            profiles_used += 1;
        }
        if let Some(target) = op.branch_target {
            branches += 1;
            if target <= op.offset {
                loops += 1;
            }
        }
    }
    Ok(ScriptBlockInfo {
        class,
        locals: block.locals(),
        parameters: block.parameters(),
        constants: block.constants().len(),
        instructions: ops.len(),
        widths,
        arithmetic_profiles: block.arithmetic_profiles().len(),
        profiles_used,
        branches,
        loops,
    })
}

fn operand_kind(
    block: BlockView<'_>,
    kinds: &BTreeMap<i32, ValueKind>,
    value: Value,
) -> Result<ValueKind, ScriptError> {
    match value {
        Value::Register(register) => {
            if let Some(index) = constant_index(register) {
                Ok(match constant_value(block, index) {
                    Ok(word) => constant_kind(word),
                    Err(ScriptError::InvalidConstant {
                        reason: "non-scalar constant",
                        ..
                    }) => ValueKind::NonNumber,
                    Err(error) => return Err(error),
                })
            } else {
                Ok(*kinds.get(&register).unwrap_or(&ValueKind::Unknown))
            }
        }
        _ => Ok(ValueKind::NonNumber),
    }
}

fn join(left: Option<ValueKind>, right: ValueKind) -> ValueKind {
    match left {
        None => right,
        Some(existing) if existing == right => existing,
        Some(_) => ValueKind::Unknown,
    }
}

fn is_numeric_kind(kind: ValueKind) -> bool {
    matches!(
        kind,
        ValueKind::Int32 | ValueKind::Double | ValueKind::Number | ValueKind::Unknown
    )
}

fn arithmetic_kind(left: ValueKind, right: ValueKind) -> ValueKind {
    match (left, right) {
        (ValueKind::Int32, ValueKind::Int32) => ValueKind::Int32,
        (ValueKind::Double, ValueKind::Double) => ValueKind::Double,
        _ if is_numeric_kind(left) && is_numeric_kind(right) => ValueKind::Number,
        _ => ValueKind::NonNumber,
    }
}

fn comparison_kind(left: ValueKind, right: ValueKind) -> ValueKind {
    match (left, right) {
        (ValueKind::Boolean, ValueKind::Boolean) => ValueKind::Boolean,
        _ if is_numeric_kind(left) && is_numeric_kind(right) => ValueKind::Boolean,
        _ => ValueKind::NonNumber,
    }
}

fn is_branch(opcode: u8) -> bool {
    matches!(
        opcode,
        OP_JMP
            | OP_JTRUE
            | OP_JFALSE
            | OP_JEQ
            | OP_JNEQ
            | OP_JSTRICTEQ
            | OP_JNSTRICTEQ
            | OP_JLESS
            | OP_JLESSEQ
            | OP_JGREATER
            | OP_JGREATEREQ
            | OP_JNLESS
            | OP_JNLESSEQ
            | OP_JNGREATER
            | OP_JNGREATEREQ
            | OP_JUNDEFINED_OR_NULL
    )
}

fn is_terminator(opcode: u8) -> bool {
    is_branch(opcode) || opcode == OP_RET
}

/// Decode, type-infer and compute liveness for one block.
pub fn analyze_block(
    block: BlockView<'_>,
    class: BlockClass,
) -> Result<ScriptAnalysis, ScriptError> {
    let ops = decode_ops(block)?;
    let info = classify_block(block, class)?;
    let mut unsupported = Vec::new();

    for op in &ops {
        if !is_supported(op.opcode) {
            unsupported.push(UnsupportedOp {
                offset: op.offset,
                opcode: op.name,
                effect: classify_effect(op.opcode),
                reason: "opcode is outside the bounded scalar subset",
            });
        }
    }

    // Bounded forward scalar type inference with loop fixpoint.
    let mut kinds: BTreeMap<i32, ValueKind> = BTreeMap::new();
    // Arguments are unknown at compile time.
    for index in 0..info.parameters {
        let offset = 6 + index as i32;
        kinds.insert(offset, ValueKind::Unknown);
    }
    let mut changed = true;
    let mut rounds = 0usize;
    while changed {
        changed = false;
        rounds += 1;
        if rounds > ops.len().saturating_mul(4).saturating_add(8) {
            break;
        }
        for op in &ops {
            let Some(dst) = register(&op.operands, 0) else {
                continue;
            };
            if constant_index(dst).is_some() {
                continue;
            }
            let inferred = match op.opcode {
                OP_MOV => {
                    let Some(src) = op.operands.get(1).copied() else {
                        continue;
                    };
                    operand_kind(block, &kinds, src)?
                }
                OP_GET_ARGUMENT | OP_CALL | OP_GET_BY_VAL => ValueKind::Unknown,
                OP_PUT_BY_VAL
                | OP_PUT_BY_VAL_DIRECT
                | OP_JUNDEFINED_OR_NULL
                | OP_THROW_STATIC_ERROR => continue,
                OP_IS_OBJECT | OP_IS_CALLABLE => ValueKind::Boolean,
                OP_TO_PROPERTY_KEY => ValueKind::NonNumber,
                OP_TO_PROPERTY_KEY_OR_NUMBER => {
                    let Some(src) = op.operands.get(1).copied() else {
                        continue;
                    };
                    operand_kind(block, &kinds, src)?
                }
                OP_ADD | OP_SUB | OP_MUL => {
                    let (Some(lhs), Some(rhs)) =
                        (op.operands.get(1).copied(), op.operands.get(2).copied())
                    else {
                        continue;
                    };
                    arithmetic_kind(
                        operand_kind(block, &kinds, lhs)?,
                        operand_kind(block, &kinds, rhs)?,
                    )
                }
                // JavaScript division always yields a Number, encoded here as
                // a double after both operands are converted.
                OP_DIV => ValueKind::Double,
                OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ | OP_EQ | OP_NEQ | OP_STRICTEQ
                | OP_NSTRICTEQ => {
                    let (Some(lhs), Some(rhs)) =
                        (op.operands.get(1).copied(), op.operands.get(2).copied())
                    else {
                        continue;
                    };
                    comparison_kind(
                        operand_kind(block, &kinds, lhs)?,
                        operand_kind(block, &kinds, rhs)?,
                    )
                }
                OP_BITAND | OP_BITOR | OP_BITXOR | OP_LSHIFT | OP_RSHIFT | OP_URSHIFT
                | OP_BITNOT | OP_UNSIGNED => ValueKind::Int32,
                OP_INC | OP_DEC => match kinds.get(&dst).copied().unwrap_or(ValueKind::Unknown) {
                    ValueKind::Int32 => ValueKind::Int32,
                    ValueKind::Double | ValueKind::Number | ValueKind::Unknown => ValueKind::Number,
                    other => other,
                },
                OP_NEGATE => {
                    let Some(operand) = op.operands.get(1).copied() else {
                        continue;
                    };
                    match operand_kind(block, &kinds, operand)? {
                        ValueKind::Double => ValueKind::Double,
                        ValueKind::Int32 | ValueKind::Number | ValueKind::Unknown => {
                            ValueKind::Number
                        }
                        _ => ValueKind::NonNumber,
                    }
                }
                OP_TO_NUMBER | OP_TO_NUMERIC => {
                    let Some(operand) = op.operands.get(1).copied() else {
                        continue;
                    };
                    match operand_kind(block, &kinds, operand)? {
                        ValueKind::Boolean | ValueKind::Null => ValueKind::Int32,
                        ValueKind::Undefined | ValueKind::Double => ValueKind::Double,
                        ValueKind::Int32 => ValueKind::Int32,
                        ValueKind::Number | ValueKind::Unknown => ValueKind::Number,
                        ValueKind::NonNumber => ValueKind::NonNumber,
                    }
                }
                _ => continue,
            };
            let merged = join(kinds.get(&dst).copied(), inferred);
            if kinds.get(&dst) != Some(&merged) {
                kinds.insert(dst, merged);
                changed = true;
            }
        }
    }

    // Flag unsupported operand kinds and non-scalar constants.
    for op in &ops {
        if !is_supported(op.opcode)
            || op.opcode == OP_MOV
            || matches!(
                op.opcode,
                OP_GET_BY_VAL
                    | OP_PUT_BY_VAL
                    | OP_PUT_BY_VAL_DIRECT
                    | OP_THROW_STATIC_ERROR
                    | OP_TO_PROPERTY_KEY
                    | OP_TO_PROPERTY_KEY_OR_NUMBER
                    | OP_IS_CALLABLE
            )
        {
            continue;
        }
        let mut check = |value: Value, offset: usize| -> Result<(), ScriptError> {
            if let Value::Register(register) = value
                && let Some(index) = constant_index(register)
            {
                let word = constant_value(block, index)?;
                if constant_kind(word) == ValueKind::NonNumber {
                    unsupported.push(UnsupportedOp {
                        offset,
                        opcode: op.name,
                        effect: UnsupportedEffect::Other,
                        reason: "non-scalar constant",
                    });
                }
            }
            Ok(())
        };
        for (index, value) in op.operands.iter().copied().enumerate() {
            check(value, op.offset)?;
            let _ = index;
        }
    }

    // Flag operand/result kinds that the bounded emitter cannot lower.
    for op in &ops {
        if !is_supported(op.opcode) {
            continue;
        }
        let dst = register(&op.operands, 0);
        match op.opcode {
            OP_ADD | OP_SUB | OP_MUL | OP_DIV | OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ
            | OP_EQ | OP_NEQ => {
                if let Some(dst) = dst
                    && matches!(kinds.get(&dst), Some(&ValueKind::NonNumber))
                {
                    unsupported.push(UnsupportedOp {
                        offset: op.offset,
                        opcode: op.name,
                        effect: UnsupportedEffect::TypeConversion,
                        reason: "non-numeric operand or mixed numeric kinds",
                    });
                }
            }
            OP_JTRUE | OP_JFALSE => {
                if let Some(value) = op.operands.first().copied()
                    && operand_kind(block, &kinds, value)? == ValueKind::NonNumber
                {
                    unsupported.push(UnsupportedOp {
                        offset: op.offset,
                        opcode: op.name,
                        effect: UnsupportedEffect::TypeConversion,
                        reason: "truthiness of a non-scalar value",
                    });
                }
            }
            OP_JEQ | OP_JNEQ | OP_JSTRICTEQ | OP_JNSTRICTEQ | OP_JLESS | OP_JLESSEQ
            | OP_JGREATER | OP_JGREATEREQ | OP_JNLESS | OP_JNLESSEQ | OP_JNGREATER
            | OP_JNGREATEREQ => {
                let left = op
                    .operands
                    .first()
                    .map(|value| operand_kind(block, &kinds, *value))
                    .transpose()?
                    .unwrap_or(ValueKind::NonNumber);
                let right = op
                    .operands
                    .get(1)
                    .map(|value| operand_kind(block, &kinds, *value))
                    .transpose()?
                    .unwrap_or(ValueKind::NonNumber);
                let allowed = (is_numeric_kind(left) && is_numeric_kind(right))
                    || (left == ValueKind::Boolean && right == ValueKind::Boolean);
                if !allowed {
                    unsupported.push(UnsupportedOp {
                        offset: op.offset,
                        opcode: op.name,
                        effect: UnsupportedEffect::TypeConversion,
                        reason: "unsupported equality operand kinds",
                    });
                }
            }
            OP_RET => {
                if let Some(value) = op.operands.first().copied()
                    && operand_kind(block, &kinds, value)? == ValueKind::NonNumber
                {
                    unsupported.push(UnsupportedOp {
                        offset: op.offset,
                        opcode: op.name,
                        effect: UnsupportedEffect::Other,
                        reason: "non-scalar return value",
                    });
                }
            }
            OP_GET_ARGUMENT if !matches!(op.operands.get(1), Some(Value::Int(value)) if (0..8).contains(value)) =>
            {
                unsupported.push(UnsupportedOp {
                    offset: op.offset,
                    opcode: op.name,
                    effect: UnsupportedEffect::Other,
                    reason: "argument index outside x0..x7",
                });
            }
            _ => {}
        }
        for value in &op.operands {
            if let Value::Register(5) = value {
                unsupported.push(UnsupportedOp {
                    offset: op.offset,
                    opcode: op.name,
                    effect: UnsupportedEffect::Other,
                    reason: "`this` is not modelled by the bounded ABI",
                });
            }
        }
    }

    let mut arithmetic_feedback = Vec::new();
    for op in &ops {
        if matches!(op.opcode, OP_ADD | OP_SUB | OP_MUL)
            && let Some(profile) = unsigned(&op.operands, 3)
        {
            arithmetic_feedback.push((op.offset, profile));
        }
    }

    let (live_in, live_out, defs) = compute_liveness(&ops)?;

    let mut index_of = BTreeMap::new();
    for (index, op) in ops.iter().enumerate() {
        index_of.insert(op.offset, index);
    }
    let mut branch_edges = Vec::new();
    for (index, op) in ops.iter().enumerate() {
        if let Some(target) = op.branch_target
            && let Some(&target_index) = index_of.get(&target)
        {
            branch_edges.push((index, target_index));
        }
    }

    let mut blocks = Vec::new();
    let mut leaders = BTreeSet::new();
    leaders.insert(0usize);
    for (index, op) in ops.iter().enumerate() {
        if let Some(target) = op.branch_target
            && let Some(&target_index) = index_of.get(&target)
        {
            leaders.insert(target_index);
        }
        if is_terminator(op.opcode) && index + 1 < ops.len() {
            leaders.insert(index + 1);
        }
    }
    let leaders: Vec<usize> = leaders.into_iter().collect();
    for (position, &start) in leaders.iter().enumerate() {
        let end = leaders.get(position + 1).copied().unwrap_or(ops.len());
        let last = end.saturating_sub(1);
        let mut successors = Vec::new();
        if let Some(op) = ops.get(last) {
            let fallthrough = (end < ops.len()).then_some(end);
            match op.opcode {
                OP_JMP => {
                    if let Some(target) = op.branch_target
                        && let Some(&target_index) = index_of.get(&target)
                    {
                        successors.push(target_index);
                    }
                }
                OP_JTRUE
                | OP_JFALSE
                | OP_JEQ
                | OP_JNEQ
                | OP_JSTRICTEQ
                | OP_JNSTRICTEQ
                | OP_JLESS
                | OP_JLESSEQ
                | OP_JGREATER
                | OP_JGREATEREQ
                | OP_JNLESS
                | OP_JNLESSEQ
                | OP_JNGREATER
                | OP_JNGREATEREQ
                | OP_JUNDEFINED_OR_NULL => {
                    if let Some(target) = op.branch_target
                        && let Some(&target_index) = index_of.get(&target)
                    {
                        successors.push(target_index);
                    }
                    if let Some(next) = fallthrough {
                        successors.push(next);
                    }
                }
                OP_RET => {}
                _ => {
                    if let Some(next) = fallthrough {
                        successors.push(next);
                    }
                }
            }
        }
        blocks.push(BasicBlockInfo {
            start,
            end,
            successors,
        });
    }

    let mut loops = Vec::new();
    for &(source, target) in &branch_edges {
        if target <= source {
            loops.push(LoopInfo {
                header: target,
                header_offset: ops[target].offset,
                backedge: source,
                backedge_offset: ops[source].offset,
                live: live_in[target].clone(),
            });
        }
    }
    loops.sort_by_key(|loop_info| (loop_info.header, loop_info.backedge));
    loops.dedup_by_key(|loop_info| (loop_info.header, loop_info.backedge));

    let mut call_live = BTreeSet::new();
    let mut access_live = BTreeSet::new();
    for (index, op) in ops.iter().enumerate() {
        if matches!(op.opcode, OP_CALL | OP_CALL_IGNORE_RESULT) {
            call_live.extend(live_in[index].intersection(&live_out[index]).copied());
        }
        if matches!(
            op.opcode,
            OP_GET_BY_VAL | OP_PUT_BY_VAL | OP_PUT_BY_VAL_DIRECT
        ) {
            access_live.extend(live_in[index].intersection(&live_out[index]).copied());
        }
    }

    Ok(ScriptAnalysis {
        info,
        kinds,
        live_in,
        live_out,
        defs,
        branch_edges,
        blocks,
        loops,
        call_live,
        access_live,
        arithmetic_feedback,
        unsupported,
    })
}

type LiveSets = Vec<BTreeSet<i32>>;

// The five-register call header precedes the receiver and argument window.
// Reject unsupported frames before expanding a bytecode count into a live set.
fn call_window(argc: u32, argv: u32, offset: usize) -> Result<std::ops::Range<i32>, ScriptError> {
    const MAX_CALL_SLOTS: u32 = 4096;
    // A host handoff with no argument bank has no live receiver either.
    if argc == 0 && argv == 0 {
        return Ok(0..0);
    }
    if argc == 0 || argc > MAX_CALL_SLOTS || argv > i32::MAX as u32 || argv < 5 + argc {
        return Err(ScriptError::UnsupportedValue {
            offset,
            reason: "invalid or oversized call window",
        });
    }
    let receiver = 5 - argv as i32;
    Ok(receiver..receiver + argc as i32)
}

/// Liveness over virtual registers, precise across the block CFG.
fn compute_liveness(ops: &[DecodedOp]) -> Result<(LiveSets, LiveSets, LiveSets), ScriptError> {
    let count = ops.len();
    if count == 0 {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    }
    let mut index_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (index, op) in ops.iter().enumerate() {
        index_of.insert(op.offset, index);
    }

    let uses_defs = |op: &DecodedOp| -> Result<_, ScriptError> {
        let mut uses = BTreeSet::new();
        let mut defs = BTreeSet::new();
        let mut use_operand = |value: Value| {
            if let Value::Register(register) = value
                && constant_index(register).is_none()
            {
                uses.insert(register);
            }
        };
        match op.opcode {
            OP_MOV => {
                if let Some(dst) = register(&op.operands, 0)
                    && constant_index(dst).is_none()
                {
                    defs.insert(dst);
                }
                if let Some(src) = op.operands.get(1).copied() {
                    use_operand(src);
                }
            }
            OP_GET_ARGUMENT => {
                if let Some(dst) = register(&op.operands, 0) {
                    defs.insert(dst);
                }
            }
            OP_GET_BY_VAL => {
                if let Some(dst) = register(&op.operands, 0) {
                    defs.insert(dst);
                }
                if let Some(base) = op.operands.get(1).copied() {
                    use_operand(base);
                }
                if let Some(property) = op.operands.get(2).copied() {
                    use_operand(property);
                }
            }
            OP_PUT_BY_VAL | OP_PUT_BY_VAL_DIRECT => {
                for index in 0..3 {
                    if let Some(value) = op.operands.get(index).copied() {
                        use_operand(value);
                    }
                }
            }
            OP_CALL | OP_CALL_IGNORE_RESULT => {
                let callee_index = usize::from(op.opcode == OP_CALL);
                if op.opcode == OP_CALL
                    && let Some(dst) = register(&op.operands, 0)
                {
                    defs.insert(dst);
                }
                if let Some(callee) = op.operands.get(callee_index).copied() {
                    use_operand(callee);
                }
                let argc = unsigned(&op.operands, callee_index + 1).unwrap_or(0);
                let argv = unsigned(&op.operands, callee_index + 2).unwrap_or(0);
                uses.extend(call_window(argc, argv, op.offset)?);
            }
            OP_ADD | OP_SUB | OP_MUL | OP_DIV | OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ
            | OP_EQ | OP_NEQ | OP_BITAND | OP_BITOR | OP_BITXOR | OP_LSHIFT | OP_RSHIFT
            | OP_URSHIFT => {
                if let Some(dst) = register(&op.operands, 0) {
                    defs.insert(dst);
                }
                if let Some(lhs) = op.operands.get(1).copied() {
                    use_operand(lhs);
                }
                if let Some(rhs) = op.operands.get(2).copied() {
                    use_operand(rhs);
                }
            }
            OP_BITNOT | OP_NEGATE | OP_TO_NUMBER | OP_TO_NUMERIC | OP_UNSIGNED => {
                if let Some(dst) = register(&op.operands, 0) {
                    defs.insert(dst);
                }
                if let Some(operand) = op.operands.get(1).copied() {
                    use_operand(operand);
                }
            }
            OP_INC | OP_DEC => {
                if let Some(register) = register(&op.operands, 0) {
                    uses.insert(register);
                    defs.insert(register);
                }
            }
            OP_JTRUE | OP_JFALSE | OP_JUNDEFINED_OR_NULL => {
                if let Some(value) = op.operands.first().copied() {
                    use_operand(value);
                }
            }
            OP_IS_OBJECT | OP_IS_CALLABLE => {
                if let Some(dst) = register(&op.operands, 0) {
                    defs.insert(dst);
                }
                if let Some(value) = op.operands.get(1).copied() {
                    use_operand(value);
                }
            }
            OP_THROW_STATIC_ERROR => {
                if let Some(value) = op.operands.first().copied() {
                    use_operand(value);
                }
            }
            OP_TO_PROPERTY_KEY | OP_TO_PROPERTY_KEY_OR_NUMBER => {
                if let Some(dst) = register(&op.operands, 0) {
                    defs.insert(dst);
                }
                if let Some(src) = op.operands.get(1).copied() {
                    use_operand(src);
                }
            }
            OP_JEQ | OP_JNEQ | OP_JSTRICTEQ | OP_JNSTRICTEQ | OP_JLESS | OP_JLESSEQ
            | OP_JGREATER | OP_JGREATEREQ | OP_JNLESS | OP_JNLESSEQ | OP_JNGREATER
            | OP_JNGREATEREQ => {
                if let Some(lhs) = op.operands.first().copied() {
                    use_operand(lhs);
                }
                if let Some(rhs) = op.operands.get(1).copied() {
                    use_operand(rhs);
                }
            }
            OP_RET => {
                if let Some(value) = op.operands.first().copied() {
                    use_operand(value);
                }
            }
            _ => {}
        }
        Ok((uses, defs))
    };

    let mut op_uses = Vec::with_capacity(count);
    let mut op_defs = Vec::with_capacity(count);
    for op in ops {
        let (uses, defs) = uses_defs(op)?;
        op_uses.push(uses);
        op_defs.push(defs);
    }

    // Basic-block leaders.
    let mut leaders = BTreeSet::new();
    leaders.insert(0usize);
    for (index, op) in ops.iter().enumerate() {
        if let Some(target) = op.branch_target
            && let Some(&target_index) = index_of.get(&target)
        {
            leaders.insert(target_index);
        }
        if is_terminator(op.opcode) && index + 1 < count {
            leaders.insert(index + 1);
        }
    }
    let leaders: Vec<usize> = leaders.into_iter().collect();
    let mut block_of = vec![0usize; count];
    for (block_index, &start) in leaders.iter().enumerate() {
        let end = leaders.get(block_index + 1).copied().unwrap_or(count);
        for slot in block_of.iter_mut().take(end).skip(start) {
            *slot = block_index;
        }
    }

    let block_count = leaders.len();
    let block_end = |block_index: usize| leaders.get(block_index + 1).copied().unwrap_or(count);
    let mut successors: Vec<Vec<usize>> = vec![Vec::new(); block_count];
    for (block_index, &_start) in leaders.iter().enumerate() {
        let end = block_end(block_index);
        let last = end - 1;
        let op = &ops[last];
        let fallthrough = (end < count).then(|| block_of[end]);
        match op.opcode {
            OP_JMP => {
                if let Some(target) = op.branch_target
                    && let Some(&target_index) = index_of.get(&target)
                {
                    successors[block_index].push(block_of[target_index]);
                }
            }
            OP_JTRUE
            | OP_JFALSE
            | OP_JEQ
            | OP_JNEQ
            | OP_JSTRICTEQ
            | OP_JNSTRICTEQ
            | OP_JLESS
            | OP_JLESSEQ
            | OP_JGREATER
            | OP_JGREATEREQ
            | OP_JNLESS
            | OP_JNLESSEQ
            | OP_JNGREATER
            | OP_JNGREATEREQ
            | OP_JUNDEFINED_OR_NULL => {
                if let Some(target) = op.branch_target
                    && let Some(&target_index) = index_of.get(&target)
                {
                    successors[block_index].push(block_of[target_index]);
                }
                if let Some(next) = fallthrough {
                    successors[block_index].push(next);
                }
            }
            OP_RET => {}
            _ => {
                if let Some(next) = fallthrough {
                    successors[block_index].push(next);
                }
            }
        }
    }

    // Per-block use/def (uses before first definition).
    let mut block_use = vec![BTreeSet::new(); block_count];
    let mut block_def = vec![BTreeSet::new(); block_count];
    for (block_index, &start) in leaders.iter().enumerate() {
        let end = block_end(block_index);
        for index in start..end {
            for register in &op_uses[index] {
                if !block_def[block_index].contains(register) {
                    block_use[block_index].insert(*register);
                }
            }
            for register in &op_defs[index] {
                block_def[block_index].insert(*register);
            }
        }
    }

    // Fixpoint live-in/live-out.
    let mut block_live_in = vec![BTreeSet::new(); block_count];
    let mut block_live_out = vec![BTreeSet::new(); block_count];
    let mut changed = true;
    let mut rounds = 0usize;
    while changed {
        changed = false;
        rounds += 1;
        if rounds > block_count.saturating_mul(4).saturating_add(8) {
            break;
        }
        for block_index in (0..block_count).rev() {
            let mut out = BTreeSet::new();
            for successor in &successors[block_index] {
                out.extend(block_live_in[*successor].iter().copied());
            }
            let mut in_set = block_use[block_index].clone();
            for register in &out {
                if !block_def[block_index].contains(register) {
                    in_set.insert(*register);
                }
            }
            if out != block_live_out[block_index] || in_set != block_live_in[block_index] {
                block_live_out[block_index] = out;
                block_live_in[block_index] = in_set;
                changed = true;
            }
        }
    }

    // Per-instruction liveness within each block.
    let mut live_in = vec![BTreeSet::new(); count];
    let mut live_out = vec![BTreeSet::new(); count];
    for (block_index, &start) in leaders.iter().enumerate() {
        let end = block_end(block_index);
        let mut live = block_live_out[block_index].clone();
        for index in (start..end).rev() {
            live_out[index] = live.clone();
            let mut in_set = live.clone();
            for register in &op_defs[index] {
                in_set.remove(register);
            }
            for register in &op_uses[index] {
                in_set.insert(*register);
            }
            live_in[index] = in_set.clone();
            live = in_set;
        }
    }

    Ok((live_in, live_out, op_defs))
}

/// Site identity for a bytecode instruction.
#[must_use]
pub const fn instruction_site(index: usize) -> SiteId {
    SiteId(index as u32)
}

// ---------------------------------------------------------------------------
// Bounded emission.
// ---------------------------------------------------------------------------

use super::access::AccessKind;
use super::double::{
    fadd_word, fcmp_word, fcmp_zero_word, fmov_from_gpr_word, fmov_to_gpr_word, fmul_word,
    fsub_word, scvtf_w_word,
};
use super::frame::{FrameKind, FrameLayout, emit_stack_adjust};
use super::integer::{LabelId, schedule_parallel_moves};
use super::linked::{BlockBuilder, BlockError, LinkedBlock};
use super::metadata::{ResumeEdge, StackMapEntry};
use super::{
    AddOp, Condition, DataSize, EncodeError, Gpr, LogicalOp, MemOp, MemSize, MoveWideOp, Shift,
    add_sub_imm_flags_word, add_sub_reg_flags_word, compare_imm_word, compare_reg_word, cset_word,
    load_store_unsigned_word, logical_shifted_reg_word, mov_reg_word, move_wide_word, smull_word,
    sxtw_word,
};

const SCRATCH_A: Gpr = Gpr::X16;
const SCRATCH_B: Gpr = Gpr::X17;
const SCRATCH_C: Gpr = Gpr::X8;
const MOVE_SCRATCH: Gpr = Gpr::X8;
/// Caller-provided remaining backedge budget, decremented at loop backedges.
const BACKEDGE_BUDGET: Gpr = Gpr::X28;
const NUMBER_TAG: Gpr = Gpr::X27;
const HOME_REGS: [Gpr; 7] = [
    Gpr::X9,
    Gpr::X10,
    Gpr::X11,
    Gpr::X12,
    Gpr::X13,
    Gpr::X14,
    Gpr::X15,
];
/// Callee-saved home registers for values live across a VM call. The prologue
/// and epilogue save and restore exactly the ones that are used.
const CALLEE_HOME_REGS: [Gpr; 7] = [
    Gpr::X19,
    Gpr::X20,
    Gpr::X21,
    Gpr::X22,
    Gpr::X23,
    Gpr::X24,
    Gpr::X25,
];
const DOUBLE_OFFSET: u64 = 1 << 49;

/// Why control leaves a compiled script block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptSlowExitKind {
    LhsNotInt32,
    RhsNotInt32,
    Int32Overflow,
    UnsupportedTruthiness,
    UnsupportedEquality,
    NonNumberOperand,
    NonScalarConstant,
    UnsupportedCallableCheck,
    ThrowStaticError,
    ToPropertyKeySlow,
    BudgetExceeded,
}

impl fmt::Display for ScriptSlowExitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LhsNotInt32 => "lhs-not-int32",
            Self::RhsNotInt32 => "rhs-not-int32",
            Self::Int32Overflow => "int32-overflow",
            Self::UnsupportedTruthiness => "unsupported-truthiness",
            Self::UnsupportedEquality => "unsupported-equality",
            Self::NonNumberOperand => "non-number-operand",
            Self::NonScalarConstant => "non-scalar-constant",
            Self::UnsupportedCallableCheck => "unsupported-callable-check",
            Self::ThrowStaticError => "throw-static-error",
            Self::ToPropertyKeySlow => "to-property-key-slow",
            Self::BudgetExceeded => "budget-exceeded",
        })
    }
}

/// A linked slow exit recorded for a compiled script block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptSlowExit {
    pub site: SiteId,
    pub kind: ScriptSlowExitKind,
    /// Source bytecode instruction that produced the exit.
    pub bytecode_offset: usize,
    /// Byte offset of the emitted exit branch.
    pub byte_offset: usize,
    /// Bytecode PC at which the interpreter resumes.
    pub resume_pc: usize,
    pub target_offset: usize,
}

/// A virtual register's physical home at a handoff site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptHome {
    ArgReg(Gpr),
    Reg(Gpr),
    Slot(u32),
}

/// A supported `op_call`/`op_call_ignore_result` handoff site.
///
/// The call emits a branch at `code_offset` to the shared call handoff stub,
/// which signals the safe dispatcher to run the call in the VM. The dispatcher
/// re-enters the compiled block at the recorded resume entry (the byte after the
/// branch) with the destination value materialized; the stub leaves the frame
/// intact because the dispatcher owns unwinding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallHandoffSite {
    pub pc: usize,
    pub resume_pc: usize,
    pub instruction: usize,
    pub code_offset: usize,
    pub callee: i32,
    pub argc: u32,
    pub argv: u32,
    pub dst: Option<i32>,
    pub dst_home: Option<ScriptHome>,
}

/// One supported indexed access that hands off to a plan or interpreter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessHandoffSite {
    pub pc: usize,
    pub resume_pc: usize,
    pub instruction: usize,
    pub kind: AccessKind,
    pub code_offset: usize,
    pub stub_offset: usize,
    pub dst: Option<i32>,
    pub dst_home: Option<ScriptHome>,
    pub base: i32,
    pub property: i32,
    pub value: Option<i32>,
}

/// How the dispatcher re-enters a compiled block after an indexed access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessResume {
    pub pc: usize,
    pub resume_pc: usize,
    pub resume_entry: usize,
    pub dst_home: Option<ScriptHome>,
    pub dst_kind: ValueKind,
    pub live: Vec<TypedStackValue>,
}

/// How the dispatcher re-enters a compiled block after a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallResume {
    pub pc: usize,
    pub resume_pc: usize,
    pub resume_entry: usize,
    pub dst_home: Option<ScriptHome>,
    /// The destination was produced by the VM, so its kind is not trusted.
    pub dst_kind: ValueKind,
    /// Values live after the call, with the destination typed as unknown.
    pub live: Vec<TypedStackValue>,
}

/// A move required at the compiled entry edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryMove {
    pub source: Gpr,
    pub destination: ScriptHome,
}

/// An on-stack replacement entry for a loop header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsrEntry {
    pub bytecode_offset: usize,
    pub code_offset: usize,
    /// Bytecode PC to resume at when the budget side exit fires.
    pub backedge_pc: usize,
    pub live: Vec<TypedStackValue>,
}

/// The precise interpreter state at a slow exit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideExitState {
    pub resume_pc: usize,
    pub reason: ScriptSlowExitKind,
    pub live: Vec<TypedStackValue>,
}

/// Measured allocation and emission totals for one compiled block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllocationMetrics {
    pub instructions: usize,
    pub frame_size: u32,
    pub spill_slots: u32,
    pub spilled_registers: usize,
    pub unique_slot_baseline: usize,
    pub spill_reduction: usize,
    pub saved_gprs: usize,
    pub call_live: usize,
    pub access_live: usize,
    pub entry_moves: usize,
    pub blocks: usize,
    pub loops: usize,
}

/// One typed live value in a script stack map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypedStackValue {
    pub register: i32,
    pub home: ScriptHome,
    pub kind: ValueKind,
}

/// A precise typed stack map at a script slow exit or call handoff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedStackMap {
    pub byte_offset: usize,
    pub values: Vec<TypedStackValue>,
}

/// A safe dispatcher outcome, mirroring the existing Baseline execution seam
/// (`NativeExecution`) without executing native code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptExecution {
    Return {
        value: u64,
        remaining_budget: usize,
    },
    SlowExit {
        pc: usize,
        reason: ScriptSlowExitKind,
        remaining_budget: usize,
    },
    CallHandoff {
        pc: usize,
        resume_pc: usize,
        remaining_budget: usize,
    },
    BudgetExceeded {
        pc: usize,
    },
}

/// A compiled, non-executable script block plus its analysis and slow exits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledScriptBlock {
    pub linked: LinkedBlock,
    pub info: ScriptBlockInfo,
    pub analysis: ScriptAnalysis,
    pub slow_exits: Vec<ScriptSlowExit>,
    pub call_handoffs: Vec<CallHandoffSite>,
    pub resume_entries: BTreeMap<usize, usize>,
    pub call_stub_offset: usize,
    pub typed_stack_maps: Vec<TypedStackMap>,
    /// Physical home of every virtual register, including reused spill slots.
    pub homes: BTreeMap<i32, ScriptHome>,
    /// Moves performed after the prologue to place call-live parameters.
    pub entry_moves: Vec<EntryMove>,
    /// Callee-saved registers saved by the prologue for call-live values.
    pub saved_gprs: Vec<Gpr>,
    /// Loop-header OSR entries with their precise live state.
    pub osr_entries: Vec<OsrEntry>,
    /// Indexed-access handoff sites.
    pub access_handoffs: Vec<AccessHandoffSite>,
    pub access_stub_offset: usize,
}

impl CompiledScriptBlock {
    /// Code offset of the compiled resume entry for a bytecode offset.
    #[must_use]
    pub fn resume_entry(&self, bytecode_offset: usize) -> Option<usize> {
        self.resume_entries.get(&bytecode_offset).copied()
    }

    /// Safe dispatcher outcome for a recorded slow exit.
    #[must_use]
    pub fn slow_exit_outcome(
        &self,
        exit: &ScriptSlowExit,
        remaining_budget: usize,
    ) -> ScriptExecution {
        if exit.kind == ScriptSlowExitKind::BudgetExceeded {
            ScriptExecution::BudgetExceeded { pc: exit.resume_pc }
        } else {
            ScriptExecution::SlowExit {
                pc: exit.resume_pc,
                reason: exit.kind,
                remaining_budget,
            }
        }
    }

    /// Safe dispatcher outcome for a recorded call handoff.
    #[must_use]
    pub fn call_handoff_outcome(
        &self,
        site: &CallHandoffSite,
        remaining_budget: usize,
    ) -> ScriptExecution {
        ScriptExecution::CallHandoff {
            pc: site.pc,
            resume_pc: site.resume_pc,
            remaining_budget,
        }
    }

    /// Continuation metadata for a call handoff: where to store the VM result
    /// and which compiled instruction to re-enter. The result is deliberately
    /// typed [`ValueKind::Unknown`], so later numeric operations re-guard it.
    #[must_use]
    pub fn call_resume(&self, site: &CallHandoffSite) -> Option<CallResume> {
        let resume_entry = self.resume_entry(site.resume_pc)?;
        let dst_kind = site
            .dst
            .and_then(|register| self.analysis.kinds.get(&register).copied())
            .unwrap_or(ValueKind::Unknown);
        let live = self
            .analysis
            .live_out
            .get(site.instruction)
            .into_iter()
            .flatten()
            .filter_map(|register| {
                let home = self.homes.get(register).copied()?;
                let kind = if Some(*register) == site.dst {
                    ValueKind::Unknown
                } else {
                    self.analysis
                        .kinds
                        .get(register)
                        .copied()
                        .unwrap_or(ValueKind::Unknown)
                };
                Some(TypedStackValue {
                    register: *register,
                    home,
                    kind,
                })
            })
            .collect();
        Some(CallResume {
            pc: site.pc,
            resume_pc: site.resume_pc,
            resume_entry,
            dst_home: site.dst_home,
            dst_kind,
            live,
        })
    }

    /// Precise live state at a slow exit, including the resume PC and reason.
    #[must_use]
    pub fn side_exit_state(&self, exit: &ScriptSlowExit) -> Option<SideExitState> {
        let map = self.typed_stack_map_at(exit.byte_offset)?;
        Some(SideExitState {
            resume_pc: exit.resume_pc,
            reason: exit.kind,
            live: map.values.clone(),
        })
    }

    /// The backedge budget side exit, if the block has a loop.
    #[must_use]
    pub fn budget_exit(&self) -> Option<&ScriptSlowExit> {
        self.slow_exits
            .iter()
            .find(|exit| exit.kind == ScriptSlowExitKind::BudgetExceeded)
    }

    /// Continuation metadata for an indexed access: where to store a loaded
    /// value and which compiled instruction to re-enter. The loaded value is
    /// typed Unknown because the plan or interpreter produced it.
    #[must_use]
    pub fn access_resume(&self, site: &AccessHandoffSite) -> Option<AccessResume> {
        let resume_entry = self.resume_entry(site.resume_pc)?;
        let dst_kind = site
            .dst
            .and_then(|register| self.analysis.kinds.get(&register).copied())
            .unwrap_or(ValueKind::Unknown);
        let live = self
            .analysis
            .live_out
            .get(site.instruction)
            .into_iter()
            .flatten()
            .filter_map(|register| {
                let home = self.homes.get(register).copied()?;
                let kind = if Some(*register) == site.dst {
                    ValueKind::Unknown
                } else {
                    self.analysis
                        .kinds
                        .get(register)
                        .copied()
                        .unwrap_or(ValueKind::Unknown)
                };
                Some(TypedStackValue {
                    register: *register,
                    home,
                    kind,
                })
            })
            .collect();
        Some(AccessResume {
            pc: site.pc,
            resume_pc: site.resume_pc,
            resume_entry,
            dst_home: site.dst_home,
            dst_kind,
            live,
        })
    }

    /// Exact interpreter resume PC for an indexed access fallback.
    #[must_use]
    pub fn access_fallback_pc(&self, site: &AccessHandoffSite) -> usize {
        site.pc
    }

    /// Measured instruction count, frame and spill totals for this block.
    #[must_use]
    pub fn allocation_metrics(&self) -> AllocationMetrics {
        let spill_slots = self.spill_slot_count();
        let spilled_registers = self
            .homes
            .values()
            .filter(|home| matches!(home, ScriptHome::Slot(_)))
            .count();
        AllocationMetrics {
            instructions: self.linked.code_size / 4,
            frame_size: self.linked.frame.frame_size,
            spill_slots,
            spilled_registers,
            unique_slot_baseline: spilled_registers,
            spill_reduction: spilled_registers.saturating_sub(spill_slots as usize),
            saved_gprs: self.saved_gprs.len(),
            call_live: self.analysis.call_live.len(),
            access_live: self.analysis.access_live.len(),
            entry_moves: self.entry_moves.len(),
            blocks: self.analysis.blocks.len(),
            loops: self.analysis.loops.len(),
        }
    }

    /// Number of distinct spill slots after liveness-based reuse.
    #[must_use]
    pub fn spill_slot_count(&self) -> u32 {
        self.homes
            .values()
            .filter_map(|home| match home {
                ScriptHome::Slot(slot) => Some(*slot + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }

    /// Whether two distinct values that are live at the same instruction never
    /// share a spill slot. This checks both `live_in` and `live_out` at every
    /// instruction, which covers branch edges because a block's `live_out` is
    /// the union of its successors' `live_in`.
    #[must_use]
    pub fn slot_reuse_is_sound(&self) -> bool {
        for point in 0..self.analysis.live_in.len() {
            let mut owners: BTreeMap<u32, i32> = BTreeMap::new();
            for register in self.analysis.live_in[point]
                .iter()
                .chain(self.analysis.live_out[point].iter())
                .chain(self.analysis.defs[point].iter())
            {
                if let Some(ScriptHome::Slot(slot)) = self.homes.get(register) {
                    match owners.get(slot) {
                        Some(&other) if other != *register => return false,
                        Some(_) => {}
                        None => {
                            owners.insert(*slot, *register);
                        }
                    }
                }
            }
        }
        true
    }

    /// Typed stack map at an emitted byte offset.
    #[must_use]
    pub fn typed_stack_map_at(&self, byte_offset: usize) -> Option<&TypedStackMap> {
        self.typed_stack_maps
            .iter()
            .find(|map| map.byte_offset == byte_offset)
    }

    /// Find the slow exit whose branch is at `byte_offset` and return its
    /// dispatcher outcome.
    #[must_use]
    pub fn slow_exit_at(
        &self,
        byte_offset: usize,
        remaining_budget: usize,
    ) -> Option<ScriptExecution> {
        self.slow_exits
            .iter()
            .find(|exit| exit.byte_offset == byte_offset)
            .map(|exit| self.slow_exit_outcome(exit, remaining_budget))
    }
}

/// Map a safe outcome onto the existing Baseline `NativeExecution` seam.
#[cfg(feature = "baseline-jit")]
impl From<ScriptExecution> for super::super::function::NativeExecution {
    fn from(execution: ScriptExecution) -> Self {
        use super::super::function::SlowExitReason;
        match execution {
            ScriptExecution::Return {
                value,
                remaining_budget,
            } => Self::Return {
                value: crate::interpreter::RuntimeValue::Scalar(
                    crate::values::ValueBits::from_raw(value),
                ),
                remaining_budget,
            },
            ScriptExecution::SlowExit {
                pc,
                reason,
                remaining_budget,
            } => Self::SlowExit {
                pc,
                reason: match reason {
                    ScriptSlowExitKind::LhsNotInt32 => SlowExitReason::LhsNotInt32,
                    ScriptSlowExitKind::RhsNotInt32 => SlowExitReason::RhsNotInt32,
                    ScriptSlowExitKind::Int32Overflow => SlowExitReason::Int32Overflow,
                    ScriptSlowExitKind::UnsupportedTruthiness
                    | ScriptSlowExitKind::UnsupportedEquality
                    | ScriptSlowExitKind::NonNumberOperand
                    | ScriptSlowExitKind::NonScalarConstant
                    | ScriptSlowExitKind::UnsupportedCallableCheck => {
                        SlowExitReason::NonInt32OrBooleanCondition
                    }
                    ScriptSlowExitKind::ThrowStaticError => SlowExitReason::ThrowStaticError,
                    ScriptSlowExitKind::ToPropertyKeySlow | ScriptSlowExitKind::BudgetExceeded => {
                        SlowExitReason::NonInt32OrBooleanCondition
                    }
                },
                remaining_budget,
            },
            ScriptExecution::CallHandoff {
                pc,
                resume_pc,
                remaining_budget,
            } => Self::CallHandoff {
                pc,
                resume_pc,
                remaining_budget,
            },
            ScriptExecution::BudgetExceeded { pc } => Self::BudgetExceeded { pc },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Home {
    ArgReg(Gpr),
    Reg(Gpr),
    Slot(u32),
}

struct Allocation {
    homes: BTreeMap<i32, Home>,
    frame: FrameLayout,
    entry_moves: Vec<(Gpr, Home)>,
    saved_gprs: Vec<Gpr>,
}

fn allocate(block: BlockView<'_>, analysis: &ScriptAnalysis) -> Result<Allocation, ScriptError> {
    let parameters = analysis.info.parameters;
    if parameters > 8 {
        return Err(ScriptError::UnsupportedValue {
            offset: 0,
            reason: "more than 8 parameters",
        });
    }
    let mut homes = BTreeMap::new();
    for index in 0..parameters {
        homes.insert(
            6 + index as i32,
            Home::ArgReg(argument_register(index as u8)),
        );
    }

    let live_range = |register: i32| {
        let first = analysis
            .live_in
            .iter()
            .position(|set| set.contains(&register));
        let last = analysis
            .live_out
            .iter()
            .rposition(|set| set.contains(&register));
        match (first, last) {
            (Some(first), Some(last)) => last.saturating_sub(first),
            _ => 0,
        }
    };

    let mut candidates: Vec<(i32, usize)> = Vec::new();
    for &register in analysis.kinds.keys() {
        if register >= FIRST_CONSTANT_REGISTER || register == 5 {
            continue;
        }
        if homes.contains_key(&register) {
            continue;
        }
        let range = live_range(register);
        candidates.push((register, range));
    }
    candidates.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));

    // Liveness-aware handoff preservation: values live on both sides of a
    // call or indexed access cannot stay in caller-saved home registers. Give
    // them a callee-saved register (saved by the prologue) or a spill slot.
    // Parameters that need this move out of their argument register at the
    // entry edge.
    let preserved = |register: i32| {
        analysis.call_live.contains(&register) || analysis.access_live.contains(&register)
    };
    let mut call_parameters: Vec<(i32, usize)> = (0..parameters)
        .map(|index| 6 + index as i32)
        .filter(|register| preserved(*register))
        .map(|register| (register, live_range(register)))
        .collect();
    call_parameters.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    for (register, _) in &call_parameters {
        homes.remove(register);
    }

    let mut call_candidates: Vec<(i32, usize)> = candidates
        .iter()
        .copied()
        .filter(|(register, _)| preserved(*register))
        .collect();
    call_candidates.extend(call_parameters.iter().copied());
    call_candidates.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));

    let mut spilled_candidates: BTreeSet<i32> = BTreeSet::new();
    let mut saved_gprs: Vec<Gpr> = Vec::new();
    for (index, (register, _)) in call_candidates.iter().enumerate() {
        if index < CALLEE_HOME_REGS.len() {
            let home = CALLEE_HOME_REGS[index];
            homes.insert(*register, Home::Reg(home));
            saved_gprs.push(home);
        } else {
            spilled_candidates.insert(*register);
        }
    }
    for (index, (register, _)) in candidates
        .iter()
        .filter(|(register, _)| !preserved(*register))
        .enumerate()
    {
        if index < HOME_REGS.len() {
            homes.insert(*register, Home::Reg(HOME_REGS[index]));
        } else {
            spilled_candidates.insert(*register);
        }
    }

    // Entry-edge moves for parameter values that left their argument register.
    let mut entry_moves = Vec::new();
    for &(register, _) in &call_parameters {
        let argument = argument_register((register - 6) as u8);
        let home = homes[&register];
        if home != Home::ArgReg(argument) {
            entry_moves.push((argument, home));
        }
    }
    saved_gprs.sort_by_key(|register| register.code());
    saved_gprs.dedup();

    // Interference: two spilled values may share a slot only when they are
    // never simultaneously live at an instruction. Definitions also conflict
    // because they write their home even when dead. `live_out` is the union of
    // successors' `live_in`, so joins and loop backedges are covered.
    let mut conflicts: BTreeMap<i32, BTreeSet<i32>> = spilled_candidates
        .iter()
        .map(|register| (*register, BTreeSet::new()))
        .collect();
    for point in 0..analysis.live_in.len() {
        let mut live: Vec<i32> = Vec::new();
        for register in analysis.live_in[point]
            .iter()
            .chain(analysis.live_out[point].iter())
            .chain(analysis.defs[point].iter())
        {
            if spilled_candidates.contains(register) && !live.contains(register) {
                live.push(*register);
            }
        }
        for (index, left) in live.iter().enumerate() {
            for right in &live[index + 1..] {
                conflicts.get_mut(left).expect("spill set").insert(*right);
                conflicts.get_mut(right).expect("spill set").insert(*left);
            }
        }
    }

    let first_live = |register: i32| {
        analysis
            .live_in
            .iter()
            .position(|set| set.contains(&register))
            .unwrap_or(usize::MAX)
    };
    let mut order: Vec<i32> = spilled_candidates.iter().copied().collect();
    order.sort_by_key(|register| (first_live(*register), *register));

    let mut slots: BTreeMap<i32, u32> = BTreeMap::new();
    for register in order {
        let mut used = BTreeSet::new();
        for other in &conflicts[&register] {
            if let Some(slot) = slots.get(other) {
                used.insert(*slot);
            }
        }
        let slot = (0u32..)
            .find(|slot| !used.contains(slot))
            .expect("unbounded slot search");
        if slot >= 4095 {
            return Err(ScriptError::UnsupportedValue {
                offset: 0,
                reason: "spill slot area exceeds the 12-bit scaled offset",
            });
        }
        slots.insert(register, slot);
    }
    let slot_count = slots.values().map(|slot| slot + 1).max().unwrap_or(0);
    for (register, slot) in slots {
        homes.insert(register, Home::Slot(slot));
    }

    let frame = FrameLayout::new(FrameKind::Leaf, &saved_gprs, &[], 0, slot_count * 8)
        .map_err(ScriptError::Frame)?;
    let _ = block;
    Ok(Allocation {
        homes,
        frame,
        entry_moves,
        saved_gprs,
    })
}

fn argument_register(index: u8) -> Gpr {
    match index {
        0 => Gpr::X0,
        1 => Gpr::X1,
        2 => Gpr::X2,
        3 => Gpr::X3,
        4 => Gpr::X4,
        5 => Gpr::X5,
        6 => Gpr::X6,
        _ => Gpr::X7,
    }
}

struct ScriptCompiler<'a> {
    builder: BlockBuilder,
    frame: FrameLayout,
    allocation: Allocation,
    analysis: ScriptAnalysis,
    ops: Vec<DecodedOp>,
    block: BlockView<'a>,
    slow_label: LabelId,
    slow_exits: Vec<ScriptSlowExit>,
    next_exit_site: u32,
    offset_labels: BTreeMap<usize, LabelId>,
    branch_targets: BTreeSet<usize>,
    call_handoffs: Vec<CallHandoffSite>,
    resume_entries: BTreeMap<usize, usize>,
    call_stub: LabelId,
    call_stub_offset: usize,
    typed_stack_maps: Vec<TypedStackMap>,
    entry_moves: Vec<(Gpr, Home)>,
    backedges: BTreeSet<usize>,
    access_handoffs: Vec<AccessHandoffSite>,
    access_stub: LabelId,
    access_stub_offset: usize,
}

impl<'a> ScriptCompiler<'a> {
    fn new(
        block: BlockView<'a>,
        analysis: ScriptAnalysis,
        ops: Vec<DecodedOp>,
        allocation: Allocation,
    ) -> Result<Self, ScriptError> {
        let frame = allocation.frame.clone();
        let entry_moves = allocation.entry_moves.clone();
        let backedges = analysis
            .loops
            .iter()
            .map(|loop_info| loop_info.backedge_offset)
            .collect();
        let mut builder = BlockBuilder::new(frame.clone());
        let slow_label = builder.new_label().map_err(ScriptError::Block)?;
        let call_stub = builder.new_label().map_err(ScriptError::Block)?;
        let access_stub = builder.new_label().map_err(ScriptError::Block)?;
        let next_exit_site = ops.len() as u32;
        let branch_targets = ops_branch_targets(&ops);
        // Create labels for every branch target before emission so backward
        // targets can be bound when their offset is first reached.
        let mut offset_labels = BTreeMap::new();
        for target in &branch_targets {
            let label = builder.new_label().map_err(ScriptError::Block)?;
            offset_labels.insert(*target, label);
        }
        Ok(Self {
            builder,
            frame,
            allocation,
            analysis,
            ops,
            block,
            slow_label,
            slow_exits: Vec::new(),
            next_exit_site,
            offset_labels,
            branch_targets,
            call_handoffs: Vec::new(),
            resume_entries: BTreeMap::new(),
            call_stub,
            call_stub_offset: 0,
            typed_stack_maps: Vec::new(),
            entry_moves,
            backedges,
            access_handoffs: Vec::new(),
            access_stub,
            access_stub_offset: 0,
        })
    }

    fn label_for_offset(&mut self, offset: usize) -> Result<LabelId, ScriptError> {
        if let Some(&label) = self.offset_labels.get(&offset) {
            return Ok(label);
        }
        let label = self.builder.new_label().map_err(ScriptError::Block)?;
        self.offset_labels.insert(offset, label);
        Ok(label)
    }

    fn bind_offset(&mut self, offset: usize) -> Result<(), ScriptError> {
        if let Some(&label) = self.offset_labels.get(&offset) {
            self.builder.bind(label).map_err(ScriptError::Block)?;
        }
        Ok(())
    }

    fn kind_of(&self, value: Value) -> Result<ValueKind, ScriptError> {
        match value {
            Value::Register(register) => {
                if let Some(index) = constant_index(register) {
                    Ok(constant_kind(constant_value(self.block, index)?))
                } else {
                    Ok(*self
                        .analysis
                        .kinds
                        .get(&register)
                        .unwrap_or(&ValueKind::Unknown))
                }
            }
            _ => Ok(ValueKind::NonNumber),
        }
    }

    fn home(&self, register: i32) -> Result<Home, ScriptError> {
        self.allocation
            .homes
            .get(&register)
            .copied()
            .ok_or(ScriptError::InvalidRegister {
                offset: 0,
                register,
            })
    }

    /// Absolute byte offset from `sp` of a spill-slot index. Saved callee
    /// registers occupy the front of the frame, so the spill area can start
    /// above zero; the frame layout checks the slot is inside the spill area.
    fn slot_offset(&self, slot: u32) -> Result<i64, ScriptError> {
        self.frame
            .spill_address(slot * 8)
            .map(i64::from)
            .ok_or(ScriptError::UnsupportedValue {
                offset: 0,
                reason: "spill slot outside the frame",
            })
    }

    fn materialize(&mut self, value: u64, dst: Gpr) -> Result<(), ScriptError> {
        let chunks: [u16; 4] = [
            (value & 0xffff) as u16,
            ((value >> 16) & 0xffff) as u16,
            ((value >> 32) & 0xffff) as u16,
            ((value >> 48) & 0xffff) as u16,
        ];
        let Some(first) = chunks.iter().position(|&chunk| chunk != 0) else {
            let word = move_wide_word(DataSize::X, MoveWideOp::Movz, 0, 0, dst)
                .map_err(ScriptError::Encode)?;
            self.builder.encoder_mut().emit_instruction_word(word);
            return Ok(());
        };
        let word = move_wide_word(
            DataSize::X,
            MoveWideOp::Movz,
            first as u32,
            chunks[first],
            dst,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        for (index, &chunk) in chunks.iter().enumerate().skip(first + 1) {
            if chunk != 0 {
                let word = move_wide_word(DataSize::X, MoveWideOp::Movk, index as u32, chunk, dst)
                    .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
            }
        }
        Ok(())
    }

    fn load_operand(&mut self, value: Value, dst: Gpr) -> Result<(), ScriptError> {
        match value {
            Value::Register(register) => {
                if let Some(index) = constant_index(register) {
                    let word = constant_value(self.block, index)?;
                    self.materialize(word.raw(), dst)
                } else {
                    let home = self.home(register)?;
                    self.load_home(home, dst)
                }
            }
            _ => Err(ScriptError::UnsupportedValue {
                offset: 0,
                reason: "operand is not a virtual register",
            }),
        }
    }

    fn load_home(&mut self, home: Home, dst: Gpr) -> Result<(), ScriptError> {
        match home {
            Home::ArgReg(reg) | Home::Reg(reg) => {
                if reg.code() != dst.code() {
                    let word = mov_reg_word(DataSize::X, dst, reg);
                    self.builder.encoder_mut().emit_instruction_word(word);
                }
                Ok(())
            }
            Home::Slot(slot) => {
                let word = load_store_unsigned_word(
                    MemSize::X,
                    MemOp::Load,
                    dst,
                    Gpr::SP,
                    self.slot_offset(slot)?,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                Ok(())
            }
        }
    }

    fn store_home(&mut self, home: Home, src: Gpr) -> Result<(), ScriptError> {
        match home {
            Home::ArgReg(reg) | Home::Reg(reg) => {
                if reg.code() != src.code() {
                    let word = mov_reg_word(DataSize::X, reg, src);
                    self.builder.encoder_mut().emit_instruction_word(word);
                }
                Ok(())
            }
            Home::Slot(slot) => {
                let word = load_store_unsigned_word(
                    MemSize::X,
                    MemOp::Store,
                    src,
                    Gpr::SP,
                    self.slot_offset(slot)?,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                Ok(())
            }
        }
    }

    /// Decrement the caller-provided backedge budget and side-exit at zero.
    fn emit_backedge_check(&mut self, index: usize, resume_pc: usize) -> Result<(), ScriptError> {
        let word = add_sub_imm_flags_word(
            DataSize::X,
            AddOp::Sub,
            true,
            BACKEDGE_BUDGET,
            BACKEDGE_BUDGET,
            1,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_slow_branch_to(
            index,
            Condition::Eq,
            ScriptSlowExitKind::BudgetExceeded,
            resume_pc,
        )
    }

    fn emit_slow_branch(
        &mut self,
        index: usize,
        condition: Condition,
        kind: ScriptSlowExitKind,
    ) -> Result<(), ScriptError> {
        let resume_pc = self.ops[index].offset;
        self.emit_slow_branch_to(index, condition, kind, resume_pc)
    }

    fn emit_slow_branch_to(
        &mut self,
        index: usize,
        condition: Condition,
        kind: ScriptSlowExitKind,
        resume_pc: usize,
    ) -> Result<(), ScriptError> {
        let exit_site = SiteId(self.next_exit_site);
        self.next_exit_site = self.next_exit_site.saturating_add(1);
        self.builder
            .begin_site(exit_site)
            .map_err(ScriptError::Block)?;
        let bytecode_offset = self.ops[index].offset;
        let branch_offset = self.builder.len();
        if condition == Condition::Al {
            self.builder
                .branch(exit_site, self.slow_label)
                .map_err(ScriptError::Block)?;
        } else {
            self.builder
                .cond_branch(exit_site, condition, self.slow_label)
                .map_err(ScriptError::Block)?;
        }
        self.builder
            .end_site(exit_site)
            .map_err(ScriptError::Block)?;
        self.builder.set_resume_offset(exit_site, bytecode_offset);
        self.builder.add_resume_edge(ResumeEdge {
            site: exit_site,
            bytecode_offset,
            byte_offset: branch_offset,
        });

        let mut gprs = Vec::new();
        let mut slots = Vec::new();
        for register in &self.analysis.live_in[index] {
            if let Some(home) = self.allocation.homes.get(register).copied() {
                match home {
                    Home::ArgReg(reg) | Home::Reg(reg) => gprs.push(reg),
                    Home::Slot(slot) => slots.push(self.slot_offset(slot)? as u32),
                }
            }
        }
        let map = StackMapEntry::new(branch_offset, &gprs, &[], &slots, &self.frame)
            .map_err(|error| ScriptError::Block(BlockError::Metadata(error)))?;
        self.builder.add_stack_map(map);

        let values = self
            .analysis
            .live_in
            .get(index)
            .into_iter()
            .flatten()
            .filter_map(|register| {
                let home = self.allocation.homes.get(register).copied()?;
                let kind = self
                    .analysis
                    .kinds
                    .get(register)
                    .copied()
                    .unwrap_or(ValueKind::Unknown);
                Some(TypedStackValue {
                    register: *register,
                    home: public_home(home),
                    kind,
                })
            })
            .collect();
        self.typed_stack_maps.push(TypedStackMap {
            byte_offset: branch_offset,
            values,
        });

        self.slow_exits.push(ScriptSlowExit {
            site: exit_site,
            kind,
            bytecode_offset,
            byte_offset: branch_offset,
            resume_pc,
            target_offset: 0,
        });
        Ok(())
    }

    fn emit_guarded_operand(
        &mut self,
        index: usize,
        value: Value,
        scratch: Gpr,
        side: ScriptSlowExitKind,
    ) -> Result<(), ScriptError> {
        self.load_operand(value, scratch)?;
        if self.kind_of(value)? == ValueKind::Int32 {
            return Ok(());
        }
        let word = compare_reg_word(DataSize::X, AddOp::Sub, scratch, NUMBER_TAG, Shift::Lsl, 0)
            .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_slow_branch(index, Condition::Lo, side)
    }

    fn emit_int_binary(
        &mut self,
        index: usize,
        opcode: u8,
        lhs: Value,
        rhs: Value,
        guarded_lhs: bool,
        guarded_rhs: bool,
    ) -> Result<(), ScriptError> {
        if guarded_lhs {
            self.emit_guarded_operand(index, lhs, SCRATCH_A, ScriptSlowExitKind::LhsNotInt32)?;
        } else {
            self.load_operand(lhs, SCRATCH_A)?;
        }
        if guarded_rhs {
            self.emit_guarded_operand(index, rhs, SCRATCH_B, ScriptSlowExitKind::RhsNotInt32)?;
        } else {
            self.load_operand(rhs, SCRATCH_B)?;
        }
        self.emit_int_binary_body(index, opcode)
    }

    /// Integer add/sub/mul over the raw tagged values already in the scratch
    /// registers, with an overflow slow exit and a boxed result in `SCRATCH_A`.
    fn emit_int_binary_body(&mut self, index: usize, opcode: u8) -> Result<(), ScriptError> {
        match opcode {
            OP_ADD | OP_SUB => {
                let op = if opcode == OP_ADD {
                    AddOp::Add
                } else {
                    AddOp::Sub
                };
                let word = add_sub_reg_flags_word(
                    DataSize::W,
                    op,
                    true,
                    SCRATCH_A,
                    SCRATCH_A,
                    SCRATCH_B,
                    Shift::Lsl,
                    0,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.emit_slow_branch(index, Condition::Vs, ScriptSlowExitKind::Int32Overflow)?;
            }
            OP_MUL => {
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(smull_word(SCRATCH_A, SCRATCH_A, SCRATCH_B));
                let word = sxtw_word(SCRATCH_B, SCRATCH_A).map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                let word =
                    compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH_A, SCRATCH_B, Shift::Lsl, 0)
                        .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.emit_slow_branch(index, Condition::Ne, ScriptSlowExitKind::Int32Overflow)?;
                let word = mov_reg_word(DataSize::W, SCRATCH_A, SCRATCH_A);
                self.builder.encoder_mut().emit_instruction_word(word);
            }
            _ => unreachable!("integer binary opcode"),
        }

        // Box the int32 result.
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::Orr,
            SCRATCH_A,
            SCRATCH_A,
            NUMBER_TAG,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        Ok(())
    }

    /// Slow exit unless `reg` is a Number tag (any of the top 15 bits set).
    fn emit_number_guard(&mut self, index: usize, reg: Gpr) -> Result<(), ScriptError> {
        self.builder
            .encoder_mut()
            .tst_reg(DataSize::X, reg, NUMBER_TAG, Shift::Lsl, 0)
            .map_err(ScriptError::Encode)?;
        self.emit_slow_branch(index, Condition::Eq, ScriptSlowExitKind::NonNumberOperand)
    }

    /// Branch to `target` when `reg` is not an Int32-tagged value.
    fn emit_branch_if_not_int32(
        &mut self,
        index: usize,
        reg: Gpr,
        target: LabelId,
    ) -> Result<(), ScriptError> {
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::And,
            SCRATCH_C,
            reg,
            NUMBER_TAG,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        let word = compare_reg_word(
            DataSize::X,
            AddOp::Sub,
            SCRATCH_C,
            NUMBER_TAG,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.builder
            .cond_branch(SiteId(index as u32), Condition::Ne, target)
            .map_err(ScriptError::Block)
    }

    /// Convert the raw tagged value in `bits` to a double in `fpr`.
    fn emit_to_double(
        &mut self,
        index: usize,
        bits: Gpr,
        kind: ValueKind,
        fpr: super::double::Fpr,
    ) -> Result<(), ScriptError> {
        match kind {
            ValueKind::Int32 => {
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(scvtf_w_word(fpr, bits));
                Ok(())
            }
            ValueKind::Double => {
                self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
                let word = add_sub_reg_flags_word(
                    DataSize::X,
                    AddOp::Sub,
                    false,
                    bits,
                    bits,
                    SCRATCH_C,
                    Shift::Lsl,
                    0,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(fmov_from_gpr_word(fpr, bits));
                Ok(())
            }
            _ => {
                let int_path = self.builder.new_label().map_err(ScriptError::Block)?;
                let done = self.builder.new_label().map_err(ScriptError::Block)?;
                let word = logical_shifted_reg_word(
                    DataSize::X,
                    LogicalOp::And,
                    SCRATCH_C,
                    bits,
                    NUMBER_TAG,
                    Shift::Lsl,
                    0,
                    false,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                let word = compare_reg_word(
                    DataSize::X,
                    AddOp::Sub,
                    SCRATCH_C,
                    NUMBER_TAG,
                    Shift::Lsl,
                    0,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.builder
                    .cond_branch(SiteId(index as u32), Condition::Eq, int_path)
                    .map_err(ScriptError::Block)?;
                self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
                let word = add_sub_reg_flags_word(
                    DataSize::X,
                    AddOp::Sub,
                    false,
                    bits,
                    bits,
                    SCRATCH_C,
                    Shift::Lsl,
                    0,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(fmov_from_gpr_word(fpr, bits));
                self.builder
                    .branch(SiteId(index as u32), done)
                    .map_err(ScriptError::Block)?;
                self.builder.bind(int_path).map_err(ScriptError::Block)?;
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(scvtf_w_word(fpr, bits));
                self.builder.bind(done).map_err(ScriptError::Block)?;
                Ok(())
            }
        }
    }

    /// Numeric add/sub/mul where one or both operands may be Int32 or Double at
    /// runtime. Both operands are guarded as numbers, the int32 fast path keeps
    /// exact integer semantics with an overflow slow exit, and everything else
    /// is converted to a double.
    fn emit_numeric_binary(
        &mut self,
        index: usize,
        opcode: u8,
        lhs: Value,
        rhs: Value,
        left_kind: ValueKind,
        right_kind: ValueKind,
    ) -> Result<(), ScriptError> {
        self.load_operand(lhs, SCRATCH_A)?;
        self.load_operand(rhs, SCRATCH_B)?;
        if !matches!(left_kind, ValueKind::Int32 | ValueKind::Double) {
            self.emit_number_guard(index, SCRATCH_A)?;
        }
        if !matches!(right_kind, ValueKind::Int32 | ValueKind::Double) {
            self.emit_number_guard(index, SCRATCH_B)?;
        }

        let double_path = self.builder.new_label().map_err(ScriptError::Block)?;
        let done = self.builder.new_label().map_err(ScriptError::Block)?;
        for (reg, kind) in [(SCRATCH_A, left_kind), (SCRATCH_B, right_kind)] {
            match kind {
                ValueKind::Int32 => {}
                ValueKind::Double => self
                    .builder
                    .branch(SiteId(index as u32), double_path)
                    .map_err(ScriptError::Block)?,
                _ => self.emit_branch_if_not_int32(index, reg, double_path)?,
            }
        }

        self.emit_int_binary_body(index, opcode)?;
        self.builder
            .branch(SiteId(index as u32), done)
            .map_err(ScriptError::Block)?;

        self.builder.bind(double_path).map_err(ScriptError::Block)?;
        let left = super::double::Fpr::D16;
        let right = super::double::Fpr::D17;
        self.emit_to_double(index, SCRATCH_A, left_kind, left)?;
        self.emit_to_double(index, SCRATCH_B, right_kind, right)?;
        let word = match opcode {
            OP_ADD => fadd_word(left, left, right),
            OP_SUB => fsub_word(left, left, right),
            OP_MUL => fmul_word(left, left, right),
            _ => unreachable!("numeric binary opcode"),
        };
        self.builder.encoder_mut().emit_instruction_word(word);
        self.builder
            .encoder_mut()
            .emit_instruction_word(fmov_to_gpr_word(SCRATCH_A, left));
        self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
        let word = add_sub_reg_flags_word(
            DataSize::X,
            AddOp::Add,
            false,
            SCRATCH_A,
            SCRATCH_A,
            SCRATCH_C,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.builder.bind(done).map_err(ScriptError::Block)
    }

    /// Set the zero flag when `reg` is an Int32-tagged value.
    fn emit_test_int32(&mut self, reg: Gpr) -> Result<(), ScriptError> {
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::And,
            SCRATCH_C,
            reg,
            NUMBER_TAG,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        let word = compare_reg_word(
            DataSize::X,
            AddOp::Sub,
            SCRATCH_C,
            NUMBER_TAG,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        Ok(())
    }

    /// Load `value` into `scratch`, taking a slow exit unless it is an Int32.
    fn emit_require_int32(
        &mut self,
        index: usize,
        value: Value,
        scratch: Gpr,
        side: ScriptSlowExitKind,
    ) -> Result<(), ScriptError> {
        self.load_operand(value, scratch)?;
        match self.kind_of(value)? {
            ValueKind::Int32 => Ok(()),
            ValueKind::Number | ValueKind::Unknown => {
                self.emit_test_int32(scratch)?;
                self.emit_slow_branch(index, Condition::Ne, side)
            }
            _ => self.emit_slow_branch(index, Condition::Al, side),
        }
    }

    /// Box the low 32 bits of `SCRATCH_A` as a tagged Int32.
    fn emit_box_int32(&mut self) -> Result<(), ScriptError> {
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::Orr,
            SCRATCH_A,
            SCRATCH_A,
            NUMBER_TAG,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        Ok(())
    }

    fn emit_bit_binary(
        &mut self,
        index: usize,
        opcode: u8,
        lhs: Value,
        rhs: Value,
    ) -> Result<(), ScriptError> {
        self.emit_require_int32(index, lhs, SCRATCH_A, ScriptSlowExitKind::LhsNotInt32)?;
        self.emit_require_int32(index, rhs, SCRATCH_B, ScriptSlowExitKind::RhsNotInt32)?;
        let op = match opcode {
            OP_BITAND => LogicalOp::And,
            OP_BITOR => LogicalOp::Orr,
            OP_BITXOR => LogicalOp::Eor,
            _ => unreachable!("bitwise opcode"),
        };
        let word = logical_shifted_reg_word(
            DataSize::W,
            op,
            SCRATCH_A,
            SCRATCH_A,
            SCRATCH_B,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_box_int32()
    }

    fn emit_shift(
        &mut self,
        index: usize,
        opcode: u8,
        lhs: Value,
        rhs: Value,
    ) -> Result<(), ScriptError> {
        self.emit_require_int32(index, lhs, SCRATCH_A, ScriptSlowExitKind::LhsNotInt32)?;
        self.emit_require_int32(index, rhs, SCRATCH_B, ScriptSlowExitKind::RhsNotInt32)?;
        let shift = match opcode {
            OP_LSHIFT => Shift::Lsl,
            OP_RSHIFT => Shift::Asr,
            OP_URSHIFT => Shift::Lsr,
            _ => unreachable!("shift opcode"),
        };
        // AArch64 variable shifts already reduce the count modulo 32 for `W`,
        // which is exactly the JavaScript shift count semantics.
        let word = super::shift_reg_word(DataSize::W, shift, SCRATCH_A, SCRATCH_A, SCRATCH_B)
            .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_box_int32()
    }

    fn emit_bitnot(&mut self, index: usize, value: Value) -> Result<(), ScriptError> {
        self.emit_require_int32(index, value, SCRATCH_A, ScriptSlowExitKind::LhsNotInt32)?;
        // ORN with a zero base is bitwise NOT.
        let word = logical_shifted_reg_word(
            DataSize::W,
            LogicalOp::Orr,
            SCRATCH_A,
            Gpr::ZR,
            SCRATCH_A,
            Shift::Lsl,
            0,
            true,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_box_int32()
    }

    fn emit_inc_dec(
        &mut self,
        index: usize,
        value: Value,
        increment: bool,
    ) -> Result<(), ScriptError> {
        self.emit_require_int32(index, value, SCRATCH_A, ScriptSlowExitKind::LhsNotInt32)?;
        let op = if increment { AddOp::Add } else { AddOp::Sub };
        let word = add_sub_imm_flags_word(DataSize::W, op, true, SCRATCH_A, SCRATCH_A, 1, 0)
            .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_slow_branch(index, Condition::Vs, ScriptSlowExitKind::Int32Overflow)?;
        self.emit_box_int32()
    }

    fn emit_unsigned(&mut self, index: usize, value: Value) -> Result<(), ScriptError> {
        let kind = self.kind_of(value)?;
        match kind {
            ValueKind::Int32 | ValueKind::Number | ValueKind::Unknown => {
                self.load_operand(value, SCRATCH_A)?;
                if kind != ValueKind::Int32 {
                    self.emit_test_int32(SCRATCH_A)?;
                    self.emit_slow_branch(
                        index,
                        Condition::Ne,
                        ScriptSlowExitKind::NonNumberOperand,
                    )?;
                }
                let word = compare_imm_word(DataSize::W, AddOp::Sub, SCRATCH_A, 0, 0)
                    .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.emit_slow_branch(index, Condition::Mi, ScriptSlowExitKind::NonNumberOperand)
            }
            _ => self.emit_slow_branch(index, Condition::Al, ScriptSlowExitKind::NonNumberOperand),
        }
    }

    fn emit_negate(&mut self, index: usize, value: Value) -> Result<(), ScriptError> {
        let kind = self.kind_of(value)?;
        match kind {
            ValueKind::Int32 => {
                self.load_operand(value, SCRATCH_A)?;
                self.emit_negate_int(index)
            }
            ValueKind::Double => {
                self.load_operand(value, SCRATCH_A)?;
                self.emit_negate_double(index, kind)
            }
            ValueKind::Number | ValueKind::Unknown => {
                self.load_operand(value, SCRATCH_A)?;
                self.emit_number_guard(index, SCRATCH_A)?;
                let int_path = self.builder.new_label().map_err(ScriptError::Block)?;
                let done = self.builder.new_label().map_err(ScriptError::Block)?;
                self.emit_test_int32(SCRATCH_A)?;
                self.builder
                    .cond_branch(SiteId(index as u32), Condition::Eq, int_path)
                    .map_err(ScriptError::Block)?;
                self.emit_negate_double(index, kind)?;
                self.builder
                    .branch(SiteId(index as u32), done)
                    .map_err(ScriptError::Block)?;
                self.builder.bind(int_path).map_err(ScriptError::Block)?;
                self.emit_negate_int(index)?;
                self.builder.bind(done).map_err(ScriptError::Block)
            }
            _ => self.emit_slow_branch(index, Condition::Al, ScriptSlowExitKind::NonNumberOperand),
        }
    }

    fn emit_negate_int(&mut self, index: usize) -> Result<(), ScriptError> {
        let word = add_sub_reg_flags_word(
            DataSize::W,
            AddOp::Sub,
            true,
            SCRATCH_A,
            Gpr::ZR,
            SCRATCH_A,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_slow_branch(index, Condition::Vs, ScriptSlowExitKind::Int32Overflow)?;
        self.emit_box_int32()
    }

    fn emit_negate_double(&mut self, index: usize, kind: ValueKind) -> Result<(), ScriptError> {
        let left = super::double::Fpr::D16;
        self.emit_to_double(index, SCRATCH_A, kind, left)?;
        self.builder
            .encoder_mut()
            .emit_instruction_word(super::double::fneg_word(left, left));
        self.builder
            .encoder_mut()
            .emit_instruction_word(fmov_to_gpr_word(SCRATCH_A, left));
        self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
        let word = add_sub_reg_flags_word(
            DataSize::X,
            AddOp::Add,
            false,
            SCRATCH_A,
            SCRATCH_A,
            SCRATCH_C,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        Ok(())
    }

    fn emit_to_number(&mut self, index: usize, value: Value) -> Result<(), ScriptError> {
        let kind = self.kind_of(value)?;
        match kind {
            ValueKind::Int32 | ValueKind::Double => self.load_operand(value, SCRATCH_A)?,
            ValueKind::Number | ValueKind::Unknown => {
                self.load_operand(value, SCRATCH_A)?;
                self.emit_number_guard(index, SCRATCH_A)?;
            }
            ValueKind::Boolean => {
                self.load_operand(value, SCRATCH_A)?;
                self.materialize(1, SCRATCH_B)?;
                let word = logical_shifted_reg_word(
                    DataSize::W,
                    LogicalOp::And,
                    SCRATCH_A,
                    SCRATCH_A,
                    SCRATCH_B,
                    Shift::Lsl,
                    0,
                    false,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.emit_box_int32()?;
            }
            ValueKind::Null => self.materialize(ValueBits::from_i32(0).raw(), SCRATCH_A)?,
            ValueKind::Undefined => {
                let nan = ValueBits::from_number_purified(f64::NAN);
                self.materialize(nan.raw(), SCRATCH_A)?;
            }
            ValueKind::NonNumber => {
                self.emit_slow_branch(index, Condition::Al, ScriptSlowExitKind::NonNumberOperand)?;
            }
        }
        Ok(())
    }

    /// JavaScript division: convert both operands to doubles and divide. Zero
    /// divisors produce the IEEE infinities/NaN, and signed zero is preserved.
    fn emit_division(
        &mut self,
        index: usize,
        lhs: Value,
        rhs: Value,
        left_kind: ValueKind,
        right_kind: ValueKind,
    ) -> Result<(), ScriptError> {
        self.load_operand(lhs, SCRATCH_A)?;
        self.load_operand(rhs, SCRATCH_B)?;
        if !matches!(left_kind, ValueKind::Int32 | ValueKind::Double) {
            self.emit_number_guard(index, SCRATCH_A)?;
        }
        if !matches!(right_kind, ValueKind::Int32 | ValueKind::Double) {
            self.emit_number_guard(index, SCRATCH_B)?;
        }
        let left = super::double::Fpr::D16;
        let right = super::double::Fpr::D17;
        self.emit_to_double(index, SCRATCH_A, left_kind, left)?;
        self.emit_to_double(index, SCRATCH_B, right_kind, right)?;
        self.builder
            .encoder_mut()
            .emit_instruction_word(super::double::fdiv_word(left, left, right));
        self.builder
            .encoder_mut()
            .emit_instruction_word(fmov_to_gpr_word(SCRATCH_A, left));
        self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
        let word = add_sub_reg_flags_word(
            DataSize::X,
            AddOp::Add,
            false,
            SCRATCH_A,
            SCRATCH_A,
            SCRATCH_C,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        Ok(())
    }

    fn emit_double_binary(
        &mut self,
        opcode: u8,
        lhs: Value,
        rhs: Value,
    ) -> Result<(), ScriptError> {
        self.load_operand(lhs, SCRATCH_A)?;
        self.load_operand(rhs, SCRATCH_B)?;
        self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
        for (bits, fpr) in [(SCRATCH_A, 16u8), (SCRATCH_B, 17u8)] {
            let word = add_sub_reg_flags_word(
                DataSize::X,
                AddOp::Sub,
                false,
                bits,
                bits,
                SCRATCH_C,
                Shift::Lsl,
                0,
            )
            .map_err(ScriptError::Encode)?;
            self.builder.encoder_mut().emit_instruction_word(word);
            let fpr = super::double::Fpr::new(fpr).expect("d16/d17 are valid");
            self.builder
                .encoder_mut()
                .emit_instruction_word(fmov_from_gpr_word(fpr, bits));
        }
        let left = super::double::Fpr::D16;
        let right = super::double::Fpr::D17;
        let word = match opcode {
            OP_ADD => fadd_word(left, left, right),
            OP_SUB => fsub_word(left, left, right),
            OP_MUL => fmul_word(left, left, right),
            _ => unreachable!("double binary opcode"),
        };
        self.builder.encoder_mut().emit_instruction_word(word);
        self.builder
            .encoder_mut()
            .emit_instruction_word(fmov_to_gpr_word(SCRATCH_A, left));
        let word = add_sub_reg_flags_word(
            DataSize::X,
            AddOp::Add,
            false,
            SCRATCH_A,
            SCRATCH_A,
            SCRATCH_C,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        Ok(())
    }

    fn emit_comparison(
        &mut self,
        index: usize,
        opcode: u8,
        lhs: Value,
        rhs: Value,
    ) -> Result<(), ScriptError> {
        let left_kind = self.kind_of(lhs)?;
        let right_kind = self.kind_of(rhs)?;
        let int_condition = int_comparison_condition(opcode);
        let float_condition = float_comparison_condition(opcode);

        if left_kind == ValueKind::Boolean && right_kind == ValueKind::Boolean {
            self.load_operand(lhs, SCRATCH_A)?;
            self.load_operand(rhs, SCRATCH_B)?;
            let word =
                compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH_A, SCRATCH_B, Shift::Lsl, 0)
                    .map_err(ScriptError::Encode)?;
            self.builder.encoder_mut().emit_instruction_word(word);
        } else if left_kind == ValueKind::Double && right_kind == ValueKind::Double {
            self.emit_decode_double_pair(lhs, rhs)?;
            let word = fcmp_word(super::double::Fpr::D16, super::double::Fpr::D17);
            self.builder.encoder_mut().emit_instruction_word(word);
        } else if left_kind == ValueKind::Int32 && right_kind == ValueKind::Int32 {
            self.load_operand(lhs, SCRATCH_A)?;
            self.load_operand(rhs, SCRATCH_B)?;
            let word =
                compare_reg_word(DataSize::W, AddOp::Sub, SCRATCH_A, SCRATCH_B, Shift::Lsl, 0)
                    .map_err(ScriptError::Encode)?;
            self.builder.encoder_mut().emit_instruction_word(word);
        } else {
            return self.emit_numeric_comparison(
                index,
                (lhs, left_kind),
                (rhs, right_kind),
                int_condition,
                float_condition,
            );
        }

        let condition = if left_kind == ValueKind::Double {
            float_condition
        } else {
            int_condition
        };
        self.emit_box_boolean(condition)
    }

    /// Decode two statically-Double tagged operands into `D16`/`D17`.
    fn emit_decode_double_pair(&mut self, lhs: Value, rhs: Value) -> Result<(), ScriptError> {
        self.load_operand(lhs, SCRATCH_A)?;
        self.load_operand(rhs, SCRATCH_B)?;
        self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
        for (bits, fpr) in [(SCRATCH_A, 16u8), (SCRATCH_B, 17u8)] {
            let word = add_sub_reg_flags_word(
                DataSize::X,
                AddOp::Sub,
                false,
                bits,
                bits,
                SCRATCH_C,
                Shift::Lsl,
                0,
            )
            .map_err(ScriptError::Encode)?;
            self.builder.encoder_mut().emit_instruction_word(word);
            let fpr = super::double::Fpr::new(fpr).expect("d16/d17 are valid");
            self.builder
                .encoder_mut()
                .emit_instruction_word(fmov_from_gpr_word(fpr, bits));
        }
        Ok(())
    }

    /// Compare a numeric pair that may be Int32 or Double at runtime. The int
    /// path keeps exact tagged comparisons; the double path decodes both
    /// operands, so `-0 == 0`, `NaN != NaN` and ordered comparisons are exact.
    fn emit_numeric_comparison(
        &mut self,
        index: usize,
        (lhs, left_kind): (Value, ValueKind),
        (rhs, right_kind): (Value, ValueKind),
        int_condition: Condition,
        float_condition: Condition,
    ) -> Result<(), ScriptError> {
        self.load_operand(lhs, SCRATCH_A)?;
        self.load_operand(rhs, SCRATCH_B)?;
        if !matches!(left_kind, ValueKind::Int32 | ValueKind::Double) {
            self.emit_number_guard(index, SCRATCH_A)?;
        }
        if !matches!(right_kind, ValueKind::Int32 | ValueKind::Double) {
            self.emit_number_guard(index, SCRATCH_B)?;
        }

        let double_path = self.builder.new_label().map_err(ScriptError::Block)?;
        let done = self.builder.new_label().map_err(ScriptError::Block)?;
        for (reg, kind) in [(SCRATCH_A, left_kind), (SCRATCH_B, right_kind)] {
            match kind {
                ValueKind::Int32 => {}
                ValueKind::Double => self
                    .builder
                    .branch(SiteId(index as u32), double_path)
                    .map_err(ScriptError::Block)?,
                _ => self.emit_branch_if_not_int32(index, reg, double_path)?,
            }
        }

        let word = compare_reg_word(DataSize::W, AddOp::Sub, SCRATCH_A, SCRATCH_B, Shift::Lsl, 0)
            .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        let word = cset_word(DataSize::W, SCRATCH_A, int_condition).map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.builder
            .branch(SiteId(index as u32), done)
            .map_err(ScriptError::Block)?;

        self.builder.bind(double_path).map_err(ScriptError::Block)?;
        let left = super::double::Fpr::D16;
        let right = super::double::Fpr::D17;
        self.emit_to_double(index, SCRATCH_A, left_kind, left)?;
        self.emit_to_double(index, SCRATCH_B, right_kind, right)?;
        let word = fcmp_word(left, right);
        self.builder.encoder_mut().emit_instruction_word(word);
        let word =
            cset_word(DataSize::W, SCRATCH_A, float_condition).map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.builder.bind(done).map_err(ScriptError::Block)?;
        self.emit_bool_from_zero_one()
    }

    /// Materialize the 0/1 condition code as the tagged JS boolean.
    fn emit_box_boolean(&mut self, condition: Condition) -> Result<(), ScriptError> {
        let word = cset_word(DataSize::W, SCRATCH_A, condition).map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_bool_from_zero_one()
    }

    /// Lower `op_is_object`: a cell test on the tagged word.
    fn emit_is_object(&mut self, value: Value) -> Result<(), ScriptError> {
        self.load_operand(value, SCRATCH_A)?;
        self.materialize(NOT_CELL_MASK, SCRATCH_C)?;
        let word = logical_shifted_reg_word(
            DataSize::X,
            LogicalOp::Ands,
            Gpr::ZR,
            SCRATCH_A,
            SCRATCH_C,
            Shift::Lsl,
            0,
            false,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        let word = cset_word(DataSize::W, SCRATCH_A, Condition::Eq).map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        self.emit_bool_from_zero_one()
    }

    /// Turn the 0/1 in `SCRATCH_A` into the tagged JS boolean.
    fn emit_bool_from_zero_one(&mut self) -> Result<(), ScriptError> {
        // ValueFalse == 6, so 6 + (0|1) yields the boolean JSValue.
        self.materialize(ValueBits::FALSE.raw(), SCRATCH_B)?;
        let word = add_sub_reg_flags_word(
            DataSize::X,
            AddOp::Add,
            false,
            SCRATCH_A,
            SCRATCH_B,
            SCRATCH_A,
            Shift::Lsl,
            0,
        )
        .map_err(ScriptError::Encode)?;
        self.builder.encoder_mut().emit_instruction_word(word);
        Ok(())
    }

    fn emit_truthiness_branch(
        &mut self,
        index: usize,
        value: Value,
        target: LabelId,
        jump_if_true: bool,
    ) -> Result<(), ScriptError> {
        let kind = self.kind_of(value)?;
        match kind {
            ValueKind::Boolean => {
                self.load_operand(value, SCRATCH_A)?;
                let word = compare_imm_word(DataSize::X, AddOp::Sub, SCRATCH_A, 6, 0)
                    .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                let condition = if jump_if_true {
                    Condition::Ne
                } else {
                    Condition::Eq
                };
                self.builder
                    .cond_branch(SiteId(index as u32), condition, target)
                    .map_err(ScriptError::Block)?;
            }
            ValueKind::Int32 => {
                self.load_operand(value, SCRATCH_A)?;
                let word = compare_imm_word(DataSize::W, AddOp::Sub, SCRATCH_A, 0, 0)
                    .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                let condition = if jump_if_true {
                    Condition::Ne
                } else {
                    Condition::Eq
                };
                self.builder
                    .cond_branch(SiteId(index as u32), condition, target)
                    .map_err(ScriptError::Block)?;
            }
            ValueKind::Double => {
                self.load_operand(value, SCRATCH_A)?;
                self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
                let word = add_sub_reg_flags_word(
                    DataSize::X,
                    AddOp::Sub,
                    false,
                    SCRATCH_A,
                    SCRATCH_A,
                    SCRATCH_C,
                    Shift::Lsl,
                    0,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(fmov_from_gpr_word(super::double::Fpr::D16, SCRATCH_A));
                let after = self.builder.new_label().map_err(ScriptError::Block)?;
                // NaN and both zeros are false.
                self.builder.encoder_mut().emit_instruction_word(fcmp_word(
                    super::double::Fpr::D16,
                    super::double::Fpr::D16,
                ));
                if jump_if_true {
                    self.builder
                        .cond_branch(SiteId(index as u32), Condition::Vs, after)
                        .map_err(ScriptError::Block)?;
                } else {
                    self.builder
                        .cond_branch(SiteId(index as u32), Condition::Vs, target)
                        .map_err(ScriptError::Block)?;
                }
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(fcmp_zero_word(super::double::Fpr::D16));
                let zero_target = if jump_if_true { after } else { target };
                self.builder
                    .cond_branch(SiteId(index as u32), Condition::Eq, zero_target)
                    .map_err(ScriptError::Block)?;
                if jump_if_true {
                    self.builder
                        .branch(SiteId(index as u32), target)
                        .map_err(ScriptError::Block)?;
                    self.builder.bind(after).map_err(ScriptError::Block)?;
                }
            }
            ValueKind::Null | ValueKind::Undefined => {
                if !jump_if_true {
                    self.builder
                        .branch(SiteId(index as u32), target)
                        .map_err(ScriptError::Block)?;
                }
            }
            ValueKind::Unknown | ValueKind::Number => {
                self.load_operand(value, SCRATCH_A)?;
                self.emit_number_guard(index, SCRATCH_A)?;
                let double_path = self.builder.new_label().map_err(ScriptError::Block)?;
                let done = self.builder.new_label().map_err(ScriptError::Block)?;
                self.emit_branch_if_not_int32(index, SCRATCH_A, double_path)?;

                let word = compare_imm_word(DataSize::W, AddOp::Sub, SCRATCH_A, 0, 0)
                    .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                let condition = if jump_if_true {
                    Condition::Ne
                } else {
                    Condition::Eq
                };
                self.builder
                    .cond_branch(SiteId(index as u32), condition, target)
                    .map_err(ScriptError::Block)?;
                self.builder
                    .branch(SiteId(index as u32), done)
                    .map_err(ScriptError::Block)?;

                self.builder.bind(double_path).map_err(ScriptError::Block)?;
                self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
                let word = add_sub_reg_flags_word(
                    DataSize::X,
                    AddOp::Sub,
                    false,
                    SCRATCH_A,
                    SCRATCH_A,
                    SCRATCH_C,
                    Shift::Lsl,
                    0,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(fmov_from_gpr_word(super::double::Fpr::D16, SCRATCH_A));
                // An unordered comparison is set for NaN; NaN is false.
                self.builder.encoder_mut().emit_instruction_word(fcmp_word(
                    super::double::Fpr::D16,
                    super::double::Fpr::D16,
                ));
                if jump_if_true {
                    self.builder
                        .cond_branch(SiteId(index as u32), Condition::Vs, done)
                        .map_err(ScriptError::Block)?;
                } else {
                    self.builder
                        .cond_branch(SiteId(index as u32), Condition::Vs, target)
                        .map_err(ScriptError::Block)?;
                }
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(fcmp_zero_word(super::double::Fpr::D16));
                let condition = if jump_if_true {
                    Condition::Ne
                } else {
                    Condition::Eq
                };
                self.builder
                    .cond_branch(SiteId(index as u32), condition, target)
                    .map_err(ScriptError::Block)?;
                self.builder.bind(done).map_err(ScriptError::Block)?;
            }
            ValueKind::NonNumber => {
                return Err(ScriptError::UnsupportedValue {
                    offset: self.ops[index].offset,
                    reason: "truthiness of a non-scalar value",
                });
            }
        }
        Ok(())
    }

    fn emit_equality_branch(
        &mut self,
        index: usize,
        lhs: Value,
        rhs: Value,
        target: LabelId,
        jump_if_equal: bool,
    ) -> Result<(), ScriptError> {
        let left_kind = self.kind_of(lhs)?;
        let right_kind = self.kind_of(rhs)?;
        let condition = if jump_if_equal {
            Condition::Eq
        } else {
            Condition::Ne
        };
        if left_kind == ValueKind::Boolean && right_kind == ValueKind::Boolean {
            self.load_operand(lhs, SCRATCH_A)?;
            self.load_operand(rhs, SCRATCH_B)?;
            let word =
                compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH_A, SCRATCH_B, Shift::Lsl, 0)
                    .map_err(ScriptError::Encode)?;
            self.builder.encoder_mut().emit_instruction_word(word);
        } else if left_kind == ValueKind::Double && right_kind == ValueKind::Double {
            self.load_operand(lhs, SCRATCH_A)?;
            self.load_operand(rhs, SCRATCH_B)?;
            self.materialize(DOUBLE_OFFSET, SCRATCH_C)?;
            for (bits, fpr) in [(SCRATCH_A, 16u8), (SCRATCH_B, 17u8)] {
                let word = add_sub_reg_flags_word(
                    DataSize::X,
                    AddOp::Sub,
                    false,
                    bits,
                    bits,
                    SCRATCH_C,
                    Shift::Lsl,
                    0,
                )
                .map_err(ScriptError::Encode)?;
                self.builder.encoder_mut().emit_instruction_word(word);
                let fpr = super::double::Fpr::new(fpr).expect("d16/d17 are valid");
                self.builder
                    .encoder_mut()
                    .emit_instruction_word(fmov_from_gpr_word(fpr, bits));
            }
            self.builder
                .encoder_mut()
                .emit_instruction_word(fcmp_word(super::double::Fpr::D16, super::double::Fpr::D17));
        } else {
            if left_kind != ValueKind::Int32 && left_kind != ValueKind::Boolean {
                self.emit_guarded_operand(
                    index,
                    lhs,
                    SCRATCH_A,
                    ScriptSlowExitKind::UnsupportedEquality,
                )?;
            } else {
                self.load_operand(lhs, SCRATCH_A)?;
            }
            if right_kind != ValueKind::Int32 && right_kind != ValueKind::Boolean {
                self.emit_guarded_operand(
                    index,
                    rhs,
                    SCRATCH_B,
                    ScriptSlowExitKind::UnsupportedEquality,
                )?;
            } else {
                self.load_operand(rhs, SCRATCH_B)?;
            }
            let word =
                compare_reg_word(DataSize::X, AddOp::Sub, SCRATCH_A, SCRATCH_B, Shift::Lsl, 0)
                    .map_err(ScriptError::Encode)?;
            self.builder.encoder_mut().emit_instruction_word(word);
        }
        self.builder
            .cond_branch(SiteId(index as u32), condition, target)
            .map_err(ScriptError::Block)?;
        Ok(())
    }

    fn emit_return_value(&mut self, value: Value) -> Result<(), ScriptError> {
        match value {
            Value::Register(register) => {
                if let Some(index) = constant_index(register) {
                    let word = constant_value(self.block, index)?;
                    self.materialize(word.raw(), Gpr::X0)?;
                } else {
                    let home = self.home(register)?;
                    self.load_home(home, Gpr::X0)?;
                }
            }
            _ => {
                return Err(ScriptError::UnsupportedValue {
                    offset: 0,
                    reason: "return value is not a virtual register",
                });
            }
        }
        self.builder.emit_epilogue().map_err(ScriptError::Block)?;
        self.builder.emit_return();
        Ok(())
    }

    fn run(mut self) -> Result<Self, ScriptError> {
        self.builder.emit_prologue().map_err(ScriptError::Block)?;
        let entry_moves = self.entry_moves.clone();
        for (source, destination) in entry_moves {
            self.store_home(destination, source)?;
        }
        let mut index = 0usize;
        while index < self.ops.len() {
            let offset = self.ops[index].offset;
            self.bind_offset(offset)?;
            self.resume_entries
                .entry(offset)
                .or_insert(self.builder.len());
            let opcode = self.ops[index].opcode;
            let operands = self.ops[index].operands.clone();
            let site = instruction_site(index);

            let has_non_scalar_constant = operands.iter().any(|value| {
                if let Value::Register(register) = value
                    && let Some(constant) = constant_index(*register)
                {
                    return matches!(
                        self.block.constants().get(constant as usize),
                        Some(constant) if !matches!(constant, RuntimeValue::Scalar(_))
                    );
                }
                false
            });
            if has_non_scalar_constant
                && !matches!(
                    opcode,
                    OP_MOV
                        | OP_GET_BY_VAL
                        | OP_PUT_BY_VAL
                        | OP_PUT_BY_VAL_DIRECT
                        | OP_CALL
                        | OP_CALL_IGNORE_RESULT
                )
            {
                self.emit_slow_branch(index, Condition::Al, ScriptSlowExitKind::NonScalarConstant)?;
                index += 1;
                continue;
            }

            match opcode {
                OP_ENTER | OP_LOOP_HINT => {
                    index += 1;
                }
                OP_MOV => {
                    let consumed = self.emit_mov(index, site)?;
                    index += consumed;
                }
                OP_GET_BY_VAL | OP_PUT_BY_VAL | OP_PUT_BY_VAL_DIRECT => {
                    let kind = if opcode == OP_GET_BY_VAL {
                        AccessKind::Load
                    } else {
                        AccessKind::Store
                    };
                    let (dst, base, property, value) = if opcode == OP_GET_BY_VAL {
                        (
                            register(&operands, 0),
                            register(&operands, 1),
                            register(&operands, 2),
                            None,
                        )
                    } else {
                        (
                            None,
                            register(&operands, 0),
                            register(&operands, 1),
                            register(&operands, 2),
                        )
                    };
                    let base = base.ok_or(ScriptError::UnsupportedValue {
                        offset,
                        reason: "indexed access base is not a virtual register",
                    })?;
                    let property = property.ok_or(ScriptError::UnsupportedValue {
                        offset,
                        reason: "indexed access key is not a virtual register",
                    })?;
                    let resume_pc = offset + self.ops[index].size;
                    let dst_home = dst.and_then(|register| {
                        self.allocation
                            .homes
                            .get(&register)
                            .copied()
                            .map(public_home)
                    });
                    let access_site = SiteId(self.next_exit_site);
                    self.next_exit_site = self.next_exit_site.saturating_add(1);
                    self.builder
                        .begin_site(access_site)
                        .map_err(ScriptError::Block)?;
                    let code_offset = self.builder.len();
                    self.builder
                        .branch(access_site, self.access_stub)
                        .map_err(ScriptError::Block)?;
                    self.builder
                        .end_site(access_site)
                        .map_err(ScriptError::Block)?;
                    self.builder.set_resume_offset(access_site, offset);
                    self.builder.add_resume_edge(ResumeEdge {
                        site: access_site,
                        bytecode_offset: resume_pc,
                        byte_offset: code_offset,
                    });
                    let mut gprs = Vec::new();
                    let mut slots = Vec::new();
                    for register in &self.analysis.live_in[index] {
                        if let Some(home) = self.allocation.homes.get(register).copied() {
                            match home {
                                Home::ArgReg(reg) | Home::Reg(reg) => gprs.push(reg),
                                Home::Slot(slot) => slots.push(self.slot_offset(slot)? as u32),
                            }
                        }
                    }
                    let map = StackMapEntry::new(code_offset, &gprs, &[], &slots, &self.frame)
                        .map_err(|error| ScriptError::Block(BlockError::Metadata(error)))?;
                    self.builder.add_stack_map(map);
                    self.access_handoffs.push(AccessHandoffSite {
                        pc: offset,
                        resume_pc,
                        instruction: index,
                        kind,
                        code_offset,
                        stub_offset: 0,
                        dst,
                        dst_home,
                        base,
                        property,
                        value,
                    });
                    self.resume_entries.insert(resume_pc, self.builder.len());
                    index += 1;
                }
                OP_CALL | OP_CALL_IGNORE_RESULT => {
                    let (callee, argc, argv, dst) = if opcode == OP_CALL {
                        (
                            register(&operands, 1),
                            unsigned(&operands, 2),
                            unsigned(&operands, 3),
                            register(&operands, 0),
                        )
                    } else {
                        (
                            register(&operands, 0),
                            unsigned(&operands, 1),
                            unsigned(&operands, 2),
                            None,
                        )
                    };
                    let callee = callee.ok_or(ScriptError::UnsupportedValue {
                        offset,
                        reason: "call callee is not a virtual register",
                    })?;
                    let resume_pc = offset + self.ops[index].size;
                    let dst_home = dst.and_then(|register| {
                        self.allocation
                            .homes
                            .get(&register)
                            .copied()
                            .map(public_home)
                    });
                    let call_site = SiteId(self.next_exit_site);
                    self.next_exit_site = self.next_exit_site.saturating_add(1);
                    self.builder
                        .begin_site(call_site)
                        .map_err(ScriptError::Block)?;
                    let code_offset = self.builder.len();
                    self.builder
                        .branch(call_site, self.call_stub)
                        .map_err(ScriptError::Block)?;
                    self.builder
                        .end_site(call_site)
                        .map_err(ScriptError::Block)?;
                    self.builder.set_resume_offset(call_site, offset);
                    self.builder.add_resume_edge(ResumeEdge {
                        site: call_site,
                        bytecode_offset: resume_pc,
                        byte_offset: code_offset,
                    });
                    let mut gprs = Vec::new();
                    let mut slots = Vec::new();
                    for register in &self.analysis.live_in[index] {
                        if let Some(home) = self.allocation.homes.get(register).copied() {
                            match home {
                                Home::ArgReg(reg) | Home::Reg(reg) => gprs.push(reg),
                                Home::Slot(slot) => slots.push(self.slot_offset(slot)? as u32),
                            }
                        }
                    }
                    let map = StackMapEntry::new(code_offset, &gprs, &[], &slots, &self.frame)
                        .map_err(|error| ScriptError::Block(BlockError::Metadata(error)))?;
                    self.builder.add_stack_map(map);
                    self.call_handoffs.push(CallHandoffSite {
                        pc: offset,
                        resume_pc,
                        instruction: index,
                        code_offset,
                        callee,
                        argc: argc.unwrap_or(0),
                        argv: argv.unwrap_or(0),
                        dst,
                        dst_home,
                    });
                    self.resume_entries.insert(resume_pc, self.builder.len());
                    index += 1;
                }
                _ => {
                    let emits_code = !matches!(
                        opcode,
                        OP_ENTER | OP_TO_PROPERTY_KEY | OP_IS_CALLABLE | OP_THROW_STATIC_ERROR
                    );
                    if emits_code {
                        self.builder.begin_site(site).map_err(ScriptError::Block)?;
                        self.builder.set_resume_offset(site, offset);
                    }
                    match opcode {
                        OP_GET_ARGUMENT => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let argument = match operands.get(1) {
                                Some(Value::Int(value)) if (0..8).contains(value) => *value as u8,
                                _ => {
                                    return Err(ScriptError::UnsupportedValue {
                                        offset,
                                        reason: "argument index outside x0..x7",
                                    });
                                }
                            };
                            let home = self.home(dst)?;
                            self.store_home(home, argument_register(argument))?;
                        }
                        OP_ADD | OP_SUB | OP_MUL | OP_DIV => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let lhs = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing lhs",
                            })?;
                            let rhs = *operands.get(2).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing rhs",
                            })?;
                            let left_kind = self.kind_of(lhs)?;
                            let right_kind = self.kind_of(rhs)?;
                            if opcode == OP_DIV {
                                self.emit_division(index, lhs, rhs, left_kind, right_kind)?;
                            } else if left_kind == ValueKind::Int32
                                && right_kind == ValueKind::Int32
                            {
                                self.emit_int_binary(index, opcode, lhs, rhs, false, false)?;
                            } else if left_kind == ValueKind::Double
                                && right_kind == ValueKind::Double
                            {
                                self.emit_double_binary(opcode, lhs, rhs)?;
                            } else {
                                self.emit_numeric_binary(
                                    index, opcode, lhs, rhs, left_kind, right_kind,
                                )?;
                            }
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ | OP_EQ | OP_NEQ
                        | OP_STRICTEQ | OP_NSTRICTEQ => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let lhs = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing lhs",
                            })?;
                            let rhs = *operands.get(2).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing rhs",
                            })?;
                            self.emit_comparison(index, opcode, lhs, rhs)?;
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_BITAND | OP_BITOR | OP_BITXOR | OP_LSHIFT | OP_RSHIFT | OP_URSHIFT => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let lhs = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing lhs",
                            })?;
                            let rhs = *operands.get(2).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing rhs",
                            })?;
                            if matches!(opcode, OP_LSHIFT | OP_RSHIFT | OP_URSHIFT) {
                                self.emit_shift(index, opcode, lhs, rhs)?;
                            } else {
                                self.emit_bit_binary(index, opcode, lhs, rhs)?;
                            }
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_BITNOT => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let value = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing operand",
                            })?;
                            self.emit_bitnot(index, value)?;
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_INC | OP_DEC => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            self.emit_inc_dec(index, Value::Register(dst), opcode == OP_INC)?;
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_NEGATE => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let value = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing operand",
                            })?;
                            self.emit_negate(index, value)?;
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_TO_NUMBER | OP_TO_NUMERIC => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let value = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing operand",
                            })?;
                            self.emit_to_number(index, value)?;
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_UNSIGNED => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let value = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing operand",
                            })?;
                            self.emit_unsigned(index, value)?;
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_TO_PROPERTY_KEY => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let value = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing operand",
                            })?;
                            match self.kind_of(value)? {
                                ValueKind::Int32 => {
                                    self.load_operand(value, SCRATCH_A)?;
                                }
                                ValueKind::Number | ValueKind::Unknown => {
                                    self.load_operand(value, SCRATCH_A)?;
                                    self.emit_number_guard(index, SCRATCH_A)?;
                                }
                                _ => {
                                    self.emit_slow_branch(
                                        index,
                                        Condition::Al,
                                        ScriptSlowExitKind::ToPropertyKeySlow,
                                    )?;
                                }
                            }
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_TO_PROPERTY_KEY_OR_NUMBER => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let value = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing operand",
                            })?;
                            let kind = self.kind_of(value)?;
                            match kind {
                                ValueKind::Int32 | ValueKind::Double => {
                                    self.load_operand(value, SCRATCH_A)?;
                                }
                                ValueKind::Number | ValueKind::Unknown => {
                                    self.load_operand(value, SCRATCH_A)?;
                                    self.emit_number_guard(index, SCRATCH_A)?;
                                }
                                _ => {
                                    self.emit_slow_branch(
                                        index,
                                        Condition::Al,
                                        ScriptSlowExitKind::ToPropertyKeySlow,
                                    )?;
                                }
                            }
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_IS_OBJECT => {
                            let dst =
                                register(&operands, 0).ok_or(ScriptError::InvalidRegister {
                                    offset,
                                    register: 0,
                                })?;
                            let value = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing operand",
                            })?;
                            self.emit_is_object(value)?;
                            let home = self.home(dst)?;
                            self.store_home(home, SCRATCH_A)?;
                        }
                        OP_IS_CALLABLE => {
                            self.emit_slow_branch(
                                index,
                                Condition::Al,
                                ScriptSlowExitKind::UnsupportedCallableCheck,
                            )?;
                        }
                        OP_THROW_STATIC_ERROR => {
                            self.emit_slow_branch(
                                index,
                                Condition::Al,
                                ScriptSlowExitKind::ThrowStaticError,
                            )?;
                        }
                        OP_JUNDEFINED_OR_NULL => {
                            let value = *operands.first().ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing condition",
                            })?;
                            let target = self.ops[index]
                                .branch_target
                                .ok_or(ScriptError::UnsupportedBranch { offset })?;
                            if self.backedges.contains(&offset) {
                                self.emit_backedge_check(index, target)?;
                            }
                            let label = self.label_for_offset(target)?;
                            self.load_operand(value, SCRATCH_A)?;
                            let word = compare_imm_word(
                                DataSize::X,
                                AddOp::Sub,
                                SCRATCH_A,
                                ValueBits::UNDEFINED.raw() as u32,
                                0,
                            )
                            .map_err(ScriptError::Encode)?;
                            self.builder.encoder_mut().emit_instruction_word(word);
                            self.builder
                                .cond_branch(site, Condition::Eq, label)
                                .map_err(ScriptError::Block)?;
                            let word = compare_imm_word(
                                DataSize::X,
                                AddOp::Sub,
                                SCRATCH_A,
                                ValueBits::NULL.raw() as u32,
                                0,
                            )
                            .map_err(ScriptError::Encode)?;
                            self.builder.encoder_mut().emit_instruction_word(word);
                            self.builder
                                .cond_branch(site, Condition::Eq, label)
                                .map_err(ScriptError::Block)?;
                        }
                        OP_JMP => {
                            let target = self.ops[index]
                                .branch_target
                                .ok_or(ScriptError::UnsupportedBranch { offset })?;
                            if self.backedges.contains(&offset) {
                                self.emit_backedge_check(index, target)?;
                            }
                            let label = self.label_for_offset(target)?;
                            self.builder
                                .branch(site, label)
                                .map_err(ScriptError::Block)?;
                        }
                        OP_JTRUE | OP_JFALSE => {
                            let value = *operands.first().ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing condition",
                            })?;
                            let target = self.ops[index]
                                .branch_target
                                .ok_or(ScriptError::UnsupportedBranch { offset })?;
                            if self.backedges.contains(&offset) {
                                self.emit_backedge_check(index, target)?;
                            }
                            let label = self.label_for_offset(target)?;
                            self.emit_truthiness_branch(index, value, label, opcode == OP_JTRUE)?;
                        }
                        OP_JEQ | OP_JNEQ | OP_JSTRICTEQ | OP_JNSTRICTEQ => {
                            let lhs = *operands.first().ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing lhs",
                            })?;
                            let rhs = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing rhs",
                            })?;
                            let target = self.ops[index]
                                .branch_target
                                .ok_or(ScriptError::UnsupportedBranch { offset })?;
                            if self.backedges.contains(&offset) {
                                self.emit_backedge_check(index, target)?;
                            }
                            let label = self.label_for_offset(target)?;
                            self.emit_equality_branch(index, lhs, rhs, label, opcode == OP_JEQ)?;
                        }
                        OP_JLESS | OP_JLESSEQ | OP_JGREATER | OP_JGREATEREQ | OP_JNLESS
                        | OP_JNLESSEQ | OP_JNGREATER | OP_JNGREATEREQ => {
                            let lhs = *operands.first().ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing lhs",
                            })?;
                            let rhs = *operands.get(1).ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing rhs",
                            })?;
                            let target = self.ops[index]
                                .branch_target
                                .ok_or(ScriptError::UnsupportedBranch { offset })?;
                            if self.backedges.contains(&offset) {
                                self.emit_backedge_check(index, target)?;
                            }
                            let label = self.label_for_offset(target)?;
                            let (compare, jump_if_true) = relational_branch(opcode);
                            // The same comparison as the separate op, whose
                            // boxed boolean then decides the jump.
                            self.emit_comparison(index, compare, lhs, rhs)?;
                            let word = compare_imm_word(DataSize::X, AddOp::Sub, SCRATCH_A, 6, 0)
                                .map_err(ScriptError::Encode)?;
                            self.builder.encoder_mut().emit_instruction_word(word);
                            let condition = if jump_if_true {
                                Condition::Ne
                            } else {
                                Condition::Eq
                            };
                            self.builder
                                .cond_branch(site, condition, label)
                                .map_err(ScriptError::Block)?;
                        }
                        OP_RET => {
                            let value = *operands.first().ok_or(ScriptError::UnsupportedValue {
                                offset,
                                reason: "missing return value",
                            })?;
                            self.emit_return_value(value)?;
                        }
                        _ => {
                            return Err(ScriptError::UnsupportedValue {
                                offset,
                                reason: "opcode reached emission without support",
                            });
                        }
                    }
                    if emits_code {
                        self.builder.end_site(site).map_err(ScriptError::Block)?;
                    }
                    index += 1;
                }
            }
        }

        // Fallback return for fallthrough paths.
        let last = self.ops.last().map(|op| op.opcode);
        if !matches!(last, Some(OP_RET) | Some(OP_JMP)) {
            self.materialize(ValueBits::UNDEFINED.raw(), Gpr::X0)?;
            self.builder.emit_epilogue().map_err(ScriptError::Block)?;
            self.builder.emit_return();
        }

        // Indexed-access handoff stub.
        self.access_stub_offset = self.builder.len();
        self.builder
            .bind(self.access_stub)
            .map_err(ScriptError::Block)?;
        self.builder.emit_return();

        // Call handoff stub: a dispatcher signal that leaves the frame intact so
        // the dispatcher can re-enter at the recorded resume entry.
        self.call_stub_offset = self.builder.len();
        self.builder
            .bind(self.call_stub)
            .map_err(ScriptError::Block)?;
        self.builder.emit_return();

        // Shared slow stub restores the frame before returning.
        let slow_stub_offset = self.builder.len();
        self.builder
            .bind(self.slow_label)
            .map_err(ScriptError::Block)?;
        emit_stack_adjust(self.builder.encoder_mut(), self.frame.frame_size, true)
            .map_err(ScriptError::Frame)?;
        self.builder.emit_return();
        for exit in &mut self.slow_exits {
            exit.target_offset = slow_stub_offset;
        }

        Ok(self)
    }

    fn emit_mov(&mut self, index: usize, site: SiteId) -> Result<usize, ScriptError> {
        let offset = self.ops[index].offset;
        let dst = register(&self.ops[index].operands, 0).ok_or(ScriptError::InvalidRegister {
            offset,
            register: 0,
        })?;
        let src = *self.ops[index]
            .operands
            .get(1)
            .ok_or(ScriptError::UnsupportedValue {
                offset,
                reason: "missing move source",
            })?;
        if let Value::Register(register) = src
            && let Some(constant) = constant_index(register)
        {
            match self.block.constants().get(constant as usize) {
                Some(RuntimeValue::Scalar(_)) => {}
                Some(_) => {
                    self.emit_slow_branch(
                        index,
                        Condition::Al,
                        ScriptSlowExitKind::NonScalarConstant,
                    )?;
                    return Ok(1);
                }
                None => {
                    return Err(ScriptError::InvalidConstant {
                        index: constant,
                        reason: "constant index out of bounds",
                    });
                }
            }
        }

        // Bytecode moves are sequential. Batch only a run whose destinations and
        // sources are pairwise disjoint, where scheduling order is irrelevant.
        let mut moves: Vec<(Gpr, Gpr)> = Vec::new();
        let mut destinations = BTreeSet::new();
        let mut sources = BTreeSet::new();
        let mut cursor = index;
        while cursor < self.ops.len() && self.ops[cursor].opcode == OP_MOV {
            if cursor > index && self.branch_targets.contains(&self.ops[cursor].offset) {
                break;
            }
            let dst_register = match register(&self.ops[cursor].operands, 0) {
                Some(register) if constant_index(register).is_none() => register,
                _ => break,
            };
            let src_value = match self.ops[cursor].operands.get(1) {
                Some(Value::Register(register)) if constant_index(*register).is_none() => *register,
                _ => break,
            };
            let (Home::Reg(dst_home), Home::Reg(src_home)) =
                (self.home(dst_register)?, self.home(src_value)?)
            else {
                break;
            };
            if dst_home.code() == src_home.code()
                || destinations.contains(&dst_home.code())
                || destinations.contains(&src_home.code())
                || sources.contains(&dst_home.code())
                || sources.contains(&src_home.code())
            {
                break;
            }
            moves.push((dst_home, src_home));
            destinations.insert(dst_home.code());
            sources.insert(src_home.code());
            cursor += 1;
        }

        if moves.len() > 1 {
            self.builder.begin_site(site).map_err(ScriptError::Block)?;
            self.builder.set_resume_offset(site, offset);
            let schedule =
                schedule_parallel_moves(&moves, Some(MOVE_SCRATCH)).map_err(|error| {
                    ScriptError::UnsupportedValue {
                        offset,
                        reason: error_text(error),
                    }
                })?;
            for (dst, src) in schedule {
                let word = mov_reg_word(DataSize::X, dst, src);
                self.builder.encoder_mut().emit_instruction_word(word);
            }
            self.builder.end_site(site).map_err(ScriptError::Block)?;
            return Ok(cursor - index);
        }

        // Single move (possibly memory/constant).
        if let (Home::Reg(dst_home), Value::Register(src_register)) = (self.home(dst)?, src)
            && constant_index(src_register).is_none()
            && matches!(self.home(src_register)?, Home::Reg(_))
        {
            // Same-register identity move emits nothing.
            if let Home::Reg(src_home) = self.home(src_register)?
                && src_home.code() == dst_home.code()
            {
                return Ok(1);
            }
        }
        self.builder.begin_site(site).map_err(ScriptError::Block)?;
        self.builder.set_resume_offset(site, offset);
        self.load_operand(src, SCRATCH_A)?;
        let home = self.home(dst)?;
        self.store_home(home, SCRATCH_A)?;
        self.builder.end_site(site).map_err(ScriptError::Block)?;
        Ok(1)
    }

    fn finish(self) -> Result<CompiledScriptBlock, ScriptError> {
        let ScriptCompiler {
            builder,
            frame: _,
            allocation,
            analysis,
            slow_exits,
            call_handoffs,
            resume_entries,
            call_stub_offset,
            typed_stack_maps,
            entry_moves,
            access_handoffs,
            access_stub_offset,
            ..
        } = self;
        let linked = builder.finish().map_err(ScriptError::Block)?;
        let homes: BTreeMap<i32, ScriptHome> = allocation
            .homes
            .iter()
            .map(|(register, home)| (*register, public_home(*home)))
            .collect();
        let entry_moves = entry_moves
            .into_iter()
            .map(|(source, destination)| EntryMove {
                source,
                destination: public_home(destination),
            })
            .collect();
        let saved_gprs = allocation.saved_gprs.clone();
        let mut access_handoffs = access_handoffs;
        for site in &mut access_handoffs {
            site.stub_offset = access_stub_offset;
        }
        let mut osr_entries: Vec<OsrEntry> = Vec::new();
        for loop_info in &analysis.loops {
            let Some(&code_offset) = resume_entries.get(&loop_info.header_offset) else {
                continue;
            };
            if osr_entries
                .iter()
                .any(|entry| entry.bytecode_offset == loop_info.header_offset)
            {
                continue;
            }
            let live = analysis.live_in[loop_info.header]
                .iter()
                .filter_map(|register| {
                    let home = homes.get(register).copied()?;
                    let kind = analysis
                        .kinds
                        .get(register)
                        .copied()
                        .unwrap_or(ValueKind::Unknown);
                    Some(TypedStackValue {
                        register: *register,
                        home,
                        kind,
                    })
                })
                .collect();
            osr_entries.push(OsrEntry {
                bytecode_offset: loop_info.header_offset,
                code_offset,
                backedge_pc: loop_info.header_offset,
                live,
            });
        }
        Ok(CompiledScriptBlock {
            linked,
            info: analysis.info.clone(),
            analysis,
            slow_exits,
            call_handoffs,
            resume_entries,
            call_stub_offset,
            typed_stack_maps,
            homes,
            entry_moves,
            saved_gprs,
            osr_entries,
            access_handoffs,
            access_stub_offset,
        })
    }
}

/// The comparison a fused relational jump makes, and whether it jumps when the
/// comparison holds (`jless`) or when it does not (`jnless`).
fn relational_branch(opcode: u8) -> (u8, bool) {
    match opcode {
        OP_JLESS => (OP_LESS, true),
        OP_JLESSEQ => (OP_LESSEQ, true),
        OP_JGREATER => (OP_GREATER, true),
        OP_JGREATEREQ => (OP_GREATEREQ, true),
        OP_JNLESS => (OP_LESS, false),
        OP_JNLESSEQ => (OP_LESSEQ, false),
        OP_JNGREATER => (OP_GREATER, false),
        OP_JNGREATEREQ => (OP_GREATEREQ, false),
        _ => unreachable!("relational branch opcode"),
    }
}

fn int_comparison_condition(opcode: u8) -> Condition {
    match opcode {
        OP_LESS => Condition::Lt,
        OP_LESSEQ => Condition::Le,
        OP_GREATER => Condition::Gt,
        OP_GREATEREQ => Condition::Ge,
        OP_EQ | OP_STRICTEQ => Condition::Eq,
        OP_NEQ | OP_NSTRICTEQ => Condition::Ne,
        _ => unreachable!("comparison opcode"),
    }
}

fn float_comparison_condition(opcode: u8) -> Condition {
    match opcode {
        // After FCMP, ordered less-than is `MI` and less-than-or-equal is `LS`;
        // `LT`/`LE` would also accept unordered NaN.
        OP_LESS => Condition::Mi,
        OP_LESSEQ => Condition::Ls,
        OP_GREATER => Condition::Gt,
        OP_GREATEREQ => Condition::Ge,
        OP_EQ | OP_STRICTEQ => Condition::Eq,
        OP_NEQ | OP_NSTRICTEQ => Condition::Ne,
        _ => unreachable!("comparison opcode"),
    }
}

fn ops_branch_targets(ops: &[DecodedOp]) -> BTreeSet<usize> {
    ops.iter().filter_map(|op| op.branch_target).collect()
}

fn public_home(home: Home) -> ScriptHome {
    match home {
        Home::ArgReg(reg) => ScriptHome::ArgReg(reg),
        Home::Reg(reg) => ScriptHome::Reg(reg),
        Home::Slot(slot) => ScriptHome::Slot(slot),
    }
}

fn error_text(error: super::integer::ParallelMoveError) -> &'static str {
    match error {
        super::integer::ParallelMoveError::CycleWithoutScratch => "move cycle without scratch",
        super::integer::ParallelMoveError::DuplicateDestination(_) => "duplicate move destination",
        super::integer::ParallelMoveError::ScratchConflict(_) => "move scratch conflict",
        super::integer::ParallelMoveError::ReservedRegister(_) => "reserved move register",
    }
}

/// Compile one frontend block into a linked, non-executable ARM64 block.
pub fn compile_block(
    block: BlockView<'_>,
    class: BlockClass,
) -> Result<CompiledScriptBlock, ScriptError> {
    let analysis = analyze_block(block, class)?;
    if !analysis.unsupported.is_empty() {
        return Err(ScriptError::Unsupported(analysis.unsupported.clone()));
    }
    let ops = decode_ops(block)?;
    let allocation = allocate(block, &analysis)?;
    let compiler = ScriptCompiler::new(block, analysis, ops, allocation)?;
    compiler.run()?.finish()
}

/// Compile the entry block of a compiled script.
pub fn compile_entry(script: &crate::compiler::Script) -> Result<CompiledScriptBlock, ScriptError> {
    compile_block(script.entry_block(), BlockClass::Entry)
}

/// Compile one function block of a compiled script.
pub fn compile_function(
    script: &crate::compiler::Script,
    index: usize,
) -> Result<CompiledScriptBlock, ScriptError> {
    let block = script
        .function_block(index)
        .ok_or(ScriptError::UnsupportedValue {
            offset: 0,
            reason: "function index out of bounds",
        })?;
    compile_block(block, BlockClass::Function(index as u32))
}

#[test]
fn call_liveness_bounds_the_receiver_and_all_argument_slots() {
    assert!(call_window(0, 0, 9).unwrap().is_empty());
    assert_eq!(call_window(3, 8, 9).unwrap(), -3..0);
    for (argc, argv) in [(0, 6), (2, 6), (4097, 5000), (1, u32::MAX), (u32::MAX, 7)] {
        assert!(matches!(
            call_window(argc, argv, 9),
            Err(ScriptError::UnsupportedValue { offset: 9, .. })
        ));
    }
}
