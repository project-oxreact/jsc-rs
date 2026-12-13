// SPDX-License-Identifier: BSD-3-Clause
//! Lower allocated Air to AArch64 bytes.
//!
//! A [`Procedure`] names the Air operations this backend supports and the
//! temporaries each one mentions. It builds the [`Code`] the shared allocator
//! consumes, so allocation and lowering see the same liveness. After
//! allocation, [`allocate`] also runs the shared spill rewrite; [`lower`] then
//! emits the frame, the per-instruction fills and spills, and the operation
//! itself. A spill slot is addressed through `sp`, a spilled operand uses the
//! scratch register the rewrite chose, and each return expands the frame
//! epilogue.
//!
//! This is a bounded subset: an operation, width, offset, shuffle or control
//! shape outside it is refused instead of being guessed.

use std::collections::{BTreeMap, BTreeSet};

use super::call::{ArgPlace, CallArg, CallError, CallOp, CallResult, CallValue, lower_call};
use super::edge::{EdgeError, EdgeMove, EdgePlan, plan_edge_moves};
use super::encoding::{
    Assembler, Condition, EncodeError, add_imm, add_reg, and_reg, asr_imm, br, cmp_imm, cmp_reg,
    csel, eor_reg, fabs_double, fabs_single, fadd_double, fadd_single, fcmp_double, fcmp_single,
    fcsel_double, fcsel_single, fcvtzs_gpr, fcvtzs_single, fdiv_double, fdiv_single, fmov_double,
    fmov_double_from_gpr, fmov_gpr_from_double, fmov_gpr_from_single, fmov_single,
    fmov_single_from_gpr, fmul_double, fmul_single, fneg_double, fneg_single, fsqrt_double,
    fsqrt_single, fsub_double, fsub_single, ldr_double, ldr_gpr, ldr_signed, ldr_single, ldur_gpr,
    lsl_imm, lsr_imm, mov_imm, mov_reg, mul_reg, mvn_reg, neg_reg, orr_reg, scvtf_double,
    scvtf_single, sdiv_reg, str_double, str_gpr, str_single, stur_gpr, sub_imm, sub_reg, sxtw,
    udiv_reg, uxtw,
};
use super::frame::{FrameError, FramePlan, plan_frame_with_areas};
use super::registers::{
    CALLER_SAVED_FP, CALLER_SAVED_GPR, is_allocatable_fp, is_allocatable_gpr, is_callee_saved_fp,
    is_callee_saved_gpr,
};
use crate::air::{
    AllocateError, AllocateOptions, Allocation, Bank, Block, Code, Inst, Mention,
    Options as LivenessOptions, RewriteError, Role, ShuffleLoc, ShuffleStep, SpillMoves,
    SpillRewrite, Tmp, analyze,
};

/// One block of Air operations and its control-flow successors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirBlock {
    pub insts: Vec<AirInst>,
    pub successors: Vec<u32>,
    /// Parallel moves for each successor, in successor order.
    pub edge_moves: Vec<Vec<EdgeMove>>,
}

impl AirBlock {
    pub fn new(
        insts: impl IntoIterator<Item = Op>,
        successors: impl IntoIterator<Item = u32>,
    ) -> Self {
        let successors: Vec<u32> = successors.into_iter().collect();
        let edge_moves = vec![Vec::new(); successors.len()];
        Self {
            insts: insts.into_iter().map(AirInst::new).collect(),
            successors,
            edge_moves,
        }
    }

    /// A block whose successors each carry a parallel edge move list.
    pub fn with_edges(
        insts: impl IntoIterator<Item = Op>,
        edges: impl IntoIterator<Item = (u32, Vec<EdgeMove>)>,
    ) -> Self {
        let edges: Vec<(u32, Vec<EdgeMove>)> = edges.into_iter().collect();
        Self {
            insts: insts.into_iter().map(AirInst::new).collect(),
            successors: edges.iter().map(|(target, _)| *target).collect(),
            edge_moves: edges.into_iter().map(|(_, moves)| moves).collect(),
        }
    }
}

/// One Air operation and the mentions derived from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirInst {
    pub op: Op,
    pub mentions: Vec<Mention>,
    pub coalescable_move: bool,
}

impl AirInst {
    #[must_use]
    pub fn new(op: Op) -> Self {
        let (mentions, coalescable_move) = op.mentions();
        Self {
            op,
            mentions,
            coalescable_move,
        }
    }

    fn to_inst(&self) -> Inst {
        Inst {
            mentions: self.mentions.clone(),
            early_clobbers: Vec::new(),
            late_clobbers: Vec::new(),
            coalescable_move: self.coalescable_move,
        }
    }
}

/// One emitted jump table: entry targets as block ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JumpTable {
    pub entries: Vec<u32>,
}

/// A jump table in the emitted word stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkedJumpTable {
    pub base_word: usize,
    /// `(entry word, target block)`.
    pub entries: Vec<(usize, u32)>,
}

/// An `adr` instruction that names a jump table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdrRecord {
    pub word: usize,
    pub table: u32,
}

/// A whole procedure in the supported Air subset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Procedure {
    pub blocks: Vec<AirBlock>,
    pub tables: Vec<JumpTable>,
}

impl Procedure {
    pub fn new(blocks: impl IntoIterator<Item = AirBlock>) -> Self {
        Self {
            blocks: blocks.into_iter().collect(),
            tables: Vec::new(),
        }
    }

    /// The shared [`Code`] view used by allocation and liveness.
    #[must_use]
    pub fn code(&self) -> Code {
        Code::new(self.blocks.iter().map(|block| {
            Block::new(
                block.insts.iter().map(AirInst::to_inst),
                block.successors.iter().copied(),
            )
        }))
    }

    /// Widths for every mentioned temporary, split by bank.
    #[must_use]
    pub fn widths(&self) -> (BTreeMap<Tmp, u32>, BTreeMap<Tmp, u32>) {
        let mut gp = BTreeMap::new();
        let mut fp = BTreeMap::new();
        for block in &self.blocks {
            for inst in &block.insts {
                for (tmp, width) in inst.op.widths() {
                    note_width(&mut gp, &mut fp, tmp, width);
                }
            }
            for moves in &block.edge_moves {
                for edge in moves {
                    note_width(&mut gp, &mut fp, edge.src, edge.width);
                    note_width(&mut gp, &mut fp, edge.dst, edge.width);
                }
            }
        }
        (gp, fp)
    }

    /// Default allocation budgets for the two banks.
    #[must_use]
    pub fn allocate_options(&self) -> AllocateOptions {
        super::allocate::options(self)
    }

    /// Allocate the procedure and schedule its spill moves.
    pub fn allocate(&self) -> Result<Allocated, LowerError> {
        super::allocate::allocate_procedure(self)
    }

    /// Whether any operation is an integrated call.
    #[must_use]
    pub fn has_calls(&self) -> bool {
        self.blocks.iter().any(|block| {
            block
                .insts
                .iter()
                .any(|inst| matches!(inst.op, Op::Call { .. }))
        })
    }

    /// The largest outgoing call-argument area any call needs.
    #[must_use]
    pub fn call_stack_bytes(&self) -> u32 {
        let mut bytes = 0u32;
        for block in &self.blocks {
            for inst in &block.insts {
                if let Op::Call { call } = inst.op {
                    bytes = bytes.max(call.stack_bytes());
                }
            }
        }
        bytes
    }

    /// Number of reserved parallel-move scratch slots this procedure needs.
    #[must_use]
    pub fn scratch_slots(&self) -> u32 {
        let mut slots = 0u32;
        for block in &self.blocks {
            for inst in &block.insts {
                let slot = match inst.op {
                    Op::ScratchStore { slot, .. } | Op::ScratchLoad { slot, .. } => {
                        u32::from(slot) + 1
                    }
                    _ => 0,
                };
                slots = slots.max(slot);
            }
        }
        slots
    }

    /// Every physical register a call operation clobbers.
    #[must_use]
    pub fn clobbers(&self) -> Vec<Tmp> {
        let mut clobbers = BTreeSet::new();
        for block in &self.blocks {
            for inst in &block.insts {
                let (_, late) = inst.op.clobbers();
                clobbers.extend(late);
            }
        }
        clobbers.into_iter().collect()
    }
}

fn note_width(gp: &mut BTreeMap<Tmp, u32>, fp: &mut BTreeMap<Tmp, u32>, tmp: Tmp, width: u32) {
    let map = match tmp.bank {
        Bank::Gp => gp,
        Bank::Fp => fp,
    };
    let entry = map.entry(tmp).or_insert(0);
    *entry = (*entry).max(width);
}

/// Allocation and spill rewrite for one procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocated {
    pub options: AllocateOptions,
    pub allocation: Allocation,
    pub rewrite: SpillRewrite,
}

/// Why lowering stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LowerError {
    Allocate(AllocateError),
    Rewrite(RewriteError),
    Frame(FrameError),
    Encode(EncodeError),
    /// A block branch names a block that does not exist.
    Block(u32),
    /// A return is not the last operation in its block.
    RetNotLast {
        block: u32,
    },
    /// A block with no successor does not return.
    MissingReturn {
        block: u32,
    },
    /// The rewrite used a move shape this backend does not lower.
    UnsupportedMove,
    /// A physical register is outside the file for its bank.
    Register {
        bank: Bank,
        register: u32,
    },
    /// The operation is not in the supported subset.
    Unsupported(&'static str),
    /// A mention had no operand register after the rewrite.
    MissingOperand(Tmp),
    /// An edge move could not be resolved.
    Edge(EdgeError),
    /// An integrated call sequence could not be placed.
    Call(CallError),
    /// A value live across a call was left in a caller-saved register.
    CallClobber {
        tmp: Tmp,
        register: u32,
    },
    /// Liveness could not be solved for the edge planning.
    Liveness(crate::air::Error),
    /// An edge move is attached to a control shape this backend does not
    /// lower yet.
    EdgeShape {
        block: u32,
    },
    /// The emitted code does not fit a 32-bit byte offset.
    CodeSize,
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Allocate(error) => write!(f, "{error}"),
            Self::Rewrite(error) => write!(f, "{error}"),
            Self::Frame(error) => write!(f, "{error}"),
            Self::Encode(error) => write!(f, "{error}"),
            Self::Block(block) => write!(f, "block {block} does not exist"),
            Self::RetNotLast { block } => write!(f, "block {block} returns before its end"),
            Self::MissingReturn { block } => write!(f, "block {block} has no return"),
            Self::UnsupportedMove => write!(f, "spill move shape is not supported"),
            Self::Register { bank, register } => {
                write!(f, "register {register} is outside the {bank:?} file")
            }
            Self::Unsupported(what) => write!(f, "{what} is not supported"),
            Self::MissingOperand(tmp) => write!(f, "no operand register for {tmp}"),
            Self::Edge(error) => write!(f, "{error}"),
            Self::Call(error) => write!(f, "{error}"),
            Self::CallClobber { tmp, register } => {
                write!(
                    f,
                    "{tmp} is live across a call in caller-saved register {register}"
                )
            }
            Self::Liveness(error) => write!(f, "{error}"),
            Self::EdgeShape { block } => {
                write!(
                    f,
                    "block {block} has an edge move shape this backend cannot lower"
                )
            }
            Self::CodeSize => write!(f, "emitted code exceeds the 32-bit offset range"),
        }
    }
}

impl std::error::Error for LowerError {}

impl From<EncodeError> for LowerError {
    fn from(error: EncodeError) -> Self {
        Self::Encode(error)
    }
}

impl From<EdgeError> for LowerError {
    fn from(error: EdgeError) -> Self {
        Self::Edge(error)
    }
}

impl From<CallError> for LowerError {
    fn from(error: CallError) -> Self {
        Self::Call(error)
    }
}

/// Compact size and spill metrics for one lowered procedure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoweringMetrics {
    pub words: usize,
    pub spills: usize,
    pub saves: usize,
    pub call_stack_bytes: u32,
    pub scratch_bytes: u32,
}

/// The emitted procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lowering {
    pub bytes: Vec<u8>,
    pub frame: FramePlan,
    /// Byte offset of each block label in `bytes`.
    pub block_offsets: Vec<u32>,
    pub tables: Vec<LinkedJumpTable>,
    pub adrs: Vec<AdrRecord>,
    pub metrics: LoweringMetrics,
}

impl Lowering {
    /// The byte offset of `block`, when it exists.
    #[must_use]
    pub fn block_offset(&self, block: u32) -> Option<u32> {
        self.block_offsets.get(block as usize).copied()
    }

    /// Run the linked layout, branch relaxation and metadata remap.
    pub fn link(&self) -> Result<super::link::Linked, super::link::LinkError> {
        super::link::link(super::link::LinkInput::from_lowering(self))
    }

    /// Reorder blocks for fallthrough, then link.
    pub fn link_layout(&self) -> Result<super::link::Linked, super::link::LinkError> {
        super::link::link_layout(super::link::LinkInput::from_lowering(self))
    }
}

/// A bounded operation set for the first ARM64 lowering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
// Keep bounded operands inline so a decoded operation stays Copy.
#[allow(clippy::large_enum_variant)]
pub enum Op {
    Add {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    Sub {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    And {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    Orr {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    Eor {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    Lsl {
        dst: Tmp,
        source: Tmp,
        shift: u32,
        width: u32,
    },
    Lsr {
        dst: Tmp,
        source: Tmp,
        shift: u32,
        width: u32,
    },
    Asr {
        dst: Tmp,
        source: Tmp,
        shift: u32,
        width: u32,
    },
    Move {
        dst: Tmp,
        source: Tmp,
        width: u32,
    },
    MoveImm {
        dst: Tmp,
        value: i64,
        width: u32,
    },
    Cmp {
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    Branch {
        target: u32,
    },
    BranchCond {
        condition: Condition,
        target: u32,
    },
    BranchZero {
        value: Tmp,
        width: u32,
        non_zero: bool,
        target: u32,
    },
    Load {
        dst: Tmp,
        base: Tmp,
        offset: i32,
        width: u32,
    },
    Store {
        source: Tmp,
        base: Tmp,
        offset: i32,
        width: u32,
    },
    LoadDouble {
        dst: Tmp,
        base: Tmp,
        offset: i32,
    },
    StoreDouble {
        source: Tmp,
        base: Tmp,
        offset: i32,
    },
    FAdd {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FSub {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FMul {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FDiv {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FMove {
        dst: Tmp,
        source: Tmp,
    },
    FMoveFromGpr {
        dst: Tmp,
        source: Tmp,
    },
    FMoveToGpr {
        dst: Tmp,
        source: Tmp,
    },
    FAdd32 {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FSub32 {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FMul32 {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FDiv32 {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
    },
    FNeg32 {
        dst: Tmp,
        source: Tmp,
    },
    FAbs32 {
        dst: Tmp,
        source: Tmp,
    },
    FSqrt32 {
        dst: Tmp,
        source: Tmp,
    },
    FCmp32 {
        left: Tmp,
        right: Tmp,
    },
    FMove32 {
        dst: Tmp,
        source: Tmp,
    },
    FMoveFromGpr32 {
        dst: Tmp,
        source: Tmp,
    },
    FMoveToGpr32 {
        dst: Tmp,
        source: Tmp,
    },
    Scvtf32 {
        dst: Tmp,
        source: Tmp,
        width: u32,
    },
    Fcvtzs32 {
        dst: Tmp,
        source: Tmp,
        width: u32,
    },
    LoadSingle {
        dst: Tmp,
        base: Tmp,
        offset: i32,
    },
    StoreSingle {
        source: Tmp,
        base: Tmp,
        offset: i32,
    },
    FCsel {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        condition: Condition,
    },
    FCsel32 {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        condition: Condition,
    },
    Mul {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    SDiv {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    UDiv {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        width: u32,
    },
    Neg {
        dst: Tmp,
        source: Tmp,
        width: u32,
    },
    Not {
        dst: Tmp,
        source: Tmp,
        width: u32,
    },
    Sxtw {
        dst: Tmp,
        source: Tmp,
    },
    Uxtw {
        dst: Tmp,
        source: Tmp,
    },
    Csel {
        dst: Tmp,
        left: Tmp,
        right: Tmp,
        condition: Condition,
        width: u32,
    },
    AddImm {
        dst: Tmp,
        source: Tmp,
        value: i64,
        width: u32,
    },
    SubImm {
        dst: Tmp,
        source: Tmp,
        value: i64,
        width: u32,
    },
    CmpImm {
        left: Tmp,
        value: i64,
        width: u32,
    },
    FCmp {
        left: Tmp,
        right: Tmp,
    },
    FNeg {
        dst: Tmp,
        source: Tmp,
    },
    FAbs {
        dst: Tmp,
        source: Tmp,
    },
    FSqrt {
        dst: Tmp,
        source: Tmp,
    },
    Scvtf {
        dst: Tmp,
        source: Tmp,
        width: u32,
    },
    Fcvtzs {
        dst: Tmp,
        source: Tmp,
        width: u32,
    },
    LoadSigned {
        dst: Tmp,
        base: Tmp,
        offset: i32,
        width: u32,
        source_width: u32,
    },
    LoadUnscaled {
        dst: Tmp,
        base: Tmp,
        offset: i32,
        width: u32,
    },
    StoreUnscaled {
        source: Tmp,
        base: Tmp,
        offset: i32,
        width: u32,
    },
    AdrTable {
        dst: Tmp,
        table: u32,
    },
    Br {
        source: Tmp,
    },
    ScratchStore {
        slot: u8,
        value: Tmp,
        width: u32,
    },
    ScratchLoad {
        slot: u8,
        dst: Tmp,
        width: u32,
    },
    Call {
        call: CallOp,
    },
    Ret,
    Pad,
}

impl Op {
    fn mentions(self) -> (Vec<Mention>, bool) {
        use Role::*;
        let list = |items: &[(Tmp, Role)]| {
            items
                .iter()
                .copied()
                .map(|(tmp, role)| Mention::new(tmp, role))
                .collect()
        };
        match self {
            Self::Add {
                dst, left, right, ..
            }
            | Self::Sub {
                dst, left, right, ..
            }
            | Self::And {
                dst, left, right, ..
            }
            | Self::Orr {
                dst, left, right, ..
            }
            | Self::Eor {
                dst, left, right, ..
            } => (list(&[(left, Use), (right, Use), (dst, Def)]), false),
            Self::Lsl { dst, source, .. }
            | Self::Lsr { dst, source, .. }
            | Self::Asr { dst, source, .. } => (list(&[(source, Use), (dst, Def)]), false),
            Self::Move { dst, source, width } => {
                let role = if width == 4 { ZDef } else { Def };
                (list(&[(source, Use), (dst, role)]), true)
            }
            Self::MoveImm { dst, .. } => (list(&[(dst, Def)]), false),
            Self::Cmp { left, right, .. } => (list(&[(left, Use), (right, Use)]), false),
            Self::Branch { .. } | Self::BranchCond { .. } | Self::Ret | Self::Pad => {
                (Vec::new(), false)
            }
            Self::BranchZero { value, .. } => (list(&[(value, Use)]), false),
            Self::Load { dst, base, .. } => (list(&[(base, Use), (dst, Def)]), false),
            Self::Store { source, base, .. } => (list(&[(base, Use), (source, Use)]), false),
            Self::LoadDouble { dst, base, .. } => (list(&[(base, Use), (dst, Def)]), false),
            Self::StoreDouble { source, base, .. } => (list(&[(base, Use), (source, Use)]), false),
            Self::FAdd { dst, left, right }
            | Self::FSub { dst, left, right }
            | Self::FMul { dst, left, right }
            | Self::FDiv { dst, left, right } => {
                (list(&[(left, Use), (right, Use), (dst, Def)]), false)
            }
            Self::FMove { dst, source } => (list(&[(source, Use), (dst, Def)]), true),
            Self::FMoveFromGpr { dst, source }
            | Self::FMoveToGpr { dst, source }
            | Self::Neg { dst, source, .. }
            | Self::Not { dst, source, .. }
            | Self::Sxtw { dst, source }
            | Self::Uxtw { dst, source }
            | Self::AddImm { dst, source, .. }
            | Self::SubImm { dst, source, .. }
            | Self::FNeg { dst, source }
            | Self::FAbs { dst, source }
            | Self::FSqrt { dst, source }
            | Self::Scvtf { dst, source, .. }
            | Self::Fcvtzs { dst, source, .. } => (list(&[(source, Use), (dst, Def)]), false),
            Self::FAdd32 { dst, left, right }
            | Self::FSub32 { dst, left, right }
            | Self::FMul32 { dst, left, right }
            | Self::FDiv32 { dst, left, right } => {
                (list(&[(left, Use), (right, Use), (dst, Def)]), false)
            }
            Self::FNeg32 { dst, source }
            | Self::FAbs32 { dst, source }
            | Self::FSqrt32 { dst, source }
            | Self::FMove32 { dst, source }
            | Self::FMoveFromGpr32 { dst, source }
            | Self::FMoveToGpr32 { dst, source }
            | Self::Scvtf32 { dst, source, .. }
            | Self::Fcvtzs32 { dst, source, .. } => (list(&[(source, Use), (dst, Def)]), false),
            Self::FCmp32 { left, right } => (list(&[(left, Use), (right, Use)]), false),
            Self::LoadSingle { dst, base, .. } => (list(&[(base, Use), (dst, Def)]), false),
            Self::StoreSingle { source, base, .. } => (list(&[(base, Use), (source, Use)]), false),
            Self::FCsel {
                dst, left, right, ..
            }
            | Self::FCsel32 {
                dst, left, right, ..
            } => (list(&[(left, Use), (right, Use), (dst, Def)]), false),
            Self::Mul {
                dst, left, right, ..
            }
            | Self::SDiv {
                dst, left, right, ..
            }
            | Self::UDiv {
                dst, left, right, ..
            }
            | Self::Csel {
                dst, left, right, ..
            } => (list(&[(left, Use), (right, Use), (dst, Def)]), false),
            Self::CmpImm { left, .. } => (list(&[(left, Use)]), false),
            Self::FCmp { left, right } => (list(&[(left, Use), (right, Use)]), false),
            Self::LoadSigned { dst, base, .. } | Self::LoadUnscaled { dst, base, .. } => {
                (list(&[(base, Use), (dst, Def)]), false)
            }
            Self::StoreUnscaled { source, base, .. } => {
                (list(&[(base, Use), (source, Use)]), false)
            }
            Self::AdrTable { dst, .. } => (list(&[(dst, Def)]), false),
            Self::Br { source } => (list(&[(source, Use)]), false),
            Self::ScratchStore { value, .. } => (list(&[(value, Use)]), false),
            Self::ScratchLoad { dst, .. } => (list(&[(dst, Def)]), false),
            Self::Call { call } => {
                let mut items = vec![Mention::new(call.callee, Use)];
                for arg in call.args.iter().flatten() {
                    match arg.value {
                        CallValue::Gp(tmp) | CallValue::Fp(tmp) => {
                            items.push(Mention::new(tmp, Use));
                        }
                        CallValue::Imm(_) => {}
                    }
                }
                match call.result {
                    CallResult::None => {}
                    CallResult::Gp { dst, .. } | CallResult::Fp { dst, .. } => {
                        items.push(Mention::new(dst, Def));
                    }
                    CallResult::Both { gp_dst, fp_dst, .. } => {
                        items.push(Mention::new(gp_dst, Def));
                        items.push(Mention::new(fp_dst, Def));
                    }
                }
                (items, false)
            }
        }
    }

    fn clobbers(self) -> (Vec<Tmp>, Vec<Tmp>) {
        match self {
            Self::Call { call } => (Vec::new(), call.late_clobbers()),
            _ => (Vec::new(), Vec::new()),
        }
    }

    fn widths(self) -> Vec<(Tmp, u32)> {
        match self {
            Self::Add {
                dst,
                left,
                right,
                width,
            }
            | Self::Sub {
                dst,
                left,
                right,
                width,
            }
            | Self::And {
                dst,
                left,
                right,
                width,
            }
            | Self::Orr {
                dst,
                left,
                right,
                width,
            }
            | Self::Eor {
                dst,
                left,
                right,
                width,
            } => {
                vec![(dst, width), (left, width), (right, width)]
            }
            Self::Lsl {
                dst, source, width, ..
            }
            | Self::Lsr {
                dst, source, width, ..
            }
            | Self::Asr {
                dst, source, width, ..
            } => vec![(dst, width), (source, width)],
            Self::Move { dst, source, width } => vec![(dst, width), (source, width)],
            Self::MoveImm { dst, width, .. } => vec![(dst, width)],
            Self::Cmp { left, right, width } => vec![(left, width), (right, width)],
            Self::Branch { .. } | Self::BranchCond { .. } | Self::Ret | Self::Pad => Vec::new(),
            Self::BranchZero { value, width, .. } => vec![(value, width)],
            Self::Load {
                dst, base, width, ..
            } => vec![(dst, width), (base, 8)],
            Self::Store {
                source,
                base,
                width,
                ..
            } => vec![(source, width), (base, 8)],
            Self::LoadDouble { dst, base, .. } => vec![(dst, 8), (base, 8)],
            Self::StoreDouble { source, base, .. } => vec![(source, 8), (base, 8)],
            Self::FAdd { dst, left, right }
            | Self::FSub { dst, left, right }
            | Self::FMul { dst, left, right }
            | Self::FDiv { dst, left, right } => vec![(dst, 8), (left, 8), (right, 8)],
            Self::FMove { dst, source } => vec![(dst, 8), (source, 8)],
            Self::FMoveFromGpr { dst, source } => vec![(dst, 8), (source, 8)],
            Self::FMoveToGpr { dst, source } => vec![(dst, 8), (source, 8)],
            Self::Mul {
                dst,
                left,
                right,
                width,
            }
            | Self::SDiv {
                dst,
                left,
                right,
                width,
            }
            | Self::UDiv {
                dst,
                left,
                right,
                width,
            }
            | Self::Csel {
                dst,
                left,
                right,
                width,
                ..
            } => vec![(dst, width), (left, width), (right, width)],
            Self::Neg { dst, source, width }
            | Self::Not { dst, source, width }
            | Self::AddImm {
                dst, source, width, ..
            }
            | Self::SubImm {
                dst, source, width, ..
            } => vec![(dst, width), (source, width)],
            Self::Sxtw { dst, source } | Self::Uxtw { dst, source } => {
                vec![(dst, 8), (source, 4)]
            }
            Self::CmpImm { left, width, .. } => vec![(left, width)],
            Self::FCmp { left, right } => vec![(left, 8), (right, 8)],
            Self::FNeg { dst, source }
            | Self::FAbs { dst, source }
            | Self::FSqrt { dst, source } => vec![(dst, 8), (source, 8)],
            Self::Scvtf { dst, source, width } => vec![(dst, 8), (source, width)],
            Self::Fcvtzs { dst, source, width } => vec![(dst, width), (source, 8)],
            Self::LoadSigned {
                dst, base, width, ..
            }
            | Self::LoadUnscaled {
                dst, base, width, ..
            } => vec![(dst, width), (base, 8)],
            Self::StoreUnscaled {
                source,
                base,
                width,
                ..
            } => {
                vec![(source, width), (base, 8)]
            }
            Self::FAdd32 { dst, left, right }
            | Self::FSub32 { dst, left, right }
            | Self::FMul32 { dst, left, right }
            | Self::FDiv32 { dst, left, right } => vec![(dst, 4), (left, 4), (right, 4)],
            Self::FNeg32 { dst, source }
            | Self::FAbs32 { dst, source }
            | Self::FSqrt32 { dst, source }
            | Self::FMove32 { dst, source } => vec![(dst, 4), (source, 4)],
            Self::FMoveFromGpr32 { dst, source } | Self::FMoveToGpr32 { dst, source } => {
                vec![(dst, 4), (source, 4)]
            }
            Self::Scvtf32 { dst, source, width } => vec![(dst, 4), (source, width)],
            Self::Fcvtzs32 { dst, source, width } => vec![(dst, width), (source, 4)],
            Self::FCmp32 { left, right } => vec![(left, 4), (right, 4)],
            Self::LoadSingle { dst, base, .. } => vec![(dst, 4), (base, 8)],
            Self::StoreSingle { source, base, .. } => vec![(source, 4), (base, 8)],
            Self::FCsel {
                dst, left, right, ..
            } => vec![(dst, 8), (left, 8), (right, 8)],
            Self::FCsel32 {
                dst, left, right, ..
            } => vec![(dst, 4), (left, 4), (right, 4)],
            Self::AdrTable { dst, .. } => vec![(dst, 8)],
            Self::Br { source } => vec![(source, 8)],
            Self::ScratchStore { value, width, .. } => vec![(value, width)],
            Self::ScratchLoad { dst, width, .. } => vec![(dst, width)],
            Self::Call { call } => {
                let mut widths = vec![(call.callee, 8)];
                for arg in call.args.iter().flatten() {
                    if let CallValue::Gp(tmp) | CallValue::Fp(tmp) = arg.value {
                        widths.push((tmp, 8));
                    }
                }
                match call.result {
                    CallResult::None => {}
                    CallResult::Gp { dst, .. } | CallResult::Fp { dst, .. } => {
                        widths.push((dst, 8));
                    }
                    CallResult::Both { gp_dst, fp_dst, .. } => {
                        widths.push((gp_dst, 8));
                        widths.push((fp_dst, 8));
                    }
                }
                widths
            }
        }
    }
}

/// Lower an allocated procedure to bytes.
pub fn lower(procedure: &Procedure, allocated: &Allocated) -> Result<Lowering, LowerError> {
    let code = procedure.code();
    let liveness = analyze(
        &code,
        LivenessOptions {
            bank: None,
            minimum_temperature: allocated.options.minimum_temperature,
            storage: allocated.options.storage,
        },
    )
    .map_err(LowerError::Liveness)?;
    validate_call_clobbers(procedure, allocated, &liveness)?;
    let edge_plans = plan_edges(procedure, allocated, &liveness)?;

    let mut gp_saves = BTreeSet::new();
    let mut fp_saves = BTreeSet::new();
    collect_saves(allocated, &mut gp_saves, &mut fp_saves)?;
    for plan in edge_plans.iter().flatten() {
        for tmp in plan.registers() {
            match tmp.bank {
                Bank::Gp if is_callee_saved_gpr(tmp.index) => {
                    gp_saves.insert(tmp.index);
                }
                Bank::Fp if is_callee_saved_fp(tmp.index) => {
                    fp_saves.insert(tmp.index);
                }
                _ => {}
            }
        }
    }
    let gp: Vec<u32> = gp_saves.into_iter().collect();
    let fp: Vec<u32> = fp_saves.into_iter().collect();
    let call_area = procedure.call_stack_bytes();
    let scratch_area = procedure.scratch_slots().saturating_mul(16);
    let frame = plan_frame_with_areas(
        allocated.allocation.frame_size,
        &gp,
        &fp,
        call_area,
        scratch_area,
    )
    .map_err(LowerError::Frame)?;

    let mut asm = Assembler::new();
    for word in &frame.prologue {
        asm.emit(*word);
    }
    let labels: Vec<usize> = procedure.blocks.iter().map(|_| asm.label()).collect();
    let table_labels: Vec<usize> = procedure.tables.iter().map(|_| asm.label()).collect();

    let mut block_offsets = Vec::with_capacity(procedure.blocks.len());
    let mut adrs = Vec::new();
    let mut rewrite = allocated.rewrite.insts.iter();
    for (block_index, block) in procedure.blocks.iter().enumerate() {
        let offset = u32::try_from(asm.position() * 4).map_err(|_| LowerError::CodeSize)?;
        block_offsets.push(offset);
        asm.bind(labels[block_index])?;
        if block.insts.len() > 1 {
            for inst in &block.insts[..block.insts.len() - 1] {
                if inst.op == Op::Ret {
                    return Err(LowerError::RetNotLast {
                        block: block_index as u32,
                    });
                }
            }
        }
        let edge = edge_plans[block_index].as_ref();
        let branch_last = matches!(
            block.insts.last().map(|inst| inst.op),
            Some(Op::Branch { .. })
        );
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let spill = rewrite.next().ok_or(LowerError::UnsupportedMove)?;
            debug_assert_eq!(spill.block, block_index as u32);
            debug_assert_eq!(spill.inst, inst_index as u32);
            if let Some(plan) = edge
                && branch_last
                && inst_index + 1 == block.insts.len()
            {
                emit_edge(&mut asm, plan, &frame)?;
            }
            emit_moves(&mut asm, &spill.fills, &frame)?;
            emit_inst(
                &mut asm,
                inst,
                spill,
                &labels,
                &table_labels,
                &mut adrs,
                &frame,
            )?;
            emit_moves(&mut asm, &spill.spills, &frame)?;
        }
        if let Some(plan) = edge
            && !branch_last
        {
            emit_edge(&mut asm, plan, &frame)?;
            let successor = block.successors[0];
            if successor as usize != block_index + 1 {
                asm.branch(labels[successor as usize])?;
            }
        }
        let last = block.insts.last().map(|inst| inst.op);
        let terminal = matches!(last, Some(Op::Ret) | Some(Op::Br { .. }));
        if !terminal && block.successors.is_empty() {
            return Err(LowerError::MissingReturn {
                block: block_index as u32,
            });
        }
    }
    if rewrite.next().is_some() {
        return Err(LowerError::UnsupportedMove);
    }
    let mut tables = Vec::with_capacity(procedure.tables.len());
    for (table, label) in procedure.tables.iter().zip(&table_labels) {
        asm.bind(*label)?;
        let base_word = asm.position();
        let mut entries = Vec::with_capacity(table.entries.len());
        for &target in &table.entries {
            let entry_word = asm.position();
            asm.table_offset(labels[target as usize], *label);
            entries.push((entry_word, target));
        }
        tables.push(LinkedJumpTable { base_word, entries });
    }
    let bytes = asm.finish()?;
    let metrics = LoweringMetrics {
        words: bytes.len() / 4,
        spills: allocated.allocation.gp.coloring.spills.len()
            + allocated.allocation.fp.coloring.spills.len(),
        saves: frame.saves.len(),
        call_stack_bytes: call_area,
        scratch_bytes: scratch_area,
    };
    Ok(Lowering {
        bytes,
        frame,
        block_offsets,
        tables,
        adrs,
        metrics,
    })
}

fn validate_call_clobbers(
    procedure: &Procedure,
    allocated: &Allocated,
    liveness: &crate::air::Liveness,
) -> Result<(), LowerError> {
    for (block_index, block) in procedure.blocks.iter().enumerate() {
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let Op::Call { call } = inst.op else {
                continue;
            };
            let boundary = liveness
                .blocks
                .get(block_index)
                .and_then(|facts| facts.boundaries.get(inst_index + 1))
                .ok_or(LowerError::Liveness(crate::air::Error::BlockLimit {
                    blocks: block_index + 1,
                }))?;
            let mut defined = BTreeSet::new();
            match call.result {
                CallResult::None => {}
                CallResult::Gp { dst, .. } | CallResult::Fp { dst, .. } => {
                    defined.insert(dst);
                }
                CallResult::Both { gp_dst, fp_dst, .. } => {
                    defined.insert(gp_dst);
                    defined.insert(fp_dst);
                }
            }
            for &tmp in &boundary.live {
                if defined.contains(&tmp) {
                    continue;
                }
                let bank = match tmp.bank {
                    Bank::Gp => &allocated.allocation.gp,
                    Bank::Fp => &allocated.allocation.fp,
                };
                if bank.coloring.spilled(tmp) {
                    continue;
                }
                let Some(register) = bank.coloring.register(tmp) else {
                    continue;
                };
                let caller_saved = match tmp.bank {
                    Bank::Gp => CALLER_SAVED_GPR.contains(&register),
                    Bank::Fp => CALLER_SAVED_FP.contains(&register),
                };
                if caller_saved {
                    return Err(LowerError::CallClobber { tmp, register });
                }
            }
        }
    }
    Ok(())
}

fn plan_edges(
    procedure: &Procedure,
    allocated: &Allocated,
    liveness: &crate::air::Liveness,
) -> Result<Vec<Option<EdgePlan>>, LowerError> {
    let mut plans = Vec::with_capacity(procedure.blocks.len());
    for (block_index, block) in procedure.blocks.iter().enumerate() {
        if block.edge_moves.len() != block.successors.len() {
            return Err(LowerError::EdgeShape {
                block: block_index as u32,
            });
        }
        let non_empty: Vec<usize> = block
            .edge_moves
            .iter()
            .enumerate()
            .filter(|(_, moves)| !moves.is_empty())
            .map(|(index, _)| index)
            .collect();
        if non_empty.is_empty() {
            plans.push(None);
            continue;
        }
        if block.successors.len() != 1 || non_empty != [0] {
            return Err(LowerError::EdgeShape {
                block: block_index as u32,
            });
        }
        let last = block.insts.last().map(|inst| inst.op);
        match last {
            Some(Op::Ret) | Some(Op::BranchCond { .. }) | Some(Op::BranchZero { .. }) => {
                return Err(LowerError::EdgeShape {
                    block: block_index as u32,
                });
            }
            Some(Op::Branch { target }) if target != block.successors[0] => {
                return Err(LowerError::EdgeShape {
                    block: block_index as u32,
                });
            }
            _ => {}
        }
        let live_out = &liveness
            .blocks
            .get(block_index)
            .ok_or(LowerError::EdgeShape {
                block: block_index as u32,
            })?
            .live_out;
        let plan = plan_edge_moves(
            &block.edge_moves[0],
            &allocated.allocation,
            &allocated.options,
            live_out,
        )?;
        plans.push(Some(plan));
    }
    Ok(plans)
}

fn emit_edge(asm: &mut Assembler, plan: &EdgePlan, frame: &FramePlan) -> Result<(), LowerError> {
    emit_steps(asm, &plan.steps, &plan.slots, frame)
}

fn collect_saves(
    allocated: &Allocated,
    gp: &mut BTreeSet<u32>,
    fp: &mut BTreeSet<u32>,
) -> Result<(), LowerError> {
    for inst in &allocated.rewrite.insts {
        for operand in &inst.operands {
            if operand.spilled {
                continue;
            }
            match operand.tmp.bank {
                Bank::Gp if is_callee_saved_gpr(operand.register) => {
                    gp.insert(operand.register);
                }
                Bank::Fp if is_callee_saved_fp(operand.register) => {
                    fp.insert(operand.register);
                }
                _ => {}
            }
        }
        for moves in [&inst.fills, &inst.spills] {
            for transfer in &moves.transfers {
                match transfer.tmp.bank {
                    Bank::Gp if is_callee_saved_gpr(transfer.scratch) => {
                        gp.insert(transfer.scratch);
                    }
                    Bank::Fp if is_callee_saved_fp(transfer.scratch) => {
                        fp.insert(transfer.scratch);
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

pub(super) fn emit_moves(
    asm: &mut Assembler,
    moves: &SpillMoves,
    frame: &FramePlan,
) -> Result<(), LowerError> {
    if moves.shuffle.steps.is_empty() {
        return Ok(());
    }
    let mut slots: BTreeMap<(Bank, u32), (i64, u32)> = BTreeMap::new();
    for transfer in &moves.transfers {
        slots.insert(
            (transfer.tmp.bank, transfer.slot_index),
            (transfer.offset_from_fp, transfer.byte_size),
        );
    }
    emit_steps(asm, &moves.shuffle.steps, &slots, frame)
}

fn emit_steps(
    asm: &mut Assembler,
    steps: &[ShuffleStep],
    slots: &BTreeMap<(Bank, u32), (i64, u32)>,
    frame: &FramePlan,
) -> Result<(), LowerError> {
    for step in steps {
        match (step.src, step.dst) {
            (ShuffleLoc::Reg(src), ShuffleLoc::Reg(dst)) => {
                emit_reg_move(asm, src, dst, step.width)?;
            }
            (ShuffleLoc::Slot { bank, index }, ShuffleLoc::Reg(reg)) => {
                let &(offset, byte_size) = slots
                    .get(&(bank, index))
                    .ok_or(LowerError::UnsupportedMove)?;
                emit_load(
                    asm,
                    reg.index,
                    bank,
                    offset,
                    byte_size.min(step.width),
                    frame,
                )?;
            }
            (ShuffleLoc::Reg(reg), ShuffleLoc::Slot { bank, index }) => {
                let &(offset, byte_size) = slots
                    .get(&(bank, index))
                    .ok_or(LowerError::UnsupportedMove)?;
                emit_store(
                    asm,
                    reg.index,
                    bank,
                    offset,
                    byte_size.min(step.width),
                    frame,
                )?;
            }
            (ShuffleLoc::Slot { .. }, ShuffleLoc::Slot { .. }) => {
                return Err(LowerError::UnsupportedMove);
            }
        }
    }
    Ok(())
}

fn emit_reg_move(asm: &mut Assembler, src: Tmp, dst: Tmp, width: u32) -> Result<(), LowerError> {
    if src.bank != dst.bank {
        return Err(LowerError::UnsupportedMove);
    }
    if src.index == dst.index {
        return Ok(());
    }
    match src.bank {
        Bank::Gp => asm.emit(mov_reg(
            checked_gpr(dst.index)?,
            checked_gpr(src.index)?,
            width,
        )?),
        Bank::Fp if width == 8 => {
            asm.emit(fmov_double(checked_fp(dst.index)?, checked_fp(src.index)?)?);
        }
        Bank::Fp => return Err(LowerError::UnsupportedMove),
    }
    Ok(())
}

fn emit_load(
    asm: &mut Assembler,
    register: u32,
    bank: Bank,
    offset_from_fp: i64,
    width: u32,
    frame: &FramePlan,
) -> Result<(), LowerError> {
    let offset = frame
        .spill_offset(offset_from_fp, width)
        .map_err(LowerError::Frame)?;
    let word = match (bank, width) {
        (Bank::Gp, 4) => ldr_gpr(checked_gpr(register)?, 31, offset, 4)?,
        (Bank::Gp, 8) => ldr_gpr(checked_gpr(register)?, 31, offset, 8)?,
        (Bank::Fp, 8) => ldr_double(checked_fp(register)?, 31, offset)?,
        _ => return Err(LowerError::UnsupportedMove),
    };
    asm.emit(word);
    Ok(())
}

fn emit_store(
    asm: &mut Assembler,
    register: u32,
    bank: Bank,
    offset_from_fp: i64,
    width: u32,
    frame: &FramePlan,
) -> Result<(), LowerError> {
    let offset = frame
        .spill_offset(offset_from_fp, width)
        .map_err(LowerError::Frame)?;
    let word = match (bank, width) {
        (Bank::Gp, 4) => str_gpr(checked_gpr(register)?, 31, offset, 4)?,
        (Bank::Gp, 8) => str_gpr(checked_gpr(register)?, 31, offset, 8)?,
        (Bank::Fp, 8) => str_double(checked_fp(register)?, 31, offset)?,
        _ => return Err(LowerError::UnsupportedMove),
    };
    asm.emit(word);
    Ok(())
}

fn checked_gpr(register: u32) -> Result<u8, LowerError> {
    u8::try_from(register)
        .ok()
        .filter(|register| is_allocatable_gpr(u32::from(*register)))
        .ok_or(LowerError::Register {
            bank: Bank::Gp,
            register,
        })
}

fn checked_fp(register: u32) -> Result<u8, LowerError> {
    u8::try_from(register)
        .ok()
        .filter(|register| is_allocatable_fp(u32::from(*register)))
        .ok_or(LowerError::Register {
            bank: Bank::Fp,
            register,
        })
}

fn emit_inst(
    asm: &mut Assembler,
    inst: &AirInst,
    spill: &crate::air::InstSpill,
    labels: &[usize],
    table_labels: &[usize],
    adrs: &mut Vec<AdrRecord>,
    frame: &FramePlan,
) -> Result<(), LowerError> {
    let mut registers = BTreeMap::new();
    for operand in &spill.operands {
        registers.insert(operand.tmp, operand.register);
    }
    let gp = |tmp: Tmp| -> Result<u8, LowerError> {
        checked_gpr(
            registers
                .get(&tmp)
                .copied()
                .ok_or(LowerError::MissingOperand(tmp))?,
        )
    };
    let fp = |tmp: Tmp| -> Result<u8, LowerError> {
        checked_fp(
            registers
                .get(&tmp)
                .copied()
                .ok_or(LowerError::MissingOperand(tmp))?,
        )
    };
    let label = |target: u32| -> Result<usize, LowerError> {
        labels
            .get(target as usize)
            .copied()
            .ok_or(LowerError::Block(target))
    };
    match inst.op {
        Op::Add {
            dst,
            left,
            right,
            width,
        } => asm.emit(add_reg(gp(dst)?, gp(left)?, gp(right)?, width)?),
        Op::Sub {
            dst,
            left,
            right,
            width,
        } => asm.emit(sub_reg(gp(dst)?, gp(left)?, gp(right)?, width)?),
        Op::And {
            dst,
            left,
            right,
            width,
        } => asm.emit(and_reg(gp(dst)?, gp(left)?, gp(right)?, width)?),
        Op::Orr {
            dst,
            left,
            right,
            width,
        } => asm.emit(orr_reg(gp(dst)?, gp(left)?, gp(right)?, width)?),
        Op::Eor {
            dst,
            left,
            right,
            width,
        } => asm.emit(eor_reg(gp(dst)?, gp(left)?, gp(right)?, width)?),
        Op::Lsl {
            dst,
            source,
            shift,
            width,
        } => asm.emit(lsl_imm(gp(dst)?, gp(source)?, shift, width)?),
        Op::Lsr {
            dst,
            source,
            shift,
            width,
        } => asm.emit(lsr_imm(gp(dst)?, gp(source)?, shift, width)?),
        Op::Asr {
            dst,
            source,
            shift,
            width,
        } => asm.emit(asr_imm(gp(dst)?, gp(source)?, shift, width)?),
        Op::Move { dst, source, width } => {
            let dst = gp(dst)?;
            let source = gp(source)?;
            if dst != source {
                asm.emit(mov_reg(dst, source, width)?);
            }
        }
        Op::MoveImm { dst, value, width } => {
            for word in mov_imm(gp(dst)?, value, width)? {
                asm.emit(word);
            }
        }
        Op::Cmp { left, right, width } => asm.emit(cmp_reg(gp(left)?, gp(right)?, width)?),
        Op::Branch { target } => asm.branch(label(target)?)?,
        Op::BranchCond { condition, target } => asm.branch_cond(condition, label(target)?)?,
        Op::BranchZero {
            value,
            width,
            non_zero,
            target,
        } => {
            asm.branch_zero(gp(value)?, width, non_zero, label(target)?)?;
        }
        Op::Load {
            dst,
            base,
            offset,
            width,
        } => {
            asm.emit(ldr_gpr(gp(dst)?, gp(base)?, i64::from(offset), width)?);
        }
        Op::Store {
            source,
            base,
            offset,
            width,
        } => {
            asm.emit(str_gpr(gp(source)?, gp(base)?, i64::from(offset), width)?);
        }
        Op::LoadDouble { dst, base, offset } => {
            asm.emit(ldr_double(fp(dst)?, gp(base)?, i64::from(offset))?);
        }
        Op::StoreDouble {
            source,
            base,
            offset,
        } => {
            asm.emit(str_double(fp(source)?, gp(base)?, i64::from(offset))?);
        }
        Op::FAdd { dst, left, right } => asm.emit(fadd_double(fp(dst)?, fp(left)?, fp(right)?)?),
        Op::FSub { dst, left, right } => asm.emit(fsub_double(fp(dst)?, fp(left)?, fp(right)?)?),
        Op::FMul { dst, left, right } => asm.emit(fmul_double(fp(dst)?, fp(left)?, fp(right)?)?),
        Op::FDiv { dst, left, right } => asm.emit(fdiv_double(fp(dst)?, fp(left)?, fp(right)?)?),
        Op::FMove { dst, source } => asm.emit(fmov_double(fp(dst)?, fp(source)?)?),
        Op::FMoveFromGpr { dst, source } => {
            asm.emit(fmov_double_from_gpr(fp(dst)?, gp(source)?)?);
        }
        Op::FMoveToGpr { dst, source } => {
            asm.emit(fmov_gpr_from_double(gp(dst)?, fp(source)?)?);
        }
        Op::FAdd32 { dst, left, right } => {
            asm.emit(fadd_single(fp(dst)?, fp(left)?, fp(right)?)?);
        }
        Op::FSub32 { dst, left, right } => {
            asm.emit(fsub_single(fp(dst)?, fp(left)?, fp(right)?)?);
        }
        Op::FMul32 { dst, left, right } => {
            asm.emit(fmul_single(fp(dst)?, fp(left)?, fp(right)?)?);
        }
        Op::FDiv32 { dst, left, right } => {
            asm.emit(fdiv_single(fp(dst)?, fp(left)?, fp(right)?)?);
        }
        Op::FNeg32 { dst, source } => asm.emit(fneg_single(fp(dst)?, fp(source)?)?),
        Op::FAbs32 { dst, source } => asm.emit(fabs_single(fp(dst)?, fp(source)?)?),
        Op::FSqrt32 { dst, source } => asm.emit(fsqrt_single(fp(dst)?, fp(source)?)?),
        Op::FCmp32 { left, right } => asm.emit(fcmp_single(fp(left)?, fp(right)?)?),
        Op::FMove32 { dst, source } => asm.emit(fmov_single(fp(dst)?, fp(source)?)?),
        Op::FMoveFromGpr32 { dst, source } => {
            asm.emit(fmov_single_from_gpr(fp(dst)?, gp(source)?)?);
        }
        Op::FMoveToGpr32 { dst, source } => {
            asm.emit(fmov_gpr_from_single(gp(dst)?, fp(source)?)?);
        }
        Op::Scvtf32 { dst, source, width } => {
            asm.emit(scvtf_single(fp(dst)?, gp(source)?, width)?);
        }
        Op::Fcvtzs32 { dst, source, width } => {
            asm.emit(fcvtzs_single(gp(dst)?, fp(source)?, width)?);
        }
        Op::LoadSingle { dst, base, offset } => {
            asm.emit(ldr_single(fp(dst)?, gp(base)?, i64::from(offset))?);
        }
        Op::StoreSingle {
            source,
            base,
            offset,
        } => {
            asm.emit(str_single(fp(source)?, gp(base)?, i64::from(offset))?);
        }
        Op::FCsel {
            dst,
            left,
            right,
            condition,
        } => asm.emit(fcsel_double(fp(dst)?, fp(left)?, fp(right)?, condition)?),
        Op::FCsel32 {
            dst,
            left,
            right,
            condition,
        } => asm.emit(fcsel_single(fp(dst)?, fp(left)?, fp(right)?, condition)?),
        Op::Mul {
            dst,
            left,
            right,
            width,
        } => {
            asm.emit(mul_reg(gp(dst)?, gp(left)?, gp(right)?, width)?);
        }
        Op::SDiv {
            dst,
            left,
            right,
            width,
        } => {
            asm.emit(sdiv_reg(gp(dst)?, gp(left)?, gp(right)?, width)?);
        }
        Op::UDiv {
            dst,
            left,
            right,
            width,
        } => {
            asm.emit(udiv_reg(gp(dst)?, gp(left)?, gp(right)?, width)?);
        }
        Op::Neg { dst, source, width } => {
            asm.emit(neg_reg(gp(dst)?, gp(source)?, width)?);
        }
        Op::Not { dst, source, width } => {
            asm.emit(mvn_reg(gp(dst)?, gp(source)?, width)?);
        }
        Op::Sxtw { dst, source } => asm.emit(sxtw(gp(dst)?, gp(source)?)?),
        Op::Uxtw { dst, source } => asm.emit(uxtw(gp(dst)?, gp(source)?)?),
        Op::Csel {
            dst,
            left,
            right,
            condition,
            width,
        } => {
            asm.emit(csel(gp(dst)?, gp(left)?, gp(right)?, condition, width)?);
        }
        Op::AddImm {
            dst,
            source,
            value,
            width,
        } => {
            asm.emit(add_imm(gp(dst)?, gp(source)?, value, width)?);
        }
        Op::SubImm {
            dst,
            source,
            value,
            width,
        } => {
            asm.emit(sub_imm(gp(dst)?, gp(source)?, value, width)?);
        }
        Op::CmpImm { left, value, width } => {
            asm.emit(cmp_imm(gp(left)?, value, width)?);
        }
        Op::FCmp { left, right } => asm.emit(fcmp_double(fp(left)?, fp(right)?)?),
        Op::FNeg { dst, source } => asm.emit(fneg_double(fp(dst)?, fp(source)?)?),
        Op::FAbs { dst, source } => asm.emit(fabs_double(fp(dst)?, fp(source)?)?),
        Op::FSqrt { dst, source } => asm.emit(fsqrt_double(fp(dst)?, fp(source)?)?),
        Op::Scvtf { dst, source, width } => {
            asm.emit(scvtf_double(fp(dst)?, gp(source)?, width)?);
        }
        Op::Fcvtzs { dst, source, width } => {
            asm.emit(fcvtzs_gpr(gp(dst)?, fp(source)?, width)?);
        }
        Op::LoadSigned {
            dst,
            base,
            offset,
            width,
            source_width,
        } => {
            asm.emit(ldr_signed(
                gp(dst)?,
                gp(base)?,
                i64::from(offset),
                width,
                source_width,
            )?);
        }
        Op::LoadUnscaled {
            dst,
            base,
            offset,
            width,
        } => {
            asm.emit(ldur_gpr(gp(dst)?, gp(base)?, i64::from(offset), width)?);
        }
        Op::StoreUnscaled {
            source,
            base,
            offset,
            width,
        } => {
            asm.emit(stur_gpr(gp(source)?, gp(base)?, i64::from(offset), width)?);
        }
        Op::AdrTable { dst, table } => {
            let label = *table_labels
                .get(table as usize)
                .ok_or(LowerError::Unsupported("jump table"))?;
            let word = asm.position();
            asm.adr_label(gp(dst)?, label)?;
            adrs.push(AdrRecord { word, table });
        }
        Op::Br { source } => asm.emit(br(gp(source)?)?),
        Op::ScratchStore { slot, value, width } => {
            let offset = i64::from(frame.call_area) + i64::from(slot) * 16;
            match value.bank {
                Bank::Gp => asm.emit(str_gpr(gp(value)?, 31, offset, width)?),
                Bank::Fp if width == 8 => asm.emit(str_double(fp(value)?, 31, offset)?),
                Bank::Fp if width == 4 => asm.emit(str_single(fp(value)?, 31, offset)?),
                Bank::Fp => return Err(LowerError::UnsupportedMove),
            }
        }
        Op::ScratchLoad { slot, dst, width } => {
            let offset = i64::from(frame.call_area) + i64::from(slot) * 16;
            match dst.bank {
                Bank::Gp => asm.emit(ldr_gpr(gp(dst)?, 31, offset, width)?),
                Bank::Fp if width == 8 => asm.emit(ldr_double(fp(dst)?, 31, offset)?),
                Bank::Fp if width == 4 => asm.emit(ldr_single(fp(dst)?, 31, offset)?),
                Bank::Fp => return Err(LowerError::UnsupportedMove),
            }
        }
        Op::Call { call } => {
            let mut plan = call.plan();
            plan.callee = Tmp::gp(u32::from(gp(call.callee)?));
            plan.args.clear();
            for arg in call.args.iter().flatten() {
                let mapped = match arg.place {
                    ArgPlace::Gp(register) => match arg.value {
                        CallValue::Gp(tmp) => CallArg::gp(Tmp::gp(u32::from(gp(tmp)?)), register),
                        CallValue::Fp(tmp) => CallArg::fp(Tmp::fp(u32::from(fp(tmp)?)), register),
                        CallValue::Imm(value) => CallArg::imm(value, register),
                    },
                    ArgPlace::Fp(register) => match arg.value {
                        CallValue::Gp(tmp) => CallArg::gp(Tmp::gp(u32::from(gp(tmp)?)), register),
                        CallValue::Fp(tmp) => CallArg::fp(Tmp::fp(u32::from(fp(tmp)?)), register),
                        CallValue::Imm(value) => CallArg::imm(value, register),
                    },
                    ArgPlace::Stack(offset) => match arg.value {
                        CallValue::Gp(tmp) => CallArg::stack(Tmp::gp(u32::from(gp(tmp)?)), offset),
                        CallValue::Fp(tmp) => CallArg::stack(Tmp::fp(u32::from(fp(tmp)?)), offset),
                        CallValue::Imm(_) => {
                            return Err(LowerError::Call(CallError::ImmediatePlace(arg.place)));
                        }
                    },
                };
                plan.args.push(mapped);
            }
            plan.result = CallResult::None;
            let bytes = lower_call(&plan)?;
            for &word in bytes.as_chunks::<4>().0 {
                asm.emit(u32::from_le_bytes(word));
            }
            match call.result {
                CallResult::None => {}
                CallResult::Gp { dst, .. } => asm.emit(mov_reg(gp(dst)?, 0, 8)?),
                CallResult::Fp { dst, .. } => asm.emit(fmov_double(fp(dst)?, 0)?),
                CallResult::Both { gp_dst, fp_dst, .. } => {
                    asm.emit(mov_reg(gp(gp_dst)?, 0, 8)?);
                    asm.emit(fmov_double(fp(fp_dst)?, 0)?);
                }
            }
        }
        Op::Ret => {
            for word in &frame.epilogue {
                asm.emit(*word);
            }
        }
        Op::Pad => {}
    }
    Ok(())
}
