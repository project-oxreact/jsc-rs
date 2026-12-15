// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// WebKit Source/JavaScriptCore/API/{JSBase,JSContextRef,JSContextRefPrivate,
// JSObjectRefPrivate,JSObjectRef.cpp,JSValueRef,APICast}.
// See NOTICE in this directory for the full paths and original licenses.

use super::context::Evaluated;
pub use super::context::{OpaqueJSContext, OpaqueJSContextGroup};
use super::script::Diagnostic;
use super::{Failure, JSType, Value, ValueBits};
use crate::api_string::JSStringRef;
use crate::compiler::SourceOrigin;
use crate::parser;
use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::Arc;

mod class_object;
mod classes;
mod construct;
mod diagnostics;
mod functions;
mod names;
mod objects;
mod private;
mod scripts;
mod table_order;
mod typed;
mod values;
pub(in crate::embedding) use class_object::{
    ClassHook, Listing, class_hook, class_names, hooked, listed, unlisted,
};
pub use classes::*;
pub(in crate::embedding) use classes::{ClassSpec, DONT_DELETE, DONT_ENUM, READ_ONLY};
pub use construct::*;
pub use functions::*;
pub use names::*;
pub use objects::*;
pub use private::*;
pub use scripts::*;
pub use typed::*;
pub use values::*;

pub type JSContextGroupRef = *const OpaqueJSContextGroup;
pub type JSGlobalContextRef = *mut OpaqueJSContext;
pub type JSContextRef = *const OpaqueJSContext;
pub type JSValueRef = *const c_void;
pub type JSObjectRef = *mut c_void;
pub type JSClassRef = *mut c_void;

const _: () = assert!(size_of::<JSValueRef>() == size_of::<u64>());

fn value_ref(id: Option<usize>) -> JSValueRef {
    ptr::without_provenance(id.unwrap_or(0))
}

/// # Safety
/// A non-null exception slot must be aligned and exclusively writable
/// for one JSValueRef, disjoint from any borrowed input.
unsafe fn finish<T>(
    ctx: &OpaqueJSContext,
    exception: *mut JSValueRef,
    result: Result<T, Failure>,
) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(failure) => {
            if !exception.is_null() {
                // SAFETY: The caller supplies a writable slot. Its old contents need not be initialized.
                unsafe { exception.write(ptr::without_provenance(ctx.exception(failure))) };
            }
            None
        }
    }
}

/// Create an empty context group with one owned reference.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSContextGroupCreate() -> JSContextGroupRef {
    ptr::without_provenance(OpaqueJSContextGroup::create().unwrap_or(0))
}

/// Acquire an owned reference to a live group, including a borrowed one
/// from JSContextGetGroup. Unknown tokens return null without dereferencing.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSContextGroupRetain(group: JSContextGroupRef) -> JSContextGroupRef {
    ptr::without_provenance(OpaqueJSContextGroup::retain(group.addr()).unwrap_or(0))
}

/// Release one owned group reference. Each context independently keeps
/// the group alive. A borrowed reference must first be retained.
/// The group token is never dereferenced.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSContextGroupRelease(group: JSContextGroupRef) {
    OpaqueJSContextGroup::release(group.addr());
}

/// Return the context's borrowed group. Keep the context live through the
/// call and retain the group to use it independently of the context.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSContextGetGroup(ctx: JSContextRef) -> JSContextGroupRef {
    ptr::without_provenance(OpaqueJSContext::group(ctx.addr()).unwrap_or(0))
}

/// Return the stable C global object for this context. Invalid tokens
/// return null. Keep the context live or protect the result for later use.
// SAFETY: This is the unique JSContextRef.h export with this signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSContextGetGlobalObject(ctx: JSContextRef) -> JSObjectRef {
    value_ref(OpaqueJSContext::lookup(ctx.addr()).and_then(|ctx| ctx.global_object())).cast_mut()
}

/// Borrow the object's creating global context. Keep the group and object
/// live throughout use, or acquire an independent JSGlobalContextRetain.
/// Null, non-object and retired tokens yield null without dereferencing.
// SAFETY: This is the unique JSObjectRefPrivate.h export with this signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectGetGlobalContext(object: JSObjectRef) -> JSGlobalContextRef {
    ptr::without_provenance_mut(OpaqueJSContextGroup::owner(object.addr()).unwrap_or(0))
}

/// Return the borrowed global context for a live context token. This subset
/// only issues global contexts. Unknown tokens return null.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSContextGetGlobalContext(ctx: JSContextRef) -> JSGlobalContextRef {
    if OpaqueJSContext::lookup(ctx.addr()).is_some() {
        ctx.cast_mut()
    } else {
        ptr::null_mut()
    }
}

/// Create a context with one owned reference, whose global object has the
/// given class. An unknown class returns null. The class pointer is never
/// dereferenced.
// SAFETY: This library supplies the sole definition of the JSContextRef.h symbol.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextCreate(global_object_class: JSClassRef) -> JSGlobalContextRef {
    create_global_context(0, global_object_class)
}

/// Create an owned context in a live group, or in a new private group for
/// null. Both inputs are opaque tokens. Unknown classes and unknown
/// groups return null. The caller keeps a supplied group live for this call.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextCreateInGroup(
    group: JSContextGroupRef,
    global_object_class: JSClassRef,
) -> JSGlobalContextRef {
    create_global_context(group.addr(), global_object_class)
}

fn create_global_context(group: usize, class: JSClassRef) -> JSGlobalContextRef {
    // An unknown class token creates nothing.
    let chain = match class.is_null() {
        true => None,
        false => match super::context::private::chain_of(class.addr()) {
            Some(chain) => Some(chain),
            None => return ptr::null_mut(),
        },
    };
    let Some(id) = OpaqueJSContext::create_in_group(group) else {
        return ptr::null_mut();
    };
    if let Some(chain) = chain {
        let installed = std::panic::catch_unwind(|| {
            class_object::install_global(&OpaqueJSContext::lookup(id)?, &chain)
        });
        if !matches!(installed, Ok(Some(()))) {
            OpaqueJSContext::release(id);
            return ptr::null_mut();
        }
    }
    ptr::without_provenance_mut(id)
}

/// Acquire another reference to the same context.
///
/// # Safety
/// A non-null context must be from this library and remain live during the call.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSGlobalContextRetain(ctx: JSGlobalContextRef) -> JSGlobalContextRef {
    ptr::without_provenance_mut(OpaqueJSContext::retain(ctx.addr()).unwrap_or(0))
}

/// Release one owned context reference.
///
/// # Safety
/// A non-null context must represent one owned reference from this library.
/// Stop using this context before its final release. Protected values may
/// still be used through another live context in the same group.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSGlobalContextRelease(ctx: JSGlobalContextRef) {
    OpaqueJSContext::release(ctx.addr());
}

/// Return a new owned string, or null for an unnamed or unknown context.
/// Release each non-null result with JSStringRelease.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextCopyName(ctx: JSGlobalContextRef) -> JSStringRef {
    OpaqueJSContext::lookup(ctx.addr())
        .and_then(|ctx| ctx.name())
        .map_or(ptr::null_mut(), |name| values::copy_units(&name))
}

/// Copy the name into this context. A null handle or null string clears it.
///
/// # Safety
/// A non-null name must be a live JSStringRef from this library for the call.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSGlobalContextSetName(ctx: JSGlobalContextRef, name: JSStringRef) {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return;
    };
    // SAFETY: The caller keeps the immutable string alive while we copy its units.
    let units = unsafe { name.as_ref() }.and_then(|name| name.nullable_units());
    ctx.set_name(units.map(Into::into));
}

/// The pinned Linux JSCOnly build has ENABLE_REMOTE_INSPECTOR disabled.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextIsInspectable(_ctx: JSGlobalContextRef) -> bool {
    false
}

/// As in the pinned build, requests to change inspectability have no effect.
// SAFETY: This is the unique JSContextRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextSetInspectable(_ctx: JSGlobalContextRef, _inspectable: bool) {}

/// Legacy alias for JSGlobalContextIsInspectable.
// SAFETY: This is the unique JSContextRefPrivate.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextGetRemoteInspectionEnabled(ctx: JSGlobalContextRef) -> bool {
    JSGlobalContextIsInspectable(ctx)
}

/// Legacy alias for JSGlobalContextSetInspectable.
// SAFETY: This is the unique JSContextRefPrivate.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSGlobalContextSetRemoteInspectionEnabled(
    ctx: JSGlobalContextRef,
    enabled: bool,
) {
    JSGlobalContextSetInspectable(ctx, enabled);
}

/// # Safety
/// Non-null ctx and script must be live handles from this library. A non-null
/// exception slot must be aligned, exclusively writable and disjoint from
/// all handles. It need not be initialized.
unsafe fn run<T>(
    ctx: JSContextRef,
    script: JSStringRef,
    exception: *mut JSValueRef,
    action: impl FnOnce(&Arc<OpaqueJSContext>, &[u16]) -> Result<T, Failure>,
) -> Option<T> {
    let ctx = OpaqueJSContext::lookup(ctx.addr())?;
    // SAFETY: The caller keeps the immutable string alive throughout action.
    let script = unsafe { script.as_ref() };
    // A panic leaves the context's state as its mutexes and channel keep it.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let source = script.ok_or(Failure::Unsupported)?;
        action(&ctx, source.units())
    }))
    .unwrap_or(Err(Failure::Execution));
    // SAFETY: The caller supplies a writable exception slot or null.
    unsafe { finish(&ctx, exception, result) }
}

/// # Safety
/// The exception slot must be null or exclusively writable for one JSValueRef.
unsafe fn evaluate_source(
    ctx: &Arc<OpaqueJSContext>,
    source: &[u16],
    receiver: usize,
    origin: SourceOrigin,
    url: diagnostics::UrlArgument,
    exception: *mut JSValueRef,
) -> Result<Option<usize>, Failure> {
    let result =
        ctx.evaluate_with_receiver(source, receiver, origin.clone(), !exception.is_null())?;
    match result {
        Evaluated::Normal(id) => Ok(Some(id)),
        Evaluated::Thrown(id) => {
            // A script that does not parse never ran, so what it threw is
            // the parse error. Report it as the syntax check does.
            let id = match parser::parse(source) {
                Ok(_) => id,
                Err(error) => {
                    let failure = Diagnostic::new(source, error, 1);
                    diagnostics::syntax_error(ctx, &failure, &origin, url)?
                }
            };
            // SAFETY: The caller grants exclusive access to one aligned slot.
            unsafe { exception.write(ptr::without_provenance(id)) };
            Ok(None)
        }
        Evaluated::Discarded => Ok(None),
    }
}

/// Evaluate a script in the context's persistent global environment, so it
/// sees the declarations and global writes of earlier evaluations. A non-null
/// this object must be importable into the context. Errors record `line`,
/// `column`, `sourceURL` and `stack` from the URL and starting line, and so
/// do later errors of the functions the script declares.
/// On success leave the exception slot untouched. On a throw return a null
/// pointer and write the thrown value to the optional slot. Other errors
/// use an opaque exception marker instead.
///
/// # Safety
/// Non-null context and string handles must belong to this library and
/// remain live through the call. A non-null exception slot must be aligned,
/// exclusively writable for one JSValueRef and disjoint from all handles.
/// Treat results as opaque values of this context group, never as memory addresses.
// SAFETY: This is the unique JSBase.h export with this name and signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSEvaluateScript(
    ctx: JSContextRef,
    script: JSStringRef,
    this_object: JSObjectRef,
    source_url: JSStringRef,
    starting_line_number: c_int,
    exception: *mut JSValueRef,
) -> JSValueRef {
    // SAFETY: The caller keeps a non-null URL live for this call.
    let origin = unsafe { diagnostics::origin(source_url, starting_line_number) };
    let evaluate_script = |ctx: &Arc<OpaqueJSContext>, source: &[u16]| {
        // SAFETY: The caller guarantees exclusive access to the optional slot.
        unsafe {
            let url = diagnostics::UrlArgument::of(source_url);
            evaluate_source(ctx, source, this_object.addr(), origin, url, exception)
        }
    };
    // SAFETY: The caller guarantees handle lifetimes and optional slot access.
    let result = unsafe { run(ctx, script, exception, evaluate_script) };
    value_ref(result.flatten())
}

/// Parse without compiling or executing. Failure includes grammar outside
/// the Rust parser's subset, and supplies a SyntaxError with its `line` and
/// `sourceURL` to the optional slot.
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
    source_url: JSStringRef,
    starting_line_number: c_int,
    exception: *mut JSValueRef,
) -> bool {
    // SAFETY: The caller keeps a non-null URL live for this call.
    let origin = unsafe { diagnostics::origin(source_url, starting_line_number) };
    let check = |ctx: &Arc<OpaqueJSContext>, source: &[u16]| {
        let Err(error) = parser::parse(source) else {
            return Ok(true);
        };
        if !exception.is_null() {
            let diagnostic = Diagnostic::new(source, error, 1);
            let url = diagnostics::UrlArgument::of(source_url);
            let thrown = diagnostics::syntax_error(ctx, &diagnostic, &origin, url)?;
            // SAFETY: The caller supplies a writable exception slot.
            unsafe { exception.write(ptr::without_provenance(thrown)) };
        }
        Ok(false)
    };
    // SAFETY: The caller guarantees handle lifetimes and optional slot access.
    unsafe { run(ctx, script, exception, check) }.unwrap_or(false)
}

fn decode(ctx: JSContextRef, value: JSValueRef) -> Option<Value> {
    OpaqueJSContext::lookup(ctx.addr())?.decode(value.addr())
}

/// Return the value type. Unknown handles fall back to the undefined type,
/// but all type predicates reject them.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueGetType(ctx: JSContextRef, value: JSValueRef) -> JSType {
    decode(ctx, value).map_or(JSType::Undefined, |v| v.ty())
}

/// Convert a value to a boolean. Exception markers are truthy.
// SAFETY: This is the unique JSValueRef.h export with this name and signature.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueToBoolean(ctx: JSContextRef, value: JSValueRef) -> bool {
    decode(ctx, value).is_some_and(|v| v.truthy())
}
/// Request a full collection in the context's realm, including live C roots.
// SAFETY: Unique JSBase.h export. The opaque input is never dereferenced.
#[unsafe(no_mangle)]
pub extern "C" fn JSGarbageCollect(ctx: JSContextRef) {
    if let Some(context) = OpaqueJSContext::lookup(ctx.addr()) {
        context.collect();
    }
}

pub(super) fn invoke_host(
    owner: &OpaqueJSContext,
    ctx: usize,
    call: super::context::dispatch::Callback,
) -> Result<usize, usize> {
    let mut inline_args = [ptr::null(); 4];
    let heap_args: Vec<JSValueRef>;
    let args: &[JSValueRef] = if call.args.len() <= 4 {
        for (slot, &id) in inline_args.iter_mut().zip(call.args.as_slice()) {
            *slot = ptr::without_provenance(id);
        }
        &inline_args[..call.args.len()]
    } else {
        heap_args = call
            .args
            .as_slice()
            .iter()
            .copied()
            .map(ptr::without_provenance)
            .collect();
        &heap_args
    };
    // A constructor receives new.target. Ordinary calls use the boxed
    // receiver on both the direct callback and public dispatch paths.
    let receiver = if call.construct {
        call.receiver
    } else {
        owner
            .as_receiver(call.receiver)
            .map_err(|failure| owner.exception(failure))?
    };
    let mut thrown = ptr::null();
    let context = ptr::without_provenance(ctx);
    let function = ptr::without_provenance_mut(call.function);
    // The VM exported every operand before yielding. A C callback can
    // consume this private span without a second public API dispatch.
    if !call.construct
        && let Some(answer) = functions::invoke_exported(
            owner,
            ctx,
            function,
            ptr::without_provenance_mut(receiver),
            args,
        )
    {
        return answer;
    }
    // A constructor object reaches scripts as a function, but has no call.
    if !call.construct
        && let Some(context) = OpaqueJSContext::lookup(ctx)
        && context.call_target(call.function).is_none()
        && context.construct_target(call.function).is_some()
    {
        return Err(context
            .make_type_error("Object is not a function.")
            .unwrap_or_else(|failure| context.exception(failure)));
    }
    // SAFETY: The suspended VM and the caller own the handles. The argument
    // vector and private exception slot live through this synchronous call.
    let result = unsafe {
        if call.construct {
            // A script constructs: the receiver is new.target.
            let made = construct::construct_for_script(
                context,
                call.function,
                call.receiver,
                args,
                &mut thrown,
            );
            if made.is_null() && thrown.is_null() {
                thrown = OpaqueJSContext::lookup(ctx).map_or(ptr::null(), |context| {
                    ptr::without_provenance(
                        context
                            .make_type_error("Type error")
                            .unwrap_or_else(|failure| context.exception(failure)),
                    )
                });
            }
            made.cast_const()
        } else {
            JSObjectCallAsFunction(
                context,
                function,
                ptr::without_provenance_mut(receiver),
                args.len(),
                args.as_ptr(),
                &mut thrown,
            )
        }
    };
    if thrown.is_null() && !result.is_null() {
        Ok(result.addr())
    } else {
        Err(thrown.addr())
    }
}

/// Create a pending intrinsic promise and the two functions that share its
/// single settlement decision. Each output may be omitted independently.
///
/// # Safety
/// Keep the context live. Non-null outputs must be aligned and writable for
/// one handle. On success the exception slot is untouched.
// SAFETY: Unique JSObjectRef.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeDeferredPromise(
    ctx: JSContextRef,
    resolve: *mut JSObjectRef,
    reject: *mut JSObjectRef,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    // SAFETY: The caller supplies an optional writable exception slot.
    let Some([promise, yes, no]) = (unsafe { finish(&ctx, exception, ctx.deferred_promise()) })
    else {
        return ptr::null_mut();
    };
    // SAFETY: No caller memory is read. Both slots are optional and the
    // three handles have been published before writing either output.
    unsafe {
        if !resolve.is_null() {
            resolve.write(ptr::without_provenance_mut(yes));
        }
        if !reject.is_null() {
            reject.write(ptr::without_provenance_mut(no));
        }
    }
    ptr::without_provenance_mut(promise)
}
