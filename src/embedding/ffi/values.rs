// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSValueRef.h and JSValueRef.cpp.
// Full original terms and notices are in src/embedding/NOTICE.

use super::class_object;
use super::{
    Evaluated, JSContextRef, JSStringRef, JSType, JSValueRef, OpaqueJSContext, Value, decode,
    finish, value_ref,
};
use crate::embedding::context::SYMBOL_TO_STRING;
use crate::embedding::{Failure, JSRelationCondition, bigint};
use crate::{api_string::JSStringCreateWithCharacters, bigint::BigInt, values::ValueBits};
use std::{ptr, sync::Arc};

fn make(ctx: JSContextRef, word: ValueBits) -> JSValueRef {
    value_ref(OpaqueJSContext::lookup(ctx.addr()).and_then(|ctx| ctx.immediate(word)))
}

// SAFETY: Each export below is the unique definition of its JSValueRef.h symbol.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueMakeUndefined(ctx: JSContextRef) -> JSValueRef {
    make(ctx, ValueBits::UNDEFINED)
}

// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueMakeNull(ctx: JSContextRef) -> JSValueRef {
    make(ctx, ValueBits::NULL)
}

// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueMakeBoolean(ctx: JSContextRef, value: bool) -> JSValueRef {
    make(ctx, ValueBits::from_bool(value))
}

// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueMakeNumber(ctx: JSContextRef, value: f64) -> JSValueRef {
    let word = ValueBits::from_number_purified(value);
    let id = word.raw() as usize;
    if OpaqueJSContext::issued_number(ctx.addr(), id).is_some() {
        return value_ref(Some(id));
    }
    make(ctx, word)
}

fn store_bigint(ctx: &OpaqueJSContext, n: BigInt) -> Result<usize, Failure> {
    ctx.allocate(Value::BigInt(Arc::new(n)))
        .ok_or(Failure::Execution)
}

macro_rules! bigint_constructor {
    ($name:ident, $ty:ty, $convert:expr) => {
        /// Create an exact BigInt. Non-integral and non-finite doubles fail.
        ///
        /// # Safety
        /// A non-null exception slot must be aligned and exclusively writable
        /// for one JSValueRef, disjoint from any input.
        // SAFETY: Each invocation exports a distinct JSValueRef.h constructor with its declared ABI.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            ctx: JSContextRef,
            value: $ty,
            exception: *mut JSValueRef,
        ) -> JSValueRef {
            let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
                return ptr::null();
            };
            // Only a double can fail to be an integer.
            let converted: Result<BigInt, Failure> = ($convert)(value);
            let result = converted
                .map_err(|_| ctx.range_error("Not an integer"))
                .and_then(|n| store_bigint(&ctx, n));
            // SAFETY: The caller guarantees exclusive slot access or null.
            value_ref(unsafe { finish(&ctx, exception, result) })
        }
    };
}

bigint_constructor!(JSBigIntCreateWithInt64, i64, |n| Ok(BigInt::from_i64(n)));
bigint_constructor!(JSBigIntCreateWithUInt64, u64, |n| Ok(BigInt::from_u64(n)));
bigint_constructor!(JSBigIntCreateWithDouble, f64, bigint::from_double);

/// Parse an integer string, borrowing its UTF-16 contents only during this call.
///
/// # Safety
/// A non-null string must be a live JSStringRef from this library for the call.
/// A non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from the borrowed input.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSBigIntCreateWithString(
    ctx: JSContextRef,
    string: JSStringRef,
    exception: *mut JSValueRef,
) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // SAFETY: The caller keeps the immutable string alive throughout parsing.
    let result = unsafe { string.as_ref() }
        .ok_or(Failure::Unsupported)
        .and_then(|s| {
            bigint::parse(s.units()).map_err(|failure| match failure {
                Failure::Syntax => ctx.syntax_error("Failed to parse String to BigInt"),
                other => other,
            })
        })
        .and_then(|n| store_bigint(&ctx, n));
    // SAFETY: The caller guarantees exclusive slot access or null.
    value_ref(unsafe { finish(&ctx, exception, result) })
}

/// Copy a string's code units into the context group. Null means the empty string.
///
/// # Safety
/// A non-null string must be a live JSStringRef from this library for the call.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueMakeString(ctx: JSContextRef, string: JSStringRef) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // SAFETY: The caller keeps the immutable input alive through the copy.
    let units = unsafe { string.as_ref() }.map_or(&[][..], |s| s.units());
    value_ref(ctx.allocate(Value::String(Arc::from(units))))
}

/// Create a fresh symbol even if another symbol has the same description.
///
/// # Safety
/// A non-null description must be a live JSStringRef from this library for the call.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueMakeSymbol(
    ctx: JSContextRef,
    description: JSStringRef,
) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // SAFETY: The caller keeps the immutable input alive through the copy.
    let text = unsafe { description.as_ref() }.map(|s| s.units().into());
    value_ref(ctx.allocate(Value::Symbol(Arc::new(text))))
}

macro_rules! predicate {
    ($name:ident, $kind:ident) => {
        // SAFETY: Each invocation defines a distinct predicate declared in JSValueRef.h.
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(ctx: JSContextRef, value: JSValueRef) -> bool {
            decode(ctx, value).is_some_and(|v| v.ty() == JSType::$kind)
        }
    };
}
predicate!(JSValueIsUndefined, Undefined);
predicate!(JSValueIsNull, Null);
predicate!(JSValueIsBoolean, Boolean);
predicate!(JSValueIsNumber, Number);
predicate!(JSValueIsString, String);
predicate!(JSValueIsObject, Object);
predicate!(JSValueIsSymbol, Symbol);
predicate!(JSValueIsBigInt, BigInt);

// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueIsStrictEqual(ctx: JSContextRef, a: JSValueRef, b: JSValueRef) -> bool {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    match (ctx.decode(a.addr()), ctx.decode(b.addr())) {
        (Some(a), Some(b)) => a.strict_equal(&b),
        _ => false,
    }
}

/// Compare primitives and wrappers, or test object identity.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from any input.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueIsEqual(
    ctx: JSContextRef,
    a: JSValueRef,
    b: JSValueRef,
    exception: *mut JSValueRef,
) -> bool {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    let result = ctx.equal(a.addr(), b.addr());
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(false)
}

/// Test loose equality, then relational order for two values in this group.
///
/// Unordered comparisons leave the exception slot untouched. A failed
/// conversion reports an exception and returns the Undefined relation.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable
/// for one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueCompare(
    ctx: JSContextRef,
    left: JSValueRef,
    right: JSValueRef,
    exception: *mut JSValueRef,
) -> JSRelationCondition {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return JSRelationCondition::Undefined;
    };
    let result = ctx.compare(left.addr(), right.addr());
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(JSRelationCondition::Undefined)
}

macro_rules! comparison {
    ($(#[$doc:meta])* $name:ident, $ty:ty, $method:ident, $convert:path) => {
        $(#[$doc])*
        ///
        /// Unordered comparisons leave the exception slot untouched. A failed
        /// conversion reports an exception and returns the Undefined relation.
        ///
        /// # Safety
        /// A non-null exception slot must be aligned and exclusively writable
        /// for one JSValueRef, disjoint from the inputs.
        // SAFETY: Each invocation defines a distinct JSValueRef.h export with its declared types.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            ctx: JSContextRef,
            left: JSValueRef,
            right: $ty,
            exception: *mut JSValueRef,
        ) -> JSRelationCondition {
            let context = ctx;
            let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
                return JSRelationCondition::Undefined;
            };
            // SAFETY: The caller guarantees exclusive slot access or null.
            let Some(input) = (unsafe { numeric_input(&ctx, context, left, exception) }) else {
                return JSRelationCondition::Undefined;
            };
            let result = ctx.$method(input, $convert(right));
            // SAFETY: The caller guarantees exclusive slot access or null.
            unsafe { finish(&ctx, exception, result) }.unwrap_or(JSRelationCondition::Undefined)
        }
    };
}

comparison!(
    /// Compare the numeric value of the left operand with an exact signed integer.
    JSValueCompareInt64, i64, compare_integer, BigInt::from_i64
);
comparison!(
    /// Compare the numeric value of the left operand with an exact unsigned integer.
    JSValueCompareUInt64, u64, compare_integer, BigInt::from_u64
);
comparison!(
    /// Compare the numeric value of the left operand with a binary64 number.
    JSValueCompareDouble, f64, compare_double, std::convert::identity
);

/// Convert to a number, signaling an exception for unsupported coercions.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from any input.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueToNumber(
    ctx: JSContextRef,
    value: JSValueRef,
    exception: *mut JSValueRef,
) -> f64 {
    if let Some(n) = OpaqueJSContext::issued_number(ctx.addr(), value.addr()) {
        return n;
    }
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return f64::NAN;
    };
    if let Some(number) = ctx.try_immediate_number(value.addr()) {
        return number;
    }
    // SAFETY: The caller guarantees exclusive slot access or null.
    let Some(input) = (unsafe { numeric_input(&ctx, context, value, exception) }) else {
        return f64::NAN;
    };
    let result = ctx.to_number(input);
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(f64::NAN)
}

/// The value to convert to a number, after any convertToType callback.
///
/// # Safety
/// A non-null exception slot must be exclusively writable for one JSValueRef.
unsafe fn numeric_input(
    ctx: &OpaqueJSContext,
    context: JSContextRef,
    value: JSValueRef,
    exception: *mut JSValueRef,
) -> Option<usize> {
    let thrown =
        match class_object::converted(ctx, context, value.addr(), class_object::NUMBER_HINT) {
            // A primitive needs no conversion. An object converts once, in
            // the realm, so its methods run once.
            Ok(input)
                if matches!(
                    ctx.decode(input),
                    Some(
                        Value::Undefined
                            | Value::Null
                            | Value::Boolean(_)
                            | Value::Number(_)
                            | Value::BigInt(_)
                            | Value::String(_)
                    )
                ) =>
            {
                return Some(input);
            }
            Ok(input) => match ctx.instance_to_number(input) {
                Ok(Evaluated::Normal(number)) => return Some(number),
                Ok(Evaluated::Thrown(thrown)) => thrown,
                Ok(Evaluated::Discarded) => return None,
                Err(failure) => ctx.exception(failure),
            },
            Err(thrown) => thrown,
        };
    if !exception.is_null() {
        // SAFETY: The caller grants an exclusive aligned slot.
        unsafe { exception.write(value_ref(Some(thrown))) };
    }
    None
}

macro_rules! integer_conversion {
    ($name:ident, $ty:ty) => {
        /// Truncate and reduce modulo the width of the target integer.
        ///
        /// # Safety
        /// A non-null exception slot must be aligned and exclusively writable
        /// for one JSValueRef, disjoint from any input.
        // SAFETY: Each invocation defines a distinct JSValueRef.h conversion with its declared width.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(
            ctx: JSContextRef,
            value: JSValueRef,
            exception: *mut JSValueRef,
        ) -> $ty {
            let context = ctx;
            let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
                return 0;
            };
            // SAFETY: The caller guarantees exclusive slot access or null.
            let Some(input) = (unsafe { numeric_input(&ctx, context, value, exception) }) else {
                return 0;
            };
            let result = ctx.to_uint64(input);
            // SAFETY: The caller guarantees exclusive slot access or null.
            unsafe { finish(&ctx, exception, result) }.unwrap_or(0) as $ty
        }
    };
}
integer_conversion!(JSValueToInt32, i32);
integer_conversion!(JSValueToUInt32, u32);
integer_conversion!(JSValueToInt64, i64);
integer_conversion!(JSValueToUInt64, u64);

pub(super) fn copy_units(units: &[u16]) -> JSStringRef {
    // SAFETY: A slice is aligned, non-null even when empty and readable for
    // its length. JSStringCreateWithCharacters copies it before returning.
    unsafe { JSStringCreateWithCharacters(units.as_ptr(), units.len()) }
}

/// Return an independently owned JSStringRef. The caller must release it.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from any input.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueToStringCopy(
    ctx: JSContextRef,
    value: JSValueRef,
    exception: *mut JSValueRef,
) -> JSStringRef {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let value =
        match class_object::converted(&ctx, context, value.addr(), class_object::STRING_HINT) {
            Ok(input) => ptr::without_provenance::<std::ffi::c_void>(input),
            Err(thrown) => {
                if !exception.is_null() {
                    // SAFETY: The caller guarantees exclusive slot access.
                    unsafe { exception.write(value_ref(Some(thrown))) };
                }
                return ptr::null_mut();
            }
        };
    // Class instances convert as scripts do, through their prototype chain.
    let primitive = if ctx.is_live_function(value.addr()) || ctx.is_c_object(value.addr()) {
        match ctx.function_to_string(value.addr()) {
            Ok(Evaluated::Normal(text)) => ctx.string_input(text),
            Ok(Evaluated::Thrown(thrown)) => {
                if !exception.is_null() {
                    // SAFETY: The caller guarantees exclusive slot access.
                    unsafe { exception.write(value_ref(Some(thrown))) };
                }
                return ptr::null_mut();
            }
            Ok(Evaluated::Discarded) => return ptr::null_mut(),
            Err(failure) => Err(failure),
        }
    } else {
        ctx.string_input(value.addr())
    };
    let result = primitive.and_then(|v| v.text().map(|units| copy_units(&units)));
    // An ordinary object has no stored string. It converts in the realm, as
    // a script would.
    let result = result.or_else(|failure| {
        match ctx.decode(value.addr()) {
            Some(Value::Symbol(_)) => return Err(ctx.type_error(SYMBOL_TO_STRING)),
            Some(Value::Object(_)) if !matches!(failure, Failure::Thrown(_)) => {}
            _ => return Err(failure),
        }
        match ctx.function_to_string(value.addr())? {
            Evaluated::Normal(text) => ctx
                .string_input(text)?
                .text()
                .map(|units| copy_units(&units)),
            Evaluated::Thrown(thrown) => Err(Failure::Thrown(thrown)),
            Evaluated::Discarded => Err(failure),
        }
    });
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(ptr::null_mut())
}

/// Parse strict JSON into group-owned values. Invalid or oversized input returns null.
///
/// # Safety
/// A non-null string must be a live JSStringRef from this library for the call.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueMakeFromJSONString(
    ctx: JSContextRef,
    string: JSStringRef,
) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // SAFETY: The caller keeps the immutable JSON input alive throughout parsing.
    let Some(string) = (unsafe { string.as_ref() }) else {
        return ptr::null();
    };
    value_ref(ctx.parse_json(string.units()))
}

/// Serialize own data properties with up to ten spaces per indentation level.
/// Undefined and symbols have no top-level representation. Success clears the
/// exception slot. Cycles and expansion limits return null and set the slot.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from any input. Release a non-null result with JSStringRelease.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueCreateJSONString(
    ctx: JSContextRef,
    value: JSValueRef,
    indent: u32,
    exception: *mut JSValueRef,
) -> JSStringRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    if !exception.is_null() {
        // SAFETY: The caller provided an aligned, writable slot.
        unsafe { exception.write(ptr::null()) };
    }
    let result = ctx
        .stringify_json(value.addr(), indent)
        .or_else(|failure| match failure {
            Failure::Thrown(_) => Err(failure),
            _ => ctx.stringify_in_realm(value.addr(), indent),
        });
    // SAFETY: The caller supplies an exclusively writable slot or null.
    match unsafe { finish(&ctx, exception, result) } {
        Some(Some(text)) => copy_units(&text.encode_utf16().collect::<Vec<_>>()),
        _ => ptr::null_mut(),
    }
}

/// Add one protection to a group-owned cell. Immediate scalars need no root.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueProtect(ctx: JSContextRef, value: JSValueRef) {
    if let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) {
        ctx.protect(value.addr(), true);
    }
}

/// Remove one protection without underflow. The group still owns the value.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueUnprotect(ctx: JSContextRef, value: JSValueRef) {
    if let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) {
        ctx.protect(value.addr(), false);
    }
}
