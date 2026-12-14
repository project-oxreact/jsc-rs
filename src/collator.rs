// SPDX-License-Identifier: BSD-3-Clause
//! Locale collation from the system ICU. Without the `system-icu` feature there
//! is no collation: [`Collator::open`] returns `None` and `Intl.Collator` is not
//! installed.

#[cfg(feature = "system-icu")]
mod icu;
#[cfg(feature = "system-icu")]
pub(crate) use icu::{Collator, available_locales, collations};

#[cfg(not(feature = "system-icu"))]
mod absent {
    #[derive(Debug)]
    pub(crate) enum Collator {}

    impl Collator {
        pub(crate) fn open(_: &str, _: super::Attributes) -> Option<Self> {
            None
        }
        pub(crate) fn ignores_punctuation(&self) -> bool {
            match *self {}
        }
        pub(crate) fn compare(&self, _: &[u16], _: &[u16]) -> Option<i32> {
            match *self {}
        }
    }

    pub(crate) fn available_locales() -> &'static [String] {
        &[]
    }

    pub(crate) fn collations(_: &str) -> Vec<String> {
        Vec::new()
    }
}
#[cfg(not(feature = "system-icu"))]
pub(crate) use absent::{Collator, available_locales, collations};

/// Whether this build can collate.
pub(crate) const AVAILABLE: bool = cfg!(feature = "system-icu");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sensitivity {
    Base,
    Accent,
    Case,
    Variant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaseFirst {
    Upper,
    Lower,
    False,
}

/// The settings `IntlCollator::initializeCollator` passes to `ucol_setAttribute`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Attributes {
    pub(crate) sensitivity: Sensitivity,
    pub(crate) case_first: CaseFirst,
    pub(crate) numeric: bool,
    /// `None` keeps the locale's own alternate handling (Thai ignores punctuation).
    #[cfg_attr(not(feature = "system-icu"), allow(dead_code))]
    pub(crate) ignore_punctuation: Option<bool>,
}
