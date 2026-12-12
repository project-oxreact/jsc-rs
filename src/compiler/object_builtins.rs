// SPDX-License-Identifier: BSD-3-Clause
//! Direct calls of the `Object` constructor's static functions.
//!
//! `Object.keys(...)` and its siblings are resolved at compile time when
//! `Object` is the unshadowed global, like the `Number` and `Math` functions in
//! the neighbouring module. They have their own host variant, so the table of
//! string methods that serves every other receiver is never consulted for them
//! and an unknown `Object.name` is rejected rather than treated as a string
//! method. The behaviour lives in `interpreter::object`.

use crate::interpreter::{Error, ObjectMethod, Runtime, RuntimeValue, Site};

/// The `Object` function a call names, if it is one this engine implements.
pub(super) fn resolve(name: &str) -> Option<ObjectMethod> {
    ObjectMethod::from_name(name)
}

/// Runs `method`. `call` is the source text of the call expression and
/// `offset` the call instruction, from which an exception unwinds.
pub(super) fn call(
    method: ObjectMethod,
    args: &[RuntimeValue],
    runtime: Runtime<'_>,
    offset: usize,
    call: &[u16],
) -> Result<RuntimeValue, Error> {
    runtime.object_method(method, args, Site { offset, text: call })
}
