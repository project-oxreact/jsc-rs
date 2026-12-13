// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGArithMode.h,DFGNodeFlags.h,DFGGraph.h,
//     DFGPredictionPropagationPhase.cpp,DFGFixupPhase.cpp,DFGByteCodeParser.cpp,
//     DFGSpeculativeJIT.cpp}
//   Source/JavaScriptCore/bytecode/{ArithProfile.h,SpeculatedType.h}
//   Source/JavaScriptCore/parser/ResultType.h
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! Data-flow graph arithmetic result prediction and a minimal straight-line
//! graph for `op_add`/`op_sub`.
//!
//! This module ports the part of JavaScriptCore's DFG tier that predicts the
//! *result* of an addition from the interpreter's real [`BinaryArithProfile`](crate::baseline::BinaryArithProfile)
//! observations (and, where the original has them, the static operand types):
//!
//! - [`ArithMode`] (`dfg/DFGArithMode.h`) classifies the integer mode of an
//!   arithmetic node: `CheckOverflow` for checked Int32 addition,
//!   `DoOverflow` when the result must be widened to a double (or Int52),
//!   `Unchecked` when no hardware check is needed;
//! - [`NodeFlags`] (`dfg/DFGNodeFlags.h`) are the result-behaviour bits the
//!   bytecode parser merges from `makeSafe()` — double result, Int32
//!   overflow in the baseline, negative zero, non-numeric and heap BigInt
//!   results — plus the bytecode backward-propagation usage bits that decide
//!   whether Int32 speculation is sound (`nodeCanSpeculateInt32`);
//! - [`SpeculatedType`] (`bytecode/SpeculatedType.h`) is the result
//!   prediction of a node, here restricted to the subsets the prediction
//!   propagation and fixup passes assign to `ValueAdd`/`ArithAdd`;
//! - [`AddResultPrediction`] is the fixup decision for one `op_add` site:
//!   Int32 with overflow check, Int52, double, string concatenation, heap
//!   BigInt addition, or a generic JS value, mirroring
//!   `DFGFixupPhase.cpp`'s `ValueAdd`/`ArithAdd` cases and
//!   `DFGGraph::addSpeculationMode`;
//! - [`SubResultPrediction`] (`sub` module) is the same decision for
//!   `op_sub` (`ValueSub`/`ArithSub`): subtraction never concatenates
//!   strings, so a non-numeric observation coerces to a number instead;
//! - [`DfgGraph`] (`graph` module) builds a minimal node graph for
//!   straight-line `op_enter`/`op_mov`/`op_add`/`op_sub`/`op_ret` with
//!   precise definitions/uses, bytecode origins and attached predictions.
//!
//! Like the baseline port, this is a pure prediction boundary: it consumes
//! profile data produced by `compiler::compile` executions and produces an
//! inspectable plan. It allocates no executable memory, emits no machine
//! code and never changes interpreter behaviour. When a site has no feedback
//! at all, the prediction falls back to the generic JS value path, exactly as
//! the original does when `binaryArithProfileForBytecodeIndex` returns null.

mod arith_mode;
pub mod arm64_numeric;
mod bitnot;
mod bitwise;
mod cfg;
mod div;
mod dominators;
mod eval;
mod eval_heap;
mod frontiers;
mod ftl_transfer;
mod graph;
mod heap;
mod incdec;
mod ir;
mod lognot;
mod loops;
mod mul;
mod negate;
mod node_flags;
mod osr;
mod phis;
mod plan;
mod pow;
mod predict;
mod rem;
mod shifts;
mod speculated_type;
mod sub;
#[cfg(test)]
mod tests;
#[cfg(feature = "dfg-tier")]
mod tier;
mod tonumber;
mod tonumeric;
mod validate;

pub use arith_mode::{
    ArithMode, does_overflow as arith_mode_does_overflow, should_check_negative_zero,
    should_check_overflow, subsumes as arith_mode_subsumes,
};
pub use bitnot::{
    DEFAULT_BITNOT_INSTRUCTION_BUDGET, DEFAULT_BITNOT_SITE_BUDGET, DfgBitNotPlan, DfgBitNotSite,
    OP_BITNOT, bitnot_backward_flags, lower_bitnot_instruction, lower_block_bitnots,
    lower_function_bitnots, lower_script_bitnots, lower_stream_bitnots,
    lower_stream_bitnots_with_budget, predict_bitnot,
};
pub use bitwise::{
    BitOp, DEFAULT_BITWISE_INSTRUCTION_BUDGET, DEFAULT_BITWISE_SITE_BUDGET, DfgBitwisePlan,
    DfgBitwiseSite, OP_BITAND, OP_BITOR, OP_BITXOR, bitwise_backward_flags,
    bitwise_speculates_int32, lower_bitwise_instruction, lower_block_bitwises,
    lower_function_bitwises, lower_script_bitwises, lower_stream_bitwises,
    lower_stream_bitwises_with_budget, predict_bitwise,
};
pub use cfg::{
    Cfg, CfgBlock, CfgError, build_cfg, build_dfg_cfg, discover_blocks, discover_blocks_for_dfg,
    from_analysis, validate,
};
pub use div::{div_should_speculate_int32, predict_div};
pub use dominators::{
    DominatorError, Dominators, MAX_NODES_FOR_SEMI_NCA, NONE, naive_dominator_sets,
};
pub use eval::{
    DEFAULT_EVAL_STEP_BUDGET, EvalOutcome, EvalTrace, EvalValue, MAX_EVAL_CALL_DEPTH, OsrExitEvent,
    evaluate_compiled_plan, evaluate_compiled_plan_with_heap, evaluate_ssa_graph,
    evaluate_ssa_graph_from_block_with_registers, evaluate_ssa_graph_with_exact_fuel,
    evaluate_ssa_graph_with_heap, evaluate_ssa_graph_with_receiver_and_heap,
};
pub use eval_heap::{
    ArrId, CallableBody, EffectEvent, EvalHeap, HeapArray, HeapObject, NativeEffectKind, ObjId,
    PropertySlot,
};
pub use frontiers::DominanceFrontiers;
pub use ftl_transfer::{
    CheckedFtlTransfer, MAX_TRANSFER_GPRS, MAX_TRANSFER_LOCALS, MAX_TRANSFER_NODES, TransferBlock,
    TransferEdge, TransferEvalOutcome, TransferEvalResult, TransferExit, TransferNode, TransferOp,
    TransferRefusal, TransferRep, TransferStep, evaluate_checked_transfer,
    extract_checked_integer_loop_transfer, extract_checked_integer_transfer,
};
pub use graph::{
    CodeOrigin, ConstantValue, ConvKind, DfgGraph, GraphError, IsPred, LooseEqKind, Node, NodeKind,
    NullishKind, Prediction, RelOp, StrictEqKind, TypeTestKind, build_function_graph, build_graph,
    build_script_graph,
};
pub use heap::{
    AbstractHeap, AbstractHeapKind, ArrayAccessFeedback, ArrayBoundsMode, ArrayMode, ArrayShape,
    CallFeedback, CalleeId, ClobberSet, DfgProfileData, HeapPayload, PropertyAccessFeedback,
    PropertyId, PropertyOffset, PrototypeChainId, StructureId, clobberize,
};
pub use incdec::{
    DEFAULT_INCDEC_INSTRUCTION_BUDGET, DEFAULT_INCDEC_SITE_BUDGET, DfgIncDecPlan, DfgIncDecSite,
    IncDec, OP_DEC, OP_INC, inc_dec_backward_flags, lower_block_incdecs, lower_function_incdecs,
    lower_incdec_instruction, lower_script_incdecs, lower_stream_incdecs,
    lower_stream_incdecs_with_budget, predict_inc_dec, unary_should_speculate_int32,
};
pub use ir::{
    BlockId, ByteOffset, Edge, GraphBudget, HoistedVRegDef, IrBlock, IrBuildError, IrNode, IrOp,
    NodeEffects, NodeId, NodeOrigin, SkipReason, SkippedSite, SsaBuildOutcome, SsaGraph, UseKind,
    VReg, build_function_ssa_graph, build_script_ssa_graph, build_ssa_graph,
    build_ssa_graph_or_skip, build_ssa_graph_with_budget, default_effects, initial_prediction,
};
pub use lognot::predict_logical_not;
pub use loops::{NO_LOOP, NaturalLoop, NaturalLoops};
pub use mul::{mul_should_speculate_int32, predict_mul};
pub use negate::{
    DEFAULT_NEGATE_INSTRUCTION_BUDGET, DEFAULT_NEGATE_SITE_BUDGET, DfgNegatePlan, DfgNegateSite,
    OP_NEGATE, lower_block_negates, lower_function_negates, lower_negate_instruction,
    lower_script_negates, lower_stream_negates, lower_stream_negates_with_budget,
    negate_backward_flags, predict_negate, unary_should_speculate_int52,
};
pub use node_flags::{NodeFlags, RareCaseProfilingSource};
pub use osr::{
    CompilationState, CompileOutcome, CompiledDfgPlan, InvalidationReason, OsrExitDescriptor,
    OsrExitTable, OsrValidationError, PlanCompileError, SpeculationGuardKind, ValueRecovery,
    build_osr_exit_descriptors, validate_osr_table,
};
pub use phis::{
    DefSource, PhiInput, PhiPlacement, PhiPlan, PhiWithInputs, PlanPhisError, local_def_blocks,
    phi_inputs, plan_block_phi_inputs, plan_block_phis, plan_phis, plan_phis_live_in,
};
pub use plan::{
    CheckEliminationReport, CseReport, DfgPlan, ExitKind, ExitProfile, FoldReport, LicmReport,
    PlanError, PlanReport, inject_exit_profile, perform_backwards_propagation,
    perform_constant_folding, perform_cse_and_guard_elimination, perform_dce, perform_fixup,
    perform_fixup_with_profiles, perform_licm, perform_prediction_propagation,
    perform_redundant_check_elimination, perform_strength_reduction,
};
pub use pow::{
    DfgPowPlan, DfgPowSite, OP_POW, lower_block_pows, lower_function_pows, lower_pow_instruction,
    lower_script_pows, lower_stream_pows, predict_pow,
};
pub use predict::{
    AddOperandSpeculation, AddResultPrediction, DfgAddPlan, DfgAddSite, DfgError, ProfileSupport,
    ResultKind, SubResultPrediction, add_should_speculate_int52, add_speculation_mode,
    binary_arith_should_speculate_heap_bigint, double_is_int52, double_to_int52, int52_overflow_of,
    lower_add_instruction, lower_function_adds, lower_script_adds, lower_stream_adds,
    make_safe_flags, make_safe_uint32_to_number_flags, make_safe_unary_flags,
    make_safe_urshift_flags, operand_predictions, pinned_profiles, predict_add,
    unary_arith_should_speculate_heap_bigint,
};
pub use rem::{mod_should_speculate_int52, predict_mod};
pub use shifts::{
    DEFAULT_SHIFT_INSTRUCTION_BUDGET, DEFAULT_SHIFT_SITE_BUDGET, DfgShiftPlan, DfgShiftSite,
    DfgUnsignedPlan, DfgUnsignedSite, OP_LSHIFT, OP_RSHIFT, OP_UNSIGNED, OP_URSHIFT, ShiftOp,
    is_unsigned as shift_is_unsigned, lower_block_shifts, lower_block_unsigneds,
    lower_function_shifts, lower_function_unsigneds, lower_script_shifts, lower_script_unsigneds,
    lower_shift_instruction, lower_stream_shifts, lower_stream_shifts_with_budget,
    lower_stream_unsigneds, lower_stream_unsigneds_with_budget, lower_unsigned_instruction,
    predict_shift, predict_uint32_to_number, shift_backward_flags, uint32_to_number_backward_flags,
};
pub use speculated_type::SpeculatedType;
pub use sub::{
    DfgSubPlan, DfgSubSite, OP_SUB, lower_block_subs, lower_function_subs, lower_script_subs,
    lower_stream_subs, lower_sub_instruction, predict_sub,
};
#[cfg(feature = "dfg-tier")]
pub use tier::{
    CheckedTransferBackend, CompiledTransferCode, DEFAULT_MAX_EXIT_RETRIES, DfgBackend,
    DfgBlockStats, DfgCompiledCode, DfgEntry, DfgExecution, DfgFrame, DfgPolicy, DfgRefusal,
    DfgStats, DfgTier, ExecutionCounters, ReferenceBackend, ReferenceCode,
    ReferenceTransferCompiler, TransferCompiler, TransferCounters, TransferRun,
    supports_runtime_execution,
};
pub use tonumber::predict_to_number;
pub use tonumeric::predict_to_numeric;
pub use validate::{ValidationError, validate_ssa_graph};
