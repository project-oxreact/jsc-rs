// SPDX-License-Identifier: BSD-3-Clause
//! Canonical alias data for [`super`].
//!
//! The pinned `IntlObject.cpp` delegates alias mapping to ICU's `uloc_canonicalize`, so this
//! port keeps a small, explicit table instead of calling ICU. Every entry below is the result
//! recorded from the system ICU 78.1 `uloc_canonicalize` + `uloc_toLanguageTag` pair on the
//! inputs in the tests; an entry that ICU did not map is not invented here. The table is
//! deliberately bounded: it covers the deprecated language and region subtags ICU 78 still
//! rewrites and the Unicode key/type aliases observable in ECMA-402, not the whole CLDR
//! supplemental metadata. `Intl.getCanonicalLocales` therefore follows ECMA-402 for every tag
//! whose alias is absent too, but leaves that tag in its case-normalised form.

/// Deprecated language subtags that ICU rewrites, lowercase.
pub(super) const LANGUAGE_ALIASES: &[(&str, &str)] = &[
    ("in", "id"),
    ("iw", "he"),
    ("ji", "yi"),
    ("jw", "jv"),
    ("mo", "ro"),
];

/// Script aliases. ICU 78 leaves the BCP 47 deprecated scripts (`Qaai`, `Latf`, ...) alone,
/// so the table is empty rather than guessing CLDR data that the pinned ICU does not apply.
pub(super) const SCRIPT_ALIASES: &[(&str, &str)] = &[];

/// Deprecated region subtags that ICU rewrites, uppercase.
pub(super) const REGION_ALIASES: &[(&str, &str)] = &[
    ("BU", "MM"),
    ("DD", "DE"),
    ("FX", "FR"),
    ("TP", "TL"),
    ("YD", "YE"),
    ("ZR", "CD"),
];

/// Variant aliases. ICU 78 leaves the deprecated variants (`heploc`, `polytoni`, ...) alone.
pub(super) const VARIANT_ALIASES: &[(&str, &str)] = &[];

/// One Unicode extension key and the type spellings it rewrites. The type is compared as the
/// joined `-` form, so a multi-subtag type such as `islamic-civil` is one entry.
pub(super) struct UnicodeTypeAlias {
    pub(super) key: &'static str,
    pub(super) types: &'static [(&'static str, &'static str)],
}

/// Unicode extension type aliases that ICU 78 applies.
pub(super) const UNICODE_TYPE_ALIASES: &[UnicodeTypeAlias] = &[
    UnicodeTypeAlias {
        key: "ca",
        types: &[
            ("islamicc", "islamic-civil"),
            ("ethiopic-amete-alem", "ethioaa"),
        ],
    },
    UnicodeTypeAlias {
        key: "ks",
        types: &[("primary", "level1")],
    },
];

/// A Unicode extension type that is the default for its key, which ICU drops so that only the
/// key remains. The value is the joined `-` form. Only values that can actually appear in a
/// structurally valid tag are listed; spellings longer than eight characters (ICU's internal
/// `gregorian`, `phonebook`, ...) are rejected before canonicalization.
pub(super) const UNICODE_DEFAULT_TYPES: &[(&str, &str)] = &[("kb", "yes"), ("kc", "yes")];

/// The value ECMA-402 removes from a Unicode extension regardless of key.
pub(super) const UNICODE_TRUE: &str = "true";

/// The variant ICU moves into the Unicode extension as `va=posix`.
pub(super) const POSIX_VARIANT: &str = "posix";
