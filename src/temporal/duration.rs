// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Pure ISO 8601 arithmetic, balancing, rounding, total, comparison, and formatting
//! for `Temporal.Duration`.
//!
//! Adapted from WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//! * `Source/JavaScriptCore/runtime/TemporalDuration.cpp`
//! * `Source/JavaScriptCore/runtime/FractionToDouble.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/DurationArithmetic.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/PlainDateTimeCore.cpp`

// ---------------------------------------------------------------------------
// Retained WebKit notices from revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
// ---------------------------------------------------------------------------
//
// ===== Source/JavaScriptCore/runtime/FractionToDouble.cpp =====
// Copyright (C) 2025 Igalia, S.L. All rights reserved.
//
// ===== Source/JavaScriptCore/runtime/TemporalDuration.cpp =====
// ===== Source/JavaScriptCore/runtime/temporal/core/DurationArithmetic.cpp =====
// ===== Source/JavaScriptCore/runtime/temporal/core/PlainDateTimeCore.cpp =====
// Copyright (C) 2021 Sony Interactive Entertainment Inc.
// Copyright (C) 2021-2026 Apple Inc. All rights reserved.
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

use super::instant::{
    ExactTime, Precision, RoundingMode, apply_unsigned_rounding_mode, get_unsigned_rounding_mode,
    round_number_to_increment_i128, validate_rounding_increment,
};
use super::iso::{
    MAX_TIME_DURATION_NS, NS_PER_DAY, NS_PER_HOUR, NS_PER_MICROSECOND, NS_PER_MILLISECOND,
    NS_PER_MINUTE, NS_PER_SECOND, add_days_to_iso_date, diff_iso_date, diff_iso_date_time,
    get_utc_epoch_nanoseconds, is_iso_date_time_within_limits, is_valid_duration, iso_date_add,
};
use super::zoned_date_time::{
    Disambiguation, TimeZoneId, ZonedDateTime, get_epoch_nanoseconds_for, get_iso_date_time_for,
};
use super::{
    CalendarId, Duration, InternalDuration, Overflow, PlainDate, PlainTime, RelativeTo,
    TemporalError, TemporalUnit, double_to_i64_saturating, double_to_i128_saturating,
};
use crate::calendar;

/// Unit group for `GetDifferenceSettings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitGroup {
    Date,
    Time,
    DateTime,
}

/// Resolved settings from `GetDifferenceSettings`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DifferenceSettings {
    pub(crate) smallest_unit: TemporalUnit,
    pub(crate) largest_unit: TemporalUnit,
    pub(crate) rounding_mode: RoundingMode,
    pub(crate) rounding_increment: u64,
}

/// `GetDifferenceSettings` (`TemporalObject.cpp:307-395`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_difference_settings(
    largest_arg: Option<&str>,
    increment_arg: Option<u64>,
    mode_arg: Option<&str>,
    smallest_arg: Option<&str>,
    unit_group: UnitGroup,
    fallback_smallest: TemporalUnit,
    smallest_largest_default: TemporalUnit,
    since: bool,
) -> Result<DifferenceSettings, TemporalError> {
    let unit_allowed = |u: TemporalUnit| -> bool {
        match unit_group {
            UnitGroup::Date => u <= TemporalUnit::Day,
            UnitGroup::Time => u >= TemporalUnit::Hour,
            UnitGroup::DateTime => true,
        }
    };

    let largest_opt = match largest_arg {
        None | Some("auto") => None,
        Some(s) => {
            let u = TemporalUnit::parse(s)?;
            if !unit_allowed(u) {
                return Err(TemporalError::range("largestUnit is a disallowed unit"));
            }
            Some(u)
        }
    };

    let smallest_unit = match smallest_arg {
        None => fallback_smallest,
        Some("auto") => {
            return Err(TemporalError::range("smallestUnit cannot be \"auto\""));
        }
        Some(s) => {
            let u = TemporalUnit::parse(s)?;
            if !unit_allowed(u) {
                return Err(TemporalError::range("smallestUnit is a disallowed unit"));
            }
            u
        }
    };

    let default_largest = TemporalUnit::larger(smallest_largest_default, smallest_unit);
    let largest_unit = largest_opt.unwrap_or(default_largest);
    if smallest_unit < largest_unit {
        return Err(TemporalError::range(
            "smallestUnit must be smaller than largestUnit",
        ));
    }

    let rounding_increment = increment_arg.unwrap_or(1);
    if let Some(max) = smallest_unit.maximum_duration_rounding_increment() {
        validate_rounding_increment(rounding_increment, Some(max), false)?;
    }

    let mut rounding_mode = match mode_arg {
        None => RoundingMode::Trunc,
        Some(s) => RoundingMode::parse(s)?,
    };
    if since {
        rounding_mode = rounding_mode.negate();
    }

    Ok(DifferenceSettings {
        smallest_unit,
        largest_unit,
        rounding_mode,
        rounding_increment,
    })
}

/// `DifferenceTemporalPlainDate` (`TemporalPlainDate.cpp:401-460`).
pub(crate) fn difference_plain_date(
    one: PlainDate,
    two: PlainDate,
    settings: DifferenceSettings,
    since: bool,
) -> Result<Duration, TemporalError> {
    if one.calendar != two.calendar {
        return Err(TemporalError::range(
            "cannot compute difference between dates with different calendars",
        ));
    }
    if one.year == two.year && one.month == two.month && one.day == two.day {
        return Ok(Duration::default());
    }
    let date_diff = diff_iso_date(one, two, settings.largest_unit);
    let mut internal = InternalDuration::combine(date_diff, 0);
    if settings.smallest_unit != TemporalUnit::Day || settings.rounding_increment != 1 {
        let origin_ns = get_utc_epoch_nanoseconds(one, PlainTime::MIDNIGHT);
        let dest_ns = get_utc_epoch_nanoseconds(two, PlainTime::MIDNIGHT);
        internal = round_relative_duration(
            internal,
            origin_ns,
            dest_ns,
            one,
            PlainTime::MIDNIGHT,
            settings.largest_unit,
            settings.rounding_increment,
            settings.smallest_unit,
            settings.rounding_mode,
            None,
        )?;
    }
    let mut dur = temporal_duration_from_internal(internal, settings.largest_unit)?;
    if since {
        dur = dur.negated();
    }
    Ok(dur)
}

/// Partial duration fields for `Temporal.Duration.prototype.with`.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PartialDuration {
    pub(crate) years: Option<i64>,
    pub(crate) months: Option<i64>,
    pub(crate) weeks: Option<i64>,
    pub(crate) days: Option<i64>,
    pub(crate) hours: Option<i64>,
    pub(crate) minutes: Option<i64>,
    pub(crate) seconds: Option<i64>,
    pub(crate) milliseconds: Option<i64>,
    pub(crate) microseconds: Option<i128>,
    pub(crate) nanoseconds: Option<i128>,
}

/// Options for `Temporal.Duration.prototype.round`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DurationRoundOptions {
    pub(crate) largest_unit: Option<TemporalUnit>,
    pub(crate) largest_unit_auto: bool,
    pub(crate) smallest_unit: Option<TemporalUnit>,
    pub(crate) rounding_increment: u64,
    pub(crate) rounding_mode: RoundingMode,
    pub(crate) relative_to: Option<RelativeTo>,
}

const MAX_SAFE_INTEGER_F64: f64 = 9_007_199_254_740_991.0;

fn is_safe_integer_f64(v: f64) -> bool {
    v.is_finite() && v.trunc() == v && v.abs() <= MAX_SAFE_INTEGER_F64
}

fn int128_to_dd(value: i128) -> [f64; 2] {
    let hi = value as f64;
    let lo = (value - (hi as i128)) as f64;
    [hi, lo]
}

fn dd_sum(a: f64, b: f64) -> [f64; 2] {
    let sum = a + b;
    let b_virtual = sum - a;
    let a_virtual = sum - b_virtual;
    let b_roundoff = b - b_virtual;
    let a_roundoff = a - a_virtual;
    let error = a_roundoff + b_roundoff;
    [sum, error]
}

fn dd_product(a: f64, b: f64) -> [f64; 2] {
    let product = a * b;
    let error = a.mul_add(b, -product);
    [product, error]
}

/// Exact double-double `numerator / denominator` (`FractionToDouble.cpp:149-203`).
pub(crate) fn fraction_to_double(numerator: i128, denominator: i128) -> f64 {
    debug_assert!(denominator > 0);
    if numerator == 0 {
        return 0.0;
    }
    if denominator == 1 {
        return numerator as f64;
    }
    let num_f = numerator as f64;
    let den_f = denominator as f64;
    if is_safe_integer_f64(num_f) && is_safe_integer_f64(den_f) {
        return num_f / den_f;
    }
    let n = int128_to_dd(numerator);
    let d = int128_to_dd(denominator);
    let q0 = n[0] / d[0];
    let p = dd_product(q0, d[0]);
    let r = dd_sum(n[0], -p[0]);
    let error = r[1] + n[1] - p[1] - q0 * d[1];
    let q1 = (r[0] + error) / d[0];
    q0 + q1
}

/// `TotalTimeDuration(timeDuration, unit)` (`DurationArithmetic.cpp:143-151`).
pub(crate) fn total_time_duration(time_ns: i128, unit: TemporalUnit) -> f64 {
    let unit_len = unit
        .length_in_nanoseconds()
        .expect("total_time_duration requires non-calendar unit");
    fraction_to_double(time_ns, unit_len)
}

/// `SplitTimeDuration` (`DurationArithmetic.cpp:112-122`).
pub(crate) const fn split_time_duration(time_ns: i128) -> (i64, i128) {
    let overflow_days = time_ns.div_euclid(NS_PER_DAY) as i64;
    let subday_ns = time_ns.rem_euclid(NS_PER_DAY);
    (overflow_days, subday_ns)
}

/// `Add24HourDaysToTimeDuration(d, days)` (`DurationArithmetic.cpp:258-266`).
pub(crate) fn add_24_hour_days_to_time_duration(
    time_ns: i128,
    days: i64,
) -> Result<i128, TemporalError> {
    let days_ns = i128::from(days)
        .checked_mul(NS_PER_DAY)
        .ok_or_else(|| TemporalError::range("Total time in duration is out of range"))?;
    let total = time_ns
        .checked_add(days_ns)
        .ok_or_else(|| TemporalError::range("Total time in duration is out of range"))?;
    if total.abs() > MAX_TIME_DURATION_NS {
        return Err(TemporalError::range(
            "Total time in duration is out of range",
        ));
    }
    Ok(total)
}

/// `RoundTimeDuration(timeDuration, increment, unit, roundingMode)`.
pub(crate) fn round_time_duration(
    time_ns: i128,
    increment: u64,
    unit: TemporalUnit,
    mode: RoundingMode,
) -> Result<i128, TemporalError> {
    let unit_len = unit
        .length_in_nanoseconds()
        .expect("round_time_duration requires time or day unit");
    let step = unit_len
        .checked_mul(i128::from(increment))
        .ok_or_else(|| TemporalError::range("Rounded duration exceeds maximum time duration"))?;
    let rounded = round_number_to_increment_i128(time_ns, step, mode);
    if rounded.abs() > MAX_TIME_DURATION_NS {
        return Err(TemporalError::range(
            "Rounded duration exceeds maximum time duration",
        ));
    }
    Ok(rounded)
}

/// `TemporalDurationFromInternal(internalDuration, largestUnit)` (`DurationArithmetic.cpp:164-254`).
pub(crate) fn temporal_duration_from_internal(
    internal: InternalDuration,
    largest_unit: TemporalUnit,
) -> Result<Duration, TemporalError> {
    let mut days: i64 = 0;
    let mut hours: i64 = 0;
    let mut minutes: i64 = 0;
    let mut seconds: i64 = 0;
    let mut milliseconds: i128 = 0;
    let mut microseconds: i128 = 0;

    let sign = i128::from(internal.time_sign());
    let mut nanoseconds = internal.time.abs();

    if largest_unit <= TemporalUnit::Day {
        microseconds = nanoseconds / 1_000;
        nanoseconds %= 1_000;
        milliseconds = microseconds / 1_000;
        microseconds %= 1_000;
        seconds = (milliseconds / 1_000) as i64;
        milliseconds %= 1_000;
        minutes = seconds / 60;
        seconds %= 60;
        hours = minutes / 60;
        minutes %= 60;
        days = hours / 24;
        hours %= 24;
    } else if largest_unit == TemporalUnit::Hour {
        microseconds = nanoseconds / 1_000;
        nanoseconds %= 1_000;
        milliseconds = microseconds / 1_000;
        microseconds %= 1_000;
        seconds = (milliseconds / 1_000) as i64;
        milliseconds %= 1_000;
        minutes = seconds / 60;
        seconds %= 60;
        hours = minutes / 60;
        minutes %= 60;
    } else if largest_unit == TemporalUnit::Minute {
        microseconds = nanoseconds / 1_000;
        nanoseconds %= 1_000;
        milliseconds = microseconds / 1_000;
        microseconds %= 1_000;
        seconds = (milliseconds / 1_000) as i64;
        milliseconds %= 1_000;
        minutes = seconds / 60;
        seconds %= 60;
    } else if largest_unit == TemporalUnit::Second {
        microseconds = nanoseconds / 1_000;
        nanoseconds %= 1_000;
        milliseconds = microseconds / 1_000;
        microseconds %= 1_000;
        seconds = (milliseconds / 1_000) as i64;
        milliseconds %= 1_000;
    } else if largest_unit == TemporalUnit::Millisecond {
        microseconds = nanoseconds / 1_000;
        nanoseconds %= 1_000;
        milliseconds = microseconds / 1_000;
        microseconds %= 1_000;
    } else if largest_unit == TemporalUnit::Microsecond {
        microseconds = nanoseconds / 1_000;
        nanoseconds %= 1_000;
    }

    let sign64 = sign as i64;
    if hours != 0 {
        hours *= sign64;
    }
    if minutes != 0 {
        minutes *= sign64;
    }
    if seconds != 0 {
        seconds *= sign64;
    }
    if milliseconds != 0 {
        milliseconds *= sign;
    }
    if microseconds != 0 {
        microseconds *= sign;
    }
    if nanoseconds != 0 {
        nanoseconds *= sign;
    }

    let total_days = internal
        .date
        .days
        .checked_add(days * sign64)
        .ok_or_else(|| TemporalError::range("Duration is outside the representable range"))?;

    // Apply R(F(x)) per CreateTemporalDuration so Int128 values that round through float64
    // past the nanoseconds limit are rejected by is_valid_duration.
    let result = Duration {
        years: internal.date.years,
        months: internal.date.months,
        weeks: internal.date.weeks,
        days: total_days,
        hours,
        minutes,
        seconds,
        milliseconds: double_to_i64_saturating(milliseconds as f64),
        microseconds: double_to_i128_saturating(microseconds as f64),
        nanoseconds: double_to_i128_saturating(nanoseconds as f64),
    };
    if !is_valid_duration(result) {
        return Err(TemporalError::range(
            "Duration is outside the representable range",
        ));
    }
    Ok(result)
}

/// `AdjustDateDurationRecord` (`DurationArithmetic.cpp:395-428`).
fn adjust_date_duration_record(
    date_duration: Duration,
    days: i64,
    weeks: Option<i64>,
    months: Option<i64>,
) -> Result<Duration, TemporalError> {
    let result = Duration {
        years: date_duration.years,
        months: months.unwrap_or(date_duration.months),
        weeks: weeks.unwrap_or(date_duration.weeks),
        days,
        ..Duration::default()
    };
    if !is_valid_duration(result) {
        return Err(TemporalError::range(
            "Temporal.Duration properties must be valid and of consistent sign",
        ));
    }
    Ok(result)
}

fn epoch_ns_for_date_time(
    date: PlainDate,
    time: PlainTime,
    time_zone: Option<TimeZoneId>,
) -> Result<i128, TemporalError> {
    if let Some(tz) = time_zone {
        Ok(get_epoch_nanoseconds_for(tz, date, time, Disambiguation::Compatible)?.0)
    } else {
        Ok(get_utc_epoch_nanoseconds(date, time))
    }
}

fn add_zoned_date_time(zdt: ZonedDateTime, duration: Duration) -> Result<ExactTime, TemporalError> {
    add_zoned_with_overflow(zdt, duration, Overflow::Constrain)
}

pub(crate) fn add_zoned_with_overflow(
    zdt: ZonedDateTime,
    duration: Duration,
    overflow: Overflow,
) -> Result<ExactTime, TemporalError> {
    let time_ns = duration.time_components_ns();
    if duration.years == 0 && duration.months == 0 && duration.weeks == 0 && duration.days == 0 {
        let final_ns = zdt
            .exact
            .0
            .checked_add(time_ns)
            .ok_or_else(|| TemporalError::range("ZonedDateTime arithmetic out of range"))?;
        return ExactTime::from_epoch_nanoseconds(final_ns);
    }
    let local = zdt.local_date_time()?;
    let date_only = Duration {
        years: duration.years,
        months: duration.months,
        weeks: duration.weeks,
        days: duration.days,
        ..Duration::default()
    };
    let end_date = iso_date_add(local.date, date_only, overflow)?;
    let intermediate_exact = get_epoch_nanoseconds_for(
        zdt.time_zone,
        end_date,
        local.time,
        Disambiguation::Compatible,
    )?;
    let final_ns = intermediate_exact
        .0
        .checked_add(time_ns)
        .ok_or_else(|| TemporalError::range("ZonedDateTime arithmetic out of range"))?;
    ExactTime::from_epoch_nanoseconds(final_ns)
}

/// `DifferenceZonedDateTime` (`ZonedDateTimeCore.cpp:158-238`).
pub(crate) fn difference_zoned_date_time(
    ns1: ExactTime,
    ns2: ExactTime,
    time_zone: TimeZoneId,
    calendar: CalendarId,
    largest_unit: TemporalUnit,
) -> Result<InternalDuration, TemporalError> {
    if ns1.0 == ns2.0 {
        return Ok(InternalDuration::default());
    }
    let start = get_iso_date_time_for(time_zone, ns1, calendar)?;
    let end = get_iso_date_time_for(time_zone, ns2, calendar)?;
    if start.date == end.date {
        return Ok(InternalDuration::from_time(ns2.0 - ns1.0));
    }

    // TC39 sign convention: sign = +1 when ns2 < ns1, -1 when ns2 > ns1,
    // so `day_correction * sign` steps backwards from `end.date` toward `start.date`.
    let sign = if ns2.0 < ns1.0 { 1_i32 } else { -1_i32 };
    let max_day_correction = if sign == -1 { 2_i32 } else { 1_i32 };
    let mut day_correction = 0_i32;

    let time_diff = end.time.total_nanoseconds() - start.time.total_nanoseconds();
    let time_sign = if time_diff < 0 {
        -1
    } else if time_diff > 0 {
        1
    } else {
        0
    };
    if time_sign == sign {
        day_correction += 1;
    }

    let mut intermediate_date = end.date;
    let mut adjusted_time_diff = time_diff;
    let mut success = false;
    while day_correction <= max_day_correction && !success {
        intermediate_date =
            add_days_to_iso_date(end.date, i64::from(day_correction) * i64::from(sign))
                .ok_or_else(|| TemporalError::range("date is outside the representable range"))?;
        let intermediate_ns = if intermediate_date == start.date {
            ns1
        } else {
            get_epoch_nanoseconds_for(
                time_zone,
                intermediate_date,
                start.time,
                Disambiguation::Compatible,
            )?
        };
        adjusted_time_diff = ns2.0 - intermediate_ns.0;
        let adj_time_sign = if adjusted_time_diff < 0 {
            -1
        } else if adjusted_time_diff > 0 {
            1
        } else {
            0
        };
        if sign != adj_time_sign {
            success = true;
        }
        day_correction += 1;
    }
    if !success {
        return Err(TemporalError::range(
            "Unable to compute zoned date-time difference across time zone transition",
        ));
    }

    let date_largest = if largest_unit > TemporalUnit::Day {
        TemporalUnit::Day
    } else {
        largest_unit
    };
    let date_diff = diff_iso_date(start.date, intermediate_date, date_largest);
    Ok(InternalDuration::combine(date_diff, adjusted_time_diff))
}

struct NudgeWindow {
    r1: i64,
    r2: i64,
    start_epoch_ns: i128,
    end_epoch_ns: i128,
    start_duration: Duration,
    end_duration: Duration,
}

struct NudgeResult {
    duration: InternalDuration,
    nudged_epoch_ns: i128,
    did_expand_calendar_unit: bool,
}

struct Nudged {
    nudge_result: NudgeResult,
    total: f64,
}

#[allow(clippy::too_many_arguments)]
fn compute_nudge_window(
    sign: i32,
    duration: InternalDuration,
    origin_epoch_ns: i128,
    iso_date: PlainDate,
    iso_time: PlainTime,
    increment: u64,
    unit: TemporalUnit,
    additional_shift: bool,
    time_zone: Option<TimeZoneId>,
) -> Result<NudgeWindow, TemporalError> {
    let sign64 = i64::from(sign);
    let inc64 = increment as i64;
    let shift = inc64
        .checked_mul(sign64)
        .ok_or_else(|| TemporalError::range("Rounding shift overflow"))?;

    let (r1, r2, start_duration, end_duration) = match unit {
        TemporalUnit::Year => {
            let years = round_number_to_increment_i128(
                i128::from(duration.date.years),
                i128::from(increment),
                RoundingMode::Trunc,
            ) as i64;
            let r1 = years + if additional_shift { shift } else { 0 };
            let r2 = r1 + shift;
            let sd = Duration {
                years: r1,
                ..Duration::default()
            };
            let ed = Duration {
                years: r2,
                ..Duration::default()
            };
            (r1, r2, sd, ed)
        }
        TemporalUnit::Month => {
            let months = round_number_to_increment_i128(
                i128::from(duration.date.months),
                i128::from(increment),
                RoundingMode::Trunc,
            ) as i64;
            let r1 = months + if additional_shift { shift } else { 0 };
            let r2 = r1 + shift;
            let sd = adjust_date_duration_record(duration.date, 0, Some(0), Some(r1))?;
            let ed = adjust_date_duration_record(duration.date, 0, Some(0), Some(r2))?;
            (r1, r2, sd, ed)
        }
        TemporalUnit::Week => {
            let years_months = adjust_date_duration_record(duration.date, 0, Some(0), None)?;
            let weeks_start = iso_date_add(iso_date, years_months, Overflow::Constrain)?;
            let weeks_end = add_days_to_iso_date(weeks_start, duration.date.days)
                .ok_or_else(|| TemporalError::range("date is outside the representable range"))?;
            let until_result = diff_iso_date(weeks_start, weeks_end, TemporalUnit::Week);
            let weeks = round_number_to_increment_i128(
                i128::from(duration.date.weeks + until_result.weeks),
                i128::from(increment),
                RoundingMode::Trunc,
            ) as i64;
            let r1 = weeks;
            let r2 = r1 + shift;
            let sd = adjust_date_duration_record(duration.date, 0, Some(r1), None)?;
            let ed = adjust_date_duration_record(duration.date, 0, Some(r2), None)?;
            (r1, r2, sd, ed)
        }
        TemporalUnit::Day => {
            let days = round_number_to_increment_i128(
                i128::from(duration.date.days),
                i128::from(increment),
                RoundingMode::Trunc,
            ) as i64;
            let r1 = days;
            let r2 = r1 + shift;
            let sd = adjust_date_duration_record(duration.date, r1, None, None)?;
            let ed = adjust_date_duration_record(duration.date, r2, None, None)?;
            (r1, r2, sd, ed)
        }
        _ => unreachable!("compute_nudge_window only called for date units"),
    };

    let start_epoch_ns = if start_duration.years == 0
        && start_duration.months == 0
        && start_duration.weeks == 0
        && start_duration.days == 0
    {
        origin_epoch_ns
    } else {
        let start = iso_date_add(iso_date, start_duration, Overflow::Constrain)?;
        let start_days = calendar::date_to_days_from_1970(
            start.year,
            i32::from(start.month) - 1,
            i32::from(start.day),
        ) as i64;
        if start_days.abs() > 100_000_000 {
            return Err(TemporalError::range(
                "date is outside the representable range",
            ));
        }
        epoch_ns_for_date_time(start, iso_time, time_zone)?
    };

    let end = iso_date_add(iso_date, end_duration, Overflow::Constrain)?;
    let end_days =
        calendar::date_to_days_from_1970(end.year, i32::from(end.month) - 1, i32::from(end.day))
            as i64;
    if end_days.abs() > 100_000_000 {
        return Err(TemporalError::range(
            "date is outside the representable range",
        ));
    }
    let end_epoch_ns = epoch_ns_for_date_time(end, iso_time, time_zone)?;

    Ok(NudgeWindow {
        r1,
        r2,
        start_epoch_ns,
        end_epoch_ns,
        start_duration,
        end_duration,
    })
}

/// `NudgeToCalendarUnit` (`DurationArithmetic.cpp:587-655`).
#[allow(clippy::too_many_arguments)]
fn nudge_to_calendar_unit(
    sign: i32,
    duration: InternalDuration,
    origin_epoch_ns: i128,
    dest_epoch_ns: i128,
    iso_date: PlainDate,
    iso_time: PlainTime,
    increment: u64,
    unit: TemporalUnit,
    rounding_mode: RoundingMode,
    time_zone: Option<TimeZoneId>,
) -> Result<Nudged, TemporalError> {
    let mut nudge_window = compute_nudge_window(
        sign,
        duration,
        origin_epoch_ns,
        iso_date,
        iso_time,
        increment,
        unit,
        false,
        time_zone,
    )?;

    let mut did_expand = false;
    let in_bounds = if sign == 1 {
        nudge_window.start_epoch_ns <= dest_epoch_ns && dest_epoch_ns <= nudge_window.end_epoch_ns
    } else {
        nudge_window.end_epoch_ns <= dest_epoch_ns && dest_epoch_ns <= nudge_window.start_epoch_ns
    };
    if !in_bounds {
        nudge_window = compute_nudge_window(
            sign,
            duration,
            origin_epoch_ns,
            iso_date,
            iso_time,
            increment,
            unit,
            true,
            time_zone,
        )?;
        did_expand = true;
    }

    if nudge_window.start_epoch_ns == nudge_window.end_epoch_ns {
        return Err(TemporalError::range(
            "cannot round relative to a time zone transition that skips an entire day",
        ));
    }

    let progress_num = dest_epoch_ns - nudge_window.start_epoch_ns;
    let progress_den = nudge_window.end_epoch_ns - nudge_window.start_epoch_ns;
    let total_num = i128::from(nudge_window.r1) * progress_den
        + progress_num * i128::from(increment) * i128::from(sign);
    let total = fraction_to_double(total_num, progress_den.abs())
        * if progress_den < 0 { -1.0 } else { 1.0 };
    let progress = progress_num / progress_den;

    let unsigned_mode = get_unsigned_rounding_mode(rounding_mode, sign < 0);
    let abs_r1 = i128::from(nudge_window.r1).abs();
    let abs_r2 = i128::from(nudge_window.r2).abs();
    let rounded_to_r2 = if progress == 1 && progress_num % progress_den == 0 {
        true
    } else {
        apply_unsigned_rounding_mode(
            total_num.abs(),
            progress_den.abs(),
            abs_r1,
            abs_r2,
            unsigned_mode,
        ) == abs_r2
    };

    did_expand |= rounded_to_r2;
    let result_date = if rounded_to_r2 {
        nudge_window.end_duration
    } else {
        nudge_window.start_duration
    };
    let nudged_epoch_ns = if rounded_to_r2 {
        nudge_window.end_epoch_ns
    } else {
        nudge_window.start_epoch_ns
    };

    Ok(Nudged {
        nudge_result: NudgeResult {
            duration: InternalDuration::combine(result_date, 0),
            nudged_epoch_ns,
            did_expand_calendar_unit: did_expand,
        },
        total,
    })
}

/// `NudgeToDayOrTime` (`DurationArithmetic.cpp:724-772`).
fn nudge_to_day_or_time(
    duration: InternalDuration,
    dest_epoch_ns: i128,
    largest_unit: TemporalUnit,
    increment: u64,
    smallest_unit: TemporalUnit,
    rounding_mode: RoundingMode,
) -> Result<NudgeResult, TemporalError> {
    let time_ns = add_24_hour_days_to_time_duration(duration.time, duration.date.days)?;
    let unit_len = smallest_unit
        .length_in_nanoseconds()
        .expect("nudge_to_day_or_time requires day or time unit");
    let step = unit_len
        .checked_mul(i128::from(increment))
        .ok_or_else(|| TemporalError::range("Rounded duration exceeds maximum time duration"))?;
    let rounded_time = round_number_to_increment_i128(time_ns, step, rounding_mode);
    if rounded_time.abs() > MAX_TIME_DURATION_NS {
        return Err(TemporalError::range(
            "Rounded duration exceeds maximum time duration",
        ));
    }
    let diff_time = rounded_time - time_ns;
    let whole_days = time_ns / NS_PER_DAY;
    let rounded_whole_days = rounded_time / NS_PER_DAY;
    let day_delta = rounded_whole_days - whole_days;
    let day_delta_sign = if day_delta < 0 {
        -1
    } else if day_delta > 0 {
        1
    } else {
        0
    };
    let time_sign = if time_ns < 0 {
        -1
    } else if time_ns > 0 {
        1
    } else {
        0
    };
    let did_expand_days = day_delta_sign != 0 && day_delta_sign == time_sign;
    let nudged_epoch_ns = diff_time + dest_epoch_ns;

    let (days, remainder) = if largest_unit <= TemporalUnit::Day {
        (
            rounded_whole_days as i64,
            rounded_time - rounded_whole_days * NS_PER_DAY,
        )
    } else {
        (0_i64, rounded_time)
    };
    let date_duration = adjust_date_duration_record(duration.date, days, None, None)?;
    Ok(NudgeResult {
        duration: InternalDuration::combine(date_duration, remainder),
        nudged_epoch_ns,
        did_expand_calendar_unit: did_expand_days,
    })
}

/// `BubbleRelativeDuration` (`DurationArithmetic.cpp:776-841`).
#[allow(clippy::too_many_arguments)]
fn bubble_relative_duration(
    sign: i32,
    mut duration: InternalDuration,
    nudged_epoch_ns: i128,
    iso_date: PlainDate,
    iso_time: PlainTime,
    largest_unit: TemporalUnit,
    smallest_unit: TemporalUnit,
    time_zone: Option<TimeZoneId>,
) -> Result<InternalDuration, TemporalError> {
    if smallest_unit == largest_unit {
        return Ok(duration);
    }
    let largest_idx = largest_unit as usize;
    let smallest_idx = smallest_unit as usize;
    let mut unit_idx = smallest_idx - 1;
    let sign64 = i64::from(sign);
    let mut done = false;

    while unit_idx >= largest_idx && !done {
        let unit = TemporalUnit::from_index(unit_idx);
        if unit != TemporalUnit::Week || largest_unit == TemporalUnit::Week {
            let end_duration = match unit {
                TemporalUnit::Year => Duration {
                    years: duration.date.years + sign64,
                    ..Duration::default()
                },
                TemporalUnit::Month => adjust_date_duration_record(
                    duration.date,
                    0,
                    Some(0),
                    Some(duration.date.months + sign64),
                )?,
                _ => adjust_date_duration_record(
                    duration.date,
                    0,
                    Some(duration.date.weeks + sign64),
                    None,
                )?,
            };
            let end = iso_date_add(iso_date, end_duration, Overflow::Constrain)?;
            let end_epoch_ns = epoch_ns_for_date_time(end, iso_time, time_zone)?;
            let beyond_end = nudged_epoch_ns - end_epoch_ns;
            let beyond_sign = if beyond_end < 0 {
                -1
            } else if beyond_end > 0 {
                1
            } else {
                0
            };
            if beyond_sign != -sign {
                duration = InternalDuration::combine(end_duration, 0);
            } else {
                done = true;
            }
        }
        if unit_idx == 0 {
            break;
        }
        unit_idx -= 1;
    }
    Ok(duration)
}

/// `NudgeToZonedTime` (`DurationArithmetic.cpp:659-720`).
#[allow(
    clippy::too_many_arguments,
    reason = "Direct port of TC39 NudgeToZonedTime"
)]
fn nudge_to_zoned_time(
    sign: i32,
    duration: InternalDuration,
    origin_epoch_ns: i128,
    iso_date: PlainDate,
    iso_time: PlainTime,
    increment: u64,
    unit: TemporalUnit,
    rounding_mode: RoundingMode,
    time_zone: TimeZoneId,
) -> Result<NudgeResult, TemporalError> {
    let start = iso_date_add(iso_date, duration.date, Overflow::Constrain)?;
    let start_epoch_ns = if duration.date.years == 0
        && duration.date.months == 0
        && duration.date.weeks == 0
        && duration.date.days == 0
    {
        origin_epoch_ns
    } else {
        epoch_ns_for_date_time(start, iso_time, Some(time_zone))?
    };
    let end_date = add_days_to_iso_date(start, i64::from(sign))
        .ok_or_else(|| TemporalError::range("date is outside the representable range"))?;
    let end_epoch_ns = epoch_ns_for_date_time(end_date, iso_time, Some(time_zone))?;
    let day_span = end_epoch_ns - start_epoch_ns;
    let mut rounded_time = round_time_duration(duration.time, increment, unit, rounding_mode)?;
    let beyond_day_span = rounded_time - day_span;
    let beyond_sign = if beyond_day_span < 0 {
        -1
    } else if beyond_day_span > 0 {
        1
    } else {
        0
    };
    let did_round_beyond_day = beyond_sign != -sign;
    let (day_delta, nudged_epoch_ns) = if did_round_beyond_day {
        rounded_time = round_time_duration(beyond_day_span, increment, unit, rounding_mode)?;
        (sign, end_epoch_ns + rounded_time)
    } else {
        (0, start_epoch_ns + rounded_time)
    };
    let date_duration = adjust_date_duration_record(
        duration.date,
        duration.date.days + i64::from(day_delta),
        None,
        None,
    )?;
    let result_duration = InternalDuration::combine(date_duration, rounded_time);
    Ok(NudgeResult {
        duration: result_duration,
        nudged_epoch_ns,
        did_expand_calendar_unit: did_round_beyond_day,
    })
}

/// `RoundRelativeDuration` (`DurationArithmetic.cpp:845-896`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn round_relative_duration(
    duration: InternalDuration,
    origin_epoch_ns: i128,
    dest_epoch_ns: i128,
    iso_date: PlainDate,
    iso_time: PlainTime,
    largest_unit: TemporalUnit,
    increment: u64,
    smallest_unit: TemporalUnit,
    rounding_mode: RoundingMode,
    time_zone: Option<TimeZoneId>,
) -> Result<InternalDuration, TemporalError> {
    let irregular = smallest_unit.is_calendar_unit()
        || (time_zone.is_some() && smallest_unit == TemporalUnit::Day);
    let sign = if duration.sign() < 0 { -1 } else { 1 };

    let nudge_result = if irregular {
        nudge_to_calendar_unit(
            sign,
            duration,
            origin_epoch_ns,
            dest_epoch_ns,
            iso_date,
            iso_time,
            increment,
            smallest_unit,
            rounding_mode,
            time_zone,
        )?
        .nudge_result
    } else if let Some(tz) = time_zone {
        nudge_to_zoned_time(
            sign,
            duration,
            origin_epoch_ns,
            iso_date,
            iso_time,
            increment,
            smallest_unit,
            rounding_mode,
            tz,
        )?
    } else {
        nudge_to_day_or_time(
            duration,
            dest_epoch_ns,
            largest_unit,
            increment,
            smallest_unit,
            rounding_mode,
        )?
    };

    let mut result = nudge_result.duration;
    if nudge_result.did_expand_calendar_unit && smallest_unit != TemporalUnit::Week {
        let start_unit = TemporalUnit::larger(smallest_unit, TemporalUnit::Day);
        result = bubble_relative_duration(
            sign,
            result,
            nudge_result.nudged_epoch_ns,
            iso_date,
            iso_time,
            largest_unit,
            start_unit,
            time_zone,
        )?;
    }
    Ok(result)
}

/// `DifferencePlainDateTimeWithRounding` (`PlainDateTimeCore.cpp:51-110`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn difference_plain_date_time_with_rounding(
    d1: PlainDate,
    t1: PlainTime,
    d2: PlainDate,
    t2: PlainTime,
    largest_unit: TemporalUnit,
    smallest_unit: TemporalUnit,
    rounding_mode: RoundingMode,
    increment: u64,
) -> Result<InternalDuration, TemporalError> {
    if d1 == d2 && t1 == t2 {
        return Ok(InternalDuration::default());
    }
    if !is_iso_date_time_within_limits(d1.year, d1.month, d1.day, t1)
        || !is_iso_date_time_within_limits(d2.year, d2.month, d2.day, t2)
    {
        return Err(TemporalError::range(
            "date-time is outside the representable range for Temporal",
        ));
    }

    let diff = diff_iso_date_time(d1, t1, d2, t2, largest_unit);
    if smallest_unit == TemporalUnit::Nanosecond && increment == 1 {
        return Ok(diff);
    }

    let origin_ns = get_utc_epoch_nanoseconds(d1, t1);
    let dest_ns = get_utc_epoch_nanoseconds(d2, t2);
    round_relative_duration(
        diff,
        origin_ns,
        dest_ns,
        d1,
        t1,
        largest_unit,
        increment,
        smallest_unit,
        rounding_mode,
        None,
    )
}

fn compute_plain_relative_target(
    plain_date: PlainDate,
    internal: InternalDuration,
) -> Result<(PlainDate, PlainTime), TemporalError> {
    let intermediate = iso_date_add(plain_date, internal.date, Overflow::Constrain)?;
    let (overflow_days, subday_ns) = split_time_duration(internal.time);
    let day_dur = Duration {
        days: overflow_days,
        ..Duration::default()
    };
    let target_date = iso_date_add(intermediate, day_dur, Overflow::Constrain)?;
    Ok((target_date, PlainTime::from_subday_ns(subday_ns)))
}

fn difference_plain_date_time_with_total(
    plain_date: PlainDate,
    target_date: PlainDate,
    target_time: PlainTime,
    unit: TemporalUnit,
) -> Result<f64, TemporalError> {
    let origin_ns = get_utc_epoch_nanoseconds(plain_date, PlainTime::MIDNIGHT);
    let dest_ns = get_utc_epoch_nanoseconds(target_date, target_time);
    if origin_ns == dest_ns {
        return Ok(0.0);
    }
    if !is_iso_date_time_within_limits(
        plain_date.year,
        plain_date.month,
        plain_date.day,
        PlainTime::MIDNIGHT,
    ) || !is_iso_date_time_within_limits(
        target_date.year,
        target_date.month,
        target_date.day,
        target_time,
    ) {
        return Err(TemporalError::range(
            "date time is out of range of ECMAScript representation",
        ));
    }
    if unit >= TemporalUnit::Day {
        return Ok(total_time_duration(dest_ns - origin_ns, unit));
    }
    let diff = diff_iso_date_time(
        plain_date,
        PlainTime::MIDNIGHT,
        target_date,
        target_time,
        unit,
    );
    let sign = if dest_ns > origin_ns { 1 } else { -1 };
    let nudged = nudge_to_calendar_unit(
        sign,
        diff,
        origin_ns,
        dest_ns,
        plain_date,
        PlainTime::MIDNIGHT,
        1,
        unit,
        RoundingMode::Trunc,
        None,
    )?;
    Ok(nudged.total)
}

impl Duration {
    /// `DurationSign` (`-1`, `0`, or `1`).
    pub(crate) const fn sign(self) -> i32 {
        if self.years != 0 {
            return if self.years > 0 { 1 } else { -1 };
        }
        if self.months != 0 {
            return if self.months > 0 { 1 } else { -1 };
        }
        if self.weeks != 0 {
            return if self.weeks > 0 { 1 } else { -1 };
        }
        if self.days != 0 {
            return if self.days > 0 { 1 } else { -1 };
        }
        if self.hours != 0 {
            return if self.hours > 0 { 1 } else { -1 };
        }
        if self.minutes != 0 {
            return if self.minutes > 0 { 1 } else { -1 };
        }
        if self.seconds != 0 {
            return if self.seconds > 0 { 1 } else { -1 };
        }
        if self.milliseconds != 0 {
            return if self.milliseconds > 0 { 1 } else { -1 };
        }
        if self.microseconds != 0 {
            return if self.microseconds > 0 { 1 } else { -1 };
        }
        if self.nanoseconds != 0 {
            return if self.nanoseconds > 0 { 1 } else { -1 };
        }
        0
    }

    pub(crate) const fn is_blank(self) -> bool {
        self.sign() == 0
    }

    pub(crate) const fn abs(self) -> Self {
        Self {
            years: self.years.abs(),
            months: self.months.abs(),
            weeks: self.weeks.abs(),
            days: self.days.abs(),
            hours: self.hours.abs(),
            minutes: self.minutes.abs(),
            seconds: self.seconds.abs(),
            milliseconds: self.milliseconds.abs(),
            microseconds: self.microseconds.abs(),
            nanoseconds: self.nanoseconds.abs(),
        }
    }

    /// `DefaultTemporalLargestUnit(duration)`.
    pub(crate) const fn largest_unit(self) -> TemporalUnit {
        if self.years != 0 {
            TemporalUnit::Year
        } else if self.months != 0 {
            TemporalUnit::Month
        } else if self.weeks != 0 {
            TemporalUnit::Week
        } else if self.days != 0 {
            TemporalUnit::Day
        } else if self.hours != 0 {
            TemporalUnit::Hour
        } else if self.minutes != 0 {
            TemporalUnit::Minute
        } else if self.seconds != 0 {
            TemporalUnit::Second
        } else if self.milliseconds != 0 {
            TemporalUnit::Millisecond
        } else if self.microseconds != 0 {
            TemporalUnit::Microsecond
        } else {
            TemporalUnit::Nanosecond
        }
    }

    /// Total nanoseconds of `hours..nanoseconds` for an already validated `Duration`.
    pub(crate) const fn time_components_ns(self) -> i128 {
        (self.hours as i128) * NS_PER_HOUR
            + (self.minutes as i128) * NS_PER_MINUTE
            + (self.seconds as i128) * NS_PER_SECOND
            + (self.milliseconds as i128) * NS_PER_MILLISECOND
            + self.microseconds * NS_PER_MICROSECOND
            + self.nanoseconds
    }

    /// `ToInternalDurationRecord(duration)`.
    pub(crate) const fn to_internal_record(self) -> InternalDuration {
        let date = Duration {
            years: self.years,
            months: self.months,
            weeks: self.weeks,
            days: self.days,
            hours: 0,
            minutes: 0,
            seconds: 0,
            milliseconds: 0,
            microseconds: 0,
            nanoseconds: 0,
        };
        InternalDuration::combine(date, self.time_components_ns())
    }

    /// `ToInternalDurationRecordWith24HourDays(duration)`.
    pub(crate) fn to_internal_record_with_24_hour_days(
        self,
    ) -> Result<InternalDuration, TemporalError> {
        let time = add_24_hour_days_to_time_duration(self.time_components_ns(), self.days)?;
        let date = Duration {
            years: self.years,
            months: self.months,
            weeks: self.weeks,
            days: 0,
            ..Duration::default()
        };
        Ok(InternalDuration::combine(date, time))
    }

    /// `Temporal.Duration.prototype.with`.
    pub(crate) fn with_partial(self, partial: PartialDuration) -> Result<Self, TemporalError> {
        let merged = Self {
            years: partial.years.unwrap_or(self.years),
            months: partial.months.unwrap_or(self.months),
            weeks: partial.weeks.unwrap_or(self.weeks),
            days: partial.days.unwrap_or(self.days),
            hours: partial.hours.unwrap_or(self.hours),
            minutes: partial.minutes.unwrap_or(self.minutes),
            seconds: partial.seconds.unwrap_or(self.seconds),
            milliseconds: partial.milliseconds.unwrap_or(self.milliseconds),
            microseconds: partial.microseconds.unwrap_or(self.microseconds),
            nanoseconds: partial.nanoseconds.unwrap_or(self.nanoseconds),
        };
        if !is_valid_duration(merged) {
            return Err(TemporalError::range(
                "Temporal.Duration properties must be finite and of consistent sign",
            ));
        }
        Ok(merged)
    }

    /// `AddDurations(add/subtract, self, other)`.
    pub(crate) fn add_duration(self, other: Self, subtract: bool) -> Result<Self, TemporalError> {
        let other = if subtract { other.negated() } else { other };
        let largest_unit = TemporalUnit::larger(self.largest_unit(), other.largest_unit());
        if largest_unit.is_calendar_unit() {
            return Err(TemporalError::range(
                "Cannot add or subtract durations with calendar units (years, months, or weeks)",
            ));
        }
        let d1 = self.to_internal_record_with_24_hour_days()?;
        let d2 = other.to_internal_record_with_24_hour_days()?;
        let sum = d1.time.checked_add(d2.time).ok_or_else(|| {
            TemporalError::range("Sum of durations exceeds maximum time duration")
        })?;
        if sum.abs() > MAX_TIME_DURATION_NS {
            return Err(TemporalError::range(
                "Sum of durations exceeds maximum time duration",
            ));
        }
        temporal_duration_from_internal(InternalDuration::from_time(sum), largest_unit)
    }

    /// `Temporal.Duration.compare(one, two, options)`.
    pub(crate) fn compare(
        one: Self,
        two: Self,
        relative_to: Option<RelativeTo>,
    ) -> Result<i32, TemporalError> {
        if one == two {
            return Ok(0);
        }
        let has_date1 = one.years != 0 || one.months != 0 || one.weeks != 0 || one.days != 0;
        let has_date2 = two.years != 0 || two.months != 0 || two.weeks != 0 || two.days != 0;
        if let Some(RelativeTo::Zoned(zdt)) = relative_to
            && (has_date1 || has_date2)
        {
            let end1 = add_zoned_date_time(zdt, one)?;
            let end2 = add_zoned_date_time(zdt, two)?;
            return Ok(end1.compare(end2));
        }

        let has_cal = one.years != 0
            || two.years != 0
            || one.months != 0
            || two.months != 0
            || one.weeks != 0
            || two.weeks != 0;
        if !has_cal {
            let t1 = add_24_hour_days_to_time_duration(one.time_components_ns(), one.days)?;
            let t2 = add_24_hour_days_to_time_duration(two.time_components_ns(), two.days)?;
            return Ok(if t1 > t2 {
                1
            } else if t1 < t2 {
                -1
            } else {
                0
            });
        }

        let Some(RelativeTo::Plain(plain_date)) = relative_to else {
            return Err(TemporalError::range(
                "Cannot compare a duration of years, months, or weeks without a relativeTo option",
            ));
        };

        let date_dur1 = Duration {
            years: one.years,
            months: one.months,
            weeks: one.weeks,
            days: one.days,
            ..Duration::default()
        };
        let end1 = iso_date_add(plain_date, date_dur1, Overflow::Constrain)?;
        let diff1 = diff_iso_date(plain_date, end1, TemporalUnit::Day);
        let t1 = add_24_hour_days_to_time_duration(one.time_components_ns(), diff1.days)?;

        let date_dur2 = Duration {
            years: two.years,
            months: two.months,
            weeks: two.weeks,
            days: two.days,
            ..Duration::default()
        };
        let end2 = iso_date_add(plain_date, date_dur2, Overflow::Constrain)?;
        let diff2 = diff_iso_date(plain_date, end2, TemporalUnit::Day);
        let t2 = add_24_hour_days_to_time_duration(two.time_components_ns(), diff2.days)?;

        Ok(if t1 > t2 {
            1
        } else if t1 < t2 {
            -1
        } else {
            0
        })
    }

    /// `Temporal.Duration.prototype.round(roundTo)`.
    pub(crate) fn round(self, opts: DurationRoundOptions) -> Result<Self, TemporalError> {
        let smallest_unit_present = opts.smallest_unit.is_some();
        let smallest_unit = opts.smallest_unit.unwrap_or(TemporalUnit::Nanosecond);
        let existing_largest = self.largest_unit();
        let default_largest = TemporalUnit::larger(existing_largest, smallest_unit);

        let largest_unit_present = opts.largest_unit.is_some() || opts.largest_unit_auto;
        let largest_unit = opts.largest_unit.unwrap_or(default_largest);

        if !smallest_unit_present && !largest_unit_present {
            return Err(TemporalError::range(
                "Cannot round without a smallestUnit or largestUnit option",
            ));
        }
        if smallest_unit < largest_unit {
            return Err(TemporalError::range(
                "smallestUnit must be smaller than largestUnit",
            ));
        }

        if let Some(max) = smallest_unit.maximum_duration_rounding_increment() {
            validate_rounding_increment(opts.rounding_increment, Some(max), false)?;
        }
        if opts.rounding_increment > 1
            && largest_unit != smallest_unit
            && smallest_unit <= TemporalUnit::Day
        {
            return Err(TemporalError::range(
                "Incompatible rounding increment and largest/smallest units",
            ));
        }

        if let Some(RelativeTo::Zoned(zdt)) = opts.relative_to {
            let end_exact = add_zoned_date_time(zdt, self)?;
            if largest_unit > TemporalUnit::Day {
                let diff_ns = end_exact.0 - zdt.exact.0;
                let rounded_ns = round_time_duration(
                    diff_ns,
                    opts.rounding_increment,
                    smallest_unit,
                    opts.rounding_mode,
                )?;
                return temporal_duration_from_internal(
                    InternalDuration::from_time(rounded_ns),
                    largest_unit,
                );
            }
            let diff = difference_zoned_date_time(
                zdt.exact,
                end_exact,
                zdt.time_zone,
                zdt.calendar,
                largest_unit,
            )?;
            let rounded =
                if smallest_unit == TemporalUnit::Nanosecond && opts.rounding_increment == 1 {
                    diff
                } else {
                    let start = get_iso_date_time_for(zdt.time_zone, zdt.exact, zdt.calendar)?;
                    round_relative_duration(
                        diff,
                        zdt.exact.0,
                        end_exact.0,
                        start.date,
                        start.time,
                        largest_unit,
                        opts.rounding_increment,
                        smallest_unit,
                        opts.rounding_mode,
                        Some(zdt.time_zone),
                    )?
                };
            let effective_largest = if largest_unit <= TemporalUnit::Day {
                TemporalUnit::Hour
            } else {
                largest_unit
            };
            return temporal_duration_from_internal(rounded, effective_largest);
        }

        if let Some(RelativeTo::Plain(plain_date)) = opts.relative_to {
            let internal = self.to_internal_record_with_24_hour_days()?;
            let (target_date, target_time) = compute_plain_relative_target(plain_date, internal)?;
            let rounded = difference_plain_date_time_with_rounding(
                plain_date,
                PlainTime::MIDNIGHT,
                target_date,
                target_time,
                largest_unit,
                smallest_unit,
                opts.rounding_mode,
                opts.rounding_increment,
            )?;
            return temporal_duration_from_internal(rounded, largest_unit);
        }

        // No relativeTo.
        if self.years != 0 || self.months != 0 || self.weeks != 0 || largest_unit.is_calendar_unit()
        {
            return Err(TemporalError::range(
                "Cannot round a duration of years, months, or weeks without a relativeTo option",
            ));
        }

        let internal = self.to_internal_record_with_24_hour_days()?;
        let rounded_internal = if smallest_unit == TemporalUnit::Day {
            let step = NS_PER_DAY
                .checked_mul(i128::from(opts.rounding_increment))
                .ok_or_else(|| {
                    TemporalError::range("Rounded duration exceeds maximum time duration")
                })?;
            let rounded_ns =
                round_number_to_increment_i128(internal.time, step, opts.rounding_mode);
            let rounded_days = (rounded_ns / NS_PER_DAY) as i64;
            InternalDuration::combine(
                Duration {
                    days: rounded_days,
                    ..Duration::default()
                },
                0,
            )
        } else {
            let rounded_time = round_time_duration(
                internal.time,
                opts.rounding_increment,
                smallest_unit,
                opts.rounding_mode,
            )?;
            InternalDuration::from_time(rounded_time)
        };
        temporal_duration_from_internal(rounded_internal, largest_unit)
    }

    /// `Temporal.Duration.prototype.total(totalOf)`.
    pub(crate) fn total(
        self,
        unit: TemporalUnit,
        relative_to: Option<RelativeTo>,
    ) -> Result<f64, TemporalError> {
        let Some(rel) = relative_to else {
            if unit.is_calendar_unit() || self.years != 0 || self.months != 0 || self.weeks != 0 {
                return Err(TemporalError::range(
                    "Cannot total a duration of years, months, or weeks without a relativeTo option",
                ));
            }
            let internal = self.to_internal_record_with_24_hour_days()?;
            return Ok(total_time_duration(internal.time, unit));
        };

        match rel {
            RelativeTo::Plain(plain_date) => {
                let internal = self.to_internal_record_with_24_hour_days()?;
                let (target_date, target_time) =
                    compute_plain_relative_target(plain_date, internal)?;
                difference_plain_date_time_with_total(plain_date, target_date, target_time, unit)
            }
            RelativeTo::Zoned(zdt) => {
                let end_exact = add_zoned_date_time(zdt, self)?;
                if unit > TemporalUnit::Day {
                    return Ok(total_time_duration(end_exact.0 - zdt.exact.0, unit));
                }
                let diff = difference_zoned_date_time(
                    zdt.exact,
                    end_exact,
                    zdt.time_zone,
                    zdt.calendar,
                    unit,
                )?;
                let start = get_iso_date_time_for(zdt.time_zone, zdt.exact, zdt.calendar)?;
                let sign = if end_exact.0 > zdt.exact.0 {
                    1
                } else if end_exact.0 < zdt.exact.0 {
                    -1
                } else {
                    1
                };
                let nudged = nudge_to_calendar_unit(
                    sign,
                    diff,
                    zdt.exact.0,
                    end_exact.0,
                    start.date,
                    start.time,
                    1,
                    unit,
                    RoundingMode::Trunc,
                    Some(zdt.time_zone),
                )?;
                Ok(nudged.total)
            }
        }
    }

    /// Formats a `Duration` with a given precision (`TemporalDurationToString`).
    pub(crate) fn format_direct(self, precision: Precision) -> String {
        let mut out = String::new();
        let sign = self.sign();
        if sign < 0 {
            out.push('-');
        }
        out.push('P');
        if self.years != 0 {
            out.push_str(&self.years.unsigned_abs().to_string());
            out.push('Y');
        }
        if self.months != 0 {
            out.push_str(&self.months.unsigned_abs().to_string());
            out.push('M');
        }
        if self.weeks != 0 {
            out.push_str(&self.weeks.unsigned_abs().to_string());
            out.push('W');
        }
        if self.days != 0 {
            out.push_str(&self.days.unsigned_abs().to_string());
            out.push('D');
        }

        let seconds_ns = i128::from(self.seconds) * NS_PER_SECOND
            + i128::from(self.milliseconds) * NS_PER_MILLISECOND
            + self.microseconds * NS_PER_MICROSECOND
            + self.nanoseconds;

        if self.hours == 0
            && self.minutes == 0
            && seconds_ns == 0
            && sign != 0
            && precision == Precision::Auto
        {
            return out;
        }

        out.push('T');
        if self.hours != 0 {
            out.push_str(&self.hours.unsigned_abs().to_string());
            out.push('H');
        }
        if self.minutes != 0 {
            out.push_str(&self.minutes.unsigned_abs().to_string());
            out.push('M');
        }

        let zero_minutes_and_higher = self.largest_unit() >= TemporalUnit::Second;
        if seconds_ns != 0 || zero_minutes_and_higher || precision != Precision::Auto {
            let secs = (seconds_ns / NS_PER_SECOND).unsigned_abs();
            let sub = (seconds_ns % NS_PER_SECOND).unsigned_abs() as u32;
            out.push_str(&secs.to_string());
            match precision {
                Precision::Auto => {
                    if sub != 0 {
                        let padded = format!("{sub:09}");
                        let trimmed = padded.trim_end_matches('0');
                        out.push('.');
                        out.push_str(trimmed);
                    }
                }
                Precision::Fixed(digits) if digits > 0 => {
                    let padded = format!("{sub:09}");
                    out.push('.');
                    out.push_str(&padded[..usize::from(digits)]);
                }
                Precision::Fixed(_) | Precision::Minute => {}
            }
            out.push('S');
        }
        out
    }

    /// `Temporal.Duration.prototype.toString(options)`.
    pub(crate) fn to_string_with_options(
        self,
        precision: Precision,
        increment: u64,
        unit: TemporalUnit,
        mode: RoundingMode,
    ) -> Result<String, TemporalError> {
        if precision == Precision::Auto {
            return Ok(self.format_direct(Precision::Auto));
        }
        let largest_unit = self.largest_unit();
        let internal = self.to_internal_record();
        let rounded_time = round_time_duration(internal.time, increment, unit, mode)?;
        let combined = InternalDuration::combine(internal.date, rounded_time);
        let rounded_largest = TemporalUnit::larger(largest_unit, TemporalUnit::Second);
        let rounded_dur = temporal_duration_from_internal(combined, rounded_largest)?;
        Ok(rounded_dur.format_direct(precision))
    }
}
