// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Portions are adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Const32Value.cpp    (Copyright (C) 2015-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Const64Value.cpp    (Copyright (C) 2015-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ConstDoubleValue.cpp (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ConstFloatValue.cpp  (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Common.h           (Copyright (C) 2015-2020 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Value.h / B3Kind.h / B3Opcode.h / B3Type.h / B3Origin.h
//       (Copyright (C) 2015-2023 / 2016-2019 / 2015-2017 / 2015-2016 / 2015 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Procedure.h / B3ProcedureInlines.h / B3SparseCollection.h
//       (Copyright (C) 2015-2023 / 2015 / 2016-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3BasicBlock.{h,cpp}  (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3BasicBlockUtils.h    (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3CFG.h                (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Dominators.h         (Copyright (C) 2015-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3NaturalLoops.h       (Copyright (C) 2017-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ArgumentRegValue.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3CheckValue.{h,cpp} (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Effects.h / B3HeapRange.h (Copyright (C) 2015-2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3MemoryValue.h / B3FenceValue.h (Copyright (C) 2015-2017 / 2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3UpsilonValue.h / B3PatchpointValue.h (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Validate.cpp       (Copyright (C) 2015-2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ReduceStrength.cpp (Copyright (C) 2008-2023 Apple Inc.)
//   Source/JavaScriptCore/b3/B3EliminateDeadCode.cpp (Copyright (C) 2015-2019 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Generate.cpp       (Copyright (C) 2015-2020 Apple Inc.)
//   Source/JavaScriptCore/b3/B3FixSSA.cpp         (Copyright (C) 2016-2019 Apple Inc.)
//   Source/JavaScriptCore/b3/B3BreakCriticalEdges.cpp (Copyright (C) 2016-2018 Apple Inc.)
//   Source/JavaScriptCore/b3/B3SSACalculator.h    (Copyright (C) 2016-2026 Apple Inc.)
//   Source/JavaScriptCore/b3/B3PureCSE.cpp / B3ValueKey.h / B3EliminateCommonSubexpressions.cpp
//       (Copyright (C) 2016-2017 / 2015-2019 / 2016-2026 Apple Inc.)
//   Source/JavaScriptCore/b3/B3EnsureLoopPreHeaders.cpp / B3HoistLoopInvariantValues.cpp
//       (Copyright (C) 2017 Apple Inc.)
//   Source/JavaScriptCore/b3/B3SwitchValue.{h,cpp} / B3SwitchCase.h / B3ExtractValue.h
//       (Copyright (C) 2015-2016 / 2015 / 2019 Apple Inc.)
//   Source/JavaScriptCore/b3/B3LowerMacros.cpp     (Copyright (C) 2015-2020 Apple Inc.)
//   Source/JavaScriptCore/jit/Reg.h              (Copyright (C) 2014-2019 Apple Inc.)
//   Source/JavaScriptCore/runtime/PureNaN.h         (Copyright (C) 2014 Apple Inc.)
//   Source/JavaScriptCore/runtime/MathCommon.{h,cpp} (Copyright (C) 2015-2023 / 2015-2016 Apple Inc.)
//   Source/WTF/wtf/GraphOrdering.h             (Copyright (C) 2026 Apple Inc.)
//   Source/WTF/wtf/Dominators.h                (Copyright (C) 2011-2017 Apple Inc.)
//   Source/WTF/wtf/NaturalLoops.h              (Copyright (C) 2013-2019 Apple Inc.)
// The pinned revision renamed B3Int32Value/B3Int64Value to B3Const32Value/B3Const64Value;
// the same constant-folding operations are ported below. See src/b3/WEBKIT-LICENSES
// for the complete original notices and terms.

//! B3 scalar SSA representation and constant folding.
//!
//! Two layers:
//!
//! - [`value`] / [`procedure`]: the core straight-line scalar value
//!   representation — `Const32/64/Double/Float`, `ArgumentReg`, `Identity`,
//!   binary integer arithmetic (`Add`/`Sub`/`Mul`, chilled `Div`/`Mod`)
//!   and `Return` — with type validation (`Value::typeFor` rules), stable
//!   value ids (`Value::m_index`) and bytecode origins (`B3::Origin`).
//! - The `Const32`/`Const64`/`ConstDouble`/`ConstFloat` fold types: the
//!   `*Constant` operations from the pinned `b3/B3Const*Value.cpp` files,
//!   plus the `chillDiv`/`chillMod`/`rotate*` helpers from `b3/B3Common.h`
//!   and `purifyNaN`/`Math::fMin`/`fMax`/`trunc` from `runtime/`.
//!
//! `Procedure::fold_binary` exercises the folds through the SSA
//! representation. Everything here is pure: no graph beyond one
//! straight-line arena, no procedure blocks, no machine code and no change
//! to execution. Operations the pinned source does not define are refused
//! rather than invented.

pub mod air_select;
mod common;
mod const32;
mod const64;
mod const_double;
mod const_float;
pub mod cse;
pub mod dominators;
pub mod dse;
pub mod eval;
mod float_common;
pub mod licm;
pub mod lowering;
pub mod natural_loops;
pub mod optimize;
pub mod procedure;
pub mod ssa;
pub mod validate;
pub mod value;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub mod x86_64_adapter;

pub use air_select::{
    AirAbiCall, AirAbiCallSpec, AirAddress, AirCompileError, AirCondition, AirIntWidth, AirOp,
    AirOperand, AirPatchpointValue, AirScalarType, AirSelectOptions, AirSelection,
    AirSelectionStats, AirStackmap, AirStackmapEntry, AirStackmapLocation, AirTupleValue,
    AllocatedStackmap, AllocatedStackmapEntry, CompiledAbiCall, CompiledAir, CompiledAirBlock,
    CompiledAirMetrics, CompiledHeapSlot, CompiledHeapSummary, CompiledInstLiveness,
    CompiledStackmap, CompiledStackmapEntry, CompiledStackmapLocation, SelectedAirBlock,
    compile_optimized_b3_to_air, eval_air_selection, eval_air_selection_with_memory,
    select_b3_to_air, select_b3_to_air_with_abi_calls, select_b3_to_air_with_options,
    select_lowering_plan_to_air, select_lowering_plan_to_air_with_abi_calls,
    select_lowering_plan_to_air_with_options,
};
pub use common::{
    chill_div, chill_mod, chill_udiv, chill_umod, count_leading_zeros_i32, count_leading_zeros_i64,
    count_trailing_zeros_i32, count_trailing_zeros_i64, popcount_i32, popcount_i64, rotate_left,
    rotate_right,
};
pub use const_double::ConstDouble;
pub use const_float::ConstFloat;
pub use const32::Const32;
pub use const64::Const64;
pub use cse::{eliminate_common_subexpressions, eliminate_common_subexpressions_with_budget};
pub use dominators::{Dominators, MAX_NODES_FOR_SEMI_NCA, naive_dominator_sets};
pub use dse::{eliminate_dead_stores, eliminate_dead_stores_with_budget};
pub use eval::{
    EvalOutcome, EvalTermination, EvalValue, MAX_EVAL_MEMORY_BYTES, PatchpointEvent, TrapKind,
    eval_procedure, eval_procedure_at_entrypoint, eval_procedure_with_memory,
};
pub use float_common::{P_NAN, P_NAN_BITS, f_max, f_min, purify_nan, purify_nan_f32};
pub use licm::{
    ensure_loop_pre_headers, ensure_loop_pre_headers_with_budget, hoist_loop_invariant_values,
    hoist_loop_invariant_values_with_budget,
};
pub use lowering::{
    LowerBlock, LowerBlockId, LowerOp, LowerPatchpointContract, LowerValueId, LoweringPlan,
    PhiSlotId, optimize_and_prepare_lowering,
};
pub use natural_loops::{CfgEdge, NaturalLoop, NaturalLoops};
pub use optimize::{
    PassRecord, PipelineConfig, PipelineReport, eliminate_dead_code,
    eliminate_dead_code_with_budget, lower_switches_to_branches,
    lower_switches_to_branches_with_budget, optimize_procedure, reduce_strength,
    reduce_strength_with_budget, simplify_cfg, simplify_cfg_with_budget,
};
pub use procedure::{
    CheckFold, CheckedFold, Folded, MAX_ENTRYPOINTS, MAX_SWITCH_CASES, MAX_TUPLE_ELEMENTS,
    Procedure,
};
pub use ssa::fix_ssa;
pub use validate::validate_procedure;
pub use value::{
    BlockId, COMPARE_OPCODES, Effects, GPR_COUNT, GraphOrder, HandleId, HeapRange, Kind,
    MemoryMeta, Mutability, Opcode, Origin, PatchpointMeta, ProcedureId, Reg, Type, Value,
    ValueError, ValueId, VariableId, WorkBudget,
};
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub use x86_64_adapter::{
    X86AdapterCounters, X86AdapterOptions, X86CallSite, X86HeapConfig, X86IntValue, X86LowerError,
    X86LoweredProcedure, X86ModelError, X86ModelOutcome, X86ParityMismatch, X86ParityReport,
    X86SlowExitRecord, compile_b3_to_x86_64, compile_b3_to_x86_64_mixed,
    compile_b3_to_x86_64_with_abi_calls, lower_compiled_air_to_x86_64,
    lower_compiled_air_to_x86_64_with_budget, lower_compiled_air_to_x86_64_with_options,
    run_x86_64_model, run_x86_64_model_with_memory, verify_x86_64_parity,
    verify_x86_64_parity_with_memory,
};

#[cfg(test)]
mod tests;
