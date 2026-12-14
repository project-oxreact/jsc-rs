// SPDX-License-Identifier: BSD-3-Clause
//! Calendar fields for dates stored as proleptic ISO dates. Arithmetic,
//! string parsing and constructors always use the underlying ISO year.
mod japanese;

use super::{CalendarFields, Overflow, PlainDate, TemporalError, iso};

// Add these offsets to the ISO year. Both calendars use Gregorian leap rules.
// The Republic of China epoch starts on ISO 1912-01-01 (ROC year 1).
const BUDDHIST_YEAR_OFFSET: i32 = 543;
const ROC_YEAR_OFFSET: i32 = -1911;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum CalendarId {
    #[default]
    Iso8601,
    Gregory,
    Buddhist,
    Roc,
    Japanese,
}

impl CalendarId {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Iso8601 => "iso8601",
            Self::Gregory => "gregory",
            Self::Buddhist => "buddhist",
            Self::Roc => "roc",
            Self::Japanese => "japanese",
        }
    }

    pub(crate) fn from_builtin_str(s: &str) -> Option<Self> {
        [
            Self::Iso8601,
            Self::Gregory,
            Self::Buddhist,
            Self::Roc,
            Self::Japanese,
        ]
        .into_iter()
        .find(|id| s.eq_ignore_ascii_case(id.as_str()))
    }

    pub(crate) fn has_era(self) -> bool {
        matches!(
            self,
            Self::Gregory | Self::Buddhist | Self::Roc | Self::Japanese
        )
    }

    /// Resolve both forms of the calendar year before converting to ISO.
    /// A missing year stays absent so partial updates retain the stored year.
    pub(crate) fn resolve_iso_year(
        self,
        year: Option<i64>,
        era: Option<&str>,
        era_year: Option<i64>,
    ) -> Result<Option<i64>, TemporalError> {
        if self == Self::Iso8601 {
            return Ok(year);
        }
        if era.is_some() != era_year.is_some() {
            return Err(TemporalError::type_error(
                "era and eraYear must both be present or both absent",
            ));
        }
        if year.is_some_and(|y| !iso::SAFE_YEARS.contains(&y)) {
            return Err(TemporalError::range(
                "Date is not within representable range",
            ));
        }
        if era_year.is_some_and(|y| !iso::SAFE_YEARS.contains(&y)) {
            return Err(TemporalError::range(
                "eraYear is not within representable range",
            ));
        }
        let resolved = if let Some((name, n)) = era.zip(era_year) {
            let y = match (self, name.to_ascii_lowercase().as_str()) {
                (Self::Gregory | Self::Japanese, "ce" | "ad")
                | (Self::Buddhist, "be")
                | (Self::Roc, "roc") => Some(n),
                (Self::Gregory | Self::Japanese, "bce" | "bc") | (Self::Roc, "broc") => Some(1 - n),
                (Self::Japanese, name) => japanese::arithmetic_year(name, n),
                _ => None,
            }
            .ok_or_else(|| TemporalError::range("era is not valid for this calendar"))?;
            if year.is_some_and(|year| year != y) {
                return Err(TemporalError::range(
                    "year is inconsistent with era and eraYear",
                ));
            }
            Some(y)
        } else {
            year
        };
        Ok(resolved.map(|y| y - i64::from(self.year_offset())))
    }

    /// Dates and year-months need a year. The arithmetic guard applies to
    /// the input year, before any offset or reverse era conversion. Applying
    /// it twice would mask errors such as a rejected month in ROC 300000.
    pub(super) fn required_iso_year(self, year: Option<i64>) -> Result<i32, TemporalError> {
        let year =
            year.ok_or_else(|| TemporalError::type_error("year property must be present"))?;
        if self == Self::Iso8601 && !iso::SAFE_YEARS.contains(&year) {
            return Err(TemporalError::range(
                "Date is not within representable range",
            ));
        }
        i32::try_from(year)
            .map_err(|_| TemporalError::range("Date is not within representable range"))
    }

    /// Resolve a month in the caller's year before reducing a partial date
    /// to its reference year or day. All supported calendars share ISO months.
    pub(super) fn regulate_fields(
        self,
        fields: CalendarFields,
        year: i32,
        day: i64,
        overflow: Overflow,
    ) -> Result<PlainDate, TemporalError> {
        if self != Self::Iso8601
            && fields
                .month_code
                .is_some_and(|code| code.is_leap_month || !(1..=12).contains(&code.month_number))
        {
            return Err(TemporalError::range(
                "monthCode is not valid for this calendar",
            ));
        }
        let month = iso::resolve_iso_month(fields)?;
        let date = iso::regulate_iso_date(year, month, day, overflow, self).map_err(|error| {
            let valid_month = (1..=12).contains(&month);
            match (self, valid_month) {
                (Self::Iso8601, _) => error,
                (Self::Gregory, false) => {
                    TemporalError::range("month is out of range for this calendar year")
                }
                (Self::Gregory, true) => {
                    TemporalError::range("Day is out of range for the given month in this calendar")
                }
                (Self::Buddhist | Self::Roc | Self::Japanese, false) => {
                    TemporalError::range("month is out of range for this calendar")
                }
                (Self::Buddhist | Self::Roc | Self::Japanese, true) => {
                    TemporalError::range("Day is out of range for the given month")
                }
            }
        })?;
        if self == Self::Gregory && !iso::is_year_within_limits(year) {
            return Err(TemporalError::range(
                "Resolved calendar date is outside representable range",
            ));
        }
        Ok(date)
    }

    fn year_offset(self) -> i32 {
        match self {
            Self::Buddhist => BUDDHIST_YEAR_OFFSET,
            Self::Roc => ROC_YEAR_OFFSET,
            Self::Iso8601 | Self::Gregory | Self::Japanese => 0,
        }
    }
}

impl PlainDate {
    pub(crate) fn calendar_year(self) -> i32 {
        self.year + self.calendar.year_offset()
    }

    pub(crate) fn era(self) -> Option<(&'static str, i32)> {
        let year = self.calendar_year();
        let (forward, reverse) = match self.calendar {
            CalendarId::Iso8601 => return None,
            CalendarId::Buddhist => return Some(("be", year)),
            CalendarId::Japanese => {
                if let Some(era) = japanese::modern_era(self) {
                    return Some(era);
                }
                ("ce", "bce")
            }
            CalendarId::Gregory => ("ce", "bce"),
            CalendarId::Roc => ("roc", "broc"),
        };
        // The arithmetic year includes zero. In a two-era calendar, zero
        // belongs to the reverse era and is its first year.
        Some(if year > 0 {
            (forward, year)
        } else {
            (reverse, 1 - year)
        })
    }
}
