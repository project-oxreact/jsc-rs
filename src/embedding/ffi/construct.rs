// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSObjectRef.{h,cpp},
// JSValueRef.{h,cpp} and APICallbackFunction.h. See src/embedding/NOTICE.

use super::objects::{JSObjectGetProperty, JSObjectGetPrototype, JSObjectSetPrototype};
use super::values::JSValueIsStrictEqual;
use super::{
    Evaluated, Failure, JSClassRef, JSContextRef, JSObjectRef, JSStringRef, JSValueRef,
    OpaqueJSContext, OpaqueJSContextGroup, diagnostics, finish, value_ref,
};
use crate::api_string::{JSStringCreateWithCharacters, JSStringRelease};
use crate::embedding::context::private::chain_of;
use crate::embedding::{
    ValueBits,
    context::{
        MAX_PROPERTIES,
        constructor::{Construct, InstanceOf},
    },
};
use std::{
    cell::Cell,
    ffi::{c_int, c_uint},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
    sync::Arc,
};

/// The exact nullable function pointer from JSObjectRef.h.
pub type JSObjectCallAsConstructorCallback = Option<
    unsafe extern "C" fn(
        JSContextRef,
        JSObjectRef,
        usize,
        *const JSValueRef,
        *mut JSValueRef,
    ) -> JSObjectRef,
>;

/// `new` from a script, where `new_target` is the receiver of the host call.
///
/// The reference gives the result of a constructor object's callback the
/// prototype of a derived constructor, if it has the constructor's own.
///
/// # Safety
/// As for [JSObjectCallAsConstructor].
// SAFETY: The caller passes a live context, arguments valid for this call and
// a writable exception slot.
pub(super) unsafe fn construct_for_script(
    context: JSContextRef,
    constructor: usize,
    new_target: usize,
    args: &[JSValueRef],
    thrown: *mut JSValueRef,
) -> JSObjectRef {
    let function = ptr::without_provenance_mut(constructor);
    let derived = new_target != constructor
        && OpaqueJSContext::lookup(context.addr()).is_some_and(|ctx| {
            matches!(
                ctx.construct_target(constructor),
                Some(Construct::Callback(_))
            )
        });
    let key: Vec<u16> = "prototype".encode_utf16().collect();
    // SAFETY: The buffer is read before this returns.
    let name = unsafe { JSStringCreateWithCharacters(key.as_ptr(), key.len()) };
    // SAFETY: The handles are live, the string is owned here and the caller
    // grants the exception slot.
    let made = unsafe {
        let prototype = if derived {
            let target = ptr::without_provenance_mut(new_target);
            JSObjectGetProperty(context, target, name, thrown)
        } else {
            ptr::null()
        };
        let mut made = ptr::null_mut();
        if thrown.read().is_null() {
            made = JSObjectCallAsConstructor(context, function, args.len(), args.as_ptr(), thrown);
        }
        if derived && !made.is_null() {
            let own = JSObjectGetProperty(context, function, name, thrown);
            if JSValueIsStrictEqual(context, JSObjectGetPrototype(context, made), own) {
                JSObjectSetPrototype(context, made, prototype);
            }
        }
        made
    };
    // SAFETY: The one reference to the string.
    unsafe { JSStringRelease(name) };
    made
}

const MAX_CONSTRUCT_DEPTH: usize = 64;

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

/// Keeps the constructor's own context alive while its callback runs.
struct ConstructFrame(usize);

impl ConstructFrame {
    fn enter(owner: usize) -> Result<Self, Failure> {
        let depth = DEPTH.get();
        if depth >= MAX_CONSTRUCT_DEPTH {
            return Err(Failure::Execution);
        }
        OpaqueJSContext::retain(owner).ok_or(Failure::Execution)?;
        DEPTH.set(depth + 1);
        Ok(Self(owner))
    }
}

impl Drop for ConstructFrame {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
        OpaqueJSContext::release(self.0);
    }
}

fn owner(object: JSObjectRef) -> Result<Arc<OpaqueJSContext>, Failure> {
    let id = OpaqueJSContextGroup::owner(object.addr()).ok_or(Failure::Unsupported)?;
    OpaqueJSContext::lookup(id).ok_or(Failure::Execution)
}

/// # Safety
/// A non-null exception slot must be exclusively writable for one JSValueRef.
unsafe fn throw(exception: *mut JSValueRef, value: usize) {
    if !exception.is_null() {
        // SAFETY: The caller grants an exclusive aligned slot.
        unsafe { exception.write(value_ref(Some(value))) };
    }
}

/// Create a constructor object. Without a callback `new` makes an object of
/// the class. A class reference is retained for the constructor's life.
/// Unknown contexts and classes return null.
///
/// # Safety
/// A supplied callback must remain callable until group teardown and the end
/// of all in-flight calls, support the C ABI and never unwind or longjmp
/// through Rust. It must return null or a live object of the group and throw
/// only live values of the group.
// SAFETY: Unique JSObjectRef.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeConstructor(
    ctx: JSContextRef,
    class: JSClassRef,
    callback: JSObjectCallAsConstructorCallback,
) -> JSObjectRef {
    value_ref(OpaqueJSContext::lookup(ctx.addr()).and_then(|ctx| {
        // Scripts may reach the class prototype before any instance.
        if let Some(chain) = chain_of(class.addr()) {
            super::class_object::prepare(&ctx, &chain).ok()?;
        }
        ctx.make_constructor(class.addr(), callback).ok()
    }))
    .cast_mut()
}

/// Test for construct behavior. Callback functions have none.
// SAFETY: Unique JSObjectRef.h export. Neither input is dereferenced.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectIsConstructor(ctx: JSContextRef, object: JSObjectRef) -> bool {
    OpaqueJSContext::lookup(ctx.addr()).is_some_and(|ctx| {
        ctx.construct_target(object.addr()).is_some() || ctx.is_live_constructor(object.addr())
    })
}

/// Run `new` on an object. A value without construct behavior returns null
/// without touching the exception slot. A C constructor's callback receives
/// its own global context.
///
/// A script function runs in its realm, where its arguments must be values
/// of that realm, primitives or callback functions. Other objects report an
/// opaque exception.
///
/// # Safety
/// Keep the context and input handles live through this call. For a positive
/// count a non-null arguments pointer must address that many initialized
/// JSValueRefs. A non-null exception slot must be aligned and exclusively
/// writable for one JSValueRef. The JSObjectMakeConstructor callback contract
/// must still hold.
// SAFETY: Unique JSObjectRef.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectCallAsConstructor(
    ctx: JSContextRef,
    object: JSObjectRef,
    count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let target = ctx.construct_target(object.addr());
    if target.is_none() && !ctx.is_live_constructor(object.addr()) {
        return ptr::null_mut();
    }
    let call = || -> Result<Option<usize>, Failure> {
        if count > MAX_PROPERTIES || (count != 0 && arguments.is_null()) {
            return Err(Failure::Unsupported);
        }
        let mut args = if count == 0 {
            Vec::new()
        } else {
            // SAFETY: The validated count bounds the slice, which is copied
            // before any callback can run.
            unsafe { std::slice::from_raw_parts(arguments, count) }.to_vec()
        };
        ctx.prepare_call(0, &mut args)?;
        match target {
            None => {
                let args: Vec<_> = args.iter().map(|arg| arg.addr()).collect();
                match ctx.construct_function(object.addr(), &args)? {
                    Evaluated::Normal(value) => Ok(Some(value)),
                    Evaluated::Thrown(value) => {
                        // SAFETY: The caller provides the slot described above.
                        unsafe { throw(exception, value) };
                        Ok(None)
                    }
                    Evaluated::Discarded => Ok(None),
                }
            }
            Some(Construct::Default(class)) => {
                let owner = owner(object)?;
                match class {
                    Some(class) => {
                        super::class_object::instantiate(&owner, class.id(), ptr::null_mut())
                            .ok_or(Failure::Execution)
                    }
                    None => owner.make_object(None),
                }
                .map(Some)
            }
            Some(
                ref
                target @ (Construct::Callback(Some(callback)) | Construct::Class(Some(callback))),
            ) => {
                let owner = owner(object)?;
                let frame = ConstructFrame::enter(
                    OpaqueJSContextGroup::owner(object.addr()).ok_or(Failure::Unsupported)?,
                )?;
                let mut thrown: JSValueRef = ptr::null();
                // SAFETY: The creator guarantees a live C function. The frame
                // owns a context reference, and the copied arguments and the
                // private exception slot live through this synchronous call.
                let result = unsafe {
                    callback(
                        ptr::without_provenance(frame.0),
                        object,
                        args.len(),
                        args.as_ptr(),
                        &mut thrown,
                    )
                };
                if !thrown.is_null() {
                    ctx.decode(thrown.addr()).ok_or(Failure::Unsupported)?;
                    // SAFETY: The caller provides the slot described above.
                    unsafe { throw(exception, thrown.addr()) };
                    Ok(None)
                } else if result.is_null() && matches!(target, Construct::Class(_)) {
                    // A class which returns nothing raises nothing.
                    Ok(None)
                } else if result.is_null() {
                    let error = owner.make_type_error("Type error")?;
                    // SAFETY: As above.
                    unsafe { throw(exception, error) };
                    Ok(None)
                } else {
                    match ctx.decode(result.addr()) {
                        Some(value) if value.ty() == crate::embedding::JSType::Object => {
                            Ok(Some(result.addr()))
                        }
                        _ => Err(Failure::Unsupported),
                    }
                }
            }
            Some(Construct::Callback(None) | Construct::Class(None)) => Err(Failure::Execution),
        }
    };
    let result = catch_unwind(AssertUnwindSafe(call)).unwrap_or(Err(Failure::Execution));
    // SAFETY: The caller supplies an exclusive writable slot or null.
    value_ref(unsafe { finish(&ctx, exception, result) }.flatten()).cast_mut()
}

/// Test `value instanceof constructor`. Objects which are neither functions
/// nor constructors have no instances. A non-object `prototype` throws.
///
/// # Safety
/// A non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from the inputs.
// SAFETY: Unique JSValueRef.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSValueIsInstanceOfConstructor(
    ctx: JSContextRef,
    value: JSValueRef,
    constructor: JSObjectRef,
    exception: *mut JSValueRef,
) -> bool {
    let context = ctx;
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return false;
    };
    let test = || -> Result<bool, Failure> {
        let value = if value.is_null() {
            ctx.immediate(ValueBits::NULL).ok_or(Failure::Execution)?
        } else {
            value.addr()
        };
        match super::class_object::has_instance(&ctx, context, constructor.addr(), value) {
            Some(Ok(answer)) => return Ok(answer),
            Some(Err(thrown)) => {
                // SAFETY: The caller provides the slot described above.
                unsafe { throw(exception, thrown) };
                return Ok(false);
            }
            None => {}
        }
        let outcome = if ctx.is_live_function(constructor.addr()) {
            ctx.function_has_instance(value, constructor.addr())?
        } else {
            ctx.instance_of(value, constructor.addr())?
        };
        let thrown = match outcome {
            InstanceOf::Answer(answer) => return Ok(answer),
            InstanceOf::InvalidPrototype => ctx.make_type_error(
                "instanceof called on an object with an invalid prototype property.",
            )?,
            InstanceOf::Thrown(thrown) => thrown,
        };
        // SAFETY: The caller provides the slot described above.
        unsafe { throw(exception, thrown) };
        Ok(false)
    };
    let result = catch_unwind(AssertUnwindSafe(test)).unwrap_or(Err(Failure::Execution));
    // SAFETY: The caller supplies an exclusive writable slot or null.
    unsafe { finish(&ctx, exception, result) }.unwrap_or(false)
}

/// # Safety
/// The strings must be live immutable JSStringRefs from this library.
unsafe fn borrow<'a>(string: JSStringRef) -> Option<&'a [u16]> {
    // SAFETY: The caller keeps the string alive while the slice is used.
    unsafe { string.as_ref() }.map(|s| s.units())
}

/// Compile a function from parameter names and a body, as `Function` does,
/// with `name` as its name. It lives in the context's persistent realm, sees
/// that realm's globals and binds no global of its own. It is a live handle:
/// protect it to keep it across JSGarbageCollect.
///
/// A syntax error returns null and supplies the SyntaxError. Its `line`, and
/// those of errors thrown when the function later runs, count from
/// `starting_line_number` with the body on the third generated line.
///
/// # Safety
/// Non-null strings must be live immutable JSStringRefs from this library.
/// For a positive count, parameter_names must address that many of them. A
/// non-null exception slot must be aligned and exclusively writable for one
/// JSValueRef, disjoint from the inputs.
// SAFETY: Unique JSObjectRef.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeFunction(
    ctx: JSContextRef,
    name: JSStringRef,
    parameter_count: c_uint,
    parameter_names: *const JSStringRef,
    body: JSStringRef,
    source_url: JSStringRef,
    starting_line_number: c_int,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let make = || -> Result<Option<usize>, Failure> {
        let count = parameter_count as usize;
        if count > MAX_PROPERTIES || (count != 0 && parameter_names.is_null()) {
            return Err(Failure::Unsupported);
        }
        let names = if count == 0 {
            &[][..]
        } else {
            // SAFETY: The caller supplies count readable string handles.
            unsafe { std::slice::from_raw_parts(parameter_names, count) }
        };
        let mut parameters = Vec::with_capacity(count);
        for &parameter in names {
            // SAFETY: The caller keeps each parameter name live.
            parameters.push(unsafe { borrow(parameter) }.ok_or(Failure::Unsupported)?);
        }
        // SAFETY: The caller keeps the name, body and URL live.
        let (name, body, url) = unsafe { (borrow(name), borrow(body), borrow(source_url)) };
        let anonymous: Vec<_> = "anonymous".encode_utf16().collect();
        let body = body.ok_or(Failure::Unsupported)?;
        let origin = diagnostics::origin_of(url, starting_line_number);
        let name = name.unwrap_or(&anonymous);
        match ctx.compile_function(name, &parameters, body, origin.clone())? {
            Ok(Evaluated::Normal(function)) => Ok(Some(function)),
            Ok(Evaluated::Thrown(value)) => {
                // SAFETY: The caller provides the slot described above.
                unsafe { throw(exception, value) };
                Ok(None)
            }
            Ok(Evaluated::Discarded) => Ok(None),
            Err(failure) => {
                if !exception.is_null() {
                    let url = diagnostics::UrlArgument::of(source_url);
                    let error = diagnostics::syntax_error(&ctx, &failure, &origin, url)?;
                    // SAFETY: As above.
                    unsafe { throw(exception, error) };
                }
                Ok(None)
            }
        }
    };
    let result = catch_unwind(AssertUnwindSafe(make)).unwrap_or(Err(Failure::Execution));
    // SAFETY: The caller supplies an exclusive writable slot or null.
    value_ref(unsafe { finish(&ctx, exception, result) }.flatten()).cast_mut()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_string::{JSStringCreateWithUTF8CString, JSStringRelease};
    use crate::embedding::{
        JSEvaluateScript, JSGarbageCollect, JSValueProtect, JSValueToNumber, JSValueUnprotect,
    };
    use std::ffi::CString;

    struct Fixture(usize);

    impl Fixture {
        fn new() -> Self {
            Self(OpaqueJSContext::create().unwrap())
        }

        fn ctx(&self) -> JSContextRef {
            ptr::without_provenance(self.0)
        }

        fn eval(&self, text: &str) -> JSValueRef {
            let text = string(text);
            // SAFETY: A live context and string, no receiver or output slot.
            let value = unsafe {
                JSEvaluateScript(
                    self.ctx(),
                    text,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    1,
                    ptr::null_mut(),
                )
            };
            // SAFETY: Created above and not used again.
            unsafe { JSStringRelease(text) };
            value
        }

        fn number(&self, value: JSValueRef) -> f64 {
            // SAFETY: A live context and no exception slot.
            unsafe { JSValueToNumber(self.ctx(), value, ptr::null_mut()) }
        }

        fn function(&self, body: &str, exception: &mut JSValueRef) -> JSObjectRef {
            let (name, parameter, body) = (string("make"), string("a"), string(body));
            let parameters = [parameter];
            // SAFETY: Live strings, one parameter name and a writable slot.
            let function = unsafe {
                JSObjectMakeFunction(
                    self.ctx(),
                    name,
                    1,
                    parameters.as_ptr(),
                    body,
                    ptr::null_mut(),
                    1,
                    exception,
                )
            };
            for text in [name, parameter, body] {
                // SAFETY: Created above and not used again.
                unsafe { JSStringRelease(text) };
            }
            function
        }

        fn construct(&self, object: JSObjectRef, args: &[JSValueRef]) -> JSObjectRef {
            // SAFETY: Live handles, an initialized argument slice and no slot.
            unsafe {
                JSObjectCallAsConstructor(
                    self.ctx(),
                    object,
                    args.len(),
                    args.as_ptr(),
                    ptr::null_mut(),
                )
            }
        }

        fn instance_of(&self, value: JSValueRef, constructor: JSObjectRef) -> bool {
            // SAFETY: Live handles and no exception slot.
            unsafe {
                JSValueIsInstanceOfConstructor(self.ctx(), value, constructor, ptr::null_mut())
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            OpaqueJSContext::release(self.0);
        }
    }

    fn string(text: &str) -> JSStringRef {
        let text = CString::new(text).unwrap();
        // SAFETY: The terminated text lives through the copy.
        unsafe { JSStringCreateWithUTF8CString(text.as_ptr()) }
    }

    #[test]
    fn compiled_functions_construct_live_instances_and_survive_collection() {
        let f = Fixture::new();
        let mut exception = ptr::null();
        let function = f.function("this.twice = a * 2", &mut exception);
        assert!(!function.is_null() && exception.is_null());
        assert!(JSObjectIsConstructor(f.ctx(), function));
        JSValueProtect(f.ctx(), function);
        JSGarbageCollect(f.ctx());
        let argument = f.eval("21");
        let instance = f.construct(function, &[argument]);
        assert!(f.instance_of(instance, function));
        let key = string("twice");
        // SAFETY: A live object and name, no exception slot.
        let value = unsafe {
            crate::embedding::JSObjectGetProperty(f.ctx(), instance, key, ptr::null_mut())
        };
        assert_eq!(f.number(value), 42.0);
        // SAFETY: Created above and not used again.
        unsafe { JSStringRelease(key) };
        JSValueUnprotect(f.ctx(), function);
    }

    #[test]
    fn a_syntax_error_publishes_no_function() {
        let f = Fixture::new();
        for body in ["return )", "}); (function(){", "var ="] {
            let mut exception = ptr::null();
            assert!(f.function(body, &mut exception).is_null(), "{body}");
            assert!(!exception.is_null(), "{body}");
        }
    }

    #[test]
    fn constructors_reject_foreign_and_retired_handles() {
        unsafe extern "C" fn answer(
            _: JSContextRef,
            constructor: JSObjectRef,
            _: usize,
            _: *const JSValueRef,
            _: *mut JSValueRef,
        ) -> JSObjectRef {
            constructor
        }
        let (first, other) = (Fixture::new(), Fixture::new());
        // SAFETY: A static callback which never unwinds.
        let constructor =
            unsafe { JSObjectMakeConstructor(first.ctx(), ptr::null_mut(), Some(answer)) };
        assert!(JSObjectIsConstructor(first.ctx(), constructor));
        assert_eq!(first.construct(constructor, &[]), constructor);
        assert!(!JSObjectIsConstructor(other.ctx(), constructor));
        assert!(other.construct(constructor, &[]).is_null());
        assert!(!other.instance_of(constructor, constructor));
        drop(first);
        assert!(!JSObjectIsConstructor(other.ctx(), constructor));
        assert!(other.construct(constructor, &[]).is_null());
    }

    #[test]
    fn a_constructor_recursing_into_itself_is_bounded() {
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        unsafe extern "C" fn recurse(
            ctx: JSContextRef,
            constructor: JSObjectRef,
            _: usize,
            _: *const JSValueRef,
            exception: *mut JSValueRef,
        ) -> JSObjectRef {
            use std::sync::atomic::Ordering;
            // Stop independently of the guard under test.
            if CALLS.fetch_add(1, Ordering::Relaxed) > MAX_CONSTRUCT_DEPTH {
                return constructor;
            }
            // SAFETY: The frame pins both handles; forward its private slot.
            unsafe { JSObjectCallAsConstructor(ctx, constructor, 0, ptr::null(), exception) }
        }
        let f = Fixture::new();
        // SAFETY: A static callback which never unwinds.
        let constructor =
            unsafe { JSObjectMakeConstructor(f.ctx(), ptr::null_mut(), Some(recurse)) };
        let mut exception = ptr::null();
        // SAFETY: Live handles, no arguments and an exclusive slot.
        let result = unsafe {
            JSObjectCallAsConstructor(f.ctx(), constructor, 0, ptr::null(), &mut exception)
        };
        assert!(result.is_null() && !exception.is_null());
        assert_eq!(
            CALLS.load(std::sync::atomic::Ordering::Relaxed),
            MAX_CONSTRUCT_DEPTH
        );
        assert_eq!(DEPTH.get(), 0);
    }
}
