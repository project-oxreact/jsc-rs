// SPDX-License-Identifier: BSD-3-Clause
//! WebAssembly binary decoding primitives.
//!
//! This module ports the byte-level layer that the WebAssembly parser in
//! JavaScriptCore is built on:
//!
//! * [`leb_decoder`] adapts `WTF::LEBDecoder` (`Source/WTF/wtf/LEBDecoder.h`),
//! * [`leb_encoder`] adapts `WTF::LEBEncoder` (`Source/WTF/wtf/LEBEncoder.h`),
//! * [`reader`] adapts the primitive readers of `JSC::Wasm::ParserBase` and the
//!   cursor wrapper of `JSC::Wasm::Parser` from
//!   `Source/JavaScriptCore/wasm/WasmParser.h`.
//!
//! Everything here is safe, allocation-free on the decode path, and reports
//! failure the way the C++ code does: a decode that fails returns `None`, and
//! the cursor still sits where the C++ error messages expect it.

pub(crate) mod atomics;
pub mod features;
pub mod leb_decoder;
pub mod leb_encoder;
pub mod reader;
pub(crate) mod simd;
pub mod tier;

pub use features::Feature;
pub use leb_decoder::{LebInteger, SignedLeb, UnsignedLeb};
pub use leb_encoder::Append;
pub use reader::Reader;

/// Whether SIMD decodes: see [`set_simd_enabled`].
pub(crate) fn simd_enabled() -> bool {
    Feature::Simd.enabled()
}

/// The engine's `useWasmSIMD` option. Disabled, `v128` and the `0xfd`
/// instructions fail to decode. See [`features`].
pub fn set_simd_enabled(enabled: bool) {
    Feature::Simd.set(enabled);
}
