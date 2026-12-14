// SPDX-License-Identifier: BSD-3-Clause
//! Calendar identity and Gregorian era conversion. Both calendars store
//! proleptic ISO dates, including astronomical year zero.
use super::{PlainDate, TemporalError};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum CalendarId {
    #[default]
    Iso8601,
    Gregory,
}

impl CalendarId {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Iso8601 => "iso8601",
            Self::Gregory => "gregory",
        }
    }

    pub(crate) fn from_builtin_str(s: &str) -> Option<Self> {
        [Self::Iso8601, Self::Gregory]
            .into_iter()
            .find(|id| s.eq_ignore_ascii_case(id.as_str()))
    }

    /// Resolve the optional era pair only after all field and option reads.
    pub(crate) fn resolve_year(
        self,
        year: Option<i64>,
        era: Option<&str>,
        era_year: Option<i64>,
    ) -> Result<Option<i64>, TemporalError> {
        if self == Self::Iso8601 {
            return Ok(year);
        }
        let (name, n) = match (era, era_year) {
            (None, None) => return Ok(year),
            (Some(name), Some(n)) => (name, n),
            _ => {
                return Err(TemporalError::type_error(
                    "era and eraYear must both be present or both absent",
                ));
            }
        };
        let resolved = match name.to_ascii_lowercase().as_str() {
            "ce" | "ad" => n,
            "bce" | "bc" => 1i64
                .checked_sub(n)
                .ok_or_else(|| TemporalError::range("eraYear is out of range"))?,
            _ => return Err(TemporalError::range("era is not valid for this calendar")),
        };
        if year.is_some_and(|y| y != resolved) {
            return Err(TemporalError::range(
                "year is inconsistent with era and eraYear",
            ));
        }
        Ok(Some(resolved))
    }
}

impl PlainDate {
    pub(crate) fn era(self) -> Option<(&'static str, i32)> {
        match self.calendar {
            CalendarId::Iso8601 => None,
            CalendarId::Gregory if self.year <= 0 => Some(("bce", 1 - self.year)),
            CalendarId::Gregory => Some(("ce", self.year)),
        }
    }
}
