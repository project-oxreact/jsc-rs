// SPDX-License-Identifier: BSD-3-Clause
//! Calendar fields for dates stored as proleptic ISO dates. The projection
//! is shared by all date-like Temporal types.
mod arithmetic;
#[cfg(feature = "system-icu")]
mod astronomical;
mod japanese;
mod reference;
mod year;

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
    Coptic,
    Ethiopic,
    Ethioaa,
    Chinese,
    Dangi,
    Hebrew,
    Persian,
    Indian,
    IslamicCivil,
    IslamicTbla,
    Umalqura,
}

impl CalendarId {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Iso8601 => "iso8601",
            Self::Gregory => "gregory",
            Self::Buddhist => "buddhist",
            Self::Roc => "roc",
            Self::Japanese => "japanese",
            Self::Coptic => "coptic",
            Self::Ethiopic => "ethiopic",
            Self::Ethioaa => "ethioaa",
            Self::Chinese => "chinese",
            Self::Dangi => "dangi",
            Self::Hebrew => "hebrew",
            Self::Persian => "persian",
            Self::Indian => "indian",
            Self::IslamicCivil => "islamic-civil",
            Self::IslamicTbla => "islamic-tbla",
            Self::Umalqura => "islamic-umalqura",
        }
    }

    pub(crate) fn from_builtin_str(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("ethiopic-amete-alem") {
            return Some(Self::Ethioaa);
        }
        if s.eq_ignore_ascii_case("islamicc") {
            return Some(Self::IslamicCivil);
        }
        [
            Self::Iso8601,
            Self::Gregory,
            Self::Buddhist,
            Self::Roc,
            Self::Japanese,
            Self::Coptic,
            Self::Ethiopic,
            Self::Ethioaa,
            Self::Chinese,
            Self::Dangi,
            Self::Hebrew,
            Self::Persian,
            Self::Indian,
            Self::IslamicCivil,
            Self::IslamicTbla,
            Self::Umalqura,
        ]
        .into_iter()
        .find(|id| s.eq_ignore_ascii_case(id.as_str()))
    }

    pub(crate) fn has_era(self) -> bool {
        !matches!(self, Self::Iso8601 | Self::Chinese | Self::Dangi)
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
                (Self::Hebrew | Self::Coptic | Self::Ethiopic, "am")
                | (Self::Ethioaa, "aa")
                | (Self::Persian, "ap")
                | (Self::Indian, "shaka")
                | (Self::IslamicCivil | Self::IslamicTbla | Self::Umalqura, "ah") => Some(n),
                (Self::IslamicCivil | Self::IslamicTbla | Self::Umalqura, "bh") => Some(1 - n),
                (Self::Ethiopic, "aa") => Some(n - 5500),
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
    /// to its reference year or day. Month codes identify the intercalary month independently of its ordinal.
    pub(super) fn regulate_fields(
        self,
        fields: CalendarFields,
        year: i32,
        day: i64,
        overflow: Overflow,
    ) -> Result<PlainDate, TemporalError> {
        if self.variable() {
            if !iso::SAFE_YEARS.contains(&i64::from(year)) {
                return Err(TemporalError::range(
                    "Date is not within representable range",
                ));
            }
            // The extra year of lunar data at -10001 is only for reading
            // dates early in ISO -10000. Date construction outside the
            // astronomical range uses Gregorian month lengths.
            if matches!(self, Self::Chinese | Self::Dangi) && year.abs() > 10000 {
                let mut month = fields.month;
                if let Some(code) = fields.month_code {
                    if !self.valid_code(code) {
                        return Err(TemporalError::range(
                            "monthCode is not valid for this calendar",
                        ));
                    }
                    #[cfg(feature = "system-icu")]
                    let ordinal = astronomical::ordinal(self, year, code).ok_or_else(|| {
                        TemporalError::range("Failed to read calendar fields from ICU")
                    })?;
                    #[cfg(not(feature = "system-icu"))]
                    let ordinal =
                        self.resolve_month(self.year(year), fields, Overflow::Constrain)?;
                    if month.is_some_and(|m| m != i64::from(ordinal)) {
                        return Err(TemporalError::range("month does not match monthCode"));
                    }
                    month = Some(ordinal.into());
                }
                let m = month.ok_or_else(|| {
                    TemporalError::type_error("month or monthCode property must be present")
                })?;
                return iso::regulate_iso_date(year, m, day, overflow, self);
            }
            let info = self.year(year);
            let month = self.resolve_month(info, fields, overflow)?;
            return info.iso(month, day, overflow, self);
        }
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
                (_, false) => TemporalError::range("month is out of range for this calendar"),
                (_, true) => TemporalError::range("Day is out of range for the given month"),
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
            _ => 0,
        }
    }
}

impl PlainDate {
    pub(crate) fn calendar_year(self) -> i32 {
        if self.calendar.variable() {
            self.fields().year.number
        } else {
            self.year + self.calendar.year_offset()
        }
    }

    pub(crate) fn era(self) -> Option<(&'static str, i32)> {
        let year = self.calendar_year();
        let (forward, reverse) = match self.calendar {
            CalendarId::Iso8601 | CalendarId::Chinese | CalendarId::Dangi => return None,
            CalendarId::Coptic | CalendarId::Hebrew => return Some(("am", year)),
            CalendarId::Ethiopic if year <= 0 => return Some(("aa", year + 5500)),
            CalendarId::Ethiopic => return Some(("am", year)),
            CalendarId::Ethioaa => return Some(("aa", year)),
            CalendarId::Persian => return Some(("ap", year)),
            CalendarId::Indian => return Some(("shaka", year)),
            CalendarId::IslamicCivil | CalendarId::IslamicTbla | CalendarId::Umalqura => {
                ("ah", "bh")
            }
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
