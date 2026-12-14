// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSScriptRefPrivate.h and
// JSScriptRef.cpp. See src/embedding/NOTICE for the original terms.

use super::{
    Failure, JSContextGroupRef, JSContextRef, JSStringRef, JSValueRef, OpaqueJSContext,
    OpaqueJSContextGroup, Value, diagnostics, evaluate_source, finish, value_ref,
    values::copy_units,
};
use crate::compiler::SourceOrigin;
use crate::embedding::script::Diagnostic;
pub use crate::embedding::script::OpaqueJSScript;
use std::ffi::{c_char, c_int};
use std::ptr;
use std::sync::Arc;

pub type JSScriptRef = *mut OpaqueJSScript;

/// # Safety
/// Non-null error slots must be aligned and exclusively writable for their
/// respective types, disjoint from one another and from the source.
unsafe fn create(
    group: JSContextGroupRef,
    origin: SourceOrigin,
    source: impl FnOnce() -> Option<Arc<[u16]>> + std::panic::UnwindSafe,
    error_message: *mut JSStringRef,
    error_line: *mut c_int,
) -> JSScriptRef {
    if !OpaqueJSContextGroup::is_live(group.addr()) {
        return ptr::null_mut();
    }
    let result = std::panic::catch_unwind(|| {
        let Some(source) = source() else {
            return Ok(None);
        };
        OpaqueJSScript::create(group.addr(), source, origin)
    });
    match result {
        Ok(Ok(Some(id))) => ptr::without_provenance_mut(id),
        Ok(Err(Diagnostic { message, line })) => {
            if !error_message.is_null() {
                let units: Vec<_> = message.encode_utf16().collect();
                // SAFETY: The caller grants a writable slot. Transfer a new owned handle.
                unsafe { error_message.write(copy_units(&units)) };
            }
            if !error_line.is_null() {
                // SAFETY: The caller grants a writable integer slot.
                unsafe { error_line.write(line) };
            }
            ptr::null_mut()
        }
        _ => ptr::null_mut(),
    }
}

/// Parse a reusable classic script. The caller may release the input strings
/// after creation. Only syntax errors write the optional outputs. Release a
/// returned error message with JSStringRelease. Errors from evaluation report
/// the URL and starting line.
///
/// # Safety
/// Keep the group and non-null input strings live for the call. Non-null
/// output slots must be aligned and exclusively writable for one JSStringRef
/// and one int respectively, disjoint from one another and from the inputs.
// SAFETY: This is the unique JSScriptRefPrivate.h export with this signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSScriptCreateFromString(
    group: JSContextGroupRef,
    url: JSStringRef,
    starting_line: c_int,
    source: JSStringRef,
    error_message: *mut JSStringRef,
    error_line: *mut c_int,
) -> JSScriptRef {
    let copy = || {
        // SAFETY: A non-null source is a live immutable JSStringRef during this call.
        unsafe { source.as_ref() }.map(|s| Arc::from(s.units()))
    };
    // SAFETY: The caller keeps a non-null URL live for this call.
    let origin = unsafe { diagnostics::origin(url, starting_line) };
    // SAFETY: The caller grants the optional output slots described above.
    unsafe { create(group, origin, copy, error_message, error_line) }
}

/// Parse exactly length bytes. Non-ASCII input returns null without writing
/// the error slots. Rust copies accepted bytes into owned UTF-16 storage.
///
/// # Safety
/// Use an immutable, immortal buffer as required by JSScriptRefPrivate.h.
/// The source must be readable for length bytes in one allocation. Group,
/// URL and optional outputs follow the JSScriptCreateFromString contract.
// SAFETY: This is the unique JSScriptRefPrivate.h export with this signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSScriptCreateReferencingImmortalASCIIText(
    group: JSContextGroupRef,
    url: JSStringRef,
    starting_line: c_int,
    source: *const c_char,
    length: usize,
    error_message: *mut JSStringRef,
    error_line: *mut c_int,
) -> JSScriptRef {
    let copy = || {
        if source.is_null() || length > i32::MAX as usize {
            return None;
        }
        // SAFETY: The input covers length readable bytes. The length fits isize
        // on the supported 64-bit ABI. No C pointer is stored in the script.
        let bytes = unsafe { std::slice::from_raw_parts(source.cast::<u8>(), length) };
        bytes
            .is_ascii()
            .then(|| bytes.iter().copied().map(u16::from).collect())
    };
    // SAFETY: The caller keeps a non-null URL live for this call.
    let origin = unsafe { diagnostics::origin(url, starting_line) };
    // SAFETY: The caller grants the optional output slots described above.
    unsafe { create(group, origin, copy, error_message, error_line) }
}

/// Acquire one more reference to the same live script token.
// SAFETY: This is the unique JSScriptRefPrivate.h export with this signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSScriptRetain(script: JSScriptRef) {
    let _ = OpaqueJSScript::retain(script.addr());
}

/// Consume one owned reference. The final release retires the token.
// SAFETY: This is the unique JSScriptRefPrivate.h export with this signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSScriptRelease(script: JSScriptRef) {
    OpaqueJSScript::release(script.addr());
}

/// Execute in a live context of the creating group. Null and undefined
/// select the global object. Other primitives are boxed in the script realm.
/// A throw returns C null and supplies the value to the optional exception slot.
///
/// # Safety
/// Keep the context and script live for this call. A non-null exception slot
/// must be aligned and exclusively writable for one JSValueRef, disjoint
/// from the inputs.
// SAFETY: This is the unique JSScriptRefPrivate.h export with this signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSScriptEvaluate(
    ctx: JSContextRef,
    script: JSScriptRef,
    this_value: JSValueRef,
    exception: *mut JSValueRef,
) -> JSValueRef {
    let Some(context) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    // A panic leaves the context's state as its mutexes and channel keep it.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let group = OpaqueJSContext::group(ctx.addr()).ok_or(Failure::Unsupported)?;
        let script = OpaqueJSScript::lookup(script.addr(), group).ok_or(Failure::Unsupported)?;
        let receiver = match context
            .decode(this_value.addr())
            .ok_or(Failure::Unsupported)?
        {
            Value::Null | Value::Undefined => 0,
            _ => this_value.addr(),
        };
        // SAFETY: The caller provides an exclusive exception slot or null.
        unsafe {
            evaluate_source(
                &context,
                &script.source,
                receiver,
                script.origin.clone(),
                diagnostics::UrlArgument::Null,
                exception,
            )
        }
    }))
    .unwrap_or(Err(Failure::Execution));
    // SAFETY: The caller supplies the optional output slot described above.
    value_ref(unsafe { finish(&context, exception, result) }.flatten())
}
