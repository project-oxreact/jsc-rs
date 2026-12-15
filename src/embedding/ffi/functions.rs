// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSObjectRef.{h,cpp}
// and APICallbackFunction.h. See src/embedding/NOTICE for original terms.

use super::{
    Evaluated, Failure, JSContextRef, JSObjectRef, JSStringRef, JSValueRef, OpaqueJSContext,
    OpaqueJSContextGroup, class_hook, finish, value_ref,
};
use crate::embedding::{
    ValueBits,
    context::{MAX_PROPERTIES, function::Target},
};
use std::{cell::Cell, ptr};

/// The exact nullable function pointer from JSObjectRef.h. The group stores
/// this pointer directly, without passing it through an integer or data pointer.
pub type JSObjectCallAsFunctionCallback = Option<
    unsafe extern "C" fn(
        JSContextRef,
        JSObjectRef,
        JSObjectRef,
        usize,
        *const JSValueRef,
        *mut JSValueRef,
    ) -> JSValueRef,
>;

/// Create a C function with a copied name (anonymous for a null string).
/// A missing implementation still creates a function, but calling it fails.
///
/// # Safety
/// A non-null name must be a live, immutable JSStringRef through this call.
/// A supplied callback must remain callable until group teardown and the
/// end of all in-flight calls. It must support the C ABI, never unwind or
/// longjmp through Rust, and synchronize its state across threads and nested
/// calls. It may use the borrowed context and handles during the call, but
/// must retain/protect them for later use. It must not modify or retain the
/// argument array or retain the exception slot. Returned or thrown values
/// must be null or live handles from the function's group.
// SAFETY: Unique JSObjectRef.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeFunctionWithCallback(
    ctx: JSContextRef,
    name: JSStringRef,
    callback: JSObjectCallAsFunctionCallback,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    // SAFETY: The caller keeps the name live until its UTF-16 data is copied.
    let name = unsafe { name.as_ref() }.map(|s| s.units());
    value_ref(ctx.make_function(name, callback).ok()).cast_mut()
}

/// Only callable objects in this context group pass. Handles are opaque.
// SAFETY: Unique JSObjectRef.h export. Neither input is dereferenced.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectIsFunction(ctx: JSContextRef, object: JSObjectRef) -> bool {
    OpaqueJSContext::lookup(ctx.addr()).is_some_and(|c| {
        c.call_target(object.addr()).is_some() || c.is_live_function(object.addr())
    })
}

const MAX_CALLBACK_DEPTH: usize = 64;

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

// Pin the function's original global, including when only a peer context
// still has an explicit reference. No registry or heap lock spans the call.
struct CallFrame(usize);

impl CallFrame {
    fn enter(function: JSObjectRef) -> Result<Self, Failure> {
        let depth = DEPTH.get();
        if depth >= MAX_CALLBACK_DEPTH {
            return Err(Failure::Execution);
        }
        let owner = OpaqueJSContextGroup::owner(function.addr()).ok_or(Failure::Unsupported)?;
        OpaqueJSContext::retain(owner).ok_or(Failure::Execution)?;
        DEPTH.set(depth + 1);
        Ok(Self(owner))
    }
}

impl Drop for CallFrame {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
        OpaqueJSContext::release(self.0);
    }
}

// Only live host calls exported by this VM consult the last callback.
// Function handles are never recycled and their internal target and owner
// never change. The first call still performs the group borrow and retain.
thread_local! {
    static LAST_CALLBACK: Cell<(usize,usize,JSObjectCallAsFunctionCallback)>=const{Cell::new((0,0,None))};
}

struct LocalPin<'a>(&'a OpaqueJSContext);
impl Drop for LocalPin<'_> {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
        self.0.unpin()
    }
}

pub(super) fn invoke_exported(
    ctx: &OpaqueJSContext,
    id: usize,
    function: JSObjectRef,
    receiver: JSObjectRef,
    args: &[JSValueRef],
) -> Option<Result<usize, usize>> {
    let (creator, token, target) = LAST_CALLBACK.get();
    let frame;
    let pin;
    let (owner, callback) = if creator == id
        && token == function.addr()
        && let Some(callback) = target
        && DEPTH.get() < MAX_CALLBACK_DEPTH
        && ctx.pin().is_some()
    {
        DEPTH.set(DEPTH.get() + 1);
        pin = LocalPin(ctx);
        let _ = &pin;
        (id, callback)
    } else {
        let Target::Callback(Some(callback)) = ctx.call_target(function.addr())? else {
            return None;
        };
        frame = match CallFrame::enter(function) {
            Ok(f) => f,
            Err(e) => return Some(Err(ctx.exception(e))),
        };
        if frame.0 == id {
            LAST_CALLBACK.set((id, function.addr(), Some(callback)))
        }
        (frame.0, callback)
    };
    Some((|| {
        let mut thrown = ptr::null();
        // SAFETY: The creator supplied this callback. The retained owner pins
        // the exported handles and the private arguments survive reentry.
        let result = unsafe {
            callback(
                ptr::without_provenance(owner),
                function,
                receiver,
                args.len(),
                args.as_ptr(),
                &mut thrown,
            )
        };
        let answer = if !thrown.is_null() {
            thrown
        } else if result.is_null() {
            return ctx
                .immediate(ValueBits::UNDEFINED)
                .ok_or_else(|| ctx.exception(Failure::Execution));
        } else {
            result
        };
        if OpaqueJSContext::issued_number(id, answer.addr()).is_none()
            && ctx.decode(answer.addr()).is_none()
        {
            return Err(ctx.exception(Failure::Unsupported));
        }
        if thrown.is_null() {
            Ok(answer.addr())
        } else {
            Err(answer.addr())
        }
    })())
}

/// Reentry must leave the outer callback's private handle span intact.
/// Most calls fit on the stack. The owning frame pins the referenced values.
#[derive(Default)]
struct CallbackArguments {
    inline: [JSValueRef; 4],
    spill: Vec<JSValueRef>,
}

impl CallbackArguments {
    fn copy(&mut self, input: &[JSValueRef]) -> Result<&mut [JSValueRef], Failure> {
        if let Some(out) = self.inline.get_mut(..input.len()) {
            out.copy_from_slice(input);
            return Ok(out);
        }
        self.spill.clear();
        self.spill
            .try_reserve_exact(input.len())
            .map_err(|_| Failure::Execution)?;
        self.spill.extend_from_slice(input);
        Ok(&mut self.spill)
    }
}

/// Dispatch a C callback or a live script function. Non-callable and unknown receivers return null
/// without touching the exception slot. Missing this selects the calling
/// context's global, even when the function belongs to a peer context.
///
/// # Safety
/// Keep the calling context and input handles live through this call. For a
/// positive count a non-null arguments pointer must address that many aligned,
/// initialized, readable JSValueRefs until copied. A non-null exception slot
/// must be aligned and exclusively writable for one JSValueRef. The callback
/// contract of [JSObjectMakeFunctionWithCallback] must still hold.
// SAFETY: Unique JSObjectRef.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectCallAsFunction(
    ctx: JSContextRef,
    function: JSObjectRef,
    this_object: JSObjectRef,
    count: usize,
    arguments: *const JSValueRef,
    exception: *mut JSValueRef,
) -> JSValueRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null();
    };
    let call = || {
        if count > MAX_PROPERTIES || (count != 0 && arguments.is_null()) {
            return Err(Failure::Unsupported);
        }
        let mut storage = CallbackArguments::default();
        let args = if count == 0 {
            storage.copy(&[])?
        } else {
            // SAFETY: The validated count bounds the slice. The caller
            // supplies a readable range. End this borrow before re-entry.
            storage.copy(unsafe { std::slice::from_raw_parts(arguments, count) })?
        };
        let Some(target) =
            ctx.resolve_and_prepare_call(function.addr(), this_object.addr(), args)?
        else {
            return Ok(ptr::null());
        };
        let this_object = if this_object.is_null() {
            ptr::without_provenance_mut(ctx.global_object().ok_or(Failure::Execution)?)
        } else {
            this_object
        };
        let mut thrown: JSValueRef = ptr::null();
        let Some(target) = target else {
            let ids = if args.len() <= 4 {
                let mut buf = [0usize; 4];
                for (slot, arg) in buf.iter_mut().zip(args.iter()) {
                    *slot = arg.addr();
                }
                crate::embedding::context::dispatch::SmallIds::Inline(buf, args.len() as u8)
            } else {
                crate::embedding::context::dispatch::SmallIds::Heap(
                    args.iter().map(|arg| arg.addr()).collect(),
                )
            };
            return match ctx.call_script(
                function.addr(),
                this_object.addr(),
                ids,
                !exception.is_null(),
            )? {
                Evaluated::Normal(id) => Ok(value_ref(Some(id))),
                Evaluated::Thrown(id) => {
                    // SAFETY: A throw is exported only for a writable slot.
                    unsafe { exception.write(value_ref(Some(id))) };
                    Ok(ptr::null())
                }
                Evaluated::Discarded => Ok(ptr::null()),
            };
        };
        let result = match target {
            Target::Prototype => ptr::null(),
            Target::ToString => {
                let frame = CallFrame::enter(function)?;
                if let Some(source) = ctx.function_source(this_object.addr())? {
                    value_ref(Some(ctx.allocate(source).ok_or(Failure::Execution)?))
                } else {
                    let owner = OpaqueJSContext::lookup(frame.0).ok_or(Failure::Execution)?;
                    thrown = value_ref(Some(owner.make_type_error("Type error")?));
                    ptr::null()
                }
            }
            Target::Callback(None) => return Err(Failure::Unsupported),
            Target::Class(hook) => {
                let _frame = CallFrame::enter(function)?;
                class_hook(
                    &ctx,
                    hook,
                    function.addr(),
                    this_object.addr(),
                    args,
                    &mut thrown,
                )
            }
            Target::Callback(Some(callback)) => {
                let frame = CallFrame::enter(function)?;
                // SAFETY: The creator guarantees a live C function. The frame
                // owns a context reference and pins the entire group heap.
                // The copied arguments and initialized, private exception
                // slot remain live throughout this synchronous call.
                unsafe {
                    callback(
                        ptr::without_provenance(frame.0),
                        function,
                        this_object,
                        args.len(),
                        args.as_ptr(),
                        &mut thrown,
                    )
                }
            }
        };
        // A throw wins even if the callback also returned a value. Never
        // expose a foreign or unissued token from either output channel.
        if !thrown.is_null() {
            ctx.decode(thrown.addr()).ok_or(Failure::Unsupported)?;
            if !exception.is_null() {
                // SAFETY: The caller provided an exclusive writable slot.
                unsafe { exception.write(thrown) };
            }
            Ok(ptr::null())
        } else if result.is_null() {
            Ok(value_ref(Some(
                ctx.immediate(ValueBits::UNDEFINED)
                    .ok_or(Failure::Execution)?,
            )))
        } else {
            ctx.decode(result.addr()).ok_or(Failure::Unsupported)?;
            Ok(result)
        }
    };
    // SAFETY: Only local validation failures need a fallback exception.
    // The caller supplies an exclusive writable slot or null.
    unsafe { finish(&ctx, exception, call()) }.unwrap_or(ptr::null())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{JSContextGetGlobalObject, JSObjectGetGlobalContext, JSValueIsObject};
    use std::sync::{Arc, Barrier, LazyLock};

    #[test]
    fn recursive_throw_unwinds_the_frames_and_allows_a_fresh_call() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn recurse(
            ctx: JSContextRef,
            function: JSObjectRef,
            this_object: JSObjectRef,
            _: usize,
            _: *const JSValueRef,
            exception: *mut JSValueRef,
        ) -> JSValueRef {
            // Stop independently of the engine guard, even on regression.
            if CALLS.fetch_add(1, Ordering::Relaxed) >= MAX_CALLBACK_DEPTH {
                return this_object;
            }
            // SAFETY: The current frame pins all inputs. Forward its private
            // slot to propagate the nested throw without aliasing any array.
            unsafe { JSObjectCallAsFunction(ctx, function, this_object, 0, ptr::null(), exception) }
        }

        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let function = ctx.make_function(None, Some(recurse)).unwrap();
        let invoke = |slot: &mut JSValueRef| {
            // SAFETY: A live context, zero arguments and an exclusive slot.
            unsafe {
                JSObjectCallAsFunction(
                    ptr::without_provenance(id),
                    ptr::without_provenance_mut(function),
                    ptr::null_mut(),
                    0,
                    ptr::null(),
                    slot,
                )
            }
        };
        let mut exception = ptr::null();
        assert!(invoke(&mut exception).is_null());
        assert!(!exception.is_null());
        assert_eq!(CALLS.load(Ordering::Relaxed), MAX_CALLBACK_DEPTH);
        assert_eq!(DEPTH.get(), 0);
        exception = ptr::null();
        assert_eq!(invoke(&mut exception).addr(), ctx.global_object().unwrap());
        assert!(exception.is_null());
        OpaqueJSContext::release(id);
        assert!(OpaqueJSContext::lookup(id).is_none());
    }

    #[test]
    fn concurrent_calls_borrow_the_retired_creator_and_release_the_group() {
        static RENDEZVOUS: LazyLock<Barrier> = LazyLock::new(|| Barrier::new(2));
        extern "C" fn rendezvous(
            ctx: JSContextRef,
            function: JSObjectRef,
            this_object: JSObjectRef,
            _: usize,
            _: *const JSValueRef,
            _: *mut JSValueRef,
        ) -> JSValueRef {
            // Both threads must enter without a shared lock, and both
            // must be able to re-enter the same group before returning.
            RENDEZVOUS.wait();
            let origin = JSContextGetGlobalObject(ctx);
            if JSObjectGetGlobalContext(function).cast_const() != ctx
                || !JSValueIsObject(ctx, this_object)
                || origin == this_object
            {
                return ptr::null();
            }
            origin
        }

        let creator = OpaqueJSContext::create().unwrap();
        let group = OpaqueJSContext::group(creator).unwrap();
        let peer = OpaqueJSContext::create_in_group(group).unwrap();
        let ctx = OpaqueJSContext::lookup(creator).unwrap();
        let weak = Arc::downgrade(&ctx);
        let origin = ctx.global_object().unwrap();
        let function = ctx.make_function(None, Some(rendezvous)).unwrap();
        assert_eq!(ctx.protect(function, true), Some(1));
        drop(ctx);
        OpaqueJSContext::release(creator);
        assert!(OpaqueJSContext::lookup(creator).is_none());

        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    let mut exception = ptr::null();
                    // SAFETY: Peer and protected function live through join.
                    // The zero-argument call has a private, writable slot.
                    let result = unsafe {
                        JSObjectCallAsFunction(
                            ptr::without_provenance(peer),
                            ptr::without_provenance_mut(function),
                            ptr::null_mut(),
                            0,
                            ptr::null(),
                            &mut exception,
                        )
                    };
                    assert!(exception.is_null());
                    assert_eq!(result.addr(), origin);
                });
            }
        });
        let live = OpaqueJSContext::lookup(peer).unwrap();
        assert_eq!(live.protect(function, false), Some(0));
        drop(live);
        OpaqueJSContext::release(peer);
        assert!(weak.upgrade().is_none());
        let stale = ptr::without_provenance_mut(function);
        let fresh = OpaqueJSContext::create().unwrap();
        let caller = ptr::without_provenance(fresh);
        assert!(JSObjectGetGlobalContext(stale).is_null());
        assert!(!JSObjectIsFunction(caller, stale));
        // SAFETY: No argument or output storage. Retired opaque tokens
        // are checked by ID and must never reach the old callback.
        let result = unsafe {
            JSObjectCallAsFunction(
                caller,
                stale,
                ptr::null_mut(),
                0,
                ptr::null(),
                ptr::null_mut(),
            )
        };
        assert!(result.is_null());
        OpaqueJSContext::release(fresh);
    }
}

#[test]
fn callback_arguments_are_private_across_nested_calls() {
    let mut outer = CallbackArguments::default();
    let mut inner = CallbackArguments::default();
    let mut input = [ptr::without_provenance(1); 5];
    assert!(outer.copy(&[]).unwrap().is_empty());
    let args = outer.copy(&input[..4]).unwrap();
    input[0] = ptr::null();
    let nested = inner.copy(&input).unwrap();
    nested[1] = ptr::null();
    assert_eq!(args, &[ptr::without_provenance(1); 4]);
    assert!(!input[1].is_null());
    assert_eq!(outer.spill.capacity(), 0);
    assert_eq!(inner.spill.len(), 5);
}
