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

pub(crate) mod instant;
pub(crate) mod iso;
pub(crate) mod parse;
pub(crate) mod partial_date;
#[cfg(test)]
mod tests;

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

/// ISO 8601 calendar identifier (the sole calendar implemented in this slice).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum CalendarId {
    #[default]
    Iso8601,
}

impl CalendarId {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Iso8601 => "iso8601",
        }
    }

    /// Recognizes built-in calendar identifiers supported by this ISO-only slice.
    pub(crate) fn from_builtin_str(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("iso8601") {
            Some(Self::Iso8601)
        } else {
            None
        }
    }
}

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
