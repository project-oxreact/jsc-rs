// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSObjectRef.{h,cpp} and
// JSValueRef.{h,cpp}. See src/embedding/NOTICE for paths and original terms.

use super::{
    Failure, JSContextRef, JSObjectRef, JSStringRef, JSValueRef, OpaqueJSContext, Value,
    class_object, decode, finish, value_ref,
};
use crate::embedding::{Construction, Object};
use std::{ffi::c_uint, ptr};

/// Only array snapshots are arrays. A length property alone is insufficient.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueIsArray(ctx: JSContextRef, value: JSValueRef) -> bool {
    matches!(decode(ctx, value), Some(Value::Object(o)) if matches!(o.as_ref(), Object::Data { array: true, .. }))
}

/// Test for a Date time slot, including invalid Dates. Tokens are never dereferenced.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueIsDate(ctx: JSContextRef, value: JSValueRef) -> bool {
    decode(ctx, value).is_some_and(|v| v.date().is_some())
}

/// Return the same object, or a fresh wrapper for a non-nullish primitive.
/// Null and undefined fail. Returned handles belong to this context group.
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

/// Return the direct prototype handle, including a JS null value for the
/// end of the chain. Invalid tokens and unsupported objects return C null.
/// The context group owns the result. Input tokens are never dereferenced.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectGetPrototype(ctx: JSContextRef, object: JSObjectRef) -> JSValueRef {
    value_ref(OpaqueJSContext::lookup(ctx.addr()).and_then(|ctx| ctx.prototype(object.addr())))
}

/// Link ordinary objects and arrays in this context group. A primitive or C null
/// clears the prototype. Invalid handles, cycles, unsupported objects and
/// over-budget links leave the receiver unchanged. No token is dereferenced.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectSetPrototype(ctx: JSContextRef, object: JSObjectRef, value: JSValueRef) {
    if let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) {
        // The C signature has no exception or status output.
        let _ = ctx.set_prototype(object.addr(), value.addr());
    }
}

/// Test for an own or inherited data property, including stored undefined.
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
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    // SAFETY: The caller keeps the immutable name alive through lookup.
    let Some(name) = (unsafe { name.as_ref() }) else {
        return false;
    };
    has_name(&ctx, context, object.addr(), name.units())
}

/// Whether the object has or inherits the name, as its classes answer it.
fn has_name(
    ctx: &std::sync::Arc<OpaqueJSContext>,
    context: JSContextRef,
    object: usize,
    name: &[u16],
) -> bool {
    class_object::has_property(ctx, context, object, name)
        .unwrap_or_else(|| ctx.has_property(object, name))
}

/// Read an own or inherited data property by its exact UTF-16 name. A missing key yields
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
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // The reference answers a null object with null and no exception.
    if object.is_null() {
        return ptr::null();
    }
    // SAFETY: The caller keeps the immutable name alive through lookup.
    let name = unsafe { name.as_ref() };
    if let Some(name) = name {
        // SAFETY: The caller guarantees exclusive slot access or null.
        let found = unsafe {
            class_object::get_property(&ctx, context, object.addr(), name.units(), exception)
        };
        if let Some(value) = found {
            return value_ref(Some(value));
        }
    }
    let result = name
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
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    let key: Vec<u16> = index.to_string().encode_utf16().collect();
    // SAFETY: The caller guarantees exclusive slot access or null.
    if let Some(value) =
        unsafe { class_object::get_property(&ctx, context, object.addr(), &key, exception) }
    {
        return value_ref(Some(value));
    }
    let result = ctx.get_property(object.addr(), &key);
    // SAFETY: The caller guarantees exclusive slot access or null.
    value_ref(unsafe { finish(&ctx, exception, result) })
}

/// Default objects ignore private data. Class objects store the exact
/// pointer without reading or taking ownership of its target. The caller
/// remains responsible for the lifetime of the data.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectMake(
    ctx: JSContextRef,
    class: super::JSClassRef,
    data: *mut std::ffi::c_void,
) -> JSObjectRef {
    let Some(context) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let object = if class.is_null() {
        context.make_object(None).ok()
    } else {
        super::class_object::instantiate(&context, class.addr(), data)
    };
    value_ref(object).cast_mut()
}

/// Create an array containing each supplied value, even a single number.
///
/// # Safety
/// For a nonzero count within the property budget, non-null arguments must
/// be an aligned, readable array of count initialized JSValueRefs kept
/// immutable throughout the call. A non-null exception slot must be aligned,
/// exclusively writable for one JSValueRef and disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeArray(
    ctx: JSContextRef,
    count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    // SAFETY: The caller supplies the argument array and slot described above.
    unsafe {
        construct(ctx, count, arguments, exception, |ctx, ids| {
            ctx.make_object(Some(ids))
        })
    }
}

/// Construct a Date using the current time, a single value, or local
/// calendar components. Invalid times produce a Date with a NaN time slot.
///
/// # Safety
/// For a nonzero count below the property limit, non-null arguments must
/// be an aligned, readable array of count initialized JSValueRefs kept
/// immutable throughout the call. A non-null exception slot must be aligned,
/// exclusively writable for one JSValueRef and disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeDate(
    ctx: JSContextRef,
    count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    // SAFETY: The caller supplies the argument array and slot described above.
    unsafe { construct(ctx, count, arguments, exception, OpaqueJSContext::make_date) }
}

/// Construct an Error with an optional message and options.cause.
///
/// # Safety
/// Same argument array and exception slot requirements as JSObjectMakeArray.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeError(
    ctx: JSContextRef,
    count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    // SAFETY: The caller supplies the argument array and slot described above.
    unsafe {
        construct(
            ctx,
            count,
            arguments,
            exception,
            OpaqueJSContext::make_error,
        )
    }
}

/// Construct a RegExp from a pattern and optional flags. Copies of RegExp
/// objects start at lastIndex zero. Unsupported or invalid patterns fail.
///
/// # Safety
/// For a nonzero count below the property limit, non-null arguments must
/// be an aligned, readable array of count initialized JSValueRefs kept
/// immutable throughout the call. A non-null exception slot must be aligned,
/// exclusively writable for one JSValueRef and disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeRegExp(
    ctx: JSContextRef,
    count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    // SAFETY: The caller supplies the argument array and slot described above.
    unsafe {
        construct(
            ctx,
            count,
            arguments,
            exception,
            OpaqueJSContext::make_regexp,
        )
    }
}

/// # Safety
/// Same argument array and exception slot requirements as JSObjectMakeArray.
unsafe fn construct<T: Into<Construction>>(
    ctx: JSContextRef,
    count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
    build: impl FnOnce(&OpaqueJSContext, &[usize]) -> Result<T, Failure>,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    // Apply the array constructor limit to all constructors before reading any input.
    let result = if count >= crate::embedding::context::MAX_PROPERTIES {
        Err(Failure::Execution)
    } else if count == 0 {
        build(&ctx, &[])
    } else if arguments.is_null() {
        Err(Failure::Unsupported)
    } else {
        // SAFETY: The caller supplies count readable handles. The limit above
        // bounds the slice size, and the borrow ends before writing the slot.
        let args = unsafe { std::slice::from_raw_parts(arguments, count) };
        let ids: Vec<_> = args.iter().map(|arg| arg.addr()).collect();
        build(&ctx, &ids)
    };
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish_construction(&ctx, exception, result) }
}

/// # Safety
/// The exception slot must satisfy the requirements of finish.
pub(super) unsafe fn finish_construction<T: Into<Construction>>(
    ctx: &OpaqueJSContext,
    exception: *mut JSValueRef,
    result: Result<T, Failure>,
) -> JSObjectRef {
    // SAFETY: The caller guarantees exclusive slot access or null.
    match unsafe { finish(ctx, exception, result) }.map(Into::into) {
        Some(Construction::Object(id)) => value_ref(Some(id)).cast_mut(),
        Some(Construction::ThrowTypeError(message)) => {
            if !exception.is_null() {
                let id = ctx
                    .make_type_error(message)
                    .unwrap_or_else(|failure| ctx.exception(failure));
                // SAFETY: The caller grants exclusive access to one aligned slot.
                unsafe { exception.write(value_ref(Some(id))) };
            }
            ptr::null_mut()
        }
        None => ptr::null_mut(),
    }
}

/// Define a new own data property or assign to an existing writable one.
/// The attribute bits apply only when the entire chain lacks the key.
///
/// # Safety
/// A non-null name must be a live JSStringRef from this library for the
/// call. A non-null exception slot must be aligned and exclusively writable
/// for one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectSetProperty(
    ctx: JSContextRef,
    object: JSObjectRef,
    name: JSStringRef,
    value: JSValueRef,
    attributes: c_uint,
    exception: *mut JSValueRef,
) {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return;
    };
    // SAFETY: The caller keeps the immutable name alive through the write.
    let name = unsafe { name.as_ref() };
    // Attributes define an absent property without asking the class. The
    // reference ignores them for one the object has or inherits.
    let attributes = match name {
        Some(name) if attributes != 0 && has_name(&ctx, context, object.addr(), name.units()) => 0,
        _ => attributes,
    };
    if let Some(name) = name
        && attributes == 0
        // SAFETY: The caller guarantees exclusive slot access or null.
        && unsafe {
            class_object::set_property(
                &ctx,
                context,
                object.addr(),
                name.units(),
                value.addr(),
                exception,
            )
        }
    {
        return;
    }
    let result = name
        .ok_or(Failure::Unsupported)
        .and_then(|s| ctx.set_property(object.addr(), s.units(), value.addr(), attributes));
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) };
}

/// Assign the decimal property name for an unsigned index.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable
/// for one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectSetPropertyAtIndex(
    ctx: JSContextRef,
    object: JSObjectRef,
    index: c_uint,
    value: JSValueRef,
    exception: *mut JSValueRef,
) {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return;
    };
    let key: Vec<u16> = index.to_string().encode_utf16().collect();
    // SAFETY: The caller guarantees exclusive slot access or null.
    if unsafe {
        class_object::set_property(&ctx, context, object.addr(), &key, value.addr(), exception)
    } {
        return;
    }
    let result = ctx.set_property(object.addr(), &key, value.addr(), 0);
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) };
}

/// Remove a configurable own data property. An absent key succeeds.
///
/// # Safety
/// A non-null name must be a live JSStringRef from this library for the
/// call. A non-null exception slot must be aligned and exclusively writable
/// for one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectDeleteProperty(
    ctx: JSContextRef,
    object: JSObjectRef,
    name: JSStringRef,
    exception: *mut JSValueRef,
) -> bool {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    // SAFETY: The caller keeps the immutable name alive through deletion.
    let name = unsafe { name.as_ref() };
    if let Some(name) = name {
        // SAFETY: The caller guarantees exclusive slot access or null.
        let deleted = unsafe {
            class_object::delete_property(&ctx, context, object.addr(), name.units(), exception)
        };
        if let Some(deleted) = deleted {
            return deleted;
        }
    }
    let result = name
        .ok_or(Failure::Unsupported)
        .and_then(|s| ctx.delete_property(object.addr(), s.units()));
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(false)
}

/// Test presence after property key conversion, including inherited properties.
/// Conversion failure returns false and reports an exception when requested.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for
/// one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectHasPropertyForKey(
    ctx: JSContextRef,
    object: JSObjectRef,
    key: JSValueRef,
    exception: *mut JSValueRef,
) -> bool {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    if let Some(name) = string_key(&ctx, key)
        && let Some(found) = class_object::has_property(&ctx, context, object.addr(), &name)
    {
        return found;
    }
    let result = ctx.has_for_key(object.addr(), key.addr());
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(false)
}

/// Read by string or symbol key. Absence yields JavaScript undefined.
/// An unsupported conversion or read returns a null pointer.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for
/// one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectGetPropertyForKey(
    ctx: JSContextRef,
    object: JSObjectRef,
    key: JSValueRef,
    exception: *mut JSValueRef,
) -> JSValueRef {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    if let Some(name) = string_key(&ctx, key)
        // SAFETY: The caller guarantees exclusive slot access or null.
        && let Some(value) = unsafe {
            class_object::get_property(&ctx, context, object.addr(), &name, exception)
        }
    {
        return value_ref(Some(value));
    }
    let result = ctx.get_for_key(object.addr(), key.addr());
    // SAFETY: The caller guarantees exclusive slot access or null.
    value_ref(unsafe { finish(&ctx, exception, result) })
}

/// Assign by string or symbol key. Attributes apply only to new properties
/// absent from the entire prototype chain. A failed conversion prevents the write.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for
/// one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectSetPropertyForKey(
    ctx: JSContextRef,
    object: JSObjectRef,
    key: JSValueRef,
    value: JSValueRef,
    attributes: c_uint,
    exception: *mut JSValueRef,
) {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return;
    };
    let name = string_key(&ctx, key);
    let has = || match &name {
        Some(name) => has_name(&ctx, context, object.addr(), name),
        None => ctx
            .has_for_key(object.addr(), key.addr())
            .is_ok_and(|has| has),
    };
    let attributes = if attributes != 0 && has() {
        0
    } else {
        attributes
    };
    if let Some(name) = &name
        && attributes == 0
        // SAFETY: The caller guarantees exclusive slot access or null.
        && unsafe {
            class_object::set_property(&ctx, context, object.addr(), name, value.addr(), exception)
        }
    {
        return;
    }
    let result = ctx.set_for_key(object.addr(), key.addr(), value.addr(), attributes);
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) };
}

/// Delete a configurable own property by string or symbol key. Non-configurable
/// properties return false without setting an exception.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for
/// one JSValueRef, disjoint from the inputs.
// SAFETY: This is the unique JSObjectRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectDeletePropertyForKey(
    ctx: JSContextRef,
    object: JSObjectRef,
    key: JSValueRef,
    exception: *mut JSValueRef,
) -> bool {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    if let Some(name) = string_key(&ctx, key)
        // SAFETY: The caller guarantees exclusive slot access or null.
        && let Some(deleted) = unsafe {
            class_object::delete_property(&ctx, context, object.addr(), &name, exception)
        }
    {
        return deleted;
    }
    let result = ctx.delete_for_key(object.addr(), key.addr());
    // SAFETY: The caller guarantees exclusive slot access or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(false)
}

/// The units of a string property key.
fn string_key(ctx: &OpaqueJSContext, key: JSValueRef) -> Option<Vec<u16>> {
    match ctx.decode(key.addr())? {
        Value::String(units) => Some(units.to_vec()),
        _ => None,
    }
}
