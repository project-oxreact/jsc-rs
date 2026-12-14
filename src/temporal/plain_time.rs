// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Pure ISO 8601 wall-clock arithmetic, rounding, difference, and formatting
//! for `Temporal.PlainTime`.
//!
//! Adapted from WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//! * `Source/JavaScriptCore/runtime/TemporalPlainTime.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalPlainTimeConstructor.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalPlainTimePrototype.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/ISOArithmetic.cpp`

// ---------------------------------------------------------------------------
// Retained WebKit notices from revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
// ---------------------------------------------------------------------------
//
// ===== Source/JavaScriptCore/runtime/TemporalPlainTime{,Constructor,Prototype}.cpp =====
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
    DifferenceSettings, round_time_duration, split_time_duration, temporal_duration_from_internal,
};
use super::instant::{
    Precision, RoundingMode, round_number_to_increment_i128, validate_rounding_increment,
};
use super::iso::{NS_PER_DAY, regulate_iso_time};
use super::{Duration, InternalDuration, Overflow, PlainTime, TemporalError, TemporalUnit};

/// Partial wall-clock fields for `Temporal.PlainTime.prototype.with`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PartialTime {
    pub(crate) hour: Option<i64>,
    pub(crate) minute: Option<i64>,
    pub(crate) second: Option<i64>,
    pub(crate) millisecond: Option<i64>,
    pub(crate) microsecond: Option<i64>,
    pub(crate) nanosecond: Option<i64>,
}

impl PlainTime {
    /// Validates constructor components (`0..=23`, `0..=59`, `0..=59`, `0..=999`, `0..=999`, `0..=999`).
    pub(crate) fn from_components(
        hour: f64,
        minute: f64,
        second: f64,
        millisecond: f64,
        microsecond: f64,
        nanosecond: f64,
    ) -> Result<Self, TemporalError> {
        if !(0.0..=23.0).contains(&hour) {
            return Err(TemporalError::range("hour is out of range"));
        }
        if !(0.0..=59.0).contains(&minute) {
            return Err(TemporalError::range("minute is out of range"));
        }
        if !(0.0..=59.0).contains(&second) {
            return Err(TemporalError::range("second is out of range"));
        }
        if !(0.0..=999.0).contains(&millisecond) {
            return Err(TemporalError::range("millisecond is out of range"));
        }
        if !(0.0..=999.0).contains(&microsecond) {
            return Err(TemporalError::range("microsecond is out of range"));
        }
        if !(0.0..=999.0).contains(&nanosecond) {
            return Err(TemporalError::range("nanosecond is out of range"));
        }
        Ok(Self::new_unchecked(
            hour as u8,
            minute as u8,
            second as u8,
            millisecond as u16,
            microsecond as u16,
            nanosecond as u16,
        ))
    }

    /// `CompareTimeRecord(t1, t2)` -> `-1`, `0`, or `1`.
    pub(crate) fn compare(self, other: Self) -> i32 {
        match self.cmp(&other) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }

    /// `AddTime` ignoring date fields and wrapping modulo 24 hours.
    pub(crate) fn add_duration(self, duration: Duration, subtract: bool) -> Self {
        let delta = if subtract {
            -duration.time_components_ns()
        } else {
            duration.time_components_ns()
        };
        let total = (self.total_nanoseconds() + delta).rem_euclid(NS_PER_DAY);
        Self::from_subday_ns(total)
    }

    /// `Temporal.PlainTime.prototype.with`.
    pub(crate) fn with_partial(
        self,
        partial: PartialTime,
        overflow: Overflow,
    ) -> Result<Self, TemporalError> {
        regulate_iso_time(
            partial.hour.unwrap_or(i64::from(self.hour)),
            partial.minute.unwrap_or(i64::from(self.minute)),
            partial.second.unwrap_or(i64::from(self.second)),
            partial.millisecond.unwrap_or(i64::from(self.millisecond)),
            partial.microsecond.unwrap_or(i64::from(self.microsecond)),
            partial.nanosecond.unwrap_or(i64::from(self.nanosecond)),
            overflow,
        )
    }

    /// `RoundTime(time, increment, unit, roundingMode)` returning `(delta_days, rounded_time)`.
    pub(crate) fn round_time(
        self,
        increment: u64,
        unit: TemporalUnit,
        mode: RoundingMode,
    ) -> (i64, Self) {
        let unit_len = unit
            .length_in_nanoseconds()
            .expect("round_time requires day or time unit");
        let step = unit_len * i128::from(increment);
        let rounded_ns = round_number_to_increment_i128(self.total_nanoseconds(), step, mode);
        let (delta_days, subday_ns) = split_time_duration(rounded_ns);
        (delta_days, Self::from_subday_ns(subday_ns))
    }

    /// `Temporal.PlainTime.prototype.round(roundTo)`.
    pub(crate) fn round(
        self,
        increment: u64,
        smallest_unit: TemporalUnit,
        mode: RoundingMode,
    ) -> Result<Self, TemporalError> {
        if smallest_unit <= TemporalUnit::Day {
            return Err(TemporalError::range("smallestUnit is a disallowed unit"));
        }
        let max = smallest_unit.maximum_duration_rounding_increment();
        validate_rounding_increment(increment, max, false)?;
        Ok(self.round_time(increment, smallest_unit, mode).1)
    }

    /// `DifferenceTemporalPlainTime` (`until` / `since`).
    pub(crate) fn difference(
        self,
        other: Self,
        settings: DifferenceSettings,
        since: bool,
    ) -> Result<Duration, TemporalError> {
        let diff_ns = other.total_nanoseconds() - self.total_nanoseconds();
        let rounded = round_time_duration(
            diff_ns,
            settings.rounding_increment,
            settings.smallest_unit,
            settings.rounding_mode,
        )?;
        let mut dur = temporal_duration_from_internal(
            InternalDuration::from_time(rounded),
            settings.largest_unit,
        )?;
        if since {
            dur = dur.negated();
        }
        Ok(dur)
    }

    /// `TimeRecordToString(time, precision)`.
    pub(crate) fn format_time(self, precision: Precision) -> String {
        let mut out = format!("{:02}:{:02}", self.hour, self.minute);
        let fraction = u32::from(self.millisecond) * 1_000_000
            + u32::from(self.microsecond) * 1_000
            + u32::from(self.nanosecond);
        match precision {
            Precision::Minute => {}
            Precision::Auto => {
                out.push_str(&format!(":{:02}", self.second));
                if fraction != 0 {
                    let padded = format!("{fraction:09}");
                    let trimmed = padded.trim_end_matches('0');
                    out.push('.');
                    out.push_str(trimmed);
                }
            }
            Precision::Fixed(digits) => {
                out.push_str(&format!(":{:02}", self.second));
                if digits > 0 {
                    let padded = format!("{fraction:09}");
                    out.push('.');
                    out.push_str(&padded[..usize::from(digits)]);
                }
            }
        }
        out
    }

    /// `Temporal.PlainTime.prototype.toString(options)`.
    pub(crate) fn to_string_with_options(
        self,
        precision: Precision,
        increment: u64,
        unit: TemporalUnit,
        mode: RoundingMode,
    ) -> String {
        if precision == Precision::Auto {
            return self.format_time(Precision::Auto);
        }
        let (_, rounded) = self.round_time(increment, unit, mode);
        rounded.format_time(precision)
    }
}
