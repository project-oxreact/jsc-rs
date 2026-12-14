// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// WebKit Source/JavaScriptCore/API/JSObjectRef.h, JSObjectRefPrivate.h,
// JSObjectRef.cpp, JSClassRef.cpp and JSValueRef.{h,cpp}. See src/embedding/NOTICE.

use super::{
    JSClassRef, JSContextRef, JSObjectRef, JSStringRef, JSValueRef, OpaqueJSContext,
    OpaqueJSContextGroup, value_ref,
};
use crate::embedding::context::private;
use std::ffi::{c_int, c_uint, c_void};
use std::ptr;

/// Layout of the pinned Linux x86-64 JSClassDefinition. The four data
/// pointers and eleven callback pointers all have the size and alignment
/// of usize and use all-zero bits for null. The parent is a library-issued
/// integer token. Only the enumeration callback may be non-null.
#[repr(C)]
pub struct JSClassDefinition {
    version: c_int,
    attributes: c_uint,
    class_name: usize,
    parent_class: usize,
    before_names: [usize; 8],
    get_property_names: super::JSObjectGetPropertyNamesCallback,
    after_names: [usize; 4],
}

const NO_AUTOMATIC_PROTOTYPE: c_uint = 1 << 1;

// SAFETY: Unique immutable JSObjectRef.h export with the pinned C layout.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static kJSClassDefinitionEmpty: JSClassDefinition = JSClassDefinition {
    version: 0,
    attributes: 0,
    class_name: 0,
    parent_class: 0,
    before_names: [0; 8],
    get_property_names: None,
    after_names: [0; 4],
};

/// Create a class with optional getPropertyNames, live parent and/or
/// kJSClassAttributeNoAutomaticPrototype. Named classes and static members
/// are unsupported.
///
/// # Safety
/// A non-null definition must point to one aligned, fully initialized
/// JSClassDefinition of the pinned ABI, readable and immutable for the call.
/// The callback must remain callable until all classes, subclasses, objects
/// and pending calls have retired. It must synchronize its state, handle
/// reentry, never unwind or longjmp across Rust, and use the accumulator
/// only on the calling thread during the callback.
// SAFETY: This is the unique JSObjectRef.h export with this signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSClassCreate(definition: *const JSClassDefinition) -> JSClassRef {
    // SAFETY: The caller supplies a live definition or null. The callback is copied.
    let Some(definition) = (unsafe { definition.as_ref() }) else {
        return ptr::null_mut();
    };
    if definition.version != 0
        || definition.attributes & !NO_AUTOMATIC_PROTOTYPE != 0
        || definition.class_name != 0
        || definition.before_names != [0; 8]
        || definition.after_names != [0; 4]
    {
        return ptr::null_mut();
    }
    ptr::without_provenance_mut(
        private::create(
            definition.attributes == 0,
            definition.parent_class,
            definition.get_property_names,
        )
        .unwrap_or(0),
    )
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

/// Test the class chain of a value from this context group. The context,
/// value and class are opaque tokens. Foreign values and non-objects fail.
// SAFETY: Unique JSValueRef.h export with the pinned signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueIsObjectOfClass(
    ctx: JSContextRef,
    value: JSValueRef,
    class: JSClassRef,
) -> bool {
    OpaqueJSContext::lookup(ctx.addr())
        .is_some_and(|ctx| ctx.is_object_of_class(value.addr(), class.addr()))
}

/// Return the opaque data of a live class object, or null. Keep the group
/// and caller-owned storage live and synchronize access to the pointee.
/// An automatic prototype's initial implementation token is opaque and
/// must never be dereferenced or freed.
// SAFETY: Unique JSObjectRef.h export with the pinned signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectGetPrivate(object: JSObjectRef) -> *mut c_void {
    OpaqueJSContextGroup::get_private(object.addr()).unwrap_or(ptr::null_mut())
}

/// Replace the opaque pointer, including with null. The library never
/// dereferences, owns or frees either pointer. The caller synchronizes
/// pointee access and lifetime independently of slot operations.
// SAFETY: Unique JSObjectRef.h export with the pinned signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectSetPrivate(object: JSObjectRef, data: *mut c_void) -> bool {
    OpaqueJSContextGroup::set_private(object.addr(), data).is_some()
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
