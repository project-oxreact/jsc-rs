// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause (see LICENSE).
// Portions are adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//   Source/JavaScriptCore/b3/B3Const32Value.cpp   (Copyright (C) 2015-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Const64Value.cpp   (Copyright (C) 2015-2021 Apple Inc.)
//   Source/JavaScriptCore/b3/B3Common.h          (Copyright (C) 2015-2020 Apple Inc.)
// The pinned revision renamed B3Int32Value/B3Int64Value to B3Const32Value/B3Const64Value;
// the same constant-folding operations are ported below. See src/b3/WEBKIT-LICENSES
// for the complete original notices and terms.

//! B3 scalar integer constant-folding foundation.
//!
//! This ports the `*Constant` family of folding operations from the pinned
//! `b3/B3Const32Value.cpp` and `b3/B3Const64Value.cpp` (historically named
//! `B3Int32Value.cpp`/`B3Int64Value.cpp`), plus the `chillDiv`/`chillMod`/
//! `chillUDiv`/`chillUMod`/`rotateRight`/`rotateLeft` helpers from
//! `b3/B3Common.h`.
//!
//! Everything here is pure, typed scalar folding: no graph, no procedure, no
//! machine code and no change to execution. Each operation takes plain `i32`
//! or `i64` operands and returns either a value or `None` when the upstream
//! fold declines (type mismatch, or a checked operation that overflowed).

mod common;
mod const32;
mod const64;

pub use common::{chill_div, chill_mod, chill_udiv, chill_umod, rotate_left, rotate_right};
pub use const32::Const32;
pub use const64::Const64;

#[cfg(test)]
mod tests;
