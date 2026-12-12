// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
//
// The expression above covers the whole file: the structure and tests are original jsc-rs
// work (BSD-3-Clause, see the repository LICENSE), while the algorithms are adapted from
// the WebKit files whose complete notices follow the module documentation. The adapted
// portions stay under those terms; the BSD-3-Clause grant does not replace them.
//! The UTC half of the `Date` object: component getters and setters, `Date.UTC`,
//! `toISOString` and `toUTCString`.
//!
//! This is a safe Rust port of the corresponding host functions of WebKit revision
//! `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//!
//! * `Source/JavaScriptCore/runtime/DatePrototype.cpp`: `getUTCFullYear` .. `getUTCMilliseconds`,
//!   `getTime`, `setTime`, `setUTCMilliseconds` .. `setUTCFullYear` (with
//!   `fillStructuresUsingTimeArgs`, `fillStructuresUsingDateArgs`, `setNewValueFromTimeArgs`
//!   and `setNewValueFromDateArgs`), `toISOString` and `toUTCString`.
//! * `Source/JavaScriptCore/runtime/DateConversion.cpp`: `formatDateTime`, for the UTC variant.
//! * `Source/JavaScriptCore/runtime/DateConstructor.cpp`: `Date.UTC`
//!   (`millisecondsFromComponents`, already ported as
//!   [`crate::calendar::milliseconds_from_components`]).
//! * `Source/JavaScriptCore/runtime/DateInstance.h`: the internal time value of a `Date`.
//!
//! It builds on [`crate::calendar`] for the arithmetic and on nothing else: no zone is
//! consulted, so there is no ICU and no closure to pass in. The local-time counterparts
//! (`getHours`, `setHours`, `toString`, ...) need a zone and are not here.
//!
//! # Model
//!
//! [`UtcDate`] is a `DateInstance`: one `f64` time value, NaN for an invalid date, that is
//! clipped by every operation that stores into it. The host functions are its methods. There
//! is no object model here, so the part of each host function that talks to the JavaScript
//! value layer is the caller's: it checks that `this` is a `Date` (the original throws a
//! `TypeError` otherwise) and converts the arguments with `ToNumber`, left to right, before
//! the call. Passing a slice of finished numbers is equivalent to the original, which also
//! converts an argument it does not use (it only has to run any `valueOf`), and does so on
//! every path that returns early.
//!
//! The setters return the new time value, as the host functions do, and store it.
//!
//! # Differences from the original
//!
//! The original re-reads the date after converting the arguments, which can run script that
//! changes it; with arguments already converted there is nothing to re-read. A getter
//! returns NaN, as in the original, if the stored value is NaN or lies more than a day
//! outside the ECMAScript range; no operation here stores such a value.

// ---------------------------------------------------------------------------
// Retained WebKit notices. Each notice below is the complete, verbatim header
// comment of the named file in WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (comment framing removed, text unchanged).
// Code in this module adapted from those files remains subject to the corresponding
// terms. See also src/date_utc/COPYING.LIB, a verbatim copy of
// Source/JavaScriptCore/COPYING.LIB.
// ---------------------------------------------------------------------------
//
// ===== Source/JavaScriptCore/runtime/DatePrototype.cpp =====
//
//  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
//  Copyright (C) 2004-2020 Apple Inc. All rights reserved.
//  Copyright (C) 2008, 2009 Torch Mobile, Inc. All rights reserved.
//  Copyright (C) 2010 Torch Mobile (Beijing) Co. Ltd. All rights reserved.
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
// ===== Source/JavaScriptCore/runtime/DateConversion.cpp =====
//
// Copyright (C) 2012 Patrick Gansterer <paroga@paroga.com>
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
// THIS SOFTWARE IS PROVIDED BY APPLE AND ITS CONTRIBUTORS "AS IS" AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
// WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
// DISCLAIMED. IN NO EVENT SHALL APPLE OR ITS CONTRIBUTORS BE LIABLE FOR ANY
// DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
// LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
// ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
// THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/DateInstance.h =====
//
//  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
//  Copyright (C) 2008-2023 Apple Inc. All rights reserved.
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
//  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

use crate::calendar::{
    self, GregorianDateTimeFields, LocalTimeOffset, MAX_ECMASCRIPT_TIME, MONTH_NAME, MS_PER_DAY,
    MS_PER_HOUR, MS_PER_MINUTE, MS_PER_SECOND, PlainGregorianDateTime, TimeType, WEEKDAY_NAME,
    time_clip, to_int32,
};
use std::fmt;

/// The error of [`UtcDate::to_iso_string`] for an invalid date: the original throws a
/// `RangeError` with this message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidDateError;

impl fmt::Display for InvalidDateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invalid Date")
    }
}

impl std::error::Error for InvalidDateError {}

/// A UTC time value never needs a zone: `TimeType::UtcTime` never asks for an offset.
fn no_zone(_: i64, _: TimeType) -> LocalTimeOffset {
    LocalTimeOffset::default()
}

/// `Date.UTC(...)`: the time value for the given components, read as UTC and clipped.
///
/// `args` are the arguments after `ToNumber`: year, month (zero-based), day, hours, minutes,
/// seconds and milliseconds. Missing ones default to `0, 0, 1, 0, 0, 0, 0`, an empty slice
/// reads the year as NaN, and arguments past the seventh are ignored. A non-finite argument
/// gives NaN, the rest are truncated, and a year in `0..=99` is `1900 + year`.
#[must_use]
pub fn date_utc(args: &[f64]) -> f64 {
    calendar::milliseconds_from_components(args, TimeType::UtcTime, no_zone)
}

/// The fields a setter rebuilds the time value from. Wider than a
/// [`PlainGregorianDateTime`], whose fields are range checked: the year and month here hold
/// whatever the caller passed (as an `int`), and are carried by the calendar arithmetic
/// before the result is clipped. `BrokenDownDate` in `DatePrototype.cpp`.
#[derive(Clone, Copy, Debug, Default)]
struct BrokenDownDate {
    year: i32,
    month: i32,
    month_day: i32,
    hour: i32,
    minute: i32,
    second: i32,
}

impl BrokenDownDate {
    fn new(t: PlainGregorianDateTime) -> Self {
        Self {
            year: t.year(),
            month: t.month(),
            month_day: t.month_day(),
            hour: t.hour(),
            minute: t.minute(),
            second: t.second(),
        }
    }

    /// `DateCache::gregorianDateTimeToMS` for UTC, with `ms` the milliseconds, which may
    /// hold more than one second.
    fn to_time_value(self, ms: f64) -> f64 {
        calendar::gregorian_date_time_to_ms(
            GregorianDateTimeFields {
                year: self.year,
                month: self.month,
                month_day: self.month_day,
                hour: self.hour,
                minute: self.minute,
                second: self.second,
                milliseconds: ms,
            },
            TimeType::UtcTime,
            no_zone,
        )
    }
}

/// `toIntegerPreserveNaN` of an argument that has already been converted to a number.
fn to_integer_preserve_nan(value: f64) -> f64 {
    value.trunc()
}

/// `fillStructuresUsingTimeArgs`: applies `f([hour,] [min,] [sec,] [ms])` to `t` and `ms`.
/// An argument that is given replaces the field and its units move into `ms`, so that
/// an out-of-range value carries instead of being clamped. Returns whether the total is
/// finite.
fn fill_structures_using_time_args(
    args: &[f64],
    max_args: usize,
    ms: &mut f64,
    t: &mut BrokenDownDate,
) -> bool {
    let mut milliseconds = 0.0;
    let mut idx = 0;
    let num_args = args.len().min(max_args);

    if max_args >= 4 && idx < num_args {
        t.hour = 0;
        milliseconds += to_integer_preserve_nan(args[idx]) * MS_PER_HOUR;
        idx += 1;
    }
    if max_args >= 3 && idx < num_args {
        t.minute = 0;
        milliseconds += to_integer_preserve_nan(args[idx]) * MS_PER_MINUTE;
        idx += 1;
    }
    if max_args >= 2 && idx < num_args {
        t.second = 0;
        milliseconds += to_integer_preserve_nan(args[idx]) * MS_PER_SECOND;
        idx += 1;
    }
    if idx < num_args {
        milliseconds += to_integer_preserve_nan(args[idx]);
    } else {
        milliseconds += *ms;
    }

    *ms = milliseconds;
    milliseconds.is_finite()
}

/// `fillStructuresUsingDateArgs`: applies `f([year,] [month,] [day])` to `t` and `ms`.
/// Returns whether every argument is usable: a year or month more than the whole
/// ECMAScript range away is rejected, since the fields are `int`s.
fn fill_structures_using_date_args(
    args: &[f64],
    max_args: usize,
    ms: &mut f64,
    t: &mut BrokenDownDate,
) -> bool {
    let mut ok = true;
    let mut idx = 0;
    let num_args = args.len().min(max_args);
    let max_year = f64::from(calendar::ms_to_year(MAX_ECMASCRIPT_TIME));

    if max_args >= 3 && idx < num_args {
        let years = to_integer_preserve_nan(args[idx]);
        idx += 1;
        // The year is an `int`, so one past what `timeClip` could keep would wrap instead
        // of clipping: refuse it first.
        ok = ok && years.is_finite() && years.abs() <= max_year;
        t.year = to_int32(years);
    }
    if max_args >= 2 && idx < num_args {
        let months = to_integer_preserve_nan(args[idx]);
        idx += 1;
        let years = months / 12.0;
        ok = ok && months.is_finite() && years.abs() <= max_year;
        t.month = to_int32(months);
    }
    if idx < num_args {
        let days = to_integer_preserve_nan(args[idx]);
        ok = ok && days.is_finite();
        t.month_day = 0;
        *ms += days * MS_PER_DAY;
    }

    ok
}

/// A `Date` object, as far as its UTC behaviour goes: its time value, in milliseconds since
/// 1970-01-01T00:00:00Z, or NaN for an invalid date. See the [module documentation](self).
#[derive(Clone, Copy, Debug)]
pub struct UtcDate {
    time: f64,
}

impl UtcDate {
    /// An object holding `time` exactly. Like `setInternalNumber`, it does not clip: callers
    /// pass what `timeClip` or the parser produced (see [`Self::from_components`] and
    /// [`Self::clipped`]).
    #[must_use]
    pub const fn new(time: f64) -> Self {
        Self { time }
    }

    /// An object holding `timeClip(time)`.
    #[must_use]
    pub fn clipped(time: f64) -> Self {
        Self::new(time_clip(time))
    }

    /// `new Date(year, month, ...)` read as UTC; that is, [`date_utc`] stored in an object.
    #[must_use]
    pub fn from_components(args: &[f64]) -> Self {
        Self::new(date_utc(args))
    }

    /// `getTime` and `valueOf`.
    #[must_use]
    pub const fn get_time(self) -> f64 {
        self.time
    }

    /// `setTime`: stores and returns `timeClip(time)`.
    pub fn set_time(&mut self, time: f64) -> f64 {
        self.time = time_clip(time);
        self.time
    }

    /// The decomposition in UTC, or `None` for NaN or a value too far from the range.
    fn utc_fields(self) -> Option<PlainGregorianDateTime> {
        let fields = calendar::ms_to_utc_gregorian_date_time(self.time);
        fields.is_valid().then_some(fields)
    }

    fn field(self, get: impl FnOnce(PlainGregorianDateTime) -> i32) -> f64 {
        self.utc_fields().map_or(f64::NAN, |t| f64::from(get(t)))
    }

    /// `getUTCFullYear`.
    #[must_use]
    pub fn get_utc_full_year(self) -> f64 {
        self.field(PlainGregorianDateTime::year)
    }

    /// `getUTCMonth`: zero-based.
    #[must_use]
    pub fn get_utc_month(self) -> f64 {
        self.field(PlainGregorianDateTime::month)
    }

    /// `getUTCDate`: day of the month, from 1.
    #[must_use]
    pub fn get_utc_date(self) -> f64 {
        self.field(PlainGregorianDateTime::month_day)
    }

    /// `getUTCDay`: day of the week, 0 for Sunday.
    #[must_use]
    pub fn get_utc_day(self) -> f64 {
        self.field(PlainGregorianDateTime::week_day)
    }

    /// `getUTCHours`.
    #[must_use]
    pub fn get_utc_hours(self) -> f64 {
        self.field(PlainGregorianDateTime::hour)
    }

    /// `getUTCMinutes`.
    #[must_use]
    pub fn get_utc_minutes(self) -> f64 {
        self.field(PlainGregorianDateTime::minute)
    }

    /// `getUTCSeconds`.
    #[must_use]
    pub fn get_utc_seconds(self) -> f64 {
        self.field(PlainGregorianDateTime::second)
    }

    /// `getUTCMilliseconds`. Works from the time value directly, so it does not depend on
    /// the decomposition.
    #[must_use]
    pub fn get_utc_milliseconds(self) -> f64 {
        if self.time.is_nan() {
            return f64::NAN;
        }
        let secs = (self.time / MS_PER_SECOND).floor();
        let ms = self.time - secs * MS_PER_SECOND;
        // `timeClip` makes the time integral, so this is always an `int32`.
        f64::from(ms as i32)
    }

    /// `setNewValueFromTimeArgs` for UTC: the shared body of `setUTCMilliseconds` (1),
    /// `setUTCSeconds` (2), `setUTCMinutes` (3) and `setUTCHours` (4).
    fn set_from_time_args(&mut self, args: &[f64], max_args: usize) -> f64 {
        if args.is_empty() {
            self.time = f64::NAN;
            return f64::NAN;
        }
        if self.time.is_nan() {
            return f64::NAN;
        }

        let secs = (self.time / MS_PER_SECOND).floor();
        let mut ms = self.time - secs * MS_PER_SECOND;

        let Some(fields) = self.utc_fields() else {
            return f64::NAN;
        };
        let mut broken = BrokenDownDate::new(fields);
        if !fill_structures_using_time_args(args, max_args, &mut ms, &mut broken) {
            self.time = f64::NAN;
            return f64::NAN;
        }

        self.time = time_clip(broken.to_time_value(ms));
        self.time
    }

    /// `setNewValueFromDateArgs` for UTC: the shared body of `setUTCDate` (1), `setUTCMonth`
    /// (2) and `setUTCFullYear` (3).
    fn set_from_date_args(&mut self, args: &[f64], max_args: usize) -> f64 {
        if args.is_empty() {
            self.time = f64::NAN;
            return f64::NAN;
        }

        let mut ms = 0.0;
        let mut broken;
        if max_args == 3 && self.time.is_nan() {
            // `setUTCFullYear` on an invalid date starts from +0 (ECMA-262 21.4.4.22).
            broken = BrokenDownDate::new(calendar::ms_to_utc_gregorian_date_time(0.0));
        } else {
            ms = self.time - (self.time / MS_PER_SECOND).floor() * MS_PER_SECOND;
            let Some(fields) = self.utc_fields() else {
                return f64::NAN;
            };
            broken = BrokenDownDate::new(fields);
        }

        if !fill_structures_using_date_args(args, max_args, &mut ms, &mut broken) {
            self.time = f64::NAN;
            return f64::NAN;
        }

        self.time = time_clip(broken.to_time_value(ms));
        self.time
    }

    /// `setUTCMilliseconds(ms)`.
    pub fn set_utc_milliseconds(&mut self, args: &[f64]) -> f64 {
        self.set_from_time_args(args, 1)
    }

    /// `setUTCSeconds(sec [, ms])`.
    pub fn set_utc_seconds(&mut self, args: &[f64]) -> f64 {
        self.set_from_time_args(args, 2)
    }

    /// `setUTCMinutes(min [, sec [, ms]])`.
    pub fn set_utc_minutes(&mut self, args: &[f64]) -> f64 {
        self.set_from_time_args(args, 3)
    }

    /// `setUTCHours(hour [, min [, sec [, ms]]])`.
    pub fn set_utc_hours(&mut self, args: &[f64]) -> f64 {
        self.set_from_time_args(args, 4)
    }

    /// `setUTCDate(date)`.
    pub fn set_utc_date(&mut self, args: &[f64]) -> f64 {
        self.set_from_date_args(args, 1)
    }

    /// `setUTCMonth(month [, date])`.
    pub fn set_utc_month(&mut self, args: &[f64]) -> f64 {
        self.set_from_date_args(args, 2)
    }

    /// `setUTCFullYear(year [, month [, date]])`.
    pub fn set_utc_full_year(&mut self, args: &[f64]) -> f64 {
        self.set_from_date_args(args, 3)
    }

    /// `toISOString`: `YYYY-MM-DDTHH:mm:ss.sssZ`, or `±YYYYYY-...` for a year outside
    /// `0..=9999`. Fails for an invalid date.
    ///
    /// # Errors
    ///
    /// [`InvalidDateError`] if the time value is NaN or infinite.
    pub fn to_iso_string(self) -> Result<String, InvalidDateError> {
        if !self.time.is_finite() {
            return Err(InvalidDateError);
        }
        let Some(t) = self.utc_fields() else {
            return Ok("Invalid Date".to_owned());
        };

        let mut ms = (self.time % MS_PER_SECOND) as i32;
        if ms < 0 {
            ms += 1000;
        }
        let year = t.year();
        let year = if (0..=9999).contains(&year) {
            format!("{year:04}")
        } else {
            format!(
                "{}{:06}",
                if year < 0 { '-' } else { '+' },
                year.unsigned_abs()
            )
        };
        Ok(format!(
            "{year}-{:02}-{:02}T{:02}:{:02}:{:02}.{ms:03}Z",
            t.month() + 1,
            t.month_day(),
            t.hour(),
            t.minute(),
            t.second(),
        ))
    }

    /// `toUTCString` (also `toGMTString`): `Tue, 20 Apr 2021 13:04:05 GMT`, with a signed
    /// year of at least four digits, and `Invalid Date` for an invalid date.
    #[must_use]
    pub fn to_utc_string(self) -> String {
        let Some(t) = self.utc_fields() else {
            return "Invalid Date".to_owned();
        };
        // `WEEKDAY_NAME` starts on Monday and `week_day` on Sunday.
        let weekday = WEEKDAY_NAME[((t.week_day() + 6) % 7) as usize];
        let month = MONTH_NAME[t.month() as usize];
        let year = t.year();
        let sign = if year < 0 { "-" } else { "" };
        format!(
            "{}, {:02} {} {sign}{:04} {:02}:{:02}:{:02} GMT",
            &weekday[..3],
            t.month_day(),
            &month[..3],
            year.unsigned_abs(),
            t.hour(),
            t.minute(),
            t.second(),
        )
    }
}

#[cfg(test)]
mod tests;
