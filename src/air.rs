// SPDX-License-Identifier: BSD-3-Clause
//! Temporary liveness for Air, the machine-level IR of the B3/FTL JIT.
//!
//! Blocks are a straight sequence and successors are indices into that
//! sequence. The solver is the backward fixed point from WTF `Liveness`:
//! a block's live-out is the union of its successors' live-ins plus late
//! uses of its terminal, and live-in applies early/late uses and defs at
//! instruction boundaries. GP and FP temporaries stay in separate banks
//! unless the analysis is unified.
//!
//! [`build_interference`] turns that liveness into the undirected register
//! interference graph the allocator colors. A def interferes with the other
//! values live at its boundary, and two values that pass through a boundary
//! interfere with each other. A coalescable move does not connect its source
//! to its destination. [`color`] then assigns one bank: precolored physical
//! registers keep their numbers, other temporaries take the first free
//! palette register, and a move prefers its partner's register. Temporaries
//! that do not fit are reported as spills. [`assign_spills`] then gives each
//! spill a frame offset. Locked slots are placed first and every spill stays
//! off them. Overlapping live ranges stay disjoint, and ranges that do not
//! overlap may share addresses. The frame is aligned.
//! [`plan_spill_fills`] schedules a fill before each spilled use and a spill
//! after each spilled def. Early and late roles stay on their own points
//! unless the memory move has to cross the instruction. GP and FP are planned
//! separately, and each move uses its slot's byte size.
//! [`plan_shuffle`] orders a simultaneous set of register and stack-slot
//! copies. Chains run backwards, and a cycle parks one value in a scratch
//! register of the same bank. A stack-to-stack copy uses a scratch register,
//! and a cycle of those copies keeps a second one. [`allocate`] runs coloring,
//! spill assignment, and the spill/fill plan for both banks of one procedure.
//! Precolored registers stay fixed, a scratch mention is not stored, and the
//! two banks do not share addresses or a locked slot. [`verify_allocation`]
//! checks a finished plan against interference without rerunning that
//! allocator. Interfering
//! temporaries in one bank do not share a register, precolored registers stay
//! fixed, each temporary stays in its bank, spills match their slots and
//! mentions, interfering spills do not alias, and every live temporary is
//! colored or spilled. [`rewrite_spills`] lowers that plan to per-instruction
//! loads and stores. Each spilled mention takes the first free physical
//! scratch of its bank, a tied use and def keep that scratch, and the fills
//! or spills at one point are one parallel shuffle. A live physical operand,
//! a tied role, a bank, a width, or an alignment this subset cannot move is
//! refused, as are rematerialization, an in-place stack operand, and a stack
//! scratch. [`plan_callee_saves`] then records the Linux x86-64 callee saves
//! that coloring or that rewrite clobbers, including a scratch that no
//! temporary was assigned. One save covers the procedure, and each block
//! with no successor restores it. A locked slot of that area's size is
//! reused, so the saves sit in the region placed before spills; otherwise
//! the area is placed below them. The slots are aligned, disjoint from
//! spills, and rejected when the register or the frame is outside this
//! subset. [`layout_frame`] then adds the outgoing call-argument area
//! below that local frame. Each spill, locked slot, callee save, and call
//! argument becomes an x86-64 frame-pointer address. The area and the
//! final frame stay aligned with the caller header. A displacement that
//! does not fit in 32 bits, a call argument that walks out of the reserved
//! area, and a partial zero-def of a wider spill are rejected.
//! [`place_c_call`] places scalar Linux x86-64 System V arguments and
//! results for that area. The [`aarch64`] submodule owns the Darwin ARM64
//! register file, frame and checked lowering for the same Air procedures.
//! On System V the first six integer arguments and the first
//! eight scalar floating-point arguments use registers. Further arguments
//! use 8-byte stack slots, which [`layout_frame`] resolves.
//!
//! On Linux x86-64, [`encode_gpr`] turns the covered GPR, scalar-double, and
//! 128-bit vector instruction list into checked bytes with resolved labels and
//! unlinked host slow exits, and [`lower_procedure`] builds that list from an
//! allocation, using [`resolve_tmp`] for GP and FP colors and spills and
//! [`frame_code`] for the resolved frame. [`plan_call`] stages scalar and
//! vector call arguments, spills preserved caller registers, and emits the
//! call, while [`simulate_call`] checks mixed GP/XMM arguments, composite
//! returns, nested callback records, and caller-state recovery instead of
//! executing code. [`decode_program`] reads the bytes back independently, and
//! [`Machine`] is a bounded architectural model used to execute either list
//! and compare intended results without running encoded memory. Vector forms
//! are guarded by [`SSE2_AVAILABLE`] and refuse unimplemented lane or compare
//! shapes explicitly.
//! [`marshal_c_call`] orders copies into those places when the sources
//! can alias. Vectors, a tuple other than the rax and rdx pair, and any
//! other convention are rejected. [`build_c_call`] lists that call for
//! the allocator: the callee, then rax, rdx, and xmm0 as defs, then each
//! register argument as a use. Late clobbers are the scalar caller-saves
//! except those three results. Stack arguments stay on the plan.
//! [`lower_c_call`] lowers one straight-line scalar pseudo-call into
//! those moves and that patch. Virtual sources store stack arguments
//! before argument registers. A hardware register or a stack slot source
//! is one simultaneous shuffle, including a cycle and a stack destination.
//! A scratch that is a source or a destination of those copies is not
//! used. An integer immediate that fits in a signed 32-bit form moves
//! directly at the argument width. A wider integer is materialized with
//! `BigImm` into a temporary and then moved. A bad immediate is refused
//! before any move is produced. A callee, an address base, or either
//! register of a base-index callee that an argument move would replace is
//! copied to a fresh temporary first, including when no scratch remains
//! and a stack argument reuses that register. The scale and the
//! displacement stay on the callee. Lowering does not emit code.
//! [`encode_c_call`] writes only the x86-64 `call` (`FF /2`) for a
//! hardware GP register, a base plus a displacement, or a base-index
//! address. It returns those bytes and does not allocate executable
//! memory. A big immediate, a register that is not a hardware GP, and a
//! displacement that does not fit are rejected. `CCallSpecial::generate`
//! does not emit an index callee; the bytes still record that instruction.
//!
//! ```
//! use jsc_rs::air::{analyze, Block, Code, Inst, Mention, Options, Role, Tmp};
//! let tmp = Tmp::gp(0);
//! let code = Code {
//!     blocks: vec![
//!         Block {
//!             insts: vec![Inst::mentions([Mention::new(tmp, Role::Def)])],
//!             successors: vec![1],
//!         },
//!         Block {
//!             insts: vec![Inst::mentions([Mention::new(tmp, Role::Use)])],
//!             successors: vec![],
//!         },
//!     ],
//! };
//! let live = analyze(&code, Options::default())?;
//! assert!(live.blocks[0].live_in.is_empty());
//! assert!(live.blocks[1].live_in.contains(&tmp));
//! # Ok::<(), jsc_rs::air::Error>(())
//! ```

pub mod aarch64;

mod allocate;
mod callee;
mod ccall;
mod color;
mod frame;
mod interference;
mod liveness;
mod rewrite;
mod role;
mod shuffle;
mod spill;
mod spill_plan;
mod verify;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod x86_64;

/// The Air GPR lowering names physical registers and condition codes, so the
/// checked Baseline types are part of its public surface.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use crate::baseline::x86_64::{AddressError, Condition, Gpr, Xmm};
pub use allocate::{
    AllocateError, AllocateOptions, Allocation, BankAllocation, BankBudget, allocate,
};
pub use callee::{
    CalleeError, CalleeRestore, CalleeSave, CalleeSavePlan, LINUX_X64_CALLEE_SAVES,
    callee_save_area, plan_callee_saves,
};
pub use ccall::{
    CCALL_CLOBBERS_FP, CCALL_CLOBBERS_GP, CCALL_ROLE_WIDTH, CCALL_SCRATCH_GPR, CCallArg,
    CCallArguments, CCallError, CCallInst, CCallLowering, CCallMove, CCallMoves, CCallOperand,
    CCallPlan, CCallResults, CCallSource, CCallee, CPlace, CRegOperand, CReturn, CValue,
    CallingConvention, EncodeFault, FP_ARGUMENT_REGISTERS, GP_ARGUMENT_REGISTERS, ImmForm,
    IndexFormError, MAX_C_ARGUMENTS, RETURN_FPR, RETURN_GPR, RETURN_GPR2, SCALAR_CALLER_SAVES_FP,
    SCALAR_CALLER_SAVES_GP, build_c_call, c_call_result, call_arg_accesses, check_c_call,
    encode_c_call, lower_c_call, marshal_c_call, place_c_call,
};
pub use color::{ColorError, ColorOptions, Coloring, MAX_PALETTE, MAX_PRECOLORED, color};
pub use frame::{
    AddressBase, FrameError, FramePlan, PlacedRegion, RegionKind, StackAccess, StackAddress,
    conservative_call_arg_bytes, layout_frame,
};
pub use interference::{
    Graph, Interference, InterferenceError, MAX_GRAPH_EDGES, MAX_GRAPH_VERTICES, build_interference,
};
pub use liveness::{
    BlockLiveness, Error, Liveness, MAX_BLOCKS, MAX_INSTS, MAX_OPERANDS, MAX_TMP_INDEX, Options,
    Storage, analyze,
};
pub use rewrite::{
    InstSpill, OperandReg, RewriteError, SpillMoves, SpillRewrite, Transfer, rewrite_spills,
};
pub use role::{Bank, Role, Temperature, Timing};
pub use shuffle::{
    MAX_SCRATCHES, MAX_SHUFFLE_COPIES, ParallelCopy, ShuffleError, ShuffleLoc, ShufflePlan,
    ShuffleScratch, ShuffleStep, StepKind, plan_shuffle,
};
pub use spill::{
    CALLER_FRAME_AND_PC_BYTES, Frame, LockedSlot, MAX_PINNED_SLOTS, PinnedSlot,
    STACK_ADJUSTMENT_FOR_ALIGNMENT, STACK_ALIGNMENT_BYTES, SpillError, SpillOptions, SpillSlot,
    SpillSpec, alignment_for_size, assign_spills, spill_slot_size,
};
pub use spill_plan::{
    FixKind, Fixup, SpillPlan, SpillPlanError, interval_for_spill, plan_spill_fills,
};
pub use verify::{AllocationFault, verify_allocation};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use x86_64::{
    AllocatedInst, CallArgument, CallError, CallObservation, CallSequence, CallSource, CallTarget,
    CallbackRecord, CmpsdPredicate, DecodeError, DeoptState, DivideKind, EncodedGpr, FpOperand,
    GprError, GprInst, GprOperand, GprWidth, Label, LaneOp, LaneWidth, MAX_CALL_DEPTH,
    MAX_CALLBACK_RECORDS, MAX_DECODED_BYTES, MODEL_MAX_STEPS, MODEL_MEMORY_WINDOW, Machine,
    ModelError, ModelFlags, Place, ProcedureError, SSE2_AVAILABLE, ShiftCount, ShiftKind,
    SlowBranch, SlowExit, VecArithOp, VecCompareKind, VecLogicalOp, VecOperand, VecShiftCount,
    VecShiftKind, call_inst, decode_program, encode_gpr, frame_code, frame_enter, frame_leave,
    gpr_from_index, lower_procedure, plan_call, resolve_tmp, simulate_call, stack_address,
    stack_load, stack_store, xmm_from_index,
};

use std::collections::BTreeSet;

/// One bank of Air's temporary space. The index is the caller's absolute
/// index in that bank, covering fixed registers and unallocated temps alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tmp {
    pub bank: Bank,
    pub index: u32,
}

impl Tmp {
    pub const fn gp(index: u32) -> Self {
        Self {
            bank: Bank::Gp,
            index,
        }
    }

    pub const fn fp(index: u32) -> Self {
        Self {
            bank: Bank::Fp,
            index,
        }
    }
}

impl std::fmt::Display for Tmp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self.bank {
            Bank::Gp => "gp",
            Bank::Fp => "fp",
        };
        write!(f, "{name}{}", self.index)
    }
}

/// A temporary mentioned with an [`Role`]. Address forms are already lowered:
/// a base or index temporary is a [`Role::Use`], which is what Air reports
/// for the temporaries inside an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mention {
    pub tmp: Tmp,
    pub role: Role,
}

impl Mention {
    pub const fn new(tmp: Tmp, role: Role) -> Self {
        Self { tmp, role }
    }
}

/// One Air instruction, reduced to the roles liveness reads.
///
/// `early_clobbers` are `extraEarlyClobberedRegs` (early defs). `late_clobbers`
/// are `extraClobberedRegs` (late defs). A clobber kills the whole temporary.
///
/// `coalescable_move` marks a register copy (`Move` / `Move32` and the float
/// moves). Its late def does not interfere with its early-use source. Any
/// other shape is rejected by [`build_interference`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inst {
    pub mentions: Vec<Mention>,
    pub early_clobbers: Vec<Tmp>,
    pub late_clobbers: Vec<Tmp>,
    pub coalescable_move: bool,
}

impl Inst {
    pub fn mentions(mentions: impl IntoIterator<Item = Mention>) -> Self {
        Self {
            mentions: mentions.into_iter().collect(),
            early_clobbers: Vec::new(),
            late_clobbers: Vec::new(),
            coalescable_move: false,
        }
    }

    /// Early use of `src`, late def of `dst`, coalescable like Air `Move`.
    pub fn coalescable_move(src: Tmp, dst: Tmp) -> Self {
        Self::coalescable(src, dst, Role::Def)
    }

    /// Same copy with a zero-extending def, like Air `Move32`.
    pub fn coalescable_zmove(src: Tmp, dst: Tmp) -> Self {
        Self::coalescable(src, dst, Role::ZDef)
    }

    fn coalescable(src: Tmp, dst: Tmp, def: Role) -> Self {
        Self {
            mentions: vec![Mention::new(src, Role::Use), Mention::new(dst, def)],
            early_clobbers: Vec::new(),
            late_clobbers: Vec::new(),
            coalescable_move: true,
        }
    }

    pub fn pad() -> Self {
        Self::mentions([])
    }

    pub fn with_early_clobbers(mut self, tmps: impl IntoIterator<Item = Tmp>) -> Self {
        self.early_clobbers.extend(tmps);
        self
    }

    pub fn with_late_clobbers(mut self, tmps: impl IntoIterator<Item = Tmp>) -> Self {
        self.late_clobbers.extend(tmps);
        self
    }
}

/// A block id is the index of the block in [`Code::blocks`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub insts: Vec<Inst>,
    pub successors: Vec<u32>,
}

impl Block {
    pub fn new(
        insts: impl IntoIterator<Item = Inst>,
        successors: impl IntoIterator<Item = u32>,
    ) -> Self {
        Self {
            insts: insts.into_iter().collect(),
            successors: successors.into_iter().collect(),
        }
    }
}

/// The whole procedure. Every index in `blocks` is a real block, including
/// blocks the entry cannot reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Code {
    pub blocks: Vec<Block>,
}

impl Code {
    pub fn new(blocks: impl IntoIterator<Item = Block>) -> Self {
        Self {
            blocks: blocks.into_iter().collect(),
        }
    }
}

/// Live temporaries at one instruction boundary.
///
/// Boundary `i` sits before instruction `i`. The last boundary sits after the
/// terminal. `live` is the allocator's set at that point: uses recorded here
/// are already included, and defs recorded here are not yet removed. Removing
/// `boundaries[0].defs` from `boundaries[0].live` yields the block's live-in.
///
/// Air places the late roles of instruction `i` and the early roles of
/// instruction `i + 1` on the same boundary, and a def hides a use of the
/// same temporary there. `padInterference` inserts an empty instruction
/// between a late use or def and a following early def so those roles stay
/// ordered. [`Inst::pad`] is that separator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Boundary {
    pub uses: BTreeSet<Tmp>,
    pub defs: BTreeSet<Tmp>,
    pub live: BTreeSet<Tmp>,
}

#[cfg(test)]
mod tests;
