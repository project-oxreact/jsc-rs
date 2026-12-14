// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later AND (LGPL-2.1-or-later OR MPL-1.1 OR GPL-2.0-only)
//
// The expression above covers the whole file: the structure, the ICU bindings and the tests
// are original jsc-rs work (BSD-3-Clause, see the repository LICENSE), while the algorithms
// are adapted from the WebKit files whose complete notices follow the module documentation.
// The adapted portions stay under those terms; the BSD-3-Clause grant does not replace them.
//! Local time zones for `Date`, backed by the system ICU. Opt-in: build with
//! `--features system-icu`.
//!
//! The rest of the crate has no time zone: [`crate::calendar`], [`crate::date_parse`],
//! [`crate::date_legacy`] and [`crate::date_utc`] take the zone as a closure
//! `FnOnce(i64, TimeType) -> LocalTimeOffset`. This module is that closure, for real: a
//! [`DateCache`] answers it from ICU, through the same memoizing `DSTCache` as WebKit's, and
//! wraps the parts of `Date` that need it, namely the local components, the local setters, the
//! local constructor, `Date.parse` of strings without a zone, and `toString`.
//!
//! This is a safe Rust port of the zone-dependent parts of WebKit revision
//! `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//!
//! * `Source/JavaScriptCore/runtime/JSDateMath.cpp` and `.h`: `calculateLocalTimeOffset`,
//!   `DSTCache`, `localTimeOffset`, `localTimeToMS`, `gregorianDateTimeToMS`,
//!   `computeGregorianDateTime`, `parseDate`, `timeZoneDisplayName` and the time zone cache.
//! * `Source/JavaScriptCore/runtime/DatePrototype.cpp`: the local getters, setters and
//!   `getTimezoneOffset`, `getYear` and `setYear`.
//! * `Source/JavaScriptCore/runtime/DateConversion.cpp`: `formatDateTime` for local time.
//! * `Source/JavaScriptCore/runtime/DateConstructor.cpp`: the local `new Date(y, m, ...)`.
//!
//! # Gaps and overlaps
//!
//! A wall-clock time that does not exist (the hour skipped when clocks go forward) or exists
//! twice (the hour repeated when they go back) is resolved the way WebKit does: with ICU's
//! `UCAL_TZ_LOCAL_FORMER` for both, which is the offset in effect *before* the transition.
//! `2021-03-14T02:30` in New York is read as 02:30 EST, which is 03:30 EDT; `2021-11-07T01:30`
//! is the first 01:30, EDT. A parsed or constructed local time therefore never changes with
//! the order of the transition's two sides.
//!
//! # System ICU
//!
//! Nothing is linked at build time. The first use opens the system ICU with `dlopen` and
//! resolves the ten `unicode/ucal.h` functions it needs, fail closed: if the library or any
//! one symbol is missing, every constructor returns [`ZoneError::IcuUnavailable`] and nothing
//! else in the crate is affected. On Linux it opens the newest installed `libicui18n.so.<N>`
//! for N from 99 down to 69 and resolves versioned names such as `ucal_open_78`. On macOS it
//! opens `/usr/lib/libicucore.dylib`, whose public names are unversioned, and reads the ICU
//! major version from `u_getVersion`. The only `unsafe` code is in the private `icu` submodule,
//! whose audit notes state the contract of every block.
//!
//! # Limitations
//!
//! * Linux with glibc, or another libc with `dlopen` and ICU in a shared `libicui18n.so.<N>`;
//!   or macOS with its system `libicucore.dylib`. Other targets fail to build with the feature
//!   on. A statically linked ICU, or an unversioned Linux build, is not found, and a missing
//!   symbol is an error rather than a fallback.
//! * ICU 69 or later (`ucal_getTimeZoneOffsetFromLocal`). The macOS version is read at run
//!   time rather than from a filename. Time zone data is whatever that ICU carries, so results
//!   follow its tzdata release, exactly as the native shell's do when it uses the same library.
//! * One [`DateCache`] is one thread's: it holds an ICU calendar, which allows no sharing.
//! * The host zone is the identifier ICU reports (`TZ`, `/etc/localtime`), unchanged, with an
//!   identifier ICU does not know falling back to UTC as WebKit's host path does; an explicit
//!   [`DateCache::new`] or [`DateCache::set_time_zone`] still rejects it. WebKit additionally
//!   maps the host name to the IANA primary name (`Asia/Calcutta` to `Asia/Kolkata`) for
//!   `Intl`. Our Intl layer applies that mapping separately.
//! * The display name in `toString` is in a fixed locale (`en-US` by default, see
//!   [`DateCache::set_locale`]), where WebKit uses the platform's preferred language.
//! * There is no time zone change notification: call [`DateCache::set_time_zone`] or
//!   [`DateCache::clear_for_time_zone_change`].
//! * The one-entry memo of the last parsed string and the cross-instance `BrokenDownDateCache`
//!   are not ported; they change speed, not results.
//! * `ucal_open` is told the identifier is a Gregorian calendar with the change date pushed to
//!   -8.64e15, as WebKit does, so dates before 1582 are proleptic.
//!
//! ICU is used only through its public C API and none of its code is copied; the function
//! signatures and constants follow its public header `unicode/ucal.h`.

// ---------------------------------------------------------------------------
// Retained WebKit notices. Each notice below is the complete, verbatim header
// comment of the named file in WebKit revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b (comment framing removed, text unchanged).
// Code in this module adapted from those files remains subject to the corresponding
// terms. See also src/date_zone/COPYING.LIB, a verbatim copy of
// Source/JavaScriptCore/COPYING.LIB. The MPL 1.1 and GPL texts that some notices
// refer to are not part of that revision; they are available at the URLs the
// notices give.
// ---------------------------------------------------------------------------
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
// ===== Source/JavaScriptCore/runtime/DatePrototype.cpp =====
//
//  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
//  Copyright (C) 2004-2020 Apple Inc. All rights reserved.
//  Copyright (C) 2008, 2009 Torch Mobile, Inc. All rights reserved.
//  Copyright (C) 2010 Torch Mobile (Beijing) Co. Ltd. All rights reserved.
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
//  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
//  USA
//
// ===== Source/JavaScriptCore/runtime/DateConstructor.cpp =====
//
//  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
//  Copyright (C) 2004-2020 Apple Inc. All rights reserved.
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
//  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301
//  USA
//
// ===== Source/JavaScriptCore/runtime/DateConversion.cpp =====
//
// Copyright (C) 2012 Patrick Gansterer <paroga@paroga.com>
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
// THIS SOFTWARE IS PROVIDED BY APPLE AND ITS CONTRIBUTORS "AS IS" AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
// WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
// DISCLAIMED. IN NO EVENT SHALL APPLE OR ITS CONTRIBUTORS BE LIABLE FOR ANY
// DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
// LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
// ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
// THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
compile_error!("the `system-icu` feature loads ICU with dlopen and supports Linux and macOS only");

pub(crate) mod icu;

use crate::calendar::{
    self, GregorianDateTimeFields, Int64Milliseconds, LocalTimeOffset, MAX_ECMASCRIPT_TIME,
    MONTH_NAME, MS_PER_DAY, MS_PER_HOUR, MS_PER_MINUTE, MS_PER_SECOND, PlainGregorianDateTime,
    TimeType, WEEKDAY_NAME, YearMonthDayCache, time_clip, to_int32,
};
use crate::date_legacy;
use icu::Calendar;
pub use icu::{ZoneError, host_time_zone_id, icu_version};

// ---------------------------------------------------------------------------
// DSTCache
// ---------------------------------------------------------------------------

/// Number of cached intervals, `DSTCache::cacheSize`.
const DST_CACHE_SIZE: usize = 32;
/// The implementation relies on no time zone having more than one offset change per 19 days.
/// In Egypt in 2010 they suspended DST during Ramadan, which left a short interval where DST
/// was in effect from September 10 to September 30. `defaultDSTDeltaInMilliseconds`.
const DEFAULT_DST_DELTA_MS: i64 = 19 * Int64Milliseconds::SECONDS_PER_DAY * 1000;
/// Number of bisection steps before the cache gives up on finding a change point.
const DST_BISECTION_STEPS: usize = 5;

/// `LocalTimeOffsetCache`: one interval `start..=end` of time values over which the offset is
/// known to be constant. Empty if `start > end`.
#[derive(Clone, Copy, Debug)]
struct CachedInterval {
    offset: LocalTimeOffset,
    start: i64,
    end: i64,
    epoch: u64,
}

impl CachedInterval {
    const EMPTY: Self = Self {
        offset: LocalTimeOffset::new(false, 0),
        start: Int64Milliseconds::MAX_ECMASCRIPT_TIME,
        end: Int64Milliseconds::MIN_ECMASCRIPT_TIME,
        epoch: 0,
    };

    const fn is_empty(&self) -> bool {
        self.start > self.end
    }
}

/// `DateCache::DSTCache`: remembers intervals of constant offset so that a run of nearby
/// lookups asks ICU only once, and bisects between two known offsets to find the change.
///
/// The original keeps two pointers (`m_before`, `m_after`) into its entry array; these are
/// indices. The lookup calls a source for the real offset; this type has no other dependency,
/// so it is tested with a fake one.
#[derive(Clone, Debug)]
struct DstCache {
    epoch: u64,
    entries: [CachedInterval; DST_CACHE_SIZE],
    before: usize,
    after: usize,
}

impl DstCache {
    fn new() -> Self {
        Self {
            epoch: 0,
            entries: [CachedInterval::EMPTY; DST_CACHE_SIZE],
            before: 0,
            after: 1,
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    fn bump_epoch(&mut self) -> u64 {
        self.epoch += 1;
        self.epoch
    }

    /// The entry used longest ago, other than `exclude`, emptied.
    fn least_recently_used(&mut self, exclude: Option<usize>) -> usize {
        let mut result: Option<usize> = None;
        for index in 0..DST_CACHE_SIZE {
            if Some(index) == exclude {
                continue;
            }
            match result {
                Some(best) if self.entries[best].epoch <= self.entries[index].epoch => {}
                _ => result = Some(index),
            }
        }
        let result = result.unwrap_or(0);
        self.entries[result] = CachedInterval::EMPTY;
        result
    }

    /// Chooses the entries to serve as `before` (the one with the latest start at or before
    /// `ms`) and `after` (the earliest one that starts later).
    fn probe(&mut self, ms: i64) {
        let mut before: Option<usize> = None;
        let mut after: Option<usize> = None;
        for (index, cache) in self.entries.iter().enumerate() {
            if cache.start <= ms {
                if before.is_none_or(|b| self.entries[b].start < cache.start) {
                    before = Some(index);
                }
            } else if ms < cache.end && after.is_none_or(|a| self.entries[a].end > cache.end) {
                after = Some(index);
            }
        }

        let before = match before {
            Some(index) => index,
            None if self.entries[self.before].is_empty() => self.before,
            None => self.least_recently_used(after),
        };
        let after = match after {
            Some(index) => index,
            None if self.entries[self.after].is_empty() && before != self.after => self.after,
            None => self.least_recently_used(Some(before)),
        };
        self.before = before;
        self.after = after;
    }

    fn extend_the_after_cache(&mut self, ms: i64, offset: LocalTimeOffset) {
        let after = &self.entries[self.after];
        if after.offset == offset && after.start - DEFAULT_DST_DELTA_MS <= ms && ms <= after.end {
            self.entries[self.after].start = ms;
            return;
        }
        // The `after` entry is either invalid or starts too late. Replace it if it is valid.
        if !self.entries[self.after].is_empty() {
            self.after = self.least_recently_used(Some(self.before));
        }
        let epoch = self.bump_epoch();
        self.entries[self.after] = CachedInterval {
            offset,
            start: ms,
            end: ms,
            epoch,
        };
    }

    /// `DSTCache::localTimeOffset`. `source` returns the zone's real offset at a time value.
    fn local_time_offset(
        &mut self,
        ms: i64,
        input: TimeType,
        source: &mut impl FnMut(f64, TimeType) -> LocalTimeOffset,
    ) -> LocalTimeOffset {
        let mut ms = ms;
        if !(Int64Milliseconds::MIN_ECMASCRIPT_TIME..=Int64Milliseconds::MAX_ECMASCRIPT_TIME)
            .contains(&ms)
        {
            // Outside the range some platforms cannot answer: ask about an equivalent year.
            ms = calendar::equivalent_time(ms);
        }

        if self.epoch > u64::from(u32::MAX) {
            self.reset();
        }

        // If the time fits in the interval of the last hit, return its offset.
        if self.entries[self.before].start <= ms && ms <= self.entries[self.before].end {
            self.entries[self.before].epoch = self.bump_epoch();
            return self.entries[self.before].offset;
        }

        self.probe(ms);

        if self.entries[self.before].is_empty() {
            // Cache miss: compute the offset and keep an interval of just this time, so that
            // repeating it is fast.
            let offset = source(ms as f64, input);
            let epoch = self.bump_epoch();
            self.entries[self.before] = CachedInterval {
                offset,
                start: ms,
                end: ms,
                epoch,
            };
            return offset;
        }

        // Cache hit.
        if ms <= self.entries[self.before].end {
            self.entries[self.before].epoch = self.bump_epoch();
            return self.entries[self.before].offset;
        }

        if ms - DEFAULT_DST_DELTA_MS > self.entries[self.before].end {
            let offset = source(ms as f64, input);
            self.extend_the_after_cache(ms, offset);
            std::mem::swap(&mut self.before, &mut self.after);
            return offset;
        }

        self.entries[self.before].epoch = self.bump_epoch();

        // The `after` entry may be invalid or start too late; the start of an invalid one is
        // the maximum time.
        let before_end = self.entries[self.before].end;
        let new_after_start =
            if before_end < Int64Milliseconds::MAX_ECMASCRIPT_TIME - DEFAULT_DST_DELTA_MS {
                before_end + DEFAULT_DST_DELTA_MS
            } else {
                Int64Milliseconds::MAX_ECMASCRIPT_TIME
            };
        if new_after_start <= self.entries[self.after].start {
            let offset = source(new_after_start as f64, input);
            self.extend_the_after_cache(new_after_start, offset);
        } else {
            self.entries[self.after].epoch = self.bump_epoch();
        }

        // Now `ms` lies between the end of `before` and the start of `after`, and at most one
        // offset change occurs in between.
        if self.entries[self.before].offset == self.entries[self.after].offset {
            // Merge the two intervals.
            self.entries[self.before].end = self.entries[self.after].end;
            self.entries[self.after] = CachedInterval::EMPTY;
            return self.entries[self.before].offset;
        }

        // Bisect for the change point, but give up if it is not found in a few steps.
        for step in (0..DST_BISECTION_STEPS).rev() {
            let delta = self.entries[self.after].start - self.entries[self.before].end;
            let middle = if step == 0 {
                ms
            } else {
                self.entries[self.before].end + delta / 2
            };
            let offset = source(middle as f64, input);
            if self.entries[self.before].offset == offset {
                self.entries[self.before].end = middle;
                if ms <= self.entries[self.before].end {
                    return offset;
                }
            } else {
                self.entries[self.after].start = middle;
                if ms >= self.entries[self.after].start {
                    // This swap helps the optimistic fast check of later calls.
                    std::mem::swap(&mut self.before, &mut self.after);
                    return offset;
                }
            }
        }

        LocalTimeOffset::default()
    }
}

/// `DateCache::calculateLocalTimeOffset`: the combined UTC and DST offset ICU reports.
///
/// For [`TimeType::UtcTime`], `ms` is a UTC time value and the offset is the one in effect at
/// that instant. For [`TimeType::LocalTime`] it is a wall-clock value, and a time in a gap or
/// an overlap takes the offset before the transition. On failure (NaN) it returns a zero
/// offset: the caller fails later computing the rest of the date.
fn calculate_local_time_offset(
    calendar: &mut Calendar,
    ms: f64,
    input: TimeType,
) -> LocalTimeOffset {
    let offsets = match input {
        TimeType::UtcTime => calendar.offsets_at_utc(ms),
        TimeType::LocalTime => calendar.offsets_from_local(ms),
    };
    offsets.map_or_else(LocalTimeOffset::default, |(raw, dst)| {
        LocalTimeOffset::new(dst != 0, raw.wrapping_add(dst))
    })
}

// ---------------------------------------------------------------------------
// DateCache
// ---------------------------------------------------------------------------

/// The default locale of display names, see [`DateCache::set_locale`].
const DEFAULT_LOCALE: &str = "en-US";

/// The zone-dependent state of `JSC::DateCache`: an ICU calendar for one time zone and the
/// offset caches in front of it. See the [module documentation](self).
#[derive(Debug)]
pub struct DateCache {
    zone_id: String,
    calendar: Calendar,
    /// Indexed by [`TimeType`]: `UtcTime` is 0 and `LocalTime` is 1, as in the original.
    caches: [DstCache; 2],
    year_month_day_cache: YearMonthDayCache,
    locale: String,
    /// The standard and daylight display names, once looked up.
    display_names: Option<[Option<String>; 2]>,
}

fn type_index(ty: TimeType) -> usize {
    match ty {
        TimeType::UtcTime => 0,
        TimeType::LocalTime => 1,
    }
}

impl DateCache {
    /// A cache for the time zone ICU knows as `time_zone_id` (`"America/New_York"`, `"UTC"`,
    /// `"GMT+05:30"`).
    ///
    /// # Errors
    ///
    /// [`ZoneError::IcuUnavailable`] if the system ICU cannot be loaded,
    /// [`ZoneError::UnknownTimeZone`] if it does not know the identifier, including ICU's
    /// `Etc/Unknown` sentinel, which `ucal_open` would otherwise accept as GMT.
    pub fn new(time_zone_id: &str) -> Result<Self, ZoneError> {
        Ok(Self {
            zone_id: time_zone_id.to_owned(),
            calendar: Calendar::open(time_zone_id)?,
            caches: [DstCache::new(), DstCache::new()],
            year_month_day_cache: YearMonthDayCache::new(),
            locale: DEFAULT_LOCALE.to_owned(),
            display_names: None,
        })
    }

    /// A cache for the host time zone: the `TZ` environment variable, or else the system
    /// setting, as ICU resolves them.
    ///
    /// An identifier the host reports but ICU does not know — including ICU's `Etc/Unknown`
    /// sentinel — falls back to UTC, as WebKit's `DateCache` does. This is only the host path:
    /// [`Self::new`] and [`Self::set_time_zone`] keep rejecting such an identifier, so an
    /// explicit zone request never silently becomes UTC.
    ///
    /// # Errors
    ///
    /// [`ZoneError::IcuUnavailable`] if ICU cannot be loaded, or [`ZoneError::Icu`] if ICU
    /// reports no host zone. A failed fallback is returned unchanged.
    pub fn host() -> Result<Self, ZoneError> {
        Self::from_host_identifier(&host_time_zone_id()?)
    }

    /// Opens the identifier ICU reports for the host, falling back to UTC when ICU does not
    /// know it. Kept separate from [`Self::new`] so that an explicit invalid identifier stays
    /// an error; see [`Self::host`].
    fn from_host_identifier(time_zone_id: &str) -> Result<Self, ZoneError> {
        match Self::new(time_zone_id) {
            Ok(cache) => Ok(cache),
            Err(ZoneError::UnknownTimeZone(_)) => Self::new("UTC"),
            Err(error) => Err(error),
        }
    }

    /// First offset change strictly after (next=true) or before a UTC epoch
    /// millisecond. A rule or DST designation change alone is unobservable.
    pub fn transition(&mut self, ms: i64, next: bool) -> Result<Option<i64>, ZoneError> {
        use crate::calendar::Int64Milliseconds as Time;

        let mut cursor = ms;
        // Match the search bound in WebKit's TimeZoneICUBridge.cpp.
        for _ in 0..20 {
            let Some(t) = self.calendar.transition(cursor, next)? else {
                return Ok(None);
            };
            if !(Time::MIN_ECMASCRIPT_TIME..=Time::MAX_ECMASCRIPT_TIME).contains(&t) {
                return Ok(None);
            }
            let before = self.offset_at(t - 1).ok_or(ZoneError::Icu(-1))?;
            let after = self.offset_at(t).ok_or(ZoneError::Icu(-1))?;
            if before != after {
                return Ok(Some(t));
            }
            cursor = if next { t + 1 } else { t - 1 };
        }
        Ok(None)
    }

    /// Raw historical UTC offset in milliseconds, without Date's equivalent-year
    /// remapping. Use Euclidean division for negative sub-millisecond instants.
    pub fn offset_at(&mut self, ms: i64) -> Option<i32> {
        let (base, dst) = self.calendar.offsets_at_utc(ms as f64)?;
        base.checked_add(dst)
    }

    /// All UTC instants mapping to a wall-clock millisecond, in ascending order.
    /// Verify each candidate against the actual offset to detect gaps and folds,
    /// including non-hour changes and skipped civil days.
    pub fn possible_instants(&mut self, wall_ms: i64) -> Option<Vec<i64>> {
        let mut result = Vec::with_capacity(2);
        for delta in [-86_400_000, 86_400_000] {
            let offset = self.offset_at(wall_ms.checked_add(delta)?)?;
            let utc = wall_ms.checked_sub(i64::from(offset))?;
            if self.offset_at(utc)? == offset && !result.contains(&utc) {
                result.push(utc);
            }
        }
        result.sort_unstable();
        Some(result)
    }

    /// The identifier of the time zone in use.
    #[must_use]
    pub fn time_zone_id(&self) -> &str {
        &self.zone_id
    }

    /// Sets the locale of the display names in `toString`, an ICU locale such as `en-US` or
    /// `de`. Forgets the names looked up so far.
    pub fn set_locale(&mut self, locale: &str) {
        locale.clone_into(&mut self.locale);
        self.display_names = None;
    }

    /// Switches to another time zone and forgets everything cached for the old one.
    ///
    /// # Errors
    ///
    /// As [`Self::new`]; on error the cache is unchanged.
    pub fn set_time_zone(&mut self, time_zone_id: &str) -> Result<(), ZoneError> {
        self.calendar = Calendar::open(time_zone_id)?;
        time_zone_id.clone_into(&mut self.zone_id);
        self.clear_for_time_zone_change();
        Ok(())
    }

    /// `DateCache::clearForTimeZoneChange`: forgets every cached offset and name, for when the
    /// host zone's rules or setting have changed. The calendar is reopened by
    /// [`Self::set_time_zone`]; to follow a changed host zone, call that with
    /// [`host_time_zone_id`].
    pub fn clear_for_time_zone_change(&mut self) {
        for cache in &mut self.caches {
            cache.reset();
        }
        self.year_month_day_cache.clear();
        self.display_names = None;
    }

    /// `DateCache::localTimeOffset`: the combined UTC and DST offset, in milliseconds, for a
    /// UTC time value (`UtcTime`) or a wall-clock time value (`LocalTime`).
    pub fn local_time_offset(&mut self, ms: i64, input: TimeType) -> LocalTimeOffset {
        let Self {
            caches, calendar, ..
        } = self;
        caches[type_index(input)].local_time_offset(ms, input, &mut |m, t| {
            calculate_local_time_offset(calendar, m, t)
        })
    }

    /// The offset ICU gives with no cache in between; [`Self::local_time_offset`] must agree
    /// with it except where a zone changes offset twice within 19 days.
    pub fn uncached_local_time_offset(&mut self, ms: f64, input: TimeType) -> LocalTimeOffset {
        calculate_local_time_offset(&mut self.calendar, ms, input)
    }

    /// `DateCache::localTimeToMS`: converts a wall-clock time value to UTC for
    /// [`TimeType::LocalTime`], and returns it unchanged for UTC.
    pub fn local_time_to_ms(&mut self, ms: f64, input: TimeType) -> f64 {
        calendar::local_time_to_ms(ms, input, |m, t| self.local_time_offset(m, t))
    }

    /// `DateCache::gregorianDateTimeToMS`: the time value for calendar fields read in `input`
    /// time. The result is not clipped.
    pub fn gregorian_date_time_to_ms(
        &mut self,
        fields: GregorianDateTimeFields,
        input: TimeType,
    ) -> f64 {
        calendar::gregorian_date_time_to_ms(fields, input, |m, t| self.local_time_offset(m, t))
    }

    /// `DateCache::msToGregorianDateTime`: the calendar fields of a UTC time value, read in
    /// `output` time. For local time it carries the offset and the DST flag. An invalid value
    /// (see [`PlainGregorianDateTime::is_valid`]) for NaN or a value too far outside the range.
    pub fn ms_to_gregorian_date_time(
        &mut self,
        ms: f64,
        output: TimeType,
    ) -> PlainGregorianDateTime {
        let Self {
            caches,
            calendar,
            year_month_day_cache,
            ..
        } = self;
        calendar::compute_gregorian_date_time(
            ms,
            output,
            |m, t| {
                caches[type_index(t)].local_time_offset(m, t, &mut |m, t| {
                    calculate_local_time_offset(calendar, m, t)
                })
            },
            year_month_day_cache,
        )
    }

    /// The multi-argument `Date` constructor, `new Date(year, month, ...)`, for arguments
    /// already converted with `ToNumber`: see [`calendar::milliseconds_from_components`]. The
    /// fields are read as local time if `input` is [`TimeType::LocalTime`].
    pub fn date_from_components(&mut self, args: &[f64], input: TimeType) -> f64 {
        calendar::milliseconds_from_components(args, input, |m, t| self.local_time_offset(m, t))
    }

    /// `DateCache::parseDate`: a time value from a date string, or NaN. Tries the ES5 format
    /// and then the legacy formats; a string with no zone is read in this cache's zone. Not
    /// clipped; see [`Self::date_parse`].
    pub fn parse_date(&mut self, date: &[u16]) -> f64 {
        date_legacy::parse_date(date, |m, t| self.local_time_offset(m, t))
    }

    /// `Date.parse`: [`Self::parse_date`] followed by `timeClip`.
    pub fn date_parse(&mut self, date: &[u16]) -> f64 {
        time_clip(self.parse_date(date))
    }

    /// `DateCache::timeZoneDisplayName`: the long name of the zone, standard or daylight, such
    /// as "Eastern Standard Time", or `None` if ICU has none.
    pub fn time_zone_display_name(&mut self, daylight: bool) -> Option<&str> {
        if self.display_names.is_none() {
            let names = [false, true].map(|dst| self.calendar.display_name(dst, &self.locale));
            self.display_names = Some(names);
        }
        self.display_names.as_ref()?[usize::from(daylight)].as_deref()
    }

    /// `Date.prototype.toString`: `Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal
    /// Time)`, or `Invalid Date`.
    pub fn to_date_time_string(&mut self, ms: f64) -> String {
        self.format(ms, Format::DateAndTime)
    }

    /// `Date.prototype.toDateString`: `Thu Jan 01 1970`.
    pub fn to_date_string(&mut self, ms: f64) -> String {
        self.format(ms, Format::Date)
    }

    /// `Date.prototype.toTimeString`: `00:00:00 GMT+0000 (Coordinated Universal Time)`.
    pub fn to_time_string(&mut self, ms: f64) -> String {
        self.format(ms, Format::Time)
    }

    fn format(&mut self, ms: f64, format: Format) -> String {
        let t = self.ms_to_gregorian_date_time(ms, TimeType::LocalTime);
        if !t.is_valid() {
            return "Invalid Date".to_owned();
        }
        let name = if format.has_time() {
            self.time_zone_display_name(t.is_dst()).map(str::to_owned)
        } else {
            None
        };
        format_local(t, format, name.as_deref())
    }
}

/// `DateTimeFormat` of `DateConversion.h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Date,
    Time,
    DateAndTime,
}

impl Format {
    const fn has_date(self) -> bool {
        matches!(self, Self::Date | Self::DateAndTime)
    }

    const fn has_time(self) -> bool {
        matches!(self, Self::Time | Self::DateAndTime)
    }
}

/// `formatDateTime` for the local (not `asUTCVariant`) form.
fn format_local(t: PlainGregorianDateTime, format: Format, zone_name: Option<&str>) -> String {
    let mut out = String::with_capacity(64);
    if format.has_date() {
        // `WEEKDAY_NAME` starts on Monday and `week_day` on Sunday.
        let weekday = WEEKDAY_NAME[((t.week_day() + 6) % 7) as usize];
        let month = MONTH_NAME[t.month() as usize];
        let year = t.year();
        let sign = if year < 0 { "-" } else { "" };
        out.push_str(&format!(
            "{} {} {:02} {sign}{:04}",
            &weekday[..3],
            &month[..3],
            t.month_day(),
            year.unsigned_abs(),
        ));
    }
    if format.has_date() && format.has_time() {
        out.push(' ');
    }
    if format.has_time() {
        let offset = t.utc_offset_in_minute();
        let sign = if offset < 0 { '-' } else { '+' };
        let offset = offset.unsigned_abs();
        out.push_str(&format!(
            "{:02}:{:02}:{:02} GMT{sign}{:02}{:02}",
            t.hour(),
            t.minute(),
            t.second(),
            offset / 60,
            offset % 60,
        ));
        if let Some(name) = zone_name.filter(|name| !name.is_empty()) {
            out.push_str(&format!(" ({name})"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// LocalDate: the local half of the Date prototype.
// ---------------------------------------------------------------------------

/// The fields a setter rebuilds the time value from, `BrokenDownDate` in `DatePrototype.cpp`.
/// Wider than a [`PlainGregorianDateTime`]: the year and month hold whatever the caller passed
/// (as an `int`) until the calendar arithmetic carries them.
#[derive(Clone, Copy, Debug, Default)]
struct BrokenDownDate {
    year: i32,
    month: i32,
    month_day: i32,
    hour: i32,
    minute: i32,
    second: i32,
}

impl BrokenDownDate {
    fn new(t: PlainGregorianDateTime) -> Self {
        Self {
            year: t.year(),
            month: t.month(),
            month_day: t.month_day(),
            hour: t.hour(),
            minute: t.minute(),
            second: t.second(),
        }
    }

    fn to_time_value(self, ms: f64, cache: &mut DateCache, input: TimeType) -> f64 {
        cache.gregorian_date_time_to_ms(
            GregorianDateTimeFields {
                year: self.year,
                month: self.month,
                month_day: self.month_day,
                hour: self.hour,
                minute: self.minute,
                second: self.second,
                milliseconds: ms,
            },
            input,
        )
    }
}

/// `fillStructuresUsingTimeArgs`; the same as the UTC one in [`crate::date_utc`], whose copy is
/// private to that module.
fn fill_structures_using_time_args(
    args: &[f64],
    max_args: usize,
    ms: &mut f64,
    t: &mut BrokenDownDate,
) -> bool {
    let mut milliseconds = 0.0;
    let mut idx = 0;
    let num_args = args.len().min(max_args);
    if max_args >= 4 && idx < num_args {
        t.hour = 0;
        milliseconds += args[idx].trunc() * MS_PER_HOUR;
        idx += 1;
    }
    if max_args >= 3 && idx < num_args {
        t.minute = 0;
        milliseconds += args[idx].trunc() * MS_PER_MINUTE;
        idx += 1;
    }
    if max_args >= 2 && idx < num_args {
        t.second = 0;
        milliseconds += args[idx].trunc() * MS_PER_SECOND;
        idx += 1;
    }
    if idx < num_args {
        milliseconds += args[idx].trunc();
    } else {
        milliseconds += *ms;
    }
    *ms = milliseconds;
    milliseconds.is_finite()
}

/// `fillStructuresUsingDateArgs`; see [`fill_structures_using_time_args`].
fn fill_structures_using_date_args(
    args: &[f64],
    max_args: usize,
    ms: &mut f64,
    t: &mut BrokenDownDate,
) -> bool {
    let mut ok = true;
    let mut idx = 0;
    let num_args = args.len().min(max_args);
    let max_year = f64::from(calendar::ms_to_year(MAX_ECMASCRIPT_TIME));
    if max_args >= 3 && idx < num_args {
        let years = args[idx].trunc();
        idx += 1;
        ok = ok && years.is_finite() && years.abs() <= max_year;
        t.year = to_int32(years);
    }
    if max_args >= 2 && idx < num_args {
        let months = args[idx].trunc();
        idx += 1;
        ok = ok && months.is_finite() && (months / 12.0).abs() <= max_year;
        t.month = to_int32(months);
    }
    if idx < num_args {
        let days = args[idx].trunc();
        ok = ok && days.is_finite();
        t.month_day = 0;
        *ms += days * MS_PER_DAY;
    }
    ok
}

/// A `Date` object's local behaviour: its time value, with the getters and setters that read
/// and write it in a [`DateCache`]'s time zone. The UTC ones are [`crate::date_utc::UtcDate`].
///
/// As there, callers do the `this` check and `ToNumber` of the arguments, and setters return
/// the new time value and store it.
#[derive(Clone, Copy, Debug)]
pub struct LocalDate {
    time: f64,
}

impl LocalDate {
    /// An object holding `time` exactly, as `setInternalNumber` does.
    #[must_use]
    pub const fn new(time: f64) -> Self {
        Self { time }
    }

    /// `getTime` and `valueOf`.
    #[must_use]
    pub const fn get_time(self) -> f64 {
        self.time
    }

    fn fields(self, cache: &mut DateCache) -> Option<PlainGregorianDateTime> {
        let t = cache.ms_to_gregorian_date_time(self.time, TimeType::LocalTime);
        t.is_valid().then_some(t)
    }

    fn field(self, cache: &mut DateCache, get: impl FnOnce(PlainGregorianDateTime) -> i32) -> f64 {
        self.fields(cache).map_or(f64::NAN, |t| f64::from(get(t)))
    }

    /// `getFullYear`.
    pub fn get_full_year(self, cache: &mut DateCache) -> f64 {
        self.field(cache, PlainGregorianDateTime::year)
    }

    /// `getMonth`, from 0.
    pub fn get_month(self, cache: &mut DateCache) -> f64 {
        self.field(cache, PlainGregorianDateTime::month)
    }

    /// `getDate`, from 1.
    pub fn get_date(self, cache: &mut DateCache) -> f64 {
        self.field(cache, PlainGregorianDateTime::month_day)
    }

    /// `getDay`, 0 for Sunday.
    pub fn get_day(self, cache: &mut DateCache) -> f64 {
        self.field(cache, PlainGregorianDateTime::week_day)
    }

    /// `getHours`.
    pub fn get_hours(self, cache: &mut DateCache) -> f64 {
        self.field(cache, PlainGregorianDateTime::hour)
    }

    /// `getMinutes`.
    pub fn get_minutes(self, cache: &mut DateCache) -> f64 {
        self.field(cache, PlainGregorianDateTime::minute)
    }

    /// `getSeconds`.
    pub fn get_seconds(self, cache: &mut DateCache) -> f64 {
        self.field(cache, PlainGregorianDateTime::second)
    }

    /// `getMilliseconds`: zone offsets are whole seconds, so this is the UTC value.
    #[must_use]
    pub fn get_milliseconds(self) -> f64 {
        if self.time.is_nan() {
            return f64::NAN;
        }
        let secs = (self.time / MS_PER_SECOND).floor();
        f64::from((self.time - secs * MS_PER_SECOND) as i32)
    }

    /// `getTimezoneOffset`: minutes to add to local time to get UTC; positive west of UTC.
    pub fn get_timezone_offset(self, cache: &mut DateCache) -> f64 {
        self.field(cache, |t| -t.utc_offset_in_minute())
    }

    /// `getYear` (Annex B): the year minus 1900.
    pub fn get_year(self, cache: &mut DateCache) -> f64 {
        self.field(cache, |t| t.year() - 1900)
    }

    /// `setTime`: stores and returns `timeClip(time)`.
    pub fn set_time(&mut self, time: f64) -> f64 {
        self.time = time_clip(time);
        self.time
    }

    /// `setNewValueFromTimeArgs`: the body of `setMilliseconds` (1), `setSeconds` (2),
    /// `setMinutes` (3) and `setHours` (4).
    fn set_from_time_args(&mut self, cache: &mut DateCache, args: &[f64], max_args: usize) -> f64 {
        if args.is_empty() {
            self.time = f64::NAN;
            return f64::NAN;
        }
        if self.time.is_nan() {
            return f64::NAN;
        }
        let secs = (self.time / MS_PER_SECOND).floor();
        let mut ms = self.time - secs * MS_PER_SECOND;
        let Some(fields) = self.fields(cache) else {
            return f64::NAN;
        };
        let mut broken = BrokenDownDate::new(fields);
        if !fill_structures_using_time_args(args, max_args, &mut ms, &mut broken) {
            self.time = f64::NAN;
            return f64::NAN;
        }
        self.time = time_clip(broken.to_time_value(ms, cache, TimeType::LocalTime));
        self.time
    }

    /// `setNewValueFromDateArgs`: the body of `setDate` (1), `setMonth` (2) and
    /// `setFullYear` (3).
    fn set_from_date_args(&mut self, cache: &mut DateCache, args: &[f64], max_args: usize) -> f64 {
        if args.is_empty() {
            self.time = f64::NAN;
            return f64::NAN;
        }
        let mut ms = 0.0;
        let mut broken;
        if max_args == 3 && self.time.is_nan() {
            // `setFullYear` on an invalid date starts from +0, read in UTC.
            broken = BrokenDownDate::new(cache.ms_to_gregorian_date_time(0.0, TimeType::UtcTime));
        } else {
            ms = self.time - (self.time / MS_PER_SECOND).floor() * MS_PER_SECOND;
            let Some(fields) = self.fields(cache) else {
                return f64::NAN;
            };
            broken = BrokenDownDate::new(fields);
        }
        if !fill_structures_using_date_args(args, max_args, &mut ms, &mut broken) {
            self.time = f64::NAN;
            return f64::NAN;
        }
        self.time = time_clip(broken.to_time_value(ms, cache, TimeType::LocalTime));
        self.time
    }

    /// `setMilliseconds(ms)`.
    pub fn set_milliseconds(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        self.set_from_time_args(cache, args, 1)
    }

    /// `setSeconds(sec [, ms])`.
    pub fn set_seconds(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        self.set_from_time_args(cache, args, 2)
    }

    /// `setMinutes(min [, sec [, ms]])`.
    pub fn set_minutes(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        self.set_from_time_args(cache, args, 3)
    }

    /// `setHours(hour [, min [, sec [, ms]]])`.
    pub fn set_hours(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        self.set_from_time_args(cache, args, 4)
    }

    /// `setDate(date)`.
    pub fn set_date(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        self.set_from_date_args(cache, args, 1)
    }

    /// `setMonth(month [, date])`.
    pub fn set_month(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        self.set_from_date_args(cache, args, 2)
    }

    /// `setFullYear(year [, month [, date]])`.
    pub fn set_full_year(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        self.set_from_date_args(cache, args, 3)
    }

    /// `setYear` (Annex B): years 0 to 99 mean 1900 to 1999; an invalid date starts from +0.
    pub fn set_year(&mut self, cache: &mut DateCache, args: &[f64]) -> f64 {
        let Some(&year) = args.first() else {
            self.time = f64::NAN;
            return f64::NAN;
        };
        let mut ms = 0.0;
        let mut broken;
        if self.time.is_nan() {
            broken = BrokenDownDate::new(cache.ms_to_gregorian_date_time(0.0, TimeType::UtcTime));
        } else {
            let secs = (self.time / MS_PER_SECOND).floor();
            ms = self.time - secs * MS_PER_SECOND;
            // A valid date always decomposes; the original reads the result unchecked.
            broken = BrokenDownDate::new(
                cache.ms_to_gregorian_date_time(self.time, TimeType::LocalTime),
            );
        }
        let year = year.trunc();
        if !year.is_finite() || year.abs() > f64::from(calendar::ms_to_year(MAX_ECMASCRIPT_TIME)) {
            self.time = f64::NAN;
            return f64::NAN;
        }
        broken.year = to_int32(if (0.0..=99.0).contains(&year) {
            year + 1900.0
        } else {
            year
        });
        self.time = time_clip(broken.to_time_value(ms, cache, TimeType::LocalTime));
        self.time
    }
}

#[cfg(test)]
mod tests;
