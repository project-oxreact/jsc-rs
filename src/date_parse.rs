// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND (LGPL-2.1-or-later OR MPL-1.1 OR GPL-2.0-only)
//
// The expression above covers the whole file: the structure and tests are original jsc-rs
// work (BSD-3-Clause, see the repository LICENSE), while the parsing rules are adapted from
// the WebKit files whose complete notices follow the module documentation. The adapted
// portions stay under those terms; the BSD-3-Clause grant does not replace them.
//! The ECMAScript date-time string path of `Date.parse` and `new Date(string)`.
//!
//! This is a safe Rust port of how WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`
//! parses the date-time string format of ECMA-262 (`YYYY-MM-DDTHH:mm:ss.sssZ` and its
//! shortened forms) with explicit offsets and UTC, without ICU:
//!
//! * `Source/WTF/wtf/DateMath.cpp`: `parseES5Date`, `parseES5DatePortion`,
//!   `parseES5TimePortion`, and the integer reading helpers `safeStringToInteger`,
//!   `parseInt` and `parseLong` they depend on.
//! * `Source/JavaScriptCore/runtime/JSDateMath.cpp`: `DateCache::parseDate`, which tries the
//!   ES5 path first, falls back to the legacy parser when that yields NaN, converts a
//!   local-time result to UTC, and normalises non-ASCII input first.
//! * `Source/JavaScriptCore/runtime/DateConstructor.cpp`: `dateParse` (`Date.parse`), which
//!   applies `timeClip` to that result, and `constructDate`, which does not (the `Date`
//!   instance clips instead).
//!
//! The arithmetic is [`crate::calendar`]: `ymdhmsToMilliseconds`, `isLeapYear`, `timeClip`
//! and the local-time conversion all come from there.
//!
//! # What the ES5 path accepts
//!
//! The year is lenient: any integer that fits strictly inside `i32`, with an optional sign,
//! so `+275760`, `-000001`, `12345` and `20` all parse (but not `-000000`). Month and day
//! are one or two digits. The time follows after `T`, `t` or a space, as `HH:mm`,
//! `HH:mm:ss` or `HH:mm:ss.f…` with any number of fraction digits, optionally followed by
//! `Z` or an offset `+HH:mm`, `+HHmm`, or `+HH` (the last only after a space). `24:00` is
//! legal, as is `24:00:00.5`, which the ECMAScript grammar would not allow. A leap second
//! `:60` is clamped to the end of the minute. The result is the time value in milliseconds,
//! before `timeClip`.
//!
//! # Local time and UTC
//!
//! ECMA-262 treats a date-only form as UTC and a date-time form with no offset as local
//! time. [`ParsedDate::is_local_time`] carries that distinction. WebKit additionally marks
//! forms it does not consider ISO (a single-digit month or day) as local time even for a
//! date-only string. Resolving local time needs a time zone, which this module does not
//! have: the caller supplies a closure that returns the [`LocalTimeOffset`], exactly as for
//! [`crate::calendar::local_time_to_ms`].
//!
//! # The legacy fallback is explicit
//!
//! `DateCache::parseDate` calls the legacy `WTF::parseDate` (RFC 2822-like forms such as
//! `Sat, 01 Jan 2000 08:00:00 GMT` or `January 9 1999`) whenever the ES5 path gives NaN,
//! including for a string that is well formed but out of range, such as `2000-13-01`. That
//! parser is not part of this module. Instead [`parse_date_string`] returns
//! [`DateStringParse::LegacyFallback`], holding the exact bytes the legacy parser would
//! receive, and [`LegacyFallback::finish`] applies the same local-time conversion once a
//! legacy parser has produced a [`ParsedDate`]. Nothing here guesses a value for those
//! strings.
//!
//! # Not ported
//!
//! The legacy parser (`WTF::parseDate`), the one-entry `m_cachedDateString` memo in
//! `DateCache::parseDate`, and out-of-memory reporting. A lone surrogate becomes U+FFFD
//! when the string is converted to UTF-8, as WebKit's default lenient conversion does; the
//! converted bytes only matter to the legacy parser.

// ---------------------------------------------------------------------------
// Retained WebKit notices. Each notice below is the complete, verbatim header
// comment of the named file in WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (comment framing removed, text unchanged).
// Code in this module adapted from those files remains subject to the corresponding
// terms. See also src/date_parse/COPYING.LIB, a verbatim copy of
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
// ===== Source/JavaScriptCore/runtime/JSDateMath.cpp =====
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2006-2023 Apple Inc. All rights reserved.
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
// Copyright 2006-2012 the V8 project authors. All rights reserved.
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
// ===== Source/JavaScriptCore/runtime/DateConstructor.cpp =====
//
//  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
//  Copyright (C) 2004-2020 Apple Inc. All rights reserved.
//
//  This library is free software; you can redistribute it and/or
//  modify it under the terms of the GNU Lesser General Public
//  License as published by the Free Software Foundation; either
//  version 2 of the License, or (at your option) any later version.
//
//  This library is distributed in the hope that it will be useful,
//  but WITHOUT ANY WARRANTY; without even the implied warranty of
//  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
//  Lesser General Public License for more details.
//
//  You should have received a copy of the GNU Lesser General Public
//  License along with this library; if not, write to the Free Software
//  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
//  USA
//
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
// ===== end of retained notices =====

use crate::calendar::{
    LocalTimeOffset, MS_PER_SECOND, TimeType, is_leap_year, local_time_to_ms, time_clip,
    ymdhms_to_milliseconds,
};

/// The U+202F NARROW NO-BREAK SPACE that ICU 72 and later put in formatted times
/// (`WTF::Unicode::narrowNoBreakSpace`).
const NARROW_NO_BREAK_SPACE: u16 = 0x202F;

/// A date string parsed to a time value, before any time-zone adjustment.
///
/// This is what `parseES5Date` and the legacy `parseDate` both produce: the value in
/// milliseconds with the offset written in the string already applied, and whether the
/// string leaves the zone open.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParsedDate {
    /// Milliseconds since the epoch. If [`Self::is_local_time`], these are local-time
    /// milliseconds that still need the zone's offset subtracted.
    pub value: f64,
    /// `true` for a date-time form with no `Z` or offset, and for forms WebKit does not
    /// treat as ISO. `false` for a date-only form and for an explicit `Z` or offset.
    pub is_local_time: bool,
}

/// The outcome of [`parse_es5_date`], which is `parseES5Date`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Es5Parse {
    /// The string matched the ES5 date-time format and every field was in range.
    Accepted(ParsedDate),
    /// `parseES5Date` returned NaN: the string is not in the format, or a field is out of
    /// range, or the time value is more than `±8.64E15` before the offset is applied.
    /// `DateCache::parseDate` hands such a string to the legacy parser.
    Rejected,
}

/// `isUnicodeCompatibleASCIIWhitespace` (`WTF/wtf/ASCIICType.h`): `isASCIIWhitespace` plus
/// vertical tab.
const fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\t' | b'\r' | 0x0c | 0x0b)
}

fn starts_with_digit(s: &[u8]) -> bool {
    s.first().is_some_and(u8::is_ascii_digit)
}

/// `skipExactly(span, byte)`.
fn skip_exactly(s: &mut &[u8], byte: u8) -> bool {
    if let [first, rest @ ..] = *s
        && *first == byte
    {
        *s = rest;
        return true;
    }
    false
}

/// `safeStringToInteger` (`WTF/wtf/DateMath.cpp`) for `long`, base 10, with no range check
/// beyond what fits.
///
/// Skips leading whitespace and one `+` as `strtol` would, then reads what
/// `std::from_chars` reads: an optional `-` and at least one digit. Returns `None` for no
/// digits or for overflow, leaving `s` untouched.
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
            // Overflows a long whatever follows; the scan above already found the end.
            return None;
        }
    }
    let value = i64::try_from(if negative { -magnitude } else { magnitude }).ok()?;
    *s = &digits[count..];
    Some(value)
}

/// `parseLong`: [`read_long`], rejecting `LONG_MIN` and `LONG_MAX`.
fn parse_long(s: &mut &[u8]) -> Option<i64> {
    let mut rest = *s;
    let value = read_long(&mut rest).filter(|&v| v != i64::MIN && v != i64::MAX)?;
    *s = rest;
    Some(value)
}

/// `parseInt`: [`read_long`], rejecting `INT_MIN` and `INT_MAX`.
fn parse_int(s: &mut &[u8]) -> Option<i32> {
    let mut rest = *s;
    let value =
        read_long(&mut rest).filter(|&v| v > i64::from(i32::MIN) && v < i64::from(i32::MAX))?;
    *s = rest;
    i32::try_from(value).ok()
}

/// Number of bytes between two views of the same string.
fn consumed(before: &[u8], after: &[u8]) -> usize {
    before.len() - after.len()
}

/// `10^exponent`, correctly rounded. WebKit calls `pow(10.0, exponent)`; the exponents
/// that matter here come out identical, which the differential tests confirm.
fn power_of_ten(exponent: i64) -> f64 {
    const TABLE: [f64; 25] = [
        1e2, 1e1, 1e0, 1e-1, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7, 1e-8, 1e-9, 1e-10, 1e-11, 1e-12,
        1e-13, 1e-14, 1e-15, 1e-16, 1e-17, 1e-18, 1e-19, 1e-20, 1e-21, 1e-22,
    ];
    if let Some(index) = 2_i64
        .checked_sub(exponent)
        .and_then(|i| usize::try_from(i).ok())
        && let Some(&value) = TABLE.get(index)
    {
        return value;
    }
    // Only reached for fractions of 24 or more digits (a long run of leading zeros) and
    // for exponent magnitudes that underflow to zero.
    format!("1e{exponent}").parse().unwrap_or(0.0)
}

struct DatePortion {
    year: i32,
    month: i64,
    day: i64,
    is_single_digit: bool,
}

/// `parseES5DatePortion`: `YYYY[-MM[-DD]]`.
///
/// The year is more lenient than ES5: any integer, with a sign, whitespace before it
/// tolerated, as `strtol` would. `-0` as a year is refused.
fn parse_es5_date_portion(pos: &mut &[u8]) -> Option<DatePortion> {
    let mut portion = DatePortion {
        year: 0,
        month: 1,
        day: 1,
        is_single_digit: false,
    };

    let has_negative_year = pos.first() == Some(&b'-');
    portion.year = parse_int(pos)?;
    if portion.year == 0 && has_negative_year {
        return None;
    }

    // Check for presence of -MM portion.
    if !skip_exactly(pos, b'-') {
        return Some(portion);
    }
    if !starts_with_digit(pos) {
        return None;
    }
    let mut post = *pos;
    portion.month = parse_long(&mut post)?;
    match consumed(pos, post) {
        1 => portion.is_single_digit = true,
        2 => {}
        _ => return None,
    }
    *pos = post;

    // Check for presence of -DD portion.
    if !skip_exactly(pos, b'-') {
        return Some(portion);
    }
    if !starts_with_digit(pos) {
        return None;
    }
    post = *pos;
    portion.day = parse_long(&mut post)?;
    match consumed(pos, post) {
        1 => portion.is_single_digit = true,
        2 => {}
        _ => return None,
    }
    *pos = post;
    Some(portion)
}

struct TimePortion {
    hours: i64,
    minutes: i64,
    seconds: i64,
    milliseconds: f64,
    is_local_time: bool,
    time_zone_seconds: i64,
}

/// `parseES5TimePortion`: `HH:mm[:ss[.sss]][Z|(+|-)(00:00|0000|00)]`.
///
/// With `has_t_symbol` (the date and time were separated by `T`) every number is exactly
/// two digits and the bare `+HH` offset is refused. With a space as separator the numbers
/// may have any number of digits. Fraction digits are unlimited.
fn parse_es5_time_portion(pos: &mut &[u8], has_t_symbol: bool) -> Option<TimePortion> {
    let mut time = TimePortion {
        hours: 0,
        minutes: 0,
        seconds: 0,
        milliseconds: 0.0,
        is_local_time: false,
        time_zone_seconds: 0,
    };

    if !starts_with_digit(pos) {
        return None;
    }

    let mut post = *pos;
    time.hours = parse_long(&mut post)?;
    if post.first() != Some(&b':') || (has_t_symbol && consumed(pos, post) != 2) {
        return None;
    }
    *pos = &post[1..];

    if !starts_with_digit(pos) {
        return None;
    }
    post = *pos;
    time.minutes = parse_long(&mut post)?;
    if has_t_symbol && consumed(pos, post) != 2 {
        return None;
    }
    *pos = post;

    // Seconds are optional.
    if skip_exactly(pos, b':') {
        if !starts_with_digit(pos) {
            return None;
        }
        post = *pos;
        time.seconds = parse_long(&mut post)?;
        if has_t_symbol && consumed(pos, post) != 2 {
            return None;
        }
        if post.first() == Some(&b'.') {
            *pos = &post[1..];

            // A '.' with no digits after it is refused. Checking here also keeps a following
            // +/- from being read as the offset after an invalid decimal.
            if !starts_with_digit(pos) {
                return None;
            }

            // More or fewer than three fraction digits are accepted.
            post = *pos;
            let fraction_seconds = parse_long(&mut post)?;
            let digits = i64::try_from(consumed(pos, post)).ok()?;
            time.milliseconds = fraction_seconds as f64 * power_of_ten(3 - digits);
        }
        *pos = post;
    }

    if skip_exactly(pos, b'Z') {
        return Some(time);
    }

    // Parse (+|-)(00:00|0000|00).
    let time_zone_negative = if skip_exactly(pos, b'-') {
        true
    } else if skip_exactly(pos, b'+') {
        false
    } else {
        time.is_local_time = true;
        return Some(time);
    };

    let time_zone_hours_abs;
    let mut time_zone_minutes = 0;

    if !starts_with_digit(pos) {
        return None;
    }
    post = *pos;
    let time_zone_hours = parse_long(&mut post)?;
    if post.first() != Some(&b':') {
        if !has_t_symbol && consumed(pos, post) == 2 {
            // "00" case.
            time_zone_hours_abs = time_zone_hours.abs();
        } else if consumed(pos, post) == 4 {
            // "0000" case.
            time_zone_hours_abs = time_zone_hours.abs() / 100;
            time_zone_minutes = time_zone_hours.abs() % 100;
        } else {
            return None;
        }
    } else {
        // "00:00" case.
        if has_t_symbol && consumed(pos, post) != 2 {
            return None;
        }
        time_zone_hours_abs = time_zone_hours.abs();
        *pos = &post[1..]; // Skip ":".

        if !starts_with_digit(pos) {
            return None;
        }
        post = *pos;
        time_zone_minutes = parse_long(&mut post)?;
        if has_t_symbol && consumed(pos, post) != 2 {
            return None;
        }
    }
    *pos = post;

    if time_zone_hours_abs > 23 {
        return None;
    }
    if !(0..=59).contains(&time_zone_minutes) {
        return None;
    }

    time.time_zone_seconds = 60 * (time_zone_minutes + 60 * time_zone_hours_abs);
    if time_zone_negative {
        time.time_zone_seconds = -time.time_zone_seconds;
    }

    Some(time)
}

/// `WTF::parseES5Date`: parses the format of ecma262/#sec-date-time-string-format, with the
/// leniencies described in the module documentation.
///
/// `date` is the string as Latin-1 / UTF-8 bytes; see [`normalize_date_string`] for how
/// WebKit produces those from a UTF-16 string. Returns [`Es5Parse::Rejected`] where
/// WebKit returns NaN.
///
/// The result is not time-clipped and, for local time, not yet in UTC.
#[must_use]
pub fn parse_es5_date(date: &[u8]) -> Es5Parse {
    const DAYS_PER_MONTH: [i64; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

    let mut date = date;

    // Parse the date YYYY[-MM[-DD]].
    let Some(portion) = parse_es5_date_portion(&mut date) else {
        return Es5Parse::Rejected;
    };
    let mut time = TimePortion {
        hours: 0,
        minutes: 0,
        seconds: 0,
        milliseconds: 0.0,
        is_local_time: false,
        time_zone_seconds: 0,
    };

    // Look for a time portion.
    // As of ES2016, when a UTC offset is missing, date-time forms are local time while
    // date-only forms are UTC.
    if let Some(&separator) = date.first()
        && matches!(separator, b'T' | b't' | b' ')
    {
        let has_t_symbol = separator != b' ';
        date = &date[1..];

        // A single-digit month or day is not ISO 8601, so it cannot be followed by 'T'.
        if portion.is_single_digit && has_t_symbol {
            return Es5Parse::Rejected;
        }

        // Parse the time HH:mm[:ss[.sss]][Z|(+|-)(00:00|0000|00)].
        match parse_es5_time_portion(&mut date, has_t_symbol) {
            Some(parsed) => time = parsed,
            None => return Es5Parse::Rejected,
        }
    }
    // Check that we have parsed all characters in the string.
    if !date.is_empty() {
        return Es5Parse::Rejected;
    }

    let is_local_time = time.is_local_time || portion.is_single_digit;

    // These checks are interrelated, so they are done together after parsing.
    let DatePortion {
        year, month, day, ..
    } = portion;
    if !(1..=12).contains(&month) {
        return Es5Parse::Rejected;
    }
    if day < 1 || day > DAYS_PER_MONTH[(month - 1) as usize] {
        return Es5Parse::Rejected;
    }
    if month == 2 && day > 28 && !is_leap_year(year) {
        return Es5Parse::Rejected;
    }
    if !(0..=24).contains(&time.hours) {
        return Es5Parse::Rejected;
    }
    if time.hours == 24 && (time.minutes != 0 || time.seconds != 0) {
        return Es5Parse::Rejected;
    }
    if !(0..=59).contains(&time.minutes) {
        return Es5Parse::Rejected;
    }
    if !(0..61).contains(&time.seconds) {
        return Es5Parse::Rejected;
    }
    if time.seconds == 60 {
        // Discard leap seconds by clamping to the end of a minute.
        time.milliseconds = 0.0;
    }

    let value = ymdhms_to_milliseconds(
        year,
        month,
        day,
        time.hours,
        time.minutes,
        time.seconds,
        time.milliseconds,
    ) - (time.time_zone_seconds as f64 * MS_PER_SECOND);
    if value.is_nan() {
        return Es5Parse::Rejected;
    }
    Es5Parse::Accepted(ParsedDate {
        value,
        is_local_time,
    })
}

/// The string conversion at the top of `DateCache::parseDate`: the bytes the date parsers
/// are given for a UTF-16 string.
///
/// A string of only ASCII is used as it is. Anything else has each U+202F NARROW NO-BREAK
/// SPACE replaced by a plain space, because code in the wild expects
/// `new Date(new Date().toLocaleString('en-US'))` to work after CLDR started emitting that
/// character, and is then converted to UTF-8 (the parsers read it as bytes). An unpaired
/// surrogate converts to U+FFFD.
#[must_use]
pub fn normalize_date_string(date: &[u16]) -> Vec<u8> {
    if date.iter().all(|&unit| unit < 0x80) {
        return date.iter().map(|&unit| unit as u8).collect();
    }
    let replaced: Vec<u16> = date
        .iter()
        .map(|&unit| {
            if unit == NARROW_NO_BREAK_SPACE {
                u16::from(b' ')
            } else {
                unit
            }
        })
        .collect();
    String::from_utf16_lossy(&replaced).into_bytes()
}

/// `DateCache::parseDate`, up to the point where it needs the legacy parser.
///
/// Only the ES5 path ran; the legacy parser has not. See [`parse_date_string`].
#[derive(Clone, Debug, PartialEq)]
pub enum DateStringParse {
    /// The ES5 path accepted the string. The value is in UTC milliseconds (a local-time
    /// string already adjusted with the offset closure), not yet time-clipped.
    Iso(f64),
    /// The ES5 path rejected the string, so WebKit would call the legacy `WTF::parseDate`.
    LegacyFallback(LegacyFallback),
}

impl DateStringParse {
    /// `Date.parse` (`dateParse` in `DateConstructor.cpp`): the time-clipped value, or
    /// `None` if the legacy parser has to decide.
    #[must_use]
    pub fn date_parse_value(&self) -> Option<f64> {
        match self {
            Self::Iso(value) => Some(time_clip(*value)),
            Self::LegacyFallback(_) => None,
        }
    }
}

/// A string that the ES5 path rejected, ready for the legacy parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegacyFallback {
    bytes: Vec<u8>,
}

impl LegacyFallback {
    /// The bytes `WTF::parseDate(std::span<const Latin1Character>, bool&)` would be given:
    /// the output of [`normalize_date_string`].
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The rest of `DateCache::parseDate` once the legacy parser has produced `parsed`:
    /// a local-time result is converted to UTC with `local_time_offset`.
    #[must_use]
    pub fn finish(
        self,
        parsed: ParsedDate,
        local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
    ) -> f64 {
        resolve_parsed_date(parsed, local_time_offset)
    }
}

/// Converts a [`ParsedDate`] to a UTC time value as `DateCache::parseDate` does: if it is
/// local time and fits, the zone's offset (looked up for [`TimeType::LocalTime`]) is
/// subtracted. A UTC result passes through, and `local_time_offset` is not called.
#[must_use]
pub fn resolve_parsed_date(
    parsed: ParsedDate,
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
) -> f64 {
    let input = if parsed.is_local_time {
        TimeType::LocalTime
    } else {
        TimeType::UtcTime
    };
    local_time_to_ms(parsed.value, input, local_time_offset)
}

/// `DateCache::parseDate` for a JavaScript string given as UTF-16, with the legacy parser
/// left to the caller.
///
/// Normalises the string ([`normalize_date_string`]), runs the ES5 path
/// ([`parse_es5_date`]) and, if that accepts it, resolves local time with
/// `local_time_offset` ([`resolve_parsed_date`]). Otherwise returns the bytes for the
/// legacy parser.
#[must_use]
pub fn parse_date_string(
    date: &[u16],
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
) -> DateStringParse {
    let bytes = normalize_date_string(date);
    match parse_es5_date(&bytes) {
        Es5Parse::Accepted(parsed) => {
            DateStringParse::Iso(resolve_parsed_date(parsed, local_time_offset))
        }
        Es5Parse::Rejected => DateStringParse::LegacyFallback(LegacyFallback { bytes }),
    }
}

#[cfg(test)]
mod tests;
