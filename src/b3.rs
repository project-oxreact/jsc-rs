// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Portions are adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Const32Value.cpp    (Copyright (C) 2015-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Const64Value.cpp    (Copyright (C) 2015-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ConstDoubleValue.cpp (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3ConstFloatValue.cpp  (Copyright (C) 2015-2016 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Common.h           (Copyright (C) 2015-2020 Apple Inc.)
//   Source/JavaScriptCore/runtime/PureNaN.h         (Copyright (C) 2014 Apple Inc.)
//   Source/JavaScriptCore/runtime/MathCommon.{h,cpp} (Copyright (C) 2015-2023 / 2015-2016 Apple Inc.)
// The pinned revision renamed B3Int32Value/B3Int64Value to B3Const32Value/B3Const64Value;
// the same constant-folding operations are ported below. See src/b3/WEBKIT-LICENSES
// for the complete original notices and terms.

//! B3 scalar constant-folding foundation.
//!
//! This ports the `*Constant` family of folding operations from the pinned
//! `b3/B3Const32Value.cpp`, `b3/B3Const64Value.cpp`, `b3/B3ConstDoubleValue.cpp`
//! and `b3/B3ConstFloatValue.cpp` (the integer pair historically named
//! `B3Int32Value.cpp`/`B3Int64Value.cpp`), plus the `chillDiv`/`chillMod`/
//! `chillUDiv`/`chillUMod`/`rotateRight`/`rotateLeft` helpers from
//! `b3/B3Common.h` and the `purifyNaN`/`Math::fMin`/`Math::fMax`/`trunc`
//! helpers from `runtime/PureNaN.h` and `runtime/MathCommon.{h,cpp}`.
//!
//! Everything here is pure, typed scalar folding: no graph, no procedure, no
//! machine code and no change to execution. Each operation takes plain
//! `i32`, `i64`, `f32` or `f64` operands and returns either a value or
//! `None` when the upstream fold declines (operand of the wrong type, or a
//! checked integer operation that overflowed). Operations the pinned
//! source does not define (for example a float `mod` fold) are refused
//! rather than invented.

mod common;
mod const32;
mod const64;
mod const_double;
mod const_float;
mod float_common;

pub use common::{chill_div, chill_mod, chill_udiv, chill_umod, rotate_left, rotate_right};
pub use const_double::ConstDouble;
pub use const_float::ConstFloat;
pub use const32::Const32;
pub use const64::Const64;
pub use float_common::{P_NAN, P_NAN_BITS, f_max, f_min, purify_nan, purify_nan_f32};

#[cfg(test)]
mod tests;
