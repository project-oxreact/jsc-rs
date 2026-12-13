// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Linux x86-64 lowering for a small, explicit subset of allocated Air GPR
//! instructions. This module is a pure encoder: it accepts physical registers
//! and resolved stack displacements, reuses the checked Baseline encoders and
//! `rel32` fixup patcher, and never allocates or executes executable memory.
//!
//! Encoding follows the pinned `assembler/X86Assembler.h`,
//! `assembler/MacroAssemblerX86_64.h`, `assembler/X86_64Registers.h`, and
//! `b3/air/AirLowerAfterRegAlloc.cpp`; notices are in `air/WEBKIT-LICENSES`.
//!
//! Covered: register/immediate moves; 32- and 64-bit add, subtract, multiply,
//! AND, OR, XOR, NEG, NOT, shifts, compares, and tests; checked signed and
//! unsigned divide with trap branches; byte, word, 32-bit, and 64-bit loads and
//! stores with base plus index times 1, 2, 4, or 8 addressing; sign- and
//! zero-extending byte, word, and dword loads; scalar double moves, arithmetic,
//! compares, and `cmpsd` predicates across the XMM file; 128-bit movdqu/movdqa
//! moves, indexed movdqu, unaligned movups, pxor, pand, por, lane add/subtract
//! at 8/16/32/64 bits, immediate and XMM-count shifts, pshufd, and lane
//! equality/greater-than compares; conditional and unconditional branches;
//! frame entry and leave; ABI calls in register and memory forms with staged
//! arguments and preserved caller registers; host slow exits; push/pop; and
//! `ret`.
//!
//! Byte and word scalar arithmetic, patchpoints, aligned indexed vector moves,
//! 8-bit vector shifts, 64-bit arithmetic vector shifts, 64-bit lane compares,
//! and vector arithmetic with memory sources are not representable in this
//! phase; a caller cannot ask for them and silently get different code. Vector
//! forms require the compile-time SSE2 guard, and a callee form that would
//! need materialization returns [`GprError::Unsupported`]. Labels are resolved
//! after encoding, with duplicate, undefined, and out-of-range fixups rejected.
//! A frame entry requires a 16-byte aligned size that fits a signed 32-bit
//! displacement.
//!
//! [`decode_program`] reads the same byte forms back independently and returns
//! a checked list with one label per instruction boundary, so encoded words
//! can be executed by the step-limited [`Machine`] and compared with the
//! original allocated program.
//! The fixture program is assembled with the local GNU assembler and must match
//! byte for byte; `rel32` branches are written with explicit long opcodes in
//! that listing because the assembler otherwise shortens a nearby label.

use crate::air::{AddressBase, Bank, CCallee, FramePlan, StackAddress};
use crate::baseline::x86_64::{AddressError, Condition, Gpr, X86_64Encoder, Xmm, patch_rel32};
use std::collections::BTreeMap;

mod call;
mod decode;
mod model;
mod procedure;

pub use call::{
    CallArgument, CallError, CallObservation, CallSequence, CallSource, CallbackRecord, DeoptState,
    MAX_CALL_DEPTH, MAX_CALLBACK_RECORDS, plan_call, simulate_call,
};
pub use decode::{DecodeError, MAX_DECODED_BYTES, decode_program};
pub use model::{MODEL_MAX_STEPS, MODEL_MEMORY_WINDOW, Machine, ModelError, ModelFlags};
pub use procedure::{AllocatedInst, Place, ProcedureError, lower_procedure, resolve_tmp};

/// The emitted vector forms are SSE2 instructions; x86-64 always has SSE2.
pub const SSE2_AVAILABLE: bool = cfg!(target_feature = "sse2");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprWidth {
    W8,
    W16,
    W32,
    W64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Label(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprOperand {
    Reg(Gpr),
    Imm(i64),
}

/// Where an ABI call transfers control. The displacement is a signed 32-bit
/// address displacement, not a call site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallTarget {
    Reg(Gpr),
    Addr {
        base: Gpr,
        disp: i32,
    },
    Index {
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    },
}

/// Why control leaves the fast path through an unlinked `rel32` jump. The
/// host links these after emission; an unlinked slow exit is never executed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlowExit {
    /// A checked 32-bit arithmetic result does not fit the fast path.
    Int32Overflow,
    /// The operation is deliberately left to the host.
    Host(&'static str),
}

/// One emitted slow-exit jump awaiting a host target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlowBranch {
    pub reason: SlowExit,
    pub branch_offset: usize,
    pub disp32_offset: usize,
    pub next_ip_offset: usize,
    pub target: Option<usize>,
}

/// A shift direction. The count is an immediate or `cl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftKind {
    Left,
    RightLogical,
    RightArithmetic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftCount {
    Imm(u8),
    Cl,
}

/// Signed or unsigned integer divide and remainder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivideKind {
    Signed,
    Unsigned,
}

/// A 128-bit vector source: an XMM register or a frame-pointer memory operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VecOperand {
    Reg(Xmm),
    Memory { base: Gpr, disp: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VecLogicalOp {
    Xor,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VecArithOp {
    AddQ,
    SubQ,
}

/// Selector for lane-wise vector arithmetic and shifts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneWidth {
    L8,
    L16,
    L32,
    L64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneOp {
    Add,
    Sub,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VecShiftKind {
    Left,
    RightLogical,
    RightArithmetic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VecShiftCount {
    Imm(u8),
    Xmm(Xmm),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VecCompareKind {
    Eq,
    Gt,
}

/// `cmpsd` predicate selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpsdPredicate {
    Eq,
    Lt,
    Le,
    Unordered,
    NotEqual,
    NotLess,
    NotLessEqual,
    Ordered,
}

/// An FP source: an XMM register or a frame-pointer memory operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpOperand {
    Reg(Xmm),
    Memory { base: Gpr, disp: i32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprInst {
    Label(Label),
    Move {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Add {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Sub {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Mul {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    And {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Or {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Xor {
        width: GprWidth,
        dst: Gpr,
        src: GprOperand,
    },
    Neg {
        width: GprWidth,
        dst: Gpr,
    },
    Not {
        width: GprWidth,
        dst: Gpr,
    },
    Shift {
        width: GprWidth,
        kind: ShiftKind,
        count: ShiftCount,
        dst: Gpr,
    },
    /// `idiv`/`div` with the dividend already in rax, the quotient written to
    /// rax, and the remainder to rdx. Zero divisors and the signed minimum
    /// divided by -1 branch to `slow` before the trapping instruction.
    Divide {
        width: GprWidth,
        kind: DivideKind,
        divisor: Gpr,
        /// Required for a signed 64-bit divide, where the minimum dividend
        /// cannot be compared with a 32-bit immediate.
        scratch: Option<Gpr>,
        slow: Label,
    },
    /// A scalar double move from an XMM register or memory.
    FpMove {
        dst: Xmm,
        src: FpOperand,
    },
    /// A scalar double store to memory.
    FpStore {
        src: Xmm,
        base: Gpr,
        disp: i32,
    },
    FpAdd {
        dst: Xmm,
        src: Xmm,
    },
    FpSub {
        dst: Xmm,
        src: Xmm,
    },
    FpMul {
        dst: Xmm,
        src: Xmm,
    },
    FpDiv {
        dst: Xmm,
        src: Xmm,
    },
    /// A 128-bit move. `aligned` selects movdqa instead of movdqu.
    VecMove {
        dst: Xmm,
        src: VecOperand,
        aligned: bool,
    },
    /// A 128-bit store. `aligned` selects movdqa instead of movdqu.
    VecStore {
        src: Xmm,
        base: Gpr,
        disp: i32,
        aligned: bool,
    },
    VecLogical {
        op: VecLogicalOp,
        dst: Xmm,
        src: Xmm,
    },
    VecArith {
        op: VecArithOp,
        dst: Xmm,
        src: Xmm,
    },
    VecMoveIndexed {
        dst: Xmm,
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    },
    VecStoreIndexed {
        src: Xmm,
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    },
    UnalignedMove {
        dst: Xmm,
        src: VecOperand,
    },
    UnalignedStore {
        src: Xmm,
        base: Gpr,
        disp: i32,
    },
    VecLaneArith {
        op: LaneOp,
        width: LaneWidth,
        dst: Xmm,
        src: Xmm,
    },
    VecShift {
        width: LaneWidth,
        kind: VecShiftKind,
        count: VecShiftCount,
        dst: Xmm,
    },
    VecShuffle {
        selector: u8,
        dst: Xmm,
        src: Xmm,
    },
    VecCompare {
        width: LaneWidth,
        kind: VecCompareKind,
        dst: Xmm,
        src: Xmm,
    },
    Cmpsd {
        predicate: CmpsdPredicate,
        dst: Xmm,
        src: FpOperand,
    },
    /// `ucomisd`, setting ZF/PF/CF for equal, unordered, and less-than.
    FpCompare {
        left: Xmm,
        right: FpOperand,
    },
    /// A raw `idiv`/`div` with the dividend already prepared in rax:rdx.
    /// This is what a decoder sees; [`GprInst::Divide`] adds the checks.
    RawDivide {
        width: GprWidth,
        signed: bool,
        divisor: Gpr,
    },
    /// Sign-extend rax into rdx (cdq/cqo) before a raw divide.
    SignExtendRax {
        width: GprWidth,
    },
    Push(Gpr),
    Pop(Gpr),
    Cmp {
        width: GprWidth,
        left: Gpr,
        right: GprOperand,
    },
    Test {
        width: GprWidth,
        left: Gpr,
        right: Gpr,
    },
    Load {
        width: GprWidth,
        dst: Gpr,
        base: Gpr,
        disp: i32,
    },
    Store {
        width: GprWidth,
        src: Gpr,
        base: Gpr,
        disp: i32,
    },
    /// A byte, word, or dword load that sign- or zero-extends into a 32- or
    /// 64-bit destination.
    LoadExtend {
        from: GprWidth,
        to: GprWidth,
        sign: bool,
        dst: Gpr,
        base: Gpr,
        disp: i32,
    },
    /// A load from `[base + index * scale + disp]`. A byte or word load
    /// zero-extends into the 32-bit destination.
    LoadIndexed {
        width: GprWidth,
        dst: Gpr,
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    },
    /// A 32- or 64-bit store to `[base + index * scale + disp]`.
    StoreIndexed {
        width: GprWidth,
        src: Gpr,
        base: Gpr,
        index: Gpr,
        scale: u8,
        disp: i32,
    },
    /// `push rbp; mov rbp, rsp; sub rsp, frame_size`.
    FrameEnter {
        frame_size: u32,
    },
    /// `mov rsp, rbp; pop rbp`. A `ret` is a separate instruction.
    FrameLeave,
    Call(CallTarget),
    /// Jump to a host slow path that is linked after emission.
    SlowExit(SlowExit),
    Branch {
        condition: Condition,
        target: Label,
    },
    Jump {
        target: Label,
    },
    Ret,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedGpr {
    pub bytes: Vec<u8>,
    pub labels: Vec<(Label, usize)>,
    pub branch_sites: Vec<(Label, usize, usize)>,
    pub slow_exits: Vec<SlowBranch>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GprError {
    Unsupported(&'static str),
    ImmediateOutOfRange,
    DuplicateLabel(u32),
    MissingLabel(u32),
    BranchOutOfRange,
    /// The frame size is not a multiple of the 16-byte stack alignment.
    UnalignedFrame(u32),
    /// The frame size does not fit a signed 32-bit displacement.
    FrameOutOfRange(u32),
    /// A frame plan access index is outside `FramePlan::accesses`.
    MissingAccess(usize),
    /// A base-index call target is not a legal x86-64 address.
    Address(AddressError),
    /// A synthetic label for an internal divide check would overflow.
    LabelSpace,
}

impl std::fmt::Display for GprError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported(what) => write!(f, "{what} is not encoded in this phase"),
            Self::ImmediateOutOfRange => write!(f, "the immediate does not fit its encoding"),
            Self::DuplicateLabel(label) => write!(f, "label {label} is defined twice"),
            Self::MissingLabel(label) => write!(f, "label {label} is not defined"),
            Self::BranchOutOfRange => write!(f, "a rel32 target exceeds the signed range"),
            Self::UnalignedFrame(size) => {
                write!(f, "frame size {size} is not 16-byte aligned")
            }
            Self::FrameOutOfRange(size) => {
                write!(
                    f,
                    "frame size {size} does not fit a signed 32-bit displacement"
                )
            }
            Self::MissingAccess(index) => {
                write!(f, "frame access {index} is outside the resolved plan")
            }
            Self::Address(error) => write!(f, "{error}"),
            Self::LabelSpace => write!(f, "the synthetic label space is exhausted"),
        }
    }
}

impl std::error::Error for GprError {}

struct Fixup {
    label: Label,
    disp32_offset: usize,
    next_ip_offset: usize,
    branch_offset: usize,
}

pub fn gpr_from_index(index: u32) -> Result<Gpr, GprError> {
    usize::try_from(index)
        .ok()
        .and_then(|index| Gpr::ALL.get(index).copied())
        .ok_or(GprError::Unsupported("physical GPR index"))
}

fn emit_branch(
    encoder: &mut X86_64Encoder,
    fixups: &mut Vec<Fixup>,
    condition: Condition,
    target: Label,
) {
    let site = encoder.jcc_rel32_cond(condition);
    fixups.push(Fixup {
        label: target,
        disp32_offset: site.disp32_offset,
        next_ip_offset: site.next_ip_offset,
        branch_offset: site.branch_offset,
    });
}

/// Resolve an XMM register number from allocation.
pub fn xmm_from_index(index: u32) -> Result<Xmm, GprError> {
    const XMMS: [Xmm; 16] = [
        Xmm::Xmm0,
        Xmm::Xmm1,
        Xmm::Xmm2,
        Xmm::Xmm3,
        Xmm::Xmm4,
        Xmm::Xmm5,
        Xmm::Xmm6,
        Xmm::Xmm7,
        Xmm::Xmm8,
        Xmm::Xmm9,
        Xmm::Xmm10,
        Xmm::Xmm11,
        Xmm::Xmm12,
        Xmm::Xmm13,
        Xmm::Xmm14,
        Xmm::Xmm15,
    ];
    usize::try_from(index)
        .ok()
        .and_then(|index| XMMS.get(index).copied())
        .ok_or(GprError::Unsupported("XMM register index"))
}

pub fn encode_gpr(program: &[GprInst]) -> Result<EncodedGpr, GprError> {
    if !SSE2_AVAILABLE
        && program.iter().any(|inst| {
            matches!(
                inst,
                GprInst::VecMove { .. }
                    | GprInst::VecStore { .. }
                    | GprInst::VecLogical { .. }
                    | GprInst::VecArith { .. }
                    | GprInst::VecMoveIndexed { .. }
                    | GprInst::VecStoreIndexed { .. }
                    | GprInst::UnalignedMove { .. }
                    | GprInst::UnalignedStore { .. }
                    | GprInst::VecLaneArith { .. }
                    | GprInst::VecShift { .. }
                    | GprInst::VecShuffle { .. }
                    | GprInst::VecCompare { .. }
                    | GprInst::Cmpsd { .. }
            )
        })
    {
        return Err(GprError::Unsupported("the SSE2 feature"));
    }
    let mut encoder = X86_64Encoder::new();
    let mut labels = BTreeMap::new();
    let mut fixups = Vec::new();
    let mut slow_exits = Vec::new();
    let mut next_synthetic = match program
        .iter()
        .filter_map(|inst| match inst {
            GprInst::Label(label) => Some(label.0),
            _ => None,
        })
        .max()
    {
        Some(max) => max.checked_add(1).ok_or(GprError::LabelSpace)?,
        None => 0,
    };

    for inst in program {
        match *inst {
            GprInst::Label(label) => {
                if labels.insert(label, encoder.len()).is_some() {
                    return Err(GprError::DuplicateLabel(label.0));
                }
            }
            GprInst::Move { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.movq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.movl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.movq_i64r(imm as u64, dst),
                (GprWidth::W32, GprOperand::Imm(imm)) => {
                    let imm = i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?;
                    encoder.movl_i32r(imm, dst);
                }
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit register moves"));
                }
            },
            GprInst::Add { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.addq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.addl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.addq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.addl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::Sub { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.subq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.subl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.subq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.subl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::Mul { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.imulq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.imull_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.imulq_i32r(
                    dst,
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.imull_i32r(
                    dst,
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::And { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.andq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.andl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.andq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.andl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::Or { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.orq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.orl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.orq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.orl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::Xor { width, dst, src } => match (width, src) {
                (GprWidth::W64, GprOperand::Reg(src)) => encoder.xorq_rr(src, dst),
                (GprWidth::W32, GprOperand::Reg(src)) => encoder.xorl_rr(src, dst),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.xorq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.xorl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    dst,
                ),
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::Neg { width, dst } => match width {
                GprWidth::W64 => encoder.negq_r(dst),
                GprWidth::W32 => encoder.negl_r(dst),
                GprWidth::W8 | GprWidth::W16 => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::Not { width, dst } => match width {
                GprWidth::W64 => encoder.notq_r(dst),
                GprWidth::W32 => encoder.notl_r(dst),
                GprWidth::W8 | GprWidth::W16 => {
                    return Err(GprError::Unsupported("8- and 16-bit arithmetic"));
                }
            },
            GprInst::Shift {
                width,
                kind,
                count,
                dst,
            } => match (width, kind, count) {
                (GprWidth::W64, ShiftKind::Left, ShiftCount::Imm(count)) => {
                    encoder.shlq_i8r(count, dst)
                }
                (GprWidth::W64, ShiftKind::Left, ShiftCount::Cl) => encoder.shlq_cl_r(dst),
                (GprWidth::W64, ShiftKind::RightLogical, ShiftCount::Imm(count)) => {
                    encoder.shrq_i8r(count, dst)
                }
                (GprWidth::W64, ShiftKind::RightLogical, ShiftCount::Cl) => encoder.shrq_cl_r(dst),
                (GprWidth::W64, ShiftKind::RightArithmetic, ShiftCount::Imm(count)) => {
                    encoder.sarq_i8r(count, dst)
                }
                (GprWidth::W64, ShiftKind::RightArithmetic, ShiftCount::Cl) => {
                    encoder.sarq_cl_r(dst)
                }
                (GprWidth::W32, ShiftKind::Left, ShiftCount::Imm(count)) => {
                    encoder.shll_i8r(count, dst)
                }
                (GprWidth::W32, ShiftKind::Left, ShiftCount::Cl) => encoder.shll_cl_r(dst),
                (GprWidth::W32, ShiftKind::RightLogical, ShiftCount::Imm(count)) => {
                    encoder.shrl_i8r(count, dst)
                }
                (GprWidth::W32, ShiftKind::RightLogical, ShiftCount::Cl) => encoder.shrl_cl_r(dst),
                (GprWidth::W32, ShiftKind::RightArithmetic, ShiftCount::Imm(count)) => {
                    encoder.sarl_i8r(count, dst)
                }
                (GprWidth::W32, ShiftKind::RightArithmetic, ShiftCount::Cl) => {
                    encoder.sarl_cl_r(dst)
                }
                (GprWidth::W8 | GprWidth::W16, _, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit shifts"));
                }
            },
            GprInst::Divide {
                width,
                kind,
                divisor,
                scratch,
                slow,
            } => {
                if matches!(width, GprWidth::W8 | GprWidth::W16) {
                    return Err(GprError::Unsupported("8- and 16-bit divides"));
                }
                if matches!(divisor, Gpr::Rax | Gpr::Rdx) {
                    return Err(GprError::Unsupported(
                        "divide divisor conflicts with rax or rdx",
                    ));
                }
                let signed = kind == DivideKind::Signed;
                let scratch_register = if signed && width == GprWidth::W64 {
                    let Some(scratch) = scratch else {
                        return Err(GprError::Unsupported(
                            "64-bit signed divide needs a scratch register",
                        ));
                    };
                    if matches!(scratch, Gpr::Rax | Gpr::Rdx) || scratch == divisor {
                        return Err(GprError::Unsupported(
                            "64-bit signed divide scratch conflicts",
                        ));
                    }
                    Some(scratch)
                } else {
                    None
                };
                match width {
                    GprWidth::W32 => encoder.testl_rr(divisor, divisor),
                    GprWidth::W64 => encoder.testq_rr(divisor, divisor),
                    GprWidth::W8 | GprWidth::W16 => unreachable!("checked above"),
                }
                emit_branch(&mut encoder, &mut fixups, Condition::Equal, slow);
                if signed {
                    let after = Label(next_synthetic);
                    next_synthetic = next_synthetic.checked_add(1).ok_or(GprError::LabelSpace)?;
                    match width {
                        GprWidth::W32 => encoder.cmpl_ir(-1, divisor),
                        GprWidth::W64 => encoder.cmpq_ir(-1, divisor),
                        GprWidth::W8 | GprWidth::W16 => unreachable!("checked above"),
                    }
                    emit_branch(&mut encoder, &mut fixups, Condition::NotEqual, after);
                    match width {
                        GprWidth::W8 | GprWidth::W16 => {
                            return Err(GprError::Unsupported("8- and 16-bit divides"));
                        }
                        GprWidth::W32 => encoder.cmpl_ir(i32::MIN, Gpr::Rax),
                        GprWidth::W64 => {
                            let scratch = scratch_register.expect("checked above");
                            encoder.movq_i64r(i64::MIN as u64, scratch);
                            encoder.cmpq_rr(scratch, Gpr::Rax);
                        }
                    }
                    emit_branch(&mut encoder, &mut fixups, Condition::Equal, slow);
                    if labels.insert(after, encoder.len()).is_some() {
                        return Err(GprError::DuplicateLabel(after.0));
                    }
                    match width {
                        GprWidth::W32 => encoder.cdq(),
                        GprWidth::W64 => encoder.cqo(),
                        GprWidth::W8 | GprWidth::W16 => unreachable!("checked above"),
                    }
                    match width {
                        GprWidth::W8 | GprWidth::W16 => unreachable!("checked above"),
                        GprWidth::W32 => encoder.idivl_r(divisor),
                        GprWidth::W64 => encoder.idivq_r(divisor),
                    }
                } else {
                    match width {
                        GprWidth::W8 | GprWidth::W16 => {
                            return Err(GprError::Unsupported("8- and 16-bit divides"));
                        }
                        GprWidth::W32 => encoder.xorl_rr(Gpr::Rdx, Gpr::Rdx),
                        GprWidth::W64 => encoder.xorq_rr(Gpr::Rdx, Gpr::Rdx),
                    }
                    match width {
                        GprWidth::W32 => encoder.divl_r(divisor),
                        GprWidth::W64 => encoder.divq_r(divisor),
                        GprWidth::W8 | GprWidth::W16 => unreachable!("checked above"),
                    }
                }
            }
            GprInst::FpMove { dst, src } => match src {
                FpOperand::Reg(src) => encoder.movsd_rr(src, dst),
                FpOperand::Memory { base, disp } => encoder.movsd_mr(disp, base, dst),
            },
            GprInst::FpStore { src, base, disp } => encoder.movsd_rm(src, disp, base),
            GprInst::FpAdd { dst, src } => encoder.addsd_rr(src, dst),
            GprInst::FpSub { dst, src } => encoder.subsd_rr(src, dst),
            GprInst::FpMul { dst, src } => encoder.mulsd_rr(src, dst),
            GprInst::FpDiv { dst, src } => encoder.divsd_rr(src, dst),
            GprInst::VecMove { dst, src, aligned } => match src {
                VecOperand::Reg(src) => {
                    if aligned {
                        encoder.movdqa_rr(src, dst)
                    } else {
                        encoder.movdqu_rr(src, dst)
                    }
                }
                VecOperand::Memory { base, disp } => {
                    if aligned {
                        encoder.movdqa_mr(disp, base, dst)
                    } else {
                        encoder.movdqu_mr(disp, base, dst)
                    }
                }
            },
            GprInst::VecStore {
                src,
                base,
                disp,
                aligned,
            } => {
                if aligned {
                    encoder.movdqa_rm(src, disp, base)
                } else {
                    encoder.movdqu_rm(src, disp, base)
                }
            }
            GprInst::VecLogical { op, dst, src } => match op {
                VecLogicalOp::Xor => encoder.pxor_rr(src, dst),
                VecLogicalOp::And => encoder.pand_rr(src, dst),
                VecLogicalOp::Or => encoder.por_rr(src, dst),
            },
            GprInst::VecArith { op, dst, src } => match op {
                VecArithOp::AddQ => encoder.paddq_rr(src, dst),
                VecArithOp::SubQ => encoder.psubq_rr(src, dst),
            },
            GprInst::VecMoveIndexed {
                dst,
                base,
                index,
                scale,
                disp,
            } => encoder
                .movdqu_mr_index(disp, base, index, scale, dst)
                .map_err(GprError::Address)?,
            GprInst::VecStoreIndexed {
                src,
                base,
                index,
                scale,
                disp,
            } => encoder
                .movdqu_rm_index(src, disp, base, index, scale)
                .map_err(GprError::Address)?,
            GprInst::UnalignedMove { dst, src } => match src {
                VecOperand::Reg(src) => encoder.movups_rr(src, dst),
                VecOperand::Memory { base, disp } => encoder.movups_mr(disp, base, dst),
            },
            GprInst::UnalignedStore { src, base, disp } => encoder.movups_rm(src, disp, base),
            GprInst::VecLaneArith {
                op,
                width,
                dst,
                src,
            } => match (width, op) {
                (LaneWidth::L8, LaneOp::Add) => encoder.paddb_rr(src, dst),
                (LaneWidth::L8, LaneOp::Sub) => encoder.psubb_rr(src, dst),
                (LaneWidth::L16, LaneOp::Add) => encoder.paddw_rr(src, dst),
                (LaneWidth::L16, LaneOp::Sub) => encoder.psubw_rr(src, dst),
                (LaneWidth::L32, LaneOp::Add) => encoder.paddd_rr(src, dst),
                (LaneWidth::L32, LaneOp::Sub) => encoder.psubd_rr(src, dst),
                (LaneWidth::L64, LaneOp::Add) => encoder.paddq_rr(src, dst),
                (LaneWidth::L64, LaneOp::Sub) => encoder.psubq_rr(src, dst),
            },
            GprInst::VecShuffle { selector, dst, src } => encoder.pshufd_i8rr(selector, src, dst),
            GprInst::VecCompare {
                width,
                kind,
                dst,
                src,
            } => match (width, kind) {
                (LaneWidth::L8, VecCompareKind::Eq) => encoder.pcmpeqb_rr(src, dst),
                (LaneWidth::L8, VecCompareKind::Gt) => encoder.pcmpgtb_rr(src, dst),
                (LaneWidth::L16, VecCompareKind::Eq) => encoder.pcmpeqw_rr(src, dst),
                (LaneWidth::L16, VecCompareKind::Gt) => encoder.pcmpgtw_rr(src, dst),
                (LaneWidth::L32, VecCompareKind::Eq) => encoder.pcmpeqd_rr(src, dst),
                (LaneWidth::L32, VecCompareKind::Gt) => encoder.pcmpgtd_rr(src, dst),
                (LaneWidth::L64, _) => {
                    return Err(GprError::Unsupported("a 64-bit vector compare"));
                }
            },
            GprInst::Cmpsd {
                predicate,
                dst,
                src,
            } => {
                let predicate = match predicate {
                    CmpsdPredicate::Eq => 0,
                    CmpsdPredicate::Lt => 1,
                    CmpsdPredicate::Le => 2,
                    CmpsdPredicate::Unordered => 3,
                    CmpsdPredicate::NotEqual => 4,
                    CmpsdPredicate::NotLess => 5,
                    CmpsdPredicate::NotLessEqual => 6,
                    CmpsdPredicate::Ordered => 7,
                };
                match src {
                    FpOperand::Reg(src) => encoder.cmpsd_i8rr(predicate, src, dst),
                    FpOperand::Memory { base, disp } => {
                        encoder.cmpsd_i8mr(predicate, disp, base, dst);
                    }
                }
            }
            GprInst::VecShift {
                width,
                kind,
                count,
                dst,
            } => match (width, kind, count) {
                (LaneWidth::L16, VecShiftKind::Left, VecShiftCount::Imm(count)) => {
                    encoder.psllw_i8r(count, dst)
                }
                (LaneWidth::L16, VecShiftKind::Left, VecShiftCount::Xmm(src)) => {
                    encoder.psllw_rr(src, dst)
                }
                (LaneWidth::L16, VecShiftKind::RightLogical, VecShiftCount::Imm(count)) => {
                    encoder.psrlw_i8r(count, dst)
                }
                (LaneWidth::L16, VecShiftKind::RightLogical, VecShiftCount::Xmm(src)) => {
                    encoder.psrlw_rr(src, dst)
                }
                (LaneWidth::L16, VecShiftKind::RightArithmetic, VecShiftCount::Imm(count)) => {
                    encoder.psraw_i8r(count, dst)
                }
                (LaneWidth::L16, VecShiftKind::RightArithmetic, VecShiftCount::Xmm(src)) => {
                    encoder.psraw_rr(src, dst)
                }
                (LaneWidth::L32, VecShiftKind::Left, VecShiftCount::Imm(count)) => {
                    encoder.pslld_i8r(count, dst)
                }
                (LaneWidth::L32, VecShiftKind::Left, VecShiftCount::Xmm(src)) => {
                    encoder.pslld_rr(src, dst)
                }
                (LaneWidth::L32, VecShiftKind::RightLogical, VecShiftCount::Imm(count)) => {
                    encoder.psrld_i8r(count, dst)
                }
                (LaneWidth::L32, VecShiftKind::RightLogical, VecShiftCount::Xmm(src)) => {
                    encoder.psrld_rr(src, dst)
                }
                (LaneWidth::L32, VecShiftKind::RightArithmetic, VecShiftCount::Imm(count)) => {
                    encoder.psrad_i8r(count, dst)
                }
                (LaneWidth::L32, VecShiftKind::RightArithmetic, VecShiftCount::Xmm(src)) => {
                    encoder.psrad_rr(src, dst)
                }
                (LaneWidth::L64, VecShiftKind::Left, VecShiftCount::Imm(count)) => {
                    encoder.psllq_i8r(count, dst)
                }
                (LaneWidth::L64, VecShiftKind::Left, VecShiftCount::Xmm(src)) => {
                    encoder.psllq_rr(src, dst)
                }
                (LaneWidth::L64, VecShiftKind::RightLogical, VecShiftCount::Imm(count)) => {
                    encoder.psrlq_i8r(count, dst)
                }
                (LaneWidth::L64, VecShiftKind::RightLogical, VecShiftCount::Xmm(src)) => {
                    encoder.psrlq_rr(src, dst)
                }
                (LaneWidth::L64, VecShiftKind::RightArithmetic, _) => {
                    return Err(GprError::Unsupported("a 64-bit arithmetic vector shift"));
                }
                (LaneWidth::L8, _, _) => {
                    return Err(GprError::Unsupported("an 8-bit vector shift"));
                }
            },
            GprInst::FpCompare { left, right } => match right {
                FpOperand::Reg(right) => encoder.ucomisd_rr(right, left),
                FpOperand::Memory { base, disp } => encoder.ucomisd_mr(disp, base, left),
            },
            GprInst::RawDivide {
                width,
                signed,
                divisor,
            } => match (width, signed) {
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit divides"));
                }
                (GprWidth::W32, true) => encoder.idivl_r(divisor),
                (GprWidth::W32, false) => encoder.divl_r(divisor),
                (GprWidth::W64, true) => encoder.idivq_r(divisor),
                (GprWidth::W64, false) => encoder.divq_r(divisor),
            },
            GprInst::SignExtendRax { width } => match width {
                GprWidth::W32 => encoder.cdq(),
                GprWidth::W64 => encoder.cqo(),
                GprWidth::W8 | GprWidth::W16 => {
                    return Err(GprError::Unsupported("a narrow sign extend"));
                }
            },
            GprInst::Push(register) => encoder.push_r(register),
            GprInst::Pop(register) => encoder.pop_r(register),
            GprInst::Cmp { width, left, right } => match (width, right) {
                (GprWidth::W64, GprOperand::Reg(right)) => encoder.cmpq_rr(right, left),
                (GprWidth::W32, GprOperand::Reg(right)) => encoder.cmpl_rr(right, left),
                (GprWidth::W64, GprOperand::Imm(imm)) => encoder.cmpq_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    left,
                ),
                (GprWidth::W32, GprOperand::Imm(imm)) => encoder.cmpl_ir(
                    i32::try_from(imm).map_err(|_| GprError::ImmediateOutOfRange)?,
                    left,
                ),
                (GprWidth::W8 | GprWidth::W16, _) => {
                    return Err(GprError::Unsupported("8- and 16-bit compares"));
                }
            },
            GprInst::Test { width, left, right } => match width {
                GprWidth::W64 => encoder.testq_rr(right, left),
                GprWidth::W32 => encoder.testl_rr(right, left),
                GprWidth::W8 | GprWidth::W16 => {
                    return Err(GprError::Unsupported("8- and 16-bit tests"));
                }
            },
            GprInst::Load {
                width,
                dst,
                base,
                disp,
            } => match width {
                GprWidth::W64 => encoder.movq_mr(disp, base, dst),
                GprWidth::W32 => encoder.movl_mr(disp, base, dst),
                GprWidth::W8 => encoder.movzbl_mr(disp, base, dst),
                GprWidth::W16 => encoder.movzwl_mr(disp, base, dst),
            },
            GprInst::Store {
                width,
                src,
                base,
                disp,
            } => match width {
                GprWidth::W64 => encoder.movq_rm(src, disp, base),
                GprWidth::W32 => encoder.movl_rm(src, disp, base),
                GprWidth::W8 => encoder.movb_rm(src, disp, base),
                GprWidth::W16 => encoder.movw_rm(src, disp, base),
            },
            GprInst::LoadExtend {
                from,
                to,
                sign,
                dst,
                base,
                disp,
            } => match (from, to, sign) {
                (GprWidth::W8, GprWidth::W32, true) => encoder.movsbl_mr(disp, base, dst),
                (GprWidth::W16, GprWidth::W32, true) => encoder.movswl_mr(disp, base, dst),
                (GprWidth::W32, GprWidth::W64, true) => encoder.movslq_mr(disp, base, dst),
                (GprWidth::W8, GprWidth::W64, true) => encoder.movsbq_mr(disp, base, dst),
                (GprWidth::W16, GprWidth::W64, true) => encoder.movswq_mr(disp, base, dst),
                (GprWidth::W8, GprWidth::W32, false) => encoder.movzbl_mr(disp, base, dst),
                (GprWidth::W16, GprWidth::W32, false) => encoder.movzwl_mr(disp, base, dst),
                (GprWidth::W8, GprWidth::W64, false) => encoder.movzbq_mr(disp, base, dst),
                (GprWidth::W16, GprWidth::W64, false) => encoder.movzwq_mr(disp, base, dst),
                _ => {
                    return Err(GprError::Unsupported("this extension form"));
                }
            },
            GprInst::LoadIndexed {
                width,
                dst,
                base,
                index,
                scale,
                disp,
            } => match width {
                GprWidth::W64 => encoder.movq_mr_index(disp, base, index, scale, dst),
                GprWidth::W32 => encoder.movl_mr_index(disp, base, index, scale, dst),
                GprWidth::W8 => encoder.movzbl_mr_index(disp, base, index, scale, dst),
                GprWidth::W16 => encoder.movzwl_mr_index(disp, base, index, scale, dst),
            }
            .map_err(GprError::Address)?,
            GprInst::StoreIndexed {
                width,
                src,
                base,
                index,
                scale,
                disp,
            } => match width {
                GprWidth::W64 => encoder.movq_rm_index(src, disp, base, index, scale),
                GprWidth::W32 => encoder.movl_rm_index(src, disp, base, index, scale),
                GprWidth::W8 | GprWidth::W16 => {
                    return Err(GprError::Unsupported(
                        "a narrow indexed store is not emitted",
                    ));
                }
            }
            .map_err(GprError::Address)?,
            GprInst::FrameEnter { frame_size } => {
                if !frame_size.is_multiple_of(16) {
                    return Err(GprError::UnalignedFrame(frame_size));
                }
                let size =
                    i32::try_from(frame_size).map_err(|_| GprError::FrameOutOfRange(frame_size))?;
                encoder.push_r(Gpr::Rbp);
                encoder.movq_rr(Gpr::Rsp, Gpr::Rbp);
                encoder.subq_ir(size, Gpr::Rsp);
            }
            GprInst::FrameLeave => {
                encoder.movq_rr(Gpr::Rbp, Gpr::Rsp);
                encoder.pop_r(Gpr::Rbp);
            }
            GprInst::SlowExit(reason) => {
                let site = encoder.jmp_rel32();
                slow_exits.push(SlowBranch {
                    reason,
                    branch_offset: site.branch_offset,
                    disp32_offset: site.disp32_offset,
                    next_ip_offset: site.next_ip_offset,
                    target: None,
                });
            }
            GprInst::Call(target) => match target {
                CallTarget::Reg(register) => encoder.call_r(register),
                CallTarget::Addr { base, disp } => encoder.call_m(disp, base),
                CallTarget::Index {
                    base,
                    index,
                    scale,
                    disp,
                } => encoder
                    .call_m_index(disp, base, index, scale)
                    .map_err(GprError::Address)?,
            },
            GprInst::Branch { condition, target } => {
                let site = encoder.jcc_rel32_cond(condition);
                fixups.push(Fixup {
                    label: target,
                    disp32_offset: site.disp32_offset,
                    next_ip_offset: site.next_ip_offset,
                    branch_offset: site.branch_offset,
                });
            }
            GprInst::Jump { target } => {
                let site = encoder.jmp_rel32();
                fixups.push(Fixup {
                    label: target,
                    disp32_offset: site.disp32_offset,
                    next_ip_offset: site.next_ip_offset,
                    branch_offset: site.branch_offset,
                });
            }
            GprInst::Ret => encoder.ret(),
        }
    }

    let mut bytes = encoder.into_bytes();
    let mut branch_sites = Vec::with_capacity(fixups.len());
    for fixup in fixups {
        let target = *labels
            .get(&fixup.label)
            .ok_or(GprError::MissingLabel(fixup.label.0))?;
        patch_rel32(
            &mut bytes,
            fixup.disp32_offset,
            fixup.next_ip_offset,
            target,
        )
        .map_err(|_| GprError::BranchOutOfRange)?;
        branch_sites.push((fixup.label, fixup.branch_offset, target));
    }
    Ok(EncodedGpr {
        bytes,
        labels: labels.into_iter().collect(),
        branch_sites,
        slow_exits,
    })
}

impl EncodedGpr {
    /// Whether every emitted slow exit already names a host target.
    #[must_use]
    pub fn is_fully_linked(&self) -> bool {
        self.slow_exits.iter().all(|branch| branch.target.is_some())
    }

    /// Link every slow exit to one host slow-path entry. The displacement is
    /// checked before it is written; on error the bytes and targets are left
    /// unchanged.
    #[must_use = "link errors are returned, not logged"]
    pub fn link_slow_exits(&mut self, target_offset: usize) -> Result<(), GprError> {
        for branch in &mut self.slow_exits {
            patch_rel32(
                &mut self.bytes,
                branch.disp32_offset,
                branch.next_ip_offset,
                target_offset,
            )
            .map_err(|_| GprError::BranchOutOfRange)?;
            branch.target = Some(target_offset);
        }
        Ok(())
    }
}

/// The prologue instruction for a frame plan, or an explicit alignment or
/// displacement error.
#[must_use = "frame entry errors are returned, not logged"]
pub fn frame_enter(frame_size: u32) -> Result<GprInst, GprError> {
    if !frame_size.is_multiple_of(16) {
        return Err(GprError::UnalignedFrame(frame_size));
    }
    if i32::try_from(frame_size).is_err() {
        return Err(GprError::FrameOutOfRange(frame_size));
    }
    Ok(GprInst::FrameEnter { frame_size })
}

/// The matching leave for [`frame_enter`]. Add [`GprInst::Ret`] to return.
#[must_use]
pub const fn frame_leave() -> GprInst {
    GprInst::FrameLeave
}

/// Prologue and leave for one resolved [`FramePlan`]. The frame size includes
/// the outgoing call-argument area and the caller header alignment.
#[must_use = "frame errors are returned, not logged"]
pub fn frame_code(plan: &FramePlan) -> Result<(GprInst, GprInst), GprError> {
    Ok((frame_enter(plan.frame_size)?, frame_leave()))
}

/// Resolve one [`FramePlan`] access to the frame-pointer displacement the
/// encoder accepts. Both x86-64 base kinds use the frame pointer.
#[must_use = "frame access errors are returned, not logged"]
pub fn stack_address(plan: &FramePlan, index: usize) -> Result<StackAddress, GprError> {
    plan.accesses
        .get(index)
        .copied()
        .ok_or(GprError::MissingAccess(index))
}

/// A spill or reload from one resolved access. The caller supplies the access
/// width because [`FramePlan`] records addresses, not widths.
#[must_use]
pub fn stack_load(width: GprWidth, dst: Gpr, address: StackAddress) -> GprInst {
    GprInst::Load {
        width,
        dst,
        base: address_base(address),
        disp: address.offset_from_fp,
    }
}

/// A store into one resolved access.
#[must_use]
pub fn stack_store(width: GprWidth, src: Gpr, address: StackAddress) -> GprInst {
    GprInst::Store {
        width,
        src,
        base: address_base(address),
        disp: address.offset_from_fp,
    }
}

const fn address_base(address: StackAddress) -> Gpr {
    match address.base {
        AddressBase::FramePointer | AddressBase::ExtendedFramePointer => Gpr::Rbp,
    }
}

/// An ABI call from a placed `CCallee`. Only a GP register, a base plus a
/// signed 32-bit displacement, and a legal base-index address are accepted;
/// immediate, big-immediate, and base-less address forms are refused because
/// they need materialization this phase does not emit.
#[must_use = "callee errors are returned, not logged"]
pub fn call_inst(callee: CCallee) -> Result<GprInst, GprError> {
    let register = |tmp: crate::air::Tmp| {
        if tmp.bank != Bank::Gp {
            return Err(GprError::Unsupported("callee bank"));
        }
        gpr_from_index(tmp.index)
    };
    match callee {
        CCallee::Tmp { tmp, width: 8 } => Ok(GprInst::Call(CallTarget::Reg(register(tmp)?))),
        CCallee::Tmp { .. } => Err(GprError::Unsupported("callee width")),
        CCallee::Addr { base, offset } => {
            let base = register(base)?;
            let disp = i32::try_from(offset).map_err(|_| GprError::ImmediateOutOfRange)?;
            Ok(GprInst::Call(CallTarget::Addr { base, disp }))
        }
        CCallee::Index {
            base,
            index,
            scale,
            offset,
        } => {
            let base = register(base)?;
            let index = register(index)?;
            if index == Gpr::Rsp {
                return Err(GprError::Address(AddressError::IndexRegister));
            }
            if !matches!(scale, 1 | 2 | 4 | 8) {
                return Err(GprError::Address(AddressError::Scale { scale }));
            }
            let disp = i32::try_from(offset).map_err(|_| GprError::ImmediateOutOfRange)?;
            Ok(GprInst::Call(CallTarget::Index {
                base,
                index,
                scale,
                disp,
            }))
        }
        CCallee::BigImm { .. } | CCallee::Imm | CCallee::Address => {
            Err(GprError::Unsupported("callee form"))
        }
    }
}

#[cfg(test)]
mod tests;
