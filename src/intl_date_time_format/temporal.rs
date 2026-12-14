// SPDX-License-Identifier: BSD-3-Clause
//! Brand-checked conversion boundary for Temporal and Intl. Inputs are
//! copies of trusted slots. No JS properties or heap references escape.
use super::{DateKey, DateTimeFormat, Month, Numeric};
use crate::temporal::{
    CalendarId, PlainDate, PlainTime,
    iso::{NS_PER_MILLISECOND, get_utc_epoch_nanoseconds},
    partial_date::{PartialDate, PartialKind},
    plain_date_time::PlainDateTime,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Ordinary,
    Instant,
    PlainDate,
    PlainTime,
    PlainDateTime,
    Partial(PartialKind),
    ZonedDateTime,
}

#[derive(Clone, Copy)]
pub(crate) enum TemporalInput {
    Instant(i128),
    Date(PlainDate),
    Time(PlainTime),
    DateTime(PlainDateTime),
    Partial(PartialDate),
    ZonedDateTime,
}

impl TemporalInput {
    pub(crate) fn kind(self) -> Kind {
        match self {
            Self::Instant(_) => Kind::Instant,
            Self::Date(_) => Kind::PlainDate,
            Self::Time(_) => Kind::PlainTime,
            Self::DateTime(_) => Kind::PlainDateTime,
            Self::Partial(p) => Kind::Partial(p.kind),
            Self::ZonedDateTime => Kind::ZonedDateTime,
        }
    }

    pub(crate) fn matches_calendar(self, calendar: &str) -> bool {
        let date = match self {
            Self::Partial(p) => return p.iso.calendar.as_str() == calendar,
            Self::Date(d) => d,
            Self::DateTime(dt) => dt.date,
            _ => return true,
        };
        date.calendar == CalendarId::Iso8601 || date.calendar.as_str() == calendar
    }

    /// JSC converts ExactTime to milliseconds by truncation toward zero.
    /// Do not clip plain values to the narrower Date range.
    pub(crate) fn milliseconds(self) -> Option<f64> {
        let noon = PlainTime::new_unchecked(12, 0, 0, 0, 0, 0);
        let ns = match self {
            Self::Instant(ns) => ns,
            Self::Date(d) => get_utc_epoch_nanoseconds(d, noon),
            Self::Partial(p) => get_utc_epoch_nanoseconds(p.iso, noon),
            Self::Time(t) => t.total_nanoseconds(),
            Self::DateTime(dt) => get_utc_epoch_nanoseconds(dt.date, dt.time),
            Self::ZonedDateTime => return None,
        };
        Some((ns / NS_PER_MILLISECOND) as f64)
    }
}

#[cfg(feature = "system-icu")]
impl Kind {
    pub(super) fn allows(self, field: u16) -> bool {
        let allowed: &[u8] = match self {
            Self::PlainDate => b"EcGyMLd",
            Self::PlainTime => b"hHkKjmsBbaS",
            Self::PlainDateTime => b"EcGyMLdhHkKjmsBbaS",
            Self::Partial(PartialKind::YearMonth) => b"GyML",
            Self::Partial(PartialKind::MonthDay) => b"MLd",
            _ => return true,
        };
        u8::try_from(field).is_ok_and(|c| allowed.contains(&c))
    }
}

impl DateKey {
    pub(crate) fn projected(&self, kind: Kind, resolved: &DateTimeFormat) -> Option<Self> {
        if kind == Kind::Instant {
            return Some(self.instant());
        }
        let mut key = match kind {
            Kind::PlainDate => self.plain_date()?,
            Kind::Partial(partial) => self.partial_date(partial, resolved)?,
            Kind::PlainTime | Kind::PlainDateTime => {
                let mut key = self.clone();
                let o = &mut key.options;
                let date = o.weekday.is_some()
                    || o.year.is_some()
                    || o.month.is_some()
                    || o.day.is_some()
                    || o.date_style.is_some();
                if kind == Kind::PlainTime {
                    if date && !o.has_time() {
                        return None;
                    }
                    o.date_style = None;
                    o.weekday = None;
                    o.era = None;
                    o.year = None;
                    o.month = None;
                    o.day = None;
                }
                if !date && !o.has_time() {
                    if kind == Kind::PlainDateTime {
                        o.year = Some(Numeric::Numeric);
                        o.month = Some(Month::Numeric);
                        o.day = Some(Numeric::Numeric);
                    }
                    o.hour = Some(Numeric::Numeric);
                    o.minute = Some(Numeric::Numeric);
                    o.second = Some(Numeric::Numeric);
                }
                key
            }
            _ => return None,
        };
        key.time_zone = "UTC".into();
        key.offset = Some(0);
        key.options.zone_name = None;
        // A combined style must be filtered using its original locale
        // skeleton, preserving widths and dropping all time zone fields.
        #[cfg(feature = "system-icu")]
        if self.options.date_style.is_some() || self.options.time_style.is_some() {
            key.options = self.options;
            key.style_projection = Some(kind);
        }
        #[cfg(not(feature = "system-icu"))]
        if matches!(key.options.time_style, Some("full" | "long")) {
            key.options.time_style = Some("medium");
        }
        Some(key)
    }
}
