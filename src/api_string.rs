// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust contributions: BSD-3-Clause.
// Adapted from WebKit Source/JavaScriptCore/API/OpaqueJSString.h.
/*
 * Copyright (C) 2008 Apple Inc. All rights reserved.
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

// Adapted from WebKit Source/JavaScriptCore/API/OpaqueJSString.cpp.
/*
 * Copyright (C) 2008-2019 Apple Inc. All rights reserved.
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

// UTF-8 conversion semantics from WebKit Source/WTF/wtf/unicode/UTF8Conversion.cpp.
/*
 * Copyright (C) 2007-2024 Apple Inc. All rights reserved.
 * Copyright (C) 2010 Patrick Gansterer <paroga@paroga.com>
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

//! The public JSStringRef C API and private no-copy constructor for Linux x86-64.
//!
//! Handles belong to this implementation. Never exchange them with another
//! JavaScriptCore library. Each create or retain owns one reference. Keep a
//! reference alive during every read, including reads through a borrowed
//! character pointer. Independent references may be used on different threads.
//!
//! A no-copy handle borrows its nonempty input. Its owner must keep the
//! allocation fixed, immutable and readable on all participating threads
//! until the last reference and outstanding read are gone. Retaining the
//! handle does not acquire the allocation. Rust consumers that keep text
//! (including JS values, context names, property keys and scripts) copy
//! code units during the call. Native JSC may share the input with derived
//! strings, so portable C callers should keep it live for those uses too.

use std::mem::MaybeUninit;

#[allow(unsafe_code)]
mod ffi;
pub use ffi::*;

/// One native-endian UTF-16 code unit.
pub type JSChar = u16;

/// An opaque C handle. Only the exported functions may interpret the pointer.
pub type JSStringRef = *mut OpaqueJSString;

/// Immutable backing storage shared by all retains of a handle.
pub struct OpaqueJSString {
    storage: Storage,
}

enum Storage {
    // A null WTF string (e.g. rejected UTF-8) differs from both an empty
    // string and a null JSStringRef.
    Null,
    Owned(Box<[JSChar]>),
    Borrowed(ffi::Borrowed),
}

impl PartialEq for OpaqueJSString {
    fn eq(&self, other: &Self) -> bool {
        self.nullable_units() == other.nullable_units()
    }
}

impl Eq for OpaqueJSString {}

impl OpaqueJSString {
    fn from_utf8(bytes: Option<&[u8]>) -> Self {
        let storage = bytes
            .and_then(|bytes| str::from_utf8(bytes).ok())
            .map_or(Storage::Null, |text| {
                Storage::Owned(text.encode_utf16().collect())
            });
        Self { storage }
    }

    pub(crate) fn units(&self) -> &[JSChar] {
        self.nullable_units().unwrap_or_default()
    }

    pub(crate) fn nullable_units(&self) -> Option<&[JSChar]> {
        match &self.storage {
            Storage::Null => None,
            Storage::Owned(units) => Some(units),
            Storage::Borrowed(units) => Some(units.as_slice()),
        }
    }

    fn len(&self) -> usize {
        self.units().len()
    }

    fn maximum_utf8_size(&self) -> usize {
        // OpaqueJSString::length returns C unsigned. The arithmetic takes
        // place at that width before the result is widened to size_t.
        (self.len() as u32).wrapping_mul(3).wrapping_add(1) as usize
    }

    fn write_utf8(&self, output: &mut [MaybeUninit<u8>]) -> usize {
        if output.is_empty() {
            return 0;
        }
        let mut written = 0;
        for ch in char::decode_utf16(self.units().iter().copied()).map_while(Result::ok) {
            // Keep space for the trailing NUL and never split a code point.
            if ch.len_utf8() >= output.len() - written {
                break;
            }
            let mut bytes = [0; 4];
            let encoded = ch.encode_utf8(&mut bytes).as_bytes();
            output[written..written + encoded.len()].write_copy_of_slice(encoded);
            written += encoded.len();
        }
        output[written].write(0);
        written + 1
    }
}

#[cfg(test)]
mod tests;
