// SPDX-License-Identifier: BSD-3-Clause
//! The only `unsafe` code of the `date_zone` module: narrow bindings to the `ucal_*` C API of
//! the system ICU, loaded at run time.
//!
//! # Why `dlopen`
//!
//! The crate has no build script and no dependencies, and the two supported systems name and
//! ship ICU differently, so there is nothing a link line could name that stays correct across
//! them. On Linux the first use looks for `libicui18n.so.<N>` for the versions this code
//! supports, takes the newest it finds, and resolves the functions below with that version
//! suffix (`ucal_open_78`). On macOS it opens `/usr/lib/libicucore.dylib`, whose public `ucal_*`
//! names are unversioned, and reads the ICU major version from `u_getVersion`. Resolution is
//! fail closed: if the library or any single symbol is missing, the caller gets
//! [`ZoneError::IcuUnavailable`], never a crash or a partial binding.
//!
//! # What is audited here
//!
//! * Every `unsafe` block states the contract it relies on in a `SAFETY` comment. The two raw
//!   operations are `dlsym` and the transmute of its result to a function pointer; both live in
//!   [`symbol_named`], which checks the pointer size and is the only place the conversion is
//!   done. A `dlsym` result is never called without that check and a non-null test.
//! * The C function types are written out once, in [`Functions`], from the public header
//!   `unicode/ucal.h` (ICU 69 and later, where `ucal_getTimeZoneOffsetFromLocal` exists). Their
//!   signatures were checked against that header on both systems; the macOS `UBool*`
//!   out-parameter is `i8`, and `RTLD_NOW` is `2` in both `dlfcn.h` files. Enumerators are
//!   copied as numbers and checked against the header in the tests of the parent module through
//!   their observable results.
//! * A [`Calendar`] owns its `UCalendar*` and closes it on drop. It is neither `Send` nor
//!   `Sync`, as ICU allows no concurrent use of one calendar.
//! * The library handle is never closed, so the function pointers live for the whole process.
//! * Every buffer handed to ICU is a Rust slice whose length is passed with it; ICU reports a
//!   result longer than the buffer through its return value and a status, never by writing past
//!   the end, and the code checks the reported length against the buffer before using it. The
//!   four-byte array passed to `u_getVersion` is the `UVersionInfo` the function is declared to
//!   fill.
//! * Every loop is bounded by a named constant.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::ptr::NonNull;
use std::sync::OnceLock;

/// `UErrorCode`: zero is success, positive is failure, negative is a warning.
type UErrorCode = i32;
/// `UChar`: UTF-16.
type UChar = u16;
/// `UDate`: milliseconds since the epoch.
type UDate = f64;

const U_ZERO_ERROR: UErrorCode = 0;
/// `U_BUFFER_OVERFLOW_ERROR`.
const U_BUFFER_OVERFLOW_ERROR: UErrorCode = 15;
/// `UCAL_ZONE_OFFSET` of `UCalendarDateFields`.
const UCAL_ZONE_OFFSET: c_int = 15;
/// `UCAL_DST_OFFSET` of `UCalendarDateFields`.
const UCAL_DST_OFFSET: c_int = 16;
/// `UCAL_DEFAULT`, `UCalendarType`: the locale's default calendar (the root locale: Gregorian).
const UCAL_DEFAULT: c_int = 0;
/// `UCAL_STANDARD` of `UCalendarDisplayNameType`.
const UCAL_STANDARD: c_int = 0;
/// `UCAL_DST` of `UCalendarDisplayNameType`.
const UCAL_DST: c_int = 2;
/// `UCAL_TZ_LOCAL_FORMER` of `UTimeZoneLocalOption`: for a time that does not exist (a gap) use
/// the offset in effect before the transition; for one that exists twice (an overlap) use the
/// first occurrence's, the offset before the transition.
const UCAL_TZ_LOCAL_FORMER: c_int = 0x04;
/// `UCAL_UNKNOWN_ZONE_ID`: ICU's sentinel for a zone it does not know. `ucal_open` accepts it
/// without an error and treats it as GMT, and canonicalization returns the sentinel unchanged,
/// so the identifier has to be rejected explicitly to keep a missing zone an error.
const UNKNOWN_ZONE_ID: &str = "Etc/Unknown";
/// `RTLD_NOW`, 2 on Linux (glibc/musl) and macOS (`dlfcn.h`).
const RTLD_NOW: c_int = 2;

/// Oldest ICU major version tried: `ucal_getTimeZoneOffsetFromLocal` appeared in 69.
const ICU_VERSION_MIN: u32 = 69;
/// Newest ICU major version tried on Linux. A bound for the search, not a promise: raise it
/// when a newer ICU ships and has been checked.
#[cfg(target_os = "linux")]
const ICU_VERSION_MAX: u32 = 99;
/// Longest time zone identifier accepted, in UTF-16 units. ICU's longest is well under 40.
pub(super) const ZONE_ID_UNITS_MAX: usize = 128;
/// Largest display name or host zone identifier read, in UTF-16 units.
const TEXT_UNITS_MAX: usize = 512;
/// First buffer size for text results; a longer result takes one more call.
const TEXT_UNITS_FIRST: usize = 64;

/// Why a time zone could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZoneError {
    /// The system ICU could not be loaded; the text says what was missing.
    IcuUnavailable(String),
    /// ICU does not know the time zone identifier.
    UnknownTimeZone(String),
    /// ICU failed with this `UErrorCode`.
    Icu(i32),
    /// The identifier is empty, too long, or contains a NUL.
    InvalidIdentifier,
}

impl fmt::Display for ZoneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IcuUnavailable(why) => write!(f, "system ICU is unavailable: {why}"),
            Self::UnknownTimeZone(id) => write!(f, "unknown time zone {id:?}"),
            Self::Icu(code) => write!(f, "ICU failed with UErrorCode {code}"),
            Self::InvalidIdentifier => f.write_str("invalid time zone identifier"),
        }
    }
}

impl std::error::Error for ZoneError {}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// The `ucal_*` entry points, with the signatures of `unicode/ucal.h`.
#[derive(Clone, Copy)]
struct Functions {
    version: u32,
    open: unsafe extern "C" fn(
        *const UChar,
        i32,
        *const c_char,
        c_int,
        *mut UErrorCode,
    ) -> *mut c_void,
    close: unsafe extern "C" fn(*mut c_void),
    set_millis: unsafe extern "C" fn(*mut c_void, UDate, *mut UErrorCode),
    get: unsafe extern "C" fn(*const c_void, c_int, *mut UErrorCode) -> i32,
    offset_from_local:
        unsafe extern "C" fn(*const c_void, c_int, c_int, *mut i32, *mut i32, *mut UErrorCode),
    set_gregorian_change: unsafe extern "C" fn(*mut c_void, UDate, *mut UErrorCode),
    host_time_zone: unsafe extern "C" fn(*mut UChar, i32, *mut UErrorCode) -> i32,
    display_name: unsafe extern "C" fn(
        *const c_void,
        c_int,
        *const c_char,
        *mut UChar,
        i32,
        *mut UErrorCode,
    ) -> i32,
    transition: unsafe extern "C" fn(*const c_void, c_int, *mut UDate, *mut UErrorCode) -> i8,
    canonical_id:
        unsafe extern "C" fn(*const UChar, i32, *mut UChar, i32, *mut i8, *mut UErrorCode) -> i32,
}

/// Resolves `name` in `library` to a function pointer of type `F`.
///
/// `F` must be an `unsafe extern "C" fn` pointer type matching the C signature: that is the
/// caller's contract, and every use comes from [`symbol`] or the macOS version lookup in
/// `open_library`. The size is asserted. This is the only place a `dlsym` result becomes
/// a Rust function pointer.
fn symbol_named<F: Copy>(library: NonNull<c_void>, name: &CStr) -> Result<F, String> {
    assert_eq!(size_of::<F>(), size_of::<*mut c_void>());
    // SAFETY: `library` is a live handle from `dlopen` that is never closed, and `name` is a
    // NUL-terminated string that outlives the call.
    let address = unsafe { dlsym(library.as_ptr(), name.as_ptr()) };
    let address = NonNull::new(address).ok_or_else(|| name.to_string_lossy().into_owned())?;
    // SAFETY: `F` is pointer-sized (asserted) and, by the contract above, a function pointer
    // type; the address is that of a function with the signature `F` describes, because the
    // caller pairs each name with its type from `ucal.h`. Data and function pointers have the
    // same size and representation on both supported targets.
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address.as_ptr()) })
}

/// Resolves the `ucal_*` symbol for this platform: versioned on Linux, plain on macOS.
pub(crate) fn symbol<F: Copy>(
    library: NonNull<c_void>,
    name: &str,
    version: u32,
) -> Result<F, String> {
    #[cfg(target_os = "linux")]
    let resolved = format!("{name}_{version}");
    #[cfg(target_os = "macos")]
    let resolved = {
        let _ = version; // Apple's ICU exports the public names without a version suffix.
        name.to_owned()
    };
    let c_name = CString::new(resolved.as_str()).map_err(|_| resolved.clone())?;
    symbol_named(library, &c_name)
}

/// Opens the newest Linux ICU this code supports and returns it with its major version.
#[cfg(target_os = "linux")]
pub(crate) fn open_library() -> Result<(NonNull<c_void>, u32), String> {
    let mut tried = 0;
    for version in (ICU_VERSION_MIN..=ICU_VERSION_MAX).rev() {
        tried += 1;
        let file = CString::new(format!("libicui18n.so.{version}")).map_err(|e| e.to_string())?;
        // SAFETY: `file` is a NUL-terminated string that outlives the call; `RTLD_NOW` is a
        // valid flag. The returned handle is never passed to `dlclose`.
        let handle = unsafe { dlopen(file.as_ptr(), RTLD_NOW) };
        if let Some(handle) = NonNull::new(handle) {
            return Ok((handle, version));
        }
    }
    assert!(tried <= ICU_VERSION_MAX - ICU_VERSION_MIN + 1);
    Err(format!(
        "no libicui18n.so.{ICU_VERSION_MIN}..{ICU_VERSION_MAX} found"
    ))
}

/// Opens Apple's system ICU and reads its major version from `u_getVersion`.
///
/// The file is in the dyld shared cache on current macOS; opening it by its documented path
/// works there. A missing library or a missing `u_getVersion` is reported, not worked around.
#[cfg(target_os = "macos")]
pub(crate) fn open_library() -> Result<(NonNull<c_void>, u32), String> {
    for file in ["/usr/lib/libicucore.dylib", "libicucore.dylib"] {
        let file = CString::new(file).map_err(|e| e.to_string())?;
        // SAFETY: `file` is a NUL-terminated string that outlives the call; `RTLD_NOW` is 0x2
        // in macOS `dlfcn.h`. The returned handle is never passed to `dlclose`.
        let handle = unsafe { dlopen(file.as_ptr(), RTLD_NOW) };
        let Some(handle) = NonNull::new(handle) else {
            continue;
        };
        // `u_getVersion` fills the four bytes of a `UVersionInfo`; the first is the major.
        let get_version: unsafe extern "C" fn(*mut u8) = symbol_named(handle, c"u_getVersion")?;
        let mut version_info = [0_u8; 4];
        // SAFETY: `version_info` is four writable bytes exactly as the `UVersionInfo` out-array
        // `u_getVersion` is declared to fill; the pointer came from `dlsym` with this signature.
        unsafe { get_version(version_info.as_mut_ptr()) };
        let version = u32::from(version_info[0]);
        if version < ICU_VERSION_MIN {
            return Err(format!(
                "libicucore.dylib reported ICU version {version} (< {ICU_VERSION_MIN})"
            ));
        }
        return Ok((handle, version));
    }
    Err("no libicucore.dylib with u_getVersion found".to_owned())
}

fn load() -> Result<Functions, String> {
    let (library, version) = open_library()?;
    Ok(Functions {
        version,
        open: symbol(library, "ucal_open", version)?,
        close: symbol(library, "ucal_close", version)?,
        set_millis: symbol(library, "ucal_setMillis", version)?,
        get: symbol(library, "ucal_get", version)?,
        offset_from_local: symbol(library, "ucal_getTimeZoneOffsetFromLocal", version)?,
        set_gregorian_change: symbol(library, "ucal_setGregorianChange", version)?,
        host_time_zone: symbol(library, "ucal_getHostTimeZone", version)?,
        display_name: symbol(library, "ucal_getTimeZoneDisplayName", version)?,
        transition: symbol(library, "ucal_getTimeZoneTransitionDate", version)?,
        canonical_id: symbol(library, "ucal_getCanonicalTimeZoneID", version)?,
    })
}

fn functions() -> Result<&'static Functions, ZoneError> {
    static ICU: OnceLock<Result<Functions, String>> = OnceLock::new();
    ICU.get_or_init(load)
        .as_ref()
        .map_err(|why| ZoneError::IcuUnavailable(why.clone()))
}

/// The major version of the ICU in use.
pub fn icu_version() -> Result<u32, ZoneError> {
    functions().map(|f| f.version)
}

fn check(status: UErrorCode) -> Result<(), ZoneError> {
    if status > U_ZERO_ERROR {
        Err(ZoneError::Icu(status))
    } else {
        Ok(())
    }
}

fn utf16(text: &str) -> Result<Vec<UChar>, ZoneError> {
    let units: Vec<UChar> = text.encode_utf16().collect();
    if units.is_empty() || units.len() > ZONE_ID_UNITS_MAX || units.contains(&0) {
        return Err(ZoneError::InvalidIdentifier);
    }
    Ok(units)
}

/// Calls a `fn(buffer, capacity, &mut status) -> length` style ICU function until the result
/// fits (at most twice), and returns it as a string; `None` on failure.
fn read_text(mut call: impl FnMut(*mut UChar, i32, &mut UErrorCode) -> i32) -> Option<String> {
    let mut buffer = vec![0 as UChar; TEXT_UNITS_FIRST];
    for _ in 0..2 {
        let capacity = i32::try_from(buffer.len()).ok()?;
        let mut status = U_ZERO_ERROR;
        let length = call(buffer.as_mut_ptr(), capacity, &mut status);
        if status == U_BUFFER_OVERFLOW_ERROR {
            let needed = usize::try_from(length).ok()?.checked_add(1)?;
            if needed > TEXT_UNITS_MAX {
                return None;
            }
            buffer = vec![0; needed];
            continue;
        }
        if status > U_ZERO_ERROR {
            return None;
        }
        let length = usize::try_from(length).ok()?;
        // ICU never reports a length above the capacity without an overflow status.
        return buffer.get(..length).map(String::from_utf16_lossy);
    }
    None
}

/// The host time zone identifier, as ICU determines it (`TZ`, then the system setting).
///
/// # Errors
///
/// [`ZoneError::IcuUnavailable`] if ICU cannot be loaded, [`ZoneError::Icu`] if it has no
/// answer.
pub fn host_time_zone_id() -> Result<String, ZoneError> {
    let f = functions()?;
    let text = read_text(|buffer, capacity, status| {
        // SAFETY: `buffer` points to `capacity` writable UChars (a live `Vec`), and `status`
        // is a valid `UErrorCode`.
        unsafe { (f.host_time_zone)(buffer, capacity, status) }
    });
    text.filter(|id| !id.is_empty()).ok_or(ZoneError::Icu(-1))
}

/// A `UCalendar` in one time zone, used as a time zone offset oracle.
pub struct Calendar {
    raw: NonNull<c_void>,
    f: &'static Functions,
}

impl Calendar {
    /// Opens a calendar in time zone `id`, with the Gregorian change pushed to the start of the
    /// ECMAScript range so that dates before 1582 are proleptic, as `DateCache` does.
    ///
    /// # Errors
    ///
    /// [`ZoneError::InvalidIdentifier`], [`ZoneError::UnknownTimeZone`] (ICU would otherwise
    /// quietly open its `UCAL_UNKNOWN_ZONE_ID`, `Etc/Unknown`, as GMT), [`ZoneError::IcuUnavailable`]
    /// or [`ZoneError::Icu`].
    pub fn open(id: &str) -> Result<Self, ZoneError> {
        let f = functions()?;
        let units = utf16(id)?;
        let length = i32::try_from(units.len()).map_err(|_| ZoneError::InvalidIdentifier)?;

        // `ucal_open` accepts any string, so ask whether ICU knows the identifier first.
        let mut canonical = [0 as UChar; ZONE_ID_UNITS_MAX * 2];
        let mut is_system: i8 = 0;
        let mut status = U_ZERO_ERROR;
        // SAFETY: `units` holds `length` UChars; `canonical` is `canonical.len()` writable
        // UChars and its length is passed; `is_system` and `status` are valid out-parameters.
        let canonical_length = unsafe {
            (f.canonical_id)(
                units.as_ptr(),
                length,
                canonical.as_mut_ptr(),
                canonical.len() as i32,
                &mut is_system,
                &mut status,
            )
        };
        if status > U_ZERO_ERROR {
            return Err(ZoneError::UnknownTimeZone(id.to_owned()));
        }
        // Canonicalization reports the sentinel as a success and leaves it unchanged, so a
        // missing zone would otherwise open `Etc/Unknown` as GMT. Reject it by name.
        let canonical_length = usize::try_from(canonical_length).unwrap_or(0);
        let canonical_units = canonical
            .get(..canonical_length.min(canonical.len()))
            .unwrap_or_default();
        if UNKNOWN_ZONE_ID
            .encode_utf16()
            .eq(canonical_units.iter().copied())
        {
            return Err(ZoneError::UnknownTimeZone(id.to_owned()));
        }

        let mut status = U_ZERO_ERROR;
        let locale: &CStr = c"";
        // SAFETY: `units` holds `length` UChars; `locale` is NUL-terminated; `status` is valid.
        let raw = unsafe {
            (f.open)(
                units.as_ptr(),
                length,
                locale.as_ptr(),
                UCAL_DEFAULT,
                &mut status,
            )
        };
        check(status)?;
        let raw = NonNull::new(raw).ok_or(ZoneError::Icu(-1))?;
        let calendar = Self { raw, f };

        // A failure ("unsupported" for a non-Gregorian calendar) is ignored, as in the original.
        let mut ignored = U_ZERO_ERROR;
        // SAFETY: `calendar.raw` is a live calendar owned by `calendar`; `ignored` is valid.
        unsafe {
            (f.set_gregorian_change)(
                calendar.raw.as_ptr(),
                crate::calendar::MIN_ECMASCRIPT_TIME,
                &mut ignored,
            )
        };
        Ok(calendar)
    }

    /// `(raw offset, DST offset)` in milliseconds in effect at UTC time `ms`.
    pub fn offsets_at_utc(&mut self, ms: f64) -> Option<(i32, i32)> {
        let mut status = U_ZERO_ERROR;
        // SAFETY: `self.raw` is a live calendar; `status` is valid.
        unsafe { (self.f.set_millis)(self.raw.as_ptr(), ms, &mut status) };
        if status > U_ZERO_ERROR {
            return None;
        }
        let field = |which: c_int| {
            let mut status = U_ZERO_ERROR;
            // SAFETY: `self.raw` is a live calendar; `status` is valid.
            let value = unsafe { (self.f.get)(self.raw.as_ptr(), which, &mut status) };
            (status <= U_ZERO_ERROR).then_some(value)
        };
        Some((field(UCAL_ZONE_OFFSET)?, field(UCAL_DST_OFFSET)?))
    }

    /// `(raw offset, DST offset)` in milliseconds for the wall-clock time `ms` (a local time
    /// value). For a time inside a gap, and for one that occurs twice, the offset before the
    /// transition is used: `UCAL_TZ_LOCAL_FORMER` for both.
    pub fn offsets_from_local(&mut self, ms: f64) -> Option<(i32, i32)> {
        let mut status = U_ZERO_ERROR;
        // SAFETY: `self.raw` is a live calendar; `status` is valid.
        unsafe { (self.f.set_millis)(self.raw.as_ptr(), ms, &mut status) };
        if status > U_ZERO_ERROR {
            return None;
        }
        let (mut raw, mut dst) = (0_i32, 0_i32);
        let mut status = U_ZERO_ERROR;
        // SAFETY: `self.raw` is a live calendar; `raw`, `dst` and `status` are valid
        // out-parameters for the duration of the call.
        unsafe {
            (self.f.offset_from_local)(
                self.raw.as_ptr(),
                UCAL_TZ_LOCAL_FORMER,
                UCAL_TZ_LOCAL_FORMER,
                &mut raw,
                &mut dst,
                &mut status,
            )
        };
        (status <= U_ZERO_ERROR).then_some((raw, dst))
    }

    pub(super) fn transition(&mut self, ms: i64, next: bool) -> Result<Option<i64>, ZoneError> {
        let mut status = U_ZERO_ERROR;
        let mut result = 0.;
        // UCAL_TZ_TRANSITION_NEXT and UCAL_TZ_TRANSITION_PREVIOUS are exclusive.
        let kind = if next { 0 } else { 2 };
        // SAFETY: raw is this calendar's live handle. Both output pointers
        // refer to writable locals for the duration of the calls.
        let found = unsafe {
            (self.f.set_millis)(self.raw.as_ptr(), ms as f64, &mut status);
            (self.f.transition)(self.raw.as_ptr(), kind, &mut result, &mut status)
        };
        check(status)?;
        Ok((found != 0).then_some(result as i64))
    }

    /// The long display name of the zone, standard or daylight, in `locale` (a BCP 47 or ICU
    /// locale string), for example "Eastern Standard Time".
    pub fn display_name(&self, daylight: bool, locale: &str) -> Option<String> {
        let locale = CString::new(locale).ok()?;
        let kind = if daylight { UCAL_DST } else { UCAL_STANDARD };
        read_text(|buffer, capacity, status| {
            // SAFETY: `self.raw` is a live calendar; `locale` is NUL-terminated; `buffer`
            // points to `capacity` writable UChars; `status` is valid.
            unsafe {
                (self.f.display_name)(
                    self.raw.as_ptr(),
                    kind,
                    locale.as_ptr(),
                    buffer,
                    capacity,
                    status,
                )
            }
        })
    }
}

impl Drop for Calendar {
    fn drop(&mut self) {
        // SAFETY: `self.raw` came from `ucal_open`, is owned by `self` and is closed only here.
        unsafe { (self.f.close)(self.raw.as_ptr()) };
    }
}

impl fmt::Debug for Calendar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Calendar")
            .field("icu_version", &self.f.version)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_symbol_fails_closed() {
        let (handle, version) = open_library().expect("system ICU must open");
        assert!(version >= ICU_VERSION_MIN, "ICU {version}");
        let missing: Result<unsafe extern "C" fn(), String> =
            symbol_named(handle, c"ucal_definitely_missing_symbol_for_test");
        assert_eq!(
            missing.err().as_deref(),
            Some("ucal_definitely_missing_symbol_for_test")
        );
    }
}
