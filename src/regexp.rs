// SPDX-License-Identifier: BSD-2-Clause
//
// This file adapts the regular expression flag handling from WebKit:
//
//   Source/JavaScriptCore/yarr/YarrFlags.h
//   Source/JavaScriptCore/yarr/YarrFlags.cpp
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// Copyright (C) 2019 Sony Interactive Entertainment Inc.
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

//! JavaScript regular expression flags.
//!
//! This is a port of `JSC::Yarr::parseFlags` and `JSC::Yarr::flagsString`.
//! Parsing accepts the eight flag characters defined by the JavaScript
//! grammar, rejects duplicates, rejects any other code unit and rejects
//! combining the `u` and `v` Unicode modes. Serialization always emits the
//! flags in the canonical alphabetical order `d`, `g`, `i`, `m`, `s`, `u`,
//! `v`, `y`.

use core::fmt;

/// The number of flag characters recognized by the JavaScript grammar.
pub const FLAG_COUNT: usize = 8;

/// A set of JavaScript regular expression flags.
///
/// The bits correspond to `JSC::Yarr::Flags`. Unknown bits are preserved but
/// are never produced by [`parse_flags`] or [`parse_flags_latin1`], and they
/// are ignored by [`flags_string`].
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[repr(transparent)]
pub struct Flags(u16);

impl Flags {
    /// No flags.
    pub const EMPTY: Self = Self(0);

    /// `d`: generate indices for substring matches.
    pub const HAS_INDICES: Self = Self(1 << 0);

    /// `g`: global search.
    pub const GLOBAL: Self = Self(1 << 1);

    /// `i`: case-insensitive search.
    pub const IGNORE_CASE: Self = Self(1 << 2);

    /// `m`: multiline search.
    pub const MULTILINE: Self = Self(1 << 3);

    /// `s`: `.` matches newlines.
    pub const DOT_ALL: Self = Self(1 << 4);

    /// `u`: Unicode mode.
    pub const UNICODE: Self = Self(1 << 5);

    /// `v`: Unicode sets mode.
    pub const UNICODE_SETS: Self = Self(1 << 6);

    /// `y`: sticky search.
    pub const STICKY: Self = Self(1 << 7);

    /// The sentinel used by `JSC::Yarr::Flags::DeletedValue`.
    ///
    /// It is not a JavaScript flag and never appears in a serialized flag
    /// string.
    pub const DELETED_VALUE: Self = Self(1 << FLAG_COUNT);

    /// Every recognized flag.
    ///
    /// This includes both [`Flags::UNICODE`] and [`Flags::UNICODE_SETS`] so
    /// that the full bit layout can be represented. A set produced by
    /// parsing can never contain both.
    pub const ALL: Self = Self(
        Self::HAS_INDICES.0
            | Self::GLOBAL.0
            | Self::IGNORE_CASE.0
            | Self::MULTILINE.0
            | Self::DOT_ALL.0
            | Self::UNICODE.0
            | Self::UNICODE_SETS.0
            | Self::STICKY.0,
    );

    /// Returns the raw bit set.
    #[must_use]
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Returns whether every flag in `other` is present.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Returns the union of this set and `other`.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl fmt::Display for Flags {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&flags_string(*self), formatter)
    }
}

/// The flag characters in canonical serialization order.
const FLAG_TABLE: [(u8, Flags); FLAG_COUNT] = [
    (b'd', Flags::HAS_INDICES),
    (b'g', Flags::GLOBAL),
    (b'i', Flags::IGNORE_CASE),
    (b'm', Flags::MULTILINE),
    (b's', Flags::DOT_ALL),
    (b'u', Flags::UNICODE),
    (b'v', Flags::UNICODE_SETS),
    (b'y', Flags::STICKY),
];

/// Parses JavaScript regular expression flags from UTF-16 code units.
///
/// Returns `None` when a code unit is not one of `d`, `g`, `i`, `m`, `s`,
/// `u`, `v` or `y`, when a flag is duplicated, or when both `u` and `v` are
/// present.
#[must_use]
pub fn parse_flags(code_units: &[u16]) -> Option<Flags> {
    parse_code_units(code_units.iter().copied())
}

/// Parses JavaScript regular expression flags from Latin-1 code units.
///
/// Each byte is interpreted as one code unit. Returns `None` under the same
/// conditions as [`parse_flags`].
#[must_use]
pub fn parse_flags_latin1(code_units: &[u8]) -> Option<Flags> {
    parse_code_units(code_units.iter().copied().map(u16::from))
}

fn parse_code_units(code_units: impl IntoIterator<Item = u16>) -> Option<Flags> {
    let mut flags = Flags::EMPTY;
    for code_unit in code_units {
        let flag = flag_for_code_unit(code_unit)?;
        if flags.contains(flag) {
            return None;
        }
        flags = flags.union(flag);
    }

    // Only one of the Unicode modes may be selected at a time.
    if flags.contains(Flags::UNICODE) && flags.contains(Flags::UNICODE_SETS) {
        return None;
    }

    Some(flags)
}

fn flag_for_code_unit(code_unit: u16) -> Option<Flags> {
    FLAG_TABLE
        .iter()
        .find_map(|&(key, flag)| (u16::from(key) == code_unit).then_some(flag))
}

/// A serialized JavaScript regular expression flag string.
///
/// The stored characters are ASCII and, like `JSC::Yarr::FlagsString`, the
/// backing array keeps a trailing null terminator after the observable
/// characters.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FlagsString {
    characters: [u8; FLAG_COUNT + 1],
    length: u8,
}

impl FlagsString {
    /// Returns the flag characters as Latin-1 code units.
    #[must_use]
    pub fn as_latin1(&self) -> &[u8] {
        &self.characters[..usize::from(self.length)]
    }

    /// Returns the flag characters as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_latin1()).expect("regular expression flags are ASCII")
    }
}

impl AsRef<[u8]> for FlagsString {
    fn as_ref(&self) -> &[u8] {
        self.as_latin1()
    }
}

impl fmt::Display for FlagsString {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Serializes a flag set in canonical JavaScript order.
///
/// Flags that are not recognized by the canonical flag table are ignored,
/// matching the upstream implementation.
#[must_use]
pub fn flags_string(flags: Flags) -> FlagsString {
    let mut string = FlagsString::default();
    let mut index = 0;
    for (key, flag) in FLAG_TABLE {
        if flags.contains(flag) {
            string.characters[index] = key;
            index += 1;
        }
    }

    debug_assert!(index < string.characters.len());
    string.length = index as u8;
    string
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags_from_keys(keys: &[u8]) -> Flags {
        parse_flags_latin1(keys).expect("keys are valid")
    }

    #[test]
    fn empty_input_parses_to_empty_flags() {
        assert_eq!(parse_flags_latin1(b""), Some(Flags::EMPTY));
        assert_eq!(parse_flags(&[]), Some(Flags::EMPTY));
        assert_eq!(flags_string(Flags::EMPTY).as_str(), "");
    }

    #[test]
    fn every_flag_parses_from_latin1_and_utf16() {
        for &(key, flag) in &FLAG_TABLE {
            assert_eq!(parse_flags_latin1(&[key]), Some(flag));
            assert_eq!(parse_flags(&[u16::from(key)]), Some(flag));
        }
    }

    #[test]
    fn latin1_and_utf16_agree_for_every_latin1_code_unit() {
        for code_unit in 0..=u8::MAX {
            assert_eq!(
                parse_flags_latin1(&[code_unit]),
                parse_flags(&[u16::from(code_unit)])
            );
        }
    }

    #[test]
    fn all_valid_flags_parse_regardless_of_input_order() {
        let expected = Flags::HAS_INDICES
            .union(Flags::GLOBAL)
            .union(Flags::IGNORE_CASE)
            .union(Flags::MULTILINE)
            .union(Flags::DOT_ALL)
            .union(Flags::UNICODE)
            .union(Flags::STICKY);

        assert_eq!(parse_flags_latin1(b"yusmidg"), Some(expected));
        assert_eq!(
            parse_flags(&"yusmidg".encode_utf16().collect::<Vec<_>>()),
            Some(expected)
        );
        assert_eq!(flags_string(expected).as_str(), "dgimsuy");
    }

    #[test]
    fn unicode_sets_flag_serializes_in_canonical_order() {
        let expected = Flags::HAS_INDICES
            .union(Flags::GLOBAL)
            .union(Flags::IGNORE_CASE)
            .union(Flags::MULTILINE)
            .union(Flags::DOT_ALL)
            .union(Flags::UNICODE_SETS)
            .union(Flags::STICKY);
        let flags = flags_from_keys(b"yvsmigd");
        assert_eq!(flags, expected);
        assert_eq!(flags.to_string(), "dgimsvy");
    }

    #[test]
    fn duplicates_are_rejected() {
        for &(key, _) in &FLAG_TABLE {
            assert_eq!(parse_flags_latin1(&[key, key]), None);
            assert_eq!(parse_flags(&[u16::from(key), u16::from(key)]), None);
        }
    }

    #[test]
    fn duplicate_after_other_flags_is_rejected() {
        assert_eq!(parse_flags_latin1(b"gig"), None);
        assert_eq!(parse_flags_latin1(b"dgimsygg"), None);
    }

    #[test]
    fn unicode_modes_are_mutually_exclusive() {
        assert_eq!(parse_flags_latin1(b"uv"), None);
        assert_eq!(parse_flags_latin1(b"vu"), None);
        assert_eq!(parse_flags(&[u16::from(b'u'), u16::from(b'v')]), None);
        assert_eq!(parse_flags_latin1(b"dgimsuvy"), None);
    }

    #[test]
    fn invalid_ascii_is_rejected() {
        for code_unit in [
            b'D', b'G', b'I', b'M', b'S', b'U', b'V', b'Y', b'a', b'0', b'1', b'/', b' ', b'\0',
            b'\n', 0x7f,
        ] {
            assert_eq!(parse_flags_latin1(&[code_unit]), None);
            assert_eq!(parse_flags(&[u16::from(code_unit)]), None);
        }
    }

    #[test]
    fn non_ascii_code_units_are_rejected() {
        for code_unit in [
            0x80, 0xa0, 0xe9, 0xff, 0x0100, 0xd800, 0xdc00, 0xd83d, 0xde00, 0xffff,
        ] {
            assert_eq!(parse_flags(&[code_unit]), None);
        }

        for code_unit in [0x80, 0xa0, 0xe9, 0xff] {
            assert_eq!(parse_flags_latin1(&[code_unit]), None);
        }
    }

    #[test]
    fn non_bmp_character_encoded_as_surrogate_pair_is_rejected() {
        assert_eq!(parse_flags(&[0xd83d, 0xde00]), None);
    }

    #[test]
    fn valid_prefix_followed_by_invalid_code_unit_is_rejected() {
        assert_eq!(parse_flags_latin1(b"gi\0"), None);
        assert_eq!(parse_flags(&[u16::from(b'g'), u16::from(b'i'), 0xe9]), None);
    }

    #[test]
    fn serialization_uses_alphabetical_order() {
        for &(key, flag) in &FLAG_TABLE {
            assert_eq!(flags_string(flag).as_latin1(), &[key]);
        }

        assert_eq!(
            flags_string(Flags::STICKY.union(Flags::GLOBAL)).as_str(),
            "gy"
        );
        assert_eq!(flags_string(Flags::ALL).as_str(), "dgimsuvy");
    }

    #[test]
    fn serialization_ignores_non_flag_bits() {
        assert_eq!(
            flags_string(Flags::ALL.union(Flags::DELETED_VALUE)).as_str(),
            "dgimsuvy"
        );
        assert_eq!(flags_string(Flags::DELETED_VALUE).as_str(), "");
    }

    #[test]
    fn flag_bits_match_upstream_layout() {
        assert_eq!(Flags::ALL.bits(), 0x00ff);
        assert_eq!(Flags::DELETED_VALUE.bits(), 0x0100);
        assert_eq!(Flags::HAS_INDICES.bits(), 0x0001);
        assert_eq!(Flags::STICKY.bits(), 0x0080);
    }

    #[test]
    fn contains_and_union_are_bitwise() {
        assert!(Flags::ALL.contains(Flags::UNICODE));
        assert!(!Flags::UNICODE.contains(Flags::UNICODE_SETS));
        assert!(Flags::EMPTY.contains(Flags::EMPTY));
        assert_eq!(Flags::GLOBAL.union(Flags::STICKY), flags_from_keys(b"gy"));
    }

    #[test]
    fn serialization_round_trips_every_parseable_subset() {
        for bits in 0..=u16::from(u8::MAX) {
            let flags = Flags(bits);
            if flags.contains(Flags::UNICODE) && flags.contains(Flags::UNICODE_SETS) {
                continue;
            }
            let serialized = flags_string(flags);
            assert_eq!(parse_flags_latin1(serialized.as_latin1()), Some(flags));
        }
    }

    #[test]
    fn a_single_code_unit_parses_only_when_it_is_a_flag() {
        for code_unit in 0..=u16::MAX {
            let is_flag = FLAG_TABLE
                .iter()
                .any(|&(key, _)| u16::from(key) == code_unit);
            assert_eq!(parse_flags(&[code_unit]).is_some(), is_flag);
        }
    }

    #[test]
    fn flags_string_exposes_ascii_slice_without_terminator() {
        let string = flags_string(flags_from_keys(b"midg"));
        assert_eq!(string.as_latin1(), b"dgim");
        assert_eq!(string.as_str(), "dgim");
        assert_eq!(string.as_ref(), b"dgim");
        assert_eq!(string.to_string(), "dgim");
    }
}
