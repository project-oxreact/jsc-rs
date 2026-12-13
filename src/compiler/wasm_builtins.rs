// SPDX-License-Identifier: BSD-3-Clause
//! The calls of the `WebAssembly` interface that are resolved at
//! compile time: `WebAssembly.validate(...)`, `WebAssembly.compile(...)`,
//! `WebAssembly.instantiate(...)` (which return promises), `new WebAssembly.Module(...)`
//! `new WebAssembly.Instance(...)`, `new WebAssembly.Memory(...)`, `new WebAssembly.Table(...)`, `new WebAssembly.Global(...)` and
//! `WebAssembly.Module.imports/exports/customSections(...)` when `WebAssembly` is the unshadowed
//! global. Exported functions participate in ordinary member lookup and
//! register calls, so they can be borrowed, aliased or used as callbacks.

use crate::interpreter::{Error, Runtime, RuntimeValue, Site};

#[derive(Clone, Copy)]
pub(super) enum WasmHost {
    Validate,
    Compile,
    Instantiate,
    Module,
    Instance,
    Memory,
    Table,
    Global,
    ModuleImports,
    ModuleExports,
    ModuleCustomSections,
}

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
        _ => return None,
    })
}

/// The function of `WebAssembly.Module` a call names, if this engine implements it.
pub(super) fn resolve_module(key: &str) -> Option<WasmHost> {
    Some(match key {
        "imports" => WasmHost::ModuleImports,
        "exports" => WasmHost::ModuleExports,
        "customSections" => WasmHost::ModuleCustomSections,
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
    match host {
        WasmHost::Validate => runtime.wasm_validate(args, construct, site),
        WasmHost::Compile => runtime.wasm_compile(args, construct, site),
        WasmHost::Instantiate => runtime.wasm_instantiate_call(args, construct, site),
        WasmHost::Module => runtime.construct_wasm_module(args, construct, site),
        WasmHost::Instance => runtime.construct_wasm_instance(args, construct, site),
        WasmHost::Memory => runtime.construct_wasm_memory(args, construct, site),
        WasmHost::Table => runtime.construct_wasm_table(args, construct, site),
        WasmHost::Global => runtime.construct_wasm_global(args, construct, site),
        WasmHost::ModuleImports => runtime.wasm_module_imports(args, construct, site),
        WasmHost::ModuleExports => runtime.wasm_module_exports(args, construct, site),
        WasmHost::ModuleCustomSections => {
            runtime.wasm_module_custom_sections(args, construct, site)
        }
    }
}
