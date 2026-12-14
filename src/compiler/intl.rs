// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Intrinsic frames for `Intl.getCanonicalLocales` and `Intl.Locale`.
//!
//! The observable conversions (ToString, ToObject, Get, HasProperty, ToLength, ToBoolean and
//! the user hooks they call) run in these VM frames, in the order of the pinned
//! `IntlObject.cpp` `CanonicalizeLocaleList` and `IntlLocale.cpp` `initializeLocale`. The
//! canonicalization and validation themselves stay in [`crate::intl`].

mod collator;
mod frame;
