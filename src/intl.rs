// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// The expression above covers the whole file: the structure and tests are original jsc-rs
// work (BSD-3-Clause, see the repository LICENSE), while the parsing, canonicalization and
// locale-matching rules are adapted from the WebKit files whose complete notices follow the
// module documentation. The adapted portions stay under those terms; the BSD-3-Clause grant
// does not replace them.
//! Locale identifiers for `Intl`: structural parsing, canonicalization, locale lists and the
//! lookup matcher.
//!
//! This is a safe Rust port of the locale-tag parts of WebKit revision
//! `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//!
//! * `Source/JavaScriptCore/runtime/IntlObject.cpp`: `LanguageTagParser`,
//!   `isStructurallyValidLanguageTag`, `isUnicodeLocaleIdentifierType`,
//!   `canonicalizeUnicodeExtensionsAfterICULocaleCanonicalization`, `unicodeExtensionComponents`,
//!   `canonicalizeLocaleList`, `removeUnicodeLocaleExtension`, `bestAvailableLocale`,
//!   `lookupMatcher` and `intlObjectFuncGetCanonicalLocales`.
//! * `Source/JavaScriptCore/runtime/IntlLocale.cpp`: `LocaleIDBuilder`'s canonical form and the
//!   canonical tag used by `Intl.Locale`.
//!
//! # What is implemented
//!
//! [`LanguageTag`] parses a Unicode BCP 47 locale identifier with the exact subtag grammar and
//! the duplicate checks of `IsStructurallyValidLanguageTag`: no duplicate variant subtags and
//! no duplicate singleton subtags other than inside private use. [`canonicalize_language_tag`]
//! then applies the case rules, the bounded alias table in the private `data` module, the Unicode extension
//! rules (attributes and keys sorted, duplicate keys and attributes dropped, `true` removed,
//! default types elided) and the `POSIX` variant move, and orders extensions by singleton with
//! private use last.
//!
//! [`canonicalize_locale_list`] is `CanonicalizeLocaleList`: `undefined` is an empty list, a
//! string or an `Intl.Locale` is one entry, and anything else is read through `length`,
//! `HasProperty`, `Get` and `ToString` in index order. The [`LocaleListSource`] trait makes
//! every one of those steps explicit, so a VM adapter keeps user getters, `toString` calls and
//! exceptions in their own frames. Duplicates are removed in first-seen order after
//! canonicalization. [`IntlNamespace`] owns the operation for one realm; it is stateless, so a
//! realm can hold one and expose `getCanonicalLocales` without sharing state.
//!
//! [`remove_unicode_locale_extension`], [`best_available_locale`], [`lookup_matcher`],
//! [`lookup_supported_locales`], [`unicode_extension_components`] and [`resolve_locale`] are
//! the building blocks `LookupMatcher`, `BestAvailableLocale`, `LookupSupportedLocales` and
//! `ResolveLocale` use in the other `Intl` constructors. [`resolve_locale`] asks a
//! [`LocaleData`] host for each relevant key's supported values and never invents them.
//!
//! # Errors
//!
//! [`LocaleListError::TypeError`] and [`LocaleListError::RangeError`] carry the messages WebKit
//! produces for a non-string/object element and for an invalid tag. A host conversion that
//! throws is reported as [`LocaleListError::Host`] with the host's own message, so the adapter
//! can rethrow it without this module inventing an exception.
//!
//! # Limits and differences
//!
//! * Canonical alias mapping is the small table in the private `data` module, not the whole CLDR
//!   `supplementalMetadata`. ICU 78 does not rewrite `tl`, `sh`, `no`, the deprecated scripts
//!   (`Qaai`, ...), or the deprecated variants (`heploc`, `polytoni`), so neither does this
//!   module. Tags with an alias outside the table keep their case-normalised subtags.
//! * The parsing is bounded: a tag over [`MAX_LANGUAGE_TAG_BYTES`] and a locale list over
//!   [`MAX_LOCALE_LIST_LENGTH`] entries are rejected rather than read without a limit. WebKit
//!   has no such bounds; they only guard a hostile input.
//! * Likely subtags use a pinned inventory of languages, scripts, regions and ICU date
//!   locales. Some uncommon combinations lack a more specific regional mapping.
//! * `-t-` and non-Unicode extensions are validated and case-normalised but not semantically
//!   rewritten; ICU's transformed-extension canonicalization is data-driven and is not
//!   reproduced.
//! * The realm installs `Intl` and `Intl.Locale` in `src/interpreter/object/intl.rs`; the
//!   compiled frames in `src/compiler/intl` run the observable conversions and call this
//!   module. [`LocaleListSource`] remains the
//!   standalone seam for the same operation without a VM.

// ---------------------------------------------------------------------------
// Retained WebKit notices. Each notice below is the complete, verbatim header
// comment of the named file in WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (comment framing removed, text unchanged).
// Code in this module adapted from those files remains subject to the corresponding
// terms. See also the repository root COPYING.LIB, a verbatim copy of
// Source/JavaScriptCore/COPYING.LIB. The MPL 1.1 and GPL texts that some notices
// refer to are not part of that revision; they are available at the URLs the
// notices give.
// ---------------------------------------------------------------------------
//
// ===== Source/JavaScriptCore/runtime/IntlObject.cpp =====
//
// Copyright (C) 2015 Andy VanWagoner (andy@vanwagoner.family)
// Copyright (C) 2015 Sukolsak Sakshuwong (sukolsak@gmail.com)
// Copyright (C) 2016-2023 Apple Inc. All rights reserved.
// Copyright (C) 2020 Sony Interactive Entertainment Inc.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/IntlObject.h =====
//
// Copyright (C) 2015 Andy VanWagoner (andy@vanwagoner.family)
// Copyright (C) 2019-2022 Apple Inc. All rights reserved.
// Copyright (C) 2020 Sony Interactive Entertainment Inc.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/IntlObjectInlines.h =====
//
// Copyright (C) 2016 Yusuke Suzuki <yusuke.suzuki@sslab.ics.keio.ac.jp>
// Copyright (C) 2016 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/IntlLocale.cpp =====
//
// Copyright (C) 2020 Sony Interactive Entertainment Inc.
// Copyright (C) 2021-2023 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/IntlLocaleConstructor.cpp =====
//
// Copyright (C) 2020 Sony Interactive Entertainment Inc.
// Copyright (C) 2021 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/IntlLocalePrototype.cpp =====
//
// Copyright (C) 2020 Sony Interactive Entertainment Inc.
// Copyright (C) 2021 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.

mod data;

/// Intl services whose constructor, prototype methods and runtime operations
/// share a dispatch path. The enum is also part of the intrinsic cache key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Service {
    List,
    Duration,
    Relative,
    #[cfg(feature = "system-icu")]
    Segmenter,
    DisplayNames,
    Plural,
}

#[derive(PartialEq, Eq)]
pub(crate) enum NumberService {
    Format,
    Plural,
}

impl Service {
    pub(crate) fn arity(self, name: &str) -> u32 {
        match name {
            "resolvedOptions" | "[Symbol.iterator]" | "next" => 0,
            "selectRange" if self == Self::Plural => 2,
            "format" | "formatToParts" if self == Self::Relative => 2,
            _ => 1,
        }
    }
}
pub(crate) const DURATION_UNITS: [&str; 10] = [
    "years",
    "months",
    "weeks",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "microseconds",
    "nanoseconds",
];

pub mod services;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fmt;

/// Longest language tag accepted, in bytes. BCP 47 recommends 35 characters and ICU's buffer
/// is well under this; the bound only keeps a hostile input finite.
pub const MAX_LANGUAGE_TAG_BYTES: usize = 256;

/// Most entries a locale list may request. WebKit has no bound; this only keeps a hostile
/// `length` from turning into unbounded work.
pub const MAX_LOCALE_LIST_LENGTH: u64 = 1024;

/// The error of `CanonicalizeLocaleList`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocaleListError {
    /// The element was neither a string nor an object; `Intl` throws this TypeError.
    TypeError(String),
    /// The element was a string but not a structurally valid tag, or the list was too long.
    RangeError(String),
    /// A host conversion (`ToString`, a getter, `length`) threw; `Intl` rethrows it unchanged.
    Host(String),
}

impl fmt::Display for LocaleListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TypeError(message) | Self::RangeError(message) | Self::Host(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for LocaleListError {}

// ---------------------------------------------------------------------------
// Subtags and the structural parser. IntlObject.cpp.
// ---------------------------------------------------------------------------

fn is_language_subtag(s: &str) -> bool {
    let length = s.len();
    (2..=8).contains(&length) && length != 4 && s.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_script_subtag(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphabetic())
}

fn is_region_subtag(s: &str) -> bool {
    (s.len() == 2 && s.bytes().all(|b| b.is_ascii_alphabetic()))
        || (s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit()))
}

fn is_variant_subtag(s: &str) -> bool {
    let length = s.len();
    if (5..=8).contains(&length) {
        return s.bytes().all(|b| b.is_ascii_alphanumeric());
    }
    length == 4
        && s.as_bytes()[0].is_ascii_digit()
        && s.as_bytes()[1..].iter().all(|b| b.is_ascii_alphanumeric())
}

fn is_unicode_extension_attribute(s: &str) -> bool {
    (3..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_unicode_extension_key(s: &str) -> bool {
    s.len() == 2 && s.as_bytes()[0].is_ascii_alphanumeric() && s.as_bytes()[1].is_ascii_alphabetic()
}

fn is_unicode_extension_type_component(s: &str) -> bool {
    (3..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_private_use_value(s: &str) -> bool {
    (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_other_extension_value(s: &str) -> bool {
    (2..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn is_transformed_key(s: &str) -> bool {
    s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1].is_ascii_digit()
}

fn is_transformed_value_component(s: &str) -> bool {
    (3..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// One extension other than private use, e.g. `u-ca-gregory`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Extension {
    singleton: u8,
    subtags: Vec<String>,
}

/// A parsed and (after [`Self::canonicalize`]) canonical Unicode locale identifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageTag {
    language: String,
    script: Option<String>,
    region: Option<String>,
    variants: Vec<String>,
    extensions: Vec<Extension>,
    private_use: Vec<String>,
}

impl LanguageTag {
    // The registered heploc preferred value replaces its whole prefix.
    // Apply this before sorting variants and recheck duplicate variants.
    fn parse_for_canonicalization(tag: &str) -> Option<Self> {
        let mut parsed = Self::parse(tag)?;
        if parsed.language.eq_ignore_ascii_case("ja")
            && parsed
                .script
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("Latn"))
            && parsed.region.is_none()
            && let [first, second, rest @ ..] = parsed.variants.as_slice()
            && first.eq_ignore_ascii_case("hepburn")
            && second.eq_ignore_ascii_case("heploc")
        {
            if rest.iter().any(|s| s.eq_ignore_ascii_case("alalc97")) {
                return None;
            }
            parsed.variants.splice(..2, ["alalc97".to_owned()]);
        }
        Some(parsed)
    }

    /// Parses a structurally valid Unicode BCP 47 locale identifier.
    ///
    /// Returns `None` for an empty, non-ASCII or over-long tag, a malformed subtag, a repeated
    /// variant, or a repeated extension singleton. The subtags keep the caller's case until
    /// [`Self::canonicalize`] runs.
    #[must_use]
    pub fn parse(tag: &str) -> Option<Self> {
        if tag.is_empty() || tag.len() > MAX_LANGUAGE_TAG_BYTES || !tag.is_ascii() {
            return None;
        }
        let parts: Vec<&str> = tag.split('-').collect();
        if parts.len() > MAX_LANGUAGE_TAG_BYTES {
            return None;
        }
        let mut cursor = Cursor {
            parts: &parts,
            index: 0,
        };
        let mut parsed = Self {
            language: String::new(),
            script: None,
            region: None,
            variants: Vec::new(),
            extensions: Vec::new(),
            private_use: Vec::new(),
        };
        if !cursor.parse_language_id(&mut parsed) {
            return None;
        }
        if !cursor.is_eos() && !cursor.parse_extensions(&mut parsed) {
            return None;
        }
        if !cursor.is_eos() {
            return None;
        }
        Some(parsed)
    }

    /// The language subtag, lowercased after canonicalization.
    #[must_use]
    pub fn language(&self) -> &str {
        &self.language
    }

    /// The script subtag, titlecased after canonicalization.
    #[must_use]
    pub fn script(&self) -> Option<&str> {
        self.script.as_deref()
    }

    /// The region subtag, uppercased after canonicalization.
    #[must_use]
    pub fn region(&self) -> Option<&str> {
        self.region.as_deref()
    }

    /// The variant subtags, in order.
    #[must_use]
    pub fn variants(&self) -> &[String] {
        &self.variants
    }

    /// The private-use subtags, without the `x` singleton.
    #[must_use]
    pub fn private_use(&self) -> &[String] {
        &self.private_use
    }

    /// The canonical language, script, region and variants, without extensions.
    #[must_use]
    pub fn base_name(&self) -> String {
        let mut out = String::with_capacity(MAX_LANGUAGE_TAG_BYTES);
        out.push_str(&self.language);
        for part in self.script.iter().chain(self.region.iter()) {
            out.push('-');
            out.push_str(part);
        }
        for variant in &self.variants {
            out.push('-');
            out.push_str(variant);
        }
        out
    }

    /// Applies the ECMA-402 canonical form: case rules, aliases, Unicode extension ordering,
    /// `true` removal, default-type elision, the `POSIX` variant move and extension ordering.
    pub fn canonicalize(&mut self) {
        self.language.make_ascii_lowercase();
        // The regular grandfathered tags that also satisfy the Unicode
        // locale grammar have whole-tag aliases (RFC 5646 registry).
        if self.script.is_none()
            && self.region.is_none()
            && let Some(variant) = self.variants.first()
        {
            let replacement = match (
                self.language.as_str(),
                variant.to_ascii_lowercase().as_str(),
            ) {
                ("art", "lojban") => Some("jbo"),
                ("zh", "guoyu") => Some("cmn"),
                ("zh", "hakka") => Some("hak"),
                ("zh", "xiang") => Some("hsn"),
                _ => None,
            };
            if let Some(language) = replacement {
                self.language = language.into();
                self.variants.remove(0);
            }
        }
        if let Some((_, alias)) = data::LANGUAGE_ALIASES
            .iter()
            .find(|(from, _)| *from == self.language)
        {
            self.apply_language_alias(alias);
        } else if self.language.len() == 3
            && let Some(alias) = services::language_alias(&self.language)
        {
            self.apply_language_alias(alias);
        }

        if let Some(script) = &mut self.script {
            titlecase(script);
            if let Some((_, alias)) = data::SCRIPT_ALIASES
                .iter()
                .find(|(from, _)| *from == script.as_str())
            {
                *script = (*alias).to_owned();
            }
        }
        if let Some(region) = &mut self.region {
            region.make_ascii_uppercase();
            if let Some((_, alias)) = data::REGION_ALIASES
                .iter()
                .find(|(from, _)| *from == region.as_str())
            {
                *region = (*alias).to_owned();
            }
        }
        for variant in &mut self.variants {
            variant.make_ascii_lowercase();
            if let Some((_, alias)) = data::VARIANT_ALIASES
                .iter()
                .find(|(from, _)| *from == variant.as_str())
            {
                *variant = (*alias).to_owned();
            }
        }

        self.variants.sort_unstable();
        if self.language == "hy" {
            if self.variants.iter().any(|v| v == "arevmda") {
                self.language = "hyw".into();
            }
            self.variants
                .retain(|v| !matches!(v.as_str(), "arevmda" | "arevela"));
        }
        if let Some(index) = self
            .variants
            .iter()
            .position(|variant| variant == data::POSIX_VARIANT)
        {
            self.variants.remove(index);
            self.add_unicode_keyword("va", "posix");
        }

        for extension in &mut self.extensions {
            for subtag in &mut extension.subtags {
                subtag.make_ascii_lowercase();
            }
            if extension.singleton == b'u' {
                extension.subtags = canonicalize_unicode_extension(&extension.subtags);
            }
        }
        for subtag in &mut self.private_use {
            subtag.make_ascii_lowercase();
        }

        // ICU orders extensions by singleton and keeps private use last. A sorted key with
        // `x` last reproduces that for the singletons ECMA-402 admits.
        self.extensions
            .sort_by_key(|extension| (extension.singleton == b'x', extension.singleton));
    }

    fn apply_language_alias(&mut self, alias: &str) {
        let mut parts = alias.split('-');
        let Some(language) = parts.next() else {
            return;
        };
        self.language = language.to_ascii_lowercase();
        for part in parts {
            if is_script_subtag(part) && self.script.is_none() {
                let mut script = part.to_owned();
                titlecase(&mut script);
                self.script = Some(script);
            } else if is_region_subtag(part) && self.region.is_none() {
                self.region = Some(part.to_ascii_uppercase());
            } else {
                let mut variant = part.to_owned();
                variant.make_ascii_lowercase();
                if !self.variants.contains(&variant) {
                    self.variants.push(variant);
                }
            }
        }
    }

    fn add_unicode_keyword(&mut self, key: &str, value: &str) {
        let extension = match self
            .extensions
            .iter_mut()
            .find(|extension| extension.singleton == b'u')
        {
            Some(extension) => extension,
            None => {
                self.extensions.push(Extension {
                    singleton: b'u',
                    subtags: Vec::new(),
                });
                self.extensions.last_mut().expect("just pushed")
            }
        };
        // Only add the keyword when the tag does not already name that key; a repeated key is
        // ignored by the canonicalizer anyway, but avoiding the append keeps the source clear.
        let has_key = extension
            .subtags
            .iter()
            .any(|subtag| subtag.len() == 2 && subtag == key);
        if !has_key {
            extension.subtags.push(key.to_owned());
            extension.subtags.push(value.to_owned());
        }
    }

    /// The value of Unicode extension `key` in the canonical tag, or `None` when the tag has no
    /// such key. A key with no type returns `Some("")`, as ICU's keyword lookup does.
    #[must_use]
    pub fn keyword_value(&self, key: &str) -> Option<String> {
        let extension = self
            .extensions
            .iter()
            .find(|extension| extension.singleton == b'u')?;
        let mut index = 0;
        while index < extension.subtags.len() && extension.subtags[index].len() != 2 {
            index += 1;
        }
        while index < extension.subtags.len() {
            let found = extension.subtags[index].clone();
            index += 1;
            let value_start = index;
            while index < extension.subtags.len() && extension.subtags[index].len() != 2 {
                index += 1;
            }
            if found == key {
                return Some(extension.subtags[value_start..index].join("-"));
            }
        }
        None
    }

    /// Replaces Unicode extension `key` with `value`, adding the extension when absent. A
    /// `None` value leaves the key without a type, which is how `numeric: true` is encoded.
    pub fn set_keyword(&mut self, key: &str, value: Option<&str>) {
        let Some(extension) = self
            .extensions
            .iter_mut()
            .find(|extension| extension.singleton == b'u')
        else {
            let mut subtags = vec![key.to_owned()];
            if let Some(value) = value {
                subtags.extend(value.split('-').map(str::to_owned));
            }
            self.extensions.push(Extension {
                singleton: b'u',
                subtags,
            });
            return;
        };
        let subtags = &mut extension.subtags;
        let mut rebuilt = Vec::with_capacity(subtags.len() + 2);
        let mut index = 0;
        while index < subtags.len() && subtags[index].len() != 2 {
            rebuilt.push(subtags[index].clone());
            index += 1;
        }
        let mut replaced = false;
        while index < subtags.len() {
            let found = subtags[index].clone();
            index += 1;
            let value_start = index;
            while index < subtags.len() && subtags[index].len() != 2 {
                index += 1;
            }
            if found == key {
                if !replaced {
                    rebuilt.push(found);
                    if let Some(value) = value {
                        rebuilt.extend(value.split('-').map(str::to_owned));
                    }
                    replaced = true;
                }
            } else {
                rebuilt.extend(subtags[value_start - 1..index].iter().cloned());
            }
        }
        if !replaced {
            rebuilt.push(key.to_owned());
            if let Some(value) = value {
                rebuilt.extend(value.split('-').map(str::to_owned));
            }
        }
        *subtags = rebuilt;
    }

    /// Replaces the language, script, region and variants that the corresponding `Intl.Locale`
    /// options name, keeping the extensions. A `None` field is left as it is.
    pub fn override_base(
        &mut self,
        language: Option<&str>,
        script: Option<&str>,
        region: Option<&str>,
        variants: Option<&str>,
    ) {
        if let Some(language) = language {
            self.language = language.to_owned();
        }
        if let Some(script) = script {
            self.script = Some(script.to_owned());
        }
        if let Some(region) = region {
            self.region = Some(region.to_owned());
        }
        if let Some(variants) = variants {
            self.variants = if variants.is_empty() {
                Vec::new()
            } else {
                variants.split('-').map(str::to_owned).collect()
            };
        }
    }
}

impl fmt::Display for LanguageTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.base_name())?;
        for extension in &self.extensions {
            f.write_str("-")?;
            write!(f, "{}", char::from(extension.singleton))?;
            for subtag in &extension.subtags {
                f.write_str("-")?;
                f.write_str(subtag)?;
            }
        }
        if !self.private_use.is_empty() {
            f.write_str("-x")?;
            for subtag in &self.private_use {
                f.write_str("-")?;
                f.write_str(subtag)?;
            }
        }
        Ok(())
    }
}

fn titlecase(script: &mut String) {
    let mut bytes = std::mem::take(script).into_bytes();
    if let Some(first) = bytes.first_mut() {
        first.make_ascii_uppercase();
    }
    for byte in &mut bytes[1..] {
        byte.make_ascii_lowercase();
    }
    *script = String::from_utf8(bytes).expect("ASCII in, ASCII out");
}

/// Parses and canonicalizes a tag, or returns `None` when it is not structurally valid.
#[must_use]
pub fn canonicalize_language_tag(tag: &str) -> Option<String> {
    let mut parsed = LanguageTag::parse_for_canonicalization(tag)?;
    parsed.canonicalize();
    Some(parsed.to_string())
}

/// `IsStructurallyValidLanguageTag`.
#[must_use]
pub fn is_structurally_valid_language_tag(tag: &str) -> bool {
    LanguageTag::parse(tag).is_some()
}

/// `isUnicodeLocaleIdentifierType`.
#[must_use]
pub fn is_unicode_locale_identifier_type(value: &str) -> bool {
    !value.is_empty()
        && value.split('-').all(|component| {
            (3..=8).contains(&component.len())
                && component.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

/// The validated options of an `Intl.Locale`. `None` is an absent option; `numeric` is a
/// tri-state so that an absent option leaves the tag's own `kn` keyword alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocaleOptions {
    /// `language`, a Unicode language subtag.
    pub language: Option<String>,
    /// `script`, a Unicode script subtag.
    pub script: Option<String>,
    /// `region`, a Unicode region subtag.
    pub region: Option<String>,
    /// `variants`, a `-`-joined list of Unicode variant subtags.
    pub variants: Option<String>,
    /// `calendar`, a Unicode locale identifier type.
    pub calendar: Option<String>,
    /// `collation`, a Unicode locale identifier type.
    pub collation: Option<String>,
    /// Preferred first day, as a number string or Unicode type.
    pub first_day_of_week: Option<String>,
    /// `hourCycle`, one of `h11`, `h12`, `h23` or `h24`.
    pub hour_cycle: Option<String>,
    /// `caseFirst`, one of `upper`, `lower` or `false`.
    pub case_first: Option<String>,
    /// `numeric`, which becomes the `kn` keyword.
    pub numeric: Option<bool>,
    /// `numberingSystem`, a Unicode locale identifier type.
    pub numbering_system: Option<String>,
}

fn weekday(fw: &str) -> &str {
    match fw.as_bytes() {
        [b'0'] => "sun",
        [n @ b'1'..=b'7'] => services::DAYS[(n - b'1') as usize],
        _ => fw,
    }
}

impl LocaleOptions {
    pub(crate) fn validate(&self) -> Result<(), LocaleOptionError> {
        let options = self;
        if let Some(language) = &options.language
            && !is_language_subtag(language)
        {
            return Err(LocaleOptionError::InvalidLanguage);
        }
        if let Some(script) = &options.script
            && !is_script_subtag(script)
        {
            return Err(LocaleOptionError::InvalidScript);
        }
        if let Some(region) = &options.region
            && !is_region_subtag(region)
        {
            return Err(LocaleOptionError::InvalidRegion);
        }
        if let Some(variants) = &options.variants {
            if variants.is_empty()
                || variants.starts_with('-')
                || variants.ends_with('-')
                || variants.contains("--")
            {
                return Err(LocaleOptionError::InvalidVariants);
            }
            let mut seen = Vec::new();
            for variant in variants.split('-') {
                if !is_variant_subtag(variant) {
                    return Err(LocaleOptionError::InvalidVariants);
                }
                let lowercase = variant.to_ascii_lowercase();
                if seen.contains(&lowercase) {
                    return Err(LocaleOptionError::InvalidVariants);
                }
                seen.push(lowercase);
            }
        }
        if let Some(calendar) = &options.calendar
            && !is_unicode_locale_identifier_type(calendar)
        {
            return Err(LocaleOptionError::InvalidCalendar);
        }
        if let Some(collation) = &options.collation
            && !is_unicode_locale_identifier_type(collation)
        {
            return Err(LocaleOptionError::InvalidCollation);
        }
        if let Some(fw) = options.first_day_of_week.as_deref()
            && !is_unicode_locale_identifier_type(weekday(fw))
        {
            return Err(LocaleOptionError::InvalidFirstDay);
        }
        if let Some(hour_cycle) = &options.hour_cycle
            && !matches!(hour_cycle.as_str(), "h11" | "h12" | "h23" | "h24")
        {
            return Err(LocaleOptionError::InvalidHourCycle);
        }
        if let Some(case_first) = &options.case_first
            && !matches!(case_first.as_str(), "upper" | "lower" | "false")
        {
            return Err(LocaleOptionError::InvalidCaseFirst);
        }
        if let Some(numbering_system) = &options.numbering_system
            && !is_unicode_locale_identifier_type(numbering_system)
        {
            return Err(LocaleOptionError::InvalidNumberingSystem);
        }

        Ok(())
    }
}

/// Why an `Intl.Locale` option was rejected. Every variant is a RangeError in WebKit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocaleOptionError {
    /// The tag is not structurally valid.
    InvalidTag,
    /// `language` is not a Unicode language subtag.
    InvalidLanguage,
    /// `script` is not a Unicode script subtag.
    InvalidScript,
    /// `region` is not a Unicode region subtag.
    InvalidRegion,
    /// `variants` is empty, malformed, or repeats a variant.
    InvalidVariants,
    /// `calendar` is not a Unicode locale identifier type.
    InvalidCalendar,
    /// `collation` is not a Unicode locale identifier type.
    InvalidCollation,
    /// Invalid fw keyword.
    InvalidFirstDay,
    /// `hourCycle` is not one of `h11`, `h12`, `h23`, `h24`.
    InvalidHourCycle,
    /// `caseFirst` is not one of `upper`, `lower`, `false`.
    InvalidCaseFirst,
    /// `numberingSystem` is not a Unicode locale identifier type.
    InvalidNumberingSystem,
}

impl LocaleOptionError {
    /// The message WebKit gives for this error.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::InvalidTag => "invalid language tag",
            Self::InvalidLanguage => "language is not a well-formed language value",
            Self::InvalidScript => "script is not a well-formed script value",
            Self::InvalidRegion => "region is not a well-formed region value",
            Self::InvalidVariants => "variants is not a well-formed variants value",
            Self::InvalidCalendar => "calendar is not a well-formed calendar value",
            Self::InvalidFirstDay => "firstDayOfWeek is not a well-formed firstDayOfWeek value",
            Self::InvalidCollation => "collation is not a well-formed collation value",
            Self::InvalidHourCycle => "hourCycle must be \"h11\", \"h12\", \"h23\", or \"h24\"",
            Self::InvalidCaseFirst => "caseFirst must be either \"upper\", \"lower\", or \"false\"",
            Self::InvalidNumberingSystem => {
                "numberingSystem is not a well-formed numbering system value"
            }
        }
    }
}

impl fmt::Display for LocaleOptionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for LocaleOptionError {}

/// A canonical `Intl.Locale`: the base language tag with the options applied to its `u`
/// extension. The getters read the resulting tag, so they need no locale-data defaults.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locale {
    tag: LanguageTag,
    // ICU preserves explicit "true" as an empty getter value. A bare
    // keyword instead yields "yes". Both serialize without a type.
    // ICU also preserves case in unrecognized option values.
    getter_values: Vec<(&'static str, String)>,
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.tag.fmt(f)
    }
}

impl Locale {
    /// Builds a locale from a tag and validated options.
    ///
    /// # Errors
    ///
    /// [`LocaleOptionError::InvalidTag`] for a malformed tag, or the option's variant when a
    /// value is not in the shape `Intl.Locale` requires.
    pub fn new(tag: &str, options: LocaleOptions) -> Result<Self, LocaleOptionError> {
        let mut tag =
            LanguageTag::parse_for_canonicalization(tag).ok_or(LocaleOptionError::InvalidTag)?;
        let getter_values = [
            ("ca", options.calendar.as_ref()),
            ("co", options.collation.as_ref()),
            ("fw", options.first_day_of_week.as_ref()),
            ("hc", options.hour_cycle.as_ref()),
            ("kf", options.case_first.as_ref()),
            ("nu", options.numbering_system.as_ref()),
        ]
        .into_iter()
        .filter_map(|(key, option)| {
            if let Some(value) = option {
                if value == "true" {
                    return Some((key, String::new()));
                }
                if value.bytes().any(|c| c.is_ascii_uppercase())
                    && !services::known_keyword(key, &value.to_ascii_lowercase())
                {
                    return Some((key, value.clone()));
                }
                return None;
            }
            tag.keyword_value(key)
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
                .then(|| (key, String::new()))
        })
        .collect();
        tag.canonicalize();

        options.validate()?;
        tag.override_base(
            options.language.as_deref(),
            options.script.as_deref(),
            options.region.as_deref(),
            options.variants.as_deref(),
        );
        if let Some(calendar) = &options.calendar {
            tag.set_keyword("ca", Some(calendar));
        }
        if let Some(collation) = &options.collation {
            tag.set_keyword("co", Some(collation));
        }
        if let Some(day) = options.first_day_of_week.as_deref() {
            tag.set_keyword("fw", Some(weekday(day)));
        }
        if let Some(hour_cycle) = &options.hour_cycle {
            tag.set_keyword("hc", Some(hour_cycle));
        }
        if let Some(case_first) = &options.case_first {
            tag.set_keyword("kf", Some(case_first));
        }
        if let Some(numeric) = options.numeric {
            tag.set_keyword("kn", if numeric { None } else { Some("false") });
        }
        if let Some(numbering_system) = &options.numbering_system {
            tag.set_keyword("nu", Some(numbering_system));
        }
        tag.canonicalize();
        Ok(Self { tag, getter_values })
    }

    /// Builds a locale from a tag with no options.
    ///
    /// # Errors
    ///
    /// [`LocaleOptionError::InvalidTag`] for a malformed tag.
    pub fn from_tag(tag: &str) -> Result<Self, LocaleOptionError> {
        Self::new(tag, LocaleOptions::default())
    }

    /// The canonical base name, without extensions.
    #[must_use]
    pub fn base_name(&self) -> String {
        self.tag.base_name()
    }

    /// The canonical language subtag.
    #[must_use]
    pub fn language(&self) -> &str {
        self.tag.language()
    }

    /// The canonical script subtag.
    #[must_use]
    pub fn script(&self) -> Option<&str> {
        self.tag.script()
    }

    /// The canonical region subtag.
    #[must_use]
    pub fn region(&self) -> Option<&str> {
        self.tag.region()
    }

    /// The `-`-joined variants, or `None` when the tag has none.
    #[must_use]
    pub fn variants(&self) -> Option<String> {
        let variants = self.tag.variants();
        (!variants.is_empty()).then(|| variants.join("-"))
    }

    fn locale_keyword(&self, key: &str) -> Option<String> {
        let value = self.tag.keyword_value(key)?;
        if let Some((_, raw)) = self.getter_values.iter().find(|(id, _)| *id == key) {
            return Some(raw.clone());
        }
        if value.is_empty() {
            Some("yes".into())
        } else {
            Some(value)
        }
    }

    /// The `ca` keyword value, or `None`.
    #[must_use]
    pub fn calendar(&self) -> Option<String> {
        self.locale_keyword("ca")
    }

    /// The `co` keyword value, or `None`.
    #[must_use]
    pub fn collation(&self) -> Option<String> {
        self.locale_keyword("co")
    }

    /// The `hc` keyword value, or `None`.
    #[must_use]
    pub fn hour_cycle(&self) -> Option<String> {
        self.locale_keyword("hc")
    }

    /// The `kf` keyword value, or `None`.
    #[must_use]
    pub fn case_first(&self) -> Option<String> {
        self.locale_keyword("kf")
    }

    /// The `nu` keyword value, or `None`.
    #[must_use]
    pub fn numbering_system(&self) -> Option<String> {
        self.locale_keyword("nu")
    }

    /// `numeric`: the `kn` keyword, where a key without a type means true.
    #[must_use]
    pub fn numeric(&self) -> bool {
        matches!(
            self.tag.keyword_value("kn").as_deref(),
            Some("") | Some("true")
        )
    }
}

struct Cursor<'a> {
    parts: &'a [&'a str],
    index: usize,
}

impl<'a> Cursor<'a> {
    fn current(&self) -> &'a str {
        self.parts.get(self.index).copied().unwrap_or("")
    }

    fn is_eos(&self) -> bool {
        self.index >= self.parts.len()
    }

    fn next(&mut self) -> bool {
        if self.is_eos() {
            return false;
        }
        self.index += 1;
        !self.is_eos()
    }

    fn parse_language_id(&mut self, tag: &mut LanguageTag) -> bool {
        if !is_language_subtag(self.current()) {
            return false;
        }
        tag.language = self.current().to_owned();
        if !self.next() {
            return true;
        }
        if is_script_subtag(self.current()) {
            tag.script = Some(self.current().to_owned());
            if !self.next() {
                return true;
            }
        }
        if is_region_subtag(self.current()) {
            tag.region = Some(self.current().to_owned());
            if !self.next() {
                return true;
            }
        }
        let mut seen = Vec::new();
        while is_variant_subtag(self.current()) {
            let lowercase = self.current().to_ascii_lowercase();
            if seen.contains(&lowercase) {
                return false;
            }
            seen.push(lowercase);
            tag.variants.push(self.current().to_owned());
            if !self.next() {
                return true;
            }
        }
        true
    }

    fn parse_extensions(&mut self, tag: &mut LanguageTag) -> bool {
        let mut singletons = HashSet::new();
        while !self.is_eos() {
            let singleton = self.current();
            if singleton.len() != 1 {
                return false;
            }
            let byte = singleton.as_bytes()[0];
            if !byte.is_ascii_alphanumeric() {
                return false;
            }
            if !singletons.insert(byte.to_ascii_lowercase()) {
                return false;
            }
            match byte.to_ascii_lowercase() {
                b'u' => {
                    if !self.next() {
                        return false;
                    }
                    let mut subtags = Vec::new();
                    if !self.parse_unicode_extension(&mut subtags) {
                        return false;
                    }
                    tag.extensions.push(Extension {
                        singleton: b'u',
                        subtags,
                    });
                }
                b't' => {
                    if !self.next() {
                        return false;
                    }
                    let mut subtags = Vec::new();
                    if !self.parse_transformed_extension(&mut subtags) {
                        return false;
                    }
                    tag.extensions.push(Extension {
                        singleton: b't',
                        subtags,
                    });
                }
                b'x' => {
                    if !self.next() {
                        return false;
                    }
                    let mut subtags = Vec::new();
                    if !self.parse_private_use(&mut subtags) {
                        return false;
                    }
                    tag.private_use = subtags;
                    // Private use must be the last extension.
                    return self.is_eos();
                }
                _ => {
                    if !self.next() {
                        return false;
                    }
                    let mut subtags = Vec::new();
                    if !self.parse_other_extension(&mut subtags) {
                        return false;
                    }
                    tag.extensions.push(Extension {
                        singleton: byte.to_ascii_lowercase(),
                        subtags,
                    });
                }
            }
        }
        true
    }

    fn parse_unicode_extension(&mut self, subtags: &mut Vec<String>) -> bool {
        let mut found = false;
        if is_unicode_extension_attribute(self.current()) {
            found = true;
            while is_unicode_extension_attribute(self.current()) {
                subtags.push(self.current().to_owned());
                if !self.next() {
                    return true;
                }
            }
        }
        if is_unicode_extension_key(self.current()) {
            found = true;
            loop {
                if !is_unicode_extension_key(self.current()) {
                    break;
                }
                subtags.push(self.current().to_owned());
                if !self.next() {
                    return true;
                }
                while is_unicode_extension_type_component(self.current()) {
                    subtags.push(self.current().to_owned());
                    if !self.next() {
                        return true;
                    }
                }
            }
        }
        found
    }

    fn parse_transformed_extension(&mut self, subtags: &mut Vec<String>) -> bool {
        let mut found = false;
        if is_language_subtag(self.current()) {
            found = true;
            subtags.push(self.current().to_owned());
            if !self.next() {
                return true;
            }
            if is_script_subtag(self.current()) {
                subtags.push(self.current().to_owned());
                if !self.next() {
                    return true;
                }
            }
            if is_region_subtag(self.current()) {
                subtags.push(self.current().to_owned());
                if !self.next() {
                    return true;
                }
            }
            let mut seen = Vec::new();
            while is_variant_subtag(self.current()) {
                let lowercase = self.current().to_ascii_lowercase();
                if seen.contains(&lowercase) {
                    return false;
                }
                seen.push(lowercase);
                subtags.push(self.current().to_owned());
                if !self.next() {
                    return true;
                }
            }
        }
        if is_transformed_key(self.current()) {
            found = true;
            loop {
                if !is_transformed_key(self.current()) {
                    break;
                }
                subtags.push(self.current().to_owned());
                if !self.next() {
                    return false;
                }
                if !is_transformed_value_component(self.current()) {
                    return false;
                }
                subtags.push(self.current().to_owned());
                if !self.next() {
                    return true;
                }
                while is_transformed_value_component(self.current()) {
                    subtags.push(self.current().to_owned());
                    if !self.next() {
                        return true;
                    }
                }
            }
        }
        found
    }

    fn parse_other_extension(&mut self, subtags: &mut Vec<String>) -> bool {
        if !is_other_extension_value(self.current()) {
            return false;
        }
        subtags.push(self.current().to_owned());
        if !self.next() {
            return true;
        }
        while is_other_extension_value(self.current()) {
            subtags.push(self.current().to_owned());
            if !self.next() {
                return true;
            }
        }
        true
    }

    fn parse_private_use(&mut self, subtags: &mut Vec<String>) -> bool {
        if !is_private_use_value(self.current()) {
            return false;
        }
        subtags.push(self.current().to_owned());
        if !self.next() {
            return true;
        }
        while is_private_use_value(self.current()) {
            subtags.push(self.current().to_owned());
            if !self.next() {
                return true;
            }
        }
        true
    }
}

/// `canonicalizeUnicodeExtensionsAfterICULocaleCanonicalization` plus the ordering the ICU
/// canonical form already applies. `subtags` is the flat attribute/key/type list after `u`.
fn canonicalize_unicode_extension(subtags: &[String]) -> Vec<String> {
    let mut attributes: Vec<String> = Vec::new();
    let mut keywords: Vec<(String, Vec<String>)> = Vec::new();
    let mut index = 0;
    while index < subtags.len() && subtags[index].len() != 2 {
        let attribute = subtags[index].clone();
        if !attributes.contains(&attribute) {
            attributes.push(attribute);
        }
        index += 1;
    }
    while index < subtags.len() {
        let key = subtags[index].clone();
        index += 1;
        let value_start = index;
        while index < subtags.len() && subtags[index].len() != 2 {
            index += 1;
        }
        if keywords.iter().any(|(existing, _)| *existing == key) {
            // ICU keeps the first spelling of a repeated key.
            continue;
        }
        let mut values = subtags[value_start..index].to_vec();
        if values == ["yes"] {
            values.clear();
        }
        values.retain(|value| value != data::UNICODE_TRUE);
        let joined = values.join("-");
        let mut canonical = match services::keyword_alias(&key, &joined) {
            Some(alias) => alias.split('-').map(str::to_owned).collect::<Vec<String>>(),
            None => values,
        };
        if canonical.join("-") == default_type(&key) {
            canonical.clear();
        }
        keywords.push((key, canonical));
    }
    attributes.sort();
    keywords.sort_by(|left, right| left.0.cmp(&right.0));

    let mut result = Vec::new();
    result.extend(attributes);
    for (key, values) in keywords {
        result.push(key);
        result.extend(values);
    }
    result
}

fn default_type(key: &str) -> &'static str {
    data::UNICODE_DEFAULT_TYPES
        .iter()
        .find(|(candidate, _)| *candidate == key)
        .map_or("", |(_, value)| *value)
}

// ---------------------------------------------------------------------------
// CanonicalizeLocaleList. IntlObject.cpp.
// ---------------------------------------------------------------------------

/// The observable operations of `CanonicalizeLocaleList`, so a VM keeps every getter,
/// `toString` call and exception in its own frame.
///
/// `Value` is the host's JavaScript value and `Object` its result of `ToObject`. `undefined`
/// is checked before anything else; a string or an `Intl.Locale` becomes one entry without
/// `ToObject`; every other input is read as an array-like in index order.
pub trait LocaleListSource {
    type Value;
    type Object;

    /// Whether the argument is `undefined` (a missing argument is `undefined` in ECMA-402).
    fn is_undefined(&mut self, value: &Self::Value) -> bool;

    /// The locale of a string or `Intl.Locale` value, which `CanonicalizeLocaleList` handles as
    /// a one-entry list without calling `ToObject`. `None` for every other value.
    fn single_locale(&mut self, value: &Self::Value) -> Option<String>;

    /// `ToObject`.
    fn to_object(&mut self, value: Self::Value) -> Result<Self::Object, LocaleListError>;

    /// `ToLength(Get(object, "length"))`.
    fn length(&mut self, object: &Self::Object) -> Result<u64, LocaleListError>;

    /// `HasProperty(object, index)`.
    fn has_index(&mut self, object: &Self::Object, index: u64) -> Result<bool, LocaleListError>;

    /// `Get(object, index)`.
    fn get_index(
        &mut self,
        object: &Self::Object,
        index: u64,
    ) -> Result<Self::Value, LocaleListError>;

    /// Whether a value is a string or an object; other values throw the locale TypeError.
    fn is_string_or_object(&mut self, value: &Self::Value) -> bool;

    /// `ToString`, or the internal `[[Locale]]` of an `Intl.Locale` element.
    fn to_string(&mut self, value: Self::Value) -> Result<String, LocaleListError>;
}

fn canonicalize_one(tag: &str) -> Result<String, LocaleListError> {
    canonicalize_language_tag(tag)
        .ok_or_else(|| LocaleListError::RangeError(format!("invalid language tag: {tag}")))
}

fn push_unique(seen: &mut Vec<String>, set: &mut HashSet<String>, tag: String) {
    if set.insert(tag.clone()) {
        seen.push(tag);
    }
}

/// `CanonicalizeLocaleList`: the canonical tags of `locales`, in first-seen order.
///
/// # Errors
///
/// A [`LocaleListError`] from the source, a TypeError for an element that is neither a string
/// nor an object, or a RangeError for an invalid tag or an over-long list.
pub fn canonicalize_locale_list<S: LocaleListSource>(
    source: &mut S,
    locales: S::Value,
) -> Result<Vec<String>, LocaleListError> {
    let mut seen = Vec::new();
    let mut seen_set = HashSet::new();

    if source.is_undefined(&locales) {
        return Ok(seen);
    }
    if let Some(tag) = source.single_locale(&locales) {
        let canonical = canonicalize_one(&tag)?;
        push_unique(&mut seen, &mut seen_set, canonical);
        return Ok(seen);
    }

    let object = source.to_object(locales)?;
    let length = source.length(&object)?;
    if length > MAX_LOCALE_LIST_LENGTH {
        return Err(LocaleListError::RangeError(
            "locale list has too many entries".to_owned(),
        ));
    }
    for index in 0..length {
        if !source.has_index(&object, index)? {
            continue;
        }
        let value = source.get_index(&object, index)?;
        if !source.is_string_or_object(&value) {
            return Err(LocaleListError::TypeError(
                "locale value must be a string or object".to_owned(),
            ));
        }
        let tag = source.to_string(value)?;
        let canonical = canonicalize_one(&tag)?;
        push_unique(&mut seen, &mut seen_set, canonical);
    }
    Ok(seen)
}

/// A realm's `Intl` namespace. It has no state; a realm owns one so the operation is not
/// shared between realms, and `getCanonicalLocales` is installed as a property of that
/// namespace by the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IntlNamespace;

impl IntlNamespace {
    /// A namespace for one realm.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// `Intl.getCanonicalLocales(locales)`.
    ///
    /// # Errors
    ///
    /// As [`canonicalize_locale_list`].
    pub fn get_canonical_locales<S: LocaleListSource>(
        &self,
        source: &mut S,
        locales: S::Value,
    ) -> Result<Vec<String>, LocaleListError> {
        canonicalize_locale_list(source, locales)
    }
}

// ---------------------------------------------------------------------------
// Locale matching. IntlObject.cpp.
// ---------------------------------------------------------------------------

/// `removeUnicodeLocaleExtension`: the tag without its `-u-` extension.
#[must_use]
pub fn remove_unicode_locale_extension(locale: &str) -> String {
    let mut parts = locale.split('-');
    let Some(first) = parts.next() else {
        return String::new();
    };
    let mut out = vec![first];
    let mut at_private = false;
    let mut skipping = false;
    for part in parts {
        if skipping {
            if part.len() > 1 {
                continue;
            }
            skipping = false;
        }
        if part == "x" {
            at_private = true;
        }
        if !at_private && part == "u" {
            skipping = true;
            continue;
        }
        out.push(part);
    }
    out.join("-")
}

/// `BestAvailableLocale`, with `available` deciding membership.
#[must_use]
pub fn best_available_locale(
    locale: &str,
    mut available: impl FnMut(&str) -> bool,
) -> Option<String> {
    let mut candidate = locale.to_owned();
    while !candidate.is_empty() {
        if available(&candidate) {
            return Some(candidate);
        }
        let mut position = candidate.rfind('-')?;
        if position >= 2 && candidate.as_bytes()[position - 2] == b'-' {
            position -= 2;
        }
        candidate.truncate(position);
    }
    None
}

/// The result of `LookupMatcher`: the chosen locale, and the Unicode extension of the request
/// that produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatcherResult {
    /// The available locale, or the default locale when none matched.
    pub locale: String,
    /// The `-u-` extension of the matching request, if it had one.
    pub extension: Option<String>,
    /// The byte index of the `-u-` extension in the matching request.
    pub extension_index: usize,
}

/// `LookupMatcher` (and `BestFitMatcher`, which WebKit also lowers to lookup).
#[must_use]
pub fn lookup_matcher(
    available: &[String],
    requested: &[String],
    default_locale: &str,
) -> MatcherResult {
    let mut matched = None;
    let mut last_locale = String::new();
    let mut last_no_extension = String::new();
    for locale in requested {
        let no_extension = remove_unicode_locale_extension(locale);
        last_locale.clone_from(locale);
        last_no_extension.clone_from(&no_extension);
        if let Some(found) = best_available_locale(&no_extension, |candidate| {
            available.iter().any(|entry| entry == candidate)
        }) {
            matched = Some(found);
            break;
        }
    }
    match matched {
        Some(locale) => {
            let (extension, extension_index) = if last_locale != last_no_extension {
                unicode_extension(&last_locale)
                    .map_or((None, 0), |(text, index)| (Some(text), index))
            } else {
                (None, 0)
            };
            MatcherResult {
                locale,
                extension,
                extension_index,
            }
        }
        None => MatcherResult {
            locale: default_locale.to_owned(),
            extension: None,
            extension_index: 0,
        },
    }
}

/// The `-u-...` slice of `locale`, up to the next singleton, and its byte index.
fn unicode_extension(locale: &str) -> Option<(String, usize)> {
    if !locale.is_ascii() {
        return None;
    }
    let start = locale.find("-u-")?;
    let bytes = locale.as_bytes();
    let mut end = start + 3;
    while end < bytes.len() {
        let Some(offset) = locale[end..].find('-') else {
            end = bytes.len();
            break;
        };
        let dash = end + offset;
        if dash + 2 < bytes.len() && bytes[dash + 2] == b'-' {
            end = dash;
            break;
        }
        end = dash + 1;
    }
    Some((locale[start..end].to_owned(), start))
}

/// `unicodeExtensionComponents`: the attributes and key/type entries of a `-u-...` extension,
/// with a key's type kept as one `-`-joined string.
#[must_use]
pub fn unicode_extension_components(extension: &str) -> Vec<String> {
    let length = extension.len();
    if length < 3 || !extension.is_ascii() {
        return Vec::new();
    }
    let bytes = extension.as_bytes();
    let mut subtags = Vec::new();
    let mut subtag_start = 3; // Skip the leading `-u-`.
    let mut value_start = 3;
    let mut is_leading = true;
    for index in 3..length {
        if bytes[index] != b'-' {
            continue;
        }
        if index - subtag_start == 2 {
            if subtag_start - value_start > 1 {
                subtags.push(extension[value_start..subtag_start - 1].to_owned());
            }
            subtags.push(extension[subtag_start..index].to_owned());
            value_start = index + 1;
            is_leading = false;
        } else if is_leading {
            subtags.push(extension[subtag_start..index].to_owned());
            value_start = index + 1;
        }
        subtag_start = index + 1;
    }
    if length - subtag_start == 2 {
        if subtag_start - value_start > 1 {
            subtags.push(extension[value_start..subtag_start - 1].to_owned());
        }
        value_start = subtag_start;
    }
    subtags.push(extension[value_start..length].to_owned());
    subtags
}

/// `LookupSupportedLocales`: the requested locales that have an available match.
#[must_use]
pub fn lookup_supported_locales(available: &[String], requested: &[String]) -> Vec<String> {
    let mut subset = Vec::new();
    for locale in requested {
        let no_extensions = remove_unicode_locale_extension(locale);
        if best_available_locale(&no_extensions, |candidate| {
            available.iter().any(|entry| entry == candidate)
        })
        .is_some()
        {
            subset.push(locale.clone());
        }
    }
    subset
}

/// The `localeMatcher` option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocaleMatcher {
    /// `LookupMatcher`.
    Lookup,
    /// `BestFitMatcher`. WebKit lowers it to lookup.
    BestFit,
}

/// The locale data `ResolveLocale` asks the host for. No defaults are invented here.
pub trait LocaleData {
    /// The supported values for `key` in `locale`, with the locale's default first. An empty
    /// slice means the host has no data for the key, which skips it.
    fn supported_values(&mut self, locale: &str, key: &str) -> Vec<String>;
}

/// The options `ResolveLocale` receives for its relevant extension keys.
///
/// A key that is absent means the option was `undefined`; a key set to `None` means the option
/// was `null` and removes the extension; `Some(value)` is an explicit string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolveLocaleOptions {
    values: Vec<(String, Option<String>)>,
}

impl ResolveLocaleOptions {
    /// No options.
    #[must_use]
    pub const fn new() -> Self {
        Self { values: Vec::new() }
    }

    /// Sets an explicit string option.
    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.put(key, Some(value.into()));
    }

    /// Sets the option to `null`, which removes its extension.
    pub fn remove(&mut self, key: &str) {
        self.put(key, None);
    }

    fn put(&mut self, key: &str, value: Option<String>) {
        if let Some(entry) = self.values.iter_mut().find(|(name, _)| name == key) {
            entry.1 = value;
        } else {
            self.values.push((key.to_owned(), value));
        }
    }

    fn get(&self, key: &str) -> Option<&Option<String>> {
        self.values
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }
}

/// The result of `ResolveLocale`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedLocale {
    /// The available locale with the supported `-u-` additions, if any.
    pub locale: String,
    /// The available locale found by the matcher, without extensions.
    pub data_locale: String,
    /// The chosen value per relevant key, in the order of `relevant_keys`.
    pub extensions: Vec<(String, String)>,
}

/// `ResolveLocale`: the matcher plus the relevant extension keys.
///
/// `relevant_keys` are the extension keys the caller supports (`ca`, `co`, `hc`, `kf`, `kn`,
/// `nu` in the pinned source); `options` are the matching options; `locale_data` supplies each
/// key's supported values for the found locale.
#[must_use]
pub fn resolve_locale(
    available: &[String],
    requested: &[String],
    default_locale: &str,
    matcher: LocaleMatcher,
    options: &ResolveLocaleOptions,
    relevant_keys: &[&str],
    locale_data: &mut impl LocaleData,
) -> ResolvedLocale {
    let matcher_result = match matcher {
        LocaleMatcher::Lookup | LocaleMatcher::BestFit => {
            lookup_matcher(available, requested, default_locale)
        }
    };
    let mut found_locale = matcher_result.locale.clone();
    let subtags = matcher_result
        .extension
        .as_deref()
        .map(unicode_extension_components)
        .unwrap_or_default();
    let mut extensions = Vec::new();
    let mut supported = String::from("-u");
    for key in relevant_keys {
        let key_position = subtags.iter().position(|subtag| subtag == key);
        let option = options.get(key);
        if key_position.is_none() && option.is_none() {
            continue;
        }
        let data = locale_data.supported_values(&found_locale, key);
        let Some(default_value) = data.first().cloned() else {
            continue;
        };
        let mut value = default_value;
        let mut addition = String::new();
        if let Some(position) = key_position {
            if let Some(requested_value) = subtags.get(position + 1) {
                if requested_value.len() > 2
                    && let Some(index) = data.iter().position(|entry| entry == requested_value)
                {
                    value.clone_from(&data[index]);
                    addition = format!("-{key}-{value}");
                }
            } else if data.iter().any(|entry| entry == "true") {
                value = "true".to_owned();
                addition = format!("-{key}");
            }
        }
        if let Some(option) = option {
            match option {
                None => {
                    if !value.is_empty() {
                        value.clear();
                        addition.clear();
                    }
                }
                Some(requested_value) => {
                    if data.iter().any(|entry| entry == requested_value)
                        && requested_value != &value
                    {
                        value.clone_from(requested_value);
                        addition.clear();
                    }
                }
            }
        }
        supported.push_str(&addition);
        extensions.push(((*key).to_owned(), value));
    }
    if supported.len() > 2 {
        let index = matcher_result.extension_index.min(found_locale.len());
        found_locale.insert_str(index, &supported);
    }
    ResolvedLocale {
        locale: found_locale,
        data_locale: matcher_result.locale,
        extensions,
    }
}
