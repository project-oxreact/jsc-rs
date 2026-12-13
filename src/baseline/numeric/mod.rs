// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/jit/{JITArithmetic.cpp,JITMathIC.h,SnippetOperand.h}
//   Source/JavaScriptCore/runtime/{MathObject.cpp,JSValue.h}
// See src/baseline/WEBKIT-LICENSES for complete original notices and terms.

//! Baseline numeric specialization.
//!
//! The interpreter and the native Baseline tier must agree bit-for-bit on
//! every JavaScript number result, including canonical NaN, signed zero,
//! Int32 boxing and overflow promotion. This module keeps the portable
//! reference semantics for those cases separate from the x86-64 encoder:
//!
//! - [`double`] classifies and evaluates f64 operations and comparisons,
//!   including the unordered (`NaN`) cases used by the numeric branch opcodes.
//! - [`int32`] models the strict Int32 fast path and JavaScript `ToInt32`
//!   promotion boundaries shared by guarded arithmetic.
//! - [`guard`] describes why a guard declined the fast path so a caller can
//!   hand the exact pre-instruction state back to the interpreter.
//! - [`math`] maps compiler-resolved `Math` intrinsics to native unary
//!   operations and provides their portable reference results.
//!
//! Emission stays in the `function` module and uses the existing
//! `X86_64Encoder` helpers, so this module allocates no executable memory and
//! adds no unsafe code.

// The portable reference helpers stay available across the guarded-arithmetic
// phases; several are currently exercised only by this module's tests.
#[allow(dead_code)]
pub(crate) mod double;
#[allow(dead_code)]
pub(crate) mod guard;
#[allow(dead_code)]
pub(crate) mod int32;
#[allow(dead_code)]
pub(crate) mod math;
