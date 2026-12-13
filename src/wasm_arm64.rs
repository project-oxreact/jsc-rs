// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/assembler/{ARM64Assembler.h,ARM64Registers.h,
// AssemblerCommon.h} and MacroAssemblerARM64.h, with the pure Rust encoder
// structure taken from the macOS ARM64 Baseline backend. The complete upstream
// notices are retained in `src/wasm_arm64/encoder.rs` and the repository's
// `src/baseline/WEBKIT-LICENSES`.
// Original jsc-rs contributions are BSD-3-Clause (see LICENSE).
//! Checked ARM64 lowering for validated WebAssembly functions.
//!
//! This is a small direct backend, not a port of the Linux Wasm-to-B3/BBQ/OMG
//! plans. It decodes a validated function body, lowers a bounded subset of
//! integer, branch, local, memory, call and scalar-`f64` conversion
//! instructions to AArch64 words through the pure [`encoder`] and [`fp`],
//! assigns registers and frame slots, emits bounds guards and trap exits, and
//! records per-site metadata, module exports, guarded direct and indirect
//! dispatch information, pre-instruction stack maps, nested-frame recovery
//! state and loop OSR entry/exit maps. It never allocates executable memory, publishes code or
//! executes native code.
//!
//! [`emulate`] is a separate, bounded decoder and execution model for the words
//! this backend emits. Tests use it to exercise the actual output — frame
//! spills, branches, memory guards and trap sites — without running native code.
//!
//! The default entry points are the checked 32-bit Wasm semantics. 64-bit
//! memory/table modules are out of scope here; the validator and module parser
//! own those widths.

pub mod emulate;
pub mod encoder;
pub mod fp;
pub mod frame;
pub mod lower;
pub mod reference;

#[cfg(test)]
mod tests;
