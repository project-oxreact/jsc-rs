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
//! ECMA reference years from WebKit 6468bf53 CalendarICUBridge.cpp.
//! A recurring date needs a year in which its month and day exist, even
//! when the calendar's year boundary lies inside ISO 1972.
use super::{CalendarFields, CalendarId, Overflow, PlainDate, TemporalError};
use CalendarId::*;

impl CalendarId {
    pub(crate) fn reference_date(
        self,
        fields: CalendarFields,
        day: i64,
        overflow: Overflow,
    ) -> Result<PlainDate, TemporalError> {
        let (mut code, d, regulation) = if let Some(y) = fields.year {
            let date =
                self.regulate_fields(fields, self.required_iso_year(Some(y))?, day, overflow)?;
            if !super::iso::is_year_within_limits(date.year) {
                return Err(TemporalError::range(
                    "Date is not within representable range",
                ));
            }
            let f = date.fields();
            (f.code(), i64::from(f.day), Overflow::Constrain)
        } else {
            (
                fields.month_code.ok_or_else(|| {
                    TemporalError::type_error("monthCode property must be present")
                })?,
                day,
                overflow,
            )
        };
        if !self.valid_code(code) {
            return Err(TemporalError::range(
                "monthCode is not valid for this calendar",
            ));
        }
        let m = code.month_number;
        let big = d > 29;
        let y = match self {
            Chinese | Dangi => {
                let i = usize::from(m - 1);
                let leap = if big {
                    [0, 0, 1955, 1944, 1952, 1941, 1938, 0, 0, 0, 0, 0]
                } else {
                    [
                        0, 1947, 1966, 1963, 1971, 1960, 1968, 1957, 2014, 1984, 2033, 0,
                    ]
                };
                if code.is_leap_month && leap[i] == 0 {
                    if overflow == Overflow::Reject {
                        return Err(TemporalError::range(
                            "No reference year for this leap month",
                        ));
                    }
                    code.is_leap_month = false;
                }
                if code.is_leap_month {
                    leap[i]
                } else if big {
                    [
                        1970,
                        1972,
                        if self == Dangi { 1968 } else { 1966 },
                        1970,
                        1972,
                        1971,
                        1972,
                        1971,
                        1972,
                        1972,
                        1969,
                        1971,
                    ][i]
                } else if m == 12 || m == 11 && d > 26 {
                    1971
                } else {
                    1972
                }
            }
            IslamicCivil | IslamicTbla | Umalqura => match m {
                12 => {
                    if big {
                        1390
                    } else {
                        1391
                    }
                }
                11 => {
                    if d > 25 + i64::from(self == IslamicTbla) {
                        1391
                    } else {
                        1392
                    }
                }
                _ if self == Umalqura && big => {
                    [1392, 1390, 1391, 1392, 1391, 1392, 1389, 1392, 1392, 1390][usize::from(m - 1)]
                }
                _ => 1392,
            },
            Hebrew => {
                if code.is_leap_month {
                    5730
                } else if m == 1 || (m == 2 || m == 3) && !big || m == 4 && d <= 26 {
                    5733
                } else {
                    5732
                }
            }
            Coptic | Ethiopic | Ethioaa => {
                let base = if m < 4 || m == 4 && d <= 22 {
                    1689
                } else if m == 13 && d >= 6 {
                    1687
                } else {
                    1688
                };
                base + match self {
                    Ethiopic => 276,
                    Ethioaa => 5776,
                    _ => 0,
                }
            }
            Persian | Indian => {
                (if self == Indian { 1893 } else { 1350 }) + i32::from(m < 10 || m == 10 && d <= 10)
            }
            _ => unreachable!("solar ISO month layout"),
        };
        self.regulate_fields(
            CalendarFields {
                month_code: Some(code),
                ..Default::default()
            },
            y,
            d,
            regulation,
        )
    }
}
