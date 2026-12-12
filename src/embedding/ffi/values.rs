// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSValueRef.h and JSValueRef.cpp.
// Full original terms and notices are in src/embedding/NOTICE.

use super::{
    Failure, JSContextRef, JSStringRef, JSType, JSValueRef, OpaqueJSContext, Value, decode, finish,
    value_ref,
};
use crate::{api_string::JSStringCreateWithCharacters, json, numeric, values::ValueBits};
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
    make(ctx, ValueBits::from_number_purified(value))
}

/// Copy a string's code units into the context. Null means the empty string.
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

/// Compare primitive values with JavaScript's abstract equality rules.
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
    let result = match (ctx.decode(a.addr()), ctx.decode(b.addr())) {
        (Some(a), Some(b)) => a.equal(&b),
        _ => Err(Failure::Unsupported),
    };
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(false)
}

/// Convert to a number, signaling an exception for a symbol or unknown token.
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
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return f64::NAN;
    };
    let result = ctx
        .decode(value.addr())
        .ok_or(Failure::Unsupported)
        .and_then(|v| v.number());
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(f64::NAN)
}

macro_rules! integer_conversion {
    ($name:ident, $convert:ident, $ty:ty) => {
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
            // SAFETY: JSValueToNumber has the same exception slot contract.
            numeric::$convert(unsafe { JSValueToNumber(ctx, value, exception) })
        }
    };
}
integer_conversion!(JSValueToInt32, to_int32, i32);
integer_conversion!(JSValueToUInt32, to_uint32, u32);
integer_conversion!(JSValueToInt64, to_int64, i64);
integer_conversion!(JSValueToUInt64, to_uint64, u64);

fn copy_units(units: &[u16]) -> JSStringRef {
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
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let result = ctx
        .decode(value.addr())
        .ok_or(Failure::Unsupported)
        .and_then(|v| v.text().map(|units| copy_units(&units)));
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(ptr::null_mut())
}

/// Parse a JSON primitive. Invalid JSON and unsupported containers return null.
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
    let units = string.units();
    // Reject containers before recursing into an unsupported object graph.
    if matches!(
        units.iter().find(|&&c| !matches!(c, 9 | 10 | 13 | 32)),
        Some(0x5b | 0x7b)
    ) {
        return ptr::null();
    }
    value_ref(match json::parse(units) {
        Ok(json::Value::Null) => ctx.immediate(ValueBits::NULL),
        Ok(json::Value::Bool(b)) => ctx.immediate(ValueBits::from_bool(b)),
        Ok(json::Value::Number(n)) => ctx.immediate(ValueBits::from_number_purified(n)),
        Ok(json::Value::String(s)) => ctx.allocate(Value::String(s.into())),
        _ => None,
    })
}

/// Serialize a primitive. Indentation only affects containers. Undefined and
/// symbols have no JSON representation. This call clears the slot on success.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from any input. Release a non-null result with JSStringRelease.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueCreateJSONString(
    ctx: JSContextRef,
    value: JSValueRef,
    _indent: u32,
    exception: *mut JSValueRef,
) -> JSStringRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    if !exception.is_null() {
        // SAFETY: The caller provided an aligned, writable slot.
        unsafe { exception.write(ptr::null()) };
    }
    let json = match ctx.decode(value.addr()) {
        Some(Value::Null) => json::Value::Null,
        Some(Value::Boolean(b)) => json::Value::Bool(b),
        Some(Value::Number(n)) => json::Value::Number(n),
        Some(Value::String(s)) => json::Value::String(s.to_vec()),
        Some(Value::Undefined | Value::Symbol(_)) => return ptr::null_mut(),
        _ => {
            // SAFETY: The caller guarantees exclusive slot access or null.
            unsafe { finish(&ctx, exception, Err::<(), _>(Failure::Unsupported)) };
            return ptr::null_mut();
        }
    };
    copy_units(&json::stringify(&json).encode_utf16().collect::<Vec<_>>())
}

/// Add one protection to a context-owned cell. Immediate scalars need no root.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueProtect(ctx: JSContextRef, value: JSValueRef) {
    if let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) {
        ctx.protect(value.addr(), true);
    }
}

/// Remove one protection without underflow. The context still owns the value.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueUnprotect(ctx: JSContextRef, value: JSValueRef) {
    if let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) {
        ctx.protect(value.addr(), false);
    }
}
