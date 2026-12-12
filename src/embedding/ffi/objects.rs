// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSObjectRef.{h,cpp} and
// JSValueRef.{h,cpp}. See src/embedding/NOTICE for paths and original terms.

use super::{
    Failure, JSContextRef, JSObjectRef, JSStringRef, JSValueRef, OpaqueJSContext, Value, decode,
    finish, value_ref,
};
use crate::embedding::Object;
use std::{ffi::c_uint, ptr};

/// Only array snapshots are arrays. A length property alone is insufficient.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueIsArray(ctx: JSContextRef, value: JSValueRef) -> bool {
    matches!(decode(ctx, value), Some(Value::Object(o)) if matches!(o.as_ref(), Object::Data { array: true, .. }))
}

/// Return the same object, or a fresh wrapper for a non-nullish primitive.
/// Null and undefined fail. Returned handles belong to this context.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for
/// one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueToObject(
    ctx: JSContextRef,
    value: JSValueRef,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let result = ctx.to_object(value.addr());
    // SAFETY: The caller guarantees exclusive slot access or null.
    value_ref(unsafe { finish(&ctx, exception, result) }).cast_mut()
}

/// Test for an own data property, including properties whose value is undefined.
///
/// # Safety
/// A non-null name must be a live JSStringRef from this library for this call.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectHasProperty(
    ctx: JSContextRef,
    object: JSObjectRef,
    name: JSStringRef,
) -> bool {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    // SAFETY: The caller keeps the immutable name alive through lookup.
    unsafe { name.as_ref() }.is_some_and(|s| ctx.has_property(object.addr(), s.units()))
}

/// Read an own data property by its exact UTF-16 name. A missing key yields
/// JavaScript undefined. Invalid receivers fail with a null pointer.
///
/// # Safety
/// A non-null name must be a live JSStringRef from this library for this call.
/// A non-null exception slot must be aligned and exclusively writable for
/// one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectGetProperty(
    ctx: JSContextRef,
    object: JSObjectRef,
    name: JSStringRef,
    exception: *mut JSValueRef,
) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // SAFETY: The caller keeps the immutable name alive through lookup.
    let result = unsafe { name.as_ref() }
        .ok_or(Failure::Unsupported)
        .and_then(|s| ctx.get_property(object.addr(), s.units()));
    // SAFETY: The caller guarantees exclusive slot access or null.
    value_ref(unsafe { finish(&ctx, exception, result) })
}

/// Read the property named by the decimal representation of an unsigned index.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for
/// one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectGetPropertyAtIndex(
    ctx: JSContextRef,
    object: JSObjectRef,
    index: c_uint,
    exception: *mut JSValueRef,
) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    let key: Vec<u16> = index.to_string().encode_utf16().collect();
    let result = ctx.get_property(object.addr(), &key);
    // SAFETY: The caller guarantees exclusive slot access or null.
    value_ref(unsafe { finish(&ctx, exception, result) })
}
