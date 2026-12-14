// SPDX-License-Identifier: BSD-3-Clause
//! Arithmetic in calendar months. An absolute month index keeps a difference
//! between widely separated years bounded even for lunisolar calendars.
use super::{
    CalendarFields, CalendarId, Overflow, PlainDate, TemporalError, iso,
    year::{Fields, Year, epoch, hebrew_months},
};
use crate::temporal::{Duration, TemporalUnit};
use CalendarId::*;
use std::sync::OnceLock;

fn leap_prefix(data: &[u8]) -> Vec<i64> {
    let mut prefix = vec![0];
    for row in data.as_chunks::<7>().0 {
        prefix.push(prefix.last().unwrap() + i64::from(row[6] != 0));
    }
    prefix
}
impl CalendarId {
    fn first_month(self, y: i32) -> i64 {
        static CHINESE: OnceLock<Vec<i64>> = OnceLock::new();
        static DANGI: OnceLock<Vec<i64>> = OnceLock::new();
        let n = i64::from(y);
        match self {
            Coptic | Ethiopic | Ethioaa => 13 * n,
            Hebrew => hebrew_months(y),
            Chinese | Dangi => {
                let prefix = if self == Chinese {
                    CHINESE.get_or_init(|| leap_prefix(include_bytes!("data/chinese.bin")))
                } else {
                    DANGI.get_or_init(|| leap_prefix(include_bytes!("data/dangi.bin")))
                };
                12 * n + prefix[(y + 10001).clamp(0, 20002) as usize]
            }
            _ => 12 * n,
        }
    }
    fn locate(self, index: i64) -> Option<(Year, u8)> {
        let (mut lo, mut hi) = (-300000, 300001);
        if index < self.first_month(lo) || index >= self.first_month(hi) {
            return None;
        }
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if self.first_month(mid) <= index {
                lo = mid
            } else {
                hi = mid
            }
        }
        Some((self.year(lo), (index - self.first_month(lo) + 1) as u8))
    }
    fn in_year(self, f: Fields, y: i32, overflow: Overflow) -> Result<i64, TemporalError> {
        let m = self.resolve_month(
            self.year(y),
            CalendarFields {
                month_code: Some(f.code()),
                ..Default::default()
            },
            overflow,
        )?;
        Ok(self.first_month(y) + i64::from(m) - 1)
    }
}
impl PlainDate {
    pub(crate) fn calendar_arithmetic(self) -> bool {
        self.calendar.variable()
            && !(matches!(self.calendar, Chinese | Dangi) && self.year.abs() > 10000)
    }
    pub(crate) fn add_year_month(
        self,
        d: Duration,
        overflow: Overflow,
    ) -> Result<Self, TemporalError> {
        let id = self.calendar;
        let f = self.fields();
        let range =
            || TemporalError::range("date time is out of range of ECMAScript representation");
        let y = i64::from(f.year.number)
            .checked_add(d.years)
            .filter(|y| iso::SAFE_YEARS.contains(y))
            .ok_or_else(range)?;
        let index = id
            .in_year(f, y as i32, overflow)?
            .checked_add(d.months)
            .ok_or_else(range)?;
        let (year, m) = id.locate(index).ok_or_else(range)?;
        year.iso(m, f.day.into(), overflow, id)
    }
    pub(crate) fn calendar_until(self, other: Self, unit: TemporalUnit, sign: i32) -> Duration {
        let (a, b) = (self.fields(), other.fields());
        let id = self.calendar;
        let end = id.first_month(b.year.number) + i64::from(b.month) - 1;
        let mut years = if unit == TemporalUnit::Year {
            b.year.number - a.year.number
        } else {
            0
        };
        let advanced = |years| {
            id.in_year(a, a.year.number + years, Overflow::Constrain)
                .expect("valid source code")
        };
        let key = |f: Fields| (f.code().month_number, f.code().is_leap_month, f.day);
        let beyond = |order: std::cmp::Ordering| order as i32 == sign;
        // Compare both the original code and its constrained ordinal in
        // the destination year before accepting a whole year.
        if years != 0
            && (beyond(key(a).cmp(&key(b))) || beyond((advanced(years), a.day).cmp(&(end, b.day))))
        {
            years -= sign;
        }
        let start = advanced(years);
        let mut months = end - start;
        if months != 0 && beyond(a.day.cmp(&b.day)) {
            months -= i64::from(sign)
        }
        let (year, m) = id.locate(start + months).expect("between input years");
        let day = year.start_month(m) + i32::from(a.day.min(year.length(m))) - 1;
        Duration {
            years: years.into(),
            months,
            days: (epoch(other.year, other.month, other.day) - day).into(),
            ..Duration::default()
        }
    }
}
