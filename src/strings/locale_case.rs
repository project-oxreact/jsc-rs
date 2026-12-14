// SPDX-License-Identifier: BSD-3-Clause
//! Locale-sensitive UTF-16 case conversion. The two ICU functions have
//! identical signatures in unicode/ustring.h. The shared loader resolves
//! versioned symbols and keeps the library open for the process lifetime.
#![allow(unsafe_code)]

use crate::date_zone::icu::{open_library, symbol};
use std::ffi::{CString, c_char};
use std::sync::OnceLock;

type Map = unsafe extern "C" fn(*mut u16, i32, *const u16, i32, *const c_char, *mut i32) -> i32;

fn functions() -> Option<&'static [Map; 2]> {
    static CASE_MAPS: OnceLock<Option<[Map; 2]>> = OnceLock::new();
    CASE_MAPS
        .get_or_init(|| {
            let (library, version) = open_library().ok()?;
            Some([
                symbol(library, "u_strToLower", version).ok()?,
                symbol(library, "u_strToUpper", version).ok()?,
            ])
        })
        .as_ref()
}

pub(crate) fn convert(
    input: &[u16],
    language: &str,
    upper: bool,
    limit: usize,
) -> Option<Vec<u16>> {
    if input.is_empty() {
        return Some(Vec::new());
    }
    let map = functions()?[usize::from(upper)];
    let locale = CString::new(language).ok()?;
    let length = i32::try_from(input.len()).ok()?;
    let mut output = vec![0; input.len()];
    for attempt in 0..2 {
        let mut status = 0;
        let capacity = i32::try_from(output.len()).ok()?;
        // SAFETY: The disjoint buffers are valid for the supplied unit counts,
        // the locale is NUL-terminated and status is a writable UErrorCode.
        // The returned length excludes the optional NUL terminator.
        let written = unsafe {
            map(
                output.as_mut_ptr(),
                capacity,
                input.as_ptr(),
                length,
                locale.as_ptr(),
                &mut status,
            )
        };
        let size = usize::try_from(written).ok()?;
        if status <= 0 && size <= output.len() {
            output.truncate(size);
            return Some(output);
        }
        if status != 15 || attempt != 0 || size <= output.len() || size > limit {
            return None;
        }
        // U_BUFFER_OVERFLOW_ERROR reports the exact expanded size.
        output.resize(size, 0);
    }
    None
}
