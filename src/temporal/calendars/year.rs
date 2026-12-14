// SPDX-License-Identifier: BSD-3-Clause
//! Calendar years indexed by civil days since the Unix epoch. All object
//! slots continue to hold ISO dates, even for leap months and reverse eras.
use super::{CalendarFields, CalendarId, Overflow, PlainDate, TemporalError};
use crate::calendar;
use crate::temporal::ParsedMonthCode as Code;
use CalendarId::*;

#[derive(Clone, Copy)]
pub(crate) struct Year {
    pub number: i32,
    pub start: i32,
    pub lengths: [u8; 13],
    pub extra: u8,
}

#[derive(Clone, Copy)]
pub(crate) struct Fields {
    pub year: Year,
    pub month: u8,
    pub day: u8,
}

pub(super) fn epoch(y: i32, m: u8, d: u8) -> i32 {
    calendar::days_from_year_month(y, i32::from(m) - 1) + i32::from(d) - 1
}

pub(super) fn hebrew_months(year: i32) -> i64 {
    (235 * i64::from(year) - 234).div_euclid(19)
}

fn hebrew_start(year: i32) -> i32 {
    // ICU computes the elapsed whole parts with signed division. Before
    // the epoch the weekday is non-positive and no postponement applies.
    if year <= 0 {
        let m = hebrew_months(year);
        return epoch(-3760, 9, 7) + (29 * m + (12084 + 13753 * m) / 25920) as i32;
    }
    // Count molad parts, postponing Rosh Hashanah for the forbidden
    // weekdays and the two exceptional adjacent-year lengths.
    let first = |y| {
        let m = hebrew_months(y);
        let days = 29 * m + (12084 + 13753 * m).div_euclid(25920);
        days + i64::from((3 * (days + 1)).rem_euclid(7) < 3)
    };
    let n = first(year);
    let delay = if first(year + 1) - n == 356 {
        2
    } else if n - first(year - 1) == 382 {
        1
    } else {
        0
    };
    epoch(-3760, 9, 7) + n as i32 + delay
}

fn persian_start(y: i32) -> i32 {
    const EARLY: &[i32] = include!("data/persian.rs");
    epoch(622, 3, 21) + 365 * (y - 1) + (8 * y + 21).div_euclid(33)
        - i32::from(EARLY.binary_search(&y).is_ok())
}

fn lunar_record(data: &[u8], index: usize, year: i32) -> Year {
    let i = index * 7;
    let start = i32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
    let bits = u16::from_le_bytes([data[i + 4], data[i + 5]]);
    let extra = data[i + 6];
    let mut lengths = [0; 13];
    for (i, n) in lengths
        .iter_mut()
        .take(12 + usize::from(extra != 0))
        .enumerate()
    {
        *n = 29 + ((bits >> i) & 1) as u8;
    }
    Year {
        number: year,
        start,
        lengths,
        extra,
    }
}

impl CalendarId {
    pub(crate) fn variable(self) -> bool {
        !matches!(self, Iso8601 | Gregory | Buddhist | Japanese | Roc)
    }

    pub(crate) fn year(self, number: i32) -> Year {
        let mut extra = 0;
        let mut lengths = [0; 13];
        let start = match self {
            Chinese | Dangi if (-10001..=10000).contains(&number) => {
                let data = if self == Chinese {
                    include_bytes!("data/chinese.bin")
                } else {
                    include_bytes!("data/dangi.bin")
                };
                return lunar_record(data, (number + 10001) as usize, number);
            }
            Umalqura if (1300..=1600).contains(&number) => {
                return lunar_record(
                    include_bytes!("data/islamic-umalqura.bin"),
                    (number - 1300) as usize,
                    number,
                );
            }
            Coptic | Ethiopic | Ethioaa => {
                let y = number - if self == Ethioaa { 5500 } else { 0 };
                lengths[..12].fill(30);
                lengths[12] = 5 + u8::from(y.rem_euclid(4) == 3);
                let origin = if self == Coptic {
                    epoch(284, 8, 29)
                } else {
                    epoch(8, 8, 27)
                };
                origin + 365 * (y - 1) + y.div_euclid(4)
            }
            Hebrew => {
                let start = hebrew_start(number);
                let days = hebrew_start(number + 1) - start;
                let long = days > 360;
                if long {
                    extra = 5;
                }
                lengths[..5].copy_from_slice(&[
                    30,
                    29 + u8::from(days % 10 == 5),
                    30 - u8::from(days % 10 == 3),
                    29,
                    30,
                ]);
                let slot = 5 + usize::from(long);
                if long {
                    lengths[5] = 30;
                }
                lengths[slot..slot + 7].copy_from_slice(&[29, 30, 29, 30, 29, 30, 29]);
                start
            }
            IslamicCivil | IslamicTbla | Umalqura => {
                for i in 0..6 {
                    lengths[2 * i] = 30;
                    lengths[2 * i + 1] = 29;
                }
                // Signed remainder here matches ICU's pre-epoch month limit,
                // independently of its proleptic year-start calculation.
                lengths[11] += u8::from((11 * number + 14) % 30 < 11);
                epoch(622, 7, 19) - i32::from(self == IslamicTbla)
                    + 354 * (number - 1)
                    + (3 + 11 * number).div_euclid(30)
            }
            Persian => {
                let start = persian_start(number);
                lengths[..6].fill(31);
                lengths[6..11].fill(30);
                lengths[11] = if number < 0 {
                    30
                } else {
                    (persian_start(number + 1) - start - 336) as u8
                };
                start
            }
            Indian => {
                let y = number + 78;
                let leap = u8::from(calendar::is_leap_year(y));
                lengths[0] = 30 + leap;
                lengths[1..6].fill(31);
                lengths[6..12].fill(30);
                epoch(y, 3, 22 - leap)
            }
            _ => {
                let y = number - self.year_offset();
                for m in 1..=12 {
                    lengths[usize::from(m) - 1] = super::iso::days_in_month(y, m);
                }
                epoch(y, 1, 1)
            }
        };
        Year {
            number,
            start,
            lengths,
            extra,
        }
    }

    pub(crate) fn valid_code(self, c: Code) -> bool {
        match (c.month_number, c.is_leap_month) {
            (1..=12, false) => true,
            (13, false) => matches!(self, Coptic | Ethiopic | Ethioaa),
            (1..=12, true) => {
                matches!(self, Chinese | Dangi) || (self == Hebrew && c.month_number == 5)
            }
            _ => false,
        }
    }

    pub(crate) fn resolve_month(
        self,
        year: Year,
        fields: CalendarFields,
        overflow: Overflow,
    ) -> Result<u8, TemporalError> {
        if let Some(c) = fields.month_code {
            if !self.valid_code(c) {
                return Err(TemporalError::range(
                    "monthCode is not valid for this calendar",
                ));
            }
            let n = c.month_number;
            let ordinal = if c.is_leap_month && year.extra != n {
                if overflow == Overflow::Reject {
                    return Err(TemporalError::range(
                        "monthCode does not exist in this calendar year",
                    ));
                }
                if self == Hebrew { 6 } else { year.ordinal(n) }
            } else {
                year.ordinal(n) + u8::from(c.is_leap_month)
            };
            if fields.month.is_some_and(|m| m != i64::from(ordinal)) {
                return Err(TemporalError::range("month does not match monthCode"));
            }
            return Ok(ordinal);
        }
        let n = fields.month.ok_or_else(|| {
            TemporalError::type_error("month or monthCode property must be present")
        })?;
        let m = n.clamp(1, year.months().into());
        if overflow == Overflow::Reject && n != m {
            return Err(TemporalError::range(
                "month is out of range for this calendar year",
            ));
        }
        Ok(m as u8)
    }
}

impl Year {
    pub fn months(self) -> u8 {
        12 + u8::from(self.lengths[12] != 0)
    }
    pub fn days(self) -> u16 {
        self.lengths.iter().map(|&v| u16::from(v)).sum()
    }
    pub fn length(self, m: u8) -> u8 {
        self.lengths[usize::from(m) - 1]
    }
    fn ordinal(self, n: u8) -> u8 {
        n + u8::from(self.extra != 0 && n > self.extra)
    }
    pub fn start_month(self, m: u8) -> i32 {
        self.start
            + self.lengths[..usize::from(m) - 1]
                .iter()
                .map(|&n| i32::from(n))
                .sum::<i32>()
    }
    pub fn iso(
        self,
        month: u8,
        day: i64,
        overflow: Overflow,
        id: CalendarId,
    ) -> Result<PlainDate, TemporalError> {
        let maximum = if id == Hebrew && self.number == 0 && month == 3 {
            30
        } else {
            self.length(month)
        };
        let d = day.clamp(1, maximum.into());
        if day != d && overflow == Overflow::Reject {
            return Err(TemporalError::range(
                "Day is out of range for the given month",
            ));
        }
        let days = self.start_month(month) + d as i32 - 1;
        if !(-100_000_400..=100_000_400).contains(&days) {
            return Err(TemporalError::range(
                "Date is not within representable range",
            ));
        }
        let (y, m, d) = calendar::year_month_day_from_days(days);
        Ok(PlainDate::new_unchecked(y, (m + 1) as u8, d as u8, id))
    }
}

impl Fields {
    pub fn code(self) -> Code {
        let extra = self.year.extra;
        Code {
            month_number: self.month - u8::from(extra != 0 && self.month > extra),
            is_leap_month: extra != 0 && self.month == extra + 1,
        }
    }
    pub fn code_string(self) -> String {
        let c = self.code();
        let mut code = super::iso::month_code(c.month_number);
        if c.is_leap_month {
            code.push('L');
        }
        code
    }
    pub fn day_of_year(self) -> i32 {
        self.year.start_month(self.month) - self.year.start + i32::from(self.day)
    }
}

impl PlainDate {
    pub(crate) fn fields(self) -> Fields {
        let id = self.calendar;
        if !id.variable() || (matches!(id, Chinese | Dangi) && self.year.abs() > 10000) {
            return Fields {
                year: Iso8601
                    .year(self.year)
                    .with_number(self.year + id.year_offset()),
                month: self.month,
                day: self.day,
            };
        }
        let day = epoch(self.year, self.month, self.day);
        let mut lo = -300000;
        let mut hi = 300001;
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if id.year(mid).start <= day {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let year = id.year(lo);
        let mut rest = day - year.start;
        let mut month = 1;
        while month < year.months() && rest >= year.length(month).into() {
            rest -= i32::from(year.length(month));
            month += 1;
        }
        if id == Hebrew && lo == 0 && month == 4 && rest == 0 {
            return Fields {
                year,
                month: 3,
                day: 30,
            };
        }
        Fields {
            year,
            month,
            day: (rest + 1) as u8,
        }
    }
}

impl Year {
    fn with_number(mut self, n: i32) -> Self {
        self.number = n;
        self
    }
}
