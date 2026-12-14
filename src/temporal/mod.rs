// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
//! Pure ISO 8601 Temporal core for `Temporal.PlainDate`.
//!
//! Adapted from WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//!
//! * `Source/JavaScriptCore/runtime/TemporalObject.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalCalendar.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalPlainDate.h` and `.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalPlainDateConstructor.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalPlainDatePrototype.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalInstant.h` and `.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalInstantConstructor.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalInstantPrototype.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalDuration.cpp`
//! * `Source/JavaScriptCore/runtime/ISO8601.h` and `.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/ISOArithmetic.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/InstantCore.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/Rounding.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/CalendarFields.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/DurationArithmetic.cpp`
//!
//! Gregorian leap-year, day-of-year, weekday and epoch-day arithmetic is reused
//! directly from [`crate::calendar`] rather than duplicated here.

// ---------------------------------------------------------------------------
// Retained WebKit notices from revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
// ---------------------------------------------------------------------------
//
// ===== Source/JavaScriptCore/runtime/TemporalObject.cpp =====
//
//  Copyright (C) 2021 Igalia S.L. All rights reserved.
//  Copyright (C) 2021 Apple Inc. All rights reserved.
//  Copyright (C) 2021 Sony Interactive Entertainment Inc.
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
//
// ===== Source/JavaScriptCore/runtime/TemporalCalendar.cpp =====
// ===== Source/JavaScriptCore/runtime/TemporalPlainDate.cpp =====
// ===== Source/JavaScriptCore/runtime/TemporalPlainDateConstructor.cpp =====
// ===== Source/JavaScriptCore/runtime/TemporalPlainDatePrototype.cpp =====
// ===== Source/JavaScriptCore/runtime/TemporalInstant{,Constructor,Prototype}.cpp =====
// ===== Source/JavaScriptCore/runtime/TemporalDuration.cpp =====
// ===== Source/JavaScriptCore/runtime/ISO8601.h, ISO8601.cpp =====
// ===== Source/JavaScriptCore/runtime/temporal/core/{ISOArithmetic,InstantCore,Rounding,CalendarFields,DurationArithmetic}.cpp =====
//
// Copyright (C) 2021 Igalia S.L. All rights reserved.
// Copyright (C) 2021-2026 Apple Inc. All rights reserved.
// Copyright (C) 2021-2022 Sony Interactive Entertainment Inc.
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

pub(crate) mod duration;
pub(crate) mod instant;
pub(crate) mod iso;
pub(crate) mod parse;
pub(crate) mod partial_date;
pub(crate) mod plain_date_time;
pub(crate) mod plain_time;
#[cfg(test)]
mod tests;
pub(crate) mod zoned_date_time;

/// Constructible Temporal types registered via the isolated `HostConstructor::Temporal` hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TemporalCtor {
    Duration,
    PlainTime,
    PlainDateTime,
    ZonedDateTime,
}

impl TemporalCtor {
    pub(crate) const fn length(self) -> f64 {
        match self {
            Self::Duration | Self::PlainTime => 0.0,
            Self::PlainDateTime => 3.0,
            Self::ZonedDateTime => 2.0,
        }
    }

    pub(crate) const fn call_error(self) -> &'static str {
        match self {
            Self::Duration => "calling Duration constructor without new is invalid",
            Self::PlainTime => "calling PlainTime constructor without new is invalid",
            Self::PlainDateTime => "calling PlainDateTime constructor without new is invalid",
            Self::ZonedDateTime => "calling ZonedDateTime constructor without new is invalid",
        }
    }

    pub(crate) fn frame(self, construct: bool, arg_count: usize) -> TemporalFrame {
        match self {
            Self::Duration => {
                if construct {
                    TemporalFrame::DurationConstruct(arg_count.min(10) as u8)
                } else {
                    TemporalFrame::DurationCall
                }
            }
            Self::PlainTime => {
                if construct {
                    TemporalFrame::PlainTimeConstruct(arg_count.min(6) as u8)
                } else {
                    TemporalFrame::PlainTimeCall
                }
            }
            Self::PlainDateTime => {
                if construct {
                    TemporalFrame::PlainDateTimeConstruct(arg_count.min(10) as u8)
                } else {
                    TemporalFrame::PlainDateTimeCall
                }
            }
            Self::ZonedDateTime => {
                if construct {
                    TemporalFrame::ZonedDateTimeConstruct(arg_count.min(3) as u8)
                } else {
                    TemporalFrame::ZonedDateTimeCall
                }
            }
        }
    }
}

/// Bytecode-compiled intrinsic frames routed via the isolated `BuiltinFrame::Temporal` hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TemporalFrame {
    Now(&'static str),
    DurationConstruct(u8),
    DurationCall,
    DurationFrom,
    DurationCompare,
    DurationMethod(&'static str),
    PlainTimeConstruct(u8),
    PlainTimeCall,
    PlainTimeFrom,
    PlainTimeCompare,
    PlainTimeMethod(&'static str),
    PlainDateTimeConstruct(u8),
    PlainDateTimeCall,
    PlainDateTimeFrom,
    PlainDateTimeCompare,
    PlainDateTimeMethod(&'static str),
    ZonedDateTimeConstruct(u8),
    ZonedDateTimeCall,
    ZonedDateTimeFrom,
    ZonedDateTimeCompare,
    ZonedDateTimeMethod(&'static str),
}

impl TemporalFrame {
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Now(_) => 0,
            Self::DurationConstruct(_)
            | Self::DurationCall
            | Self::PlainTimeConstruct(_)
            | Self::PlainTimeCall => 0,
            Self::ZonedDateTimeConstruct(_) | Self::ZonedDateTimeCall => 2,
            Self::PlainDateTimeConstruct(_) | Self::PlainDateTimeCall => 3,
            Self::DurationFrom
            | Self::PlainTimeFrom
            | Self::PlainDateTimeFrom
            | Self::ZonedDateTimeFrom => 1,
            Self::DurationCompare
            | Self::PlainTimeCompare
            | Self::PlainDateTimeCompare
            | Self::ZonedDateTimeCompare => 2,
            Self::DurationMethod(name) => match name {
                "with" | "add" | "subtract" | "round" | "total" => 1,
                _ => 0,
            },
            Self::PlainTimeMethod(name) => match name {
                "add" | "subtract" | "with" | "until" | "since" | "round" | "equals" => 1,
                _ => 0,
            },
            Self::PlainDateTimeMethod(name) => match name {
                "with" | "withCalendar" | "add" | "subtract" | "until" | "since" | "round"
                | "equals" | "toZonedDateTime" => 1,
                _ => 0,
            },
            Self::ZonedDateTimeMethod(name) => match name {
                "add"
                | "subtract"
                | "round"
                | "with"
                | "equals"
                | "until"
                | "since"
                | "withTimeZone"
                | "withCalendar"
                | "getTimeZoneTransition" => 1,
                _ => 0,
            },
        }
    }
}

/// Error kind raised by Temporal operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorKind {
    Range,
    Type,
}

/// An error produced by pure Temporal validation or arithmetic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TemporalError {
    pub(crate) kind: ErrorKind,
    pub(crate) message: String,
}

impl TemporalError {
    pub(crate) fn range(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Range,
            message: message.into(),
        }
    }

    pub(crate) fn type_error(message: impl Into<String>) -> Self {
        Self {
            kind: ErrorKind::Type,
            message: message.into(),
        }
    }
}

mod calendars;
pub(crate) use calendars::CalendarId;

/// Temporal overflow handling (`"constrain"` or `"reject"`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Overflow {
    #[default]
    Constrain,
    Reject,
}

impl Overflow {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "constrain" => Ok(Self::Constrain),
            "reject" => Ok(Self::Reject),
            _ => Err(TemporalError::range(
                "overflow must be either \"constrain\" or \"reject\"",
            )),
        }
    }
}

/// `calendarName` display option for `Temporal.PlainDate.prototype.toString`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ShowCalendarName {
    #[default]
    Auto,
    Always,
    Never,
    Critical,
}

impl ShowCalendarName {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "auto" => Ok(Self::Auto),
            "always" => Ok(Self::Always),
            "never" => Ok(Self::Never),
            "critical" => Ok(Self::Critical),
            _ => Err(TemporalError::range(
                "calendarName must be \"auto\", \"always\", \"never\", or \"critical\"",
            )),
        }
    }
}

/// Validated ISO 8601 plain date (`[[ISODate]]` + `[[Calendar]]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PlainDate {
    pub(crate) year: i32,
    pub(crate) month: u8,
    pub(crate) day: u8,
    pub(crate) calendar: CalendarId,
}

impl PlainDate {
    pub(crate) const fn new_unchecked(year: i32, month: u8, day: u8, calendar: CalendarId) -> Self {
        Self {
            year,
            month,
            day,
            calendar,
        }
    }
}

/// Validated ISO 8601 wall-clock time (`00:00:00.000000000` .. `23:59:59.999999999`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct PlainTime {
    pub(crate) hour: u8,
    pub(crate) minute: u8,
    pub(crate) second: u8,
    pub(crate) millisecond: u16,
    pub(crate) microsecond: u16,
    pub(crate) nanosecond: u16,
}

impl PlainTime {
    pub(crate) const MIDNIGHT: Self = Self {
        hour: 0,
        minute: 0,
        second: 0,
        millisecond: 0,
        microsecond: 0,
        nanosecond: 0,
    };

    pub(crate) const fn new_unchecked(
        hour: u8,
        minute: u8,
        second: u8,
        millisecond: u16,
        microsecond: u16,
        nanosecond: u16,
    ) -> Self {
        Self {
            hour,
            minute,
            second,
            millisecond,
            microsecond,
            nanosecond,
        }
    }

    pub(crate) const fn total_nanoseconds(self) -> i128 {
        (self.hour as i128) * iso::NS_PER_HOUR
            + (self.minute as i128) * iso::NS_PER_MINUTE
            + (self.second as i128) * iso::NS_PER_SECOND
            + (self.millisecond as i128) * iso::NS_PER_MILLISECOND
            + (self.microsecond as i128) * iso::NS_PER_MICROSECOND
            + (self.nanosecond as i128)
    }

    pub(crate) const fn from_subday_ns(ns: i128) -> Self {
        let nanosecond = (ns % 1_000) as u16;
        let rem = ns / 1_000;
        let microsecond = (rem % 1_000) as u16;
        let rem = rem / 1_000;
        let millisecond = (rem % 1_000) as u16;
        let rem = rem / 1_000;
        let second = (rem % 60) as u8;
        let rem = rem / 60;
        let minute = (rem % 60) as u8;
        let hour = (rem / 60) as u8;
        Self {
            hour,
            minute,
            second,
            millisecond,
            microsecond,
            nanosecond,
        }
    }
}

/// All ten Temporal units ordered from largest (`Year`) to smallest (`Nanosecond`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum TemporalUnit {
    Year = 0,
    Month = 1,
    Week = 2,
    Day = 3,
    Hour = 4,
    Minute = 5,
    Second = 6,
    Millisecond = 7,
    Microsecond = 8,
    Nanosecond = 9,
}

impl TemporalUnit {
    /// Parses a singular or plural Temporal unit string (rejects `"auto"` and unknown strings).
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        let singular = s.strip_suffix('s').unwrap_or(s);
        match singular {
            "year" => Ok(Self::Year),
            "month" => Ok(Self::Month),
            "week" => Ok(Self::Week),
            "day" => Ok(Self::Day),
            "hour" => Ok(Self::Hour),
            "minute" => Ok(Self::Minute),
            "second" => Ok(Self::Second),
            "millisecond" => Ok(Self::Millisecond),
            "microsecond" => Ok(Self::Microsecond),
            "nanosecond" => Ok(Self::Nanosecond),
            _ => Err(TemporalError::range("invalid Temporal unit")),
        }
    }

    pub(crate) const fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Year,
            1 => Self::Month,
            2 => Self::Week,
            3 => Self::Day,
            4 => Self::Hour,
            5 => Self::Minute,
            6 => Self::Second,
            7 => Self::Millisecond,
            8 => Self::Microsecond,
            _ => Self::Nanosecond,
        }
    }

    pub(crate) const fn is_calendar_unit(self) -> bool {
        matches!(self, Self::Year | Self::Month | Self::Week)
    }

    pub(crate) const fn larger(a: Self, b: Self) -> Self {
        if (a as u8) <= (b as u8) { a } else { b }
    }

    pub(crate) const fn length_in_nanoseconds(self) -> Option<i128> {
        match self {
            Self::Year | Self::Month | Self::Week => None,
            Self::Day => Some(iso::NS_PER_DAY),
            Self::Hour => Some(iso::NS_PER_HOUR),
            Self::Minute => Some(iso::NS_PER_MINUTE),
            Self::Second => Some(iso::NS_PER_SECOND),
            Self::Millisecond => Some(iso::NS_PER_MILLISECOND),
            Self::Microsecond => Some(iso::NS_PER_MICROSECOND),
            Self::Nanosecond => Some(1),
        }
    }

    pub(crate) const fn maximum_duration_rounding_increment(self) -> Option<u64> {
        match self {
            Self::Year | Self::Month | Self::Week | Self::Day => None,
            Self::Hour => Some(24),
            Self::Minute | Self::Second => Some(60),
            Self::Millisecond | Self::Microsecond | Self::Nanosecond => Some(1_000),
        }
    }
}

/// Internal split duration (`[[Date]]` + `[[Time]]` in exact nanoseconds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct InternalDuration {
    pub(crate) date: Duration,
    pub(crate) time: i128,
}

impl InternalDuration {
    pub(crate) const fn combine(date: Duration, time: i128) -> Self {
        Self { date, time }
    }

    pub(crate) fn from_time(time: i128) -> Self {
        Self {
            date: Duration::default(),
            time,
        }
    }

    pub(crate) const fn time_sign(self) -> i32 {
        if self.time < 0 {
            -1
        } else if self.time > 0 {
            1
        } else {
            0
        }
    }

    pub(crate) fn sign(self) -> i32 {
        let ds = self.date.sign();
        if ds != 0 { ds } else { self.time_sign() }
    }
}

/// Resolved `relativeTo` anchor for `Temporal.Duration` operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RelativeTo {
    Plain(PlainDate),
    Zoned(zoned_date_time::ZonedDateTime),
}

/// Parsed `MonthCode` record (`[[MonthNumber]]`, `[[IsLeapMonth]]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ParsedMonthCode {
    pub(crate) month_number: u8,
    pub(crate) is_leap_month: bool,
}

/// ISO calendar fields collected from a property bag for `from` or `with`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CalendarFields {
    pub(crate) year: Option<i64>,
    pub(crate) month: Option<i64>,
    pub(crate) month_code: Option<ParsedMonthCode>,
    pub(crate) day: Option<i64>,
}

/// Ten-component Temporal duration record matching `ISO8601::Duration`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Duration {
    pub(crate) years: i64,
    pub(crate) months: i64,
    pub(crate) weeks: i64,
    pub(crate) days: i64,
    pub(crate) hours: i64,
    pub(crate) minutes: i64,
    pub(crate) seconds: i64,
    pub(crate) milliseconds: i64,
    pub(crate) microseconds: i128,
    pub(crate) nanoseconds: i128,
}

impl Duration {
    pub(crate) fn negated(self) -> Self {
        Self {
            years: self.years.saturating_neg(),
            months: self.months.saturating_neg(),
            weeks: self.weeks.saturating_neg(),
            days: self.days.saturating_neg(),
            hours: self.hours.saturating_neg(),
            minutes: self.minutes.saturating_neg(),
            seconds: self.seconds.saturating_neg(),
            milliseconds: self.milliseconds.saturating_neg(),
            microseconds: self.microseconds.saturating_neg(),
            nanoseconds: self.nanoseconds.saturating_neg(),
        }
    }
}

/// Saturating `f64` -> `i64` conversion matching `ISO8601::Duration::doubleToInt64Saturating`.
pub(crate) fn double_to_i64_saturating(v: f64) -> i64 {
    const I64_MIN_F64: f64 = i64::MIN as f64; // -2^63, exact
    const I64_MAX_PLUS_ONE_F64: f64 = -I64_MIN_F64; // +2^63
    if v.is_nan() || v >= I64_MAX_PLUS_ONE_F64 {
        return i64::MAX;
    }
    if v <= I64_MIN_F64 {
        return i64::MIN;
    }
    v.trunc() as i64
}

/// Saturating `f64` -> `i128` conversion for large subsecond duration fields.
pub(crate) fn double_to_i128_saturating(v: f64) -> i128 {
    if !v.is_finite() {
        return if v.is_sign_negative() {
            i128::MIN
        } else {
            i128::MAX
        };
    }
    let truncated = v.trunc();
    if truncated >= (i128::MAX as f64) {
        return i128::MAX;
    }
    if truncated <= (i128::MIN as f64) {
        return i128::MIN;
    }
    truncated as i128
}
