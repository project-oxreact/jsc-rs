// SPDX-License-Identifier: BSD-2-Clause AND BSD-3-Clause
//
// Adapted from WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b,
// Source/JavaScriptCore/wasm/WasmFunctionParser.h (the function body parser:
// its operand stack typing, control stack, branch checks, call checks, local
// and global access, memory access and error messages), with the opcode list
// of wasm.json from the same directory. The new Rust code around it (the
// public interface and the tests) is BSD-3-Clause.
//
// Notice of WasmFunctionParser.h:
//
// Copyright (C) 2016-2024 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! Validation of WebAssembly function bodies.
//!
//! [`crate::wasm_module::parse`] checks the structure of a module and records
//! where each function body is. This module checks the bodies: it decodes
//! every instruction, types the operand stack, follows the control stack, and
//! applies the engine's rules for branches, calls, locals, globals, tables and
//! memory accesses. It is a port of `WasmFunctionParser.h`, reporting the same
//! failures the same way: a *parse* failure at a byte offset inside the body,
//! or a *validation* failure with only a message.
//!
//! # Matching the engine, not the specification
//!
//! The engine does not type check unreachable code. After `unreachable`, `br`,
//! `br_table` or `return`, it only decodes immediates until the enclosing
//! block ends, so `unreachable; i32.add; i32.add` is a valid body. This port
//! does the same, because the goal is to agree with it.
//!
//! # What is supported
//!
//! * control: `unreachable`, `nop`, `block`, `loop`, `if`, `else`, `end`, `br`,
//!   `br_if`, `br_table`, `return`, `call`, `call_indirect`, the reference
//!   call `call_ref`, the tail calls `return_call`, `return_call_indirect`
//!   and `return_call_ref`, `drop`, `select` and the annotated `select`;
//! * variables: `local.get`/`set`/`tee`, `global.get`/`set`;
//! * `table.get` and `table.set`, and the reference instructions `ref.null`,
//!   `ref.is_null` and `ref.func` for `funcref`, `externref` and typed
//!   function references;
//! * typed function references in parameters, results, locals, block
//!   signatures, tables and element segments (`(ref $t)` and `(ref null $t)`),
//!   with structurally identical function types sharing a canonical index and
//!   definite initialization checks for non-defaultable locals;
//! * typed and catch-all handlers, throws, rethrows, delegates, `throw_ref` and `try_table` reference branches;
//! * all loads and stores, `memory.size` and `memory.grow`;
//! * every numeric, comparison, conversion and sign extension instruction;
//! * the `0xfc` prefix: the saturating truncations, `memory.init`,
//!   `data.drop`, `memory.copy`, `memory.fill`, `table.init`, `elem.drop`,
//!   `table.copy`, `table.grow`, `table.size`, `table.fill` and the wide
//!   arithmetic instructions;
//! * `ref.eq`, `ref.as_non_null`, the `0xfb` garbage collection instructions,
//!   the `0xfd` vector instructions and the `0xfe` atomic instructions;
//! * constant expressions that need a type stack.
//!
//! The switched-off behaviour of each feature option is the engine's (see
//! [`crate::wasm::Feature`]).
//!
//! # Limits
//!
//! Nothing is allocated from a count in the input: the operand stack and the
//! control stack hold at most one entry per byte of the body being validated,
//! the locals at most 50 000 (the engine's own limit) plus the parameters, and
//! `br_table` targets are read twice from the body instead of being collected.
//! There is no recursion. Nothing panics on any input.
//!
//! The engine's bytecode generator can reject a body for reasons that are not
//! part of validation (for example a branch that would discard more than
//! 65 535 stack values). Those limits are not modelled.

use std::fmt;

use crate::wasm_module::{self, Module};

mod opcodes;
mod validator;
pub(crate) use validator::{ConstantError, constant_expression};

#[cfg(test)]
mod differential;
#[cfg(test)]
mod tests;

pub use validator::MAX_FUNCTION_LOCALS;

/// How a body failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The body is malformed at [`Error::offset`], counted from the start of
    /// the function body (its local declarations). The engine calls this a
    /// parse failure.
    Parse,
    /// The body is well formed but breaks a typing rule. There is no offset.
    /// The engine calls this a validation failure.
    Validation,
    /// The body uses something this validator does not model. This is not a
    /// verdict on the body.
    Unsupported,
    /// The body breaks a limit of the engine's code generator.
    Compile,
    /// The module as a whole is refused, with no function to name.
    Module,
}

/// A function body failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    /// What kind of failure.
    pub kind: ErrorKind,
    /// Index of the function among the module's own functions (those with a
    /// body, so imports are not counted), which is how the engine names it in
    /// "in function at index N".
    pub function: usize,
    /// For [`ErrorKind::Parse`], bytes consumed from the start of the body
    /// when the failure was found; zero otherwise.
    pub offset: usize,
    /// The engine's message, without the "doesn't parse" prefix and the
    /// function suffix.
    pub message: String,
}

impl fmt::Display for Error {
    /// Formats the error the way the engine's `CompileError` does, without the
    /// "(evaluating ...)" tail the shell adds.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            ErrorKind::Parse => write!(
                f,
                "WebAssembly.Module doesn't parse at byte {}: {}, in function at index {}",
                self.offset, self.message, self.function
            ),
            ErrorKind::Validation => write!(
                f,
                "WebAssembly.Module doesn't validate: {}, in function at index {}",
                self.message, self.function
            ),
            ErrorKind::Compile => write!(
                f,
                "WebAssembly.Module failed compiling: {}, in function at index {}",
                self.message, self.function
            ),
            ErrorKind::Module => f.write_str(&self.message),
            ErrorKind::Unsupported => write!(
                f,
                "unsupported by this validator: {}, in function at index {}",
                self.message, self.function
            ),
        }
    }
}

impl std::error::Error for Error {}

/// Why [`validate`] rejected a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidateError {
    /// The module's structure failed [`wasm_module::parse`].
    Module(wasm_module::Error),
    /// A function body failed.
    Function(Error),
}

impl fmt::Display for ValidateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidateError::Module(error) => write!(f, "{error}"),
            ValidateError::Function(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ValidateError {}

impl From<wasm_module::Error> for ValidateError {
    fn from(error: wasm_module::Error) -> Self {
        ValidateError::Module(error)
    }
}

impl From<Error> for ValidateError {
    fn from(error: Error) -> Self {
        ValidateError::Function(error)
    }
}

/// Parses `bytes` as a module and validates every function body.
///
/// `Ok` means the module's structure is accepted and every body validated. A
/// module that uses something unsupported fails with
/// [`ErrorKind::Unsupported`] (or the structural equivalent in
/// [`wasm_module`]) and so is never reported as valid.
pub fn validate(bytes: &[u8]) -> Result<(), ValidateError> {
    let module = wasm_module::parse(bytes)?;
    validate_bodies(&module, bytes)?;
    Ok(())
}

/// Validates every function body of an already parsed module, in order, and
/// reports the first failure. `bytes` must be the input that `module` was
/// parsed from.
pub fn validate_bodies(module: &Module<'_>, bytes: &[u8]) -> Result<(), Error> {
    let context = validator::Context::new(module);
    for index in 0..module.function_bodies.len() {
        context.validate(bytes, index)?;
    }
    if context.mixes_exception_handling() {
        return Err(Error {
            kind: ErrorKind::Module,
            function: 0,
            offset: 0,
            message: "Module uses both legacy exceptions and try_table".to_owned(),
        });
    }
    Ok(())
}

/// Validates one function body: `index` counts the module's own functions
/// from zero, imports not included. `bytes` must be the input that `module`
/// was parsed from.
pub fn validate_function(module: &Module<'_>, bytes: &[u8], index: usize) -> Result<(), Error> {
    validator::Context::new(module).validate(bytes, index)
}
