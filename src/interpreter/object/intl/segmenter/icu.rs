// SPDX-License-Identifier: BSD-3-Clause
//! Narrow bindings to unicode/ubrk.h. Each cursor owns its input until close.
#![allow(unsafe_code, reason = "ICU break iteration requires the system C ABI")]
use crate::date_zone::icu::{open_library, symbol};
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::NonNull;
use std::sync::{Arc, OnceLock};

type Ptr = *mut c_void;
// SAFETY: ubrk_next, ubrk_previous and ubrk_getRuleStatus take a live iterator.
type Step = unsafe extern "C" fn(Ptr) -> i32;
struct Api {
    // SAFETY: ubrk_open borrows the supplied UTF-16 slice until the iterator closes.
    open: unsafe extern "C" fn(i32, *const c_char, *const u16, i32, *mut i32) -> Ptr,
    // SAFETY: ubrk_close consumes exactly one non-null owned iterator.
    close: unsafe extern "C" fn(Ptr),
    next: Step,
    previous: Step,
    // SAFETY: ubrk_following takes a live iterator and an int32_t code-unit offset.
    following: unsafe extern "C" fn(Ptr, i32) -> i32,
    status: Step,
    locales: Vec<String>,
}

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| Api::load().ok()).as_ref()
}

impl Api {
    fn load() -> Result<Self, String> {
        let (lib, version) = open_library()?;
        // SAFETY: ubrk_countAvailable has no arguments and returns a signed 32-bit count.
        let count: unsafe extern "C" fn() -> i32 = symbol(lib, "ubrk_countAvailable", version)?;
        // SAFETY: ubrk_getAvailable accepts indices below count and returns static data.
        let available: unsafe extern "C" fn(i32) -> *const c_char =
            symbol(lib, "ubrk_getAvailable", version)?;
        let mut locales = Vec::new();
        // SAFETY: The versioned ICU count function takes no arguments and returns int32_t.
        let count = unsafe { count() };
        for i in 0..count {
            // SAFETY: i is in the range reported by this ICU library.
            let ptr = unsafe { available(i) };
            if ptr.is_null() {
                continue;
            }
            // SAFETY: ICU owns this non-null, immutable, NUL-terminated locale ID.
            let id = unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .replace('_', "-");
            if let Some(tag) = crate::intl::canonicalize_language_tag(&id) {
                let mut parts = tag.split('-');
                if let (Some(lang), Some(script), Some(region)) =
                    (parts.next(), parts.next(), parts.next())
                    && script.len() == 4
                    && matches!(region.len(), 2 | 3)
                {
                    locales.push(format!("{lang}-{region}"));
                }
                locales.push(tag);
            }
        }
        locales.sort_unstable();
        locales.dedup();
        Ok(Self {
            open: symbol(lib, "ubrk_open", version)?,
            close: symbol(lib, "ubrk_close", version)?,
            next: symbol(lib, "ubrk_next", version)?,
            previous: symbol(lib, "ubrk_previous", version)?,
            following: symbol(lib, "ubrk_following", version)?,
            status: symbol(lib, "ubrk_getRuleStatus", version)?,
            locales,
        })
    }
}

pub(super) fn locales() -> Option<&'static [String]> {
    Some(&api()?.locales)
}

pub(super) struct Cursor {
    api: &'static Api,
    handle: NonNull<c_void>,
    input: Arc<[u16]>,
    position: i32,
}

impl Drop for Cursor {
    fn drop(&mut self) {
        // SAFETY: This handle came from ubrk_open and has one owner. Its input still lives.
        unsafe { (self.api.close)(self.handle.as_ptr()) }
    }
}

pub(super) struct Span {
    pub start: usize,
    pub end: usize,
    pub word: bool,
}

impl Cursor {
    pub fn new(locale: &str, kind: i32, input: Arc<[u16]>) -> Option<Self> {
        let api = api()?;
        let locale = CString::new(locale).ok()?;
        let len = i32::try_from(input.len()).ok()?;
        let mut status = 0;
        // SAFETY: The locale is NUL-terminated, status is writable, and the Arc
        // pins exactly len UTF-16 code units through the closing call in Drop.
        let raw = unsafe { (api.open)(kind, locale.as_ptr(), input.as_ptr(), len, &mut status) };
        let cursor = Self {
            api,
            handle: NonNull::new(raw)?,
            input,
            position: 0,
        };
        (status <= 0).then_some(cursor)
    }

    pub fn input(&self) -> &Arc<[u16]> {
        &self.input
    }

    pub fn containing(&mut self, index: f64) -> Option<Span> {
        let index = if index.is_nan() { 0. } else { index.trunc() };
        if index < 0. || index >= self.input.len() as f64 {
            return None;
        }
        let ptr = self.handle.as_ptr();
        // SAFETY: Exclusive access to an open cursor, with an in-range UTF-16 index.
        // Step back to the beginning and restore the end to read its word status.
        unsafe {
            if (self.api.following)(ptr, index as i32) < 0 {
                return None;
            }
            self.position = (self.api.previous)(ptr);
        }
        self.advance()
    }

    pub fn advance(&mut self) -> Option<Span> {
        let start = usize::try_from(self.position).ok()?;
        if start >= self.input.len() {
            return None;
        }
        let ptr = self.handle.as_ptr();
        // SAFETY: The handle is live, the input remains pinned, and only this
        // mutable cursor can advance the iterator or inspect its rule status.
        let (end, status) = unsafe { ((self.api.next)(ptr), (self.api.status)(ptr)) };
        self.position = end;
        let end = usize::try_from(end).ok()?;
        // ICU reserves [UBRK_WORD_NONE, UBRK_WORD_NONE_LIMIT) for non-words.
        (end > start && end <= self.input.len()).then_some(Span {
            start,
            end,
            word: !(0..100).contains(&status),
        })
    }
}
