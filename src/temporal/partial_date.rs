// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
/*
 * Copyright (C) 2022 Apple Inc. All rights reserved.
 * Copyright (C) 2022 Sony Interactive Entertainment Inc.
 * Copyright (C) 2025 Igalia, S.L. All rights reserved.
 * Copyright (C) 2026 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */
//! Temporal partial dates. Adapted from WebKit 6468bf53 runtime/TemporalPlainYearMonth,
//! TemporalPlainMonthDay, their constructors/prototypes and temporal/core/CalendarFields.cpp.

mod locale;
pub(crate) use locale::{LOCALE_OPTIONS, valid_locale_option};

use super::{
    CalendarFields, CalendarId, Duration, Overflow, PlainDate, ShowCalendarName, TemporalError,
    iso, parse,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PartialKind {
    YearMonth,
    MonthDay,
}

const REFERENCE_YEAR: i32 = 1972;

fn year_month_within_limits(date: PlainDate) -> bool {
    ((iso::MIN_YEAR, 4)..=(iso::MAX_YEAR, 9)).contains(&(date.year, date.month))
}

impl PartialKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::YearMonth => "PlainYearMonth",
            Self::MonthDay => "PlainMonthDay",
        }
    }

    // String syntax is checked before the observable options read. The
    // year-month limit is checked afterwards by CreateTemporalYearMonth.
    pub(crate) fn parse(self, text: &str) -> Result<(i32, u8, u8, CalendarId), TemporalError> {
        let (year, month, day, calendar) = parse::parse_partial_date(text, self == Self::YearMonth)
            .ok_or_else(|| {
                let what = if self == Self::YearMonth {
                    "year-month"
                } else {
                    "date"
                };
                TemporalError::range(format!(
                    "Temporal.{}.from: invalid {what} string {text}",
                    self.name()
                ))
            })?;
        let name = calendar.unwrap_or("iso8601");
        let id = CalendarId::from_builtin_str(name).ok_or_else(|| {
            TemporalError::range(format!("'{name}' is not a valid calendar identifier"))
        })?;
        Ok((year, month, day, id))
    }

    /// Project an ISO date from a string or a branded PlainDate. A full
    /// non-ISO month-day must be representable before its year is discarded.
    pub(crate) fn project(
        self,
        year: i32,
        month: u8,
        day: u8,
        id: CalendarId,
    ) -> Result<PartialDate, TemporalError> {
        if id.variable() {
            if !iso::is_iso_date_within_limits(year, month, day) {
                return Err(TemporalError::range(
                    "Date is not within ISO date time limits",
                ));
            }
            let f = PlainDate::new_unchecked(year, month, day, id).fields();
            return self.resolve_fields(
                CalendarFields {
                    year: (self == Self::YearMonth).then_some(f.year.number.into()),
                    month_code: Some(f.code()),
                    day: Some(f.day.into()),
                    month: None,
                },
                Overflow::Constrain,
                id,
            );
        }
        match self {
            Self::MonthDay => {
                if id != CalendarId::Iso8601 && !iso::is_iso_date_within_limits(year, month, day) {
                    return Err(TemporalError::range(
                        "Date is not within ISO date time limits",
                    ));
                }
                self.new_date(REFERENCE_YEAR.into(), month.into(), day.into())
                    .map(|v| v.with_calendar(id))
            }
            Self::YearMonth if id == CalendarId::Iso8601 => {
                self.new_date(year.into(), month.into(), 1).map_err(|_| {
                    TemporalError::range(
                        "PlainYearMonth is out of range of ECMAScript representation",
                    )
                })
            }
            Self::YearMonth => self.resolve_fields(
                CalendarFields {
                    year: Some(year.into()),
                    month: Some(month.into()),
                    ..Default::default()
                },
                Overflow::Reject,
                id,
            ),
        }
    }

    pub(crate) fn new_date(
        self,
        year: i64,
        month: i64,
        day: i64,
    ) -> Result<PartialDate, TemporalError> {
        let iso = match self {
            Self::YearMonth => {
                if !iso::is_year_within_limits_i64(year) {
                    return Err(TemporalError::range("year is out of range"));
                }
                let date = iso::regulate_iso_date(
                    year as i32,
                    month,
                    day,
                    Overflow::Reject,
                    CalendarId::Iso8601,
                )
                .map_err(|_| {
                    TemporalError::range("Temporal.PlainYearMonth: not a valid ISO date")
                })?;
                if !year_month_within_limits(date) {
                    return Err(TemporalError::range(
                        "PlainYearMonth is out of range of ECMAScript representation",
                    ));
                }
                date
            }
            Self::MonthDay => iso::validate_and_create_plain_date(
                year as f64,
                month as f64,
                day as f64,
                CalendarId::Iso8601,
            )
            .map_err(|_| {
                TemporalError::range(
                    "PlainMonthDay: date out of range of ECMAScript representation",
                )
            })?,
        };
        Ok(PartialDate { kind: self, iso })
    }

    pub(crate) fn resolve_fields(
        self,
        fields: CalendarFields,
        overflow: Overflow,
        id: CalendarId,
    ) -> Result<PartialDate, TemporalError> {
        let (year, day) = match self {
            Self::YearMonth => (id.required_iso_year(fields.year)?, 1),
            Self::MonthDay => {
                let day = fields
                    .day
                    .ok_or_else(|| TemporalError::type_error("day property must be present"))?;
                if id.variable() {
                    return Ok(PartialDate {
                        kind: self,
                        iso: id.reference_date(fields, day, overflow)?,
                    });
                }
                // JSC regulates February against the converted int32 year
                // before storing the fixed leap-year reference.
                let year = fields
                    .year
                    .unwrap_or(REFERENCE_YEAR.into())
                    .clamp(i32::MIN.into(), i32::MAX.into());
                (year as i32, day)
            }
        };
        let mut date = id.regulate_fields(fields, year, day, overflow)?;
        match self {
            Self::YearMonth => {
                if !year_month_within_limits(date) {
                    return Err(TemporalError::range(
                        "YearMonth is not within representable range",
                    ));
                }
            }
            Self::MonthDay => {
                if id != CalendarId::Iso8601 && !iso::is_year_within_limits(year) {
                    return Err(TemporalError::range(
                        "Date is not within representable range",
                    ));
                }
                date.year = REFERENCE_YEAR;
            }
        }
        Ok(PartialDate {
            kind: self,
            iso: date,
        })
    }
}

/// Equality and comparison include the constructor's reference day/year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PartialDate {
    pub(crate) kind: PartialKind,
    pub(crate) iso: PlainDate,
}

impl PartialDate {
    pub(crate) fn with_calendar(mut self, id: CalendarId) -> Self {
        self.iso.calendar = id;
        self
    }

    pub(crate) fn format(self, show: ShowCalendarName) -> String {
        if self.iso.calendar != CalendarId::Iso8601
            || matches!(show, ShowCalendarName::Always | ShowCalendarName::Critical)
        {
            return iso::format_plain_date(self.iso, show);
        }
        match self.kind {
            PartialKind::YearMonth => {
                let mut text = iso::format_iso_date(self.iso);
                text.truncate(text.len() - 3);
                text
            }
            PartialKind::MonthDay => format!("{:02}-{:02}", self.iso.month, self.iso.day),
        }
    }

    pub(crate) fn with(
        self,
        mut fields: CalendarFields,
        overflow: Overflow,
    ) -> Result<Self, TemporalError> {
        if fields.month.is_none() && fields.month_code.is_none() {
            fields.month_code = Some(self.iso.fields().code());
        }
        match self.kind {
            PartialKind::YearMonth => {
                fields.year.get_or_insert(self.field_year());
            }
            PartialKind::MonthDay => {
                fields.day.get_or_insert(self.iso.fields().day.into());
            }
        }
        self.kind
            .resolve_fields(fields, overflow, self.iso.calendar)
    }

    fn field_year(self) -> i64 {
        if self.iso.calendar.variable() {
            self.iso.fields().year.number.into()
        } else {
            self.iso.year.into()
        }
    }

    pub(crate) fn to_plain_date(self, component: i64) -> Result<PlainDate, TemporalError> {
        let (year, day) = match self.kind {
            PartialKind::YearMonth => (self.field_year(), component),
            PartialKind::MonthDay => (component, self.iso.fields().day.into()),
        };
        iso::date_from_fields(
            CalendarFields {
                year: Some(year),
                day: Some(day),
                month: None,
                month_code: Some(self.iso.fields().code()),
            },
            Overflow::Constrain,
            self.iso.calendar,
        )
    }

    pub(crate) fn add(self, duration: Duration, overflow: Overflow) -> Result<Self, TemporalError> {
        if duration
            != (Duration {
                years: duration.years,
                months: duration.months,
                ..Duration::default()
            })
        {
            return Err(TemporalError::range(
                "Duration must not have units below months for PlainYearMonth arithmetic",
            ));
        }
        let date = iso::iso_date_add(self.to_plain_date(1)?, duration, overflow)?;
        self.kind
            .project(date.year, date.month, date.day, date.calendar)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Difference {
    pub(crate) largest_year: bool,
    pub(crate) smallest_year: bool,
    pub(crate) increment: i64,
    pub(crate) mode: super::instant::RoundingMode,
    pub(crate) since: bool,
}

impl PartialDate {
    /// DifferenceTemporalPlainYearMonth. Balance whole months first.
    /// Relative rounding measures elapsed calendar days between adjacent
    /// candidates, so January through July need not be half a year.
    pub(crate) fn difference(
        self,
        other: Self,
        options: Difference,
    ) -> Result<Duration, TemporalError> {
        use super::instant::RoundingMode::*;
        let Difference {
            largest_year,
            smallest_year,
            increment,
            mode,
            since,
        } = options;
        if !largest_year && smallest_year {
            return Err(TemporalError::range(
                "smallestUnit must be smaller than largestUnit",
            ));
        }
        if !(1..=1_000_000_000).contains(&increment) {
            return Err(TemporalError::range("Invalid rounding increment"));
        }
        if self.iso.calendar != other.iso.calendar {
            return Err(TemporalError::range(
                "cannot compute difference between year-months with different calendars",
            ));
        }
        if self == other {
            return Ok(Duration::default());
        }
        for value in [self, other] {
            let d = value.iso;
            if !iso::is_iso_date_within_limits(d.year, d.month, d.day) {
                return Err(TemporalError::range(
                    "date/time value is outside of supported range",
                ));
            }
            value.to_plain_date(1)?;
        }
        if self.iso.calendar.variable() {
            use super::{
                TemporalUnit::{Month, Year},
                duration::{DifferenceSettings, difference_plain_date},
            };
            let settings = DifferenceSettings {
                largest_unit: if largest_year { Year } else { Month },
                smallest_unit: if smallest_year { Year } else { Month },
                rounding_increment: increment as u64,
                rounding_mode: if since { mode.negate() } else { mode },
            };
            return difference_plain_date(
                self.to_plain_date(1)?,
                other.to_plain_date(1)?,
                settings,
                since,
            );
        }
        let total = i64::from(other.iso.year - self.iso.year) * 12 + i64::from(other.iso.month)
            - i64::from(self.iso.month);
        let mut result = Duration {
            years: if largest_year { total / 12 } else { 0 },
            months: if largest_year { total % 12 } else { total },
            ..Duration::default()
        };
        if smallest_year || increment != 1 {
            let sign = if total < 0 { -1 } else { 1 };
            let step = sign * increment;
            let units = if smallest_year {
                result.years
            } else {
                result.months
            };
            let mut near = units / increment * increment;
            let candidate = |n| {
                if smallest_year {
                    Duration {
                        years: n,
                        ..Duration::default()
                    }
                } else {
                    Duration {
                        months: n,
                        ..result
                    }
                }
            };
            let epoch = |date: PlainDate| {
                crate::calendar::date_to_days_from_1970(
                    date.year,
                    i32::from(date.month) - 1,
                    date.day.into(),
                ) as i64
            };
            let at = |n| iso::iso_date_add(self.iso, candidate(n), Overflow::Constrain).map(epoch);
            let target = epoch(other.iso);
            let mut start = at(near)?;
            let mut end = at(near + step)?;
            if !(start.min(end)..=start.max(end)).contains(&target) {
                near += step;
                start = end;
                end = at(near + step)?;
            }
            let distance = (target - start) * sign;
            let length = (end - start) * sign;
            let positive = (sign > 0) != since;
            let expand = if distance == 0 {
                false
            } else if distance == length {
                true
            } else {
                match mode {
                    Ceil => positive,
                    Floor => !positive,
                    Expand => true,
                    Trunc => false,
                    _ if 2 * distance != length => 2 * distance > length,
                    HalfCeil => positive,
                    HalfFloor => !positive,
                    HalfExpand => true,
                    HalfTrunc => false,
                    HalfEven => (near / increment) % 2 != 0,
                }
            };
            result = candidate(if expand { near + step } else { near });
            if largest_year && result.months.abs() >= 12 {
                result.years += sign;
                result.months = 0;
            }
        }
        Ok(if since { result.negated() } else { result })
    }
}

#[cfg(test)]
mod tests {
    use super::{PartialKind::*, *};
    #[test]
    fn regulate_then_store_reference_year() {
        for (year, day) in [
            (1900, 28),
            (2000, 29),
            (-1_000_000, 29),
            (1_000_000_000_000_004, 28),
            (i64::MIN, 29),
        ] {
            let fields = CalendarFields {
                year: Some(year),
                month: Some(2),
                day: Some(29),
                ..Default::default()
            };
            let resolve = |overflow| MonthDay.resolve_fields(fields, overflow, CalendarId::Iso8601);
            let date = resolve(Overflow::Constrain).unwrap();
            assert_eq!(date.iso.year, 1972);
            assert_eq!(date.iso.day, day);
            assert_eq!(resolve(Overflow::Reject).is_ok(), day == 29);
        }
    }

    #[test]
    fn full_and_short_forms() {
        for input in [
            "--0229",
            "02-29[UTC]",
            "2024-02-29T02:00+01:00",
            "--02-29[!u-ca=iso8601]",
        ] {
            let (y, m, d, id) = MonthDay.parse(input).unwrap();
            assert_eq!(
                MonthDay.project(y, m, d, id).unwrap(),
                MonthDay.new_date(1972, 2, 29).unwrap()
            );
        }
        for input in [
            "2023-02-29",
            "02-29T00:00",
            "02-29[!x=test]",
            "2024-02-29T00:00Z",
        ] {
            assert!(MonthDay.parse(input).is_err());
        }
        assert_eq!(
            YearMonth.parse("-00000102").unwrap(),
            (-1, 2, 1, CalendarId::Iso8601)
        );
        assert!(YearMonth.parse("-000000-12").is_err());
        assert!(YearMonth.parse("2024-04T12:00").is_err());
    }

    #[test]
    fn reference_and_range() {
        let a = YearMonth.new_date(-271821, 4, 1).unwrap();
        assert!(a.to_plain_date(18).is_err());
        assert_eq!(a.to_plain_date(19).unwrap().day, 19);
        assert!(YearMonth.new_date(275760, 9, 30).is_ok());
        assert!(YearMonth.new_date(275760, 10, 1).is_err());
        let b = MonthDay.new_date(2024, 2, 29).unwrap();
        assert_eq!(b.to_plain_date(2023).unwrap().day, 28);
        assert_ne!(b, MonthDay.new_date(1972, 2, 29).unwrap());
        assert_eq!(
            b.format(ShowCalendarName::Always),
            "2024-02-29[u-ca=iso8601]"
        );
        let fields = CalendarFields {
            year: Some(2023),
            ..Default::default()
        };
        assert!(b.with(fields, Overflow::Reject).is_err());
        assert_eq!(b.with(fields, Overflow::Constrain).unwrap().iso.day, 28);
    }
}
