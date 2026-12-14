// SPDX-License-Identifier: BSD-3-Clause
//! Temporal year-month and month-day projections. Build a fresh skeleton
//! before pattern selection so the locale controls literals and field order.
use super::{DateKey, DateTimeFormat, Month, Numeric};
use crate::temporal::partial_date::PartialKind;

impl DateKey {
    pub(crate) fn partial_date(
        &self,
        kind: PartialKind,
        resolved: &DateTimeFormat,
    ) -> Option<Self> {
        let mut key = self.plain_date()?;
        let o = &mut key.options;
        if o.date_style.take().is_some() {
            // Date styles are locale-dependent. Reuse the resolved field
            // widths, then ask the backend for the reduced pattern.
            o.year = resolved.year;
            o.month = resolved.month;
            o.day = resolved.day;
        } else if o.weekday.is_none() && o.year.is_none() && o.month.is_none() && o.day.is_none() {
            o.year = Some(Numeric::Numeric);
            o.month = Some(Month::Numeric);
            o.day = Some(Numeric::Numeric);
        }
        o.weekday = None;
        match kind {
            PartialKind::YearMonth => o.day = None,
            PartialKind::MonthDay => {
                o.era = None;
                o.year = None;
            }
        }
        (o.year.is_some() || o.month.is_some() || o.day.is_some()).then_some(key)
    }
}
