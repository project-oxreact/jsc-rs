// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGNodeType.h,DFGNode.h,DFGGraph.h,
//     DFGByteCodeParser.cpp,DFGCommonData.h}
//   Source/JavaScriptCore/bytecode/{VirtualRegister.h,CodeOrigin.h}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Minimal straight-line DFG graph built from interpreter bytecode.
//!
//! Only `op_enter`, `op_mov`, the arithmetic ops (`op_add`/`op_sub`/`op_mul`/`op_div`/`op_mod`/`op_pow`/`op_negate`/`op_inc`/`op_dec`), the bitwise/shift ops (`op_bitand`/`op_bitor`/`op_bitxor`/`op_lshift`/`op_rshift`/`op_urshift`/`op_unsigned`/`op_bitnot`/`op_not`/`op_stricteq`) the nullish check bytecodes and the type-test predicates (`op_is_undefined_or_null`/`op_is_boolean`/`op_is_number`/`op_is_object`), the relational compares (`op_less`/`op_lesseq`/`op_greater`/`op_greatereq`), strict equality (`op_stricteq`/`op_nstricteq`), non-strict equality (`op_eq`/`op_neq`), `op_to_number`, `op_typeof`, `op_to_numeric`, `op_to_string`, `op_to_primitive`/`op_to_property_key`, `op_is_empty`/`op_is_callable`, `op_to_property_key_or_number`, and `op_ret` are supported,
//! which covers a function body of moves, arithmetic over arguments/constants
//! and a single return value. Everything else is a structured
//! [`GraphError::UnsupportedOpcode`], so control flow can never be silently
//! skipped.
//!
//! The graph mirrors the pinned parser's data flow at the node level:
//!
//! - every virtual register read becomes a [`NodeKind::GetLocal`] (or
//!   [`NodeKind::GetArgument`] for argument-frame registers, and a
//!   [`NodeKind::Constant`] for constant-pool registers), the analogue of
//!   `ByteCodeParser::get()`;
//! - every write records the producing node index in the definition map,
//!   the analogue of `ByteCodeParser::set()` (a `SetLocal` in the original,
//!   kept implicit here because this graph is straight-line and single-
//!   block);
//! - `op_add`/`op_sub`/`op_mul`/`op_div` attach the real
//!   [`super::AddResultPrediction`] / [`super::SubResultPrediction`] / mul /
//!   div prediction from the interpreter profile table, as
//!   `makeSafe(addToGraph(ValueAdd, ...))` does; `op_mod`/`op_pow` have no
//!   profile operands in this engine's schema and attach the conservative
//!   no-feedback prediction;
//! - every node carries its [`CodeOrigin`] (bytecode offset), and the block
//!   ends in a [`NodeKind::Return`] terminal, as `case op_ret` does.
//!
//! No executable memory is allocated and nothing is executed; the graph is a
//! pure, inspectable structure.

use super::predict::{AddOperandSpeculation, AddResultPrediction, ResultKind, SubResultPrediction};
use super::{ArithMode, SpeculatedType};
use crate::baseline::{BinaryArithProfile, VirtualRegister};
use crate::bytecode::{FIRST_CONSTANT_REGISTER, Value, Width, instructions};
use crate::compiler::BlockView;
use crate::interpreter::RuntimeValue;

/// Pinned opcode IDs for the supported straight-line subset (`Bytecodes.h`).
pub const OP_ENTER: u8 = 135;
pub const OP_MOV: u8 = 147;
pub const OP_ADD: u8 = 161;
pub const OP_SUB: u8 = 164;
pub const OP_MUL: u8 = 162;
pub const OP_DIV: u8 = 163;
pub const OP_MOD: u8 = 158;
pub const OP_POW: u8 = 159;
pub const OP_NEGATE: u8 = 185;
pub const OP_INC: u8 = 183;
pub const OP_DEC: u8 = 184;
pub const OP_BITAND: u8 = 165;
pub const OP_BITOR: u8 = 166;
pub const OP_BITXOR: u8 = 167;
pub const OP_LSHIFT: u8 = 168;
pub const OP_RSHIFT: u8 = 169;
pub const OP_URSHIFT: u8 = 160;
pub const OP_UNSIGNED: u8 = 194;
pub const OP_BITNOT: u8 = 193;
pub const OP_NOT: u8 = 186;
pub const OP_STRICTEQ: u8 = 150;
pub const OP_NSTRICTEQ: u8 = 151;
pub const OP_EQ: u8 = 148;
pub const OP_NEQ: u8 = 149;
pub const OP_LESS: u8 = 152;
pub const OP_LESSEQ: u8 = 153;
pub const OP_GREATER: u8 = 154;
pub const OP_GREATEREQ: u8 = 155;
pub const OP_JEQ_NULL: u8 = 75;
pub const OP_JNEQ_NULL: u8 = 76;
pub const OP_JUNDEFINED_OR_NULL: u8 = 77;
pub const OP_IS_UNDEFINED_OR_NULL: u8 = 177;
pub const OP_IS_BOOLEAN: u8 = 178;
pub const OP_IS_NUMBER: u8 = 179;
pub const OP_IS_OBJECT: u8 = 180;
pub const OP_TO_NUMBER: u8 = 191;
pub const OP_TYPEOF: u8 = 188;
pub const OP_TO_NUMERIC: u8 = 192;
pub const OP_TO_STRING: u8 = 172;
pub const OP_TO_PRIMITIVE: u8 = 109;
pub const OP_TO_PROPERTY_KEY: u8 = 110;
pub const OP_IS_EMPTY: u8 = 173;
pub const OP_IS_CALLABLE: u8 = 181;
pub const OP_TO_PROPERTY_KEY_OR_NUMBER: u8 = 111;
pub const OP_RET: u8 = 107;

/// Whether the node is `op_eq` (CompareEq) or `op_neq` (LogicalNot of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LooseEqKind {
    /// `op_eq` -> `CompareEq`.
    Eq,
    /// `op_neq` -> `LogicalNot(CompareEq)`.
    Neq,
}

/// Whether the node is `op_stricteq` (CompareStrictEq) or `op_nstricteq`
/// (LogicalNot of it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StrictEqKind {
    /// `op_stricteq` -> `CompareStrictEq`.
    StrictEq,
    /// `op_nstricteq` -> `LogicalNot(CompareStrictEq)`.
    NStrictEq,
}

/// Which relational comparison bytecode produced the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelOp {
    /// `op_less` -> `CompareLess`.
    Less,
    /// `op_lesseq` -> `CompareLessEq`.
    LessEq,
    /// `op_greater` -> `CompareGreater`.
    Greater,
    /// `op_greatereq` -> `CompareGreaterEq`.
    GreaterEq,
}

/// Which boolean predicate bytecode produced the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IsPred {
    /// `op_is_empty` -> `IsEmpty`.
    IsEmpty,
    /// `op_is_callable` -> `IsCallable`.
    IsCallable,
}

/// Which conversion bytecode produced a `ToPrimitive`-family node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConvKind {
    /// `op_to_primitive` -> `ToPrimitive` (result: primitive).
    ToPrimitive,
    /// `op_to_property_key` -> `ToPropertyKey` (result: String|Symbol).
    ToPropertyKey,
}

/// Which type-test bytecode produced the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeTestKind {
    /// `op_is_undefined_or_null` -> `IsUndefinedOrNull`.
    IsUndefinedOrNull,
    /// `op_is_boolean` -> `IsBoolean`.
    IsBoolean,
    /// `op_is_number` -> `IsNumber`.
    IsNumber,
    /// `op_is_object` -> `IsObject`.
    IsObject,
}

/// Which null/undefined check bytecode produced the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NullishKind {
    /// `op_jeq_null`: value == null (CompareEq against the null constant).
    JeqNull,
    /// `op_jneq_null`: value != null (inverted CompareEq branch).
    JneqNull,
    /// `op_jundefined_or_null`: value == null || value == undefined
    /// (IsUndefinedOrNull).
    JundefinedOrNull,
}

/// `CodeOrigin` for a node: the bytecode offset of the instruction that
/// produced it (`bytecode/CodeOrigin.h`; checkpoint is always 0 for the
/// supported opcodes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CodeOrigin {
    pub offset: usize,
}

impl CodeOrigin {
    #[must_use]
    pub const fn new(offset: usize) -> Self {
        Self { offset }
    }
}

/// `NodeType` subset for the straight-line graph (`DFGNodeType.h`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// `GetArgument`: read of an argument-frame register
    /// (`CallFrameSlot::firstArgument + i`, JSVALUE64).
    GetArgument,
    /// `GetLocal`: read of a local virtual register.
    GetLocal,
    /// `JSConstant`: a frozen constant-pool value.
    Constant,
    /// `ValueAdd` before fixup; carries the add prediction.
    ValueAdd,
    /// `ValueSub` before fixup; carries the sub prediction.
    ValueSub,
    /// `ValueMul` before fixup; carries the mul prediction.
    ValueMul,
    /// `ValueDiv` before fixup; carries the div prediction.
    ValueDiv,
    /// `ValueMod` before fixup; carries the mod prediction. Has no profile
    /// operands in this engine's schema, so the prediction is the
    /// conservative fallback.
    ValueMod,
    /// `ValuePow` before fixup; carries the pow prediction. `op_pow` has no
    /// profile operands in this engine's schema, so the prediction is the
    /// conservative `ValuePow` catch-all (`SpecBytecodeDouble | SpecBigInt`).
    ValuePow,
    /// `ValueNegate` before fixup; carries the unary negate prediction.
    ValueNegate,
    /// `Inc` before fixup (`op_inc`); reads and redefines `srcDst`, carries
    /// the inc prediction.
    Inc,
    /// `Dec` before fixup (`op_dec`); reads and redefines `srcDst`, carries
    /// the dec prediction.
    Dec,
    /// `ValueBitAnd`/`ValueBitOr`/`ValueBitXor` before fixup; carries the
    /// bitwise prediction.
    ValueBitwise(super::bitwise::BitOp),
    /// `ValueBitLShift`/`ValueBitRShift`/`ValueBitURShift` before fixup;
    /// carries the shift prediction.
    ValueShift(super::shifts::ShiftOp),
    /// `UInt32ToNumber` (`op_unsigned`); reinterprets a 32-bit unsigned int as
    /// Int32 (`CheckOverflow`) or Int52 (`DoOverflow`).
    UInt32ToNumber,
    /// `ValueBitNot` before fixup; carries the bitnot prediction.
    ValueBitNot,
    /// `LogicalNot` (op_not); result is always boolean.
    LogicalNot,
    /// `CompareStrictEq` (op_stricteq); result is always boolean.
    /// `op_nstricteq` lowers `LogicalNot(CompareStrictEq)` — also boolean.
    StrictEq(StrictEqKind),
    /// Null/undefined check condition nodes (`CompareEq` vs null constant for
    /// op_jeq_null/op_jneq_null, `IsUndefinedOrNull` for op_jundefined_or_null);
    /// all produce `NodeResultBoolean`.
    NullishCheck(NullishKind),
    /// Type-test predicates (`IsUndefinedOrNull`/`IsBoolean`/`IsNumber`/
    /// `IsObject` from op_is_*); all produce `NodeResultBoolean`.
    TypeTest(TypeTestKind),
    /// Relational comparisons (`CompareLess`/`CompareLessEq` from
    /// op_less/op_lesseq); `NodeResultBoolean | NodeMustGenerate` — the node
    /// is always effectful, so it can never be DCE'd.
    Relational(RelOp),
    /// Non-strict equality: `CompareEq` from op_eq, or `LogicalNot` of it from
    /// op_neq. `NodeResultBoolean | NodeMustGenerate` — both operands go
    /// through implicit ToPrimitive conversion, which can run user code, so
    /// the node is always effectful and never pure.
    LooseEqual(LooseEqKind),
    /// `ToNumber` from op_to_number; `NodeResultJS | NodeMustGenerate` —
    /// always effectful (valueOf/toString can run user code).
    ToNumber,
    /// `TypeOf` from op_typeof; `NodeResultJS`, result prediction
    /// `SpecStringIdent` (the typeof string is always an identifier).
    TypeOf,
    /// `ToNumeric` from op_to_numeric; `NodeResultJS | NodeMustGenerate` —
    /// always effectful (valueOf/toString can run user code; Symbol throws).
    ToNumeric,
    /// `ToString` from op_to_string; `NodeResultJS | NodeMustGenerate` —
    /// always effectful (toString/valueOf can run user code; Symbol throws).
    /// Result prediction is always `SpecString`.
    ToString,
    /// `ToPrimitive` from op_to_primitive /
    /// `ToPropertyKey` from op_to_property_key; both `NodeResultJS |
    /// NodeMustGenerate` — always effectful (valueOf/toString/Symbol.toPrimitive
    /// can run user code). Predictions: ToPrimitive of a primitive passes
    /// through, of an object is SpecPrimitive; ToPropertyKey is always
    /// SpecString|SpecSymbol.
    ToPrimitive(ConvKind),
    /// `IsEmpty` (op_is_empty) / `IsCallable` (op_is_callable); both
    /// `NodeResultBoolean` — pure predicates on the operand, so the
    /// prediction is always `SpecBoolean`.
    Pred(IsPred),
    /// `ToPropertyKeyOrNumber` from op_to_property_key_or_number;
    /// `NodeResultJS | NodeMustGenerate` — effectful (valueOf/toString can
    /// run user code; Symbol throws). Result: SpecFullNumber|SpecString|SpecSymbol.
    ToPropKeyOrNumber,
    /// Terminal `Return` (`DFGNodeType.h` `Return`).
    Return,
}

/// One graph node (`DFGNode`): kind, code origin, children (definition node
/// indices) and the attached result prediction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub kind: NodeKind,
    pub origin: CodeOrigin,
    /// Child node indices (operands), in bytecode operand order.
    pub children: Vec<usize>,
    /// The virtual register this node defines, when it writes one.
    pub def: Option<VirtualRegister>,
    /// Attached result prediction for `ValueAdd`/`ValueSub`/`ValueMul`;
    /// `None` otherwise.
    pub prediction: Option<Prediction>,
}

/// Result prediction attached to an arithmetic node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prediction {
    Add(AddResultPrediction),
    Sub(SubResultPrediction),
    Mul(AddResultPrediction),
    Div(AddResultPrediction),
    Mod(AddResultPrediction),
    Pow(AddResultPrediction),
    Negate(AddResultPrediction),
    Inc(AddResultPrediction),
    Dec(AddResultPrediction),
    Bitwise(AddResultPrediction),
    Shift(AddResultPrediction),
    UInt32ToNumber(AddResultPrediction),
    BitNot(AddResultPrediction),
    LogicalNot(AddResultPrediction),
    StrictEq(AddResultPrediction),
    Nullish(AddResultPrediction),
    TypeTest(AddResultPrediction),
    Relational(AddResultPrediction),
    LooseEqual(AddResultPrediction),
    ToNumber(AddResultPrediction),
    TypeOf(AddResultPrediction),
    ToNumeric(AddResultPrediction),
    ToString(AddResultPrediction),
    ToPrimitive(AddResultPrediction),
    Pred(AddResultPrediction),
    ToPropKeyOrNumber(AddResultPrediction),
}

/// Frozen constant-pool value summary captured for a `NodeKind::Constant` node.
///
/// Mirrors `speculationFromValue` (`bytecode/SpeculatedType.h`) without holding
/// any GC-managed cell pointers or extending heap object lifetimes. Doubles
/// store exact IEEE-754 bit patterns so `+0.0`, `-0.0`, NaN, and infinities
/// stay distinguishable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConstantValue {
    /// Exact 32-bit signed integer (`JSValue::isInt32`).
    Int32(i32),
    /// IEEE-754 double stored as raw `f64::to_bits()`.
    Double(u64),
    /// JavaScript boolean (`true`/`false`).
    Boolean(bool),
    /// JavaScript `null`.
    Null,
    /// JavaScript `undefined`.
    Undefined,
    /// String or rope constant.
    String,
    /// Heap BigInt constant (value omitted for non-i64 magnitudes; i64 stored when fitting).
    BigInt(Option<i64>),
    /// Symbol constant.
    Symbol,
    /// Any other non-primitive / internal constant (object, regexp, sentinel).
    Other,
}

impl ConstantValue {
    /// Classify a compiled constant-pool [`RuntimeValue`] without rooting any cell.
    #[must_use]
    pub fn from_runtime(value: &RuntimeValue) -> Self {
        match value {
            RuntimeValue::Scalar(word) => {
                if let Some(i) = word.as_i32() {
                    Self::Int32(i)
                } else if let Some(d) = word.as_double() {
                    Self::Double(d.to_bits())
                } else if let Some(b) = word.as_bool() {
                    Self::Boolean(b)
                } else if word.is_null() {
                    Self::Null
                } else if word.is_undefined() {
                    Self::Undefined
                } else {
                    Self::Other
                }
            }
            RuntimeValue::String(_) | RuntimeValue::Rope(_) => Self::String,
            RuntimeValue::BigInt(bi) => Self::BigInt(bi.to_i64()),
            RuntimeValue::Symbol(_) => Self::Symbol,
            RuntimeValue::Object(_) | RuntimeValue::RegExp { .. } => Self::Other,
        }
    }

    /// Construct a `Double` constant from an `f64`, preserving exact sign and NaN bits.
    #[must_use]
    pub const fn from_f64(value: f64) -> Self {
        Self::Double(value.to_bits())
    }

    /// Numeric value as `f64` when this constant is `Int32` or `Double`.
    #[must_use]
    pub const fn as_f64(self) -> Option<f64> {
        match self {
            Self::Int32(i) => Some(i as f64),
            Self::Double(bits) => Some(f64::from_bits(bits)),
            _ => None,
        }
    }

    /// Exact `i32` value when this constant is `Int32`.
    #[must_use]
    pub const fn as_i32(self) -> Option<i32> {
        match self {
            Self::Int32(i) => Some(i),
            _ => None,
        }
    }

    /// Whether this constant is `-0.0`.
    #[must_use]
    pub const fn is_neg_zero(self) -> bool {
        matches!(self, Self::Double(bits) if bits == (-0.0_f64).to_bits())
    }

    /// Whether this constant is `+0.0` or Int32 `0`.
    #[must_use]
    pub const fn is_pos_zero(self) -> bool {
        matches!(self, Self::Int32(0))
            || matches!(self, Self::Double(bits) if bits == (0.0_f64).to_bits())
    }

    /// `speculationFromValue` (`bytecode/SpeculatedType.h`) for this constant.
    #[must_use]
    pub fn speculated_type(self) -> SpeculatedType {
        match self {
            Self::Int32(_) => SpeculatedType::from_bits(SpeculatedType::INT32_ONLY),
            Self::Double(bits) => {
                let d = f64::from_bits(bits);
                if d.is_nan() {
                    if crate::values::is_impure_nan(d) {
                        SpeculatedType::from_bits(SpeculatedType::DOUBLE_IMPURE_NAN)
                    } else {
                        SpeculatedType::from_bits(SpeculatedType::DOUBLE_PURE_NAN)
                    }
                } else if crate::values::is_int52(d) && !self.is_neg_zero() {
                    SpeculatedType::from_bits(SpeculatedType::ANY_INT_AS_DOUBLE)
                } else {
                    SpeculatedType::from_bits(SpeculatedType::NON_INT_AS_DOUBLE)
                }
            }
            Self::Boolean(_) => SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
            Self::Null | Self::Undefined => SpeculatedType::from_bits(SpeculatedType::OTHER),
            Self::String => SpeculatedType::from_bits(SpeculatedType::STRING),
            Self::BigInt(_) => SpeculatedType::from_bits(SpeculatedType::HEAP_BIGINT),
            Self::Symbol => SpeculatedType::from_bits(SpeculatedType::SYMBOL),
            Self::Other => SpeculatedType::from_bits(SpeculatedType::OTHER),
        }
    }
}

/// The built graph: nodes in creation order plus the definition map
/// (`VariableAccessData` analogue) from virtual register to node index.
#[derive(Debug, Clone)]
pub struct DfgGraph {
    pub nodes: Vec<Node>,
    /// `register -> defining node index`, parallel to the original's
    /// inline stack top value map.
    pub definitions: Vec<(VirtualRegister, usize)>,
    /// `(node_index, ConstantValue)` for each `NodeKind::Constant` node.
    pub constants: Vec<(usize, ConstantValue)>,
    /// Index of the terminal `Return` node.
    pub return_node: usize,
    /// Number of local registers in the frame (`numCalleeLocals`).
    pub num_locals: usize,
    /// Number of formal parameters (`numParameters`, excluding `this`).
    pub num_parameters: usize,
}

impl DfgGraph {
    /// The node index defining `register`, if any.
    #[must_use]
    pub fn definition_of(&self, register: VirtualRegister) -> Option<usize> {
        self.definitions
            .iter()
            .find(|(r, _)| *r == register)
            .map(|(_, idx)| *idx)
    }

    /// Frozen constant value attached to `node`, when `node` is a `Constant`.
    #[must_use]
    pub fn constant_of(&self, node: usize) -> Option<ConstantValue> {
        self.constants
            .iter()
            .find(|(idx, _)| *idx == node)
            .map(|(_, val)| *val)
    }

    /// Nodes reading `node` as an operand (the use list of a definition).
    #[must_use]
    pub fn uses_of(&self, node: usize) -> Vec<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.children.contains(&node))
            .map(|(i, _)| i)
            .collect()
    }
}

/// Structured errors for unsupported bytecode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphError {
    /// The instruction stream did not decode.
    Decode {
        offset: usize,
        error: crate::bytecode::DecodeError,
    },
    /// An opcode outside the supported straight-line subset.
    UnsupportedOpcode {
        offset: usize,
        opcode: &'static crate::bytecode::Opcode,
    },
    /// An operand had an unexpected kind or count.
    SchemaMismatch {
        offset: usize,
        opcode: &'static crate::bytecode::Opcode,
    },
    /// A register read before any definition (and not an argument/constant).
    UndefinedRegister {
        offset: usize,
        register: VirtualRegister,
    },
    /// `profileIndex` names a slot outside the profile table.
    ProfileOutOfRange {
        offset: usize,
        profile_index: u32,
        len: usize,
    },
    /// The stream ended without a terminal `op_ret`.
    MissingReturn,
}

impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Decode { offset, error } => write!(f, "decode error at {offset}: {error:?}"),
            Self::UnsupportedOpcode { offset, opcode } => {
                write!(f, "unsupported opcode {} at {offset}", opcode.name)
            }
            Self::SchemaMismatch { offset, opcode } => {
                write!(f, "schema mismatch for {} at {offset}", opcode.name)
            }
            Self::UndefinedRegister { offset, register } => {
                write!(f, "undefined register {register:?} read at {offset}")
            }
            Self::ProfileOutOfRange {
                offset,
                profile_index,
                len,
            } => write!(
                f,
                "profileIndex {profile_index} out of range ({len} slots) at {offset}"
            ),
            Self::MissingReturn => write!(f, "stream ended without op_ret"),
        }
    }
}

impl std::error::Error for GraphError {}

/// Builder state mirroring the parser's inline stack top value map.
struct Builder<'a> {
    constants: &'a [RuntimeValue],
    profiles: &'a [BinaryArithProfile],
    nodes: Vec<Node>,
    /// Current definition of each virtual register (the value map).
    values: Vec<(VirtualRegister, usize)>,
    /// Frozen constant values captured for `NodeKind::Constant` nodes.
    constant_nodes: Vec<(usize, ConstantValue)>,
    num_locals: usize,
    num_parameters: usize,
    /// Whether `op_enter` initialized the frame's locals to undefined.
    entered: bool,
}

impl<'a> Builder<'a> {
    fn push(&mut self, node: Node) -> usize {
        let idx = self.nodes.len();
        if let Some(def) = node.def {
            self.values.retain(|(r, _)| *r != def);
            self.values.push((def, idx));
        }
        self.nodes.push(node);
        idx
    }

    /// `ByteCodeParser::get()`: resolve a register to a node, emitting
    /// `GetArgument`/`GetLocal`/`Constant` nodes as needed.
    fn get(&mut self, offset: usize, register: VirtualRegister) -> Result<usize, GraphError> {
        if let Some(idx) = self
            .values
            .iter()
            .find(|(r, _)| *r == register)
            .map(|(_, i)| *i)
        {
            return Ok(idx);
        }
        let mut const_val = None;
        let kind = match register {
            VirtualRegister::Argument(_) => NodeKind::GetArgument,
            VirtualRegister::Local(_) => {
                return Err(GraphError::UndefinedRegister { offset, register });
            }
            VirtualRegister::Constant(index) => {
                // Load the frozen constant-pool value like the parser's
                // `addToGraph(JSConstant, ...)`; a missing slot is a schema
                // error at this site.
                let Some(val) = self.constants.get(index as usize) else {
                    return Err(GraphError::SchemaMismatch {
                        offset,
                        opcode: &crate::bytecode::OPCODES[0],
                    });
                };
                const_val = Some(ConstantValue::from_runtime(val));
                NodeKind::Constant
            }
        };
        let idx = self.push(Node {
            kind,
            origin: CodeOrigin::new(offset),
            children: Vec::new(),
            def: Some(register),
            prediction: None,
        });
        if let Some(cv) = const_val {
            self.constant_nodes.push((idx, cv));
        }
        Ok(idx)
    }
}

/// Build a minimal straight-line graph for a compiled block (`entry_block` or
/// `function_block`). Unsupported opcodes are a hard error.
pub fn build_graph(block: &BlockView<'_>) -> Result<DfgGraph, GraphError> {
    let stream = &block.bytecode().bytes;
    let profiles: Vec<BinaryArithProfile> = block
        .arithmetic_profiles()
        .iter()
        .map(|site| {
            BinaryArithProfile::from_bits(site.bits())
                .expect("interpreter uses the pinned BinaryArithProfile layout")
        })
        .collect();
    let mut builder = Builder {
        constants: block.constants(),
        profiles: &profiles,
        nodes: Vec::new(),
        values: Vec::new(),
        constant_nodes: Vec::new(),
        num_locals: block.locals(),
        num_parameters: block.parameters(),
        entered: false,
    };
    let mut return_node = None;
    for item in instructions(stream) {
        let inst = item.map_err(|error| GraphError::Decode {
            offset: builder.nodes.len(),
            error,
        })?;
        let offset = inst.offset();
        let id = inst.opcode().id;
        match id {
            OP_ENTER => {
                if inst.operands().next().is_some() {
                    return Err(GraphError::SchemaMismatch {
                        offset,
                        opcode: inst.opcode(),
                    });
                }
                // `op_enter` initializes all locals to undefined
                // (`DFGByteCodeParser.cpp` `case op_enter`). Record that the
                // frame was entered; reads of locals with no definition
                // then resolve to the implicit undefined input instead of
                // erroring.
                builder.entered = true;
            }
            OP_MOV => {
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(src) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(GraphError::SchemaMismatch {
                        offset,
                        opcode: inst.opcode(),
                    });
                }
                let src_reg =
                    VirtualRegister::from_offset(src).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let src_node = builder.get(offset, src_reg)?;
                let dst_reg =
                    VirtualRegister::from_offset(dst).ok_or(GraphError::SchemaMismatch {
                        offset,
                        opcode: inst.opcode(),
                    })?;
                builder.push(Node {
                    kind: NodeKind::GetLocal,
                    origin: CodeOrigin::new(offset),
                    children: vec![src_node],
                    def: Some(dst_reg),
                    prediction: None,
                });
            }
            OP_STRICTEQ | OP_NSTRICTEQ => {
                let strict_kind = if id == OP_STRICTEQ {
                    StrictEqKind::StrictEq
                } else {
                    StrictEqKind::NStrictEq
                };
                // op_stricteq schema: dst, lhs, rhs — no profile operands.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let lhs_reg =
                    VirtualRegister::from_offset(lhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let rhs_reg =
                    VirtualRegister::from_offset(rhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let lhs_node = builder.get(offset, lhs_reg)?;
                let rhs_node = builder.get(offset, rhs_reg)?;
                // CompareStrictEq has NodeResultBoolean — always SpecBoolean.
                let prediction = Prediction::StrictEq(AddResultPrediction {
                    kind: ResultKind::Boolean,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::StrictEq(strict_kind),
                    origin: CodeOrigin::new(offset),
                    children: vec![lhs_node, rhs_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_NOT => {
                // op_not schema: dst, operand — no profile.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                let prediction = Prediction::LogicalNot(super::lognot::predict_logical_not(
                    crate::baseline::ResultType::unknown(),
                    super::NodeFlags::empty(),
                ));
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::LogicalNot,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_BITNOT => {
                // op_bitnot schema: dst, operand, profileIndex.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Unsigned(_profile_index) = operands.next().ok_or_else(mismatch)?.value
                else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                // BlockView has no UnaryArithProfile table; never alias a
                // binary profile slot 0 onto op_bitnot.
                let prediction = Prediction::BitNot(super::bitnot::predict_bitnot(
                    crate::baseline::ResultType::unknown(),
                    None,
                    super::NodeFlags::empty(),
                ));
                let dst_reg = match VirtualRegister::from_offset(dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                builder.push(Node {
                    kind: NodeKind::ValueBitNot,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_URSHIFT => {
                // op_urshift schema: dst, lhs, rhs — unprofiled BinaryOp,
                // never accepts BigInt, always predicts SpecInt32Only.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let lhs_reg =
                    VirtualRegister::from_offset(lhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let rhs_reg =
                    VirtualRegister::from_offset(rhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let lhs_node = builder.get(offset, lhs_reg)?;
                let rhs_node = builder.get(offset, rhs_reg)?;
                let prediction = Prediction::Shift(super::shifts::predict_shift(
                    super::shifts::ShiftOp::URShift,
                    crate::baseline::OperandTypes::new(
                        crate::baseline::ResultType::unknown(),
                        crate::baseline::ResultType::unknown(),
                    ),
                    None,
                    super::NodeFlags::empty(),
                ));
                let dst_reg = match VirtualRegister::from_offset(dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                builder.push(Node {
                    kind: NodeKind::ValueShift(super::shifts::ShiftOp::URShift),
                    origin: CodeOrigin::new(offset),
                    children: vec![lhs_node, rhs_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_UNSIGNED => {
                // op_unsigned schema: dst, operand, profileIndex — lowers to
                // UInt32ToNumber (DFGByteCodeParser.cpp:8983-8987). BlockView
                // has no UnaryArithProfile table, so never alias binary slot 0.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Unsigned(_profile_index) = operands.next().ok_or_else(mismatch)?.value
                else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                let prediction = Prediction::UInt32ToNumber(
                    super::shifts::predict_uint32_to_number(None, super::NodeFlags::empty()),
                );
                let dst_reg = match VirtualRegister::from_offset(dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                builder.push(Node {
                    kind: NodeKind::UInt32ToNumber,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_MOD => {
                // op_mod schema: dst, lhs, rhs — no profileIndex/operandTypes.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let lhs_reg =
                    VirtualRegister::from_offset(lhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let rhs_reg =
                    VirtualRegister::from_offset(rhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let lhs_node = builder.get(offset, lhs_reg)?;
                let rhs_node = builder.get(offset, rhs_reg)?;
                // No profile slot for op_mod: conservative prediction with no
                // feedback (predict_mod(None, ...)).
                let prediction = Prediction::Mod(super::rem::predict_mod(
                    crate::baseline::OperandTypes::new(
                        crate::baseline::ResultType::unknown(),
                        crate::baseline::ResultType::unknown(),
                    ),
                    None,
                    super::NodeFlags::empty(),
                ));
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::ValueMod,
                    origin: CodeOrigin::new(offset),
                    children: vec![lhs_node, rhs_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_POW => {
                // op_pow schema: dst, lhs, rhs — no profileIndex/operandTypes
                // (a plain BinaryOp in the pinned BytecodeList.rb). The
                // parser reads m_lhs first and m_rhs second, so the children
                // stay in `lhs ** rhs` (base ** exponent) order, exactly as
                // `case op_pow` does.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let lhs_reg =
                    VirtualRegister::from_offset(lhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let rhs_reg =
                    VirtualRegister::from_offset(rhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let lhs_node = builder.get(offset, lhs_reg)?;
                let rhs_node = builder.get(offset, rhs_reg)?;
                // No profile slot for op_pow: conservative prediction with no
                // feedback (predict_pow(None, ...)), the pinned ValuePow
                // catch-all.
                let prediction = Prediction::Pow(super::pow::predict_pow(
                    crate::baseline::OperandTypes::new(
                        crate::baseline::ResultType::unknown(),
                        crate::baseline::ResultType::unknown(),
                    ),
                    None,
                    super::NodeFlags::empty(),
                ));
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::ValuePow,
                    origin: CodeOrigin::new(offset),
                    children: vec![lhs_node, rhs_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_BITAND | OP_BITOR | OP_BITXOR | OP_LSHIFT | OP_RSHIFT | OP_ADD | OP_SUB | OP_MUL
            | OP_DIV => {
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Unsigned(profile_index) = operands.next().ok_or_else(mismatch)?.value
                else {
                    return Err(mismatch());
                };
                // op_lshift/op_rshift have no operandTypes operand; the other
                // profiled arith ops do.
                let operand_types = if id == OP_LSHIFT || id == OP_RSHIFT {
                    if operands.next().is_some() {
                        return Err(mismatch());
                    }
                    crate::baseline::OperandTypes::new(
                        crate::baseline::ResultType::unknown(),
                        crate::baseline::ResultType::unknown(),
                    )
                } else {
                    let types_op = operands.next().ok_or_else(mismatch)?;
                    let Value::OperandTypes { first, second } = types_op.value else {
                        return Err(mismatch());
                    };
                    if operands.next().is_some() {
                        return Err(mismatch());
                    }
                    if inst.width() == Width::Wide32 && (types_op.raw >> 16) != 0 {
                        return Err(mismatch());
                    }
                    crate::baseline::OperandTypes::from_raw_pair(first, second)
                        .ok_or_else(mismatch)?
                };
                let profile = *builder.profiles.get(profile_index as usize).ok_or(
                    GraphError::ProfileOutOfRange {
                        offset,
                        profile_index,
                        len: builder.profiles.len(),
                    },
                )?;
                let lhs_reg =
                    VirtualRegister::from_offset(lhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let rhs_reg =
                    VirtualRegister::from_offset(rhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let lhs_node = builder.get(offset, lhs_reg)?;
                let rhs_node = builder.get(offset, rhs_reg)?;
                let bitop = match id {
                    OP_BITAND => Some(super::bitwise::BitOp::And),
                    OP_BITOR => Some(super::bitwise::BitOp::Or),
                    OP_BITXOR => Some(super::bitwise::BitOp::Xor),
                    _ => None,
                };
                let shiftop = match id {
                    OP_LSHIFT => Some(super::shifts::ShiftOp::LShift),
                    OP_RSHIFT => Some(super::shifts::ShiftOp::RShift),
                    _ => None,
                };
                let prediction = match (bitop, shiftop) {
                    (Some(op), _) => Prediction::Bitwise(super::bitwise::predict_bitwise(
                        op,
                        operand_types,
                        Some(profile),
                        super::NodeFlags::empty(),
                    )),
                    (None, Some(op)) => Prediction::Shift(super::shifts::predict_shift(
                        op,
                        operand_types,
                        Some(profile),
                        super::NodeFlags::empty(),
                    )),
                    (None, None) => match id {
                        OP_ADD => Prediction::Add(super::predict_add(
                            operand_types,
                            Some(profile),
                            super::NodeFlags::empty(),
                        )),
                        OP_SUB => Prediction::Sub(super::predict_sub(
                            operand_types,
                            Some(profile),
                            super::NodeFlags::empty(),
                        )),
                        OP_MUL => Prediction::Mul(super::mul::predict_mul(
                            operand_types,
                            Some(profile),
                            super::NodeFlags::empty(),
                        )),
                        _ => Prediction::Div(super::div::predict_div(
                            operand_types,
                            Some(profile),
                            super::NodeFlags::empty(),
                        )),
                    },
                };
                let _ = profile_index;
                let dst_reg = match VirtualRegister::from_offset(dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                let kind = match id {
                    OP_ADD => NodeKind::ValueAdd,
                    OP_SUB => NodeKind::ValueSub,
                    OP_MUL => NodeKind::ValueMul,
                    OP_BITAND => NodeKind::ValueBitwise(super::bitwise::BitOp::And),
                    OP_BITOR => NodeKind::ValueBitwise(super::bitwise::BitOp::Or),
                    OP_BITXOR => NodeKind::ValueBitwise(super::bitwise::BitOp::Xor),
                    OP_LSHIFT => NodeKind::ValueShift(super::shifts::ShiftOp::LShift),
                    OP_RSHIFT => NodeKind::ValueShift(super::shifts::ShiftOp::RShift),
                    _ => NodeKind::ValueDiv,
                };
                builder.push(Node {
                    kind,
                    origin: CodeOrigin::new(offset),
                    children: vec![lhs_node, rhs_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_NEGATE => {
                // op_negate schema: dst, operand, profileIndex, resultType.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Unsigned(_profile_index) = operands.next().ok_or_else(mismatch)?.value
                else {
                    return Err(mismatch());
                };
                let rt_op = operands.next().ok_or_else(mismatch)?;
                let Value::Unsigned(_) = rt_op.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                if (rt_op.raw >> 8) != 0 {
                    return Err(mismatch());
                }
                let result_type =
                    crate::baseline::ResultType::from_bits(rt_op.raw as u8).ok_or_else(mismatch)?;
                // BlockView has no UnaryArithProfile table; op_negate's
                // profileIndex is a placeholder and must never alias binary
                // profile slot 0.
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                let prediction = Prediction::Negate(super::negate::predict_negate(
                    result_type,
                    None,
                    super::NodeFlags::empty(),
                ));
                let dst_reg = match VirtualRegister::from_offset(dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                builder.push(Node {
                    kind: NodeKind::ValueNegate,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_INC | OP_DEC => {
                // op_inc/op_dec schema: srcDst, profileIndex. The node reads
                // srcDst and defines the same register (USES+DEFS in the
                // pinned BytecodeUseDef.cpp), so the pinned parser's
                // `set(bytecode.m_srcDst, ...)` replaces the definition.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(src_dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Unsigned(_profile_index) = operands.next().ok_or_else(mismatch)?.value
                else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let reg = match VirtualRegister::from_offset(src_dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                let operand_node = builder.get(offset, reg)?;
                // BlockView holds only BinaryArithProfile slots for binary ops;
                // unary profile feedback is explicitly unsupported here, so
                // op_inc/op_dec never alias an unrelated binary slot 0.
                let op = if id == OP_INC {
                    super::incdec::IncDec::Inc
                } else {
                    super::incdec::IncDec::Dec
                };
                let pred = super::incdec::predict_inc_dec(
                    op,
                    crate::baseline::ResultType::unknown(),
                    None,
                    super::NodeFlags::empty(),
                );
                let (kind, prediction) = if id == OP_INC {
                    (NodeKind::Inc, Prediction::Inc(pred))
                } else {
                    (NodeKind::Dec, Prediction::Dec(pred))
                };
                builder.push(Node {
                    kind,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(reg),
                    prediction: Some(prediction),
                });
            }
            OP_JEQ_NULL | OP_JNEQ_NULL | OP_JUNDEFINED_OR_NULL => {
                // Nullish conditional branches: value, targetLabel. They end
                // the straight-line block (the fallthrough/target is control
                // flow), so lower the Boolean condition node and stop with a
                // structured error for the branch itself — the graph keeps
                // the def-use of the condition.
                let kind = match id {
                    OP_JEQ_NULL => NullishKind::JeqNull,
                    OP_JNEQ_NULL => NullishKind::JneqNull,
                    _ => NullishKind::JundefinedOrNull,
                };
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(value) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::BranchOffset(_) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let value_reg =
                    VirtualRegister::from_offset(value).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let value_node = builder.get(offset, value_reg)?;
                let prediction = Prediction::Nullish(AddResultPrediction {
                    kind: ResultKind::Boolean,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                builder.push(Node {
                    kind: NodeKind::NullishCheck(kind),
                    origin: CodeOrigin::new(offset),
                    children: vec![value_node],
                    def: None,
                    prediction: Some(prediction),
                });
                // The branch itself is control flow: refuse the rest.
                return Err(GraphError::UnsupportedOpcode {
                    offset,
                    opcode: inst.opcode(),
                });
            }
            OP_IS_UNDEFINED_OR_NULL | OP_IS_BOOLEAN | OP_IS_NUMBER | OP_IS_OBJECT => {
                // Type-test predicates: dst, operand — both IsXxx nodes are
                // NodeResultBoolean, so the prediction is always SpecBoolean.
                let kind = match id {
                    OP_IS_UNDEFINED_OR_NULL => TypeTestKind::IsUndefinedOrNull,
                    OP_IS_BOOLEAN => TypeTestKind::IsBoolean,
                    OP_IS_NUMBER => TypeTestKind::IsNumber,
                    _ => TypeTestKind::IsObject,
                };
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                let prediction = Prediction::TypeTest(AddResultPrediction {
                    kind: ResultKind::Boolean,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::TypeTest(kind),
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_EQ | OP_NEQ => {
                // Non-strict equality: dst, lhs, rhs — no profile operands.
                // CompareEq (op_eq) / LogicalNot(CompareEq) (op_neq) are
                // NodeResultBoolean | NodeMustGenerate: implicit conversion of
                // either operand can be effectful, so both children are kept
                // and the node is never marked pure.
                let kind = if id == OP_EQ {
                    LooseEqKind::Eq
                } else {
                    LooseEqKind::Neq
                };
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let lhs_reg =
                    VirtualRegister::from_offset(lhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let rhs_reg =
                    VirtualRegister::from_offset(rhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let lhs_node = builder.get(offset, lhs_reg)?;
                let rhs_node = builder.get(offset, rhs_reg)?;
                let prediction = Prediction::LooseEqual(AddResultPrediction {
                    kind: ResultKind::Boolean,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::LooseEqual(kind),
                    origin: CodeOrigin::new(offset),
                    children: vec![lhs_node, rhs_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_LESS | OP_LESSEQ | OP_GREATER | OP_GREATEREQ => {
                // Relational compare: dst, lhs, rhs — no profile operands.
                // CompareLess/CompareLessEq are NodeResultBoolean |
                // NodeMustGenerate: always boolean, always effectful (both
                // operands go through ToPrimitive, which can run user code),
                // so the graph keeps both children and never marks it pure.
                let relop = match id {
                    OP_LESS => RelOp::Less,
                    OP_LESSEQ => RelOp::LessEq,
                    OP_GREATER => RelOp::Greater,
                    _ => RelOp::GreaterEq,
                };
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(lhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(rhs) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let lhs_reg =
                    VirtualRegister::from_offset(lhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let rhs_reg =
                    VirtualRegister::from_offset(rhs).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let lhs_node = builder.get(offset, lhs_reg)?;
                let rhs_node = builder.get(offset, rhs_reg)?;
                let prediction = Prediction::Relational(AddResultPrediction {
                    kind: ResultKind::Boolean,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::Relational(relop),
                    origin: CodeOrigin::new(offset),
                    children: vec![lhs_node, rhs_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_TO_NUMBER => {
                // op_to_number schema: dst, operand, profileIndex.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Unsigned(_profile_index) = operands.next().ok_or_else(mismatch)?.value
                else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                // BlockView has no UnaryArithProfile table; never alias a
                // binary profile slot 0 onto op_to_number.
                let prediction = Prediction::ToNumber(super::tonumber::predict_to_number(
                    crate::baseline::ResultType::unknown(),
                    None,
                    super::NodeFlags::empty(),
                ));
                let dst_reg = match VirtualRegister::from_offset(dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                builder.push(Node {
                    kind: NodeKind::ToNumber,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_TYPEOF => {
                // op_typeof schema: dst, value — no profile operands. TypeOf is
                // NodeResultJS and never effectful for prediction purposes; its
                // result is always a string identifier (SpecStringIdent).
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(value) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let value_reg =
                    VirtualRegister::from_offset(value).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let value_node = builder.get(offset, value_reg)?;
                let prediction = Prediction::TypeOf(AddResultPrediction {
                    kind: ResultKind::String,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::STRING),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::TypeOf,
                    origin: CodeOrigin::new(offset),
                    children: vec![value_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_TO_NUMERIC => {
                // op_to_numeric schema: dst, operand, profileIndex.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Unsigned(_profile_index) = operands.next().ok_or_else(mismatch)?.value
                else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                // BlockView has no UnaryArithProfile table; never alias a
                // binary profile slot 0 onto op_to_numeric.
                let prediction = Prediction::ToNumeric(super::tonumeric::predict_to_numeric(
                    crate::baseline::ResultType::unknown(),
                    None,
                    super::NodeFlags::empty(),
                ));
                let dst_reg = match VirtualRegister::from_offset(dst) {
                    Some(reg @ (VirtualRegister::Local(_) | VirtualRegister::Argument(_))) => reg,
                    Some(VirtualRegister::Constant(_)) | None => return Err(mismatch()),
                };
                builder.push(Node {
                    kind: NodeKind::ToNumeric,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_TO_STRING => {
                // op_to_string schema: dst, operand — no profile operands.
                // ToString is NodeResultJS | NodeMustGenerate and its result
                // prediction is always SpecString (effectful: toString can
                // run user code, a Symbol operand throws).
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                let prediction = Prediction::ToString(AddResultPrediction {
                    kind: ResultKind::String,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::STRING),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::ToString,
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_TO_PRIMITIVE | OP_TO_PROPERTY_KEY => {
                // dst, src — no profile operands. Both lower ToPrimitive /
                // ToPropertyKey: NodeResultJS | NodeMustGenerate (effectful).
                let kind = if id == OP_TO_PRIMITIVE {
                    ConvKind::ToPrimitive
                } else {
                    ConvKind::ToPropertyKey
                };
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(src) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let src_reg =
                    VirtualRegister::from_offset(src).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let src_node = builder.get(offset, src_reg)?;
                // Conservative predictions per the pinned resultOf* helpers:
                // ToPrimitive of an object is SpecPrimitive (string|symbol|
                // number|misc|bigint); ToPropertyKey is SpecString|SpecSymbol.
                let result_bits = match kind {
                    ConvKind::ToPrimitive => {
                        SpeculatedType::STRING
                            | SpeculatedType::SYMBOL
                            | SpeculatedType::BYTECODE_NUMBER
                            | SpeculatedType::MISC
                            | SpeculatedType::HEAP_BIGINT
                    }
                    ConvKind::ToPropertyKey => SpeculatedType::STRING | SpeculatedType::SYMBOL,
                };
                let prediction = Prediction::ToPrimitive(AddResultPrediction {
                    kind: ResultKind::Value,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(result_bits),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::ToPrimitive(kind),
                    origin: CodeOrigin::new(offset),
                    children: vec![src_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_IS_EMPTY | OP_IS_CALLABLE => {
                // dst, operand — no profile operands. IsEmpty / IsCallable are
                // NodeResultBoolean: pure predicates on the operand, so the
                // prediction is always SpecBoolean.
                let pred = if id == OP_IS_EMPTY {
                    IsPred::IsEmpty
                } else {
                    IsPred::IsCallable
                };
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(operand) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let operand_reg =
                    VirtualRegister::from_offset(operand).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let operand_node = builder.get(offset, operand_reg)?;
                let prediction = Prediction::Pred(AddResultPrediction {
                    kind: ResultKind::Boolean,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::Pred(pred),
                    origin: CodeOrigin::new(offset),
                    children: vec![operand_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_TO_PROPERTY_KEY_OR_NUMBER => {
                // dst, src — no profile operands. ToPropertyKeyOrNumber is
                // NodeResultJS | NodeMustGenerate; result prediction per the
                // pinned resultOfToPropertyKeyOrNumber: full number | string |
                // symbol.
                let mut operands = inst.operands();
                let mismatch = || GraphError::SchemaMismatch {
                    offset,
                    opcode: inst.opcode(),
                };
                let Value::Register(dst) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                let Value::Register(src) = operands.next().ok_or_else(mismatch)?.value else {
                    return Err(mismatch());
                };
                if operands.next().is_some() {
                    return Err(mismatch());
                }
                let src_reg =
                    VirtualRegister::from_offset(src).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let src_node = builder.get(offset, src_reg)?;
                let prediction = Prediction::ToPropKeyOrNumber(AddResultPrediction {
                    kind: ResultKind::Value,
                    arith_mode: ArithMode::NotSet,
                    result: SpeculatedType::from_bits(
                        SpeculatedType::FULL_NUMBER
                            | SpeculatedType::STRING
                            | SpeculatedType::SYMBOL,
                    ),
                    flags: super::NodeFlags::empty(),
                    operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
                });
                let dst_reg = VirtualRegister::from_offset(dst).ok_or_else(mismatch)?;
                builder.push(Node {
                    kind: NodeKind::ToPropKeyOrNumber,
                    origin: CodeOrigin::new(offset),
                    children: vec![src_node],
                    def: Some(dst_reg),
                    prediction: Some(prediction),
                });
            }
            OP_RET => {
                let mut operands = inst.operands();
                let Value::Register(value) = operands
                    .next()
                    .ok_or(GraphError::SchemaMismatch {
                        offset,
                        opcode: inst.opcode(),
                    })?
                    .value
                else {
                    return Err(GraphError::SchemaMismatch {
                        offset,
                        opcode: inst.opcode(),
                    });
                };
                if operands.next().is_some() {
                    return Err(GraphError::SchemaMismatch {
                        offset,
                        opcode: inst.opcode(),
                    });
                }
                let value_reg =
                    VirtualRegister::from_offset(value).ok_or(GraphError::UndefinedRegister {
                        offset,
                        register: VirtualRegister::Local(u32::MAX),
                    })?;
                let value_node = builder.get(offset, value_reg)?;
                return_node = Some(builder.push(Node {
                    kind: NodeKind::Return,
                    origin: CodeOrigin::new(offset),
                    children: vec![value_node],
                    def: None,
                    prediction: None,
                }));
                // `op_ret` is a terminal (`LAST_OPCODE`): the graph ends at
                // the first `op_ret`, exactly as the parser stops parsing
                // the block there.
                return Ok(finish(builder, return_node.unwrap()));
            }
            _ => {
                return Err(GraphError::UnsupportedOpcode {
                    offset,
                    opcode: inst.opcode(),
                });
            }
        }
    }
    match return_node {
        Some(idx) => Ok(finish(builder, idx)),
        None => Err(GraphError::MissingReturn),
    }
}

/// Assemble the graph from the builder once the terminal was reached.
fn finish(builder: Builder<'_>, return_node: usize) -> DfgGraph {
    DfgGraph {
        nodes: builder.nodes,
        definitions: builder.values,
        constants: builder.constant_nodes,
        return_node,
        num_locals: builder.num_locals,
        num_parameters: builder.num_parameters,
    }
}

/// Convenience: build the graph for a compiled script's entry block.
pub fn build_script_graph(script: &crate::compiler::Script) -> Result<DfgGraph, GraphError> {
    build_graph(&script.entry_block())
}

/// Convenience: build the graph for the function block at `index`.
pub fn build_function_graph(
    script: &crate::compiler::Script,
    index: usize,
) -> Result<DfgGraph, GraphError> {
    let block = script
        .function_block(index)
        .ok_or(GraphError::MissingReturn)?;
    build_graph(&block)
}

// Keep the constant register base referenced from this module so the graph
// code documents the encoding it relies on.
const _: () = {
    assert!(FIRST_CONSTANT_REGISTER == 0x4000_0000);
};
