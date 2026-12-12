// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND (LGPL-2.1-or-later OR MPL-1.1 OR GPL-2.0-only)
//
// The expression above covers the whole file: the structure and tests are original jsc-rs
// work (BSD-3-Clause, see the repository LICENSE), while the parsing rules are adapted from
// the WebKit files whose complete notices follow the module documentation. The adapted
// portions stay under those terms; the BSD-3-Clause grant does not replace them.
//! The legacy fallback of `Date.parse`: RFC 2822-like and informal English date strings.
//!
//! This is a safe Rust port of `WTF::parseDate(std::span<const Latin1Character>, bool&)` in
//! `Source/WTF/wtf/DateMath.cpp` of WebKit revision
//! `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`, with the small helpers it uses from
//! `Source/WTF/wtf/ASCIICType.h`, `Source/WTF/wtf/text/ParsingUtilities.h` and
//! `Source/WTF/wtf/text/StringCommon.h`. It completes [`crate::date_parse`], which stops at
//! [`DateStringParse::LegacyFallback`] when the ISO path rejects a string.
//!
//! # Accepted forms
//!
//! The comment in the original lists them. All of these parse:
//!
//! ```text
//! Tuesday, 09-Nov-99 23:12:40 GMT
//! Sat, 01-Jan-2000 08:00:00 GMT
//! Sat, 01 Jan 2000 08:00:00 GMT
//! 01 Jan 99 22:00 +0100
//! [Wednesday] January 09 1999 23:12:40 GMT
//! [Wednesday] January 09 23:12:40 GMT 1999
//! 12/31/1999 11:59 PM        2000/01/02        Jan 1          January29
//! ```
//!
//! The weekday is ignored. A month is its English name or any prefix of at least three
//! letters that matches the start of a name (`Sep`, `Sept`, `Septxyz`, case-blind). A
//! parenthesised comment counts as white space and nests. A two-digit year `00..=49` is
//! 20xx and `50..=99` is 19xx; no year at all means 2000. There is no calendar validation
//! beyond the field ranges: `Feb 31 2000` is March 2.
//!
//! The time zone is `GMT`, `UTC`, one of the RFC 822 names (`UT`, `EST`, `EDT`, `CST`,
//! `CDT`, `MST`, `MDT`, `PST`, `PDT`), or a numeric offset (`+0100`, `-08`, `+05:30`,
//! `GMT+05:30`). A string with none of those has no time zone: [`parse_legacy_date`] returns
//! it with [`ParsedDate::is_local_time`] set and the caller applies the host zone. An
//! explicit zone, including `GMT`, clears that flag and is applied here.
//!
//! # Integration
//!
//! [`parse_date`] is `DateCache::parseDate` complete: the ES5 path of
//! [`crate::date_parse`], then this parser for what it declines. [`date_parse`] adds the
//! `timeClip` of `Date.parse`. The zone lookup is a closure, as everywhere else, so there
//! is no ICU.
//!
//! # Differences from the original
//!
//! Where the C++ uses signed `int` arithmetic that overflows (a huge minutes field in
//! `+1:2147483646`), this port wraps. A failed parse returns NaN with
//! `is_local_time = true`; the original leaves the flag wherever parsing stopped, which
//! cannot matter for a NaN.
//!
//! The helpers for reading integers are repeated here, with the same behaviour, so that
//! [`crate::date_parse`] is unchanged.

// ---------------------------------------------------------------------------
// Retained WebKit notices. Each notice below is the complete, verbatim header
// comment of the named file in WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (comment framing removed, text unchanged).
// Code in this module adapted from those files remains subject to the corresponding
// terms. See also src/date_legacy/COPYING.LIB, a verbatim copy of
// Source/JavaScriptCore/COPYING.LIB. The MPL 1.1 and GPL texts that some notices
// refer to are not part of that revision; they are available at the URLs the
// notices give.
// ---------------------------------------------------------------------------
//
// ===== Source/WTF/wtf/DateMath.cpp =====
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2006-2025 Apple Inc. All rights reserved.
// Copyright (C) 2009 Google Inc. All rights reserved.
// Copyright (C) 2007-2009 Torch Mobile, Inc.
// Copyright (C) 2010 &yet, LLC. (nate@andyet.net)
//
// The Original Code is Mozilla Communicator client code, released
// March 31, 1998.
//
// The Initial Developer of the Original Code is
// Netscape Communications Corporation.
// Portions created by the Initial Developer are Copyright (C) 1998
// the Initial Developer. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2.1 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
//
// Alternatively, the contents of this file may be used under the terms
// of either the Mozilla Public License Version 1.1, found at
// http://www.mozilla.org/MPL/ (the "MPL") or the GNU General Public
// License Version 2.0, found at http://www.fsf.org/copyleft/gpl.html
// (the "GPL"), in which case the provisions of the MPL or the GPL are
// applicable instead of those above.  If you wish to allow use of your
// version of this file only under the terms of one of those two
// licenses (the MPL or the GPL) and not to allow others to use your
// version of this file under the LGPL, indicate your decision by
// deletingthe provisions above and replace them with the notice and
// other provisions required by the MPL or the GPL, as the case may be.
// If you do not delete the provisions above, a recipient may use your
// version of this file under any of the LGPL, the MPL or the GPL.
//
// Copyright 2006-2008 the V8 project authors. All rights reserved.
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are
// met:
//
//     * Redistributions of source code must retain the above copyright
//       notice, this list of conditions and the following disclaimer.
//     * Redistributions in binary form must reproduce the above
//       copyright notice, this list of conditions and the following
//       disclaimer in the documentation and/or other materials provided
//       with the distribution.
//     * Neither the name of Google Inc. nor the names of its
//       contributors may be used to endorse or promote products derived
//       from this software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
// "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
// LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
// A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
// OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
// SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
// LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
// DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
// THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/WTF/wtf/ASCIICType.h =====
//
// Copyright (C) 2007-2021 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1.  Redistributions of source code must retain the above copyright
//     notice, this list of conditions and the following disclaimer.
// 2.  Redistributions in binary form must reproduce the above copyright
//     notice, this list of conditions and the following disclaimer in the
//     documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
// WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
// DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS BE LIABLE FOR ANY
// DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
// LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
// ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
// SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/WTF/wtf/text/ParsingUtilities.h =====
//
// Copyright (C) 2013 Google Inc. All rights reserved.
// Copyright (C) 2020 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are
// met:
//
//     * Redistributions of source code must retain the above copyright
// notice, this list of conditions and the following disclaimer.
//     * Redistributions in binary form must reproduce the above
// copyright notice, this list of conditions and the following disclaimer
// in the documentation and/or other materials provided with the
// distribution.
//     * Neither the name of Google Inc. nor the names of its
// contributors may be used to endorse or promote products derived from
// this software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
// "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
// LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
// A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
// OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
// SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
// LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
// DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
// THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/WTF/wtf/text/StringCommon.h =====
//
// Copyright (C) 2015-2023 Apple Inc. All rights reserved.
// Copyright (C) 2022 Jarred Sumner. All rights reserved.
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
// ===== end of retained notices =====

use crate::calendar::{
    LocalTimeOffset, MS_PER_SECOND, SECONDS_PER_MINUTE, TimeType, time_clip, ymdhms_to_milliseconds,
};
use crate::date_parse::{DateStringParse, ParsedDate, parse_date_string};

/// The RFC 822 zone names `WTF::knownZones` recognises, with their offsets in minutes.
const KNOWN_ZONES: [(&[u8], i32); 10] = [
    (b"ut", 0),
    (b"gmt", 0),
    (b"est", -300),
    (b"edt", -240),
    (b"cst", -360),
    (b"cdt", -300),
    (b"mst", -420),
    (b"mdt", -360),
    (b"pst", -480),
    (b"pdt", -420),
];

/// `isUnicodeCompatibleASCIIWhitespace` (`WTF/wtf/ASCIICType.h`).
const fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\t' | b'\r' | 0x0c | 0x0b)
}

/// `skipExactly(span, byte)` (`WTF/wtf/text/ParsingUtilities.h`).
fn skip_exactly(s: &mut &[u8], byte: u8) -> bool {
    if let [first, rest @ ..] = *s
        && *first == byte
    {
        *s = rest;
        return true;
    }
    false
}

/// `skipLettersExactlyIgnoringASCIICase`: skips `letters` (lowercase ASCII letters) if the
/// input starts with them in either case. Each byte is compared after OR-ing 0x20, as
/// `equalLettersIgnoringASCIICaseWithLength` does.
fn skip_letters(s: &mut &[u8], letters: &[u8]) -> bool {
    if s.len() < letters.len() || !s.iter().zip(letters).all(|(&b, &l)| b | 0x20 == l) {
        return false;
    }
    *s = &s[letters.len()..];
    true
}

/// `skipSpacesAndComments`: skips white space and parenthesised comments, which nest. An
/// unclosed comment runs to the end of the string.
fn skip_spaces_and_comments(s: &mut &[u8]) {
    let mut nesting = 0;
    while let [ch, rest @ ..] = *s {
        if !is_whitespace(*ch) {
            if *ch == b'(' {
                nesting += 1;
            } else if *ch == b')' && nesting > 0 {
                nesting -= 1;
            } else if nesting == 0 {
                break;
            }
        }
        *s = rest;
    }
}

/// `findMonth`: `0..=11` if the first three letters, in either case, are the start of a month
/// name, else `-1`. The original searches the three letters in `"janfebmar…dec"` and accepts
/// only a first match that is aligned to a name.
fn find_month(month: &[u8]) -> i64 {
    const HAYSTACK: &[u8] = b"janfebmaraprmayjunjulaugsepoctnovdec";
    let Some(prefix) = month.get(..3) else {
        return -1;
    };
    let needle = [
        prefix[0].to_ascii_lowercase(),
        prefix[1].to_ascii_lowercase(),
        prefix[2].to_ascii_lowercase(),
    ];
    match HAYSTACK.windows(3).position(|window| window == needle) {
        Some(index) if index % 3 == 0 => (index / 3) as i64,
        _ => -1,
    }
}

/// `safeStringToInteger` for `long`: skips white space and one `+`, then reads an optional `-`
/// and at least one digit (`std::from_chars`). `None` for no digits or overflow, leaving `s`
/// untouched.
fn read_long(s: &mut &[u8]) -> Option<i64> {
    let mut rest = *s;
    while let [first, tail @ ..] = rest
        && is_whitespace(*first)
    {
        rest = tail;
    }
    if let [b'+', tail @ ..] = rest {
        rest = tail;
    }
    let (negative, digits) = match rest {
        [b'-', tail @ ..] => (true, tail),
        _ => (false, rest),
    };
    let count = digits.iter().take_while(|b| b.is_ascii_digit()).count();
    if count == 0 {
        return None;
    }
    let mut magnitude: i128 = 0;
    for &digit in &digits[..count] {
        magnitude = magnitude * 10 + i128::from(digit - b'0');
        if magnitude > i128::from(u64::MAX) {
            return None;
        }
    }
    let value = i64::try_from(if negative { -magnitude } else { magnitude }).ok()?;
    *s = &digits[count..];
    Some(value)
}

/// `parseLong`: [`read_long`] that refuses `LONG_MIN` and `LONG_MAX`.
fn parse_long(s: &mut &[u8]) -> Option<i64> {
    let mut rest = *s;
    let value = read_long(&mut rest).filter(|&v| v != i64::MIN && v != i64::MAX)?;
    *s = rest;
    Some(value)
}

/// `parseInt`: [`read_long`] that refuses `INT_MIN` and `INT_MAX`.
fn parse_int(s: &mut &[u8]) -> Option<i32> {
    let mut rest = *s;
    let value =
        read_long(&mut rest).filter(|&v| v > i64::from(i32::MIN) && v < i64::from(i32::MAX))?;
    *s = rest;
    i32::try_from(value).ok()
}

/// Reads a time zone at the end of the string: `GMT`/`UTC`, a numeric offset, or a known zone
/// name. Returns the offset in minutes and whether the string stays local.
fn parse_time_zone(date: &mut &[u8]) -> Option<(i32, bool)> {
    let mut offset = 0;
    let mut is_local_time = true;
    if skip_letters(date, b"gmt") || skip_letters(date, b"utc") {
        is_local_time = false;
    }

    if matches!(date.first(), Some(b'+' | b'-')) {
        let o = parse_int(date)?;
        if !(-9959..=9959).contains(&o) {
            return None;
        }
        let sign = if o < 0 { -1 } else { 1 };
        let o = o.abs();
        offset = if !skip_exactly(date, b':') {
            if o >= 24 {
                ((o / 100) * 60 + (o % 100)) * sign
            } else {
                o * 60 * sign
            }
        } else {
            // GMT+05:00
            let o2 = parse_int(date)?;
            o.wrapping_mul(60).wrapping_add(o2).wrapping_mul(sign)
        };
        is_local_time = false;
    } else {
        for (name, zone_offset) in KNOWN_ZONES {
            // Only the prefix is compared, so "pstx" is PST followed by "x".
            if skip_letters(date, name) {
                offset = zone_offset;
                is_local_time = false;
                break;
            }
        }
    }
    Some((offset, is_local_time))
}

/// The body of `WTF::parseDate`. `None` is the original's NaN return.
fn parse_legacy(mut date: &[u8]) -> Option<ParsedDate> {
    let mut is_local_time = true;
    let mut offset = 0;

    // Skip leading space.
    skip_spaces_and_comments(&mut date);

    let mut month: i64 = -1;
    let mut word_start = date;
    // Check contents of first words if not a number.
    while let Some(&front) = date.first()
        && !front.is_ascii_digit()
    {
        if is_whitespace(front) || front == b'(' {
            if word_start.len() - date.len() >= 3 {
                month = find_month(word_start);
            }
            skip_spaces_and_comments(&mut date);
            word_start = date;
        } else {
            date = &date[1..];
        }
    }

    // Missing delimiter between month and day (like "January29")?
    if month == -1 && word_start.len() != date.len() {
        month = find_month(word_start);
    }

    skip_spaces_and_comments(&mut date);

    if date.is_empty() {
        return None;
    }

    // ' 09-Nov-99 23:12:40 GMT'
    let mut day = parse_long(&mut date)?;
    if day < 0 {
        return None;
    }

    let mut year: Option<i32> = None;
    if day > 31 {
        // Looks like a YYYY/MM/DD date.
        if !skip_exactly(&mut date, b'/') || date.is_empty() {
            return None;
        }
        if day <= i64::from(i32::MIN) || day >= i64::from(i32::MAX) {
            return None;
        }
        year = Some(day as i32);
        month = parse_long(&mut date)? - 1;
        if !skip_exactly(&mut date, b'/') || date.is_empty() {
            return None;
        }
        day = parse_long(&mut date)?;
    } else if date.first() == Some(&b'/') && month == -1 {
        // This looks like a MM/DD/YYYY date, not an RFC date.
        date = &date[1..];
        month = day - 1; // 0-based
        day = parse_long(&mut date)?;
        if !(1..=31).contains(&day) {
            return None;
        }
        skip_exactly(&mut date, b'/');
        if date.is_empty() {
            return None;
        }
    } else {
        skip_exactly(&mut date, b'-');
        skip_spaces_and_comments(&mut date);
        skip_exactly(&mut date, b',');

        if month == -1 {
            // Not found yet.
            month = find_month(date);
            if month == -1 {
                return None;
            }

            while let Some(&front) = date.first()
                && front != b'-'
                && front != b','
                && !is_whitespace(front)
            {
                date = &date[1..];
            }

            // '-99 23:12:40 GMT'
            let &front = date.first()?;
            if front != b'-' && front != b'/' && front != b',' && !is_whitespace(front) {
                return None;
            }
            date = &date[1..];
        }
    }

    if !(0..=11).contains(&month) {
        return None;
    }

    let mut new_pos = date;
    // '99 23:12:40 GMT'
    if !date.is_empty() && year.is_none() {
        year = Some(parse_int(&mut new_pos)?);
    }

    // Don't fail if the time is missing.
    let mut hour = 0;
    let mut minute = 0;
    let mut second = 0;
    if new_pos.is_empty() {
        date = new_pos;
    } else {
        // ' 23:12:40 GMT'
        let front = new_pos[0];
        if !(is_whitespace(front) || front == b',') {
            if front != b':' {
                return None;
            }
            // There was no year; the number was the hour.
            year = None;
        } else {
            // In the normal case (we parsed the year), advance to the next number.
            // ' at 23:12:40 GMT'
            if new_pos.len() >= 3
                && is_whitespace(new_pos[0])
                && new_pos[1] | 0x20 == b'a'
                && new_pos[2] | 0x20 == b't'
            {
                new_pos = &new_pos[3..];
            } else {
                new_pos = &new_pos[1..]; // space or comma
            }
            date = new_pos;
            skip_spaces_and_comments(&mut date);
        }

        new_pos = date;
        if let Some(value) = parse_long(&mut new_pos) {
            hour = value;
        }

        // Read a number? If not, this might be a time zone name.
        if new_pos.len() != date.len() {
            date = new_pos;

            if !(0..=23).contains(&hour) || date.is_empty() {
                return None;
            }

            // ':12:40 GMT'
            if !skip_exactly(&mut date, b':') {
                return None;
            }
            minute = parse_long(&mut date)?;
            if !(0..=59).contains(&minute) {
                return None;
            }

            // ':40 GMT'
            if let Some(&front) = date.first()
                && front != b':'
                && !is_whitespace(front)
            {
                return None;
            }

            // Seconds are optional in RFC 822 and RFC 2822.
            if skip_exactly(&mut date, b':') {
                second = parse_long(&mut date)?;
                if !(0..=59).contains(&second) {
                    return None;
                }
            }

            skip_spaces_and_comments(&mut date);

            if skip_letters(&mut date, b"am") {
                if hour > 12 {
                    return None;
                }
                if hour == 12 {
                    hour = 0;
                }
                skip_spaces_and_comments(&mut date);
            } else if skip_letters(&mut date, b"pm") {
                if hour > 12 {
                    return None;
                }
                if hour != 12 {
                    hour += 12;
                }
                skip_spaces_and_comments(&mut date);
            }
        }
    }

    // The year may be after the time but before the time zone.
    if date.first().is_some_and(u8::is_ascii_digit) && year.is_none() {
        year = Some(parse_int(&mut date)?);
        skip_spaces_and_comments(&mut date);
    }

    // Don't fail if the time zone is missing. Some websites omit it.
    if !date.is_empty() {
        (offset, is_local_time) = parse_time_zone(&mut date)?;
    }

    skip_spaces_and_comments(&mut date);

    if !date.is_empty() && year.is_none() {
        year = Some(parse_int(&mut date)?);
        skip_spaces_and_comments(&mut date);
    }

    // Trailing garbage.
    if !date.is_empty() {
        return None;
    }

    // Y2K: handle two-digit years. With no year at all, use 2000: it is a leap year, so
    // `new Date("Feb 29")` keeps its month and day.
    let year = match year {
        Some(y) if (0..50).contains(&y) => y + 2000,
        Some(y) if (50..100).contains(&y) => y + 1900,
        Some(y) => y,
        None => 2000,
    };

    if day <= 0 || day > 31 {
        return None;
    }

    let value = ymdhms_to_milliseconds(year, month + 1, day, hour, minute, second, 0.0)
        - f64::from(offset) * (SECONDS_PER_MINUTE * MS_PER_SECOND);
    Some(ParsedDate {
        value,
        is_local_time,
    })
}

/// `WTF::parseDate(std::span<const Latin1Character>, bool&)`: parses `date` with the legacy
/// rules in the module documentation.
///
/// The value has the zone written in the string applied. If the string names no zone,
/// [`ParsedDate::is_local_time`] is `true` and the value is in local milliseconds. The
/// result is not time-clipped. A string the parser rejects, and any date outside
/// `±8.64E15` before the offset, gives NaN.
///
/// `date` is the bytes [`crate::date_parse::LegacyFallback::bytes`] holds.
#[must_use]
pub fn parse_legacy_date(date: &[u8]) -> ParsedDate {
    parse_legacy(date).unwrap_or(ParsedDate {
        value: f64::NAN,
        is_local_time: true,
    })
}

/// `DateCache::parseDate` for a JavaScript string given as UTF-16: the ES5 path of
/// [`crate::date_parse`], then the legacy parser if that declines the string.
///
/// A local-time result is converted to UTC with `local_time_offset`, which is called with
/// the local value and [`TimeType::LocalTime`], at most once. The result is not
/// time-clipped; see [`date_parse`].
#[must_use]
pub fn parse_date(
    date: &[u16],
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
) -> f64 {
    // Only one of the two paths looks the offset up, so hand it to whichever runs.
    let mut offset = Some(local_time_offset);
    let parsed = parse_date_string(date, |ms, time_type| {
        offset.take().expect("called at most once")(ms, time_type)
    });
    match parsed {
        DateStringParse::Iso(value) => value,
        DateStringParse::LegacyFallback(fallback) => {
            let parsed = parse_legacy_date(fallback.bytes());
            fallback.finish(parsed, offset.take().expect("unused by the ES5 path"))
        }
    }
}

/// `Date.parse` (`dateParse` in `DateConstructor.cpp`): [`parse_date`] with `timeClip`.
#[must_use]
pub fn date_parse(
    date: &[u16],
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
) -> f64 {
    time_clip(parse_date(date, local_time_offset))
}

#[cfg(test)]
mod tests;
