// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSBase.h and
// JSTypedArray.{h,cpp}. See src/embedding/NOTICE for original terms.

use super::{
    JSContextRef, JSObjectRef, JSTypedArrayType, JSValueRef, KINDS, OpaqueJSContext, c_void,
    finish_construction, ptr,
};
use crate::embedding::Failure;
use std::sync::atomic::{AtomicPtr, Ordering};

pub type JSTypedArrayBytesDeallocator = Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>;

// One non-cloneable record per accepted constructor. AtomicPtr preserves
// provenance across threads without turning the addresses into integers.
// Only the unsafe constructors below can establish the byte lifetime and
// callback contract. Neither pointer grants a Rust reference to client data.
#[derive(Debug)]
pub(in crate::embedding) struct ExternalBytes {
    bytes: AtomicPtr<c_void>,
    length: usize,
    deallocator: JSTypedArrayBytesDeallocator,
    context: AtomicPtr<c_void>,
}

impl ExternalBytes {
    #[cfg(test)]
    pub(in crate::embedding) fn detached_for_test(
        callback: extern "C" fn(*mut c_void, *mut c_void),
        token: usize,
    ) -> Self {
        // No memory is borrowed and the safe callback accepts any token.
        Self {
            bytes: AtomicPtr::new(ptr::null_mut()),
            length: 0,
            deallocator: Some(callback),
            context: AtomicPtr::new(ptr::without_provenance_mut(token)),
        }
    }

    pub(in crate::embedding) fn base(&self) -> *mut c_void {
        self.bytes.load(Ordering::Relaxed)
    }

    pub(in crate::embedding) fn length(&self) -> usize {
        self.length
    }

    fn range(&self, offset: usize, size: usize) -> Result<*mut u8, Failure> {
        let base = self.base();
        if base.is_null() || offset > self.length || size > self.length - offset {
            return Err(Failure::Execution);
        }
        Ok(base.cast::<u8>().wrapping_add(offset))
    }

    // Requiring exclusive access to this record serializes even safe
    // internal callers. Never round a transfer up to the owned word size.
    pub(in crate::embedding) fn read(
        &mut self,
        offset: usize,
        out: &mut [u8],
    ) -> Result<(), Failure> {
        let src = self.range(offset, out.len())?;
        // SAFETY: The checked range is initialized and live until drop.
        // The caller excludes raw races. Only byte alignment is required.
        unsafe { ptr::copy(src, out.as_mut_ptr(), out.len()) };
        Ok(())
    }

    pub(in crate::embedding) fn write(
        &mut self,
        offset: usize,
        input: &[u8],
    ) -> Result<(), Failure> {
        let dst = self.range(offset, input.len())?;
        // SAFETY: As above, the range is writable and the source is a
        // separate encoded element. No reference points into the backing.
        unsafe { ptr::copy(input.as_ptr(), dst, input.len()) };
        Ok(())
    }
}

impl Drop for ExternalBytes {
    fn drop(&mut self) {
        if let Some(callback) = self.deallocator {
            // SAFETY: Constructor requires a callable, non-unwinding
            // function and live arguments on the last releasing thread.
            // Drop runs once, after failed staging or final backing release.
            unsafe { callback(*self.bytes.get_mut(), *self.context.get_mut()) };
        }
    }
}

/// Borrow the full byte range, including any trailing partial element in
/// the backing buffer. None and ArrayBuffer tags return null without
/// taking ownership. A throwing constructor invokes the callback even if
/// the exception slot is null.
///
/// # Safety
/// The storage, deallocator and exception slot must meet the requirements
/// of [JSObjectMakeArrayBufferWithBytesNoCopy].
// SAFETY: Unique JSTypedArray.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeTypedArrayWithBytesNoCopy(
    ctx: JSContextRef,
    kind: JSTypedArrayType,
    bytes: *mut c_void,
    length: usize,
    deallocator: JSTypedArrayBytesDeallocator,
    context: *mut c_void,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    if matches!(
        kind,
        JSTypedArrayType::NONE | JSTypedArrayType::ARRAY_BUFFER
    ) {
        return ptr::null_mut();
    }
    let storage = ExternalBytes {
        bytes: AtomicPtr::new(bytes),
        length,
        deallocator,
        context: AtomicPtr::new(context),
    };
    let result = match KINDS.get(kind.0 as usize) {
        Some(Some(element)) => ctx.make_external(storage, Some(*element)),
        _ => {
            drop(storage);
            Err(Failure::Unsupported)
        }
    };
    // SAFETY: The caller supplies an exclusive, disjoint slot or null.
    unsafe { finish_construction(&ctx, exception, result) }
}

/// Borrow caller storage without copying. A null base with zero length
/// creates a detached buffer. An invalid context transfers nothing.
///
/// # Safety
/// A non-null base must denote one stable, initialized, writable allocation
/// of at least length bytes. Exclude conflicting Rust references and
/// synchronize all raw accesses and overlapping registrations across groups
/// with API calls and teardown. Keep storage live through the last use,
/// including in-flight calls, until the callback or, without one, final
/// group teardown. The callback must accept the original pointer (including
/// null) and context, remain valid on any releasing thread, and never unwind.
/// On throwing failure it runs before return. A non-null exception slot must
/// be aligned and exclusively writable for one JSValueRef, disjoint from
/// storage and callback accesses.
// SAFETY: Unique JSTypedArray.h export with the pinned C signature.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSObjectMakeArrayBufferWithBytesNoCopy(
    ctx: JSContextRef,
    bytes: *mut c_void,
    length: usize,
    deallocator: JSTypedArrayBytesDeallocator,
    context: *mut c_void,
    exception: *mut JSValueRef,
) -> JSObjectRef {
    let Some(ctx) = OpaqueJSContext::lookup(ctx.addr()) else {
        return ptr::null_mut();
    };
    let storage = ExternalBytes {
        bytes: AtomicPtr::new(bytes),
        length,
        deallocator,
        context: AtomicPtr::new(context),
    };
    let result = ctx.make_external(storage, None);
    // SAFETY: The caller supplies an exclusive, disjoint slot or null.
    unsafe { finish_construction(&ctx, exception, result) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding::{
        JSContextGroupCreate, JSContextGroupRelease, JSObjectGetGlobalContext, ValueBits,
    };
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn unaligned_access_and_last_in_flight_release() {
        #[repr(C, align(8))]
        struct Allocation([u8; 10]);
        static RELEASES: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn dispose(bytes: *mut c_void, context: *mut c_void) {
            // SAFETY: The constructor received sole ownership of this Box.
            // All accesses to the interior byte range have ended.
            let data = unsafe { Box::from_raw(context.cast::<Allocation>()) };
            // Re-enter the group registry on the thread dropping the heap.
            let group = JSContextGroupCreate();
            JSContextGroupRelease(group);
            if bytes == context.cast::<u8>().wrapping_add(1).cast()
                && data.0[0] == 0xaa
                && data.0[9] == 0xaa
                && data.0[1..9] == 42.5f64.to_ne_bytes()
            {
                RELEASES.fetch_add(1, Ordering::Relaxed);
            }
        }

        let id = OpaqueJSContext::create().unwrap();
        let ctx = OpaqueJSContext::lookup(id).unwrap();
        let raw = Box::into_raw(Box::new(Allocation([0xaa; 10])));
        let base = raw.cast::<u8>().wrapping_add(1).cast();
        // SAFETY: Only the middle eight initialized bytes are exposed. The
        // allocation stays live until dispose receives the original Box pointer.
        let view = unsafe {
            JSObjectMakeTypedArrayWithBytesNoCopy(
                ptr::without_provenance(id),
                JSTypedArrayType(8),
                base,
                8,
                Some(dispose),
                raw.cast(),
                ptr::null_mut(),
            )
        };
        assert!(!view.is_null());
        let n = ctx
            .immediate(ValueBits::from_number_purified(42.5))
            .unwrap();
        ctx.set_property(view.addr(), &[48], n, 0).unwrap();
        assert_eq!(ctx.get_property(view.addr(), &[48]).unwrap(), n);
        OpaqueJSContext::release(id);
        assert!(JSObjectGetGlobalContext(view).is_null());
        assert_eq!(RELEASES.load(Ordering::Relaxed), 0);
        std::thread::spawn(move || drop(ctx)).join().unwrap();
        assert_eq!(RELEASES.load(Ordering::Relaxed), 1);
    }
}
