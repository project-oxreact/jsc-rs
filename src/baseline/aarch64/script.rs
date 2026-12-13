// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/bytecode/{PreciseJumpTargetsInlines.h,CodeBlock.cpp}
//   Source/JavaScriptCore/jit/{JIT.cpp,JITArithmetic.cpp,AssemblyHelpers.h}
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

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::bytecode::{DecodeError, FIRST_CONSTANT_REGISTER, Value, Width, instructions};
use crate::compiler::BlockView;
use crate::interpreter::RuntimeValue;
use crate::values::ValueBits;

use super::integer::SiteId;

// Pinned opcode IDs for the supported subset (`bytecode/schema.rs`).
const OP_ENTER: u8 = 135;
const OP_MOV: u8 = 147;
const OP_GET_ARGUMENT: u8 = 52;
const OP_ADD: u8 = 161;
const OP_SUB: u8 = 164;
const OP_MUL: u8 = 162;
const OP_LESS: u8 = 152;
const OP_LESSEQ: u8 = 153;
const OP_GREATER: u8 = 154;
const OP_GREATEREQ: u8 = 155;
const OP_EQ: u8 = 148;
const OP_NEQ: u8 = 149;
const OP_JMP: u8 = 72;
const OP_JTRUE: u8 = 73;
const OP_JFALSE: u8 = 74;
const OP_JEQ: u8 = 80;
const OP_JNEQ: u8 = 82;
const OP_RET: u8 = 107;
const OP_LOOP_HINT: u8 = 94;
const OP_CHECK_TRAPS: u8 = 125;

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
    /// Unknown at compile time; integer operations use guarded fast paths.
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

/// Result of decoding and analyzing one block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptAnalysis {
    pub info: ScriptBlockInfo,
    pub kinds: BTreeMap<i32, ValueKind>,
    pub live_in: Vec<BTreeSet<i32>>,
    pub live_out: Vec<BTreeSet<i32>>,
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
        }
    }
}

impl std::error::Error for ScriptError {}

impl From<DecodeError> for ScriptError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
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
        let branch_target =
            instruction
                .branch_target(|_| None)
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
        11 | 22 | 38 | 39 | 40 | 41 | 49 | 56 | 58 | 61 | 62 | 63 => {
            UnsupportedEffect::PropertyAccess
        }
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
            | OP_LESS
            | OP_LESSEQ
            | OP_GREATER
            | OP_GREATEREQ
            | OP_EQ
            | OP_NEQ
            | OP_JMP
            | OP_JTRUE
            | OP_JFALSE
            | OP_JEQ
            | OP_JNEQ
            | OP_RET
            | OP_LOOP_HINT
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
                Ok(constant_kind(constant_value(block, index)?))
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

fn arithmetic_kind(left: ValueKind, right: ValueKind) -> ValueKind {
    match (left, right) {
        (ValueKind::Int32, ValueKind::Int32) => ValueKind::Int32,
        (ValueKind::Double, ValueKind::Double) => ValueKind::Double,
        (ValueKind::NonNumber, _) | (_, ValueKind::NonNumber) => ValueKind::NonNumber,
        (ValueKind::Double, _) | (_, ValueKind::Double) => ValueKind::Unknown,
        (ValueKind::Unknown, _) | (_, ValueKind::Unknown) => ValueKind::Int32,
        _ => ValueKind::Unknown,
    }
}

fn comparison_kind(left: ValueKind, right: ValueKind) -> ValueKind {
    match (left, right) {
        (ValueKind::Int32, ValueKind::Int32) => ValueKind::Boolean,
        (ValueKind::Double, ValueKind::Double) => ValueKind::Boolean,
        (ValueKind::NonNumber, _) | (_, ValueKind::NonNumber) => ValueKind::NonNumber,
        (ValueKind::Double, _) | (_, ValueKind::Double) => ValueKind::Unknown,
        _ => ValueKind::Boolean,
    }
}

fn is_branch(opcode: u8) -> bool {
    matches!(opcode, OP_JMP | OP_JTRUE | OP_JFALSE | OP_JEQ | OP_JNEQ)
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
                OP_GET_ARGUMENT => ValueKind::Unknown,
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
                OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ | OP_EQ | OP_NEQ => {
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
        if !is_supported(op.opcode) {
            continue;
        }
        let mut check = |value: Value, offset: usize| -> Result<(), ScriptError> {
            if let Value::Register(register) = value {
                if let Some(index) = constant_index(register) {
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
            }
            Ok(())
        };
        for (index, value) in op.operands.iter().copied().enumerate() {
            check(value, op.offset)?;
            let _ = index;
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

    let (live_in, live_out) = compute_liveness(&ops)?;

    Ok(ScriptAnalysis {
        info,
        kinds,
        live_in,
        live_out,
        arithmetic_feedback,
        unsupported,
    })
}

/// Liveness over virtual registers, precise across the block CFG.
fn compute_liveness(
    ops: &[DecodedOp],
) -> Result<(Vec<BTreeSet<i32>>, Vec<BTreeSet<i32>>), ScriptError> {
    let count = ops.len();
    if count == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut index_of: BTreeMap<usize, usize> = BTreeMap::new();
    for (index, op) in ops.iter().enumerate() {
        index_of.insert(op.offset, index);
    }

    let uses_defs = |op: &DecodedOp| -> (BTreeSet<i32>, BTreeSet<i32>) {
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
                if let Some(dst) = register(&op.operands, 0) {
                    if constant_index(dst).is_none() {
                        defs.insert(dst);
                    }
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
            OP_ADD | OP_SUB | OP_MUL | OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ | OP_EQ
            | OP_NEQ => {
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
            OP_JTRUE | OP_JFALSE => {
                if let Some(value) = op.operands.first().copied() {
                    use_operand(value);
                }
            }
            OP_JEQ | OP_JNEQ => {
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
        (uses, defs)
    };

    let mut op_uses = Vec::with_capacity(count);
    let mut op_defs = Vec::with_capacity(count);
    for op in ops {
        let (uses, defs) = uses_defs(op);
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
            OP_JTRUE | OP_JFALSE | OP_JEQ | OP_JNEQ => {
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

    Ok((live_in, live_out))
}

/// Site identity for a bytecode instruction.
#[must_use]
pub const fn instruction_site(index: usize) -> SiteId {
    SiteId(index as u32)
}
