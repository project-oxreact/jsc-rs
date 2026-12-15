// SPDX-License-Identifier: BSD-3-Clause
//! The engine's WebAssembly feature options. They are process-wide, as the
//! reference's `Options` are: set them before anything is decoded. JS type reflection is opt-in.

use std::sync::atomic::{AtomicU32, Ordering};

/// A feature the reference can switch off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// `useWasm`: the `WebAssembly` namespace.
    WebAssembly,
    /// `useWasmSIMD`: `v128` and the `0xfd` instructions.
    Simd,
    /// `useWasmRelaxedSIMD`.
    RelaxedSimd,
    /// `useWasmTailCalls`: the `return_call` family.
    TailCalls,
    /// `useWasmWideArithmetic`: the 128-bit integer instructions.
    WideArithmetic,
    /// `useWasmMultiMemory`.
    MultiMemory,
    /// `useWasmMemory64`: 64-bit memories and tables.
    Memory64,
    /// `useWasmMemoryToBufferAPIs`: `toResizableBuffer` and
    /// `toFixedLengthBuffer`.
    MemoryToBufferApis,
    /// `useWasmJSStringBuiltins`: the `js-string` compile option.
    JsStringBuiltins,
    /// `useJSPI`: `Suspending` and `promising`.
    PromiseIntegration,
    /// Optional JavaScript type descriptors.
    JsTypes,
}

/// The reference's option names.
const OPTIONS: &[(&str, Feature)] = &[
    ("useWasmJSTypes", Feature::JsTypes),
    ("useWasm", Feature::WebAssembly),
    ("useWasmSIMD", Feature::Simd),
    ("useWasmRelaxedSIMD", Feature::RelaxedSimd),
    ("useWasmTailCalls", Feature::TailCalls),
    ("useWasmWideArithmetic", Feature::WideArithmetic),
    ("useWasmMultiMemory", Feature::MultiMemory),
    ("useWasmMemory64", Feature::Memory64),
    ("useWasmMemoryToBufferAPIs", Feature::MemoryToBufferApis),
    ("useWasmJSStringBuiltins", Feature::JsStringBuiltins),
    ("useJSPI", Feature::PromiseIntegration),
];

/// One bit for each feature that has been switched off.
static DISABLED: AtomicU32 = AtomicU32::new(1 << Feature::JsTypes as u32);

impl Feature {
    /// The feature the reference's option `name` controls.
    pub fn from_option(name: &str) -> Option<Feature> {
        OPTIONS
            .iter()
            .find(|(option, _)| *option == name)
            .map(|&(_, feature)| feature)
    }

    pub fn enabled(self) -> bool {
        DISABLED.load(Ordering::Relaxed) & (1 << self as u32) == 0
    }

    pub fn set(self, enabled: bool) {
        if enabled {
            DISABLED.fetch_and(!(1 << self as u32), Ordering::Relaxed);
        } else {
            DISABLED.fetch_or(1 << self as u32, Ordering::Relaxed);
        }
    }
}
