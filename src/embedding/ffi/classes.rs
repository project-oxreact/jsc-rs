// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSObjectRef.h and
// JSClassRef.cpp. See src/embedding/NOTICE.
//! `JSClassDefinition` and the class references made from it.

use super::{JSClassRef, JSContextRef, JSObjectGetPropertyNamesCallback, JSObjectRef};
use crate::embedding::context::private;
use std::ffi::{CStr, c_char, c_int, c_uint};
use std::ptr;

pub type JSObjectInitializeCallback = unsafe extern "C" fn(JSContextRef, JSObjectRef);
pub type JSObjectFinalizeCallback = unsafe extern "C" fn(JSObjectRef);

/// Layout of the pinned Linux x86-64 JSClassDefinition. Every pointer is
/// eight bytes and all-zero bits are null. The parent is a library-issued
/// integer token. Callbacks not yet supported are held as integers so that
/// a definition which sets one is refused, never silently ignored.
#[repr(C)]
pub struct JSClassDefinition {
    version: c_int,
    attributes: c_uint,
    class_name: *const c_char,
    parent_class: usize,
    static_values: usize,
    static_functions: usize,
    initialize: Option<JSObjectInitializeCallback>,
    finalize: Option<JSObjectFinalizeCallback>,
    has_property: usize,
    get_property: usize,
    set_property: usize,
    delete_property: usize,
    get_property_names: JSObjectGetPropertyNamesCallback,
    call_as_function: usize,
    call_as_constructor: usize,
    has_instance: usize,
    convert_to_type: usize,
}

const _: () = assert!(size_of::<JSClassDefinition>() == 128);

// SAFETY: The null pointers of this immutable value are never written, and
// a `static` of a raw pointer needs the promise that sharing it is sound.
unsafe impl Sync for JSClassDefinition {}

const NO_AUTOMATIC_PROTOTYPE: c_uint = 1 << 1;

// SAFETY: Unique immutable JSObjectRef.h export with the pinned C layout.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static kJSClassDefinitionEmpty: JSClassDefinition = JSClassDefinition {
    version: 0,
    attributes: 0,
    class_name: ptr::null(),
    parent_class: 0,
    static_values: 0,
    static_functions: 0,
    initialize: None,
    finalize: None,
    has_property: 0,
    get_property: 0,
    set_property: 0,
    delete_property: 0,
    get_property_names: None,
    call_as_function: 0,
    call_as_constructor: 0,
    has_instance: 0,
    convert_to_type: 0,
};

/// What a class keeps of its definition. Strings are copied.
#[derive(Debug, Default)]
pub(in crate::embedding) struct ClassSpec {
    #[allow(dead_code)] // Read once scripts can see class instances.
    pub(in crate::embedding) name: Box<[u16]>,
    pub(in crate::embedding) initialize: Option<JSObjectInitializeCallback>,
    pub(in crate::embedding) finalize: Option<JSObjectFinalizeCallback>,
    pub(in crate::embedding) get_property_names: JSObjectGetPropertyNamesCallback,
}

/// # Safety
/// A non-null string must be terminated and readable.
unsafe fn copy_name(name: *const c_char) -> Box<[u16]> {
    if name.is_null() {
        return Box::default();
    }
    // SAFETY: The caller keeps the terminated string live for this copy.
    let name = unsafe { CStr::from_ptr(name) };
    // As the reference does, treat invalid UTF-8 as no name.
    name.to_str().unwrap_or_default().encode_utf16().collect()
}

/// Create a class with a name, parent, initialize, finalize and
/// getPropertyNames callbacks and/or kJSClassAttributeNoAutomaticPrototype.
/// A definition with static members or other callbacks returns null.
///
/// # Safety
/// A non-null definition must point to one aligned, fully initialized
/// JSClassDefinition of the pinned ABI, readable and immutable for the call,
/// and its non-null className must be terminated. Callbacks must remain
/// callable until all classes, subclasses, objects and pending calls have
/// retired. They must synchronize their state and never unwind or longjmp
/// across Rust. initialize and getPropertyNames may reenter the API. finalize
/// runs while objects are destroyed and may only use JSObjectGetPrivate.
// SAFETY: This is the unique JSObjectRef.h export with this signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSClassCreate(definition: *const JSClassDefinition) -> JSClassRef {
    // SAFETY: The caller supplies a live definition or null.
    let Some(definition) = (unsafe { definition.as_ref() }) else {
        return ptr::null_mut();
    };
    if definition.version != 0
        || definition.attributes & !NO_AUTOMATIC_PROTOTYPE != 0
        || definition.static_values != 0
        || definition.static_functions != 0
        || definition.has_property != 0
        || definition.get_property != 0
        || definition.set_property != 0
        || definition.delete_property != 0
        || definition.call_as_function != 0
        || definition.call_as_constructor != 0
        || definition.has_instance != 0
        || definition.convert_to_type != 0
    {
        return ptr::null_mut();
    }
    let spec = ClassSpec {
        // SAFETY: The caller keeps the name readable for this call.
        name: unsafe { copy_name(definition.class_name) },
        initialize: definition.initialize,
        finalize: definition.finalize,
        get_property_names: definition.get_property_names,
    };
    let automatic = definition.attributes == 0;
    ptr::without_provenance_mut(
        private::create(automatic, definition.parent_class, spec).unwrap_or(0),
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

/// The finalize callbacks owed to one instance, derived class first.
pub(in crate::embedding) struct Finalizer {
    object: usize,
    callbacks: Vec<JSObjectFinalizeCallback>,
}

impl Finalizer {
    pub(in crate::embedding) fn new(
        object: usize,
        callbacks: Vec<JSObjectFinalizeCallback>,
    ) -> Option<Self> {
        (!callbacks.is_empty()).then_some(Self { object, callbacks })
    }

    pub(in crate::embedding) fn object(&self) -> usize {
        self.object
    }

    /// Run in creation order. The caller holds no lock.
    pub(in crate::embedding) fn run_all(mut finalizers: Vec<Self>) {
        finalizers.sort_unstable_by_key(Self::object);
        for finalizer in finalizers {
            let object = ptr::without_provenance_mut(finalizer.object);
            for callback in finalizer.callbacks {
                // SAFETY: The class creator guarantees a live C function. The
                // object token is retired and is only an identifier to it.
                unsafe { callback(object) };
            }
        }
    }
}
