// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// WebKit Source/JavaScriptCore/API/{JSBase,JSContextRef,JSValueRef,APICast}.
// See NOTICE in this directory for the full paths and original licenses.

use super::{Failure, INSTRUCTION_BUDGET, JSType, Value, check_syntax, evaluate};
use crate::api_string::JSStringRef;
use crate::values::ValueBits;
use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::Arc;

pub type JSGlobalContextRef = *mut OpaqueJSContext;
pub type JSContextRef = *const OpaqueJSContext;
pub type JSValueRef = *const c_void;
pub type JSObjectRef = *mut c_void;
pub type JSClassRef = *mut c_void;

const _: () = assert!(size_of::<JSValueRef>() == size_of::<u64>());

/// Immutable context storage. One stable exception token per failure kind
/// avoids leaking memory on repeated unsuccessful evaluations.
pub struct OpaqueJSContext {
    failures: [Failure; 4],
}

impl OpaqueJSContext {
    fn new() -> Self {
        Self {
            failures: [
                Failure::Syntax,
                Failure::Unsupported,
                Failure::Binding,
                Failure::Execution,
            ],
        }
    }

    fn exception(&self, failure: Failure) -> JSValueRef {
        ptr::from_ref(&self.failures[failure as usize]).cast()
    }

    fn decode(&self, value: JSValueRef) -> Option<Value> {
        if value.is_null() {
            // APICast.h maps an empty input word to JavaScript null.
            return Some(Value::Null);
        }
        if self
            .failures
            .iter()
            .any(|token| ptr::from_ref(token).cast() == value)
        {
            return Some(Value::Exception);
        }
        // As in APICast.h on ADDRESS64, scalar handles carry bits only.
        Value::scalar(ValueBits::from_raw(value.addr() as u64))
    }
}

/// Create a default context with one owned reference. Custom global classes
/// are unsupported and return null. The class pointer is never dereferenced.
// SAFETY: This library supplies the sole definition of the JSContextRef.h symbol.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextCreate(global_object_class: JSClassRef) -> JSGlobalContextRef {
    if !global_object_class.is_null() {
        return ptr::null_mut();
    }
    Arc::into_raw(Arc::new(OpaqueJSContext::new())).cast_mut()
}

/// Acquire another reference to the same context.
///
/// # Safety
/// A non-null context must be from this library and remain live during the call.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSGlobalContextRetain(ctx: JSGlobalContextRef) -> JSGlobalContextRef {
    if !ctx.is_null() {
        // SAFETY: The caller holds a live strong reference produced by Arc::into_raw.
        unsafe { Arc::increment_strong_count(ctx) };
    }
    ctx
}

/// Release one owned context reference.
///
/// # Safety
/// A non-null context must represent one owned reference from this library.
/// All use of the context and its values must end before the final release.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSGlobalContextRelease(ctx: JSGlobalContextRef) {
    if !ctx.is_null() {
        // SAFETY: The caller transfers exactly one strong count for this Arc allocation.
        unsafe { Arc::decrement_strong_count(ctx) };
    }
}

/// # Safety
/// Non-null ctx and script must be live handles from this library. A non-null
/// exception slot must be aligned, exclusively writable and disjoint from
/// all handles. It need not be initialized.
unsafe fn run<T>(
    ctx: JSContextRef,
    script: JSStringRef,
    exception: *mut JSValueRef,
    action: impl FnOnce(&[u16]) -> Result<T, Failure> + std::panic::UnwindSafe,
) -> Option<T> {
    // SAFETY: The caller keeps both immutable handles alive throughout action.
    let (ctx, script) = unsafe { (ctx.as_ref()?, script.as_ref()) };
    let result = std::panic::catch_unwind(|| {
        let source = script.ok_or(Failure::Unsupported)?;
        action(source.units())
    })
    .unwrap_or(Err(Failure::Execution));
    match result {
        Ok(value) => Some(value),
        Err(failure) => {
            if !exception.is_null() {
                // SAFETY: The caller provided a writable slot. Never read its old contents.
                unsafe { exception.write(ctx.exception(failure)) };
            }
            None
        }
    }
}

/// Evaluate one independent script. A non-null this object is unsupported.
/// The URL and starting line have no effect without diagnostic metadata.
/// On failure return null and set the optional exception slot.
///
/// # Safety
/// Non-null context and string handles must belong to this library and
/// remain live through the call. A non-null exception slot must be aligned,
/// exclusively writable for one JSValueRef and disjoint from all handles.
/// Treat results as opaque values of this context, never as memory addresses.
// SAFETY: This is the unique JSBase.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSEvaluateScript(
    ctx: JSContextRef,
    script: JSStringRef,
    this_object: JSObjectRef,
    _source_url: JSStringRef,
    _starting_line_number: c_int,
    exception: *mut JSValueRef,
) -> JSValueRef {
    let evaluate_script = |source: &[u16]| {
        if !this_object.is_null() {
            return Err(Failure::Unsupported);
        }
        evaluate(source, INSTRUCTION_BUDGET)
    };
    // SAFETY: The caller guarantees handle lifetimes and optional slot access.
    let result = unsafe { run(ctx, script, exception, evaluate_script) };
    result.map_or(ptr::null(), |word| {
        ptr::without_provenance(word.raw() as usize)
    })
}

/// Parse without compiling or executing. Failure includes grammar outside
/// the Rust parser's subset. The URL and starting line are diagnostic only.
///
/// # Safety
/// Non-null context and string handles must be live and from this library.
/// A non-null exception slot must be aligned, exclusively writable for one
/// JSValueRef and disjoint from all handles.
// SAFETY: This is the unique JSBase.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSCheckScriptSyntax(
    ctx: JSContextRef,
    script: JSStringRef,
    _source_url: JSStringRef,
    _starting_line_number: c_int,
    exception: *mut JSValueRef,
) -> bool {
    // SAFETY: The caller guarantees handle lifetimes and optional slot access.
    unsafe { run(ctx, script, exception, check_syntax) }.is_some()
}

/// Return the scalar type or object type for an exception marker.
///
/// # Safety
/// Keep a non-null context live throughout the call. Use only values returned
/// for that context by this library, or null.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueGetType(ctx: JSContextRef, value: JSValueRef) -> JSType {
    // SAFETY: The caller keeps the context alive. Value is never dereferenced.
    unsafe { ctx.as_ref() }
        .and_then(|ctx| ctx.decode(value))
        .map_or(JSType::Undefined, |v| v.ty())
}

/// Convert a scalar to a number. Exception markers convert to NaN.
///
/// # Safety
/// Keep a non-null context live throughout the call. Use only values returned
/// for that context by this library, or null. A non-null exception slot must
/// be aligned, exclusively writable for one JSValueRef and disjoint from all handles.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueToNumber(
    ctx: JSContextRef,
    value: JSValueRef,
    exception: *mut JSValueRef,
) -> f64 {
    // SAFETY: The caller keeps the context alive. Value is never dereferenced.
    let Some(ctx) = (unsafe { ctx.as_ref() }) else {
        return f64::NAN;
    };
    if let Some(value) = ctx.decode(value) {
        return value.number();
    }
    if !exception.is_null() {
        // SAFETY: The caller supplied a writable slot, possibly uninitialized.
        unsafe { exception.write(ctx.exception(Failure::Unsupported)) };
    }
    f64::NAN
}

/// Convert a scalar to a boolean. Exception markers are truthy.
///
/// # Safety
/// Keep a non-null context live throughout the call. Use only values returned
/// for that context by this library, or null.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueToBoolean(ctx: JSContextRef, value: JSValueRef) -> bool {
    // SAFETY: The caller keeps the context alive. Value is never dereferenced.
    unsafe { ctx.as_ref() }
        .and_then(|ctx| ctx.decode(value))
        .is_some_and(|v| v.truthy())
}
