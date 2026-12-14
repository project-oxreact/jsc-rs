// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! The `ucol_*` bindings. The library is opened and symbols are resolved by the
//! audited `date_zone` loader; nothing is linked at build time and a missing
//! symbol fails closed. Signatures and constants follow the public headers
//! `unicode/ucol.h` and `unicode/uenum.h`. The attribute choices follow WebKit
//! `runtime/IntlCollator.cpp` at 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! Every `unsafe` block states its contract. A `UCollator` is owned by one
//! [`Collator`], which is neither `Send` nor `Sync`, and is closed once on drop.
#![allow(unsafe_code)]

use super::{Attributes, CaseFirst, Sensitivity};
use crate::date_zone::icu::{open_library, symbol};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::NonNull;
use std::sync::OnceLock;

const ALTERNATE_HANDLING: c_int = 1;
const CASE_FIRST: c_int = 2;
const CASE_LEVEL: c_int = 3;
const NORMALIZATION_MODE: c_int = 4;
const STRENGTH: c_int = 5;
const NUMERIC_COLLATION: c_int = 7;
const PRIMARY: c_int = 0;
const SECONDARY: c_int = 1;
const TERTIARY: c_int = 2;
const OFF: c_int = 16;
const ON: c_int = 17;
const SHIFTED: c_int = 20;
const NON_IGNORABLE: c_int = 21;
const LOWER_FIRST: c_int = 24;
const UPPER_FIRST: c_int = 25;
/// More locales or collation keywords than any ICU ships.
const ENTRIES_MAX: i32 = 4096;

#[derive(Clone, Copy)]
struct Functions {
    open: unsafe extern "C" fn(*const c_char, *mut c_int) -> *mut c_void,
    close: unsafe extern "C" fn(*mut c_void),
    set: unsafe extern "C" fn(*mut c_void, c_int, c_int, *mut c_int),
    get: unsafe extern "C" fn(*const c_void, c_int, *mut c_int) -> c_int,
    compare: unsafe extern "C" fn(*const c_void, *const u16, i32, *const u16, i32) -> c_int,
    count: unsafe extern "C" fn() -> i32,
    available: unsafe extern "C" fn(i32) -> *const c_char,
    keywords: unsafe extern "C" fn(*const c_char, *const c_char, i8, *mut c_int) -> *mut c_void,
    next: unsafe extern "C" fn(*mut c_void, *mut i32, *mut c_int) -> *const c_char,
    end: unsafe extern "C" fn(*mut c_void),
}

fn load() -> Result<Functions, String> {
    let (library, version) = open_library()?;
    Ok(Functions {
        open: symbol(library, "ucol_open", version)?,
        close: symbol(library, "ucol_close", version)?,
        set: symbol(library, "ucol_setAttribute", version)?,
        get: symbol(library, "ucol_getAttribute", version)?,
        compare: symbol(library, "ucol_strcoll", version)?,
        count: symbol(library, "ucol_countAvailable", version)?,
        available: symbol(library, "ucol_getAvailable", version)?,
        keywords: symbol(library, "ucol_getKeywordValuesForLocale", version)?,
        next: symbol(library, "uenum_next", version)?,
        end: symbol(library, "uenum_close", version)?,
    })
}

fn functions() -> Option<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    FUNCTIONS.get_or_init(|| load().ok()).as_ref()
}

#[derive(Debug)]
pub(crate) struct Collator(NonNull<c_void>);

impl Collator {
    /// Opens `locale`, which may carry a `-u-co-` keyword, and applies `attributes`.
    pub(crate) fn open(locale: &str, attributes: Attributes) -> Option<Self> {
        let icu = functions()?;
        let locale = CString::new(locale).ok()?;
        let mut status = 0;
        // SAFETY: `locale` is NUL-terminated and `status` is a writable UErrorCode.
        let raw = unsafe { (icu.open)(locale.as_ptr(), &mut status) };
        // Own the handle before testing the status, so no path leaks it.
        let collator = Self(NonNull::new(raw)?);
        if status > 0 {
            return None;
        }
        let (strength, case_level) = match attributes.sensitivity {
            Sensitivity::Base => (PRIMARY, OFF),
            Sensitivity::Accent => (SECONDARY, OFF),
            Sensitivity::Case => (PRIMARY, ON),
            Sensitivity::Variant => (TERTIARY, OFF),
        };
        let case_first = match attributes.case_first {
            CaseFirst::False => OFF,
            CaseFirst::Lower => LOWER_FIRST,
            CaseFirst::Upper => UPPER_FIRST,
        };
        let numeric = if attributes.numeric { ON } else { OFF };
        let alternate = attributes.ignore_punctuation.map(|ignore| {
            (
                ALTERNATE_HANDLING,
                if ignore { SHIFTED } else { NON_IGNORABLE },
            )
        });
        for (attribute, value) in [
            (STRENGTH, strength),
            (CASE_LEVEL, case_level),
            (CASE_FIRST, case_first),
            (NUMERIC_COLLATION, numeric),
            // Canonically equivalent strings must compare equal.
            (NORMALIZATION_MODE, ON),
        ]
        .into_iter()
        .chain(alternate)
        {
            // SAFETY: the handle is live and exclusively owned; both values are
            // enumerators of `UColAttribute` and `UColAttributeValue`.
            unsafe { (icu.set)(collator.0.as_ptr(), attribute, value, &mut status) };
        }
        (status <= 0).then_some(collator)
    }

    pub(crate) fn ignores_punctuation(&self) -> bool {
        let Some(icu) = functions() else { return false };
        let mut status = 0;
        // SAFETY: the handle is live and `status` is writable.
        let value = unsafe { (icu.get)(self.0.as_ptr(), ALTERNATE_HANDLING, &mut status) };
        status <= 0 && value == SHIFTED
    }

    /// -1, 0 or 1; `None` when a string is too long for ICU.
    pub(crate) fn compare(&self, x: &[u16], y: &[u16]) -> Option<i32> {
        let icu = functions()?;
        let (x_len, y_len) = (i32::try_from(x.len()).ok()?, i32::try_from(y.len()).ok()?);
        // SAFETY: the handle is live; each pointer covers exactly the length passed.
        Some(unsafe { (icu.compare)(self.0.as_ptr(), x.as_ptr(), x_len, y.as_ptr(), y_len) })
    }
}

impl Drop for Collator {
    fn drop(&mut self) {
        if let Some(icu) = functions() {
            // SAFETY: the handle came from `ucol_open` and is closed only here.
            unsafe { (icu.close)(self.0.as_ptr()) };
        }
    }
}

/// ICU's collation locales as language tags, with `zh-Hant-TW` also offered as
/// `zh-TW`, as `intlCollatorAvailableLocales` does.
pub(crate) fn available_locales() -> &'static [String] {
    static LOCALES: OnceLock<Vec<String>> = OnceLock::new();
    LOCALES.get_or_init(|| {
        let Some(icu) = functions() else {
            return Vec::new();
        };
        let mut locales = Vec::new();
        // SAFETY: no arguments.
        let count = unsafe { (icu.count)() };
        for index in 0..count.min(ENTRIES_MAX) {
            // SAFETY: `index` is below the reported count.
            let name = unsafe { (icu.available)(index) };
            if name.is_null() {
                continue;
            }
            // SAFETY: ICU returns a static NUL-terminated locale identifier.
            let tag = unsafe { CStr::from_ptr(name) }
                .to_string_lossy()
                .replace('_', "-");
            let parts: Vec<_> = tag.split('-').collect();
            if let [language, script, region] = parts[..]
                && script.len() == 4
                && region.len() <= 3
            {
                locales.push(format!("{language}-{region}"));
            }
            locales.push(tag);
        }
        locales.sort();
        locales.dedup();
        locales
    })
}

/// The BCP 47 collation types of `locale`, without `standard` and `search`.
pub(crate) fn collations(locale: &str) -> Vec<String> {
    let mut result = Vec::new();
    let (Some(icu), Ok(locale)) = (functions(), CString::new(locale)) else {
        return result;
    };
    let mut status = 0;
    // SAFETY: both strings are NUL-terminated and `status` is writable.
    let values = unsafe { (icu.keywords)(c"collation".as_ptr(), locale.as_ptr(), 0, &mut status) };
    if values.is_null() {
        return result;
    }
    for _ in 0..ENTRIES_MAX {
        let mut length = 0;
        // SAFETY: `values` is a live enumeration; both outputs are writable.
        let value = unsafe { (icu.next)(values, &mut length, &mut status) };
        if value.is_null() || status > 0 {
            break;
        }
        // SAFETY: ICU returns a NUL-terminated keyword, valid until the next call.
        let value = unsafe { CStr::from_ptr(value) }.to_string_lossy();
        result.push(match value.as_ref() {
            "standard" | "search" => continue,
            "dictionary" => "dict".to_owned(),
            "gb2312han" => "gb2312".to_owned(),
            "phonebook" => "phonebk".to_owned(),
            "traditional" => "trad".to_owned(),
            other => other.to_owned(),
        });
    }
    // SAFETY: `values` is live and closed exactly once.
    unsafe { (icu.end)(values) };
    result
}
