// SPDX-License-Identifier: BSD-3-Clause
//! Modern Japanese eras for Temporal's proleptic Gregorian dates.
//! The first date determines the era to report, while its arithmetic
//! origin converts input era years even outside the era's lifetime.

use super::PlainDate;

struct Era {
    name: &'static str,
    first_date: (i32, u8, u8),
    year_one: i32,
}

// Chronological order. Temporal reports CE before the Gregorian adoption
// date, so the first date that reports Meiji is already in Meiji 6.
const ERAS: [Era; 5] = [
    Era {
        name: "meiji",
        first_date: (1873, 1, 1),
        year_one: 1868,
    },
    Era {
        name: "taisho",
        first_date: (1912, 7, 30),
        year_one: 1912,
    },
    Era {
        name: "showa",
        first_date: (1926, 12, 25),
        year_one: 1926,
    },
    Era {
        name: "heisei",
        first_date: (1989, 1, 8),
        year_one: 1989,
    },
    Era {
        name: "reiwa",
        first_date: (2019, 5, 1),
        year_one: 2019,
    },
];

pub(super) fn arithmetic_year(name: &str, era_year: i64) -> Option<i64> {
    let era = ERAS.iter().find(|era| era.name == name)?;
    Some(i64::from(era.year_one) + era_year - 1)
}

pub(super) fn modern_era(date: PlainDate) -> Option<(&'static str, i32)> {
    let key = (date.year, date.month, date.day);
    let era = ERAS.iter().rfind(|era| era.first_date <= key)?;
    Some((era.name, date.year - era.year_one + 1))
}
