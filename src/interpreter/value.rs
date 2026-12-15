// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Adapted primitive addition, comparison
// and typeof from WebKit Source/JavaScriptCore/runtime/OperationsInlines.h,
// Operations.cpp and JSCJSValueInlines.h. See WEBKIT-LICENSES and COPYING.LIB.

use super::{Error, ObjectRef, Word};
use crate::regexp::Flags;
use crate::rope::{MAX_STRING_LENGTH, Rope, RopeError, hash_utf16, units_are_latin1};
use crate::{number, number_format};
use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

/// Results up to this many code units stay in the flat `String` variant.
pub const MAX_FLAT_STRING_LENGTH: usize = 1 << 16;

/// Host operations that need a flat buffer reject longer strings with
/// [`Error::StringLimit`] instead of flattening a giant rope.
pub const HOST_STRING_LIMIT: usize = 1 << 20;

/// A value held by the bytecode engine. Short strings use one shared UTF-16
/// buffer; large concatenations use a persistent [`Rope`]. No string address
/// or handle is encoded in a scalar ValueBits word.
#[derive(Clone, Debug)]
pub enum RuntimeValue {
    Scalar(Word),
    Object(ObjectRef),
    String(Arc<[u16]>),
    Rope(Rope),
    BigInt(Arc<crate::bigint::BigInt>),
    /// A symbol: a unique primitive that is also a heap cell, so that objects,
    /// collections and closures that hold it keep it and its description
    /// alive. It compares by identity of the cell.
    Symbol(ObjectRef),
    /// Compiler-only regex literal metadata consumed by `op_new_reg_exp`.
    /// It never denotes a script-visible value.
    RegExp {
        source: Arc<[u16]>,
        flags: Flags,
    },
}

impl PartialEq for RuntimeValue {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Scalar(a), Self::Scalar(b)) => a == b,
            (Self::Object(a), Self::Object(b)) => a == b,
            (Self::String(a), Self::String(b)) => Arc::ptr_eq(a, b) || a == b,
            (Self::Rope(a), Self::Rope(b)) if a.shares_storage(b) => true,
            (Self::BigInt(a), Self::BigInt(b)) => a == b,
            (Self::Symbol(a), Self::Symbol(b)) => a == b,
            (
                Self::RegExp {
                    source: a,
                    flags: af,
                },
                Self::RegExp {
                    source: b,
                    flags: bf,
                },
            ) => af == bf && (Arc::ptr_eq(a, b) || a == b),
            _ if self.is_string_like() && other.is_string_like() => self
                .eq_strings_bounded(other, HOST_STRING_LIMIT)
                .unwrap_or(false),
            _ => false,
        }
    }
}

impl Eq for RuntimeValue {}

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
            Self::String(_)
            | Self::Object(_)
            | Self::Rope(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// Whether this value is a rope-backed string.
    pub fn is_rope(&self) -> bool {
        matches!(self, Self::Rope(_))
    }

    /// Whether this value is either flat or rope-backed string storage.
    pub fn is_string_like(&self) -> bool {
        matches!(self, Self::String(_) | Self::Rope(_))
    }

    /// Borrow the rope when this value uses one.
    pub fn as_rope(&self) -> Option<&Rope> {
        match self {
            Self::Rope(rope) => Some(rope),
            Self::Scalar(_)
            | Self::Object(_)
            | Self::String(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// Borrow flat or single-slice contiguous UTF-16 string storage without
    /// flattening. Multi-leaf ropes return `None`; use [`Self::try_string_units`]
    /// or [`Self::as_rope`] for arbitrary ropes.
    pub fn as_utf16(&self) -> Option<&[u16]> {
        match self {
            Self::String(text) => Some(text),
            Self::Rope(rope) => rope.as_contiguous_units(),
            Self::Scalar(_)
            | Self::Object(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// Whether this string value contains only Latin-1 code units (`<= 0x00FF`),
    /// bounded by `limit` unshared code units for ropes. Returns `None` for
    /// non-string values.
    pub fn is_latin1(&self, limit: usize) -> Option<Result<bool, Error>> {
        match self {
            Self::String(units) => Some(Ok(units_are_latin1(units))),
            Self::Rope(rope) => Some(rope.is_latin1_bounded(limit).map_err(rope_error)),
            Self::Scalar(_)
            | Self::Object(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// Canonical 64-bit UTF-16 string hash matching across flat and rope
    /// storage, bounded by `limit` code units for ropes. Returns `None` for
    /// non-string values.
    pub fn string_hash(&self, limit: usize) -> Option<Result<u64, Error>> {
        match self {
            Self::String(units) => Some(Ok(hash_utf16(units))),
            Self::Rope(rope) => Some(rope.hash_bounded(limit).map_err(rope_error)),
            Self::Scalar(_)
            | Self::Object(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// The string length in code units, or `None` for non-string values.
    pub fn string_len(&self) -> Option<usize> {
        match self {
            Self::String(text) => Some(text.len()),
            Self::Rope(rope) => Some(rope.len()),
            Self::Scalar(_)
            | Self::Object(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// A single code unit without flattening rope storage.
    pub fn code_unit_at(&self, index: usize) -> Option<u16> {
        match self {
            Self::String(text) => text.get(index).copied(),
            Self::Rope(rope) => rope.get(index),
            Self::Scalar(_)
            | Self::Object(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// If `self` is a genuine, non-proxy primordial `Math.<name>` function object
    /// (from any realm), returns its method name for guarded Baseline identity checks.
    #[cfg(feature = "baseline-jit")]
    pub(crate) fn math_builtin_name(&self) -> Option<&'static str> {
        let Self::Object(obj) = self else {
            return None;
        };
        if obj.is_proxy() {
            return None;
        }
        match obj.host_constructor() {
            Some(super::object::HostConstructor::Builtin(super::BuiltinFrame::Math(name))) => {
                Some(name)
            }
            _ => None,
        }
    }

    /// Returns a flat view or owned copy of the string, rejecting strings
    /// longer than `limit` with [`Error::StringLimit`].
    pub fn try_string_units(&self, limit: usize) -> Result<Cow<'_, [u16]>, Error> {
        match self {
            Self::String(units) => {
                if units.len() > limit {
                    Err(Error::StringLimit)
                } else {
                    Ok(Cow::Borrowed(units))
                }
            }
            Self::Rope(rope) => {
                if rope.len() > limit {
                    Err(Error::StringLimit)
                } else if let Some(units) = rope.as_contiguous_units() {
                    Ok(Cow::Borrowed(units))
                } else {
                    rope.flatten(limit).map(Cow::Owned).map_err(rope_error)
                }
            }
            Self::Symbol(_) => Err(super::object::symbol_string_error()),
            Self::Scalar(_) | Self::Object(_) | Self::BigInt(_) | Self::RegExp { .. } => {
                let units: Vec<u16> = self.to_string().encode_utf16().collect();
                if units.len() > limit {
                    Err(Error::StringLimit)
                } else {
                    Ok(Cow::Owned(units))
                }
            }
        }
    }

    /// Render this value to a bounded string for host output.
    pub fn try_display(&self, limit: usize) -> Result<String, Error> {
        if self.is_array() {
            let joined = self.array_join(&[])?;
            return Ok(String::from_utf16_lossy(&joined.try_string_units(limit)?));
        }
        Ok(String::from_utf16_lossy(&self.try_string_units(limit)?))
    }

    /// Numeric conversion that rejects ropes or flat strings beyond the host
    /// flattening limit instead of returning a silently wrong NaN.
    pub fn try_to_number(&self) -> Result<f64, Error> {
        match self {
            // ToNumber of a Date reads valueOf, the time value. A typed array
            // converts through its string form.
            Self::Object(o) if o.date_value().is_some() => o.intrinsic_date_number(),
            Self::Object(o) if o.conversion_primitive()?.is_some() => {
                Err(super::object::symbol_number_error())
            }
            Self::Object(o) => {
                if let Some(primitive) = o.symbol_wrapper_ordinary(false)? {
                    return primitive.try_to_number();
                }
                match o.ordinary_primitive()? {
                    // A WebAssembly.Global or a wrapper converts as the value its
                    // valueOf returns.
                    Some(primitive) => primitive.try_to_number(),
                    None => match o.typed_text()? {
                        Some(text) => {
                            Ok(number::to_number(&text.encode_utf16().collect::<Vec<_>>()))
                        }
                        None => Ok(f64::NAN),
                    },
                }
            }
            Self::RegExp { .. } => Ok(f64::NAN),
            Self::BigInt(_) => Err(super::bigint::to_number_error()),
            Self::Symbol(_) => Err(super::object::symbol_number_error()),
            Self::Scalar(word) => Ok(super::number(*word)),
            Self::String(_) | Self::Rope(_) => {
                let units = self.try_string_units(HOST_STRING_LIMIT)?;
                Ok(number::to_number(&units))
            }
        }
    }

    /// Compatibility numeric conversion. Interpreter paths use
    /// [`Self::try_to_number`] so ropes beyond the host flattening limit are
    /// rejected; this infallible form returns NaN for those values.
    pub fn to_number(&self) -> f64 {
        self.try_to_number().unwrap_or(f64::NAN)
    }

    /// Whether the value is an object, which a conversion has to give a primitive.
    pub(crate) fn is_object_like(&self) -> bool {
        matches!(self, Self::Object(_) | Self::RegExp { .. })
    }

    /// Whether loose equality has to convert one side: an object against a
    /// value that is not an object, null or undefined. Two objects compare by
    /// identity and nothing converts for a nullish value.
    pub(crate) fn equality_converts(&self, other: &Self) -> bool {
        let nullish = |value: &Self| value.as_scalar().is_some_and(Word::is_undefined_or_null);
        self.is_object_like() != other.is_object_like() && !nullish(self) && !nullish(other)
    }

    /// The time value of a Date object.
    pub fn date_value(&self) -> Option<f64> {
        match self {
            Self::Object(o) => o.date_value(),
            Self::Scalar(_)
            | Self::String(_)
            | Self::Rope(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// The byte length of a fixed, attached, non-shared, non-WebAssembly
    /// `ArrayBuffer`, or `None` for any other value (including views, proxies,
    /// detached, resizable, shared or WebAssembly memory buffers).
    ///
    /// Never runs JavaScript, allocates, or exposes borrowed backing memory.
    #[must_use]
    pub fn fixed_buffer_byte_length(&self) -> Option<usize> {
        match self {
            Self::Object(o) => o.fixed_buffer_byte_length(),
            Self::Scalar(_)
            | Self::String(_)
            | Self::Rope(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => None,
        }
    }

    /// Copies `dest.len()` bytes starting at `offset` from a fixed, attached,
    /// non-shared, non-WebAssembly `ArrayBuffer` into `dest`.
    ///
    /// Returns `true` when the copy succeeds. Returns `false` without mutating
    /// `dest` if this value is not such an `ArrayBuffer` (including views,
    /// proxies, detached, resizable, shared or WebAssembly memory buffers) or
    /// if `offset..offset + dest.len()` overflows or exceeds the buffer. Never
    /// allocates an intermediate `Vec`, invokes host or script callbacks, or
    /// exposes borrowed backing memory.
    #[must_use]
    pub fn copy_fixed_buffer_into(&self, offset: usize, dest: &mut [u8]) -> bool {
        match self {
            Self::Object(o) => o.copy_fixed_buffer_into(offset, dest),
            Self::Scalar(_)
            | Self::String(_)
            | Self::Rope(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => false,
        }
    }

    pub(crate) fn text(s: &str) -> Self {
        Self::String(s.encode_utf16().collect())
    }

    pub(crate) fn to_js_string(&self) -> Self {
        match self {
            Self::String(_) | Self::Rope(_) => self.clone(),
            // A description too long for `Symbol(...)` to be a string has no
            // text; the conversions that can throw check for it first.
            Self::Symbol(symbol) => symbol
                .symbol_text()
                .unwrap_or_else(|_| Self::text("Symbol")),
            Self::Scalar(_) | Self::Object(_) | Self::BigInt(_) | Self::RegExp { .. } => {
                Self::text(&self.to_string())
            }
        }
    }

    /// Whether this is a typed array whose string form is a hook, or an array that holds one:
    /// a `toString`, `join`, `valueOf` or `Symbol.toPrimitive` of its own or of a subclass. The
    /// host has no frame to run it, so the script converts the argument before `print` sees it.
    pub(crate) fn is_print_hook(&self) -> Result<bool, Error> {
        match self {
            Self::Object(object) if object.is_typed_array() => {
                Ok(!object.has_intrinsic_string_form()?)
            }
            Self::Object(object) if object.has_array_storage() => object.array_has_print_hook(),
            _ => Ok(false),
        }
    }

    /// Whether any argument of `print` is a [`Self::is_print_hook`].
    pub(crate) fn has_print_hook(args: &[Self]) -> Result<bool, Error> {
        for arg in args {
            if arg.is_print_hook()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Refuse arguments of `print` whose string form is a hook, for a host that was given them
    /// without a conversion frame. The rest convert on their own, or throw as they should.
    pub(crate) fn reject_typed_print_hooks(args: &[Self]) -> Result<(), Error> {
        if Self::has_print_hook(args)? {
            return Err(Error::Unsupported {
                offset: 0,
                opcode: "print conversion",
            });
        }
        Ok(())
    }

    /// Only perform object conversion when an intrinsic result is available.
    /// User-defined conversion methods need a general call path.
    pub(crate) fn intrinsic_string(&self) -> Result<Option<Self>, Error> {
        match self {
            Self::Object(object) => {
                if object.conversion_primitive()?.is_some() {
                    return Err(super::object::symbol_string_error());
                }
                if let Some(primitive) = object.symbol_wrapper_ordinary(true)? {
                    return primitive.intrinsic_string();
                }
                // Typed arrays have the prototype's own toString and valueOf.
                if let Some(text) = object.typed_text()? {
                    return Ok(Some(Self::text(&text)));
                }
                if let Some(text) = object.wasm_global_text()? {
                    return Ok(Some(text));
                }
                if let Some(primitive) = object.boxed_primitive()? {
                    return Ok(Some(primitive.to_js_string()));
                }
                if object.is_callable()? {
                    return object.intrinsic_function_string();
                }
                if object.has_conversion_hook()? {
                    return Ok(None);
                }
                if self.is_array() && !object.has("join".into())? {
                    return self.array_join(&[]).map(Some);
                }
                if self.is_regexp() {
                    let slash = Self::text("/");
                    let source = object.get(&"source".encode_utf16().collect::<Vec<_>>())?;
                    let flags = object.get(&"flags".encode_utf16().collect::<Vec<_>>())?;
                    return Ok(Some(slash.concat(&source)?.concat(&slash)?.concat(&flags)?));
                }
                // Without a concrete toString an error uses the ordinary
                // object tag, including an explicit Symbol.toStringTag.
                Ok(object
                    .tagged_object_string()?
                    .or_else(|| object.is_error().then(|| Self::text("[object Error]"))))
            }
            Self::RegExp { .. } => Ok(None),
            // Implicit conversion is an error; `String(symbol)` is not one.
            Self::Symbol(_) => Err(super::object::symbol_string_error()),
            _ => Ok(Some(self.to_js_string())),
        }
    }

    /// Whether this is a BigInt value.
    pub fn is_bigint(&self) -> bool {
        matches!(self, Self::BigInt(_))
    }

    /// Whether this is a symbol.
    pub fn is_symbol(&self) -> bool {
        matches!(self, Self::Symbol(_))
    }

    pub fn truthy(&self) -> bool {
        match self {
            Self::Object(_) | Self::Symbol(_) | Self::RegExp { .. } => true,
            Self::BigInt(value) => !value.is_zero(),
            Self::Scalar(word) => super::truthy(*word),
            Self::String(units) => !units.is_empty(),
            Self::Rope(rope) => !rope.is_empty(),
        }
    }

    pub(super) fn type_name(&self) -> Self {
        Self::text(match self {
            Self::String(_) | Self::Rope(_) => "string",
            Self::BigInt(_) => "bigint",
            Self::Symbol(_) => "symbol",
            Self::Object(object) if object.is_callback() => "function",
            Self::Object(_) | Self::RegExp { .. } => "object",
            Self::Scalar(w) if w.is_undefined() => "undefined",
            Self::Scalar(w) if w.is_boolean() => "boolean",
            Self::Scalar(w) if w.is_null() => "object",
            Self::Scalar(_) => "number",
        })
    }

    pub(crate) fn into_rope(self) -> Result<Rope, Error> {
        match self {
            Self::Rope(rope) => Ok(rope),
            Self::String(units) => Rope::from_shared_units(units).map_err(rope_error),
            Self::Scalar(_)
            | Self::Object(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => {
                let units: Vec<u16> = self.to_string().encode_utf16().collect();
                Rope::from_units(&units).map_err(rope_error)
            }
        }
    }

    fn append_units(value: &Self, output: &mut Vec<u16>) -> Result<(), Error> {
        match value {
            Self::String(units) => output.extend_from_slice(units),
            Self::Rope(rope) => {
                for chunk in rope.chunks() {
                    output.extend_from_slice(chunk);
                }
            }
            Self::Scalar(_)
            | Self::Object(_)
            | Self::BigInt(_)
            | Self::Symbol(_)
            | Self::RegExp { .. } => {
                unreachable!("strings were normalized first")
            }
        }
        Ok(())
    }

    /// Concatenates two primitive strings while deferring flat materialization
    /// to balanced zero-copy ropes once the combined length exceeds
    /// `FLAT_DEFERRED_CONCAT_THRESHOLD` or either operand is already a rope.
    ///
    /// Returns `(result, copied_bytes)` so callers can account for actual UTF-16
    /// payload bytes copied.
    pub(crate) fn concat_deferred(&self, other: &Self) -> Result<(Self, u64), Error> {
        /// Small combined strings stay flat to avoid rope node overhead;
        /// larger loop accumulations defer materialization into zero-copy ropes.
        const FLAT_DEFERRED_CONCAT_THRESHOLD: usize = 256;

        let left_len = self.string_len().expect("left operand is a string");
        let right_len = other.string_len().expect("right operand is a string");
        if left_len == 0 {
            return Ok((other.clone(), 0));
        }
        if right_len == 0 {
            return Ok((self.clone(), 0));
        }
        let length = left_len
            .checked_add(right_len)
            .ok_or(Error::StringOverflow)?;
        if length > MAX_STRING_LENGTH {
            return Err(Error::StringOverflow);
        }

        if length <= FLAT_DEFERRED_CONCAT_THRESHOLD
            && let (Some(l_units), Some(r_units)) = (self.as_utf16(), other.as_utf16())
        {
            let mut output = Vec::new();
            output
                .try_reserve_exact(length)
                .map_err(|_| Error::StringLimit)?;
            output.extend_from_slice(l_units);
            output.extend_from_slice(r_units);
            return Ok((
                Self::String(output.into()),
                (length as u64).saturating_mul(2),
            ));
        }

        let rope = self
            .clone()
            .into_rope()?
            .try_concat(&other.clone().into_rope()?)
            .map_err(rope_error)?;
        Ok((Self::Rope(rope), 0))
    }

    pub(super) fn concat(&self, other: &Self) -> Result<Self, Error> {
        if self.is_symbol() || other.is_symbol() {
            return Err(super::object::symbol_string_error());
        }
        let left = self.to_js_string();
        let right = other.to_js_string();
        let left_len = left.string_len().expect("normalized string");
        let right_len = right.string_len().expect("normalized string");
        let length = left_len
            .checked_add(right_len)
            .ok_or(Error::StringOverflow)?;
        if length > MAX_STRING_LENGTH {
            return Err(Error::StringOverflow);
        }

        if length <= MAX_FLAT_STRING_LENGTH {
            let mut output = Vec::new();
            output
                .try_reserve_exact(length)
                .map_err(|_| Error::StringLimit)?;
            Self::append_units(&left, &mut output)?;
            Self::append_units(&right, &mut output)?;
            return Ok(Self::String(output.into()));
        }

        let rope = left
            .into_rope()?
            .try_concat(&right.into_rope()?)
            .map_err(rope_error)?;
        Ok(Self::Rope(rope))
    }

    /// Reuse the same subtrees for repeated string fragments. Check the
    /// complete logical length before allocating any intermediate node.
    pub(crate) fn repeat_string(&self, count: f64) -> Result<Self, Error> {
        let len = self.string_len().expect("repeat receiver is a string");
        if count == 0.0 || len == 0 {
            return Ok(Self::text(""));
        }
        if count > (MAX_STRING_LENGTH / len) as f64 {
            return Err(Error::StringOverflow);
        }
        let mut n = count as usize;
        let mut chunk = self.clone().into_rope()?;
        let mut result = Rope::empty();
        while n != 0 {
            if n & 1 != 0 {
                result = result.try_concat(&chunk).map_err(rope_error)?;
            }
            n >>= 1;
            if n != 0 {
                chunk = chunk.try_concat(&chunk).map_err(rope_error)?;
            }
        }
        Ok(Self::Rope(result))
    }

    /// Build the padding as shared repeats and a prefix of the last
    /// repetition. Rounding up first could create an oversized rope even
    /// when the final padded length is valid.
    pub(crate) fn padded_rope(
        &self,
        length: usize,
        fill: Arc<[u16]>,
        at_start: bool,
    ) -> Result<Self, Error> {
        let needed = length - self.string_len().expect("string receiver");
        let remainder = needed % fill.len();
        let copies = needed / fill.len();
        let fill = Self::String(fill);
        let mut padding = fill.repeat_string(copies as f64)?;
        if remainder != 0 {
            let prefix = fill
                .into_rope()?
                .slice(0, remainder)
                .ok_or(Error::StringLimit)?;
            padding = padding.concat(&Self::Rope(prefix))?;
        }
        if at_start {
            padding.concat(self)
        } else {
            self.concat(&padding)
        }
    }

    pub(crate) fn compare_strings_bounded(
        &self,
        other: &Self,
        limit: usize,
    ) -> Result<Ordering, Error> {
        match (self, other) {
            (Self::String(left), Self::String(right)) => Ok(if Arc::ptr_eq(left, right) {
                Ordering::Equal
            } else {
                left.cmp(right)
            }),
            (Self::Rope(left), Self::Rope(right)) => {
                left.compare_bounded(right, limit).map_err(rope_error)
            }
            (Self::Rope(left), Self::String(right)) => {
                left.compare_units_bounded(right, limit).map_err(rope_error)
            }
            (Self::String(left), Self::Rope(right)) => Ok(right
                .compare_units_bounded(left, limit)
                .map_err(rope_error)?
                .reverse()),
            _ => unreachable!("caller checked string storage"),
        }
    }

    pub(crate) fn eq_strings_bounded(&self, other: &Self, limit: usize) -> Result<bool, Error> {
        if self.string_len() != other.string_len() {
            return Ok(false);
        }
        Ok(self.compare_strings_bounded(other, limit)? == Ordering::Equal)
    }

    fn compare_strings(&self, other: &Self, op: &str) -> Result<Option<bool>, Error> {
        if matches!(op, "eq" | "stricteq" | "neq" | "nstricteq")
            && self.string_len() != other.string_len()
        {
            return Ok(Some(matches!(op, "neq" | "nstricteq")));
        }
        if let (Self::Rope(left), Self::Rope(right)) = (self, other)
            && left.shares_storage(right)
        {
            return Ok(match op {
                "eq" | "stricteq" | "lesseq" | "ngreater" | "greatereq" | "nless" => Some(true),
                "neq" | "nstricteq" | "less" | "ngreatereq" | "greater" | "nlesseq" => Some(false),
                _ => None,
            });
        }
        let ordering = self.compare_strings_bounded(other, HOST_STRING_LIMIT)?;
        Ok(match op {
            "eq" | "stricteq" => Some(ordering == Ordering::Equal),
            "neq" | "nstricteq" => Some(ordering != Ordering::Equal),
            "less" | "ngreatereq" => Some(ordering == Ordering::Less),
            "lesseq" | "ngreater" => Some(ordering != Ordering::Greater),
            "greater" | "nlesseq" => Some(ordering == Ordering::Greater),
            "greatereq" | "nless" => Some(ordering != Ordering::Less),
            _ => None,
        })
    }

    // Preserve the original type of null, undefined and booleans for
    // abstract equality. Only string operands undergo numeric conversion.
    fn numeric_operand(&self) -> Result<Word, Error> {
        match self.as_scalar() {
            Some(value) => Ok(value),
            None => Ok(Word::from_number_purified(self.try_to_number()?)),
        }
    }

    /// The operands of `op` with symbol wrappers and Wasm globals unboxed,
    /// as required by their default primitive conversions. Strict
    /// equality never converts, and loose equality of two objects compares
    /// their identity.
    fn primitive_operands(&self, op: &str, other: &Self) -> Result<Option<(Self, Self)>, Error> {
        if matches!(op, "stricteq" | "nstricteq") {
            return Ok(None);
        }
        let objects = matches!((self, other), (Self::Object(_), Self::Object(_)));
        if objects && matches!(op, "eq" | "neq") {
            return Ok(None);
        }
        // `null` and `undefined` are loosely equal to each other and to
        // nothing else: an object is not converted to compare with them.
        let nullish = |value: &Self| matches!(value, Self::Scalar(word) if word.is_null() || word.is_undefined());
        if matches!(op, "eq" | "neq") && (nullish(self) || nullish(other)) {
            return Ok(None);
        }
        let primitive = |value: &Self| match value {
            Self::Object(object) => match object.wrapper_primitive()? {
                Some(symbol) => Ok(Some(Self::Symbol(symbol))),
                None => match object.symbol_wrapper_ordinary(false)? {
                    Some(value) => Ok(Some(value)),
                    None => object.ordinary_primitive(),
                },
            },
            _ => Ok(None),
        };
        let (left, right) = (primitive(self)?, primitive(other)?);
        if left.is_none() && right.is_none() {
            return Ok(None);
        }
        Ok(Some((
            left.unwrap_or_else(|| self.clone()),
            right.unwrap_or_else(|| other.clone()),
        )))
    }

    /// The operand of a unary operator that converts it to a number, with a
    /// `WebAssembly.Global` replaced by its value.
    pub(super) fn wasm_operand(self) -> Result<Self, Error> {
        match &self {
            Self::Object(object) => Ok(object.ordinary_primitive()?.unwrap_or(self)),
            _ => Ok(self),
        }
    }

    pub(super) fn compare(&self, op: &str, other: &Self) -> Result<Option<bool>, Error> {
        if let Some((left, right)) = self.primitive_operands(op, other)? {
            return left.compare(op, &right);
        }
        // A symbol equals only itself, and has no order.
        if self.is_symbol() || other.is_symbol() {
            let same = self == other;
            return match op {
                "eq" | "stricteq" => Ok(Some(same)),
                "neq" | "nstricteq" => Ok(Some(!same)),
                _ => Err(super::object::symbol_number_error()),
            };
        }
        // Loose equality with a Date converts the Date by ToPrimitive with the
        // default hint, which is its string form. Only null, undefined and
        // objects are decided without it.
        if matches!(op, "eq" | "neq") && self.date_value().is_some() != other.date_value().is_some()
        {
            let rest = if self.date_value().is_some() {
                other
            } else {
                self
            };
            return Ok(match rest {
                Self::Object(_) => Some(op == "neq"),
                Self::Scalar(w) if w.is_undefined_or_null() => Some(op == "neq"),
                _ => None,
            });
        }
        if self.is_bigint() || other.is_bigint() {
            if let (Self::BigInt(left), Self::BigInt(right)) = (self, other) {
                return Ok(Some(super::bigint::compare_bigint_bigint(left, op, right)));
            }
            if matches!(op, "stricteq" | "nstricteq") {
                return Ok(Some(op == "nstricteq"));
            }
            let result = match self {
                Self::BigInt(left) => super::bigint::compare_bigint_other(left, op, other)?,
                _ => match other {
                    Self::BigInt(right) => super::bigint::compare_other_bigint(self, op, right)?,
                    _ => unreachable!("one side is a BigInt"),
                },
            };
            return Ok(Some(result));
        }
        if self.is_string_like() && other.is_string_like() {
            return self.compare_strings(other, op);
        }
        match (self, other) {
            (Self::Object(a), Self::Object(b)) => Ok(Some(match op {
                "eq" | "stricteq" => a == b,
                "neq" | "nstricteq" => a != b,
                // Two Dates order by their time values (valueOf with the number hint).
                _ if a.date_value().is_some() && b.date_value().is_some() => {
                    return Ok(super::compare(
                        op,
                        self.numeric_operand()?,
                        other.numeric_operand()?,
                    ));
                }
                _ => return Ok(None),
            })),
            (Self::Scalar(a), Self::Scalar(b)) => Ok(super::compare(op, *a, *b)),
            _ if op == "stricteq" => Ok(Some(false)),
            _ if op == "nstricteq" => Ok(Some(true)),
            // Loose equality with nullish primitives never coerces the other value.
            _ if matches!(op, "eq" | "neq")
                && (self.as_scalar().is_some_and(Word::is_undefined_or_null)
                    || other.as_scalar().is_some_and(Word::is_undefined_or_null)) =>
            {
                Ok(Some(op == "neq"))
            }
            (Self::Object(_), _) if let Some(left) = self.intrinsic_string()? => {
                left.compare(op, other)
            }
            (_, Self::Object(_)) if let Some(right) = other.intrinsic_string()? => {
                self.compare(op, &right)
            }
            _ => Ok(super::compare(
                op,
                self.numeric_operand()?,
                other.numeric_operand()?,
            )),
        }
    }

    pub(super) fn binary(&self, op: &str, other: &Self) -> Result<Option<Self>, Error> {
        if let (Self::Scalar(a), Self::Scalar(b)) = (self, other) {
            return Ok(super::binary(op, *a, *b).map(Self::Scalar));
        }
        if let Some((left, right)) = self.primitive_operands(op, other)? {
            return left.binary(op, &right);
        }
        if self.is_symbol() || other.is_symbol() {
            if matches!(
                op,
                "eq" | "neq"
                    | "stricteq"
                    | "nstricteq"
                    | "less"
                    | "lesseq"
                    | "greater"
                    | "greatereq"
            ) {
                return Ok(self
                    .compare(op, other)?
                    .map(|b| Self::Scalar(Word::from_bool(b))));
            }
            // `+` with a string, or an object that stringifies, converts the
            // symbol to a string; any other use converts it to a number.
            let to_string = op == "add"
                && (self.is_string_like()
                    || other.is_string_like()
                    || matches!(self, Self::Object(_))
                    || matches!(other, Self::Object(_)));
            return Err(if to_string {
                super::object::symbol_string_error()
            } else {
                super::object::symbol_number_error()
            });
        }
        if self.is_bigint() || other.is_bigint() {
            if matches!(
                op,
                "eq" | "neq"
                    | "stricteq"
                    | "nstricteq"
                    | "less"
                    | "lesseq"
                    | "greater"
                    | "greatereq"
            ) {
                return Ok(self
                    .compare(op, other)?
                    .map(|b| Self::Scalar(Word::from_bool(b))));
            }
            if let (Self::BigInt(left), Self::BigInt(right)) = (self, other) {
                return super::bigint::binary(op, left, right).map(Some);
            }
            // Addition with a string (or an object that stringifies) is
            // concatenation; every other mixed use is a TypeError.
            if !(op == "add"
                && (self.is_string_like()
                    || other.is_string_like()
                    || matches!(self, Self::Object(_))
                    || matches!(other, Self::Object(_))))
            {
                return Err(super::bigint::mix_error(op));
            }
        }
        if op == "add" {
            // Addition converts a Date with the default hint, to its string form.
            if self.date_value().is_some() || other.date_value().is_some() {
                return Ok(None);
            }
            let left = self
                .intrinsic_string()?
                .unwrap_or_else(|| self.to_js_string());
            let right = other
                .intrinsic_string()?
                .unwrap_or_else(|| other.to_js_string());
            return left.concat(&right).map(Some);
        }
        if matches!(
            op,
            "eq" | "neq" | "stricteq" | "nstricteq" | "less" | "lesseq" | "greater" | "greatereq"
        ) {
            return Ok(self
                .compare(op, other)?
                .map(|b| Self::Scalar(Word::from_bool(b))));
        }
        Ok(super::binary(op, self.numeric_operand()?, other.numeric_operand()?).map(Self::Scalar))
    }
}

fn rope_error(error: RopeError) -> Error {
    match error {
        RopeError::LengthOverflow => Error::StringOverflow,
        RopeError::LimitExceeded | RopeError::AllocationFailed => Error::StringLimit,
    }
}

/// Shell rendering replaces lone surrogates only at the UTF-8 boundary.
/// Use [RuntimeValue::as_utf16] for lossless flat access and
/// [RuntimeValue::code_unit_at] for rope indexing.
impl fmt::Display for RuntimeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Object(o) => o.display(f),
            Self::RegExp { source, flags } => {
                write!(f, "/{}/{}", String::from_utf16_lossy(source), flags)
            }
            Self::String(units) => f.write_str(&String::from_utf16_lossy(units)),
            Self::BigInt(value) => write!(f, "{value}"),
            Self::Symbol(symbol) => match symbol.symbol_text() {
                Ok(text) => text.fmt(f),
                Err(_) => f.write_str("Symbol"),
            },
            Self::Rope(rope) => match rope.flatten(HOST_STRING_LIMIT) {
                Ok(units) => f.write_str(&String::from_utf16_lossy(&units)),
                Err(_) => write!(f, "[rope with {} code units]", rope.len()),
            },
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

#[cfg(test)]
mod tests {
    use super::{Error, MAX_FLAT_STRING_LENGTH, RuntimeValue};

    fn rope_value() -> RuntimeValue {
        let mut value = RuntimeValue::text("x");
        for _ in 0..17 {
            value = value.concat(&value).unwrap();
        }
        assert_eq!(value.string_len(), Some(131072));
        assert!(value.is_rope());
        value
    }

    #[test]
    fn short_concatenation_stays_flat() {
        let value = RuntimeValue::text("ab")
            .concat(&RuntimeValue::text("cd"))
            .unwrap();
        assert!(matches!(value, RuntimeValue::String(_)));
        assert_eq!(value.as_utf16(), Some(&[0x61, 0x62, 0x63, 0x64][..]));
    }

    #[test]
    fn large_concatenation_uses_a_rope_for_length_and_indexing() {
        let value = rope_value();
        assert!(value.as_utf16().is_none());
        assert_eq!(value.as_rope().unwrap().len(), 131072);
        assert_eq!(value.code_unit_at(0), Some(u16::from(b'x')));
        assert_eq!(value.code_unit_at(8191), Some(u16::from(b'x')));
        assert_eq!(value.code_unit_at(131072), None);
        assert_eq!(value.string_len(), Some(131072));
        assert!(value.try_to_number().unwrap().is_nan());
        assert_eq!(
            value.try_string_units(MAX_FLAT_STRING_LENGTH),
            Err(Error::StringLimit)
        );

        let mut huge = value;
        for _ in 0..8 {
            huge = huge.concat(&huge).unwrap();
        }
        assert_eq!(huge.string_len(), Some(33_554_432));
        assert_eq!(huge.try_to_number(), Err(Error::StringLimit));
    }

    #[test]
    fn rope_equality_compares_code_units_without_flattening() {
        let value = rope_value();
        let flat = RuntimeValue::String(vec![u16::from(b'x'); 131072].into());
        assert_eq!(value, flat);
        assert_ne!(value, RuntimeValue::text("x"));
        assert_eq!(value.compare("eq", &flat), Ok(Some(true)));
        assert_eq!(value.compare("less", &flat), Ok(Some(false)));
    }

    #[test]
    fn maximum_length_overflow_is_distinct_from_host_limits() {
        let mut value = RuntimeValue::text("l");
        for _ in 0..30 {
            value = value.concat(&value).unwrap();
        }
        assert_eq!(value.string_len(), Some(1 << 30));
        assert_eq!(value.concat(&value), Err(Error::StringOverflow));
        assert_eq!(value.try_to_number(), Err(Error::StringLimit));
    }

    #[test]
    fn identical_rope_roots_compare_without_walking_code_units() {
        let mut value = rope_value();
        for _ in 0..13 {
            value = value.concat(&value).unwrap();
        }
        assert_eq!(value.string_len(), Some(1 << 30));
        assert_eq!(value, value.clone());
        assert_eq!(value.compare("eq", &value), Ok(Some(true)));
        assert_eq!(value.compare("less", &value), Ok(Some(false)));
    }
}
