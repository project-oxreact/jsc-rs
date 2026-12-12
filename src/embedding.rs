// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSBase, JSContextRef,
// JSValueRef and APICast.h. See embedding/NOTICE for paths and original terms.

//! Initial Linux x86-64 context and evaluation API for independent scalar scripts.
//!
//! Scripts return numbers, booleans, null or undefined. The value API also
//! constructs UTF-16 strings and unique symbols. This subset does
//! not maintain a global environment across evaluations or implement custom
//! classes, objects, host functions, or debugger metadata. Syntax checking
//! uses the Rust parser's grammar, which is broader than the scalar compiler's.
//!
//! Each create or retain owns one reference. Keep a reference alive while
//! using the context or any of its values. Use handles from this library only.
//! Context and value tokens are never dereferenced. Unknown tokens fail
//! lookup. A null JSValueRef as input means JavaScript null, as in APICast.h.
//! The context tracks each distinct immediate word and each allocated cell
//! until final release. Protect and unprotect count roots for cells, but this
//! subset has no tracing collector. JSStringRef inputs are borrowed for the
//! call. JSValueToStringCopy returns a separately owned JSStringRef.
//! Failures return null (or false) and optionally an opaque exception marker
//! owned by the context. These markers have object type and no properties.
//! Successful calls leave the caller's exception slot untouched except for
//! JSValueCreateJSONString, which clears it as in the native API.

use crate::parser;
use crate::values::{Kind, ValueBits};
use crate::{compiler, interpreter, number, number_format};
use std::sync::Arc;

mod context;

#[allow(unsafe_code)]
mod ffi;
pub use ffi::*;

#[cfg(test)]
mod tests;

// Match the standalone Rust shell's per-script instruction budget.
const INSTRUCTION_BUDGET: usize = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
enum Failure {
    Syntax,
    Unsupported,
    Binding,
    Execution,
}

/// JSValueRef.h type discriminants. This subset cannot construct BigInts.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JSType {
    Undefined = 0,
    Null = 1,
    Boolean = 2,
    Number = 3,
    String = 4,
    Object = 5,
    Symbol = 6,
    BigInt = 7,
}

#[derive(Clone, Debug)]
enum Value {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(Arc<[u16]>),
    Symbol(Arc<Option<Box<[u16]>>>),
    Exception(Failure),
}

impl Value {
    fn scalar(word: ValueBits) -> Option<Self> {
        if !word.is_well_formed() {
            return None;
        }
        match word.kind() {
            Kind::Undefined => Some(Self::Undefined),
            Kind::Null => Some(Self::Null),
            Kind::True | Kind::False => Some(Self::Boolean(word.is_true())),
            Kind::Int32 | Kind::Double => word.as_number().map(Self::Number),
            _ => None,
        }
    }

    fn ty(&self) -> JSType {
        match self {
            Self::Undefined => JSType::Undefined,
            Self::Null => JSType::Null,
            Self::Boolean(_) => JSType::Boolean,
            Self::Number(_) => JSType::Number,
            Self::String(_) => JSType::String,
            Self::Symbol(_) => JSType::Symbol,
            Self::Exception(_) => JSType::Object,
        }
    }

    fn number(&self) -> Result<f64, Failure> {
        Ok(match self {
            Self::Undefined | Self::Exception(_) => f64::NAN,
            Self::Null => 0.0,
            Self::Boolean(b) => f64::from(*b),
            Self::Number(n) => *n,
            Self::String(text) => number::to_number(text),
            Self::Symbol(_) => return Err(Failure::Unsupported),
        })
    }

    fn truthy(&self) -> bool {
        match self {
            Self::Undefined | Self::Null => false,
            Self::Boolean(b) => *b,
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::String(text) => !text.is_empty(),
            Self::Symbol(_) | Self::Exception(_) => true,
        }
    }

    fn text(&self) -> Result<std::borrow::Cow<'_, [u16]>, Failure> {
        let text = match self {
            Self::Undefined => "undefined",
            Self::Null => "null",
            Self::Boolean(true) => "true",
            Self::Boolean(false) => "false",
            Self::Number(n) => &number_format::to_string(*n),
            Self::String(text) => return Ok(std::borrow::Cow::Borrowed(text)),
            Self::Symbol(_) | Self::Exception(_) => return Err(Failure::Unsupported),
        };
        Ok(std::borrow::Cow::Owned(text.encode_utf16().collect()))
    }

    fn strict_equal(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Symbol(a), Self::Symbol(b)) => Arc::ptr_eq(a, b),
            (Self::Exception(a), Self::Exception(b)) => a == b,
            _ => false,
        }
    }

    fn equal(&self, other: &Self) -> Result<bool, Failure> {
        use Value::*;
        if self.ty() == other.ty() {
            return Ok(self.strict_equal(other));
        }
        match (self, other) {
            (Null, Undefined) | (Undefined, Null) => Ok(true),
            (Null | Undefined, _) | (_, Null | Undefined) => Ok(false),
            // General ToPrimitive for objects is outside this API subset.
            (Exception(_), _) | (_, Exception(_)) => Err(Failure::Unsupported),
            (Symbol(_), _) | (_, Symbol(_)) => Ok(false),
            _ => Ok(self.number()? == other.number()?),
        }
    }
}

fn check_syntax(source: &[u16]) -> Result<(), Failure> {
    parser::parse(source)
        .map(|_| ())
        .map_err(|_| Failure::Syntax)
}

fn evaluate(source: &[u16], budget: usize) -> Result<ValueBits, Failure> {
    let script = compiler::compile_with_shell(source, false).map_err(|error| match error {
        compiler::Error::Parse(_) => Failure::Syntax,
        compiler::Error::Binding { .. } => Failure::Binding,
        compiler::Error::Unsupported { .. } => Failure::Unsupported,
        compiler::Error::Limit | compiler::Error::Emit(_) => Failure::Execution,
    })?;

    let result = script.execute(budget).map_err(|error| match error {
        interpreter::Error::Unsupported { .. } | interpreter::Error::NonScalar => {
            Failure::Unsupported
        }
        _ => Failure::Execution,
    })?;
    Value::scalar(result).ok_or(Failure::Unsupported)?;
    Ok(result)
}
