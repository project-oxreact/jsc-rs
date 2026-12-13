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

use super::encoding::{
    Assembler, Condition, EncodeError, add_imm, add_reg, and_reg, asr_imm, cmp_imm, cmp_reg, csel,
    eor_reg, fabs_double, fadd_double, fcmp_double, fcvtzs_gpr, fdiv_double, fmov_double,
    fmov_double_from_gpr, fmov_gpr_from_double, fmul_double, fneg_double, fsqrt_double,
    fsub_double, ldr_double, ldr_gpr, ldr_signed, ldur_gpr, lsl_imm, lsr_imm, mov_imm, mov_reg,
    mul_reg, mvn_reg, neg_reg, orr_reg, scvtf_double, sdiv_reg, str_double, str_gpr, stur_gpr,
    sub_imm, sub_reg, sxtw, udiv_reg, uxtw,
};
use super::frame::{FrameError, FramePlan, plan_frame_full};
use super::registers::{
    is_allocatable_fp, is_allocatable_gpr, is_callee_saved_fp, is_callee_saved_gpr,
};
use crate::air::{
    AllocateError, AllocateOptions, Allocation, Bank, Block, Code, Inst, Mention, RewriteError,
    Role, ShuffleLoc, SpillMoves, SpillRewrite, StepKind, Tmp,
};

/// One block of Air operations and its control-flow successors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AirBlock {
    pub insts: Vec<AirInst>,
    pub successors: Vec<u32>,
}

impl AirBlock {
    pub fn new(
        insts: impl IntoIterator<Item = Op>,
        successors: impl IntoIterator<Item = u32>,
    ) -> Self {
        Self {
            insts: insts.into_iter().map(AirInst::new).collect(),
            successors: successors.into_iter().collect(),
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

/// A whole procedure in the supported Air subset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Procedure {
    pub blocks: Vec<AirBlock>,
}

impl Procedure {
    pub fn new(blocks: impl IntoIterator<Item = AirBlock>) -> Self {
        Self {
            blocks: blocks.into_iter().collect(),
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
                    let map = match tmp.bank {
                        Bank::Gp => &mut gp,
                        Bank::Fp => &mut fp,
                    };
                    let entry = map.entry(tmp).or_insert(0);
                    *entry = (*entry).max(width);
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

/// The emitted procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lowering {
    pub bytes: Vec<u8>,
    pub frame: FramePlan,
    /// Byte offset of each block label in `bytes`.
    pub block_offsets: Vec<u32>,
}

impl Lowering {
    /// The byte offset of `block`, when it exists.
    #[must_use]
    pub fn block_offset(&self, block: u32) -> Option<u32> {
        self.block_offsets.get(block as usize).copied()
    }
}

/// A bounded operation set for the first ARM64 lowering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        }
    }
}

/// Lower an allocated procedure to bytes.
pub fn lower(procedure: &Procedure, allocated: &Allocated) -> Result<Lowering, LowerError> {
    let mut gp_saves = BTreeSet::new();
    let mut fp_saves = BTreeSet::new();
    collect_saves(allocated, &mut gp_saves, &mut fp_saves)?;
    let gp: Vec<u32> = gp_saves.into_iter().collect();
    let fp: Vec<u32> = fp_saves.into_iter().collect();
    let frame =
        plan_frame_full(allocated.allocation.frame_size, &gp, &fp).map_err(LowerError::Frame)?;

    let mut asm = Assembler::new();
    for word in &frame.prologue {
        asm.emit(*word);
    }
    let labels: Vec<usize> = procedure.blocks.iter().map(|_| asm.label()).collect();

    let mut block_offsets = Vec::with_capacity(procedure.blocks.len());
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
        for (inst_index, inst) in block.insts.iter().enumerate() {
            let spill = rewrite.next().ok_or(LowerError::UnsupportedMove)?;
            debug_assert_eq!(spill.block, block_index as u32);
            debug_assert_eq!(spill.inst, inst_index as u32);
            emit_moves(&mut asm, &spill.fills, &frame)?;
            emit_inst(&mut asm, inst, spill, &labels, &frame)?;
            emit_moves(&mut asm, &spill.spills, &frame)?;
        }
        let last = block.insts.last().map(|inst| inst.op);
        if last != Some(Op::Ret) && block.successors.is_empty() {
            return Err(LowerError::MissingReturn {
                block: block_index as u32,
            });
        }
    }
    if rewrite.next().is_some() {
        return Err(LowerError::UnsupportedMove);
    }
    let bytes = asm.finish()?;
    Ok(Lowering {
        bytes,
        frame,
        block_offsets,
    })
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

fn emit_moves(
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
    for step in &moves.shuffle.steps {
        if step.kind != StepKind::Move {
            return Err(LowerError::UnsupportedMove);
        }
        match (step.src, step.dst) {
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
            _ => return Err(LowerError::UnsupportedMove),
        }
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
        Op::Ret => {
            for word in &frame.epilogue {
                asm.emit(*word);
            }
        }
        Op::Pad => {}
    }
    Ok(())
}
