// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original Rust implementation for jsc-rs (BSD-3-Clause, see the repository
// LICENSE). The algorithm is adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//     enum class NormalizationForm, normalizer, normalize and
//     stringProtoFuncNormalize
//
// The WebKit notice of that file is retained verbatim in src/strings.rs and
// applies to the adapted portions here as well.
//!
//! `String.prototype.normalize` through the system ICU, opt-in with the
//! `system-icu` feature. The four normalization forms (NFC, NFD, NFKC, NFKD)
//! and the checks around them — the Latin-1/ASCII fast paths, the length
//! limit, the undefined default and the `RangeError` for any other form —
//! follow the pinned `stringProtoFuncNormalize`/`normalize` pair.
//!
//! # System ICU
//!
//! As in [`crate::date_zone`], nothing is linked: the first use loads
//! `libicuuc.so.<N>` with `dlopen` and resolves the six `unorm2_*` functions
//! of `unicode/unorm2.h` (`unorm2_getNFCInstance` and friends,
//! `unorm2_isNormalized`, `unorm2_normalize`) by their versioned names. The
//! `UNormalizer2*` instances ICU returns are process-wide singletons that
//! must never be closed, so no close symbol is needed. Both libraries are
//! tried (`libicui18n` as well) because a few distributions ship `unorm2` in
//! the i18n library instead.
//!
//! Without the feature there is no normalization: [`normalize`] reports
//! [`NormalizeError::Unsupported`], which the builtin call turns into the
//! explicit unsupported-call error, and nothing else in the crate changes.
//!
//! # Limitations
//!
//! * Linux with glibc (or another libc with `dlopen`) and a shared system
//!   ICU 69..=99, as in [`crate::date_zone`].
//! * Normalization data is whatever that ICU carries, exactly as the pinned
//!   native shell's linked ICU reports it when it is the same library.
//! * Input is the flattened string, bounded by the host limit; like the
//!   pinned reference, strings of 2^30 code units or more are refused up front
//!   with an out-of-memory `RangeError` because ICU's length calculations can
//!   overflow there.

/// The four normalization forms of `String.prototype.normalize`, the
/// `NormalizationForm` enum of the pinned `StringPrototype.cpp`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NormalizationForm {
    /// `NFC`, the default when the argument is `undefined`.
    Nfc,
    /// `NFD`.
    Nfd,
    /// `NFKC`.
    Nfkc,
    /// `NFKD`.
    Nfkd,
}

impl NormalizationForm {
    /// Parses the string form argument exactly as `stringProtoFuncNormalize`
    /// does: `NFC`, `NFD`, `NFKC` or `NFKD`, and nothing else.
    pub fn from_form_argument(units: &[u16]) -> Option<Self> {
        match units {
            [0x4E, 0x46, 0x43] => Some(Self::Nfc),
            [0x4E, 0x46, 0x44] => Some(Self::Nfd),
            [0x4E, 0x46, 0x4B, 0x43] => Some(Self::Nfkc),
            [0x4E, 0x46, 0x4B, 0x44] => Some(Self::Nfkd),
            _ => None,
        }
    }
}

/// Why normalization did not run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NormalizeError {
    /// The `system-icu` feature is off: normalization is unsupported, and
    /// the caller reports the explicit unsupported call.
    Unsupported,
    /// The system ICU could not be loaded; the text says what was missing.
    IcuUnavailable(String),
    /// ICU failed with this `UErrorCode`.
    Icu(i32),
    /// The string is at least 2^30 code units long, the bound above which the
    /// pinned reference refuses to call ICU at all (`rdar://160634825`).
    TooLong,
    /// The result would exceed [`crate::strings::MAX_STRING_LENGTH`] code
    /// units, or its storage could not be reserved.
    OutputTooLarge,
}

/// Normalizes `string` to `form`, following `normalize` in the pinned
/// `StringPrototype.cpp`.
///
/// The Latin-1 and ASCII fast paths, the up-front 2^30 length check, the
/// `unorm2_isNormalized` short circuit and the two-step
/// `unorm2_normalize` call all match the reference. Unpaired surrogates are
/// passed to ICU unchanged, as the reference's upconverted UTF-16 does.
///
/// The string is returned unchanged (a clone) when it is already in the
/// requested form, as the reference returns the original `JSString`.
#[cfg(feature = "system-icu")]
pub fn normalize(string: &[u16], form: NormalizationForm) -> Result<Vec<u16>, NormalizeError> {
    use icu::Normalizer;

    // Latin-1 characters (U+0000..U+00FF) are left unaffected by NFC, and
    // ASCII characters (U+0000..U+007F) by all four forms
    // (https://unicode.org/reports/tr15/#Description_Norm).
    let latin1 = string.iter().all(|&unit| unit <= 0xFF);
    let ascii = string.iter().all(|&unit| unit <= 0x7F);
    if latin1 && form == NormalizationForm::Nfc || ascii {
        return Ok(string.to_vec());
    }

    // ICU cannot handle large strings due to buffer length calculations
    // potentially overflowing (rdar://160634825).
    if string.len() >= (1 << 30) {
        return Err(NormalizeError::TooLong);
    }

    let normalizer = Normalizer::instance(form).map_err(NormalizeError::IcuUnavailable)?;
    normalizer.normalize(string)
}

/// Without the `system-icu` feature there is no ICU: normalization is the
/// explicit unsupported path, and the default build stays dependency-free.
#[cfg(not(feature = "system-icu"))]
pub fn normalize(_string: &[u16], _form: NormalizationForm) -> Result<Vec<u16>, NormalizeError> {
    Err(NormalizeError::Unsupported)
}

#[cfg(feature = "system-icu")]
mod icu {
    //! The only `unsafe` code of this module: narrow bindings to the
    //! `unorm2_*` C API of the system ICU, loaded at run time. The loading and
    //! auditing rules are those of [`crate::date_zone::icu`]'s `icu`
    //! submodule; see its module documentation.
    #![allow(unsafe_code)]

    use super::{NormalizationForm, NormalizeError};
    use std::ffi::{CString, c_char, c_void};
    use std::ptr::NonNull;
    use std::sync::OnceLock;

    /// `UErrorCode`: zero is success, positive is failure.
    type UErrorCode = i32;
    /// `UChar`: UTF-16.
    type UChar = u16;
    /// `UBool`: C `int`.
    type UBool = i32;

    const U_ZERO_ERROR: UErrorCode = 0;
    /// `U_BUFFER_OVERFLOW_ERROR`.
    const U_BUFFER_OVERFLOW_ERROR: UErrorCode = 15;
    /// `U_MEMORY_ALLOCATION_ERROR`.
    const U_MEMORY_ALLOCATION_ERROR: UErrorCode = 7;
    /// `UBool` true.
    const TRUE: UBool = 1;
    /// `RTLD_NOW`, the same on glibc and musl.
    const RTLD_NOW: i32 = 2;

    /// Oldest ICU major version tried: the `unorm2_*` API used here is
    /// stable since well before 69.
    const ICU_VERSION_MIN: u32 = 69;
    /// Newest ICU major version tried. A bound for the search, not a
    /// promise: raise it when a newer ICU ships and has been checked.
    const ICU_VERSION_MAX: u32 = 99;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    /// The `unorm2_*` entry points, with the signatures of
    /// `unicode/unorm2.h`.
    #[derive(Clone, Copy)]
    struct Functions {
        version: u32,
        nfc: unsafe extern "C" fn(*mut UErrorCode) -> *const c_void,
        nfd: unsafe extern "C" fn(*mut UErrorCode) -> *const c_void,
        nfkc: unsafe extern "C" fn(*mut UErrorCode) -> *const c_void,
        nfkd: unsafe extern "C" fn(*mut UErrorCode) -> *const c_void,
        is_normalized:
            unsafe extern "C" fn(*const c_void, *const UChar, i32, *mut UErrorCode) -> UBool,
        normalize: unsafe extern "C" fn(
            *const c_void,
            *const UChar,
            i32,
            *mut UChar,
            i32,
            *mut UErrorCode,
        ) -> i32,
    }

    /// Resolves `name_<version>` in `library`. `F` must be an
    /// `unsafe extern "C" fn` pointer type matching the C signature; the
    /// size is asserted.
    fn symbol<F: Copy>(library: NonNull<c_void>, name: &str, version: u32) -> Result<F, String> {
        assert_eq!(size_of::<F>(), size_of::<*mut c_void>());
        let versioned = format!("{name}_{version}");
        let c_name = CString::new(versioned.as_str()).map_err(|_| versioned.clone())?;
        // SAFETY: `library` is a live handle from `dlopen` that is never
        // closed, and `c_name` is a NUL-terminated string that outlives the
        // call.
        let address = unsafe { dlsym(library.as_ptr(), c_name.as_ptr()) };
        let address = NonNull::new(address).ok_or(versioned)?;
        // SAFETY: `F` is pointer-sized (asserted) and a function pointer
        // type by the contract above; the address is that of a function
        // with the signature `F` describes.
        Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address.as_ptr()) })
    }

    /// Opens the first of `libicuuc.so.<N>` and `libicui18n.so.<N>`, newest
    /// version first, that exists.
    fn open_library() -> Result<(NonNull<c_void>, u32, &'static str), String> {
        let mut tried = 0;
        for version in (ICU_VERSION_MIN..=ICU_VERSION_MAX).rev() {
            for library in ["libicuuc.so.", "libicui18n.so."] {
                tried += 1;
                let file =
                    CString::new(format!("{library}{version}")).map_err(|e| e.to_string())?;
                // SAFETY: `file` is a NUL-terminated string that outlives
                // the call; `RTLD_NOW` is a valid flag. The returned handle
                // is never passed to `dlclose`.
                let handle = unsafe { dlopen(file.as_ptr(), RTLD_NOW) };
                if let Some(handle) = NonNull::new(handle) {
                    return Ok((handle, version, library));
                }
            }
        }
        assert!(tried <= 2 * (ICU_VERSION_MAX - ICU_VERSION_MIN + 1));
        Err(format!(
            "no libicuuc.so.{ICU_VERSION_MIN}..{ICU_VERSION_MAX} or \
             libicui18n.so.{ICU_VERSION_MIN}..{ICU_VERSION_MAX} found"
        ))
    }

    fn load() -> Result<Functions, String> {
        let (library, version, _) = open_library()?;
        Ok(Functions {
            version,
            nfc: symbol(library, "unorm2_getNFCInstance", version)?,
            nfd: symbol(library, "unorm2_getNFDInstance", version)?,
            nfkc: symbol(library, "unorm2_getNFKCInstance", version)?,
            nfkd: symbol(library, "unorm2_getNFKDInstance", version)?,
            is_normalized: symbol(library, "unorm2_isNormalized", version)?,
            normalize: symbol(library, "unorm2_normalize", version)?,
        })
    }

    fn functions() -> Result<&'static Functions, String> {
        static ICU: OnceLock<Result<Functions, String>> = OnceLock::new();
        ICU.get_or_init(load).as_ref().map_err(Clone::clone)
    }

    /// One of ICU's process-wide `UNormalizer2` instances. The instance is
    /// a singleton that ICU owns; it is never closed, so the raw pointer
    /// stays valid for the whole process and needs no drop.
    pub struct Normalizer {
        raw: NonNull<c_void>,
        f: &'static Functions,
    }

    impl Normalizer {
        /// `normalizer(form)` of the pinned `StringPrototype.cpp`: the
        /// singleton instance for `form`.
        pub fn instance(form: NormalizationForm) -> Result<Self, String> {
            let f = functions()?;
            let mut status = U_ZERO_ERROR;
            let get = match form {
                NormalizationForm::Nfc => f.nfc,
                NormalizationForm::Nfd => f.nfd,
                NormalizationForm::Nfkc => f.nfkc,
                NormalizationForm::Nfkd => f.nfkd,
            };
            // SAFETY: `status` is a valid out-parameter; the returned pointer
            // is ICU's singleton for the form, non-null when the status is a
            // success, and is never closed.
            let raw = unsafe { get(&mut status) };
            if status > U_ZERO_ERROR {
                return Err(format!(
                    "unorm2_getInstance failed with UErrorCode {status}"
                ));
            }
            let raw = NonNull::new(raw.cast_mut()).ok_or("null UNormalizer2")?;
            Ok(Self { raw, f })
        }

        /// `normalize` of the pinned `StringPrototype.cpp`, minus the fast
        /// paths and the length check, which the caller applies.
        pub fn normalize(&self, string: &[u16]) -> Result<Vec<u16>, NormalizeError> {
            let length = i32::try_from(string.len()).map_err(|_| NormalizeError::TooLong)?;

            let mut status = U_ZERO_ERROR;
            // SAFETY: `self.raw` is a live singleton; `string` holds
            // `length` UChars; `status` is valid.
            let is_normalized = unsafe {
                (self.f.is_normalized)(self.raw.as_ptr(), string.as_ptr(), length, &mut status)
            };
            if status > U_ZERO_ERROR {
                return Err(NormalizeError::Icu(status));
            }
            if is_normalized == TRUE {
                return Ok(string.to_vec());
            }

            // First call with a null buffer: the result length, with
            // U_BUFFER_OVERFLOW_ERROR, as the reference expects.
            let mut status = U_ZERO_ERROR;
            // SAFETY: `self.raw` is a live singleton; `string` holds
            // `length` UChars; a null buffer with capacity 0 asks for the
            // length only; `status` is valid.
            let needed = unsafe {
                (self.f.normalize)(
                    self.raw.as_ptr(),
                    string.as_ptr(),
                    length,
                    std::ptr::null_mut(),
                    0,
                    &mut status,
                )
            };
            if status == U_MEMORY_ALLOCATION_ERROR {
                return Err(NormalizeError::Icu(status));
            }
            if status != U_BUFFER_OVERFLOW_ERROR {
                return Err(NormalizeError::Icu(status));
            }
            let needed = usize::try_from(needed).map_err(|_| NormalizeError::TooLong)?;
            if needed > crate::strings::MAX_STRING_LENGTH {
                return Err(NormalizeError::OutputTooLarge);
            }

            let mut buffer = Vec::new();
            buffer
                .try_reserve(needed)
                .map_err(|_| NormalizeError::OutputTooLarge)?;
            buffer.resize(needed, 0);
            let capacity = i32::try_from(buffer.len()).map_err(|_| NormalizeError::TooLong)?;
            let mut status = U_ZERO_ERROR;
            // SAFETY: `self.raw` is a live singleton; `string` holds
            // `length` UChars; `buffer` points to `capacity` writable UChars;
            // `status` is valid.
            let written = unsafe {
                (self.f.normalize)(
                    self.raw.as_ptr(),
                    string.as_ptr(),
                    length,
                    buffer.as_mut_ptr(),
                    capacity,
                    &mut status,
                )
            };
            if status > U_ZERO_ERROR {
                return Err(NormalizeError::Icu(status));
            }
            let written = usize::try_from(written).map_err(|_| NormalizeError::TooLong)?;
            // ICU never reports more than the capacity without an overflow
            // status.
            buffer.truncate(written.min(buffer.len()));
            Ok(buffer)
        }
    }

    impl std::fmt::Debug for Normalizer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Normalizer")
                .field("icu_version", &self.f.version)
                .finish_non_exhaustive()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn form_names_parse_exactly() {
        assert_eq!(
            NormalizationForm::from_form_argument(&utf16("NFC")),
            Some(NormalizationForm::Nfc)
        );
        assert_eq!(
            NormalizationForm::from_form_argument(&utf16("NFD")),
            Some(NormalizationForm::Nfd)
        );
        assert_eq!(
            NormalizationForm::from_form_argument(&utf16("NFKC")),
            Some(NormalizationForm::Nfkc)
        );
        assert_eq!(
            NormalizationForm::from_form_argument(&utf16("NFKD")),
            Some(NormalizationForm::Nfkd)
        );
        for bad in [
            "", "nfc", "NFC ", " NFC", "NF", "NFK", "nfkc", "NFCNFC", "x",
        ] {
            assert_eq!(
                NormalizationForm::from_form_argument(&utf16(bad)),
                None,
                "{bad}"
            );
        }
    }

    #[cfg(not(feature = "system-icu"))]
    #[test]
    fn without_the_feature_normalize_is_unsupported() {
        assert_eq!(
            normalize(&utf16("e\u{301}"), NormalizationForm::Nfc),
            Err(NormalizeError::Unsupported)
        );
    }

    #[cfg(feature = "system-icu")]
    mod with_icu {
        use super::*;

        #[test]
        fn icu_loads() {
            // Fails, rather than skips, when no system ICU is installed.
            assert!(
                normalize(&utf16("a"), NormalizationForm::Nfc).is_ok(),
                "system ICU 69 or later must be installed"
            );
        }

        #[test]
        fn canonical_and_compatibility_forms_match_the_reference() {
            // From the pinned JSTests/stress/string-normalize.js expectations.
            let cases: &[(&str, &str, &str, &str, &str)] = &[
                // (input, NFC, NFD, NFKC, NFKD)
                ("\u{00C5}", "\u{00C5}", "A\u{030A}", "\u{00C5}", "A\u{030A}"),
                (
                    "A\u{030A}",
                    "\u{00C5}",
                    "A\u{030A}",
                    "\u{00C5}",
                    "A\u{030A}",
                ),
                ("\u{212B}", "\u{00C5}", "A\u{030A}", "\u{00C5}", "A\u{030A}"),
                ("\u{FB01}", "\u{FB01}", "\u{FB01}", "fi", "fi"),
                (
                    "\u{FDFA}",
                    "\u{FDFA}",
                    "\u{FDFA}",
                    "\u{0635}\u{0644}\u{0649} \u{0627}\u{0644}\u{0644}\u{0647} \
                  \u{0639}\u{0644}\u{064A}\u{0647} \u{0648}\u{0633}\u{0644}\u{0645}",
                    "\u{0635}\u{0644}\u{0649} \u{0627}\u{0644}\u{0644}\u{0647} \
                  \u{0639}\u{0644}\u{064A}\u{0647} \u{0648}\u{0633}\u{0644}\u{0645}",
                ),
                (
                    "\u{0390}",
                    "\u{0390}",
                    "\u{03B9}\u{0308}\u{0301}",
                    "\u{0390}",
                    "\u{03B9}\u{0308}\u{0301}",
                ),
                // Non-BMP: a surrogate pair is one code point to ICU.
                (
                    "\u{1F600}",
                    "\u{1F600}",
                    "\u{1F600}",
                    "\u{1F600}",
                    "\u{1F600}",
                ),
                (
                    "\u{10400}",
                    "\u{10400}",
                    "\u{10400}",
                    "\u{10400}",
                    "\u{10400}",
                ),
            ];
            for &(input, nfc, nfd, nfkc, nfkd) in cases {
                let input = utf16(input);
                for (form, expected) in [
                    (NormalizationForm::Nfc, utf16(nfc)),
                    (NormalizationForm::Nfd, utf16(nfd)),
                    (NormalizationForm::Nfkc, utf16(nfkc)),
                    (NormalizationForm::Nfkd, utf16(nfkd)),
                ] {
                    assert_eq!(
                        normalize(&input, form).unwrap(),
                        expected,
                        "{input:?} {form:?}"
                    );
                }
            }
        }

        #[test]
        fn unpaired_surrogates_pass_through_unchanged() {
            for units in [
                vec![0xD800],
                vec![0xDC00],
                vec![0x61, 0xD800, 0x62],
                vec![0xD800, 0xD800, 0xDC00],
                vec![0xD83D, 0xDE00, 0xD800],
            ] {
                for form in [
                    NormalizationForm::Nfc,
                    NormalizationForm::Nfd,
                    NormalizationForm::Nfkc,
                    NormalizationForm::Nfkd,
                ] {
                    assert_eq!(
                        normalize(&units, form).unwrap(),
                        units,
                        "{units:04x?} {form:?}"
                    );
                }
            }
        }

        #[test]
        fn ascii_and_latin1_fast_paths_leave_the_string_alone() {
            let ascii = utf16("Hello, World! 123 \u{7F}");
            for form in [
                NormalizationForm::Nfc,
                NormalizationForm::Nfd,
                NormalizationForm::Nfkc,
                NormalizationForm::Nfkd,
            ] {
                assert_eq!(normalize(&ascii, form).unwrap(), ascii, "{form:?}");
            }
            let latin1 = utf16("caf\u{00E9} \u{00FF}\u{00A0}");
            assert_eq!(normalize(&latin1, NormalizationForm::Nfc).unwrap(), latin1);
            // U+00A0 is not stable under NFD/NFKD, so only NFC keeps it.
            assert_ne!(normalize(&latin1, NormalizationForm::Nfd).unwrap(), latin1);
            // A Latin-1 string with a combining mark is not ASCII-only and
            // not untouched by NFC.
            let decomposed = utf16("e\u{301}\u{FF}");
            assert_eq!(
                normalize(&decomposed, NormalizationForm::Nfc).unwrap(),
                utf16("\u{00E9}\u{FF}")
            );
        }

        #[test]
        fn already_normalized_input_is_returned_as_is() {
            let nfc = utf16("\u{00C5} fi \u{1F600}");
            assert_eq!(normalize(&nfc, NormalizationForm::Nfc).unwrap(), nfc);
            let nfd = utf16("A\u{030A} fi \u{1F600}");
            assert_eq!(normalize(&nfd, NormalizationForm::Nfd).unwrap(), nfd);
            assert_eq!(
                normalize(&[], NormalizationForm::Nfkc).unwrap(),
                Vec::<u16>::new()
            );
        }
    }
}
