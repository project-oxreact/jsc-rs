// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Pure ISO 8601 date-time validation, arithmetic, rounding, difference, and formatting
//! for `Temporal.PlainDateTime`.
//!
//! Adapted from WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//! * `Source/JavaScriptCore/runtime/TemporalPlainDateTime.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalPlainDateTimeConstructor.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalPlainDateTimePrototype.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/PlainDateTimeCore.cpp`

// ---------------------------------------------------------------------------
// Retained WebKit notices from revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
// ---------------------------------------------------------------------------
//
// ===== Source/JavaScriptCore/runtime/TemporalPlainDateTime{,Constructor,Prototype}.cpp =====
// ===== Source/JavaScriptCore/runtime/temporal/core/PlainDateTimeCore.cpp =====
// Copyright (C) 2021-2026 Apple Inc. All rights reserved.
// Copyright (C) 2022 Sony Interactive Entertainment Inc.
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

use super::duration::{
    DifferenceSettings, difference_plain_date_time_with_rounding, split_time_duration,
    temporal_duration_from_internal,
};
use super::instant::{Precision, RoundingMode, validate_rounding_increment};
use super::iso::{
    add_days_to_iso_date, date_from_fields, days_in_month, format_iso_date,
    is_iso_date_time_within_limits, iso_date_add, iso_date_compare, plain_date_with,
    regulate_iso_time,
};
use super::plain_time::PartialTime;
use super::{
    CalendarFields, CalendarId, Duration, Overflow, PlainDate, PlainTime, ShowCalendarName,
    TemporalError, TemporalUnit,
};

/// Direction for date-time addition vs subtraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateTimeAddOp {
    Add,
    Subtract,
}

/// Direction for date-time `until` vs `since`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateTimeDiffOp {
    Until,
    Since,
}

/// Validated ISO 8601 `Temporal.PlainDateTime` (`[[ISODateTime]]` + `[[Calendar]]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PlainDateTime {
    pub(crate) date: PlainDate,
    pub(crate) time: PlainTime,
}

impl PlainDateTime {
    /// Creates a validated `PlainDateTime` from already-validated date and time parts.
    pub(crate) fn from_date_time(date: PlainDate, time: PlainTime) -> Result<Self, TemporalError> {
        if !is_iso_date_time_within_limits(date.year, date.month, date.day, time) {
            return Err(TemporalError::range(
                "date time is out of range of ECMAScript representation",
            ));
        }
        Ok(Self { date, time })
    }

    /// Validates constructor arguments (`year, month, day, hour..nanosecond, calendar`).
    pub(crate) fn from_components(
        date_parts: [f64; 3],
        time_parts: [f64; 6],
        calendar: CalendarId,
    ) -> Result<Self, TemporalError> {
        let [year, month, day] = date_parts;
        if !(year >= f64::from(super::iso::MIN_YEAR) && year <= f64::from(super::iso::MAX_YEAR)) {
            return Err(TemporalError::range("year is out of range"));
        }
        let year_i32 = year as i32;
        if !(1.0..=12.0).contains(&month) {
            return Err(TemporalError::range("month is out of range"));
        }
        let month_u8 = month as u8;
        let max_day = f64::from(days_in_month(year_i32, month_u8));
        if !(1.0..=max_day).contains(&day) {
            return Err(TemporalError::range("day is out of range"));
        }
        let day_u8 = day as u8;
        let time = PlainTime::from_components(
            time_parts[0],
            time_parts[1],
            time_parts[2],
            time_parts[3],
            time_parts[4],
            time_parts[5],
        )?;
        let date = PlainDate::new_unchecked(year_i32, month_u8, day_u8, calendar);
        Self::from_date_time(date, time)
    }

    /// `InterpretTemporalDateTimeFields(calendar, fields, overflow)`.
    pub(crate) fn from_fields(
        date_fields: CalendarFields,
        time_fields: [i64; 6],
        overflow: Overflow,
        calendar: CalendarId,
    ) -> Result<Self, TemporalError> {
        let date = date_from_fields(date_fields, overflow, calendar)?;
        let time = regulate_iso_time(
            time_fields[0],
            time_fields[1],
            time_fields[2],
            time_fields[3],
            time_fields[4],
            time_fields[5],
            overflow,
        )?;
        Self::from_date_time(date, time)
    }

    /// `CompareISODateTime(dt1, dt2)` -> `-1`, `0`, or `1`.
    pub(crate) fn compare(self, other: Self) -> i32 {
        let d = iso_date_compare(self.date, other.date);
        if d != 0 {
            return d;
        }
        self.time.compare(other.time)
    }

    /// `Temporal.PlainDateTime.prototype.with`.
    pub(crate) fn with_partial(
        self,
        date_partial: CalendarFields,
        time_partial: PartialTime,
        overflow: Overflow,
    ) -> Result<Self, TemporalError> {
        let date = plain_date_with(self.date, date_partial, overflow)?;
        let time = self.time.with_partial(time_partial, overflow)?;
        Self::from_date_time(date, time)
    }

    /// `Temporal.PlainDateTime.prototype.withPlainTime`.
    pub(crate) fn with_plain_time(self, time: Option<PlainTime>) -> Result<Self, TemporalError> {
        Self::from_date_time(self.date, time.unwrap_or(PlainTime::MIDNIGHT))
    }

    /// `Temporal.PlainDateTime.prototype.withCalendar`.
    pub(crate) fn with_calendar(self, calendar: CalendarId) -> Self {
        Self {
            date: PlainDate::new_unchecked(
                self.date.year,
                self.date.month,
                self.date.day,
                calendar,
            ),
            time: self.time,
        }
    }

    /// `AddDateTime` (`Temporal.PlainDateTime.prototype.{add,subtract}`).
    pub(crate) fn add_duration(
        self,
        duration: Duration,
        overflow: Overflow,
        op: DateTimeAddOp,
    ) -> Result<Self, TemporalError> {
        let dur = match op {
            DateTimeAddOp::Add => duration,
            DateTimeAddOp::Subtract => duration.negated(),
        };
        let total_time_ns = self
            .time
            .total_nanoseconds()
            .checked_add(dur.time_components_ns())
            .ok_or_else(|| {
                TemporalError::range("date time is out of range of ECMAScript representation")
            })?;
        let (overflow_days, subday_ns) = split_time_duration(total_time_ns);
        let new_time = PlainTime::from_subday_ns(subday_ns);
        let total_days = dur.days.checked_add(overflow_days).ok_or_else(|| {
            TemporalError::range("date time is out of range of ECMAScript representation")
        })?;
        let date_dur = Duration {
            years: dur.years,
            months: dur.months,
            weeks: dur.weeks,
            days: total_days,
            ..Duration::default()
        };
        let new_date = iso_date_add(self.date, date_dur, overflow)?;
        Self::from_date_time(new_date, new_time)
    }

    /// `DifferenceTemporalPlainDateTime` (`until` / `since`).
    pub(crate) fn difference(
        self,
        other: Self,
        settings: DifferenceSettings,
        op: DateTimeDiffOp,
    ) -> Result<Duration, TemporalError> {
        if self.date.calendar != other.date.calendar {
            return Err(TemporalError::range(
                "cannot compute difference between dates with different calendars",
            ));
        }
        if self.date == other.date && self.time == other.time {
            return Ok(Duration::default());
        }
        let internal = difference_plain_date_time_with_rounding(
            self.date,
            self.time,
            other.date,
            other.time,
            settings.largest_unit,
            settings.smallest_unit,
            settings.rounding_mode,
            settings.rounding_increment,
        )?;
        let mut dur = temporal_duration_from_internal(internal, settings.largest_unit)?;
        if op == DateTimeDiffOp::Since {
            dur = dur.negated();
        }
        Ok(dur)
    }

    /// `Temporal.PlainDateTime.prototype.round(roundTo)`.
    pub(crate) fn round(
        self,
        increment: u64,
        smallest_unit: TemporalUnit,
        mode: RoundingMode,
    ) -> Result<Self, TemporalError> {
        if smallest_unit < TemporalUnit::Day {
            return Err(TemporalError::range("smallestUnit is a disallowed unit"));
        }
        if smallest_unit == TemporalUnit::Day {
            validate_rounding_increment(increment, Some(1), true)?;
        } else {
            let max = smallest_unit.maximum_duration_rounding_increment();
            validate_rounding_increment(increment, max, false)?;
        }
        let (delta_days, rounded_time) = self.time.round_time(increment, smallest_unit, mode);
        let new_date = if delta_days != 0 {
            add_days_to_iso_date(self.date, delta_days).ok_or_else(|| {
                TemporalError::range("date time is out of range of ECMAScript representation")
            })?
        } else {
            self.date
        };
        Self::from_date_time(new_date, rounded_time)
    }

    /// `ISODateTimeToString(dateTime, calendar, precision, showCalendar)`.
    pub(crate) fn format(self, precision: Precision, show_calendar: ShowCalendarName) -> String {
        let mut out = format!(
            "{}T{}",
            format_iso_date(self.date),
            self.time.format_time(precision)
        );
        match show_calendar {
            ShowCalendarName::Auto => {
                if self.date.calendar != CalendarId::Iso8601 {
                    out.push_str(&format!("[u-ca={}]", self.date.calendar.as_str()));
                }
            }
            ShowCalendarName::Never => {}
            ShowCalendarName::Always => {
                out.push_str(&format!("[u-ca={}]", self.date.calendar.as_str()));
            }
            ShowCalendarName::Critical => {
                out.push_str(&format!("[!u-ca={}]", self.date.calendar.as_str()));
            }
        }
        out
    }

    /// `Temporal.PlainDateTime.prototype.toString(options)`.
    pub(crate) fn to_string_with_options(
        self,
        show_calendar: ShowCalendarName,
        precision: Precision,
        increment: u64,
        unit: TemporalUnit,
        mode: RoundingMode,
    ) -> Result<String, TemporalError> {
        if precision == Precision::Auto {
            return Ok(self.format(Precision::Auto, show_calendar));
        }
        let (delta_days, rounded_time) = self.time.round_time(increment, unit, mode);
        let new_date = if delta_days != 0 {
            add_days_to_iso_date(self.date, delta_days).ok_or_else(|| {
                TemporalError::range("date time is out of range of ECMAScript representation")
            })?
        } else {
            self.date
        };
        let rounded = Self::from_date_time(new_date, rounded_time)?;
        Ok(rounded.format(precision, show_calendar))
    }
}
