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

use super::{JSChar, JSStringRef, OpaqueJSString};
use std::ffi::{CStr, c_char};
use std::mem::MaybeUninit;
use std::sync::Arc;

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
    let units = if chars.is_null() {
        None
    } else if num_chars == 0 {
        Some(Box::default())
    } else {
        // SAFETY: The caller guarantees aligned, initialized units in one
        // allocation. We copy them before the input borrow ends.
        Some(unsafe { std::slice::from_raw_parts(chars, num_chars) }.into())
    };
    into_handle(OpaqueJSString { units })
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

/// Consume one owned reference, freeing the backing store on final release.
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
    let units = unsafe { string.as_ref() }.and_then(|s| s.units.as_deref());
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
