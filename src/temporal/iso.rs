// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! ISO 8601 date validation, arithmetic, calendar field resolution, and formatting.
//!
//! Reuses Gregorian calendar primitives from [`crate::calendar`].

use super::{
    CalendarFields, CalendarId, Duration, InternalDuration, Overflow, ParsedMonthCode, PlainDate,
    PlainTime, ShowCalendarName, TemporalError, TemporalUnit,
};
use crate::calendar;

/// Minimum ISO year representable in Temporal (`-271821-04-19`).
pub(crate) const MIN_YEAR: i32 = -271_821;
/// Maximum ISO year representable in Temporal (`+275760-09-13`).
pub(crate) const MAX_YEAR: i32 = 275_760;

pub(super) const SAFE_YEARS: std::ops::RangeInclusive<i64> = -300_000..=300_000;

pub(crate) const NS_PER_MICROSECOND: i128 = 1_000;
pub(crate) const NS_PER_MILLISECOND: i128 = 1_000_000;
pub(crate) const NS_PER_SECOND: i128 = 1_000_000_000;
pub(crate) const NS_PER_MINUTE: i128 = 60 * NS_PER_SECOND;
pub(crate) const NS_PER_HOUR: i128 = 60 * NS_PER_MINUTE;
pub(crate) const NS_PER_DAY: i128 = 24 * NS_PER_HOUR;

/// `ExactTime::maxValue` (`10^8` days in nanoseconds).
const MAX_EXACT_TIME_NS: i128 = 8_640_000_000_000_i128 * NS_PER_SECOND;
const MIN_EXACT_TIME_NS: i128 = -MAX_EXACT_TIME_NS;

/// `InternalDuration::maxTimeDuration` (`2^53 * 10^9 - 1`).
pub(crate) const MAX_TIME_DURATION_NS: i128 = 9_007_199_254_740_992_i128 * NS_PER_SECOND - 1;
/// `durationNanosecondsLimit` (`2^53 * 10^9`).
const DURATION_NANOSECONDS_LIMIT: i128 = 9_007_199_254_740_992_i128 * NS_PER_SECOND;

/// Maximum valid epoch day magnitude with one day of slack for `ISODateWithinLimits`.
const MAX_EPOCH_DAYS: i64 = 100_000_001;

const DAYS_IN_MONTHS: [[u8; 12]; 2] = [
    [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
    [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31],
];

/// `ISO8601::isYearWithinLimits(int32_t)`.
pub(crate) const fn is_year_within_limits(year: i32) -> bool {
    year >= MIN_YEAR && year <= MAX_YEAR
}

/// `ISO8601::isYearWithinLimits(int64_t)`.
pub(crate) const fn is_year_within_limits_i64(year: i64) -> bool {
    year >= (MIN_YEAR as i64) && year <= (MAX_YEAR as i64)
}

/// `ISO8601::daysInMonth(year, month)` for 1-based `month` in `1..=12`.
pub(crate) const fn days_in_month(year: i32, month: u8) -> u8 {
    DAYS_IN_MONTHS[calendar::is_leap_year(year) as usize][(month - 1) as usize]
}

/// `ISODateTimeWithinLimits(year, month, day, hour, minute, second, ms, us, ns)`.
pub(crate) fn is_iso_date_time_within_limits(
    year: i32,
    month: u8,
    day: u8,
    time: PlainTime,
) -> bool {
    if !is_year_within_limits(year) {
        return false;
    }
    if year > MIN_YEAR && year < MAX_YEAR {
        return true;
    }
    let date_days = calendar::date_to_days_from_1970(year, i32::from(month) - 1, i32::from(day));
    let ns = (date_days as i128) * NS_PER_DAY + time.total_nanoseconds();
    ns > (MIN_EXACT_TIME_NS - NS_PER_DAY) && ns < (MAX_EXACT_TIME_NS + NS_PER_DAY)
}

/// `ISODateWithinLimits(year, month, day)` via `isDateTimeWithinLimits(..., 12, 0, 0, 0, 0, 0)`.
///
/// Matches WebKit's `ISO8601::isDateTimeWithinLimits`: valid dates span
/// `-271821-04-19` through `+275760-09-13` inclusive.
pub(crate) fn is_iso_date_within_limits(year: i32, month: u8, day: u8) -> bool {
    is_iso_date_time_within_limits(
        year,
        month,
        day,
        PlainTime::new_unchecked(12, 0, 0, 0, 0, 0),
    )
}

/// `GetUTCEpochNanoseconds(isoDateTime)` (`DurationArithmetic.cpp:313-322`).
pub(crate) fn get_utc_epoch_nanoseconds(date: PlainDate, time: PlainTime) -> i128 {
    let days =
        calendar::date_to_days_from_1970(date.year, i32::from(date.month) - 1, i32::from(date.day));
    (days as i128) * NS_PER_DAY + time.total_nanoseconds()
}

/// `RegulateTime(hour, minute, second, millisecond, microsecond, nanosecond, overflow)`.
pub(crate) fn regulate_iso_time(
    hour: i64,
    minute: i64,
    second: i64,
    millisecond: i64,
    microsecond: i64,
    nanosecond: i64,
    overflow: Overflow,
) -> Result<PlainTime, TemporalError> {
    match overflow {
        Overflow::Constrain => Ok(PlainTime::new_unchecked(
            hour.clamp(0, 23) as u8,
            minute.clamp(0, 59) as u8,
            second.clamp(0, 59) as u8,
            millisecond.clamp(0, 999) as u16,
            microsecond.clamp(0, 999) as u16,
            nanosecond.clamp(0, 999) as u16,
        )),
        Overflow::Reject => {
            if !(0..=23).contains(&hour)
                || !(0..=59).contains(&minute)
                || !(0..=59).contains(&second)
                || !(0..=999).contains(&millisecond)
                || !(0..=999).contains(&microsecond)
                || !(0..=999).contains(&nanosecond)
            {
                return Err(TemporalError::range(
                    "time is out of range for Temporal.PlainTime",
                ));
            }
            Ok(PlainTime::new_unchecked(
                hour as u8,
                minute as u8,
                second as u8,
                millisecond as u16,
                microsecond as u16,
                nanosecond as u16,
            ))
        }
    }
}

/// Validates constructor components (`year`, `month`, `day`) and range limits.
pub(crate) fn validate_and_create_plain_date(
    year: f64,
    month: f64,
    day: f64,
    calendar_id: CalendarId,
) -> Result<PlainDate, TemporalError> {
    if !(year >= f64::from(MIN_YEAR) && year <= f64::from(MAX_YEAR)) {
        return Err(TemporalError::range("year is out of range"));
    }
    let year = year as i32;
    if !(1.0..=12.0).contains(&month) {
        return Err(TemporalError::range("month is out of range"));
    }
    let month = month as u8;
    let max_day = f64::from(days_in_month(year, month));
    if !(1.0..=max_day).contains(&day) {
        return Err(TemporalError::range("day is out of range"));
    }
    let day = day as u8;
    if !is_iso_date_within_limits(year, month, day) {
        return Err(TemporalError::range(
            "date time is out of range of ECMAScript representation",
        ));
    }
    Ok(PlainDate::new_unchecked(year, month, day, calendar_id))
}

/// `BalanceISOYearMonth(year, month)` returning `(balanced_year, 1..=12)`.
pub(crate) const fn balance_iso_year_month(year: i64, month: i64) -> (i64, u8) {
    let m0 = month - 1;
    let year_add = m0.div_euclid(12);
    let new_m0 = m0.rem_euclid(12);
    (year + year_add, (new_m0 + 1) as u8)
}

/// `RegulateISODate(year, month, day, overflow)`.
pub(crate) fn regulate_iso_date(
    year: i32,
    month: i64,
    day: i64,
    overflow: Overflow,
    calendar_id: CalendarId,
) -> Result<PlainDate, TemporalError> {
    let (month, day) = match overflow {
        Overflow::Constrain => {
            let clamped_month = month.clamp(1, 12) as u8;
            let max_day = i64::from(days_in_month(year, clamped_month));
            let clamped_day = day.clamp(1, max_day) as u8;
            (clamped_month, clamped_day)
        }
        Overflow::Reject => {
            if !(1..=12).contains(&month) {
                return Err(TemporalError::range(
                    "date time is out of range of ECMAScript representation",
                ));
            }
            let month_u8 = month as u8;
            let max_day = i64::from(days_in_month(year, month_u8));
            if !(1..=max_day).contains(&day) {
                return Err(TemporalError::range(
                    "date time is out of range of ECMAScript representation",
                ));
            }
            (month_u8, day as u8)
        }
    };
    Ok(PlainDate::new_unchecked(year, month, day, calendar_id))
}

/// `AddDaysToISODate(date, days)`, returning `None` if outside representable limits.
pub(crate) fn add_days_to_iso_date(date: PlainDate, days: i64) -> Option<PlainDate> {
    if !is_year_within_limits(date.year) {
        return None;
    }
    let new_day = i64::from(date.day).checked_add(days)?;
    if new_day >= 1 && new_day <= i64::from(days_in_month(date.year, date.month)) {
        return Some(PlainDate::new_unchecked(
            date.year,
            date.month,
            new_day as u8,
            date.calendar,
        ));
    }

    let base_days = i64::from(calendar::days_from_year_month(
        date.year,
        i32::from(date.month) - 1,
    )) + (i64::from(date.day) - 1);
    let target_days = base_days.checked_add(days)?;
    if target_days.abs() > MAX_EPOCH_DAYS {
        return None;
    }
    let (y, m0, d) = calendar::year_month_day_from_days(target_days as i32);
    if !is_year_within_limits(y) {
        return None;
    }
    Some(PlainDate::new_unchecked(
        y,
        (m0 + 1) as u8,
        d as u8,
        date.calendar,
    ))
}

/// `AddISODate` (`TemporalCore::isoDateAdd`).
pub(crate) fn iso_date_add(
    date: PlainDate,
    duration: Duration,
    overflow: Overflow,
) -> Result<PlainDate, TemporalError> {
    let intermediate =
        if date.calendar_arithmetic() && (duration.years != 0 || duration.months != 0) {
            date.add_year_month(duration, overflow)?
        } else {
            let years = i64::from(date.year)
                .checked_add(duration.years)
                .ok_or_else(|| {
                    TemporalError::range("date time is out of range of ECMAScript representation")
                })?;
            let months = i64::from(date.month)
                .checked_add(duration.months)
                .ok_or_else(|| {
                    TemporalError::range("date time is out of range of ECMAScript representation")
                })?;
            let (bal_year, bal_month) = balance_iso_year_month(years, months);
            if !is_year_within_limits_i64(bal_year) {
                return Err(TemporalError::range(
                    "date time is out of range of ECMAScript representation",
                ));
            }
            regulate_iso_date(
                bal_year as i32,
                i64::from(bal_month),
                i64::from(date.day),
                overflow,
                date.calendar,
            )?
        };
    let days = duration
        .weeks
        .checked_mul(7)
        .and_then(|w| w.checked_add(duration.days))
        .ok_or_else(|| {
            TemporalError::range("date time is out of range of ECMAScript representation")
        })?;
    let result = add_days_to_iso_date(intermediate, days).ok_or_else(|| {
        TemporalError::range("date time is out of range of ECMAScript representation")
    })?;
    if !is_iso_date_within_limits(result.year, result.month, result.day) {
        return Err(TemporalError::range(
            "date time is out of range of ECMAScript representation",
        ));
    }
    Ok(result)
}

/// `CompareISODate(d1, d2)` -> `-1`, `0`, or `1`.
pub(crate) const fn iso_date_compare(d1: PlainDate, d2: PlainDate) -> i32 {
    if d1.year != d2.year {
        return if d1.year > d2.year { 1 } else { -1 };
    }
    if d1.month != d2.month {
        return if d1.month > d2.month { 1 } else { -1 };
    }
    if d1.day != d2.day {
        return if d1.day > d2.day { 1 } else { -1 };
    }
    0
}

fn iso_date_surpasses(sign: i32, y1: i64, m1: u8, d1: u8, two: PlainDate) -> bool {
    let sign = i64::from(sign);
    if y1 != i64::from(two.year) {
        return sign * (y1 - i64::from(two.year)) > 0;
    }
    if m1 != two.month {
        return sign * (i64::from(m1) - i64::from(two.month)) > 0;
    }
    if d1 != two.day {
        return sign * (i64::from(d1) - i64::from(two.day)) > 0;
    }
    false
}

/// `DiffISODate` (`ISOArithmetic.cpp:200-271`) — `CalendarDateUntil` for ISO 8601.
pub(crate) fn diff_iso_date(
    one: PlainDate,
    two: PlainDate,
    largest_unit: TemporalUnit,
) -> Duration {
    let sign = -iso_date_compare(one, two);
    if sign == 0 {
        return Duration::default();
    }
    let sign64 = i64::from(sign);
    let mut years: i64 = 0;
    let mut months: i64 = 0;

    if matches!(largest_unit, TemporalUnit::Year | TemporalUnit::Month) {
        if one.calendar_arithmetic() && two.calendar_arithmetic() {
            return one.calendar_until(two, largest_unit, sign);
        }
        let mut candidate_years = i64::from(two.year) - i64::from(one.year);
        if candidate_years != 0 {
            candidate_years -= sign64;
        }
        while !iso_date_surpasses(
            sign,
            i64::from(one.year) + candidate_years,
            one.month,
            one.day,
            two,
        ) {
            years = candidate_years;
            candidate_years += sign64;
        }

        let mut candidate_months = sign64;
        let (mut int_year, mut int_month) = balance_iso_year_month(
            i64::from(one.year) + years,
            i64::from(one.month) + candidate_months,
        );
        while !iso_date_surpasses(sign, int_year, int_month, one.day, two) {
            months = candidate_months;
            candidate_months += sign64;
            let next = balance_iso_year_month(int_year, i64::from(int_month) + sign64);
            int_year = next.0;
            int_month = next.1;
        }

        if largest_unit == TemporalUnit::Month {
            months += years * 12;
            years = 0;
        }
    }

    let (int_year, int_month) =
        balance_iso_year_month(i64::from(one.year) + years, i64::from(one.month) + months);
    let constrained = regulate_iso_date(
        int_year as i32,
        i64::from(int_month),
        i64::from(one.day),
        Overflow::Constrain,
        one.calendar,
    )
    .expect("constrain cannot fail");

    let mut weeks: i64 = 0;
    let two_days =
        calendar::date_to_days_from_1970(two.year, i32::from(two.month) - 1, i32::from(two.day))
            as i64;
    let constrained_days = calendar::date_to_days_from_1970(
        constrained.year,
        i32::from(constrained.month) - 1,
        i32::from(constrained.day),
    ) as i64;
    let mut days = two_days - constrained_days;

    if largest_unit == TemporalUnit::Week {
        weeks = days / 7;
        days %= 7;
    }

    Duration {
        years,
        months,
        weeks,
        days,
        ..Duration::default()
    }
}

/// `DiffISODateTime` (`ISOArithmetic.cpp:276-330`) — `DifferenceISODateTime` for ISO 8601.
pub(crate) fn diff_iso_date_time(
    d1: PlainDate,
    t1: PlainTime,
    d2: PlainDate,
    t2: PlainTime,
    largest_unit: TemporalUnit,
) -> InternalDuration {
    let mut time_diff = t2.total_nanoseconds() - t1.total_nanoseconds();
    let time_sign = if time_diff < 0 {
        -1
    } else if time_diff > 0 {
        1
    } else {
        0
    };
    let date_sign = iso_date_compare(d1, d2);
    let mut adjusted_d2 = d2;

    if date_sign != 0 && time_sign != 0 && date_sign == time_sign {
        adjusted_d2 = add_days_to_iso_date(adjusted_d2, i64::from(time_sign))
            .expect("adjusted date within limits");
        time_diff -= i128::from(time_sign) * NS_PER_DAY;
    }

    let date_largest_unit = if largest_unit > TemporalUnit::Day {
        TemporalUnit::Day
    } else {
        largest_unit
    };

    let date_diff = diff_iso_date(d1, adjusted_d2, date_largest_unit);
    let mut remaining_days = date_diff.days;
    let mut time_duration = time_diff;
    if largest_unit != date_largest_unit {
        time_duration += i128::from(date_diff.days) * NS_PER_DAY;
        remaining_days = 0;
    }

    InternalDuration::combine(
        Duration {
            years: date_diff.years,
            months: date_diff.months,
            weeks: date_diff.weeks,
            days: remaining_days,
            ..Duration::default()
        },
        time_duration,
    )
}

/// `ISO8601::dayOfWeek`: Monday = 1 .. Sunday = 7.
pub(crate) fn day_of_week(date: PlainDate) -> u8 {
    let days = calendar::days_from_year_month(date.year, i32::from(date.month) - 1)
        + (i32::from(date.day) - 1);
    let wd = calendar::week_day(days);
    if wd == 0 { 7 } else { wd as u8 }
}

/// `ISO8601::dayOfYear`: 1-based day of year (`1..=366`).
pub(crate) fn day_of_year(date: PlainDate) -> u16 {
    (calendar::day_in_year(date.year, i32::from(date.month) - 1, i32::from(date.day)) + 1) as u16
}

/// `ISO8601::weekOfYear`: ISO 8601 week number (`1..=53`).
pub(crate) fn week_of_year(date: PlainDate) -> u8 {
    let doy = i32::from(day_of_year(date));
    let dow = i32::from(day_of_week(date));
    let week = (doy - dow + 10) / 7;
    if week <= 0 {
        let jan1_dow = day_of_week(PlainDate::new_unchecked(date.year, 1, 1, date.calendar));
        if jan1_dow == 5 || (jan1_dow == 6 && calendar::is_leap_year(date.year - 1)) {
            return 53;
        }
        return 52;
    }
    if week == 53 && (calendar::days_in_year(date.year) - doy) < (4 - dow) {
        return 1;
    }
    week as u8
}

/// `ISO8601::yearOfWeek`: ISO 8601 week-numbering year.
pub(crate) fn year_of_week(date: PlainDate) -> i32 {
    let doy = i32::from(day_of_year(date));
    let dow = i32::from(day_of_week(date));
    let week = (doy - dow + 10) / 7;
    if week < 1 {
        return date.year - 1;
    }
    if week == 53 && (calendar::days_in_year(date.year) - doy) < (4 - dow) {
        return date.year + 1;
    }
    date.year
}

/// `ISO8601::monthCode` (`"M01"`..`"M12"`).
pub(crate) fn month_code(month: u8) -> String {
    format!("M{month:02}")
}

/// `ISO8601::temporalDateToString` without calendar annotation.
pub(crate) fn format_iso_date(date: PlainDate) -> String {
    if date.year < 0 {
        format!(
            "-{:06}-{:02}-{:02}",
            date.year.unsigned_abs(),
            date.month,
            date.day
        )
    } else if date.year > 9999 {
        format!("+{:06}-{:02}-{:02}", date.year, date.month, date.day)
    } else {
        format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
    }
}

/// `TemporalDateToString(plainDate, showCalendar)`.
pub(crate) fn format_plain_date(date: PlainDate, show: ShowCalendarName) -> String {
    let base = format_iso_date(date);
    match show {
        ShowCalendarName::Never => base,
        ShowCalendarName::Auto if date.calendar == CalendarId::Iso8601 => base,
        ShowCalendarName::Auto | ShowCalendarName::Always => {
            format!("{base}[u-ca={}]", date.calendar.as_str())
        }
        ShowCalendarName::Critical => format!("{base}[!u-ca={}]", date.calendar.as_str()),
    }
}

pub(super) fn resolve_iso_month(fields: CalendarFields) -> Result<i64, TemporalError> {
    if fields.month.is_none() && fields.month_code.is_none() {
        return Err(TemporalError::type_error(
            "month or monthCode property must be present",
        ));
    }

    let resolved_month = if let Some(mc) = fields.month_code {
        if mc.is_leap_month {
            return Err(TemporalError::range(
                "iso8601 calendar does not have leap months",
            ));
        }
        if !(1..=12).contains(&mc.month_number) {
            return Err(TemporalError::range(
                "month must be 1-12 for iso8601 calendar",
            ));
        }
        let code_month = i64::from(mc.month_number);
        if let Some(m) = fields.month
            && m != code_month
        {
            return Err(TemporalError::range("month does not match monthCode"));
        }
        code_month
    } else {
        fields.month.expect("checked above")
    };

    Ok(resolved_month)
}

/// `CalendarDateFromFields` for ISO 8601 (`TemporalCore::dateFromFields`).
pub(crate) fn date_from_fields(
    fields: CalendarFields,
    overflow: Overflow,
    calendar_id: CalendarId,
) -> Result<PlainDate, TemporalError> {
    let year = calendar_id.required_iso_year(fields.year)?;
    let day = fields
        .day
        .ok_or_else(|| TemporalError::type_error("day property must be present"))?;
    let regulated = calendar_id.regulate_fields(fields, year, day, overflow)?;
    if !is_iso_date_within_limits(regulated.year, regulated.month, regulated.day) {
        return Err(TemporalError::range(
            "Date is not within representable range",
        ));
    }
    Ok(regulated)
}

/// `Temporal.PlainDate.prototype.with` ISO merge + resolve (`TemporalCore::plainDateWith`).
pub(crate) fn plain_date_with(
    current: PlainDate,
    partial: CalendarFields,
    overflow: Overflow,
) -> Result<PlainDate, TemporalError> {
    if current.calendar.variable() {
        let cur = current.fields();
        let mut fields = partial;
        fields.year.get_or_insert(cur.year.number.into());
        fields.day.get_or_insert(cur.day.into());
        if fields.month.is_none() && fields.month_code.is_none() {
            fields.month_code = Some(cur.code());
        }
        return date_from_fields(fields, overflow, current.calendar);
    }
    let merged = CalendarFields {
        year: partial.year.or(Some(i64::from(current.year))),
        month: if partial.month.is_some() {
            partial.month
        } else if partial.month_code.is_some() {
            None
        } else {
            Some(i64::from(current.month))
        },
        month_code: if partial.month_code.is_some() {
            partial.month_code
        } else if partial.month.is_some() {
            None
        } else {
            Some(ParsedMonthCode {
                month_number: current.month,
                is_leap_month: false,
            })
        },
        day: partial.day.or(Some(i64::from(current.day))),
    };
    date_from_fields(merged, overflow, current.calendar)
}

/// Checked total nanoseconds for `days..nanoseconds` (matching `Duration::totalNanoseconds<Day>`).
fn total_nanoseconds_from_days(d: Duration) -> Option<i128> {
    let mut total: i128 = 0;
    total = total.checked_add(i128::from(d.days).checked_mul(NS_PER_DAY)?)?;
    total = total.checked_add(i128::from(d.hours).checked_mul(NS_PER_HOUR)?)?;
    total = total.checked_add(i128::from(d.minutes).checked_mul(NS_PER_MINUTE)?)?;
    total = total.checked_add(i128::from(d.seconds).checked_mul(NS_PER_SECOND)?)?;
    total = total.checked_add(i128::from(d.milliseconds).checked_mul(NS_PER_MILLISECOND)?)?;
    total = total.checked_add(d.microseconds.checked_mul(NS_PER_MICROSECOND)?)?;
    total.checked_add(d.nanoseconds)
}

/// `ISO8601::isValidDuration(duration)`.
pub(crate) fn is_valid_duration(d: Duration) -> bool {
    let mut sign: i8 = 0;
    let mut check_sign = |v: i128| -> bool {
        if v < 0 && sign > 0 {
            return false;
        }
        if v > 0 && sign < 0 {
            return false;
        }
        if sign == 0 && v != 0 {
            sign = if v > 0 { 1 } else { -1 };
        }
        true
    };
    if !check_sign(i128::from(d.years))
        || !check_sign(i128::from(d.months))
        || !check_sign(i128::from(d.weeks))
        || !check_sign(i128::from(d.days))
        || !check_sign(i128::from(d.hours))
        || !check_sign(i128::from(d.minutes))
        || !check_sign(i128::from(d.seconds))
        || !check_sign(i128::from(d.milliseconds))
        || !check_sign(d.microseconds)
        || !check_sign(d.nanoseconds)
    {
        return false;
    }

    const DATE_LIMIT: i64 = 1_i64 << 32;
    if d.years >= DATE_LIMIT
        || d.years <= -DATE_LIMIT
        || d.months >= DATE_LIMIT
        || d.months <= -DATE_LIMIT
        || d.weeks >= DATE_LIMIT
        || d.weeks <= -DATE_LIMIT
    {
        return false;
    }

    let Some(total_ns) = total_nanoseconds_from_days(d) else {
        return false;
    };
    total_ns > -DURATION_NANOSECONDS_LIMIT && total_ns < DURATION_NANOSECONDS_LIMIT
}

/// `ToDateDurationRecordWithoutTime(duration)` (`TemporalCore::toDateDurationRecordWithoutTime`).
///
/// Folds `days` and 24-hour chunks from `hours..nanoseconds` into a date-only duration.
pub(crate) fn to_date_duration_record_without_time(d: Duration) -> Result<Duration, TemporalError> {
    let total_ns = total_nanoseconds_from_days(d)
        .ok_or_else(|| TemporalError::range("Total time in duration is out of range"))?;
    if total_ns.abs() > MAX_TIME_DURATION_NS {
        return Err(TemporalError::range(
            "Total time in duration is out of range",
        ));
    }
    let folded_days = (total_ns / NS_PER_DAY) as i64;
    Ok(Duration {
        years: d.years,
        months: d.months,
        weeks: d.weeks,
        days: folded_days,
        ..Duration::default()
    })
}
