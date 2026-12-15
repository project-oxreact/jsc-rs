// SPDX-License-Identifier: BSD-3-Clause
//! What the C side cannot do with a value itself, the engine does. An error is
//! then its own object, with the name and message a script would see.

use super::{Failure, OpaqueJSContext, Value};
use crate::embedding::context::Evaluated;
use crate::interpreter::{Error, ObjectRef, RuntimeValue};
use crate::values::ValueBits;

pub(in crate::embedding) const SYMBOL_TO_NUMBER: &str = "Cannot convert a symbol to a number";
pub(in crate::embedding) const SYMBOL_TO_STRING: &str = "Cannot convert a symbol to a string";
pub(in crate::embedding) const BIGINT_TO_NUMBER: &str =
    "Conversion from 'BigInt' to 'number' is not allowed.";

impl OpaqueJSContext {
    /// A throw of a new TypeError.
    pub(in crate::embedding) fn type_error(&self, message: &str) -> Failure {
        thrown(self.make_type_error(message))
    }

    pub(in crate::embedding) fn range_error(&self, message: &str) -> Failure {
        thrown(self.make_range_error(message))
    }

    pub(in crate::embedding) fn syntax_error(&self, message: &str) -> Failure {
        thrown(self.make_syntax_error(message))
    }

    /// Call an intrinsic of the realm of `value` on it and `rest`.
    pub(super) fn call_intrinsic(
        &self,
        value: usize,
        intrinsic: impl FnOnce(&ObjectRef) -> Result<RuntimeValue, Error> + Send + 'static,
        rest: Vec<usize>,
    ) -> Result<usize, Failure> {
        let context = self
            .realm_of(value)
            .or_else(|| Self::lookup(self.context_token()))
            .ok_or(Failure::Unsupported)?;
        // Nothing else may collect the unprotected function before its call.
        let _request = context.worker()?.request()?;
        let function = context.new_live_builtin(move |global| intrinsic(&global))?;
        let undefined = context
            .immediate(ValueBits::UNDEFINED)
            .ok_or(Failure::Execution)?;
        let mut operands = vec![value];
        operands.extend(rest);
        match context.call_script(function, undefined, operands, true)? {
            Evaluated::Normal(value) => Ok(value),
            Evaluated::Thrown(value) => Err(Failure::Thrown(value)),
            Evaluated::Discarded => Err(Failure::Execution),
        }
    }

    /// `JSON.stringify` where the C writer cannot serve the value.
    pub(in crate::embedding) fn stringify_in_realm(
        &self,
        value: usize,
        indent: u32,
    ) -> Result<Option<String>, Failure> {
        let gap = self
            .immediate(ValueBits::from_u32(indent.min(10)))
            .ok_or(Failure::Execution)?;
        let undefined = self
            .immediate(ValueBits::UNDEFINED)
            .ok_or(Failure::Execution)?;
        let text =
            self.call_intrinsic(value, ObjectRef::embedding_stringify, vec![undefined, gap])?;
        match self.decode(text).ok_or(Failure::Execution)? {
            Value::String(units) => Ok(Some(String::from_utf16_lossy(&units))),
            Value::Undefined => Ok(None),
            _ => Err(Failure::Execution),
        }
    }

    /// `new RegExp(pattern, flags)`, for the error it throws.
    pub(super) fn construct_regexp(&self, operands: Vec<usize>) -> Result<usize, Failure> {
        let _request = self.worker()?.request()?;
        let constructor = self.new_live_builtin(|global| global.embedding_regexp_constructor())?;
        match self.construct_function(constructor, &operands)? {
            Evaluated::Normal(value) => Ok(value),
            Evaluated::Thrown(value) => Err(Failure::Thrown(value)),
            Evaluated::Discarded => Err(Failure::Execution),
        }
    }

    /// The handle of `value` as an object: itself, or its wrapper.
    pub(in crate::embedding) fn as_receiver(&self, value: usize) -> Result<usize, Failure> {
        // The dispatcher supplies the rooted global for a plain host call.
        // Its identity already proves it is an object in this context.
        if self.is_global(value) {
            return Ok(value);
        }
        match self.decode(value).ok_or(Failure::Unsupported)? {
            Value::Object(_) | Value::Exception(_) => Ok(value),
            Value::Null | Value::Undefined => Ok(0),
            _ => self.box_live(value),
        }
    }
}

fn thrown(error: Result<usize, Failure>) -> Failure {
    match error {
        Ok(error) => Failure::Thrown(error),
        Err(failure) => failure,
    }
}
