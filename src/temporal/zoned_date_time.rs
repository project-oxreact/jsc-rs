// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Pure Temporal time-zone identity, offset/transition resolution, and
//! `Temporal.ZonedDateTime` operations backed by `crate::intl::services` and
//! `crate::date_zone` (when compiled with `system-icu`).
//!
//! Adapted from WebKit revision `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`:
//! * `Source/JavaScriptCore/runtime/TemporalZonedDateTime.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalZonedDateTimeConstructor.cpp`
//! * `Source/JavaScriptCore/runtime/TemporalZonedDateTimePrototype.cpp`
//! * `Source/JavaScriptCore/runtime/temporal/core/ZonedDateTimeCore.cpp`

// ---------------------------------------------------------------------------
// Retained WebKit notices from revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
// ---------------------------------------------------------------------------
//
// ===== Source/JavaScriptCore/runtime/TemporalZonedDateTime{,Constructor,Prototype}.cpp =====
// ===== Source/JavaScriptCore/runtime/temporal/core/ZonedDateTimeCore.cpp =====
// Copyright (C) 2021-2026 Apple Inc. All rights reserved.
// Copyright (C) 2021-2022 Igalia S.L. All rights reserved.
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
// THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
// AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
// THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
// THE POSSIBILITY OF SUCH DAMAGE.
// ===== end of retained notices =====

use super::duration::DifferenceSettings;
use super::instant::{ExactTime, Precision, RoundingMode, TimeUnit};
#[cfg(feature = "system-icu")]
use super::iso::NS_PER_MILLISECOND;
use super::iso::{
    NS_PER_DAY, NS_PER_HOUR, NS_PER_MINUTE, NS_PER_SECOND, add_days_to_iso_date, format_iso_date,
    get_utc_epoch_nanoseconds,
};
use super::plain_date_time::PlainDateTime;
use super::{
    CalendarId, Duration, PlainDate, PlainTime, ShowCalendarName, TemporalError, TemporalUnit,
};
use crate::calendar;
use crate::intl::services::{NamedZone, named_zone};

/// Validated Temporal time zone identifier (either a known IANA zone or a minute-precision UTC offset).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeZoneId {
    Named(NamedZone),
    Offset(i64),
}

impl TimeZoneId {
    pub(crate) fn from_named(name: &str) -> Option<Self> {
        named_zone(name).map(Self::Named)
    }

    pub(crate) const fn from_offset_ns(offset_ns: i64) -> Self {
        Self::Offset(offset_ns)
    }

    /// Canonical identifier returned by `timeZoneId` and bracket annotations.
    pub(crate) fn id_string(self) -> String {
        match self {
            Self::Named(zone) => zone.identifier.to_owned(),
            Self::Offset(ns) => format_offset_minute_canonical(ns),
        }
    }

    /// `TimeZoneEquals(tz1, tz2)` using primary IANA names.
    pub(crate) fn equals(self, other: Self) -> bool {
        match (self, other) {
            (Self::Named(a), Self::Named(b)) => a.primary == b.primary,
            (Self::Offset(a), Self::Offset(b)) => a == b,
            _ => false,
        }
    }
}

/// Disambiguation option for wall-clock gaps and folds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Disambiguation {
    #[default]
    Compatible,
    Earlier,
    Later,
    Reject,
}

impl Disambiguation {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "compatible" => Ok(Self::Compatible),
            "earlier" => Ok(Self::Earlier),
            "later" => Ok(Self::Later),
            "reject" => Ok(Self::Reject),
            _ => Err(TemporalError::range(
                "disambiguation must be \"compatible\", \"earlier\", \"later\", or \"reject\"",
            )),
        }
    }
}

/// Offset disambiguation option for `ZonedDateTime.from` / `with`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OffsetDisambiguation {
    #[default]
    Reject,
    Prefer,
    Use,
    Ignore,
}

impl OffsetDisambiguation {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "reject" => Ok(Self::Reject),
            "prefer" => Ok(Self::Prefer),
            "use" => Ok(Self::Use),
            "ignore" => Ok(Self::Ignore),
            _ => Err(TemporalError::range(
                "offset must be \"prefer\", \"use\", \"ignore\", or \"reject\"",
            )),
        }
    }
}

/// Source offset behaviour for `InterpretISODateTimeOffset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OffsetBehaviour {
    Option,
    Exact,
    Wall,
}

/// Offset matching precision for `InterpretISODateTimeOffset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MatchBehaviour {
    MatchExactly,
    MatchMinutes,
}

/// Whether `InterpretISODateTimeOffset` starts from start-of-day (date-only string).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartOfDayMode {
    StartOfDay,
    ExplicitTime,
}

/// `offset` display option for `Temporal.ZonedDateTime.prototype.toString`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ShowOffset {
    #[default]
    Auto,
    Never,
}

impl ShowOffset {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "auto" => Ok(Self::Auto),
            "never" => Ok(Self::Never),
            _ => Err(TemporalError::range("offset must be \"auto\" or \"never\"")),
        }
    }
}

/// `timeZoneName` display option for `Temporal.ZonedDateTime.prototype.toString`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ShowTimeZoneName {
    #[default]
    Auto,
    Never,
    Critical,
}

impl ShowTimeZoneName {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "auto" => Ok(Self::Auto),
            "never" => Ok(Self::Never),
            "critical" => Ok(Self::Critical),
            _ => Err(TemporalError::range(
                "timeZoneName must be \"auto\", \"never\", or \"critical\"",
            )),
        }
    }
}

/// Direction for `Temporal.ZonedDateTime.prototype.getTimeZoneTransition`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransitionDir {
    Next,
    Previous,
}

impl TransitionDir {
    pub(crate) fn parse(s: &str) -> Result<Self, TemporalError> {
        match s {
            "next" => Ok(Self::Next),
            "previous" => Ok(Self::Previous),
            _ => Err(TemporalError::range(
                "direction must be \"next\" or \"previous\"",
            )),
        }
    }
}

/// Direction for `Temporal.ZonedDateTime.prototype.until` vs `since`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZdtDiffOp {
    Until,
    Since,
}

/// Validated `Temporal.ZonedDateTime` (`[[EpochNanoseconds]]`, `[[TimeZone]]`, `[[Calendar]]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ZonedDateTime {
    pub(crate) exact: ExactTime,
    pub(crate) time_zone: TimeZoneId,
    pub(crate) calendar: CalendarId,
}

/// Formats a canonical minute-precision offset time zone ID (`-00:00` normalizes to `+00:00`).
pub(crate) fn format_offset_minute_canonical(offset_ns: i64) -> String {
    let sign = if offset_ns < 0 { '-' } else { '+' };
    let total_minutes = offset_ns.unsigned_abs() / (NS_PER_MINUTE as u64);
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    format!("{sign}{hours:02}:{minutes:02}")
}

/// `FormatUTCOffsetNanoseconds` for `Temporal.ZonedDateTime.prototype.offset`.
pub(crate) fn format_offset_nanoseconds(offset_ns: i64) -> String {
    let sign = if offset_ns < 0 { '-' } else { '+' };
    let abs_ns = offset_ns.unsigned_abs();
    let sub_ns = abs_ns % (NS_PER_SECOND as u64);
    let total_sec = abs_ns / (NS_PER_SECOND as u64);
    let sec = total_sec % 60;
    let total_min = total_sec / 60;
    let min = total_min % 60;
    let hour = total_min / 60;
    if sec == 0 && sub_ns == 0 {
        return format!("{sign}{hour:02}:{min:02}");
    }
    if sub_ns == 0 {
        return format!("{sign}{hour:02}:{min:02}:{sec:02}");
    }
    let frac = format!("{sub_ns:09}");
    let trimmed = frac.trim_end_matches('0');
    format!("{sign}{hour:02}:{min:02}:{sec:02}.{trimmed}")
}

/// `FormatDateTimeUTCOffsetRounded` (rounded to nearest minute).
pub(crate) fn format_offset_rounded(offset_ns: i64) -> String {
    let ns_per_min = NS_PER_MINUTE as u64;
    let sign = if offset_ns < 0 { '-' } else { '+' };
    let abs_ns = offset_ns.unsigned_abs();
    let total_minutes = (abs_ns + ns_per_min / 2) / ns_per_min;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    format!("{sign}{hours:02}:{minutes:02}")
}

fn round_offset_to_minute_ns(offset_ns: i64) -> i64 {
    let ns_per_min = NS_PER_MINUTE as u64;
    let abs_ns = offset_ns.unsigned_abs();
    let total_minutes = (abs_ns + ns_per_min / 2) / ns_per_min;
    let mag = (total_minutes * ns_per_min) as i64;
    if offset_ns < 0 { -mag } else { mag }
}

#[cfg(feature = "system-icu")]
fn with_zone_cache<T>(
    primary: &'static str,
    f: impl FnOnce(&mut crate::date_zone::DateCache) -> Result<T, TemporalError>,
) -> Result<T, TemporalError> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local! {
        static CACHES: RefCell<HashMap<&'static str, crate::date_zone::DateCache>> =
            RefCell::new(HashMap::new());
    }
    CACHES.with(|cell| {
        let mut map = cell.borrow_mut();
        if !map.contains_key(primary) {
            let cache = crate::date_zone::DateCache::new(primary).map_err(|err| {
                TemporalError::range(format!("time zone '{primary}' unavailable: {err}"))
            })?;
            map.insert(primary, cache);
        }
        let cache = map
            .get_mut(primary)
            .ok_or_else(|| TemporalError::range("time zone cache lookup failed"))?;
        f(cache)
    })
}

/// `GetOffsetNanosecondsFor(timeZone, epochNs)`.
pub(crate) fn offset_nanoseconds_for(
    tz: TimeZoneId,
    exact: ExactTime,
) -> Result<i64, TemporalError> {
    match tz {
        TimeZoneId::Offset(ns) => Ok(ns),
        TimeZoneId::Named(zone) if zone.primary == "UTC" => Ok(0),
        TimeZoneId::Named(zone) => {
            #[cfg(feature = "system-icu")]
            {
                let epoch_ms = exact.0.div_euclid(NS_PER_MILLISECOND) as i64;
                with_zone_cache(zone.primary, |cache| {
                    let offset_ms = cache.offset_at(epoch_ms).ok_or_else(|| {
                        TemporalError::range(format!(
                            "unable to resolve offset for time zone '{}'",
                            zone.identifier
                        ))
                    })?;
                    Ok(i64::from(offset_ms) * (NS_PER_MILLISECOND as i64))
                })
            }
            #[cfg(not(feature = "system-icu"))]
            {
                let _ = exact;
                Err(TemporalError::range(format!(
                    "IANA time zone '{}' requires the system-icu feature",
                    zone.identifier
                )))
            }
        }
    }
}

/// `GetPossibleEpochNanoseconds(timeZone, isoDateTime)`.
pub(crate) fn possible_instants_for(
    tz: TimeZoneId,
    date: PlainDate,
    time: PlainTime,
) -> Result<Vec<ExactTime>, TemporalError> {
    let wall_ns = get_utc_epoch_nanoseconds(date, time);
    match tz {
        TimeZoneId::Offset(offset_ns) => {
            let exact = ExactTime::from_epoch_nanoseconds(wall_ns - i128::from(offset_ns))?;
            Ok(vec![exact])
        }
        TimeZoneId::Named(zone) if zone.primary == "UTC" => {
            let exact = ExactTime::from_epoch_nanoseconds(wall_ns)?;
            Ok(vec![exact])
        }
        TimeZoneId::Named(zone) => {
            #[cfg(feature = "system-icu")]
            {
                let wall_ms = wall_ns.div_euclid(NS_PER_MILLISECOND) as i64;
                let sub_ms_ns = wall_ns.rem_euclid(NS_PER_MILLISECOND);
                let instants_ms = with_zone_cache(zone.primary, |cache| {
                    cache.possible_instants(wall_ms).ok_or_else(|| {
                        TemporalError::range(format!(
                            "unable to resolve local time for time zone '{}'",
                            zone.identifier
                        ))
                    })
                })?;
                let mut out = Vec::with_capacity(instants_ms.len());
                for ms in instants_ms {
                    let ns = i128::from(ms) * NS_PER_MILLISECOND + sub_ms_ns;
                    let exact = ExactTime::from_epoch_nanoseconds(ns)?;
                    out.push(exact);
                }
                Ok(out)
            }
            #[cfg(not(feature = "system-icu"))]
            {
                Err(TemporalError::range(format!(
                    "IANA time zone '{}' requires the system-icu feature",
                    zone.identifier
                )))
            }
        }
    }
}

/// `GetISODateTimeFor(timeZone, epochNs)`.
pub(crate) fn get_iso_date_time_for(
    tz: TimeZoneId,
    exact: ExactTime,
    calendar: CalendarId,
) -> Result<PlainDateTime, TemporalError> {
    let offset_ns = offset_nanoseconds_for(tz, exact)?;
    let wall_ns = exact.0 + i128::from(offset_ns);
    let epoch_days = wall_ns.div_euclid(NS_PER_DAY) as i32;
    let subday_ns = wall_ns.rem_euclid(NS_PER_DAY);
    let (year, month0, day) = calendar::year_month_day_from_days(epoch_days);
    let date = PlainDate::new_unchecked(year, (month0 + 1) as u8, day as u8, calendar);
    let time = PlainTime::from_subday_ns(subday_ns);
    Ok(PlainDateTime { date, time })
}

/// `DisambiguatePossibleEpochNanoseconds` + `GetEpochNanosecondsFor`.
pub(crate) fn get_epoch_nanoseconds_for(
    tz: TimeZoneId,
    date: PlainDate,
    time: PlainTime,
    disambiguation: Disambiguation,
) -> Result<ExactTime, TemporalError> {
    let possible = possible_instants_for(tz, date, time)?;
    if let [only] = possible.as_slice() {
        return Ok(*only);
    }
    if possible.len() > 1 {
        return match disambiguation {
            Disambiguation::Earlier | Disambiguation::Compatible => Ok(possible[0]),
            Disambiguation::Later => Ok(possible[possible.len() - 1]),
            Disambiguation::Reject => Err(TemporalError::range(
                "ambiguous local time rejected by disambiguation option",
            )),
        };
    }

    // Gap (0 possible instants).
    if disambiguation == Disambiguation::Reject {
        return Err(TemporalError::range(
            "non-existent local time rejected by disambiguation option",
        ));
    }
    let wall_ns = get_utc_epoch_nanoseconds(date, time);
    let day_before = ExactTime::from_epoch_nanoseconds(wall_ns - NS_PER_DAY)
        .unwrap_or(ExactTime(super::instant::MIN_EPOCH_NS));
    let day_after = ExactTime::from_epoch_nanoseconds(wall_ns + NS_PER_DAY)
        .unwrap_or(ExactTime(super::instant::MAX_EPOCH_NS));
    let offset_before = offset_nanoseconds_for(tz, day_before)?;
    let offset_after = offset_nanoseconds_for(tz, day_after)?;
    let gap_ns = i128::from(offset_after) - i128::from(offset_before);
    let shifted_wall = match disambiguation {
        Disambiguation::Earlier => wall_ns - gap_ns,
        Disambiguation::Compatible | Disambiguation::Later => wall_ns + gap_ns,
        Disambiguation::Reject => {
            return Err(TemporalError::range(
                "non-existent local time rejected by disambiguation option",
            ));
        }
    };
    let shifted_days = shifted_wall.div_euclid(NS_PER_DAY) as i32;
    let shifted_subday = shifted_wall.rem_euclid(NS_PER_DAY);
    let (y, m0, d) = calendar::year_month_day_from_days(shifted_days);
    let shifted_date = PlainDate::new_unchecked(y, (m0 + 1) as u8, d as u8, date.calendar);
    let shifted_time = PlainTime::from_subday_ns(shifted_subday);
    let shifted_possible = possible_instants_for(tz, shifted_date, shifted_time)?;
    if !shifted_possible.is_empty() {
        return match disambiguation {
            Disambiguation::Earlier => Ok(shifted_possible[0]),
            _ => Ok(shifted_possible[shifted_possible.len() - 1]),
        };
    }
    let fallback_offset = match disambiguation {
        Disambiguation::Earlier => offset_before,
        _ => offset_after,
    };
    ExactTime::from_epoch_nanoseconds(wall_ns - i128::from(fallback_offset))
}

/// `GetStartOfDay(timeZone, isoDate)`.
pub(crate) fn get_start_of_day(
    tz: TimeZoneId,
    date: PlainDate,
) -> Result<ExactTime, TemporalError> {
    let possible = possible_instants_for(tz, date, PlainTime::MIDNIGHT)?;
    if let Some(&first) = possible.first() {
        return Ok(first);
    }
    // Midnight falls inside a gap: find the transition that starts the day.
    #[cfg(feature = "system-icu")]
    if let TimeZoneId::Named(zone) = tz
        && zone.primary != "UTC"
    {
        let wall_ns = get_utc_epoch_nanoseconds(date, PlainTime::MIDNIGHT);
        let search_ms = (wall_ns - NS_PER_DAY).div_euclid(NS_PER_MILLISECOND) as i64;
        let trans_ms = with_zone_cache(zone.primary, |cache| {
            let mut cursor = search_ms;
            for _ in 0..4 {
                let Some(next_ms) = cache.transition(cursor, true).map_err(|err| {
                    TemporalError::range(format!("time zone transition lookup failed: {err}"))
                })?
                else {
                    return Ok(None);
                };
                if let Some(off_ms) = cache.offset_at(next_ms) {
                    let local_ns = (i128::from(next_ms) + i128::from(off_ms)) * NS_PER_MILLISECOND;
                    let epoch_days = local_ns.div_euclid(NS_PER_DAY) as i32;
                    let (y, m0, d) = calendar::year_month_day_from_days(epoch_days);
                    if y == date.year && (m0 + 1) as u8 == date.month && d as u8 == date.day {
                        return Ok(Some(next_ms));
                    }
                }
                cursor = next_ms;
            }
            Ok(None)
        })?;
        if let Some(ms) = trans_ms {
            return ExactTime::from_epoch_nanoseconds(i128::from(ms) * NS_PER_MILLISECOND);
        }
    }
    get_epoch_nanoseconds_for(tz, date, PlainTime::MIDNIGHT, Disambiguation::Compatible)
}

/// `InterpretISODateTimeOffset` (`ZonedDateTimeCore.cpp`).
#[allow(
    clippy::too_many_arguments,
    reason = "Direct port of TC39 InterpretISODateTimeOffset with explicit typed options"
)]
pub(crate) fn interpret_iso_date_time_offset(
    date: PlainDate,
    time: PlainTime,
    start_of_day_mode: StartOfDayMode,
    offset_behaviour: OffsetBehaviour,
    offset_ns: i64,
    match_behaviour: MatchBehaviour,
    tz: TimeZoneId,
    disambiguation: Disambiguation,
    offset_disambiguation: OffsetDisambiguation,
) -> Result<ExactTime, TemporalError> {
    if start_of_day_mode == StartOfDayMode::StartOfDay {
        return get_start_of_day(tz, date);
    }
    let wall_ns = get_utc_epoch_nanoseconds(date, time);
    if offset_behaviour == OffsetBehaviour::Wall
        || (offset_behaviour == OffsetBehaviour::Option
            && offset_disambiguation == OffsetDisambiguation::Ignore)
    {
        return get_epoch_nanoseconds_for(tz, date, time, disambiguation);
    }
    if offset_behaviour == OffsetBehaviour::Exact
        || (offset_behaviour == OffsetBehaviour::Option
            && offset_disambiguation == OffsetDisambiguation::Use)
    {
        return ExactTime::from_epoch_nanoseconds(wall_ns - i128::from(offset_ns));
    }
    // OffsetBehaviour::Option + OffsetDisambiguation::{Prefer, Reject}.
    // Matching an explicit offset requires a representable ISO day before
    // applying that offset. Use floor division at the negative epoch edge.
    let day = wall_ns.div_euclid(NS_PER_DAY);
    if !(-100_000_000..=100_000_000).contains(&day) {
        return Err(TemporalError::range(
            "wall-clock date outside the supported range",
        ));
    }
    let possible = possible_instants_for(tz, date, time)?;
    for candidate in &possible {
        let candidate_offset = offset_nanoseconds_for(tz, *candidate)?;
        let matches = match match_behaviour {
            MatchBehaviour::MatchExactly => candidate_offset == offset_ns,
            MatchBehaviour::MatchMinutes => {
                round_offset_to_minute_ns(candidate_offset) == offset_ns
            }
        };
        if matches {
            return Ok(*candidate);
        }
    }
    if offset_disambiguation == OffsetDisambiguation::Prefer {
        return get_epoch_nanoseconds_for(tz, date, time, disambiguation);
    }
    Err(TemporalError::range(
        "offset does not match time zone for Temporal.ZonedDateTime",
    ))
}

/// `GetTimeZoneTransition` (`ZonedDateTime.prototype.getTimeZoneTransition`).
pub(crate) fn get_time_zone_transition(
    zdt: ZonedDateTime,
    dir: TransitionDir,
) -> Result<Option<ZonedDateTime>, TemporalError> {
    match zdt.time_zone {
        TimeZoneId::Offset(_) => Ok(None),
        TimeZoneId::Named(zone) if zone.primary == "UTC" => Ok(None),
        TimeZoneId::Named(zone) => {
            #[cfg(feature = "system-icu")]
            {
                let next = dir == TransitionDir::Next;
                let epoch_ms = if next {
                    zdt.exact.0.div_euclid(NS_PER_MILLISECOND) as i64
                } else {
                    // For Previous, strictly before exact_ns: if sub-ms > 0, floor_ms itself could be a transition.
                    let floor_ms = zdt.exact.0.div_euclid(NS_PER_MILLISECOND) as i64;
                    let rem = zdt.exact.0.rem_euclid(NS_PER_MILLISECOND);
                    if rem > 0 { floor_ms + 1 } else { floor_ms }
                };
                let trans_ms = with_zone_cache(zone.primary, |cache| {
                    let mut cursor = epoch_ms;
                    for _ in 0..64 {
                        let Some(candidate) = cache.transition(cursor, next).map_err(|err| {
                            TemporalError::range(format!(
                                "time zone transition lookup failed: {err}"
                            ))
                        })?
                        else {
                            return Ok(None);
                        };
                        let before = candidate.checked_sub(1).and_then(|t| cache.offset_at(t));
                        let after = cache.offset_at(candidate);
                        if before != after {
                            return Ok(Some(candidate));
                        }
                        if candidate == cursor {
                            return Ok(None);
                        }
                        cursor = candidate;
                    }
                    Ok(None)
                })?;
                let Some(ms) = trans_ms else {
                    return Ok(None);
                };
                let ns = i128::from(ms) * NS_PER_MILLISECOND;
                let Ok(exact) = ExactTime::from_epoch_nanoseconds(ns) else {
                    return Ok(None);
                };
                Ok(Some(ZonedDateTime {
                    exact,
                    time_zone: zdt.time_zone,
                    calendar: zdt.calendar,
                }))
            }
            #[cfg(not(feature = "system-icu"))]
            {
                let _ = dir;
                Err(TemporalError::range(format!(
                    "IANA time zone '{}' requires the system-icu feature",
                    zone.identifier
                )))
            }
        }
    }
}

impl ZonedDateTime {
    pub(crate) fn local_date_time(self) -> Result<PlainDateTime, TemporalError> {
        get_iso_date_time_for(self.time_zone, self.exact, self.calendar)
    }

    pub(crate) fn offset_nanoseconds(self) -> Result<i64, TemporalError> {
        offset_nanoseconds_for(self.time_zone, self.exact)
    }

    pub(crate) fn start_of_day(self) -> Result<Self, TemporalError> {
        let local = self.local_date_time()?;
        let start = get_start_of_day(self.time_zone, local.date)?;
        Ok(Self {
            exact: start,
            time_zone: self.time_zone,
            calendar: self.calendar,
        })
    }

    pub(crate) fn hours_in_day(self) -> Result<f64, TemporalError> {
        let local = self.local_date_time()?;
        let today = get_start_of_day(self.time_zone, local.date)?;
        let next_date = add_days_to_iso_date(local.date, 1).ok_or_else(|| {
            TemporalError::range("date time is out of range of ECMAScript representation")
        })?;
        let tomorrow = get_start_of_day(self.time_zone, next_date)?;
        let span_ns = tomorrow.0 - today.0;
        Ok((span_ns as f64) / (NS_PER_HOUR as f64))
    }

    pub(crate) fn equals(self, other: Self) -> bool {
        self.exact == other.exact
            && self.time_zone.equals(other.time_zone)
            && self.calendar == other.calendar
    }

    /// Exact differences use the instant. Larger units use local calendar days.
    pub(crate) fn difference(
        self,
        other: Self,
        settings: DifferenceSettings,
        diff_op: ZdtDiffOp,
    ) -> Result<Duration, TemporalError> {
        if self.calendar != other.calendar {
            return Err(TemporalError::range(
                "Temporal.ZonedDateTime calendars must match",
            ));
        }
        let is_time_unit = matches!(
            settings.largest_unit,
            TemporalUnit::Hour
                | TemporalUnit::Minute
                | TemporalUnit::Second
                | TemporalUnit::Millisecond
                | TemporalUnit::Microsecond
                | TemporalUnit::Nanosecond
        );
        if is_time_unit {
            let dur = self
                .exact
                .difference(other.exact, settings, diff_op == ZdtDiffOp::Since)?;
            return Ok(dur);
        }
        if !self.time_zone.equals(other.time_zone) {
            return Err(TemporalError::range(
                "Temporal.ZonedDateTime time zones must match when largestUnit is a date unit",
            ));
        }
        if self.exact == other.exact {
            return Ok(Duration::default());
        }
        use super::duration::{
            difference_zoned_date_time, round_relative_duration, temporal_duration_from_internal,
        };
        let mut diff = difference_zoned_date_time(
            self.exact,
            other.exact,
            self.time_zone,
            self.calendar,
            settings.largest_unit,
        )?;
        if settings.smallest_unit != TemporalUnit::Nanosecond || settings.rounding_increment != 1 {
            let start = self.local_date_time()?;
            diff = round_relative_duration(
                diff,
                self.exact.0,
                other.exact.0,
                start.date,
                start.time,
                settings.largest_unit,
                settings.rounding_increment,
                settings.smallest_unit,
                settings.rounding_mode,
                Some(self.time_zone),
            )?;
        }
        let result = temporal_duration_from_internal(diff, TemporalUnit::Hour)?;
        Ok(if diff_op == ZdtDiffOp::Since {
            result.negated()
        } else {
            result
        })
    }

    pub(crate) fn round(
        self,
        increment: u64,
        unit: TemporalUnit,
        mode: RoundingMode,
    ) -> Result<Self, TemporalError> {
        let local = self.local_date_time()?;
        let exact = if unit == TemporalUnit::Day {
            super::instant::validate_rounding_increment(increment, Some(1), true)?;
            let start = get_start_of_day(self.time_zone, local.date)?;
            let next = add_days_to_iso_date(local.date, 1).ok_or_else(|| {
                TemporalError::range("date time is out of range of ECMAScript representation")
            })?;
            let end = get_start_of_day(self.time_zone, next)?;
            if end.0 <= start.0 || self.exact.0 < start.0 {
                return Err(TemporalError::range("Invalid zoned day length"));
            }
            let rounded = super::instant::round_number_to_increment_i128(
                // A backward transition can repeat the previous local date
                // after the next midnight. It is still part of the earlier day.
                self.exact.0.min(end.0 - 1) - start.0,
                end.0 - start.0,
                mode,
            );
            ExactTime::from_epoch_nanoseconds(start.0 + rounded)?
        } else {
            let rounded = local.round(increment, unit, mode)?;
            interpret_iso_date_time_offset(
                rounded.date,
                rounded.time,
                StartOfDayMode::ExplicitTime,
                OffsetBehaviour::Option,
                self.offset_nanoseconds()?,
                MatchBehaviour::MatchExactly,
                self.time_zone,
                Disambiguation::Compatible,
                OffsetDisambiguation::Prefer,
            )?
        };
        Ok(Self { exact, ..self })
    }

    /// `TemporalZonedDateTimeToString`.
    #[allow(
        clippy::too_many_arguments,
        reason = "Direct port of TemporalZonedDateTimeToString formatting options"
    )]
    pub(crate) fn to_string_with_options(
        self,
        show_calendar: ShowCalendarName,
        show_offset: ShowOffset,
        show_time_zone: ShowTimeZoneName,
        precision: Precision,
        increment: u64,
        unit: TimeUnit,
        mode: RoundingMode,
    ) -> Result<String, TemporalError> {
        let rounded_exact = if precision != Precision::Auto {
            self.exact.round(increment, unit, mode)?
        } else {
            self.exact
        };
        let offset_ns = offset_nanoseconds_for(self.time_zone, rounded_exact)?;
        let local = get_iso_date_time_for(self.time_zone, rounded_exact, self.calendar)?;
        let mut out = format!(
            "{}T{}",
            format_iso_date(local.date),
            local.time.format_time(precision)
        );
        if show_offset == ShowOffset::Auto {
            out.push_str(&format_offset_rounded(offset_ns));
        }
        match show_time_zone {
            ShowTimeZoneName::Auto => {
                out.push('[');
                out.push_str(&self.time_zone.id_string());
                out.push(']');
            }
            ShowTimeZoneName::Critical => {
                out.push_str("[!");
                out.push_str(&self.time_zone.id_string());
                out.push(']');
            }
            ShowTimeZoneName::Never => {}
        }
        match show_calendar {
            ShowCalendarName::Auto => {
                if self.calendar != CalendarId::Iso8601 {
                    out.push_str(&format!("[u-ca={}]", self.calendar.as_str()));
                }
            }
            ShowCalendarName::Never => {}
            ShowCalendarName::Always => {
                out.push_str(&format!("[u-ca={}]", self.calendar.as_str()));
            }
            ShowCalendarName::Critical => {
                out.push_str(&format!("[!u-ca={}]", self.calendar.as_str()));
            }
        }
        Ok(out)
    }
}
