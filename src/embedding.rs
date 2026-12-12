// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSBase, JSContextRef,
// JSValueRef and APICast.h. See embedding/NOTICE for paths and original terms.

//! Initial Linux x86-64 context and evaluation API for independent scalar scripts.
//!
//! This subset supports number, boolean, null and undefined results. It does
//! not maintain a global environment across evaluations or implement custom
//! classes, objects, host functions, or debugger metadata. Syntax checking
//! uses the Rust parser's grammar, which is broader than the scalar compiler's.
//!
//! Each create or retain owns one reference. Keep a reference alive while
//! using the context or any of its values. Use handles from this library only.
//! Scalar values are opaque immediate words, never dereferenced as pointers.
//! Failures return null (or false) and optionally an opaque exception marker
//! owned by the context. These markers have object type and no properties.
//! Successful calls leave the caller's exception slot untouched.

use crate::parser::{self, ExprKind};
use crate::values::{Kind, ValueBits};
use crate::{compiler, interpreter};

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

/// The subset of JSValueRef.h's JSType returned by this module.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JSType {
    Undefined = 0,
    Null = 1,
    Boolean = 2,
    Number = 3,
    Object = 5,
}

#[derive(Debug, PartialEq)]
enum Value {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    Exception,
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
            Self::Exception => JSType::Object,
        }
    }

    fn number(&self) -> f64 {
        match *self {
            Self::Undefined | Self::Exception => f64::NAN,
            Self::Null => 0.0,
            Self::Boolean(b) => f64::from(b),
            Self::Number(n) => n,
        }
    }

    fn truthy(&self) -> bool {
        match *self {
            Self::Undefined | Self::Null => false,
            Self::Boolean(b) => b,
            Self::Number(n) => n != 0.0 && !n.is_nan(),
            Self::Exception => true,
        }
    }
}

fn check_syntax(source: &[u16]) -> Result<(), Failure> {
    parser::parse(source)
        .map(|_| ())
        .map_err(|_| Failure::Syntax)
}

fn evaluate(source: &[u16], budget: usize) -> Result<ValueBits, Failure> {
    let script = compiler::compile(source).map_err(|error| match error {
        compiler::Error::Parse(_) => Failure::Syntax,
        compiler::Error::Binding { .. } => Failure::Binding,
        compiler::Error::Unsupported { .. } => Failure::Unsupported,
        compiler::Error::Limit | compiler::Error::Emit(_) => Failure::Execution,
    })?;

    // The compiler also targets the shell, where print is a builtin. The
    // default C context has no print function. Inspect decoded identifiers
    // so escaped spellings cannot silently invoke the shell's output sink.
    if source.contains(&u16::from(b'(')) {
        let program = parser::parse(source).map_err(|_| Failure::Syntax)?;
        for expr in &program.expressions {
            if let ExprKind::Call { callee, .. } = expr.kind
                && matches!(&program.expr(callee).kind, ExprKind::Identifier(name) if name == "print")
            {
                return Err(Failure::Unsupported);
            }
        }
    }

    let result = script.execute(budget).map_err(|error| match error {
        interpreter::Error::Unsupported { .. } => Failure::Unsupported,
        _ => Failure::Execution,
    })?;
    Value::scalar(result).ok_or(Failure::Unsupported)?;
    Ok(result)
}
