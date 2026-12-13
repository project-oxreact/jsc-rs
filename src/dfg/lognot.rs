// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/dfg/{DFGByteCodeParser.cpp (case op_not),
//     DFGFixupPhase.cpp (LogicalNot case),DFGPredictionPropagationPhase.cpp
//     (LogicalNot case)}
// See src/dfg/WEBKIT-LICENSES for complete original notices and terms.

//! DFG logical-not (`!`) prediction for `op_not`.
//!
//! `op_not` always parses to a single `LogicalNot` node (`DFGByteCodeParser`
//! `case op_not`); its result is *always* a boolean (`!x` is true/false by
//! JS truthiness), so the prediction is `SpecBoolean` regardless of operand —
//! the fixup only chooses the operand's use kind by speculation. `op_not` has
//! no profile operands in this engine's schema, so there is no feedback to
//! refine further; unsupported operand shapes still yield the same boolean
//! prediction (the graph declines nothing here — the semantics are total).

use super::node_flags::NodeFlags;
use super::predict::{AddOperandSpeculation, AddResultPrediction, ResultKind};
use super::{ArithMode, SpeculatedType};
use crate::baseline::ResultType;

/// Result prediction for one `LogicalNot` node: always boolean.
#[must_use]
pub fn predict_logical_not(
    _operand_result_type: ResultType,
    _usage: NodeFlags,
) -> AddResultPrediction {
    AddResultPrediction {
        kind: ResultKind::Boolean,
        arith_mode: ArithMode::NotSet,
        result: SpeculatedType::from_bits(SpeculatedType::BOOLEAN),
        flags: NodeFlags::empty(),
        operand_speculation: AddOperandSpeculation::DontSpeculateInt32,
    }
}
