// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted primitive addition, comparison
// and typeof from WebKit Source/JavaScriptCore/runtime/OperationsInlines.h,
// Operations.cpp and JSCJSValueInlines.h. See WEBKIT-LICENSES and COPYING.LIB.

use super::{Error, ObjectRef, Word};
use crate::{number, number_format};
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

/// A value held by the bytecode engine. Immutable UTF-16 buffers are
/// shared by constants, registers, call arguments and owned results. No
/// string address or handle is encoded in a scalar ValueBits word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeValue {
    Scalar(Word),
    Object(ObjectRef),
    String(Arc<[u16]>),
}

impl From<Word> for RuntimeValue {
    fn from(value: Word) -> Self {
        Self::Scalar(value)
    }
}

impl TryFrom<RuntimeValue> for Word {
    type Error = Error;

    fn try_from(value: RuntimeValue) -> Result<Self, Error> {
        value.as_scalar().ok_or(Error::NonScalar)
    }
}

impl RuntimeValue {
    pub fn as_scalar(&self) -> Option<Word> {
        match self {
            Self::Scalar(w) => Some(*w),
            Self::String(_) | Self::Object(_) => None,
        }
    }

    pub fn as_utf16(&self) -> Option<&[u16]> {
        match self {
            Self::String(text) => Some(text),
            Self::Scalar(_) | Self::Object(_) => None,
        }
    }

    pub fn to_number(&self) -> f64 {
        match self {
            Self::Object(_) => f64::NAN,
            Self::Scalar(word) => super::number(*word),
            Self::String(units) => number::to_number(units),
        }
    }

    pub(crate) fn text(s: &str) -> Self {
        Self::String(s.encode_utf16().collect())
    }

    pub(crate) fn to_js_string(&self) -> Self {
        match self {
            Self::String(_) => self.clone(),
            Self::Scalar(_) | Self::Object(_) => Self::text(&self.to_string()),
        }
    }

    /// ToString for a primitive operand. Object coercion would invoke user
    /// code, which the bytecode evaluator does not support.
    pub(super) fn to_js_string_primitive(&self) -> Option<Self> {
        match self {
            Self::Object(_) => None,
            Self::String(_) | Self::Scalar(_) => Some(self.to_js_string()),
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Self::Object(_) => true,
            Self::Scalar(word) => super::truthy(*word),
            Self::String(units) => !units.is_empty(),
        }
    }

    pub(super) fn type_name(&self) -> Self {
        Self::text(match self {
            Self::String(_) => "string",
            Self::Object(_) => "object",
            Self::Scalar(w) if w.is_undefined() => "undefined",
            Self::Scalar(w) if w.is_boolean() => "boolean",
            Self::Scalar(w) if w.is_null() => "object",
            Self::Scalar(_) => "number",
        })
    }

    fn units(&self) -> Cow<'_, [u16]> {
        match self {
            Self::String(s) => Cow::Borrowed(s),
            Self::Scalar(_) | Self::Object(_) => {
                Cow::Owned(self.to_string().encode_utf16().collect())
            }
        }
    }

    pub(super) fn concat(&self, other: &Self) -> Result<Self, Error> {
        // Cap flat results so repeated doubling fails before exhausting memory.
        const MAX_UNITS: usize = 1 << 24;
        let (a, b) = (self.units(), other.units());
        let len = a
            .len()
            .checked_add(b.len())
            .filter(|&n| n <= MAX_UNITS)
            .ok_or(Error::StringLimit)?;
        let mut out = Vec::new();
        out.try_reserve_exact(len).map_err(|_| Error::StringLimit)?;
        out.extend_from_slice(&a);
        out.extend_from_slice(&b);
        Ok(Self::String(out.into()))
    }

    // Preserve the original type of null, undefined and booleans for
    // abstract equality. Only string operands undergo numeric conversion.
    fn numeric_operand(&self) -> Word {
        self.as_scalar()
            .unwrap_or_else(|| Word::from_number_purified(self.to_number()))
    }

    pub(super) fn compare(&self, op: &str, other: &Self) -> Option<bool> {
        match (self, other) {
            (Self::Object(a), Self::Object(b)) => Some(match op {
                "eq" | "stricteq" => a == b,
                "neq" | "nstricteq" => a != b,
                _ => return None,
            }),
            (Self::String(a), Self::String(b)) => Some(match op {
                "eq" | "stricteq" => a == b,
                "neq" | "nstricteq" => a != b,
                "less" | "ngreatereq" => a < b,
                "lesseq" | "ngreater" => a <= b,
                "greater" | "nlesseq" => a > b,
                "greatereq" | "nless" => a >= b,
                _ => return None,
            }),
            (Self::Scalar(a), Self::Scalar(b)) => super::compare(op, *a, *b),
            _ if op == "stricteq" => Some(false),
            _ if op == "nstricteq" => Some(true),
            _ => super::compare(op, self.numeric_operand(), other.numeric_operand()),
        }
    }

    pub(super) fn binary(&self, op: &str, other: &Self) -> Result<Option<Self>, Error> {
        if let (Self::Scalar(a), Self::Scalar(b)) = (self, other) {
            return Ok(super::binary(op, *a, *b).map(Self::Scalar));
        }
        if op == "add" {
            return self.concat(other).map(Some);
        }
        if matches!(
            op,
            "eq" | "neq" | "stricteq" | "nstricteq" | "less" | "lesseq" | "greater" | "greatereq"
        ) {
            return Ok(self
                .compare(op, other)
                .map(|b| Self::Scalar(Word::from_bool(b))));
        }
        Ok(super::binary(op, self.numeric_operand(), other.numeric_operand()).map(Self::Scalar))
    }
}

/// Shell rendering replaces lone surrogates only at the UTF-8 boundary.
/// Use [RuntimeValue::as_utf16] for lossless access.
impl fmt::Display for RuntimeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Object(o) => o.display(f),
            Self::String(units) => f.write_str(&String::from_utf16_lossy(units)),
            Self::Scalar(word) => {
                if let Some(n) = word.as_number() {
                    f.write_str(&number_format::to_string(n))
                } else if let Some(b) = word.as_bool() {
                    b.fmt(f)
                } else if word.is_null() {
                    f.write_str("null")
                } else {
                    f.write_str("undefined")
                }
            }
        }
    }
}
