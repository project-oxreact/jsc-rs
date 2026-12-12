// SPDX-License-Identifier: BSD-3-Clause
//! Gregorian calendar arithmetic for ECMAScript `Date`.
//!
//! This module is a safe Rust port of the pure, time-zone-free date arithmetic in
//! WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//!
//! * `Source/WTF/wtf/DateMath.h` and `DateMath.cpp`: the leap-year rules, the day and
//!   year arithmetic, `timeClip`, `weekDay`, `yearMonthDayFromDays`, `equivalentTime`
//!   and the tables and constants around them.
//! * `Source/WTF/wtf/PlainGregorianDateTime.h` and `.cpp`: the packed broken-down
//!   date, including `fromMilliseconds`.
//! * `Source/JavaScriptCore/runtime/JSDateMath.h` and `.cpp`: the `DateCache`
//!   decomposition and composition paths (`computeGregorianDateTime`,
//!   `gregorianDateTimeToMS`, `localTimeToMS`, `yearMonthDayFromDaysWithCache`).
//! * `Source/JavaScriptCore/runtime/DateConstructor.h` and `.cpp`: ECMAScript
//!   `MakeDay`, `MakeDate`, `MakeTime` and `millisecondsFromComponents`.
//! * `Source/JavaScriptCore/runtime/MathCommon.h`: `toInt32`, which `makeDay` uses.
//!
//! Everything here works on time values (milliseconds since 1970-01-01T00:00:00Z as
//! `f64`) and on the proleptic Gregorian calendar, including negative years, in the
//! range ECMAScript allows. There is no ICU, no clock and no time-zone database. Where
//! the original consults a zone (`DateCache::localTimeOffset`), the caller passes the
//! lookup in as a closure returning a [`LocalTimeOffset`]. Month numbers are zero-based
//! throughout, as in ECMAScript and in the original.
//!
//! Where the C++ relies on signed overflow or on out-of-range indices (undefined
//! behaviour) for inputs far outside the ECMAScript time range, this port uses wrapping
//! or saturating arithmetic so that the functions stay total. Inside the time range the
//! results are identical to the original.
//!
//! # Not ported
//!
//! The ICU-backed `DateCache` offset lookup and its `DSTCache`, the cross-instance
//! `BrokenDownDateCache` memo, `PlainGregorianDateTime::currentLocalTime`,
//! `equivalentYearForDST` (it reads the wall clock), the date-string parsers and
//! `makeRFC2822DateString` are outside this module.

// ---------------------------------------------------------------------------
// Retained WebKit notices. Each notice below is the complete, verbatim header
// comment of the named file in WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b. Code in this module adapted from
// those files remains subject to the corresponding terms. See also
// src/calendar/COPYING.LIB, a verbatim copy of Source/JavaScriptCore/COPYING.LIB.
// Source/WTF/wtf/PlainGregorianDateTime.cpp carries the same notice as the .h.
// The MPL 1.1 and GPL texts that some notices refer to are not part of that revision;
// they are available at the URLs the notices give.
// ---------------------------------------------------------------------------
//
// ===== Source/WTF/wtf/DateMath.h =====
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2006-2023 Apple Inc. All rights reserved.
// Copyright (C) 2009 Google Inc. All rights reserved.
// Copyright (C) 2012 the V8 project authors. All rights reserved.
// Copyright (C) 2010 Research In Motion Limited. All rights reserved.
//
// Version: MPL 1.1/GPL 2.0/LGPL 2.1
//
// The contents of this file are subject to the Mozilla Public License Version
// 1.1 (the "License"); you may not use this file except in compliance with
// the License. You may obtain a copy of the License at
// http://www.mozilla.org/MPL/
//
// Software distributed under the License is distributed on an "AS IS" basis,
// WITHOUT WARRANTY OF ANY KIND, either express or implied. See the License
// for the specific language governing rights and limitations under the
// License.
//
// The Original Code is Mozilla Communicator client code, released
// March 31, 1998.
//
// The Initial Developer of the Original Code is
// Netscape Communications Corporation.
// Portions created by the Initial Developer are Copyright (C) 1998
// the Initial Developer. All rights reserved.
//
// Contributor(s):
//
// Alternatively, the contents of this file may be used under the terms of
// either of the GNU General Public License Version 2 or later (the "GPL"),
// or the GNU Lesser General Public License Version 2.1 or later (the "LGPL"),
// in which case the provisions of the GPL or the LGPL are applicable instead
// of those above. If you wish to allow use of your version of this file only
// under the terms of either the GPL or the LGPL, and not to allow others to
// use your version of this file under the terms of the MPL, indicate your
// decision by deleting the provisions above and replace them with the notice
// and other provisions required by the GPL or the LGPL. If you do not delete
// the provisions above, a recipient may use your version of this file under
// the terms of any one of the MPL, the GPL or the LGPL.
//
//
// ===== Source/WTF/wtf/DateMath.cpp =====
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2006-2025 Apple Inc. All rights reserved.
// Copyright (C) 2009 Google Inc. All rights reserved.
// Copyright (C) 2007-2009 Torch Mobile, Inc.
// Copyright (C) 2010 &yet, LLC. (nate@andyet.net)
//
// The Original Code is Mozilla Communicator client code, released
// March 31, 1998.
//
// The Initial Developer of the Original Code is
// Netscape Communications Corporation.
// Portions created by the Initial Developer are Copyright (C) 1998
// the Initial Developer. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2.1 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
//
// Alternatively, the contents of this file may be used under the terms
// of either the Mozilla Public License Version 1.1, found at
// http://www.mozilla.org/MPL/ (the "MPL") or the GNU General Public
// License Version 2.0, found at http://www.fsf.org/copyleft/gpl.html
// (the "GPL"), in which case the provisions of the MPL or the GPL are
// applicable instead of those above.  If you wish to allow use of your
// version of this file only under the terms of one of those two
// licenses (the MPL or the GPL) and not to allow others to use your
// version of this file under the LGPL, indicate your decision by
// deletingthe provisions above and replace them with the notice and
// other provisions required by the MPL or the GPL, as the case may be.
// If you do not delete the provisions above, a recipient may use your
// version of this file under any of the LGPL, the MPL or the GPL.
//
// Copyright 2006-2008 the V8 project authors. All rights reserved.
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are
// met:
//
//     * Redistributions of source code must retain the above copyright
//       notice, this list of conditions and the following disclaimer.
//     * Redistributions in binary form must reproduce the above
//       copyright notice, this list of conditions and the following
//       disclaimer in the documentation and/or other materials provided
//       with the distribution.
//     * Neither the name of Google Inc. nor the names of its
//       contributors may be used to endorse or promote products derived
//       from this software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
// "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
// LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
// A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
// OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
// SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
// LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
// DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
// THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/JSDateMath.h =====
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2006-2024 Apple Inc. All rights reserved.
// Copyright (C) 2009 Google Inc. All rights reserved.
// Copyright (C) 2012 the V8 project authors. All rights reserved.
// Copyright (C) 2010 Research In Motion Limited. All rights reserved.
//
// Version: MPL 1.1/GPL 2.0/LGPL 2.1
//
// The contents of this file are subject to the Mozilla Public License Version
// 1.1 (the "License"); you may not use this file except in compliance with
// the License. You may obtain a copy of the License at
// http://www.mozilla.org/MPL/
//
// Software distributed under the License is distributed on an "AS IS" basis,
// WITHOUT WARRANTY OF ANY KIND, either express or implied. See the License
// for the specific language governing rights and limitations under the
// License.
//
// The Original Code is Mozilla Communicator client code, released
// March 31, 1998.
//
// The Initial Developer of the Original Code is
// Netscape Communications Corporation.
// Portions created by the Initial Developer are Copyright (C) 1998
// the Initial Developer. All rights reserved.
//
// Contributor(s):
//
// Alternatively, the contents of this file may be used under the terms of
// either of the GNU General Public License Version 2 or later (the "GPL"),
// or the GNU Lesser General Public License Version 2.1 or later (the "LGPL"),
// in which case the provisions of the GPL or the LGPL are applicable instead
// of those above. If you wish to allow use of your version of this file only
// under the terms of either the GPL or the LGPL, and not to allow others to
// use your version of this file under the terms of the MPL, indicate your
// decision by deleting the provisions above and replace them with the notice
// and other provisions required by the GPL or the LGPL. If you do not delete
// the provisions above, a recipient may use your version of this file under
// the terms of any one of the MPL, the GPL or the LGPL.
//
//
// ===== Source/JavaScriptCore/runtime/JSDateMath.cpp =====
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2006-2023 Apple Inc. All rights reserved.
// Copyright (C) 2009 Google Inc. All rights reserved.
// Copyright (C) 2007-2009 Torch Mobile, Inc.
// Copyright (C) 2010 &yet, LLC. (nate@andyet.net)
//
// The Original Code is Mozilla Communicator client code, released
// March 31, 1998.
//
// The Initial Developer of the Original Code is
// Netscape Communications Corporation.
// Portions created by the Initial Developer are Copyright (C) 1998
// the Initial Developer. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2.1 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
//
// Alternatively, the contents of this file may be used under the terms
// of either the Mozilla Public License Version 1.1, found at
// http://www.mozilla.org/MPL/ (the "MPL") or the GNU General Public
// License Version 2.0, found at http://www.fsf.org/copyleft/gpl.html
// (the "GPL"), in which case the provisions of the MPL or the GPL are
// applicable instead of those above.  If you wish to allow use of your
// version of this file only under the terms of one of those two
// licenses (the MPL or the GPL) and not to allow others to use your
// version of this file under the LGPL, indicate your decision by
// deletingthe provisions above and replace them with the notice and
// other provisions required by the MPL or the GPL, as the case may be.
// If you do not delete the provisions above, a recipient may use your
// version of this file under any of the LGPL, the MPL or the GPL.
//
// Copyright 2006-2012 the V8 project authors. All rights reserved.
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions are
// met:
//
//     * Redistributions of source code must retain the above copyright
//       notice, this list of conditions and the following disclaimer.
//     * Redistributions in binary form must reproduce the above
//       copyright notice, this list of conditions and the following
//       disclaimer in the documentation and/or other materials provided
//       with the distribution.
//     * Neither the name of Google Inc. nor the names of its
//       contributors may be used to endorse or promote products derived
//       from this software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
// "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
// LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
// A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
// OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
// SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
// LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
// DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
// THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/DateConstructor.h =====
//
//  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
//  Copyright (C) 2008-2021 Apple Inc. All rights reserved.
//
//  This library is free software; you can redistribute it and/or
//  modify it under the terms of the GNU Lesser General Public
//  License as published by the Free Software Foundation; either
//  version 2 of the License, or (at your option) any later version.
//
//  This library is distributed in the hope that it will be useful,
//  but WITHOUT ANY WARRANTY; without even the implied warranty of
//  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
//  Lesser General Public License for more details.
//
//  You should have received a copy of the GNU Lesser General Public
//  License along with this library; if not, write to the Free Software
//  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
//
//
// ===== Source/WTF/wtf/PlainGregorianDateTime.h =====
//
// Copyright (C) 2026 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// ===== Source/JavaScriptCore/runtime/MathCommon.h =====
//
// Copyright (C) 2015-2023 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
// ===== end of retained notices =====

// ---------------------------------------------------------------------------
// Constants and tables. WTF/wtf/DateMath.h, DateMath.cpp.
// ---------------------------------------------------------------------------

/// `WTF::hoursPerDay`.
pub const HOURS_PER_DAY: f64 = 24.0;
/// `WTF::minutesPerHour`.
pub const MINUTES_PER_HOUR: f64 = 60.0;
/// `WTF::secondsPerMinute`.
pub const SECONDS_PER_MINUTE: f64 = 60.0;
/// `WTF::msPerSecond`.
pub const MS_PER_SECOND: f64 = 1000.0;
/// `WTF::msPerMonth`.
pub const MS_PER_MONTH: f64 = 2_592_000_000.0;
/// `WTF::secondsPerHour`.
pub const SECONDS_PER_HOUR: f64 = SECONDS_PER_MINUTE * MINUTES_PER_HOUR;
/// `WTF::secondsPerDay`.
pub const SECONDS_PER_DAY: f64 = SECONDS_PER_HOUR * HOURS_PER_DAY;
/// `WTF::msPerMinute`.
pub const MS_PER_MINUTE: f64 = MS_PER_SECOND * SECONDS_PER_MINUTE;
/// `WTF::msPerHour`.
pub const MS_PER_HOUR: f64 = MS_PER_SECOND * SECONDS_PER_HOUR;
/// `WTF::msPerDay`.
pub const MS_PER_DAY: f64 = MS_PER_SECOND * SECONDS_PER_DAY;

/// `WTF::maxUnixTime`: 2037-12-31.
pub const MAX_UNIX_TIME: f64 = 2_145_859_200.0;
/// `WTF::maxECMAScriptTime`: the largest time value, `8.64E15` (ECMA-262 21.4.1.1).
pub const MAX_ECMASCRIPT_TIME: f64 = 8.64E15;
/// `JSC::minECMAScriptTime` (JSDateMath.h): the smallest time value.
pub const MIN_ECMASCRIPT_TIME: f64 = -8.64E15;

/// `WTF::weekdayName`. Note that it starts on Monday, whereas [`week_day`] starts on Sunday.
pub const WEEKDAY_NAME: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// `WTF::monthName`.
pub const MONTH_NAME: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
/// `WTF::monthFullName`.
pub const MONTH_FULL_NAME: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// `WTF::firstDayOfMonth`: day of year of the first day of each month, with day 0 being
/// January 1. Row 0 is for common years and row 1 for leap years.
pub const FIRST_DAY_OF_MONTH: [[i32; 12]; 2] = [
    [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334],
    [0, 31, 60, 91, 121, 152, 182, 213, 244, 274, 305, 335],
];

/// `WTF::daysInMonths`, for a common year.
pub const DAYS_IN_MONTHS: [i8; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// `WTF::TimeType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeType {
    /// The time value is UTC.
    UtcTime,
    /// The time value is in the local time zone.
    LocalTime,
}

/// `WTF::LocalTimeOffset`: a combined UTC and DST offset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LocalTimeOffset {
    /// Whether daylight saving time is in effect.
    pub is_dst: bool,
    /// Offset from UTC in milliseconds, DST included.
    pub offset: i32,
}

impl LocalTimeOffset {
    /// Creates an offset.
    #[must_use]
    pub const fn new(is_dst: bool, offset: i32) -> Self {
        Self { is_dst, offset }
    }
}

/// `WTF::Int64Milliseconds`: a time value known to be an integral number of milliseconds
/// that fits in an `i64`, plus the integer constants that go with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Int64Milliseconds(i64);

impl Int64Milliseconds {
    /// Hours in a day.
    pub const HOURS_PER_DAY: i64 = 24;
    /// Minutes in an hour.
    pub const MINUTES_PER_HOUR: i64 = 60;
    /// Seconds in a minute.
    pub const SECONDS_PER_MINUTE: i64 = 60;
    /// Milliseconds in a second.
    pub const MS_PER_SECOND: i64 = 1000;
    /// Milliseconds in a 30-day month.
    pub const MS_PER_MONTH: i64 = 2_592_000_000;
    /// Seconds in an hour.
    pub const SECONDS_PER_HOUR: i64 = Self::SECONDS_PER_MINUTE * Self::MINUTES_PER_HOUR;
    /// Seconds in a day.
    pub const SECONDS_PER_DAY: i64 = Self::SECONDS_PER_HOUR * Self::HOURS_PER_DAY;
    /// Milliseconds in a minute.
    pub const MS_PER_MINUTE: i64 = Self::MS_PER_SECOND * Self::SECONDS_PER_MINUTE;
    /// Milliseconds in an hour.
    pub const MS_PER_HOUR: i64 = Self::MS_PER_SECOND * Self::SECONDS_PER_HOUR;
    /// Milliseconds in a day.
    pub const MS_PER_DAY: i64 = Self::MS_PER_SECOND * Self::SECONDS_PER_DAY;
    /// The largest ECMAScript time value.
    pub const MAX_ECMASCRIPT_TIME: i64 = 8_640_000_000_000_000;
    /// The smallest ECMAScript time value.
    pub const MIN_ECMASCRIPT_TIME: i64 = -8_640_000_000_000_000;

    /// Days in a four-year cycle that contains a leap day.
    pub const DAYS_IN_4_YEARS: i64 = 4 * 365 + 1;
    /// Days in a century that does not start a 400-year cycle.
    pub const DAYS_IN_100_YEARS: i64 = 25 * Self::DAYS_IN_4_YEARS - 1;
    /// Days in the 400-year Gregorian cycle.
    pub const DAYS_IN_400_YEARS: i64 = 4 * Self::DAYS_IN_100_YEARS + 1;
    /// Days from 1970-01-01 to 2000-01-01.
    pub const DAYS_1970_TO_2000: i64 = 30 * 365 + 7;
    /// `daysOffset`: shifts day 0 (1970-01-01) to the start of a 400-year cycle far enough
    /// in the past that every ECMAScript day number is positive.
    pub const DAYS_OFFSET: i32 = (1000 * Self::DAYS_IN_400_YEARS + 5 * Self::DAYS_IN_400_YEARS
        - Self::DAYS_1970_TO_2000) as i32;
    /// `yearsOffset`: the year that [`Self::DAYS_OFFSET`] moves the epoch by.
    pub const YEARS_OFFSET: i32 = 400_000;

    /// Wraps a millisecond count.
    #[must_use]
    pub const fn new(value: i64) -> Self {
        Self(value)
    }

    /// The millisecond count.
    #[must_use]
    pub const fn value(self) -> i64 {
        self.0
    }

    /// The millisecond count as a double.
    #[must_use]
    pub const fn as_double(self) -> f64 {
        self.0 as f64
    }
}

// ---------------------------------------------------------------------------
// Years and days. WTF/wtf/DateMath.h.
// ---------------------------------------------------------------------------

/// `WTF::timeClip`: ECMA-262 `TimeClip`. Returns NaN outside `±8.64E15`, otherwise the
/// integral part of `t` with `-0` turned into `+0`.
#[must_use]
pub fn time_clip(t: f64) -> f64 {
    if t.abs() > MAX_ECMASCRIPT_TIME {
        return f64::NAN;
    }
    t.trunc() + 0.0
}

/// `WTF::daysFrom1970ToYear`: the day number of January 1 of `year`, as a double.
///
/// Gregorian rule: every fourth year is a leap year, except every hundredth, except every
/// four-hundredth. Floors toward negative infinity, so it is correct for negative years.
#[must_use]
pub fn days_from_1970_to_year(year: i32) -> f64 {
    const LEAP_DAYS_BEFORE_1971_BY_4_RULE: f64 = (1970 / 4) as f64;
    const EXCLUDED_LEAP_DAYS_BEFORE_1971_BY_100_RULE: f64 = (1970 / 100) as f64;
    const LEAP_DAYS_BEFORE_1971_BY_400_RULE: f64 = (1970 / 400) as f64;

    let year = f64::from(year);
    let year_minus_one = year - 1.0;
    let years_to_add_by_4_rule = (year_minus_one / 4.0).floor() - LEAP_DAYS_BEFORE_1971_BY_4_RULE;
    let years_to_exclude_by_100_rule =
        (year_minus_one / 100.0).floor() - EXCLUDED_LEAP_DAYS_BEFORE_1971_BY_100_RULE;
    let years_to_add_by_400_rule =
        (year_minus_one / 400.0).floor() - LEAP_DAYS_BEFORE_1971_BY_400_RULE;

    365.0 * (year - 1970.0) + years_to_add_by_4_rule - years_to_exclude_by_100_rule
        + years_to_add_by_400_rule
}

/// `WTF::daysFrom1970ToYearTimeClippedPositive`: integer form of [`days_from_1970_to_year`]
/// for `year >= 1970`.
#[must_use]
pub fn days_from_1970_to_year_time_clipped_positive(year: i32) -> i64 {
    debug_assert!(year >= 1970);
    let year_minus_one = i64::from(year) - 1;
    // The original divides by a double and truncates the quotient into an int64.
    let years_to_add_by_4_rule = (year_minus_one as f64 / 4.0 - (1970 / 4) as f64) as i64;
    let years_to_exclude_by_100_rule = (year_minus_one as f64 / 100.0 - (1970 / 100) as f64) as i64;
    let years_to_add_by_400_rule = (year_minus_one as f64 / 400.0 - (1970 / 400) as f64) as i64;

    365 * (i64::from(year) - 1970) + years_to_add_by_4_rule - years_to_exclude_by_100_rule
        + years_to_add_by_400_rule
}

/// `WTF::isLeapYear`: Gregorian leap-year rule. Works for negative years; year 0 is a leap
/// year.
#[must_use]
pub const fn is_leap_year(year: i32) -> bool {
    if year % 4 != 0 {
        return false;
    }
    if year % 400 == 0 {
        return true;
    }
    if year % 100 == 0 {
        return false;
    }
    true
}

/// `WTF::daysInYear`: 365 or 366.
#[must_use]
pub const fn days_in_year(year: i32) -> i32 {
    365 + is_leap_year(year) as i32
}

/// `WTF::msToDays(double)`: the day number containing time value `ms`, rounding toward
/// negative infinity.
#[must_use]
pub fn ms_to_days(ms: f64) -> f64 {
    (ms / MS_PER_DAY).floor()
}

/// `WTF::msToDays(Int64Milliseconds)`: like [`ms_to_days`], on integers. The quotient is
/// narrowed to 32 bits.
#[must_use]
pub const fn ms_to_days_int64(ms: Int64Milliseconds) -> i32 {
    let mut time = ms.value();
    if time < 0 {
        time = time.wrapping_sub(Int64Milliseconds::MS_PER_DAY - 1);
    }
    (time / Int64Milliseconds::MS_PER_DAY) as i32
}

/// `WTF::timeInDay`: milliseconds into the day `days` for a time value known to lie in it.
#[must_use]
pub const fn time_in_day(ms: Int64Milliseconds, days: i32) -> i32 {
    ms.value()
        .wrapping_sub((days as i64).wrapping_mul(Int64Milliseconds::MS_PER_DAY)) as i32
}

/// `WTF::yearMonthDayFromDays`: converts a day number (days since 1970-01-01) to
/// `(year, month, day)` with a zero-based month and a one-based day.
///
/// Valid for every day inside the ECMAScript range, with one day of slack either side.
#[must_use]
pub fn year_month_day_from_days(passed_days: i32) -> (i32, i32, i32) {
    const DAYS_IN_4_YEARS: i32 = Int64Milliseconds::DAYS_IN_4_YEARS as i32;
    const DAYS_IN_100_YEARS: i32 = Int64Milliseconds::DAYS_IN_100_YEARS as i32;
    const DAYS_IN_400_YEARS: i32 = Int64Milliseconds::DAYS_IN_400_YEARS as i32;

    let mut days = passed_days.wrapping_add(Int64Milliseconds::DAYS_OFFSET);
    let mut year = 400 * (days / DAYS_IN_400_YEARS) - Int64Milliseconds::YEARS_OFFSET;
    days %= DAYS_IN_400_YEARS;

    days -= 1;
    let yd1 = days / DAYS_IN_100_YEARS;
    days %= DAYS_IN_100_YEARS;
    year += 100 * yd1;

    days += 1;
    let yd2 = days / DAYS_IN_4_YEARS;
    days %= DAYS_IN_4_YEARS;
    year += 4 * yd2;

    days -= 1;
    let yd3 = days / 365;
    days %= 365;
    year += yd3;

    let is_leap = (yd1 == 0 || yd2 != 0) && yd3 == 0;
    let leap_day = i32::from(is_leap);

    days += leap_day;

    // Check if the date is after February.
    let mut month = 0;
    let mut day = 0;
    if days >= 31 + 28 + leap_day {
        days -= 31 + 28 + leap_day;
        // Find the date starting from March.
        for (i, &length) in DAYS_IN_MONTHS.iter().enumerate().skip(2) {
            if days < i32::from(length) {
                month = i as i32;
                day = days + 1;
                break;
            }
            days -= i32::from(length);
        }
    } else if days < 31 {
        // January.
        month = 0;
        day = days + 1;
    } else {
        month = 1;
        day = days - 31 + 1;
    }

    (year, month, day)
}

/// `WTF::daysFromYearMonth`: the day number of the first day of `month` in `year`. A month
/// outside `0..12` carries into the year.
#[must_use]
pub fn days_from_year_month(year: i32, month: i32) -> i32 {
    let mut year = year.wrapping_add(month / 12);
    let mut month = month % 12;
    if month < 0 {
        year = year.wrapping_sub(1);
        month += 12;
    }

    debug_assert!((0..12).contains(&month));

    // `YEAR_DELTA` is an arbitrary number such that:
    // a) YEAR_DELTA = -1 (mod 400);
    // b) year + YEAR_DELTA > 0 for years in the range defined by ECMA-262, i.e. up to
    //    100,000,000 days on either side of 1970-01-01, which keeps the integer divisions
    //    below away from negative numbers;
    // c) the arithmetic below does not overflow 32-bit integers.
    const YEAR_DELTA: i32 = 399_999;
    const BASE_DAY: i32 = 365 * (1970 + YEAR_DELTA) + (1970 + YEAR_DELTA) / 4
        - (1970 + YEAR_DELTA) / 100
        + (1970 + YEAR_DELTA) / 400;

    let year1 = year.wrapping_add(YEAR_DELTA);
    let day_from_year = 365_i32
        .wrapping_mul(year1)
        .wrapping_add(year1 / 4)
        .wrapping_sub(year1 / 100)
        .wrapping_add(year1 / 400)
        .wrapping_sub(BASE_DAY);

    let row = if year % 4 != 0 || (year % 100 == 0 && year % 400 != 0) {
        0
    } else {
        1
    };
    day_from_year.wrapping_add(FIRST_DAY_OF_MONTH[row][month as usize])
}

/// `WTF::dayInYear(int year, int month, int day)`: zero-based day of the year.
///
/// `month` must be in `0..12`; any other value panics.
#[must_use]
pub fn day_in_year(year: i32, month: i32, day: i32) -> i32 {
    FIRST_DAY_OF_MONTH[usize::from(is_leap_year(year))][month as usize]
        .wrapping_add(day)
        .wrapping_sub(1)
}

/// `WTF::dayInYear(double ms, int year)`: zero-based day of `year` that time value `ms`
/// falls on, or 0 if the arithmetic yields NaN.
#[must_use]
pub fn day_in_year_from_ms(ms: f64, year: i32) -> i32 {
    let result = ms_to_days(ms) - days_from_1970_to_year(year);
    if result.is_nan() { 0 } else { result as i32 }
}

/// `WTF::dateToDaysFrom1970`: the number of days from 1970-01-01 to the given date. `month`
/// is zero-based and may be outside `0..12`; it carries into the year.
#[must_use]
pub fn date_to_days_from_1970(year: i32, month: i32, day: i32) -> f64 {
    let mut year = year.wrapping_add(month / 12);

    let mut month = month % 12;
    if month < 0 {
        month += 12;
        year = year.wrapping_sub(1);
    }

    let yearday = days_from_1970_to_year(year).floor();
    debug_assert!((year >= 1970 && yearday >= 0.0) || (year < 1970 && yearday < 0.0));
    yearday + f64::from(day_in_year(year, month, day))
}

/// `WTF::msToYear`: the year containing time value `ms`.
#[must_use]
pub fn ms_to_year(ms: f64) -> i32 {
    let mut ms_as_years = (ms / (MS_PER_DAY * 365.2425)).floor();
    if ms_as_years.is_nan() {
        ms_as_years = 0.0;
    }
    let approx_year = (ms_as_years + 1970.0) as i32;
    let ms_from_approx_year_to_1970 = MS_PER_DAY * days_from_1970_to_year(approx_year);
    if ms_from_approx_year_to_1970 > ms {
        return approx_year.wrapping_sub(1);
    }
    if ms_from_approx_year_to_1970 + MS_PER_DAY * f64::from(days_in_year(approx_year)) <= ms {
        return approx_year.wrapping_add(1);
    }
    approx_year
}

/// `WTF::msToMinutes`: minute of the hour, `0..60`.
#[must_use]
pub fn ms_to_minutes(ms: f64) -> i32 {
    let mut result = (ms / MS_PER_MINUTE).floor() % MINUTES_PER_HOUR;
    if result < 0.0 {
        result += MINUTES_PER_HOUR;
    }
    result as i32
}

/// `WTF::msToHours`: hour of the day, `0..24`.
#[must_use]
pub fn ms_to_hours(ms: f64) -> i32 {
    let mut result = (ms / MS_PER_HOUR).floor() % HOURS_PER_DAY;
    if result < 0.0 {
        result += HOURS_PER_DAY;
    }
    result as i32
}

/// `WTF::msToSeconds`: second of the minute, `0..60`.
#[must_use]
pub fn ms_to_seconds(ms: f64) -> i32 {
    let mut result = (ms / MS_PER_SECOND).floor() % SECONDS_PER_MINUTE;
    if result < 0.0 {
        result += SECONDS_PER_MINUTE;
    }
    result as i32
}

/// `msToMilliseconds` in `WTF/wtf/DateMath.cpp`: milliseconds into the day, `[0, 8.64E7)`.
#[must_use]
pub fn ms_in_day(ms: f64) -> f64 {
    let mut result = ms % MS_PER_DAY;
    if result < 0.0 {
        result += MS_PER_DAY;
    }
    result
}

/// `WTF::weekDay`: day of the week for day number `days`; 0 is Sunday.
///
/// Branchless `(days + 4) mod 7` over the whole `i32` range, using
/// `x mod 7 == floor(x * 8 / 7) mod 8`: multiply by `ceil(2^40 / 7) << 24`, add `4 * 2^61`
/// (1970-01-01 is a Thursday) plus a rounding bias, and keep the top three bits.
/// Ben Joffe, "A faster way to calculate the day-of-the-week" (2026),
/// <https://www.benjoffe.com/fast-day-of-week>.
#[must_use]
pub const fn week_day(days: i32) -> i32 {
    const MULTIPLIER: u64 = 0x2492_4924_9300_0000;
    const THURSDAY_OFFSET: u64 = 0x9400_u64 << 48;
    ((days as i64 as u64)
        .wrapping_mul(MULTIPLIER)
        .wrapping_add(THURSDAY_OFFSET)
        >> 61) as i32
}

/// Days in zero-based `month` of a common or leap year.
fn month_length(month: usize, leap_year: bool) -> i32 {
    i32::from(DAYS_IN_MONTHS[month]) + i32::from(leap_year && month == 1)
}

/// `WTF::monthFromDayInYear`: zero-based month for a zero-based day of the year. Days past
/// the end of the year give 11; negative days give 0.
#[must_use]
pub fn month_from_day_in_year(day_in_year: i32, leap_year: bool) -> i32 {
    let mut step = 0;
    // December is the fall-through, so only the first eleven months are tested.
    for month in 0..11 {
        step += month_length(month, leap_year);
        if day_in_year < step {
            return month as i32;
        }
    }
    11
}

/// `WTF::dayInMonthFromDayInYear`: one-based day of the month for a zero-based day of the
/// year.
#[must_use]
pub fn day_in_month_from_day_in_year(day_in_year: i32, leap_year: bool) -> i32 {
    let d = day_in_year;
    let mut next = 30;
    if d <= next {
        return d + 1;
    }
    // `step` is the zero-based day of the year of the last day of the previous month.
    for month in 1..11 {
        let step = next;
        next += month_length(month, leap_year);
        if d <= next {
            return d - step;
        }
    }
    d - next
}

/// `WTF::timeToMS`: milliseconds in `hour:min:sec.ms`, with no range checks.
#[must_use]
pub fn time_to_ms(hour: f64, min: f64, sec: f64, ms: f64) -> f64 {
    ((hour * MINUTES_PER_HOUR + min) * SECONDS_PER_MINUTE + sec) * MS_PER_SECOND + ms
}

/// `WTF::equivalentYear`: a year in `2008..=2035` with the same leap-year-ness and the same
/// weekday of January 1 as `year` (ECMA-262 21.4.1.9, "Daylight Saving Time Adjustment").
#[must_use]
pub fn equivalent_year(year: i32) -> i32 {
    let week_day = week_day(days_from_year_month(year, 0));
    let recent_year = (if is_leap_year(year) { 1956 } else { 1967 }) + (week_day * 12) % 28;
    // Find the year in the range 2008..2037 that is equivalent mod 28.
    // Add 3*28 to give a positive argument to the modulus operator.
    2008 + (recent_year + 3 * 28 - 2008) % 28
}

/// `WTF::equivalentTime`: a time value in an equivalent year (see [`equivalent_year`]) with
/// the same month, day and time of day.
///
/// Some platform time libraries cannot handle dates outside a 32-bit signed range of
/// seconds, so a zone lookup is done on this equivalent instant instead.
#[must_use]
pub fn equivalent_time(ms: i64) -> i64 {
    let time_ms = Int64Milliseconds::new(ms);
    let days = ms_to_days_int64(time_ms);
    let time_within_day_ms = time_in_day(time_ms, days);
    let (year, month, day) = year_month_day_from_days(days);
    let new_days = days_from_year_month(equivalent_year(year), month)
        .wrapping_add(day)
        .wrapping_sub(1);
    i64::from(new_days) * Int64Milliseconds::MS_PER_DAY + i64::from(time_within_day_ms)
}

/// `ymdhmsToMilliseconds` in `WTF/wtf/DateMath.cpp`: UTC time value for a date whose month
/// is **one-based** (`1..=12`). Returns NaN outside `±8.64E15`.
///
/// The original indexes a table with `mon - 1` unchecked; this port returns NaN for a month
/// outside `1..=12` instead.
#[must_use]
pub fn ymdhms_to_milliseconds(
    year: i32,
    mon: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    milliseconds: f64,
) -> f64 {
    let Some(row) = usize::try_from(mon.wrapping_sub(1))
        .ok()
        .and_then(|index| FIRST_DAY_OF_MONTH[usize::from(is_leap_year(year))].get(index))
    else {
        return f64::NAN;
    };
    let mday = i64::from(*row);
    let ydays = days_from_1970_to_year(year);

    let date_milliseconds = milliseconds
        + second as f64 * MS_PER_SECOND
        + minute as f64 * (SECONDS_PER_MINUTE * MS_PER_SECOND)
        + hour as f64 * (SECONDS_PER_HOUR * MS_PER_SECOND)
        + (mday.wrapping_add(day).wrapping_sub(1) as f64 + ydays)
            * (SECONDS_PER_DAY * MS_PER_SECOND);

    // Clamp to ECMAScript's +/- 100,000,000 days from 1970-01-01.
    if !(-8_640_000_000_000_000.0..=8_640_000_000_000_000.0).contains(&date_milliseconds) {
        return f64::NAN;
    }
    date_milliseconds
}

// ---------------------------------------------------------------------------
// ECMAScript abstract operations. JavaScriptCore/runtime/DateConstructor.h,
// MathCommon.h.
// ---------------------------------------------------------------------------

/// `JSC::toInt32`: ECMA-262 `ToInt32`. NaN and the infinities give 0; other values are
/// truncated toward zero and reduced modulo 2^32.
#[must_use]
pub fn to_int32(number: f64) -> i32 {
    if !number.is_finite() {
        return 0;
    }
    // The remainder of an integral double by 2^32 is exact and lies in (-2^32, 2^32), so the
    // conversion to i64 is exact; truncating that to 32 bits is the modulo.
    let wrapped = number.trunc() % 4_294_967_296.0;
    wrapped as i64 as u32 as i32
}

/// `JSC::makeDay` (DateConstructor.h): ECMA-262 `MakeDay(year, month, date)`. Returns the
/// day number, or NaN if `year` or `month` is not finite or the resulting year does not
/// fit 32 bits.
///
/// The arguments are expected to be integral already, as the callers do `ToIntegerOrInfinity`
/// first; a fractional year or month gives NaN. `month` is zero-based and may be outside
/// `0..12`; `date` may be any double.
#[must_use]
pub fn make_day(year: f64, month: f64, date: f64) -> f64 {
    let additional_years = (month / 12.0).floor();
    let ym = year + additional_years;
    if !ym.is_finite() {
        return f64::NAN;
    }
    let mm = month - additional_years * 12.0;
    let year_int32 = to_int32(ym);
    let month_int32 = to_int32(mm);
    if f64::from(year_int32) != ym || f64::from(month_int32) != mm {
        return f64::NAN;
    }
    let days = date_to_days_from_1970(year_int32, month_int32, 1);
    days + date - 1.0
}

/// `JSC::makeDate` (DateConstructor.h): ECMA-262 `MakeDate(day, time)`.
#[must_use]
pub fn make_date(day: f64, time: f64) -> f64 {
    (day * MS_PER_DAY) + time
}

/// `JSC::makeTime` (DateConstructor.h): ECMA-262 `MakeTime(hour, min, sec, ms)`, with the
/// operands already integral.
#[must_use]
pub fn make_time(hour: f64, min: f64, sec: f64, ms: f64) -> f64 {
    (((hour * MS_PER_HOUR) + min * MS_PER_MINUTE) + sec * MS_PER_SECOND) + ms
}

// ---------------------------------------------------------------------------
// Local time and decomposition. JavaScriptCore/runtime/JSDateMath.cpp.
// ---------------------------------------------------------------------------

/// `JSDateMathInternal::canNarrowToInt64Milliseconds`: whether `ms` is finite and within one
/// day of the ECMAScript range, so that it converts to an `i64` and still decomposes.
#[must_use]
pub fn can_narrow_to_int64_milliseconds(ms: f64) -> bool {
    ms.is_finite() && ms.abs() <= MAX_ECMASCRIPT_TIME + MS_PER_DAY
}

/// `DateCache::localTimeToMS`: converts a local time value to UTC when `input` is
/// [`TimeType::LocalTime`], by subtracting the offset that `local_time_offset` reports.
/// `local_time_offset` is called with the time value truncated to an `i64` and `input`.
/// Anything else passes through unchanged.
pub fn local_time_to_ms(
    ms: f64,
    input: TimeType,
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
) -> f64 {
    if input == TimeType::LocalTime && can_narrow_to_int64_milliseconds(ms) {
        return ms - f64::from(local_time_offset(ms as i64, input).offset);
    }
    ms
}

/// The calendar fields of a date and time, as taken by [`gregorian_date_time_to_ms`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GregorianDateTimeFields {
    /// Year, possibly negative.
    pub year: i32,
    /// Zero-based month; out-of-range values carry into the year.
    pub month: i32,
    /// One-based day of the month; out-of-range values carry into the month.
    pub month_day: i32,
    /// Hour.
    pub hour: i32,
    /// Minute.
    pub minute: i32,
    /// Second.
    pub second: i32,
    /// Milliseconds, as a double so that it can carry past a second.
    pub milliseconds: f64,
}

/// `DateCache::gregorianDateTimeToMS`: the time value for a date and time, interpreted as
/// local time if `input` is [`TimeType::LocalTime`] (see [`local_time_to_ms`]). The result
/// is not clipped.
pub fn gregorian_date_time_to_ms(
    fields: GregorianDateTimeFields,
    input: TimeType,
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
) -> f64 {
    let day = date_to_days_from_1970(fields.year, fields.month, fields.month_day);
    let ms = time_to_ms(
        f64::from(fields.hour),
        f64::from(fields.minute),
        f64::from(fields.second),
        fields.milliseconds,
    );
    let local_time_result = (day * MS_PER_DAY) + ms;
    local_time_to_ms(local_time_result, input, local_time_offset)
}

/// The pure part of `millisecondsFromComponents` (DateConstructor.cpp), which implements
/// the multi-argument `Date` constructor and `Date.UTC`.
///
/// `args` are the arguments after `ToNumber`: year, month, day, hours, minutes, seconds and
/// milliseconds, of which at most the first seven are used. Missing ones default to
/// `0, 0, 1, 0, 0, 0, 0`, and an empty slice reads the year as NaN (`undefined`). Any
/// non-finite argument gives NaN; the rest are truncated, and a year in `0..=99` becomes
/// `1900 + year`. The result is [`time_clip`]ped. For [`TimeType::LocalTime`] the value
/// is first converted to UTC with `local_time_offset`.
pub fn milliseconds_from_components(
    args: &[f64],
    time_type: TimeType,
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
) -> f64 {
    let mut double_arguments = [0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let mut has_non_finite = false;
    let number_of_used_arguments = args.len().clamp(1, 7);
    for (i, slot) in double_arguments
        .iter_mut()
        .enumerate()
        .take(number_of_used_arguments)
    {
        let value = args.get(i).copied().unwrap_or(f64::NAN);
        has_non_finite |= !value.is_finite();
        *slot = (value + 0.0).trunc();
    }

    if has_non_finite {
        return f64::NAN;
    }

    if (0.0..=99.0).contains(&double_arguments[0]) {
        double_arguments[0] += 1900.0;
    }

    let time = make_date(
        make_day(
            double_arguments[0],
            double_arguments[1],
            double_arguments[2],
        ),
        make_time(
            double_arguments[3],
            double_arguments[4],
            double_arguments[5],
            double_arguments[6],
        ),
    );
    time_clip(local_time_to_ms(time, time_type, local_time_offset))
}

/// `DateCache::m_yearMonthDayCache` and `yearMonthDayFromDaysWithCache`: remembers the last
/// decomposed day so that a walk through consecutive days of a month, days 1 to 28, skips the
/// full computation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YearMonthDayCache {
    entry: Option<YearMonthDayCacheEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct YearMonthDayCacheEntry {
    days: i32,
    year: i32,
    month: i32,
    day: i32,
}

impl YearMonthDayCache {
    /// An empty cache.
    #[must_use]
    pub const fn new() -> Self {
        Self { entry: None }
    }

    /// Forgets the remembered day.
    pub fn clear(&mut self) {
        self.entry = None;
    }

    /// Same result as [`year_month_day_from_days`].
    pub fn year_month_day_from_days(&mut self, days: i32) -> (i32, i32, i32) {
        if let Some(cached) = self.entry {
            // Check conservatively if the given `days` has the same year and month as the
            // cached `days`.
            let new_day = cached.day.wrapping_add(days.wrapping_sub(cached.days));
            if (1..=28).contains(&new_day) {
                self.entry = Some(YearMonthDayCacheEntry {
                    days,
                    year: cached.year,
                    month: cached.month,
                    day: new_day,
                });
                return (cached.year, cached.month, new_day);
            }
        }
        let (year, month, day) = year_month_day_from_days(days);
        self.entry = Some(YearMonthDayCacheEntry {
            days,
            year,
            month,
            day,
        });
        (year, month, day)
    }
}

/// `DateCache::computeGregorianDateTime`: breaks time value `ms` (UTC) down into calendar
/// fields. For [`TimeType::LocalTime`] output, `local_time_offset` supplies the zone offset
/// (it is called with `ms` truncated to an `i64` and [`TimeType::UtcTime`]); the fields then
/// read in local time and carry the offset and DST flag.
///
/// Returns an invalid (all-zero, see [`PlainGregorianDateTime::is_valid`]) value if `ms` or
/// the shifted value is NaN or outside one day of the ECMAScript range.
pub fn compute_gregorian_date_time(
    ms: f64,
    output: TimeType,
    local_time_offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset,
    year_month_day_cache: &mut YearMonthDayCache,
) -> PlainGregorianDateTime {
    let mut ms = ms;
    let mut local_time = LocalTimeOffset::default();
    if output == TimeType::LocalTime && can_narrow_to_int64_milliseconds(ms) {
        local_time = local_time_offset(ms as i64, TimeType::UtcTime);
        ms += f64::from(local_time.offset);
    }
    if !can_narrow_to_int64_milliseconds(ms) {
        return PlainGregorianDateTime::default();
    }

    let time_clipped = Int64Milliseconds::new(ms as i64);
    let days = ms_to_days_int64(time_clipped);
    let time_in_day_ms = time_in_day(time_clipped, days);
    let (year, month, day) = year_month_day_cache.year_month_day_from_days(days);
    let hour = time_in_day_ms / (60 * 60 * 1000);
    let minute = (time_in_day_ms / (60 * 1000)) % 60;
    let second = (time_in_day_ms / 1000) % 60;
    // The offset in the original is an `int` of milliseconds divided by an `int64`.
    let utc_offset_in_minute =
        (i64::from(local_time.offset) / Int64Milliseconds::MS_PER_MINUTE) as i32;
    PlainGregorianDateTime::try_new(
        year,
        month,
        day,
        week_day(days),
        hour,
        minute,
        second,
        utc_offset_in_minute,
        local_time.is_dst,
    )
    .unwrap_or_default()
}

/// [`compute_gregorian_date_time`] for UTC with no cache: the same as
/// [`PlainGregorianDateTime::from_milliseconds`].
#[must_use]
pub fn ms_to_utc_gregorian_date_time(ms: f64) -> PlainGregorianDateTime {
    PlainGregorianDateTime::from_milliseconds(ms)
}

// ---------------------------------------------------------------------------
// PlainGregorianDateTime. WTF/wtf/PlainGregorianDateTime.h and .cpp.
// ---------------------------------------------------------------------------

/// `WTF::PlainGregorianDateTime`: the broken-down form of an ECMAScript Date, in either
/// local time or UTC. Milliseconds and smaller units are not kept: they are recovered from
/// the time value directly.
///
/// The fields are packed into one 64-bit word with the same layout as the original, so
/// [`Self::payload`] is interchangeable with it:
///
/// ```text
///     int21_t  year              21  [-271821, 275760]
///     uint4_t  month              4  [0, 11]
///     uint5_t  monthDay           5  [1, 31]
///     uint3_t  weekDay            3  [0, 6]
///     uint5_t  hour               5  [0, 23]
///     uint6_t  minute             6  [0, 59]
///     uint6_t  second             6  [0, 59]
///     int13_t  utcOffsetInMinute 13  [-1440, 1440]
///     uint1_t  isDST              1  [0, 1]
/// ```
///
/// An all-zero payload, which is also [`Default`], means "not computed yet": the month day
/// is never 0 in a real date, so no valid value collides with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PlainGregorianDateTime {
    payload: u64,
}

impl PlainGregorianDateTime {
    /// Smallest representable year.
    pub const MIN_YEAR: i32 = -271_821;
    /// Largest representable year.
    pub const MAX_YEAR: i32 = 275_760;
    /// Largest absolute UTC offset, in minutes.
    pub const MAX_UTC_OFFSET_IN_MINUTE: i32 = 60 * 24;

    const YEAR_WIDTH: u32 = 21;
    const MONTH_WIDTH: u32 = 4;
    const MONTH_DAY_WIDTH: u32 = 5;
    const WEEK_DAY_WIDTH: u32 = 3;
    const HOUR_WIDTH: u32 = 5;
    const MINUTE_WIDTH: u32 = 6;
    const SECOND_WIDTH: u32 = 6;
    const UTC_OFFSET_IN_MINUTE_WIDTH: u32 = 13;
    const IS_DST_WIDTH: u32 = 1;

    const YEAR_MASK: u64 = (1 << Self::YEAR_WIDTH) - 1;
    const MONTH_MASK: u64 = (1 << Self::MONTH_WIDTH) - 1;
    const MONTH_DAY_MASK: u64 = (1 << Self::MONTH_DAY_WIDTH) - 1;
    const WEEK_DAY_MASK: u64 = (1 << Self::WEEK_DAY_WIDTH) - 1;
    const HOUR_MASK: u64 = (1 << Self::HOUR_WIDTH) - 1;
    const MINUTE_MASK: u64 = (1 << Self::MINUTE_WIDTH) - 1;
    const SECOND_MASK: u64 = (1 << Self::SECOND_WIDTH) - 1;
    const UTC_OFFSET_IN_MINUTE_MASK: u64 = (1 << Self::UTC_OFFSET_IN_MINUTE_WIDTH) - 1;
    const IS_DST_MASK: u64 = (1 << Self::IS_DST_WIDTH) - 1;

    const YEAR_OFFSET: u32 = 64 - Self::YEAR_WIDTH;
    const MONTH_OFFSET: u32 = Self::YEAR_OFFSET - Self::MONTH_WIDTH;
    const MONTH_DAY_OFFSET: u32 = Self::MONTH_OFFSET - Self::MONTH_DAY_WIDTH;
    const WEEK_DAY_OFFSET: u32 = Self::MONTH_DAY_OFFSET - Self::WEEK_DAY_WIDTH;
    const HOUR_OFFSET: u32 = Self::WEEK_DAY_OFFSET - Self::HOUR_WIDTH;
    const MINUTE_OFFSET: u32 = Self::HOUR_OFFSET - Self::MINUTE_WIDTH;
    const SECOND_OFFSET: u32 = Self::MINUTE_OFFSET - Self::SECOND_WIDTH;
    const UTC_OFFSET_IN_MINUTE_OFFSET: u32 = Self::SECOND_OFFSET - Self::UTC_OFFSET_IN_MINUTE_WIDTH;
    const IS_DST_OFFSET: u32 = Self::UTC_OFFSET_IN_MINUTE_OFFSET - Self::IS_DST_WIDTH;
    const _LAYOUT_FILLS_64_BITS: () = assert!(Self::IS_DST_OFFSET == 0);

    /// Packs the fields, like the original constructor: the ranges in the type's
    /// documentation are only `debug_assert`ed, and a field out of range is truncated to
    /// its width. Use [`Self::try_new`] to have them checked.
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the nine-field constructor of WTF::PlainGregorianDateTime"
    )]
    pub fn new(
        year: i32,
        month: i32,
        month_day: i32,
        week_day: i32,
        hour: i32,
        minute: i32,
        second: i32,
        utc_offset_in_minute: i32,
        is_dst: bool,
    ) -> Self {
        debug_assert!((Self::MIN_YEAR..=Self::MAX_YEAR).contains(&year));
        debug_assert!((0..=11).contains(&month));
        debug_assert!((1..=31).contains(&month_day));
        debug_assert!((0..=6).contains(&week_day));
        debug_assert!((0..=23).contains(&hour));
        debug_assert!((0..=59).contains(&minute));
        debug_assert!((0..=59).contains(&second));
        debug_assert!(
            (-Self::MAX_UTC_OFFSET_IN_MINUTE..=Self::MAX_UTC_OFFSET_IN_MINUTE)
                .contains(&utc_offset_in_minute)
        );

        let payload = ((u64::from(year as u32) & Self::YEAR_MASK) << Self::YEAR_OFFSET)
            | (((month as u64) & Self::MONTH_MASK) << Self::MONTH_OFFSET)
            | (((month_day as u64) & Self::MONTH_DAY_MASK) << Self::MONTH_DAY_OFFSET)
            | (((week_day as u64) & Self::WEEK_DAY_MASK) << Self::WEEK_DAY_OFFSET)
            | (((hour as u64) & Self::HOUR_MASK) << Self::HOUR_OFFSET)
            | (((minute as u64) & Self::MINUTE_MASK) << Self::MINUTE_OFFSET)
            | (((second as u64) & Self::SECOND_MASK) << Self::SECOND_OFFSET)
            | ((u64::from(utc_offset_in_minute as u32) & Self::UTC_OFFSET_IN_MINUTE_MASK)
                << Self::UTC_OFFSET_IN_MINUTE_OFFSET)
            | (u64::from(is_dst) << Self::IS_DST_OFFSET);

        Self { payload }
    }

    /// Like [`Self::new`], but returns `None` if any field is outside its documented range.
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the nine-field constructor of WTF::PlainGregorianDateTime"
    )]
    pub fn try_new(
        year: i32,
        month: i32,
        month_day: i32,
        week_day: i32,
        hour: i32,
        minute: i32,
        second: i32,
        utc_offset_in_minute: i32,
        is_dst: bool,
    ) -> Option<Self> {
        let in_range = (Self::MIN_YEAR..=Self::MAX_YEAR).contains(&year)
            && (0..=11).contains(&month)
            && (1..=31).contains(&month_day)
            && (0..=6).contains(&week_day)
            && (0..=23).contains(&hour)
            && (0..=59).contains(&minute)
            && (0..=59).contains(&second)
            && (-Self::MAX_UTC_OFFSET_IN_MINUTE..=Self::MAX_UTC_OFFSET_IN_MINUTE)
                .contains(&utc_offset_in_minute);
        in_range.then(|| {
            Self::new(
                year,
                month,
                month_day,
                week_day,
                hour,
                minute,
                second,
                utc_offset_in_minute,
                is_dst,
            )
        })
    }

    /// `PlainGregorianDateTime::fromMilliseconds`: decomposes a time value that the caller
    /// has already shifted into the zone the fields should read in, so the UTC offset and
    /// DST flag come out zero. Returns an invalid value (see [`Self::is_valid`]) for NaN or
    /// for input more than one day outside the ECMAScript range.
    #[must_use]
    pub fn from_milliseconds(ms: f64) -> Self {
        // One day of slack past the ECMAScript limit, so that a time value shifted by a UTC
        // offset still decomposes. Beyond that the year no longer fits the payload.
        if !can_narrow_to_int64_milliseconds(ms) {
            return Self::default();
        }

        let time_clipped = Int64Milliseconds::new(ms as i64);
        let days = ms_to_days_int64(time_clipped);
        let time_in_day_ms = time_in_day(time_clipped, days);
        let (year, month, day) = year_month_day_from_days(days);
        let hour = time_in_day_ms / (60 * 60 * 1000);
        let minute = (time_in_day_ms / (60 * 1000)) % 60;
        let second = (time_in_day_ms / 1000) % 60;
        Self::new(
            year,
            month,
            day,
            week_day(days),
            hour,
            minute,
            second,
            0,
            false,
        )
    }

    /// Year, `-271821..=275760`.
    #[must_use]
    pub const fn year(self) -> i32 {
        // Signed, and stored in the topmost bits, so an arithmetic shift sign-extends it.
        ((self.payload as i64) >> Self::YEAR_OFFSET) as i32
    }

    /// Zero-based month.
    #[must_use]
    pub const fn month(self) -> i32 {
        ((self.payload >> Self::MONTH_OFFSET) & Self::MONTH_MASK) as i32
    }

    /// One-based day of the month.
    #[must_use]
    pub const fn month_day(self) -> i32 {
        ((self.payload >> Self::MONTH_DAY_OFFSET) & Self::MONTH_DAY_MASK) as i32
    }

    /// Day of the week; 0 is Sunday.
    #[must_use]
    pub const fn week_day(self) -> i32 {
        ((self.payload >> Self::WEEK_DAY_OFFSET) & Self::WEEK_DAY_MASK) as i32
    }

    /// Hour, `0..24`.
    #[must_use]
    pub const fn hour(self) -> i32 {
        ((self.payload >> Self::HOUR_OFFSET) & Self::HOUR_MASK) as i32
    }

    /// Minute, `0..60`.
    #[must_use]
    pub const fn minute(self) -> i32 {
        ((self.payload >> Self::MINUTE_OFFSET) & Self::MINUTE_MASK) as i32
    }

    /// Second, `0..60`.
    #[must_use]
    pub const fn second(self) -> i32 {
        ((self.payload >> Self::SECOND_OFFSET) & Self::SECOND_MASK) as i32
    }

    /// Offset from UTC in minutes, `-1440..=1440`.
    #[must_use]
    pub const fn utc_offset_in_minute(self) -> i32 {
        let shifted = self.payload
            << (64 - Self::UTC_OFFSET_IN_MINUTE_WIDTH - Self::UTC_OFFSET_IN_MINUTE_OFFSET);
        ((shifted as i64) >> (64 - Self::UTC_OFFSET_IN_MINUTE_WIDTH)) as i32
    }

    /// Whether daylight saving time was in effect.
    #[must_use]
    pub const fn is_dst(self) -> bool {
        self.payload & Self::IS_DST_MASK != 0
    }

    const VALIDITY_MASK: u64 = Self::MONTH_DAY_MASK << Self::MONTH_DAY_OFFSET;

    /// The original's `operator bool`: whether this holds a real date. The month day is
    /// never zero in a real date, so those bits alone say. That leaves the other bits free to
    /// distinguish "never computed" (an all-zero payload) from "computed for a time value
    /// that has since changed" (the stale marker).
    #[must_use]
    pub const fn is_valid(self) -> bool {
        self.payload & Self::VALIDITY_MASK != 0
    }

    /// A value that is neither valid nor "never computed".
    #[must_use]
    pub const fn stale_marker() -> Self {
        Self { payload: 1 }
    }

    /// Whether this is the all-zero default.
    #[must_use]
    pub const fn has_never_been_computed(self) -> bool {
        self.payload == 0
    }

    /// The packed 64-bit representation.
    #[must_use]
    pub const fn payload(self) -> u64 {
        self.payload
    }
}

#[cfg(test)]
mod tests;
