// SPDX-License-Identifier: BSD-3-Clause
//! Direct calls of `JSON.parse` and `JSON.stringify`.
//!
//! Like the `Object` functions beside it, a call is resolved at compile time
//! when `JSON` is the unshadowed global, and has its own host variant so that
//! no other dispatch table sees it. `JSON` is not a value: `typeof JSON`, a
//! binding to it, or any other member of it is not supported. The behaviour
//! lives in `interpreter::object`.

use crate::interpreter::{Error, JsonMethod, Runtime, RuntimeValue, Site};

/// The `JSON` function a call names, if it is one this engine implements.
pub(super) fn resolve(name: &str) -> Option<JsonMethod> {
    JsonMethod::from_name(name)
}

/// Runs `method`. `call` is the source text of the call expression and
/// `offset` the call instruction, from which an exception unwinds.
pub(super) fn call(
    method: JsonMethod,
    args: &[RuntimeValue],
    runtime: Runtime<'_>,
    offset: usize,
    call: &[u16],
) -> Result<RuntimeValue, Error> {
    runtime.json_method(method, args, Site { offset, text: call })
}
