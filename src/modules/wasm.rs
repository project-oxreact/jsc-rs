// SPDX-License-Identifier: BSD-3-Clause
//! The module record of an imported WebAssembly module. It has no syntax: the
//! compiler emits its body, which links an instance when the module is
//! evaluated and initializes the export bindings from it. An import is read
//! there from the binding it names, as `undefined` if that is not initialized
//! yet, and an export is uninitialized until the body has run, as a lexical
//! declaration of a module is.

use super::*;
use crate::parser::{Export, ExportSource, Import, ImportName, Module, Program, RequestInfo, Span};

/// The record of `source`, which holds one byte of the module in a code unit.
pub(super) fn record(id: &str, source: &[u16]) -> Result<Module, Error> {
    let invalid = |class: &'static str, message: String| Error::Wasm {
        module: id.into(),
        class,
        message,
    };
    let bytes = source
        .iter()
        .map(|&unit| u8::try_from(unit))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid("CompileError", "not a module".to_owned()))?;
    let shape = crate::interpreter::wasm_module_shape(&bytes)
        .map_err(|(class, message)| invalid(class, message))?;
    let at = crate::lexer::Position {
        line: 1,
        column: 0,
        offset: 0,
    };
    let span = Span { start: at, end: at };
    Ok(Module {
        program: Program {
            strict: true,
            ..Default::default()
        },
        top_level_await: false,
        request_info: shape
            .requests
            .iter()
            .map(|_| RequestInfo {
                span,
                deferred: false,
                attributes: Vec::new(),
            })
            .collect(),
        requests: shape.requests,
        imports: shape
            .imports
            .into_iter()
            .enumerate()
            .map(|(index, (request, name))| Import {
                request,
                imported: ImportName::Name(name),
                local: format!("*wasm-import-{index}"),
                span,
            })
            .collect(),
        exports: shape
            .exports
            .into_iter()
            .map(|name| Export {
                source: ExportSource::Local(format!("*wasm-export-{name}")),
                name,
                span,
            })
            .collect(),
        star_exports: Vec::new(),
    })
}
