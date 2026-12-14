// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSTypedArray.{h,cpp} and
// JSValueRef.h. See src/embedding/NOTICE for the complete original terms.

use super::{
    Failure, JSContextRef, JSObjectRef, JSValueRef, OpaqueJSContext, objects::finish_construction,
};
use crate::buffers::ElementType;
use crate::embedding::context::typed::Typed;
use std::{ffi::c_void, ptr};

mod external;
pub use external::*;

/// JSValueRef.h discriminants. Accept raw C values without assuming the
/// caller supplied a valid Rust enum discriminant.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JSTypedArrayType(pub u32);

const KINDS: [Option<ElementType>; 13] = {
    use ElementType::*;
    [
        Some(Int8),
        Some(Int16),
        Some(Int32),
        Some(Uint8),
        Some(Uint8Clamped),
        Some(Uint16),
        Some(Uint32),
        Some(Float32),
        Some(Float64),
        None,
        None,
        Some(BigInt64),
        Some(BigUint64),
    ]
};

impl JSTypedArrayType {
    pub const ARRAY_BUFFER: Self = Self(9);
    pub const NONE: Self = Self(10);
}

// SAFETY: Unique JSValueRef.h export. No input pointers are dereferenced.
#[unsafe(no_mangle)]
pub extern "C" fn JSValueGetTypedArrayType(
    ctx: JSContextRef,
    value: JSValueRef,
    _exception: *mut JSValueRef,
) -> JSTypedArrayType {
    match OpaqueJSContext::lookup(ctx.addr()).and_then(|ctx| ctx.typed(value.addr())) {
        Some(Typed::Buffer(_)) => JSTypedArrayType::ARRAY_BUFFER,
        Some(Typed::View(v)) => KINDS
            .iter()
            .position(|kind| kind.is_some() && *kind == v.kind)
            .map_or(JSTypedArrayType::NONE, |i| JSTypedArrayType(i as u32)),
        None => JSTypedArrayType::NONE,
    }
}

macro_rules! constructor {
    ($name:ident, ($($arg:ident: $ty:ty),*), $create:expr) => {
        /// Create a fixed typed array. Buffer offsets are in bytes and lengths
        /// in elements. The ArrayBuffer and None tags return null without throwing.
        ///
        /// # Safety
        /// A non-null exception slot must be aligned and exclusively writable
        /// for one JSValueRef, disjoint from any input.
        // SAFETY: Each invocation defines one distinct JSTypedArray.h constructor.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(ctx: JSContextRef, kind: JSTypedArrayType,
            $($arg: $ty,)* exception: *mut JSValueRef) -> JSObjectRef {
            let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
                return ptr::null_mut();
            };
            let result = match KINDS.get(kind.0 as usize) {
                Some(Some(element)) => ($create)(&ctx, *element, $($arg),*),
                Some(None) => return ptr::null_mut(),
                None => Err(Failure::Unsupported),
            };
            // SAFETY: The caller provides an exclusive writable slot or null.
            unsafe { finish_construction(&ctx, exception, result) }
        }
    };
}

constructor!(JSObjectMakeTypedArray, (length: usize), OpaqueJSContext::make_typed);
constructor!(JSObjectMakeTypedArrayWithArrayBuffer, (buffer: JSObjectRef),
    |ctx: &OpaqueJSContext, kind, b: JSObjectRef| ctx.make_view(b.addr(), kind, None));
constructor!(JSObjectMakeTypedArrayWithArrayBufferAndOffset,
    (buffer: JSObjectRef, offset: usize, length: usize),
    |ctx: &OpaqueJSContext, kind, b: JSObjectRef, offset, length| ctx.make_view(b.addr(), kind, Some((offset, length))));

macro_rules! metadata {
    ($name:ident, $result:ty, $pattern:pat => $read:expr) => {
        // SAFETY: Each invocation defines one distinct JSTypedArray.h accessor.
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(
            ctx: JSContextRef,
            object: JSObjectRef,
            _exception: *mut JSValueRef,
        ) -> $result {
            match OpaqueJSContext::lookup(ctx.addr()).and_then(|ctx| ctx.typed(object.addr())) {
                Some($pattern) => $read,
                _ => Default::default(),
            }
        }
    };
}

metadata!(JSObjectGetTypedArrayLength, usize, Typed::View(v) => v.length);
metadata!(JSObjectGetTypedArrayByteLength, usize, Typed::View(v) => v.byte_length());
metadata!(JSObjectGetTypedArrayByteOffset, usize, Typed::View(v) => v.offset);
metadata!(JSObjectGetTypedArrayBuffer, JSObjectRef, Typed::View(v) => ptr::without_provenance_mut(v.buffer));
metadata!(JSObjectGetArrayBufferByteLength, usize, Typed::Buffer(b) => b.length());

/// Temporary buffer base, including for an offset view. Add byteOffset for
/// the view's first element. Reacquire after any JSC call. Keep the context
/// live, stay within the buffer, and exclude concurrent access and release.
// SAFETY: Unique JSTypedArray.h export. Does not dereference caller pointers.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectGetTypedArrayBytesPtr(
    ctx: JSContextRef,
    object: JSObjectRef,
    _exception: *mut JSValueRef,
) -> *mut c_void {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let Some(Typed::View(v)) = ctx.typed(object.addr()) else {
        return ptr::null_mut();
    };
    match ctx.typed(v.buffer) {
        Some(Typed::Buffer(b)) => b.base(),
        _ => ptr::null_mut(),
    }
}

/// Temporary base pointer with the same use and synchronization contract
/// as JSObjectGetTypedArrayBytesPtr. Empty buffers have no accessible bytes.
// SAFETY: Unique JSTypedArray.h export. Does not dereference caller pointers.
#[unsafe(no_mangle)]
pub extern "C" fn JSObjectGetArrayBufferBytesPtr(
    ctx: JSContextRef,
    object: JSObjectRef,
    _exception: *mut JSValueRef,
) -> *mut c_void {
    match OpaqueJSContext::lookup(ctx.addr()).and_then(|ctx| ctx.typed(object.addr())) {
        Some(Typed::Buffer(b)) => b.base(),
        _ => ptr::null_mut(),
    }
}
