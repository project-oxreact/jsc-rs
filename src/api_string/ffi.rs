// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust contributions: BSD-3-Clause.
// Adapted from WebKit Source/JavaScriptCore/API/JSStringRef.h.
/*
 * Copyright (C) 2006 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

// Adapted from WebKit Source/JavaScriptCore/API/JSStringRef.cpp.
/*
 * Copyright (C) 2006, 2007 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

// Adapted from WebKit Source/JavaScriptCore/API/JSStringRefPrivate.h.
/*
 * Copyright (C) 2013 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

use super::{JSChar, JSStringRef, OpaqueJSString, Storage};
use std::ffi::{CStr, c_char};
use std::mem::MaybeUninit;
use std::sync::Arc;

// Only the unsafe no-copy constructor can supply this field. The allocation
// belongs to the caller, who guarantees shared read access for the entire
// life of the handle. No Drop, Clone, or conversion to an owning container.
// Keep pointer provenance and length together without inventing a 'static
// lifetime. The Arc owns only the descriptor in this case.
pub(super) struct Borrowed(*const [JSChar]);

// SAFETY: Moving the descriptor never moves or frees the caller's allocation.
// The constructor requires the buffer to remain readable across threads.
unsafe impl Send for Borrowed {}
// SAFETY: Every reference sees the same initialized, immutable code units.
// Readers hold live handles and the caller excludes all writes and teardown.
unsafe impl Sync for Borrowed {}

impl Borrowed {
    pub(super) fn as_slice(&self) -> &[JSChar] {
        // SAFETY: The sole constructor establishes alignment, extent, and
        // immutability for the life of the handle. The slice borrows self,
        // so a consumer keeping text beyond this borrow must copy it.
        unsafe { &*self.0 }
    }
}

fn into_handle(value: OpaqueJSString) -> JSStringRef {
    Arc::into_raw(Arc::new(value)).cast_mut()
}

/// # Safety
/// A non-null pointer must be readable and immutable through its first NUL
/// in a single allocation of at most `isize::MAX` bytes.
unsafe fn from_c_string(string: *const c_char) -> OpaqueJSString {
    let bytes = if string.is_null() {
        None
    } else {
        // SAFETY: The caller guarantees a readable, stable C string.
        Some(unsafe { CStr::from_ptr(string) }.to_bytes())
    };
    OpaqueJSString::from_utf8(bytes)
}

/// Copy exactly `num_chars` code units, preserving NULs and lone surrogates.
///
/// # Safety
/// For a nonzero count, `chars` must point to that many aligned, initialized
/// JSChars, readable and immutable in a single allocation during this call.
/// The byte length must fit in `isize`. A null pointer with zero count
/// creates a handle containing a null string.
// SAFETY: This is the sole definition of this JSStringRef.h symbol in the library.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringCreateWithCharacters(
    chars: *const JSChar,
    num_chars: usize,
) -> JSStringRef {
    let storage = if chars.is_null() {
        Storage::Null
    } else if num_chars == 0 {
        Storage::Owned(Box::default())
    } else {
        // SAFETY: The caller guarantees aligned, initialized units in one
        // allocation. We copy them before the input borrow ends.
        Storage::Owned(unsafe { std::slice::from_raw_parts(chars, num_chars) }.into())
    };
    into_handle(OpaqueJSString { storage })
}

/// Borrow exactly `num_chars` native-endian UTF-16 units. For nonempty
/// input JSStringGetCharactersPtr returns `chars` itself. An empty input,
/// including (NULL, 0), creates an empty string without retaining a pointer.
/// Release each create or retain with JSStringRelease. The caller always
/// owns the buffer. A null nonempty input or length above StringImpl's
/// i32::MAX code unit limit is rejected with a null handle.
///
/// # Safety
/// For a nonempty accepted input, `chars` must be aligned and point to
/// `num_chars` initialized JSChars within one live allocation. The byte
/// extent must fit in `isize` without wrapping the address space.
/// No terminator is required. Keep that range at the same
/// address, immutable and readable by all threads using the handle through
/// the final release. This excludes mutable aliases, reallocation, and
/// overlapping output buffers. Synchronize release with readers, including
/// reads via JSStringGetCharactersPtr. Every retain prolongs this obligation.
// SAFETY: The exported name and C signature match JSStringRefPrivate.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringCreateWithCharactersNoCopy(
    chars: *const JSChar,
    num_chars: usize,
) -> JSStringRef {
    let storage = if num_chars == 0 {
        Storage::Owned(Box::default())
    } else if chars.is_null() || num_chars > i32::MAX as usize {
        return std::ptr::null_mut();
    } else {
        // The length bound also keeps the byte extent below isize::MAX
        // on Linux x86-64. The caller guarantees the remaining invariants.
        Storage::Borrowed(Borrowed(std::ptr::slice_from_raw_parts(chars, num_chars)))
    };
    into_handle(OpaqueJSString { storage })
}

/// Copy a NUL-terminated UTF-8 string. Null or malformed input creates a
/// live handle containing a null string.
///
/// # Safety
/// Non-null input must be readable and immutable through the first NUL in
/// one allocation, with the total byte count fitting in `isize`.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringCreateWithUTF8CString(string: *const c_char) -> JSStringRef {
    // SAFETY: The input satisfies the C string contract above.
    into_handle(unsafe { from_c_string(string) })
}

/// Acquire another reference to the same handle.
///
/// # Safety
/// The caller must keep a reference from this library alive for this call.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringRetain(string: JSStringRef) -> JSStringRef {
    if !string.is_null() {
        // SAFETY: into_handle used Arc::into_raw and the caller holds a live reference.
        unsafe { Arc::increment_strong_count(string) };
    }
    string
}

/// Consume one reference. The final release frees owned storage and leaves
/// any no-copy buffer entirely under the caller's control.
///
/// # Safety
/// The caller must own a reference created or retained by this library.
/// No borrowed pointers may remain in use after the last release.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringRelease(string: JSStringRef) {
    if !string.is_null() {
        // SAFETY: The caller transfers one strong count for this Arc::into_raw pointer.
        unsafe { Arc::decrement_strong_count(string) };
    }
}

/// Return the number of UTF-16 code units, or zero for a null handle.
///
/// # Safety
/// Non-null handles must be live references from this library throughout the call.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringGetLength(string: JSStringRef) -> usize {
    // SAFETY: A non-null handle points to a live, immutable OpaqueJSString.
    unsafe { string.as_ref() }.map_or(0, OpaqueJSString::len)
}

/// Borrow the UTF-16 backing store. A null handle or null string yields null.
///
/// # Safety
/// Non-null handles must come from this library. Keep a reference alive
/// while using the result. Only the reported length is readable, with no
/// implied terminator. Never write through or free this pointer.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringGetCharactersPtr(string: JSStringRef) -> *const JSChar {
    // SAFETY: The caller keeps the immutable allocation alive for the borrow.
    let units = unsafe { string.as_ref() }.and_then(OpaqueJSString::nullable_units);
    match units {
        None => std::ptr::null(),
        // Provide a real address even for a zero-length C buffer.
        Some([]) => &0,
        Some(units) => units.as_ptr(),
    }
}

/// Return the maximum UTF-8 buffer size, including the terminating byte.
///
/// # Safety
/// The caller must keep a reference from this library alive for this call.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringGetMaximumUTF8CStringSize(string: JSStringRef) -> usize {
    // SAFETY: A non-null handle points to a live, immutable OpaqueJSString.
    unsafe { string.as_ref() }.map_or(0, OpaqueJSString::maximum_utf8_size)
}

/// Write the longest complete UTF-8 prefix that fits, stopping at the first
/// unpaired surrogate. Return the byte count including the final NUL, or
/// zero for a null handle, null destination or zero capacity.
///
/// # Safety
/// Non-null handles must be live references from this library. A non-null
/// destination of nonzero size must be exclusively writable for `buffer_size`
/// bytes in a single allocation, disjoint from the string. The size must fit
/// in `isize`. The buffer need not be initialized.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringGetUTF8CString(
    string: JSStringRef,
    buffer: *mut c_char,
    buffer_size: usize,
) -> usize {
    if buffer.is_null() || buffer_size == 0 {
        return 0;
    }
    // SAFETY: Non-null handles are kept alive by the caller.
    let Some(string) = (unsafe { string.as_ref() }) else {
        return 0;
    };
    // SAFETY: The caller grants exclusive access to this many bytes.
    // MaybeUninit permits an uninitialized C destination.
    let output =
        unsafe { std::slice::from_raw_parts_mut(buffer.cast::<MaybeUninit<u8>>(), buffer_size) };
    string.write_utf8(output)
}

/// Compare exact UTF-16 contents. Null handles compare equal to each other.
///
/// # Safety
/// Each non-null handle must be a live reference from this library during the call.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringIsEqual(a: JSStringRef, b: JSStringRef) -> bool {
    if a == b {
        return true;
    }
    // SAFETY: Both handles are null or point to live immutable allocations.
    unsafe { a.as_ref() == b.as_ref() }
}

/// Compare a handle with a UTF-8 C string using the constructor's semantics.
///
/// # Safety
/// A non-null handle must be a live reference from this library. A non-null
/// C string must be readable and immutable through its first NUL in a single
/// allocation, with the byte count fitting in `isize`.
// SAFETY: The exported name and C signature match JSStringRef.h.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn JSStringIsEqualToUTF8CString(a: JSStringRef, b: *const c_char) -> bool {
    // SAFETY: The caller keeps the handle alive and supplies a valid C string or null.
    unsafe { a.as_ref() == Some(&from_c_string(b)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_views_borrow_exact_ranges_and_compare_by_content() {
        let input = [0x03bb, 0, 0xd800, 0x03bb, 0, 0xd800, 0x03bb, 0, 0xd801];
        // SAFETY: Each range is within the aligned, initialized array above.
        // It is immutable until all reads finish and every create and retain
        // has been released. No pointer escapes the test.
        unsafe {
            let first = JSStringCreateWithCharactersNoCopy(input.as_ptr(), 3);
            let same = JSStringCreateWithCharactersNoCopy(input[3..].as_ptr(), 3);
            let other = JSStringCreateWithCharactersNoCopy(input[6..].as_ptr(), 3);
            assert!(!first.is_null() && !same.is_null() && !other.is_null());
            let held = JSStringRetain(first);
            JSStringRelease(first);
            assert_eq!((*held).units().as_ptr(), input.as_ptr());
            assert_eq!(JSStringGetCharactersPtr(same), input[3..].as_ptr());
            assert!(JSStringIsEqual(held, same));
            assert!(!JSStringIsEqual(held, other));
            JSStringRelease(other);
            JSStringRelease(same);
            JSStringRelease(held);
        }
    }

    #[test]
    fn empty_views_do_not_borrow_or_become_null_strings() {
        // SAFETY: Neither constructor reads an input pointer at length zero.
        // Only live handles are inspected and each is released once.
        unsafe {
            let empty = JSStringCreateWithCharactersNoCopy(std::ptr::null(), 0);
            let null_string = JSStringCreateWithCharacters(std::ptr::null(), 0);
            assert!(!empty.is_null() && !null_string.is_null());
            assert_eq!((*empty).nullable_units(), Some(&[][..]));
            assert!(!JSStringGetCharactersPtr(empty).is_null());
            assert!(!JSStringIsEqual(empty, null_string));
            JSStringRelease(null_string);
            JSStringRelease(empty);
        }
    }
}
