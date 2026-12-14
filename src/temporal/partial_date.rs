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
//! ISO partial dates. Adapted from WebKit 6468bf53 runtime/TemporalPlainYearMonth,
//! TemporalPlainMonthDay, their constructors/prototypes and temporal/core/CalendarFields.cpp.

use super::{
    CalendarFields, CalendarId, Duration, Overflow, PlainDate, ShowCalendarName, TemporalError,
    iso, parse,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PartialKind {
    YearMonth,
    MonthDay,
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
    pub(crate) fn parse(self, text: &str) -> Result<(i32, u8, u8), TemporalError> {
        parse::parse_partial_date(text, self == Self::YearMonth).ok_or_else(|| {
            let what = if self == Self::YearMonth {
                "year-month"
            } else {
                "date"
            };
            TemporalError::range(format!(
                "Temporal.{}.from: invalid {what} string {text}",
                self.name()
            ))
        })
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
                if (date.year, date.month) < (iso::MIN_YEAR, 4)
                    || (date.year, date.month) > (iso::MAX_YEAR, 9)
                {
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

    pub(crate) fn from_fields(
        self,
        fields: CalendarFields,
        overflow: Overflow,
    ) -> Result<PartialDate, TemporalError> {
        let (year, day) = match self {
            Self::YearMonth => {
                let year = fields
                    .year
                    .ok_or_else(|| TemporalError::type_error("year property must be present"))?;
                if !iso::is_year_within_limits_i64(year) {
                    return Err(TemporalError::range(
                        "YearMonth is not within representable range",
                    ));
                }
                (year as i32, 1)
            }
            Self::MonthDay => {
                let day = fields
                    .day
                    .ok_or_else(|| TemporalError::type_error("day property must be present"))?;
                // A supplied year controls leap-day regulation only.
                (
                    fields
                        .year
                        .unwrap_or(1972)
                        .clamp(i32::MIN.into(), i32::MAX.into()) as i32,
                    day,
                )
            }
        };
        let month = iso::resolve_iso_month(fields)?;
        let date = iso::regulate_iso_date(year, month, day, overflow, CalendarId::Iso8601)?;
        self.new_date(
            if self == Self::MonthDay {
                1972
            } else {
                year.into()
            },
            date.month.into(),
            date.day.into(),
        )
    }
}

/// Equality and comparison include the constructor's reference day/year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PartialDate {
    pub(crate) kind: PartialKind,
    pub(crate) iso: PlainDate,
}

impl PartialDate {
    pub(crate) fn format(self, show: ShowCalendarName) -> String {
        if matches!(show, ShowCalendarName::Always | ShowCalendarName::Critical) {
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
            fields.month = Some(self.iso.month.into());
        }
        match self.kind {
            PartialKind::YearMonth => {
                fields.year.get_or_insert(self.iso.year.into());
            }
            PartialKind::MonthDay => {
                fields.day.get_or_insert(self.iso.day.into());
            }
        }
        self.kind.from_fields(fields, overflow)
    }

    pub(crate) fn to_plain_date(self, component: i64) -> Result<PlainDate, TemporalError> {
        let (year, day) = match self.kind {
            PartialKind::YearMonth => (self.iso.year.into(), component),
            PartialKind::MonthDay => (component, self.iso.day.into()),
        };
        iso::date_from_fields(
            CalendarFields {
                year: Some(year),
                day: Some(day),
                month: Some(self.iso.month.into()),
                month_code: None,
            },
            Overflow::Constrain,
            CalendarId::Iso8601,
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
        self.kind.new_date(date.year.into(), date.month.into(), 1)
    }
}

#[cfg(test)]
mod tests {
    use super::{PartialKind::*, *};
    #[test]
    fn full_and_short_forms() {
        for input in [
            "--0229",
            "02-29[UTC]",
            "2024-02-29T02:00+01:00",
            "--02-29[!u-ca=iso8601]",
        ] {
            assert_eq!(MonthDay.parse(input).unwrap(), (1972, 2, 29));
        }
        for input in [
            "2023-02-29",
            "02-29T00:00",
            "02-29[!x=test]",
            "2024-02-29T00:00Z",
        ] {
            assert!(MonthDay.parse(input).is_err());
        }
        assert_eq!(YearMonth.parse("-00000102").unwrap(), (-1, 2, 1));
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
