// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// WebKit Source/JavaScriptCore/API/JSObjectRef.h, JSObjectRefPrivate.h,
// JSObjectRef.cpp and JSClassRef.cpp. See src/embedding/NOTICE.

use super::{
    JSClassRef, JSContextRef, JSObjectRef, JSStringRef, JSValueRef, OpaqueJSContext, value_ref,
};
use crate::embedding::context::private;
use std::ffi::{c_int, c_uint};
use std::ptr;

/// Layout of the pinned Linux x86-64 JSClassDefinition. The four data
/// pointers and eleven callback pointers all have the size and alignment
/// of usize and use all-zero bits for null. Only inspect these words for
/// zero. Never dereference, call or retain any pointer from a definition.
#[repr(C)]
pub struct JSClassDefinition {
    version: c_int,
    attributes: c_uint,
    pointers: [usize; 15],
}

const NO_AUTOMATIC_PROTOTYPE: c_uint = 1 << 1;

// SAFETY: Unique immutable JSObjectRef.h export with the pinned C layout.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static kJSClassDefinitionEmpty: JSClassDefinition = JSClassDefinition {
    version: 0,
    attributes: 0,
    pointers: [0; 15],
};

/// Create an empty class, optionally with kJSClassAttributeNoAutomaticPrototype.
/// Named classes, parents, static members and callbacks are unsupported.
///
/// # Safety
/// A non-null definition must point to one aligned, fully initialized
/// JSClassDefinition of the pinned ABI, readable and immutable for the call.
// SAFETY: This is the unique JSObjectRef.h export with this signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSClassCreate(definition: *const JSClassDefinition) -> JSClassRef {
    // SAFETY: The caller supplies a live definition or null. No field escapes.
    let Some(definition) = (unsafe { definition.as_ref() }) else {
        return ptr::null_mut();
    };
    if definition.version != 0
        || definition.attributes & !NO_AUTOMATIC_PROTOTYPE != 0
        || definition.pointers != [0; 15]
    {
        return ptr::null_mut();
    }
    ptr::without_provenance_mut(private::create(definition.attributes == 0).unwrap_or(0))
}

/// Acquire a reference to a live class token. Unknown tokens return null.
// SAFETY: This is the unique JSObjectRef.h export with this signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSClassRetain(class: JSClassRef) -> JSClassRef {
    ptr::without_provenance_mut(private::retain(class.addr()).unwrap_or(0))
}

/// Consume one owned reference. Existing instances keep their class.
// SAFETY: This is the unique JSObjectRef.h export with this signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSClassRelease(class: JSClassRef) {
    private::release(class.addr());
}

/// Store a group value in an own private slot. C null clears the slot.
/// Ordinary objects, foreign handles and over-budget writes return false.
///
/// # Safety
/// A non-null name must be a live immutable JSStringRef from this library
/// throughout the call, including any caller-owned character storage.
// SAFETY: Unique JSObjectRefPrivate.h export with the pinned signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectSetPrivateProperty(
    ctx: JSContextRef,
    object: JSObjectRef,
    name: JSStringRef,
    value: JSValueRef,
) -> bool {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    // SAFETY: The name is live for this borrow. New keys copy the code units.
    unsafe { name.as_ref() }
        .and_then(|s| s.nullable_units())
        .and_then(|key| ctx.set_private_property(object.addr(), key, value.addr()))
        .is_some()
}

/// Return the exact stored group token, or C null for an absent slot or
/// invalid receiver. No prototype or public property lookup takes place.
///
/// # Safety
/// A non-null name and its backing storage must be live and immutable
/// for the call and the handle must belong to this library.
// SAFETY: Unique JSObjectRefPrivate.h export with the pinned signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectGetPrivateProperty(
    ctx: JSContextRef,
    object: JSObjectRef,
    name: JSStringRef,
) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // SAFETY: The caller keeps the name live during lookup.
    value_ref(
        unsafe { name.as_ref() }
            .and_then(|s| s.nullable_units())
            .and_then(|key| ctx.private_property(object.addr(), key)),
    )
}

/// Clear an own private slot. A capable receiver succeeds even when absent.
///
/// # Safety
/// The name must satisfy the JSObjectSetPrivateProperty contract.
// SAFETY: Unique JSObjectRefPrivate.h export with the pinned signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectDeletePrivateProperty(
    ctx: JSContextRef,
    object: JSObjectRef,
    name: JSStringRef,
) -> bool {
    // SAFETY: The caller grants the same name borrow. Null clears the slot.
    unsafe { JSObjectSetPrivateProperty(ctx, object, name, ptr::null()) }
}
