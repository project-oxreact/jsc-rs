// SPDX-License-Identifier: BSD-3-Clause
//! The calls of the `WebAssembly` interface that are resolved at
//! compile time: `WebAssembly.validate(...)`, `WebAssembly.compile(...)`,
//! `WebAssembly.instantiate(...)` (which return promises), `new WebAssembly.Module(...)`
//! `new WebAssembly.Instance(...)`, `new WebAssembly.Memory(...)`, `new WebAssembly.Table(...)` and
//! `new WebAssembly.Global(...)` when `WebAssembly` is the unshadowed global. The functions of
//! `WebAssembly.Module` have no direct path: they are read and called like any property.
//! Exported functions participate in ordinary member lookup and register calls, so they can be
//! borrowed, aliased or used as callbacks.

use crate::interpreter::{Error, Runtime, RuntimeValue, Site, WasmFunction};

/// The function of the namespace a call names.
pub(super) type WasmHost = WasmFunction;

/// The function of the namespace a call names, if this engine implements it.
pub(super) fn resolve(key: &str) -> Option<WasmHost> {
    Some(match key {
        "validate" => WasmHost::Validate,
        "compile" => WasmHost::Compile,
        "instantiate" => WasmHost::Instantiate,
        "Module" => WasmHost::Module,
        "Instance" => WasmHost::Instance,
        "Memory" => WasmHost::Memory,
        "Table" => WasmHost::Table,
        "Global" => WasmHost::Global,
        "Tag" => WasmHost::Tag,
        "Exception" => WasmHost::Exception,
        _ => return None,
    })
}

/// Runs `host`. `construct` is whether the call came from `new`.
pub(super) fn call(
    host: WasmHost,
    args: &[RuntimeValue],
    construct: bool,
    runtime: &Runtime<'_>,
    site: Site<'_>,
) -> Result<RuntimeValue, Error> {
    runtime.wasm_direct(host, args, construct, site)
}
