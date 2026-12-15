// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSObjectRef.h and
// JSClassRef.cpp. See src/embedding/NOTICE.
//! `JSClassDefinition` and the class references made from it.

use super::table_order;
use super::{
    JSClassRef, JSContextRef, JSObjectCallAsConstructorCallback, JSObjectCallAsFunctionCallback,
    JSObjectGetPropertyNamesCallback, JSObjectRef, JSStringRef, JSValueRef,
};
use crate::embedding::context::private;
use std::ffi::{CStr, c_char, c_int, c_uint};
use std::ptr;

pub type JSObjectInitializeCallback = unsafe extern "C" fn(JSContextRef, JSObjectRef);
pub type JSObjectFinalizeCallback = unsafe extern "C" fn(JSObjectRef);
pub type JSObjectHasPropertyCallback =
    unsafe extern "C" fn(JSContextRef, JSObjectRef, JSStringRef) -> bool;
pub type JSObjectGetPropertyCallback =
    unsafe extern "C" fn(JSContextRef, JSObjectRef, JSStringRef, *mut JSValueRef) -> JSValueRef;
pub type JSObjectSetPropertyCallback = unsafe extern "C" fn(
    JSContextRef,
    JSObjectRef,
    JSStringRef,
    JSValueRef,
    *mut JSValueRef,
) -> bool;
pub type JSObjectDeletePropertyCallback =
    unsafe extern "C" fn(JSContextRef, JSObjectRef, JSStringRef, *mut JSValueRef) -> bool;
pub type JSObjectHasInstanceCallback =
    unsafe extern "C" fn(JSContextRef, JSObjectRef, JSValueRef, *mut JSValueRef) -> bool;
pub type JSObjectConvertToTypeCallback =
    unsafe extern "C" fn(JSContextRef, JSObjectRef, c_int, *mut JSValueRef) -> JSValueRef;

/// One entry of a definition's static value table.
#[repr(C)]
pub struct JSStaticValue {
    name: *const c_char,
    get_property: Option<JSObjectGetPropertyCallback>,
    set_property: Option<JSObjectSetPropertyCallback>,
    attributes: c_uint,
}

/// One entry of a definition's static function table.
#[repr(C)]
pub struct JSStaticFunction {
    name: *const c_char,
    call_as_function: JSObjectCallAsFunctionCallback,
    attributes: c_uint,
}

/// Layout of the pinned Linux x86-64 JSClassDefinition. Every pointer is
/// eight bytes and all-zero bits are null. The parent is a library-issued
/// integer token.
#[repr(C)]
pub struct JSClassDefinition {
    version: c_int,
    attributes: c_uint,
    class_name: *const c_char,
    parent_class: usize,
    static_values: *const JSStaticValue,
    static_functions: *const JSStaticFunction,
    initialize: Option<JSObjectInitializeCallback>,
    finalize: Option<JSObjectFinalizeCallback>,
    has_property: Option<JSObjectHasPropertyCallback>,
    get_property: Option<JSObjectGetPropertyCallback>,
    set_property: Option<JSObjectSetPropertyCallback>,
    delete_property: Option<JSObjectDeletePropertyCallback>,
    get_property_names: JSObjectGetPropertyNamesCallback,
    call_as_function: JSObjectCallAsFunctionCallback,
    call_as_constructor: JSObjectCallAsConstructorCallback,
    has_instance: Option<JSObjectHasInstanceCallback>,
    convert_to_type: Option<JSObjectConvertToTypeCallback>,
}

const _: () = assert!(size_of::<JSClassDefinition>() == 128);
const _: () = assert!(size_of::<JSStaticValue>() == 32);
const _: () = assert!(size_of::<JSStaticFunction>() == 24);

// SAFETY: The null pointers of this immutable value are never written, and
// a `static` of a raw pointer needs the promise that sharing it is sound.
unsafe impl Sync for JSClassDefinition {}

const NO_AUTOMATIC_PROTOTYPE: c_uint = 1 << 1;
pub(in crate::embedding) const READ_ONLY: c_uint = 1 << 1;
pub(in crate::embedding) const DONT_ENUM: c_uint = 1 << 2;
pub(in crate::embedding) const DONT_DELETE: c_uint = 1 << 3;
/// Static tables are terminated by a null name. Bound the walk.
const MAX_STATIC_MEMBERS: usize = 4096;

// SAFETY: Unique immutable JSObjectRef.h export with the pinned C layout.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static kJSClassDefinitionEmpty: JSClassDefinition = JSClassDefinition {
    version: 0,
    attributes: 0,
    class_name: ptr::null(),
    parent_class: 0,
    static_values: ptr::null(),
    static_functions: ptr::null(),
    initialize: None,
    finalize: None,
    has_property: None,
    get_property: None,
    set_property: None,
    delete_property: None,
    get_property_names: None,
    call_as_function: None,
    call_as_constructor: None,
    has_instance: None,
    convert_to_type: None,
};

#[derive(Debug)]
pub(in crate::embedding) struct StaticValue {
    pub(in crate::embedding) name: Box<[u16]>,
    pub(in crate::embedding) get: Option<JSObjectGetPropertyCallback>,
    pub(in crate::embedding) set: Option<JSObjectSetPropertyCallback>,
    pub(in crate::embedding) attributes: c_uint,
}

#[derive(Debug, Clone)]
pub(in crate::embedding) struct StaticFunction {
    pub(in crate::embedding) name: Box<[u16]>,
    pub(in crate::embedding) callback: JSObjectCallAsFunctionCallback,
    pub(in crate::embedding) attributes: c_uint,
}

/// What a class keeps of its definition. Names are copied.
#[derive(Debug, Default)]
pub(in crate::embedding) struct ClassSpec {
    pub(in crate::embedding) name: Box<[u16]>,
    pub(in crate::embedding) static_values: Vec<StaticValue>,
    pub(in crate::embedding) static_functions: Vec<StaticFunction>,
    pub(in crate::embedding) initialize: Option<JSObjectInitializeCallback>,
    pub(in crate::embedding) finalize: Option<JSObjectFinalizeCallback>,
    pub(in crate::embedding) has_property: Option<JSObjectHasPropertyCallback>,
    pub(in crate::embedding) get_property: Option<JSObjectGetPropertyCallback>,
    pub(in crate::embedding) set_property: Option<JSObjectSetPropertyCallback>,
    pub(in crate::embedding) delete_property: Option<JSObjectDeletePropertyCallback>,
    pub(in crate::embedding) get_property_names: JSObjectGetPropertyNamesCallback,
    pub(in crate::embedding) call_as_function: JSObjectCallAsFunctionCallback,
    pub(in crate::embedding) call_as_constructor: JSObjectCallAsConstructorCallback,
    pub(in crate::embedding) has_instance: Option<JSObjectHasInstanceCallback>,
    pub(in crate::embedding) convert_to_type: Option<JSObjectConvertToTypeCallback>,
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

/// Copy a table that ends at a null name. None for an unreasonably long one.
///
/// # Safety
/// A non-null table must be readable through its terminating entry.
unsafe fn copy_table<T, U>(
    mut entry: *const T,
    name: impl Fn(&T) -> *const c_char,
    copy: impl Fn(&T, Box<[u16]>) -> U,
) -> Option<Vec<U>> {
    let mut out = Vec::new();
    if entry.is_null() {
        return Some(out);
    }
    for _ in 0..MAX_STATIC_MEMBERS {
        // SAFETY: No entry before this one had a null name.
        let item = unsafe { &*entry };
        let text = name(item);
        if text.is_null() {
            return Some(out);
        }
        // SAFETY: The caller keeps each terminated name readable.
        out.push(copy(item, unsafe { copy_name(text) }));
        // SAFETY: A terminating entry follows.
        entry = unsafe { entry.add(1) };
    }
    None
}

/// Create a class from a definition. Strings and static tables are copied.
/// Unknown versions, attributes or parents return null.
///
/// # Safety
/// A non-null definition must point to one aligned, fully initialized
/// JSClassDefinition of the pinned ABI, readable and immutable for the call,
/// with terminated names and static tables that end at a null name. Callbacks
/// must remain callable until all classes, subclasses, objects and pending
/// calls have retired. They must synchronize their state and never unwind or
/// longjmp across Rust. All but finalize may reenter the API. finalize runs
/// while objects are destroyed and may only use JSObjectGetPrivate.
// SAFETY: This is the unique JSObjectRef.h export with this signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSClassCreate(definition: *const JSClassDefinition) -> JSClassRef {
    // SAFETY: The caller supplies a live definition or null.
    let Some(definition) = (unsafe { definition.as_ref() }) else {
        return ptr::null_mut();
    };
    if definition.version != 0 || definition.attributes & !NO_AUTOMATIC_PROTOTYPE != 0 {
        return ptr::null_mut();
    }
    // SAFETY: The caller keeps a non-null table readable.
    let values = unsafe {
        copy_table(
            definition.static_values,
            |v| v.name,
            |v, name| StaticValue {
                name,
                get: v.get_property,
                set: v.set_property,
                attributes: v.attributes,
            },
        )
    };
    // SAFETY: As above.
    let functions = unsafe {
        copy_table(
            definition.static_functions,
            |f| f.name,
            |f, name| StaticFunction {
                name,
                callback: f.call_as_function,
                attributes: f.attributes,
            },
        )
    };
    let (Some(static_values), Some(static_functions)) = (values, functions) else {
        return ptr::null_mut();
    };
    let spec = ClassSpec {
        // SAFETY: The caller keeps the name readable for this call.
        name: unsafe { copy_name(definition.class_name) },
        static_values: table_order::as_listed(static_values, |v| &v.name),
        static_functions: table_order::as_listed(static_functions, |f| &f.name),
        initialize: definition.initialize,
        finalize: definition.finalize,
        has_property: definition.has_property,
        get_property: definition.get_property,
        set_property: definition.set_property,
        delete_property: definition.delete_property,
        get_property_names: definition.get_property_names,
        call_as_function: definition.call_as_function,
        call_as_constructor: definition.call_as_constructor,
        has_instance: definition.has_instance,
        convert_to_type: definition.convert_to_type,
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
