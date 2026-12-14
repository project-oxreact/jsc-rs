// SPDX-License-Identifier: BSD-3-Clause
//! Checked AArch64 code generation for the Air machine IR.
//!
//! The backend is split so each layer can be checked on its own:
//!
//! * [`encoding`] turns one instruction into a checked 32-bit word and
//!   resolves branch labels before it produces little-endian bytes. Nothing
//!   is executed and no executable memory is allocated.
//! * [`registers`] records the Darwin ARM64 register file, the caller- and
//!   callee-saved sets and the default allocator palette.
//! * [`frame`] lays out the AAPCS64 frame and its prologue and epilogue.
//! * [`lower`] lowers allocated Air arithmetic, control, memory, floating
//!   point and ABI calls to bytes.
//!
//! The forms follow the Arm Architecture Reference Manual. The pinned JSC
//! ARM64 assembler and Air lowering were consulted for the shapes and the
//! call convention; see `air/WEBKIT-LICENSES` for those notices. The code in
//! this module is original jsc-rs work under BSD-3-Clause.

mod allocate;
mod call;
mod decoder;
mod edge;
mod encoding;
mod frame;
mod hot;
mod link;
mod lower;
mod registers;
mod relocate;
mod schedule;
mod select;
mod ssa;
mod unwind;

pub use allocate::{allocate_procedure, allocate_with_options, options, validate_options};
pub use call::{
    ArgPlace, CallArg, CallError, CallOp, CallPlan, CallResult, CallValue, MAX_CALL_ARGS,
    MAX_CALL_OP_ARGS, lower_call,
};
pub use decoder::{DecodeError, Decoded, Flags, Machine, RunError, Stop, decode, decode_word};
pub use edge::{EdgeError, EdgeMove, EdgePlan, plan_edge_moves};
pub use frame::{
    FrameError, FramePlan, MAX_FRAME_BYTES, SaveSlot, plan_frame, plan_frame_full,
    plan_frame_with_areas, plan_frame_with_call_area,
};
pub use hot::{
    EdgeWeight, HotBlockPlan, HotError, HotLayout, HotMetrics, HotOptions, hot_edges, hot_layout,
};
pub use link::{
    BranchClass, BranchForm, BranchPlan, BranchRecord, DirectCall, Island, IslandEdge,
    IslandEdgeKind, IslandError, IslandLinkError, IslandPlan, LinkError, LinkInput, LinkOptions,
    Linked, LiteralRecord, LocalVeneerRecord, Origin, RegisterLocation, Relocation, RelocationKind,
    StackMap, VeneerRecord, conditional_expansion, layout_blocks, link, link_islands, link_layout,
    link_with_options, plan_branch, plan_islands, relax_linked, validate_islands, validate_linked,
    verify_branch_forms, verify_tables, verify_veneers,
};
pub use lower::{
    AdrRecord, AirBlock, AirInst, Allocated, JumpTable, LinkedJumpTable, LowerError, Lowering, Op,
    Procedure, lower,
};
pub use registers::{
    CALLEE_SAVED_FP, CALLEE_SAVED_GPR, CALLER_SAVED_FP, CALLER_SAVED_GPR, DEFAULT_FP_PALETTE,
    DEFAULT_GP_PALETTE, FP, LR, PLATFORM, SCRATCH0, SCRATCH1, SP, is_allocatable_fp,
    is_allocatable_gpr, is_callee_saved_fp, is_callee_saved_gpr,
};
pub use relocate::{
    RelocationError, ResolvedPatch, SymbolBinding, apply_symbol_bindings, plan_symbol_bindings,
};
pub use schedule::{
    PlacedLiteral, PlacedTrampoline, PlacedVeneer, ScheduleError, ScheduleOptions, ScheduleWindow,
    Scheduled, VeneerKind, schedule_blocks, schedule_lowering, validate_adr_ranges,
};
pub use select::{SelectError, Selected, select_b3, select_b3_cfg};
pub use ssa::{SsaBlock, SsaError, SsaFunction, SsaPhi, SsaTerm, select_ssa};
pub use unwind::{
    ExceptionInterval, FrameStackMap, UnwindError, UnwindInterval, UnwindPlan, derive_unwind,
    interval_at, interval_saves, intervals_are_bounded, remap_unwind, validate_unwind,
};

pub use encoding::{
    Assembler, Condition, EncodeError, GPR_COUNT, RET, VECTOR_COUNT, add_imm, add_reg, and_reg,
    asr_imm, b, b_cond, bl, blr, br, cbz, cmp_imm, cmp_reg, csel, eor_reg, fabs_double,
    fadd_double, fcmp_double, fcvtzs_gpr, fdiv_double, fmov_double, fmov_double_from_gpr,
    fmov_gpr_from_double, fmul_double, fneg_double, fsqrt_double, fsub_double, invert, ldp,
    ldp_double, ldp_fp_lr_postindex, ldr_double, ldr_gpr, ldr_literal, ldr_signed, ldur_gpr,
    lsl_imm, lsr_imm, mov_imm, mov_reg, mov_sp_from, movk, movz, mul_reg, mvn_reg, neg_reg,
    orr_reg, scvtf_double, sdiv_reg, stp, stp_double, stp_fp_lr_preindex, str_double, str_gpr,
    stur_gpr, sub_imm, sub_reg, sxtw, udiv_reg, uxtw,
};

#[cfg(test)]
mod tests;
