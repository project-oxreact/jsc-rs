// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the ICU-backed local time zones.
//!
//! The always-run tests (with the feature on) use the system ICU: they check hand-derived
//! offsets, gaps, overlaps and strings in the zones the task names, and the offset cache against
//! both a fake zone and ICU itself. They fail, rather than skip, if ICU cannot be loaded.
//!
//! The live differential tests are `#[ignore]`d. They run the same operations in the pinned
//! native `jsc` shell with `TZ` set to each zone and compare every result; they need two
//! environment variables, `NATIVE_JSC` (the shell) and `WEBKIT_RELEASE` (the build directory,
//! whose `lib` holds the shared library the shell loads):
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!     cargo test --features system-icu -- --include-ignored
//! ```
//!
//! Run explicitly, they fail, rather than skip, if either is missing, and the shell is killed if
//! it does not finish in two minutes. The shell uses the same system ICU as this module, so both
//! sides see the same time zone database.

use super::*;
use crate::date_utc::date_utc;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MAX: f64 = 8.64e15;
const HOUR: i64 = 3_600_000;
const MINUTE: i64 = 60_000;

fn cache(zone: &str) -> DateCache {
    DateCache::new(zone).unwrap_or_else(|e| panic!("cannot open {zone}: {e}"))
}

/// A UTC time value from calendar fields, month from 0.
fn utc(year: f64, month: f64, day: f64, h: f64, mi: f64, s: f64) -> i64 {
    date_utc(&[year, month, day, h, mi, s, 0.0]) as i64
}

fn offset(zone: &mut DateCache, ms: i64) -> (i32, bool) {
    let o = zone.local_time_offset(ms, TimeType::UtcTime);
    (o.offset, o.is_dst)
}

/// The UTC time value of a wall-clock reading, as the local constructor resolves it.
fn from_local(zone: &mut DateCache, wall: i64) -> i64 {
    zone.local_time_to_ms(wall as f64, TimeType::LocalTime) as i64
}

#[test]
fn icu_loads_and_reports_a_host_zone() {
    let version = icu_version().expect("system ICU 69 or later must be installed");
    // Linux picks the version from the filename it loads, so it is bounded by the search.
    #[cfg(target_os = "linux")]
    assert!((69..=99).contains(&version), "ICU {version}");
    // macOS reads u_getVersion at run time; only the lower bound follows from ucal.h.
    #[cfg(target_os = "macos")]
    assert!(version >= 69, "ICU {version}");
    assert!(!host_time_zone_id().unwrap().is_empty());
    assert!(DateCache::host().is_ok());
}

#[test]
fn host_falls_back_to_utc_but_explicit_zones_do_not() {
    // WebKit resolves a host setting it cannot place to UTC. The explicit constructors keep
    // the error, so a caller that names a zone is never silently handed UTC.
    for id in ["Etc/Unknown", "Not/AZone", "Mars/Olympus_Mons"] {
        let mut zone = DateCache::from_host_identifier(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(zone.time_zone_id(), "UTC", "{id}");
        assert_eq!(
            offset(&mut zone, utc(2021.0, 6.0, 4.0, 12.0, 0.0, 0.0)),
            (0, false),
            "{id}"
        );
        assert!(
            matches!(DateCache::new(id), Err(ZoneError::UnknownTimeZone(_))),
            "{id}"
        );
    }
    // A host setting ICU does know is used as it is.
    let mut zone = DateCache::from_host_identifier("America/New_York").unwrap();
    assert_eq!(zone.time_zone_id(), "America/New_York");
    assert_eq!(
        offset(&mut zone, utc(2021.0, 0.0, 15.0, 12.0, 0.0, 0.0)).0,
        -5 * HOUR as i32
    );
}

#[test]
fn dst_ambiguity_utc_and_missing_zones_work_on_this_platform() {
    // The same three cases the module documents, checked through the platform's ICU loader.
    // A repeated wall-clock reading takes the offset before the transition (the first 01:30).
    let mut ny = cache("America/New_York");
    let wall = utc(2021.0, 10.0, 7.0, 1.0, 30.0, 0.0);
    assert_eq!(from_local(&mut ny, wall), wall + 4 * HOUR);
    // UTC is the identity in both directions, with no DST.
    let mut utc_zone = cache("UTC");
    assert_eq!(offset(&mut utc_zone, 0), (0, false));
    assert_eq!(from_local(&mut utc_zone, 0), 0);
    // A zone ICU does not know is an error, never a silent GMT fallback.
    assert!(matches!(
        DateCache::new("Not/AZone"),
        Err(ZoneError::UnknownTimeZone(_))
    ));
}

#[test]
fn unknown_and_malformed_zone_identifiers_are_rejected() {
    // ICU would open `Etc/Unknown` (GMT) for these; they must be errors instead.
    assert!(matches!(
        DateCache::new("Not/AZone"),
        Err(ZoneError::UnknownTimeZone(_))
    ));
    assert!(matches!(
        DateCache::new("Mars/Olympus_Mons"),
        Err(ZoneError::UnknownTimeZone(_))
    ));
    // ICU's own sentinel for an unknown zone canonicalizes to itself and would open as GMT;
    // it must be an error like any other missing zone, on both platforms.
    assert_eq!(
        DateCache::new("Etc/Unknown").unwrap_err(),
        ZoneError::UnknownTimeZone("Etc/Unknown".to_owned())
    );
    assert_eq!(
        DateCache::new("").unwrap_err(),
        ZoneError::InvalidIdentifier
    );
    assert_eq!(
        DateCache::new("UTC\0").unwrap_err(),
        ZoneError::InvalidIdentifier
    );
    assert_eq!(
        DateCache::new(&"a".repeat(1000)).unwrap_err(),
        ZoneError::InvalidIdentifier
    );
    // A failed switch leaves the cache as it was.
    let mut zone = cache("America/New_York");
    assert!(zone.set_time_zone("Not/AZone").is_err());
    assert_eq!(zone.time_zone_id(), "America/New_York");
    assert_eq!(
        offset(&mut zone, utc(2021.0, 0.0, 15.0, 12.0, 0.0, 0.0)).0,
        -5 * HOUR as i32
    );
    // Other formats ICU accepts.
    assert_eq!(offset(&mut cache("GMT+05:30"), 0).0, 19_800_000);
    assert_eq!(offset(&mut cache("UTC"), 0), (0, false));
    assert_eq!(cache("Asia/Calcutta").time_zone_id(), "Asia/Calcutta");
    assert!(
        ZoneError::UnknownTimeZone("x".into())
            .to_string()
            .contains("unknown time zone")
    );
}

#[test]
fn switching_zones_forgets_cached_offsets() {
    let mut zone = cache("America/New_York");
    let summer = utc(2021.0, 6.0, 4.0, 12.0, 0.0, 0.0);
    assert_eq!(offset(&mut zone, summer), (-4 * HOUR as i32, true));
    zone.set_time_zone("Asia/Kathmandu").unwrap();
    assert_eq!(offset(&mut zone, summer), (20_700_000, false));
    zone.clear_for_time_zone_change();
    assert_eq!(offset(&mut zone, summer), (20_700_000, false));
}

#[test]
fn utc_has_no_offset() {
    let mut zone = cache("UTC");
    for ms in [
        0,
        -1,
        1_700_000_000_000,
        utc(1800.0, 0.0, 1.0, 0.0, 0.0, 0.0),
    ] {
        assert_eq!(offset(&mut zone, ms), (0, false));
        assert_eq!(from_local(&mut zone, ms), ms);
    }
    let t = zone.ms_to_gregorian_date_time(0.0, TimeType::LocalTime);
    assert_eq!(
        (
            t.year(),
            t.month(),
            t.month_day(),
            t.hour(),
            t.utc_offset_in_minute()
        ),
        (1970, 0, 1, 0, 0)
    );
}

#[test]
fn new_york_offsets_and_transition_instants() {
    let mut zone = cache("America/New_York");
    let (est, edt) = (-5 * HOUR as i32, -4 * HOUR as i32);
    assert_eq!(
        offset(&mut zone, utc(2021.0, 0.0, 15.0, 12.0, 0.0, 0.0)),
        (est, false)
    );
    assert_eq!(
        offset(&mut zone, utc(2021.0, 6.0, 15.0, 12.0, 0.0, 0.0)),
        (edt, true)
    );
    // DST began at 2021-03-14T07:00:00Z, to the millisecond, and ended at 2021-11-07T06:00:00Z.
    let begin = utc(2021.0, 2.0, 14.0, 7.0, 0.0, 0.0);
    assert_eq!(offset(&mut zone, begin - 1), (est, false));
    assert_eq!(offset(&mut zone, begin), (edt, true));
    let end = utc(2021.0, 10.0, 7.0, 6.0, 0.0, 0.0);
    assert_eq!(offset(&mut zone, end - 1), (edt, true));
    assert_eq!(offset(&mut zone, end), (est, false));
    // Before the 1883 railway standardisation the zone was local mean time, with seconds.
    assert_eq!(
        offset(&mut zone, utc(1800.0, 0.0, 1.0, 0.0, 0.0, 0.0)),
        (-17_762_000, false)
    );
}

#[test]
fn new_york_gap_and_overlap_use_the_offset_before_the_transition() {
    let mut zone = cache("America/New_York");
    let wall = |d, h, m, s| {
        utc(
            2021.0,
            if d > 20 { 10.0 } else { 2.0 },
            f64::from(d),
            h,
            m,
            s,
        )
    };
    // 2021-03-14: 02:00 to 03:00 does not exist. EST (-5) applies to all of it.
    let before_gap = wall(14, 1.0, 59.0, 59.0);
    assert_eq!(from_local(&mut zone, before_gap), before_gap + 5 * HOUR);
    let gap_start = wall(14, 2.0, 0.0, 0.0);
    assert_eq!(from_local(&mut zone, gap_start), gap_start + 5 * HOUR);
    let in_gap = wall(14, 2.0, 30.0, 0.0);
    assert_eq!(from_local(&mut zone, in_gap), in_gap + 5 * HOUR);
    // 02:30 EST is 07:30Z, which reads 03:30 EDT.
    let t = zone.ms_to_gregorian_date_time((in_gap + 5 * HOUR) as f64, TimeType::LocalTime);
    assert_eq!(
        (t.hour(), t.minute(), t.is_dst(), t.utc_offset_in_minute()),
        (3, 30, true, -240)
    );
    let after_gap = wall(14, 3.0, 0.0, 0.0);
    assert_eq!(from_local(&mut zone, after_gap), after_gap + 4 * HOUR);

    // 2021-11-07: 01:00 to 02:00 happens twice; the first time, EDT (-4), is used.
    let wall = |h, m| utc(2021.0, 10.0, 7.0, h, m, 0.0);
    assert_eq!(
        from_local(&mut zone, wall(0.0, 59.0)),
        wall(0.0, 59.0) + 4 * HOUR
    );
    assert_eq!(
        from_local(&mut zone, wall(1.0, 0.0)),
        wall(1.0, 0.0) + 4 * HOUR
    );
    assert_eq!(
        from_local(&mut zone, wall(1.0, 30.0)),
        wall(1.0, 30.0) + 4 * HOUR
    );
    assert_eq!(
        from_local(&mut zone, wall(1.0, 59.0)),
        wall(1.0, 59.0) + 4 * HOUR
    );
    assert_eq!(
        from_local(&mut zone, wall(2.0, 0.0)),
        wall(2.0, 0.0) + 5 * HOUR
    );
    // Both instants read 01:30 locally, an hour apart.
    let first = wall(1.0, 30.0) + 4 * HOUR;
    for (instant, dst) in [(first, true), (first + HOUR, false)] {
        let t = zone.ms_to_gregorian_date_time(instant as f64, TimeType::LocalTime);
        assert_eq!((t.hour(), t.minute(), t.is_dst()), (1, 30, dst));
    }
}

#[test]
fn lord_howe_has_a_half_hour_dst_shift() {
    let mut zone = cache("Australia/Lord_Howe");
    let (std, dst) = (37_800_000, 39_600_000); // +10:30 and +11:00
    assert_eq!(
        offset(&mut zone, utc(2021.0, 6.0, 4.0, 12.0, 0.0, 0.0)),
        (std, false)
    );
    assert_eq!(
        offset(&mut zone, utc(2021.0, 0.0, 4.0, 12.0, 0.0, 0.0)),
        (dst, true)
    );
    // DST ended 2021-04-03T15:00:00Z: 02:00 LHDT back to 01:30 LHST, so 01:30 to 02:00 repeats
    // and the first, daylight, reading is used.
    let wall = utc(2021.0, 3.0, 4.0, 1.0, 45.0, 0.0);
    assert_eq!(
        from_local(&mut zone, wall),
        utc(2021.0, 3.0, 3.0, 14.0, 45.0, 0.0)
    );
    // DST began 2021-10-02T15:30:00Z: 02:00 LHST forward to 02:30 LHDT. The gap reads with the
    // standard offset.
    let wall = utc(2021.0, 9.0, 3.0, 2.0, 15.0, 0.0);
    assert_eq!(
        from_local(&mut zone, wall),
        utc(2021.0, 9.0, 2.0, 15.0, 45.0, 0.0)
    );
    // The offset of a long-ago date has seconds; the minute count truncates toward zero.
    let t = zone.ms_to_gregorian_date_time(
        utc(1800.0, 0.0, 1.0, 0.0, 0.0, 0.0) as f64,
        TimeType::LocalTime,
    );
    assert_eq!(
        (t.hour(), t.minute(), t.second(), t.utc_offset_in_minute()),
        (10, 36, 20, 636)
    );
}

#[test]
fn jerusalem_and_kathmandu() {
    let mut zone = cache("Asia/Jerusalem");
    assert_eq!(
        offset(&mut zone, utc(2021.0, 0.0, 15.0, 0.0, 0.0, 0.0)),
        (2 * HOUR as i32, false)
    );
    assert_eq!(
        offset(&mut zone, utc(2021.0, 6.0, 15.0, 0.0, 0.0, 0.0)),
        (3 * HOUR as i32, true)
    );
    // Spring forward 2021-03-26 02:00 to 03:00 (00:00Z); fall back 2021-10-31 02:00 to 01:00.
    let gap = utc(2021.0, 2.0, 26.0, 2.0, 30.0, 0.0);
    assert_eq!(
        from_local(&mut zone, gap),
        utc(2021.0, 2.0, 26.0, 0.0, 30.0, 0.0)
    );
    let overlap = utc(2021.0, 9.0, 31.0, 1.0, 30.0, 0.0);
    assert_eq!(
        from_local(&mut zone, overlap),
        utc(2021.0, 9.0, 30.0, 22.0, 30.0, 0.0)
    );

    // Nepal moved from +05:30 to +05:45 on 1986-01-01.
    let mut zone = cache("Asia/Kathmandu");
    assert_eq!(
        offset(&mut zone, utc(1970.0, 0.0, 1.0, 0.0, 0.0, 0.0)),
        (19_800_000, false)
    );
    assert_eq!(
        offset(&mut zone, utc(1985.0, 5.0, 1.0, 0.0, 0.0, 0.0)),
        (19_800_000, false)
    );
    assert_eq!(
        offset(&mut zone, utc(1986.0, 5.0, 1.0, 0.0, 0.0, 0.0)),
        (20_700_000, false)
    );
    assert_eq!(
        offset(&mut zone, utc(2021.0, 6.0, 4.0, 0.0, 0.0, 0.0)),
        (20_700_000, false)
    );
    let t = zone.ms_to_gregorian_date_time(
        utc(2021.0, 6.0, 4.0, 12.0, 0.0, 0.0) as f64,
        TimeType::LocalTime,
    );
    assert_eq!(
        (t.hour(), t.minute(), t.utc_offset_in_minute()),
        (17, 45, 345)
    );
}

#[test]
fn times_outside_the_range_use_an_equivalent_year() {
    let mut zone = cache("America/New_York");
    // Past the range the zone is asked about an equivalent year with the same calendar shape.
    for ms in [
        8_640_000_000_000_000_i64 + 86_400_000,
        -8_640_000_000_000_000 - 86_400_000,
        i64::MAX / 4,
        i64::MIN / 4,
    ] {
        let direct = zone.local_time_offset(ms, TimeType::UtcTime);
        let equivalent = zone.local_time_offset(calendar::equivalent_time(ms), TimeType::UtcTime);
        assert_eq!(direct, equivalent, "{ms}");
    }
    // 275760-07-01 is in northern summer: daylight time, whatever the tzdata says of the future.
    assert_eq!(
        offset(&mut zone, utc(275_760.0, 6.0, 1.0, 0.0, 0.0, 0.0)),
        (-4 * HOUR as i32, true)
    );
}

#[test]
fn local_strings_include_the_offset_and_the_zone_name() {
    let summer = utc(2021.0, 6.0, 4.0, 12.0, 0.0, 0.0) as f64;
    let mut ny = cache("America/New_York");
    assert_eq!(
        ny.to_date_time_string(summer),
        "Sun Jul 04 2021 08:00:00 GMT-0400 (Eastern Daylight Time)"
    );
    assert_eq!(ny.to_date_string(summer), "Sun Jul 04 2021");
    assert_eq!(
        ny.to_time_string(summer),
        "08:00:00 GMT-0400 (Eastern Daylight Time)"
    );
    assert_eq!(
        ny.to_date_time_string(0.0),
        "Wed Dec 31 1969 19:00:00 GMT-0500 (Eastern Standard Time)"
    );
    // Local mean time shows its seconds only in the fields; the offset is truncated to minutes.
    assert_eq!(
        ny.to_date_time_string(utc(1800.0, 0.0, 1.0, 0.0, 0.0, 0.0) as f64),
        "Tue Dec 31 1799 19:03:58 GMT-0456 (Eastern Standard Time)"
    );
    assert_eq!(
        cache("UTC").to_date_time_string(0.0),
        "Thu Jan 01 1970 00:00:00 GMT+0000 (Coordinated Universal Time)"
    );
    assert_eq!(
        cache("Asia/Kathmandu").to_date_time_string(0.0),
        "Thu Jan 01 1970 05:30:00 GMT+0530 (Nepal Time)"
    );
    assert_eq!(
        cache("Asia/Jerusalem").to_date_time_string(0.0),
        "Thu Jan 01 1970 02:00:00 GMT+0200 (Israel Standard Time)"
    );
    assert_eq!(
        cache("Australia/Lord_Howe").to_date_time_string(0.0),
        "Thu Jan 01 1970 10:00:00 GMT+1000 (Lord Howe Standard Time)"
    );
    for text in [
        ny.to_date_time_string(f64::NAN),
        ny.to_date_string(f64::NAN),
        ny.to_time_string(f64::NAN),
    ] {
        assert_eq!(text, "Invalid Date");
    }
    // Negative and five-digit years.
    assert_eq!(cache("UTC").to_date_string(-MAX), "Tue Apr 20 -271821");
    assert_eq!(cache("UTC").to_date_string(MAX), "Sat Sep 13 275760");
    assert_eq!(
        ny.time_zone_display_name(false),
        Some("Eastern Standard Time")
    );
    assert_eq!(
        ny.time_zone_display_name(true),
        Some("Eastern Daylight Time")
    );
    ny.set_locale("de");
    assert_ne!(
        ny.time_zone_display_name(false),
        Some("Eastern Standard Time")
    );
}

#[test]
fn local_getters_read_in_the_zone() {
    let mut zone = cache("America/New_York");
    let d = LocalDate::new(utc(2021.0, 0.0, 1.0, 3.0, 4.0, 5.0) as f64 + 678.0);
    // 03:04:05.678Z on January 1 is still December 31 locally.
    assert_eq!(
        [
            d.get_full_year(&mut zone),
            d.get_month(&mut zone),
            d.get_date(&mut zone),
            d.get_day(&mut zone),
            d.get_hours(&mut zone),
            d.get_minutes(&mut zone),
            d.get_seconds(&mut zone),
            d.get_milliseconds(),
            d.get_timezone_offset(&mut zone),
            d.get_year(&mut zone),
        ],
        [2020.0, 11.0, 31.0, 4.0, 22.0, 4.0, 5.0, 678.0, 300.0, 120.0]
    );
    let summer = LocalDate::new(utc(2021.0, 6.0, 4.0, 12.0, 0.0, 0.0) as f64);
    assert_eq!(summer.get_timezone_offset(&mut zone), 240.0);
    assert_eq!(
        LocalDate::new(0.0).get_timezone_offset(&mut cache("Asia/Jerusalem")),
        -120.0
    );
    assert_eq!(
        LocalDate::new(0.0).get_timezone_offset(&mut cache("Asia/Kathmandu")),
        -330.0
    );
    let nan = LocalDate::new(f64::NAN);
    for value in [
        nan.get_full_year(&mut zone),
        nan.get_hours(&mut zone),
        nan.get_timezone_offset(&mut zone),
        nan.get_milliseconds(),
        nan.get_year(&mut zone),
    ] {
        assert!(value.is_nan());
    }
    // A local reading at the very end of the range carries the offset past it and is still valid.
    assert!(LocalDate::new(MAX).get_full_year(&mut zone).is_finite());
}

#[test]
fn local_setters_resolve_gaps_and_overlaps() {
    let mut zone = cache("America/New_York");
    let mut d =
        LocalDate::new(from_local(&mut zone, utc(2021.0, 2.0, 13.0, 12.0, 0.0, 0.0)) as f64);
    // March 14 at noon, after the clocks went forward: 12:00 EDT is 16:00Z.
    assert_eq!(
        d.set_date(&mut zone, &[14.0]),
        utc(2021.0, 2.0, 14.0, 16.0, 0.0, 0.0) as f64
    );
    // 02:30 does not exist: it reads as 02:30 EST, which is 03:30 EDT.
    assert_eq!(
        d.set_hours(&mut zone, &[2.0, 30.0]),
        utc(2021.0, 2.0, 14.0, 7.0, 30.0, 0.0) as f64
    );
    assert_eq!(d.get_hours(&mut zone), 3.0);
    assert_eq!(d.get_minutes(&mut zone), 30.0);
    // November 7 keeps the time of day, 03:30, now EST (-5): 08:30Z.
    assert_eq!(
        d.set_month(&mut zone, &[10.0, 7.0]),
        utc(2021.0, 10.0, 7.0, 8.0, 30.0, 0.0) as f64
    );
    // 01:30 that day happens twice: the first (EDT, -4) is chosen, 05:30Z.
    assert_eq!(
        d.set_hours(&mut zone, &[1.0, 30.0]),
        utc(2021.0, 10.0, 7.0, 5.0, 30.0, 0.0) as f64
    );
    assert_eq!(
        (d.get_hours(&mut zone), d.get_minutes(&mut zone)),
        (1.0, 30.0)
    );
}

#[test]
fn local_setters_carry_and_clip() {
    let mut zone = cache("Asia/Kathmandu");
    let mut d = LocalDate::new(utc(2021.0, 6.0, 4.0, 12.0, 0.0, 0.0) as f64);
    // 17:45 local. Setting 25 hours carries into the next day: July 5 at 01:45 local.
    d.set_hours(&mut zone, &[25.0]);
    assert_eq!(
        (
            d.get_date(&mut zone),
            d.get_hours(&mut zone),
            d.get_minutes(&mut zone)
        ),
        (5.0, 1.0, 45.0)
    );
    // No arguments, or a non-finite one, invalidate the date.
    assert!(d.set_minutes(&mut zone, &[]).is_nan());
    let mut d = LocalDate::new(0.0);
    assert!(d.set_seconds(&mut zone, &[f64::INFINITY]).is_nan());
    assert!(d.get_time().is_nan());
    // An invalid date stays invalid, except through setFullYear and setYear, which start from
    // 1970-01-01T00:00:00 and read the result as local time: +05:45 in 2000.
    assert!(d.set_hours(&mut zone, &[1.0]).is_nan());
    let midnight_2000 = (utc(2000.0, 0.0, 1.0, 0.0, 0.0, 0.0) - 20_700_000) as f64;
    assert_eq!(d.set_full_year(&mut zone, &[2000.0]), midnight_2000);
    let mut d = LocalDate::new(f64::NAN);
    assert_eq!(d.set_year(&mut zone, &[2000.0]), midnight_2000);
}

#[test]
fn local_constructor_and_parser_resolve_the_same_way() {
    let mut zone = cache("America/New_York");
    let ms = |s: &str, zone: &mut DateCache| zone.date_parse(&s.encode_utf16().collect::<Vec<_>>());
    let gap = (utc(2021.0, 2.0, 14.0, 7.0, 30.0, 0.0)) as f64; // 02:30 EST = 03:30 EDT
    let overlap = (utc(2021.0, 10.0, 7.0, 5.0, 30.0, 0.0)) as f64; // the first 01:30
    assert_eq!(
        zone.date_from_components(&[2021.0, 2.0, 14.0, 2.0, 30.0], TimeType::LocalTime),
        gap
    );
    assert_eq!(
        zone.date_from_components(&[2021.0, 10.0, 7.0, 1.0, 30.0], TimeType::LocalTime),
        overlap
    );
    assert_eq!(
        zone.date_from_components(&[2021.0, 10.0, 7.0, 1.0, 30.0], TimeType::UtcTime),
        utc(2021.0, 10.0, 7.0, 1.0, 30.0, 0.0) as f64
    );
    // The ES5 format and the legacy formats read a string with no zone as local time.
    for text in [
        "2021-03-14T02:30:00",
        "2021-03-14T02:30",
        "Mar 14 2021 02:30:00",
        "3/14/2021 2:30 AM",
        "14 Mar 2021 02:30",
    ] {
        assert_eq!(ms(text, &mut zone), gap, "{text}");
    }
    assert_eq!(ms("2021-11-07T01:30:00", &mut zone), overlap);
    assert_eq!(ms("Nov 7 2021 1:30 AM", &mut zone), overlap);
    // Explicit zones, and the date-only ES5 form, are not local.
    assert_eq!(
        ms("2021-03-14T02:30:00Z", &mut zone),
        utc(2021.0, 2.0, 14.0, 2.0, 30.0, 0.0) as f64
    );
    assert_eq!(
        ms("2021-03-14", &mut zone),
        utc(2021.0, 2.0, 14.0, 0.0, 0.0, 0.0) as f64
    );
    assert_eq!(
        ms("Mar 14 2021 02:30:00 GMT", &mut zone),
        utc(2021.0, 2.0, 14.0, 2.0, 30.0, 0.0) as f64
    );
    assert_eq!(ms("Sun, 14 Mar 2021 02:30:00 EST", &mut zone), gap);
    assert_eq!(
        ms("2021-03-14T02:30:00+05:45", &mut zone),
        utc(2021.0, 2.0, 13.0, 20.0, 45.0, 0.0) as f64
    );
    assert!(ms("garbage", &mut zone).is_nan());
    // Date.parse clips; parseDate does not.
    let beyond: Vec<u16> = "Sep 13 275760 00:00:00 -0100".encode_utf16().collect();
    assert!(zone.date_parse(&beyond).is_nan());
    assert_eq!(zone.parse_date(&beyond), MAX + 3_600_000.0);
}

#[test]
fn local_time_near_the_ends_of_the_range() {
    let mut zone = cache("Asia/Kathmandu");
    // The last instant, read in a zone ahead of UTC, is on a later calendar day than the range
    // allows; it still has fields, and local time at either end resolves.
    let t = zone.ms_to_gregorian_date_time(MAX, TimeType::LocalTime);
    assert!(t.is_valid());
    assert_eq!((t.year(), t.hour(), t.minute()), (275_760, 5, 45));
    let t = zone.ms_to_gregorian_date_time(-MAX, TimeType::LocalTime);
    assert!(t.is_valid());
    assert!(
        !zone
            .ms_to_gregorian_date_time(f64::NAN, TimeType::LocalTime)
            .is_valid()
    );
    assert!(
        !zone
            .ms_to_gregorian_date_time(MAX + 2.0 * 86_400_000.0, TimeType::LocalTime)
            .is_valid()
    );
}

// ---------------------------------------------------------------------------
// The offset cache.
// ---------------------------------------------------------------------------

/// A zone with +1:00 in "summer" (days 100 to 200 of every 365-day year) and 0 otherwise, as a
/// stand-in that needs no ICU: UTC and local lookups use the same rule.
fn fake_zone(ms: f64, _: TimeType) -> LocalTimeOffset {
    let day_of_year = (ms / 86_400_000.0).floor().rem_euclid(365.0);
    if (100.0..200.0).contains(&day_of_year) {
        LocalTimeOffset::new(true, HOUR as i32)
    } else {
        LocalTimeOffset::default()
    }
}

#[test]
fn offset_cache_agrees_with_the_zone_it_fronts() {
    let calls = std::cell::Cell::new(0_u32);
    let mut cache = DstCache::new();
    let lookup = |cache: &mut DstCache, ms: i64| {
        cache.local_time_offset(ms, TimeType::UtcTime, &mut |m, t| {
            calls.set(calls.get() + 1);
            fake_zone(m, t)
        })
    };
    // A sweep, forward then backward, then scattered.
    let mut rng = Lcg(7);
    let day = 86_400_000_i64;
    let mut times: Vec<i64> = (0..3000).map(|i| i * day / 3).collect();
    times.extend((0..3000).rev().map(|i| i * day / 3));
    times.extend((0..5000).map(|_| (rng.next() % 4_000_000_000_000) as i64 - 1_000_000_000_000));
    for ms in times {
        let in_range = calendar::equivalent_time(ms);
        let direct = if (-8_640_000_000_000_000..=8_640_000_000_000_000).contains(&ms) {
            ms
        } else {
            in_range
        };
        assert_eq!(
            lookup(&mut cache, ms),
            fake_zone(direct as f64, TimeType::UtcTime),
            "{ms}"
        );
    }
    // A repeated lookup is a hit and does not ask again.
    let before = calls.get();
    let again = lookup(&mut cache, 123_456_789);
    let and_again = lookup(&mut cache, 123_456_789);
    assert_eq!(again, and_again);
    assert!(calls.get() - before <= 5);
    // The epoch counter wraps by resetting the cache, not by misbehaving.
    cache.epoch = u64::from(u32::MAX) + 1;
    assert_eq!(
        lookup(&mut cache, 150 * day),
        fake_zone((150 * day) as f64, TimeType::UtcTime)
    );
    assert!(cache.epoch < 100);
}

#[test]
fn offset_cache_matches_icu_in_the_named_zones() {
    for zone_id in [
        "UTC",
        "America/New_York",
        "Australia/Lord_Howe",
        "Asia/Jerusalem",
        "Asia/Kathmandu",
        "Europe/Dublin",
    ] {
        let mut zone = cache(zone_id);
        let mut rng = Lcg(0x2051);
        for round in 0..30_000 {
            // Mostly the years people use, sometimes the whole range.
            let ms = if round % 10 == 0 {
                (rng.next() % 17_000_000_000_000_000) as i64 - 8_500_000_000_000_000
            } else {
                (rng.next() % 6_000_000_000_000) as i64 - 1_500_000_000_000
            };
            let cached = zone.local_time_offset(ms, TimeType::UtcTime);
            let equivalent = if (-8_640_000_000_000_000..=8_640_000_000_000_000).contains(&ms) {
                ms
            } else {
                calendar::equivalent_time(ms)
            };
            let direct = zone.uncached_local_time_offset(equivalent as f64, TimeType::UtcTime);
            assert_eq!(cached, direct, "{zone_id} at {ms}");
        }
    }
}

#[test]
fn display_names_are_cached_per_locale() {
    let mut zone = cache("Asia/Kathmandu");
    assert_eq!(zone.time_zone_display_name(false), Some("Nepal Time"));
    assert!(zone.time_zone_display_name(true).is_some());
    zone.set_locale("en-US");
    assert_eq!(zone.time_zone_display_name(false), Some("Nepal Time"));
}

// ---------------------------------------------------------------------------
// Disambiguation, unusual transitions, far years and cache bounds.
// ---------------------------------------------------------------------------

/// Finds the first UTC instant in `[start, end)` at which the zone's offset differs from the
/// offset at `start`, by an hourly scan and a bisection to the millisecond. `None` if the
/// offset is constant. Both bounds are UTC time values and the window is small, so the work is
/// bounded by the window rather than by the size of the calendar.
fn find_transition(zone: &mut DateCache, start: i64, end: i64) -> Option<i64> {
    let mut at = start;
    let mut previous = zone.uncached_local_time_offset(at as f64, TimeType::UtcTime);
    while at < end {
        let next = (at + HOUR).min(end);
        let offset = zone.uncached_local_time_offset(next as f64, TimeType::UtcTime);
        if offset != previous {
            let (mut low, mut high) = (at, next);
            while high - low > 1 {
                let middle = low + (high - low) / 2;
                if zone.uncached_local_time_offset(middle as f64, TimeType::UtcTime) == previous {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            return Some(high);
        }
        previous = offset;
        at = next;
    }
    None
}

/// Checks WebKit's rule at the one offset change in `[start, end)`: a wall-clock reading that a
/// gap skipped, or that an overlap repeats, takes the offset in effect before the change
/// (`UCAL_TZ_LOCAL_FORMER`). A gap reading resolves to an instant whose local reading is just
/// past the gap; an overlap reading resolves to the first of its two instants. The cached local
/// lookup must agree with ICU.
fn check_transition(zone_id: &str, start: i64, end: i64) {
    let mut zone = cache(zone_id);
    let transition = find_transition(&mut zone, start, end)
        .unwrap_or_else(|| panic!("{zone_id} has no offset change in {start}..{end}"));
    let before = zone.uncached_local_time_offset((transition - 1) as f64, TimeType::UtcTime);
    let after = zone.uncached_local_time_offset(transition as f64, TimeType::UtcTime);
    assert_ne!(before, after, "{zone_id} at {transition}");
    let (before_offset, after_offset) = (i64::from(before.offset), i64::from(after.offset));

    // These wall-clock readings are the ones a gap skipped or an overlap repeats; take a
    // reading in the middle so it is inside the skipped or repeated interval.
    let low = transition + before_offset.min(after_offset);
    let high = transition + before_offset.max(after_offset);
    let wall = low + (high - low) / 2;
    let resolved = from_local(&mut zone, wall);
    // The offset before the change is used, for a gap and for an overlap alike.
    assert_eq!(resolved, wall - before_offset, "{zone_id} local {wall}");
    assert_eq!(
        zone.local_time_offset(wall, TimeType::LocalTime),
        zone.uncached_local_time_offset(wall as f64, TimeType::LocalTime),
        "{zone_id} cached local offset at {wall}"
    );

    if after_offset > before_offset {
        // A gap: the reading just past it names the same instant once the new offset applies.
        let shifted = wall + (after_offset - before_offset);
        assert_eq!(
            from_local(&mut zone, shifted),
            resolved,
            "{zone_id} after gap"
        );
    } else {
        // An overlap: the same wall-clock reading also names the later instant, at or after
        // the change, while the rule picked the earlier one.
        assert!(resolved < wall - after_offset, "{zone_id} overlap {wall}");
        assert!(wall - after_offset >= transition, "{zone_id} overlap end");
    }
}

#[test]
fn gaps_and_overlaps_take_the_offset_before_the_transition() {
    for (zone_id, start, end) in [
        (
            "America/New_York",
            utc(2021.0, 2.0, 14.0, 5.0, 0.0, 0.0),
            utc(2021.0, 2.0, 14.0, 9.0, 0.0, 0.0),
        ),
        (
            "America/New_York",
            utc(2021.0, 10.0, 7.0, 4.0, 0.0, 0.0),
            utc(2021.0, 10.0, 7.0, 8.0, 0.0, 0.0),
        ),
        // A half-hour shift, a forty-five-minute base offset and a negative offset.
        (
            "Australia/Lord_Howe",
            utc(2021.0, 9.0, 2.0, 14.0, 0.0, 0.0),
            utc(2021.0, 9.0, 2.0, 17.0, 0.0, 0.0),
        ),
        (
            "Pacific/Chatham",
            utc(2021.0, 8.0, 25.0, 13.0, 0.0, 0.0),
            utc(2021.0, 8.0, 25.0, 16.0, 0.0, 0.0),
        ),
        (
            "America/St_Johns",
            utc(2021.0, 2.0, 14.0, 4.0, 0.0, 0.0),
            utc(2021.0, 2.0, 14.0, 7.0, 0.0, 0.0),
        ),
        (
            "Europe/Dublin",
            utc(2021.0, 9.0, 31.0, 0.0, 0.0, 0.0),
            utc(2021.0, 9.0, 31.0, 3.0, 0.0, 0.0),
        ),
        // A DST start at local midnight, a suspended interval and a whole skipped day.
        (
            "America/Sao_Paulo",
            utc(2018.0, 10.0, 4.0, 1.0, 0.0, 0.0),
            utc(2018.0, 10.0, 4.0, 5.0, 0.0, 0.0),
        ),
        (
            "Africa/Cairo",
            utc(2010.0, 8.0, 9.0, 19.0, 0.0, 0.0),
            utc(2010.0, 8.0, 9.0, 23.0, 0.0, 0.0),
        ),
        (
            "Africa/Cairo",
            utc(2010.0, 8.0, 30.0, 19.0, 0.0, 0.0),
            utc(2010.0, 8.0, 30.0, 23.0, 0.0, 0.0),
        ),
        (
            "Pacific/Apia",
            utc(2011.0, 11.0, 30.0, 8.0, 0.0, 0.0),
            utc(2011.0, 11.0, 30.0, 12.0, 0.0, 0.0),
        ),
        (
            "Asia/Tehran",
            utc(2021.0, 2.0, 21.0, 19.0, 0.0, 0.0),
            utc(2021.0, 2.0, 21.0, 23.0, 0.0, 0.0),
        ),
    ] {
        check_transition(zone_id, start, end);
    }
}

#[test]
fn historical_and_unusual_transitions_are_resolved() {
    // Samoa skipped 30 December 2011 entirely when it moved across the date line, from -10 to
    // +14. A wall time on the skipped day takes the offset before the change.
    let mut apia = cache("Pacific/Apia");
    let skipped = utc(2011.0, 11.0, 30.0, 12.0, 0.0, 0.0);
    assert_eq!(from_local(&mut apia, skipped), skipped + 10 * HOUR);
    let read = apia.ms_to_gregorian_date_time((skipped + 10 * HOUR) as f64, TimeType::LocalTime);
    assert_eq!((read.month(), read.month_day(), read.hour()), (11, 31, 12));
    assert_eq!(
        offset(&mut apia, utc(2011.0, 11.0, 29.0, 12.0, 0.0, 0.0)).0,
        -10 * HOUR as i32
    );
    assert_eq!(
        offset(&mut apia, utc(2011.0, 11.0, 31.0, 12.0, 0.0, 0.0)).0,
        14 * HOUR as i32
    );
    // A setter crossing the skipped day lands on the next real local day.
    let mut d =
        LocalDate::new(from_local(&mut apia, utc(2011.0, 11.0, 29.0, 12.0, 0.0, 0.0)) as f64);
    assert_eq!(
        d.set_date(&mut apia, &[30.0]),
        utc(2011.0, 11.0, 30.0, 22.0, 0.0, 0.0) as f64
    );
    assert_eq!(
        (d.get_date(&mut apia), d.get_hours(&mut apia)),
        (31.0, 12.0)
    );

    // Egypt suspended DST for Ramadan in 2010 and restored it for three weeks, from 10 to 30
    // September, a short interval between two changes. The season still resolves normally.
    let mut cairo = cache("Africa/Cairo");
    assert_eq!(
        offset(&mut cairo, utc(2010.0, 8.0, 1.0, 12.0, 0.0, 0.0)),
        (2 * HOUR as i32, false)
    );
    assert_eq!(
        offset(&mut cairo, utc(2010.0, 8.0, 15.0, 12.0, 0.0, 0.0)),
        (3 * HOUR as i32, true)
    );
    assert_eq!(
        offset(&mut cairo, utc(2010.0, 9.0, 15.0, 12.0, 0.0, 0.0)),
        (2 * HOUR as i32, false)
    );
    assert_eq!(
        from_local(&mut cairo, utc(2010.0, 8.0, 15.0, 12.0, 0.0, 0.0)),
        utc(2010.0, 8.0, 15.0, 9.0, 0.0, 0.0)
    );

    // Iran still observed DST in 2021: +4:30 in summer, +3:30 in winter.
    let mut tehran = cache("Asia/Tehran");
    assert_eq!(
        offset(&mut tehran, utc(2021.0, 5.0, 15.0, 12.0, 0.0, 0.0)),
        (16_200_000, true)
    );
    assert_eq!(
        offset(&mut tehran, utc(2021.0, 0.0, 15.0, 12.0, 0.0, 0.0)),
        (12_600_000, false)
    );

    // A local mean time with seconds, from before a zone adopted standard time.
    let t = cache("America/St_Johns").ms_to_gregorian_date_time(
        utc(1900.0, 0.0, 1.0, 0.0, 0.0, 0.0) as f64,
        TimeType::LocalTime,
    );
    assert_eq!(t.utc_offset_in_minute(), -210);
}

#[test]
fn far_years_and_clipping_use_the_equivalent_year_in_a_zone() {
    let mut zone = cache("America/New_York");
    // Both caches ask ICU about an equivalent year once the value leaves the range.
    for ms in [
        8_640_000_000_000_000_i64 + 86_400_000,
        -8_640_000_000_000_000 - 86_400_000,
        i64::MAX / 4,
        i64::MIN / 4,
    ] {
        let equivalent = calendar::equivalent_time(ms);
        assert_eq!(
            zone.local_time_offset(ms, TimeType::UtcTime),
            zone.uncached_local_time_offset(equivalent as f64, TimeType::UtcTime),
            "{ms}"
        );
        assert_eq!(
            zone.local_time_offset(ms, TimeType::LocalTime),
            zone.uncached_local_time_offset(equivalent as f64, TimeType::LocalTime),
            "{ms}"
        );
    }
    // The constructor clips the resolved UTC value, not the local fields.
    assert_eq!(
        zone.date_from_components(&[275_760.0, 8.0, 13.0, 0.0, 0.0, 0.0], TimeType::UtcTime),
        MAX
    );
    assert!(
        zone.date_from_components(&[275_760.0, 8.0, 13.0, 0.0, 0.0, 1.0], TimeType::UtcTime)
            .is_nan()
    );
    assert!(
        zone.date_from_components(&[275_761.0, 0.0, 1.0], TimeType::LocalTime)
            .is_nan()
    );
    // The last instant still decomposes locally and the getters read it.
    assert!(
        zone.ms_to_gregorian_date_time(MAX, TimeType::LocalTime)
            .is_valid()
    );
    assert!(LocalDate::new(MAX).get_full_year(&mut zone).is_finite());
}

#[test]
fn local_time_cache_matches_its_source_and_invalidates() {
    // A bounded walk of wall-clock values across one transition per zone; every cached answer
    // must equal the uncached one.
    for (zone_id, start) in [
        ("America/New_York", utc(2021.0, 2.0, 10.0, 0.0, 0.0, 0.0)),
        ("Australia/Lord_Howe", utc(2021.0, 9.0, 1.0, 0.0, 0.0, 0.0)),
        ("Africa/Cairo", utc(2010.0, 8.0, 5.0, 0.0, 0.0, 0.0)),
        ("Pacific/Apia", utc(2011.0, 11.0, 28.0, 0.0, 0.0, 0.0)),
    ] {
        let mut zone = cache(zone_id);
        for hour in 0..(10 * 24) {
            let wall = start + hour * HOUR;
            assert_eq!(
                zone.local_time_offset(wall, TimeType::LocalTime),
                zone.uncached_local_time_offset(wall as f64, TimeType::LocalTime),
                "{zone_id} at {wall}"
            );
        }
    }
    // The local cache belongs to the zone and is forgotten on a switch or an explicit clear.
    let mut zone = cache("America/New_York");
    let wall = utc(2021.0, 2.0, 14.0, 2.0, 30.0, 0.0);
    assert_eq!(
        zone.local_time_offset(wall, TimeType::LocalTime).offset,
        -5 * HOUR as i32
    );
    zone.set_time_zone("Asia/Kathmandu").unwrap();
    assert_eq!(
        zone.local_time_offset(wall, TimeType::LocalTime).offset,
        20_700_000
    );
    zone.clear_for_time_zone_change();
    assert_eq!(
        zone.local_time_offset(wall, TimeType::LocalTime).offset,
        20_700_000
    );
}

#[test]
fn local_time_cache_bounds_repeated_lookups() {
    let calls = std::cell::Cell::new(0_u32);
    let mut cache = DstCache::new();
    let lookup = |cache: &mut DstCache, ms: i64| {
        cache.local_time_offset(ms, TimeType::LocalTime, &mut |m, t| {
            calls.set(calls.get() + 1);
            fake_zone(m, t)
        })
    };
    let day = 86_400_000_i64;
    for i in 0..1000 {
        let ms = i * day / 3;
        assert_eq!(
            lookup(&mut cache, ms),
            fake_zone(ms as f64, TimeType::LocalTime),
            "{ms}"
        );
    }
    for i in (0..1000).rev() {
        let ms = i * day / 3;
        assert_eq!(
            lookup(&mut cache, ms),
            fake_zone(ms as f64, TimeType::LocalTime),
            "{ms}"
        );
    }
    // A repeated lookup is a hit, not a new question to the source.
    let before = calls.get();
    for _ in 0..100 {
        let _ = lookup(&mut cache, 150 * day);
    }
    assert!(calls.get() - before <= 5, "{}", calls.get() - before);
    // The epoch counter wraps by resetting the cache, not by growing without bound.
    cache.epoch = u64::from(u32::MAX) + 1;
    assert_eq!(
        lookup(&mut cache, 150 * day),
        fake_zone((150 * day) as f64, TimeType::LocalTime)
    );
    assert!(cache.epoch < 100);
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 11
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }
}

// ---------------------------------------------------------------------------
// Differential tests against the native jsc shell.
// ---------------------------------------------------------------------------

/// The shell and the build it belongs to, named by `NATIVE_JSC` and `WEBKIT_RELEASE`. Panics
/// if either is unset or wrong: a caller only gets here when the native comparison was
/// explicitly requested.
fn native() -> (PathBuf, PathBuf) {
    let jsc = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell"),
    );
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE")
            .expect("WEBKIT_RELEASE must name the pinned WebKit release directory"),
    );
    assert!(
        jsc.is_file(),
        "NATIVE_JSC does not name a file: {}",
        jsc.display()
    );
    assert!(
        release.join("lib").is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    (jsc, release)
}

const NATIVE_TIMEOUT: Duration = Duration::from_secs(120);

/// Runs `script` in the native shell with `input` on its standard input and returns its output
/// lines. `zone` sets `TZ`; `None` leaves the environment as the test process has it. Kills the
/// shell and fails if it takes longer than [`NATIVE_TIMEOUT`].
fn run_shell(zone: Option<&str>, script: &str, input: String) -> Vec<String> {
    let (jsc, release) = native();
    let mut command = Command::new(jsc);
    if let Some(zone) = zone {
        command.env("TZ", zone);
    }
    // The native shell finds its shared library through the platform's loader variable.
    #[cfg(target_os = "macos")]
    let library_path_var = "DYLD_LIBRARY_PATH";
    #[cfg(not(target_os = "macos"))]
    let library_path_var = "LD_LIBRARY_PATH";
    let mut child = command
        .env(library_path_var, release.join("lib"))
        .args(["-e", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start the native shell");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let writer = std::thread::spawn(move || {
        // A write error means the shell died; the wait below reports it.
        let _ = stdin.write_all(input.as_bytes());
    });
    let (sender, receiver) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut output = String::new();
        stdout.read_to_string(&mut output).unwrap();
        sender.send(output).unwrap();
    });
    let deadline = Instant::now() + NATIVE_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the native shell did not finish within {NATIVE_TIMEOUT:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "the native shell failed: {status}");
    writer.join().unwrap();
    reader.join().unwrap();
    receiver
        .recv()
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// What an operation gave back.
#[derive(Clone, Debug, PartialEq)]
enum Out {
    Num(f64),
    Text(String),
}

/// A return value and the time value of the object afterwards.
#[derive(Clone, Debug)]
struct Outcome {
    ret: Out,
    time: f64,
}

/// Equal as `Object.is` says: NaN is NaN, and `-0` is not `+0`.
fn same_num(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits()
}

fn same(a: &Outcome, b: &Outcome) -> bool {
    same_num(a.time, b.time)
        && match (&a.ret, &b.ret) {
            (Out::Num(x), Out::Num(y)) => same_num(*x, *y),
            (x, y) => x == y,
        }
}

fn js_num(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_owned()
    } else if x.is_infinite() {
        if x < 0.0 { "-Infinity" } else { "Infinity" }.to_owned()
    } else {
        format!("{x:?}")
    }
}

fn parse_num(s: &str) -> f64 {
    match s {
        "-0" => -0.0,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => s.parse().unwrap_or_else(|_| panic!("not a number: {s:?}")),
    }
}

/// One operation: a time value, a method and its arguments.
type Case = (f64, &'static str, Vec<f64>);

const GETTERS: &[&str] = &[
    "getTime",
    "getFullYear",
    "getMonth",
    "getDate",
    "getDay",
    "getHours",
    "getMinutes",
    "getSeconds",
    "getMilliseconds",
    "getTimezoneOffset",
    "getYear",
    "toString",
    "toDateString",
    "toTimeString",
];
/// The local setters, each with the number of arguments it uses.
const SETTERS: &[(&str, usize)] = &[
    ("setMilliseconds", 1),
    ("setSeconds", 2),
    ("setMinutes", 3),
    ("setHours", 4),
    ("setDate", 1),
    ("setMonth", 2),
    ("setFullYear", 3),
    ("setYear", 1),
];

/// Runs one operation the way the host function would, on a date holding `time` (clipped, like
/// `new Date(time)`), in `zone`.
fn run_rust(zone: &mut DateCache, time: f64, method: &str, args: &[f64]) -> Outcome {
    let mut date = LocalDate::new(time_clip(time));
    let num = Out::Num;
    let ret = match method {
        "getTime" => num(date.get_time()),
        "getFullYear" => num(date.get_full_year(zone)),
        "getMonth" => num(date.get_month(zone)),
        "getDate" => num(date.get_date(zone)),
        "getDay" => num(date.get_day(zone)),
        "getHours" => num(date.get_hours(zone)),
        "getMinutes" => num(date.get_minutes(zone)),
        "getSeconds" => num(date.get_seconds(zone)),
        "getMilliseconds" => num(date.get_milliseconds()),
        "getTimezoneOffset" => num(date.get_timezone_offset(zone)),
        "getYear" => num(date.get_year(zone)),
        "toString" => Out::Text(zone.to_date_time_string(date.get_time())),
        "toDateString" => Out::Text(zone.to_date_string(date.get_time())),
        "toTimeString" => Out::Text(zone.to_time_string(date.get_time())),
        "setMilliseconds" => num(date.set_milliseconds(zone, args)),
        "setSeconds" => num(date.set_seconds(zone, args)),
        "setMinutes" => num(date.set_minutes(zone, args)),
        "setHours" => num(date.set_hours(zone, args)),
        "setDate" => num(date.set_date(zone, args)),
        "setMonth" => num(date.set_month(zone, args)),
        "setFullYear" => num(date.set_full_year(zone, args)),
        "setYear" => num(date.set_year(zone, args)),
        "Date" => num(zone.date_from_components(args, TimeType::LocalTime)),
        _ => panic!("unknown method {method}"),
    };
    Outcome {
        ret,
        time: date.get_time(),
    }
}

/// Reads `count`, then one `time TAB method TAB args` line per case, runs each on a fresh
/// `new Date(time)` and prints `kind TAB result TAB time-afterwards`. The method `Date` builds
/// a date from the arguments, as local time, and reads it back.
const OPS_SCRIPT: &str = r#"
var fmt = function (x) { return Object.is(x, -0) ? "-0" : String(x); };
var n = +readline();
for (var i = 0; i < n; i++) {
  var p = readline().split("\t");
  var d = new Date(Number(p[0]));
  var args = p[2] === "" ? [] : p[2].split(",").map(Number);
  var r, k;
  if (p[1] === "Date") {
    r = new (Function.prototype.bind.apply(Date, [null].concat(args)))().getTime();
  } else {
    r = d[p[1]].apply(d, args);
  }
  k = typeof r === "string" ? "s" : "n";
  print(k + "\t" + (k === "n" ? fmt(r) : r) + "\t" + fmt(d.getTime()));
}
"#;

const PARSE_SCRIPT: &str = r#"
var n = +readline();
for (var i = 0; i < n; i++) print(String(Date.parse(readline())));
"#;

/// Runs every case in the native shell under `tz` (or the inherited environment) and compares
/// it with `zone`. Returns how many left a valid date.
fn compare_ops(tz: Option<&str>, zone: &mut DateCache, cases: &[Case]) -> usize {
    let mut input = format!("{}\n", cases.len());
    for (time, method, args) in cases {
        let args: Vec<String> = args.iter().map(|&a| js_num(a)).collect();
        input.push_str(&format!(
            "{}\t{method}\t{}\n",
            js_num(*time),
            args.join(",")
        ));
    }
    let lines = run_shell(tz, OPS_SCRIPT, input);
    assert_eq!(lines.len(), cases.len());
    let mut valid = 0;
    for ((time, method, args), line) in cases.iter().zip(&lines) {
        let mut parts = line.split('\t');
        let (kind, ret, after) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        let expected = Outcome {
            ret: if kind == "n" {
                Out::Num(parse_num(ret))
            } else {
                Out::Text(ret.to_owned())
            },
            time: parse_num(after),
        };
        let actual = run_rust(zone, *time, method, args);
        assert!(
            same(&actual, &expected),
            "{} new Date({}).{method}({}): rust {actual:?}, jsc {expected:?}",
            zone.time_zone_id(),
            js_num(*time),
            args.iter()
                .map(|&a| js_num(a))
                .collect::<Vec<_>>()
                .join(", ")
        );
        valid += usize::from(!expected.time.is_nan());
    }
    valid
}

/// Compares `Date.parse` of every string with `zone`'s.
fn compare_parse(tz: Option<&str>, zone: &mut DateCache, strings: &[String]) -> usize {
    let mut input = format!("{}\n", strings.len());
    for s in strings {
        assert!(s.is_ascii() && !s.contains('\n'));
        input.push_str(s);
        input.push('\n');
    }
    let lines = run_shell(tz, PARSE_SCRIPT, input);
    assert_eq!(lines.len(), strings.len());
    let mut parsed = 0;
    for (s, line) in strings.iter().zip(&lines) {
        let expected = parse_num(line);
        let units: Vec<u16> = s.encode_utf16().collect();
        let actual = zone.date_parse(&units);
        assert!(
            same_num(actual, expected),
            "{} Date.parse({s:?}): rust {actual}, jsc {expected}",
            zone.time_zone_id()
        );
        parsed += usize::from(!actual.is_nan());
    }
    parsed
}

/// The zones the task names, then others that exercise something else: a quarter-hour and a
/// half-hour from UTC, DST suspended for Ramadan, a day skipped by moving across the date line,
/// negative DST, and a zone that gave up DST.
const ZONES: &[&str] = &[
    "UTC",
    "America/New_York",
    "Australia/Lord_Howe",
    "Asia/Jerusalem",
    "Asia/Kathmandu",
    "America/St_Johns",
    "Pacific/Chatham",
    "Africa/Cairo",
    "Pacific/Apia",
    "Europe/Dublin",
    "America/Sao_Paulo",
    "Asia/Tehran",
];

const RANGE_START_MS: i64 = -2_208_988_800_000; // 1900-01-01T00:00:00Z
const RANGE_END_MS: i64 = 4_102_444_800_000; // 2100-01-01T00:00:00Z

/// Every instant in 1900 to 2100 at which the offset changes, to the millisecond, found by
/// stepping and bisecting ICU's uncached answer.
fn transitions(zone: &mut DateCache) -> Vec<i64> {
    const STEP_MS: i64 = 12 * HOUR;
    let mut found = Vec::new();
    let mut previous = zone.uncached_local_time_offset(RANGE_START_MS as f64, TimeType::UtcTime);
    let mut at = RANGE_START_MS;
    while at < RANGE_END_MS {
        let next = at + STEP_MS;
        let offset = zone.uncached_local_time_offset(next as f64, TimeType::UtcTime);
        if offset != previous {
            // `previous` holds at `at`, and something else at `next`: bisect.
            let (mut low, mut high) = (at, next);
            for _ in 0..40 {
                if high - low <= 1 {
                    break;
                }
                let middle = low + (high - low) / 2;
                if zone.uncached_local_time_offset(middle as f64, TimeType::UtcTime) == previous {
                    low = middle;
                } else {
                    high = middle;
                }
            }
            found.push(high);
        }
        previous = offset;
        at = next;
    }
    found
}

/// Time values at the edges of every rule, shared with the UTC tests.
fn boundary_times() -> Vec<f64> {
    let mut times = vec![
        0.0,
        -0.0,
        1.0,
        -1.0,
        999.0,
        -999.0,
        86_399_999.0,
        -86_400_001.0,
        MAX,
        -MAX,
        MAX - 1.0,
        -MAX + 1.0,
        MAX - 86_400_000.0,
        -MAX + 86_400_000.0,
        f64::NAN,
    ];
    for (y, m, d) in [
        (-271_821.0, 3.0, 20.0),
        (-4.0, 1.0, 29.0),
        (0.0, 0.0, 1.0),
        (1582.0, 9.0, 14.0),
        (1883.0, 10.0, 18.0),
        (1900.0, 1.0, 28.0),
        (1969.0, 11.0, 31.0),
        (1970.0, 0.0, 1.0),
        (2000.0, 1.0, 29.0),
        (2038.0, 0.0, 19.0),
        (2100.0, 2.0, 1.0),
        (9999.0, 11.0, 31.0),
        (10_000.0, 0.0, 1.0),
        (275_760.0, 8.0, 13.0),
    ] {
        for (h, mi, s) in [(0.0, 0.0, 0.0), (23.0, 59.0, 59.0), (12.0, 30.0, 15.0)] {
            // `Date.UTC` maps the years 0..=99 to 19xx, so the year goes in with a setter.
            let mut date = crate::date_utc::UtcDate::new(date_utc(&[2000.0, m, d, h, mi, s, 0.0]));
            date.set_utc_full_year(&[y, m, d]);
            times.push(date.get_time());
        }
    }
    times
}

/// Arguments at the edges of the rules.
const ARGUMENTS: &[f64] = &[
    0.0,
    -0.0,
    1.0,
    -1.0,
    2.0,
    11.0,
    12.0,
    13.0,
    23.0,
    24.0,
    25.0,
    31.0,
    32.0,
    59.0,
    60.0,
    61.0,
    99.0,
    100.0,
    999.0,
    1000.0,
    -1000.0,
    0.9,
    -0.9,
    1.5,
    1900.0,
    1970.0,
    2000.0,
    2021.0,
    9999.0,
    10_000.0,
    1e9,
    2_147_483_648.0,
    275_760.0,
    275_761.0,
    -271_821.0,
    -271_822.0,
    1e21,
    8.64e15,
    f64::NAN,
    f64::INFINITY,
    f64::NEG_INFINITY,
];

/// The calendar fields of `ms` read in `zone`, with the milliseconds.
fn local_fields(zone: &mut DateCache, ms: i64) -> Option<[f64; 7]> {
    let t = zone.ms_to_gregorian_date_time(ms as f64, TimeType::LocalTime);
    t.is_valid().then(|| {
        [
            f64::from(t.year()),
            f64::from(t.month()),
            f64::from(t.month_day()),
            f64::from(t.hour()),
            f64::from(t.minute()),
            f64::from(t.second()),
            ms.rem_euclid(1000) as f64,
        ]
    })
}

/// Times a few hours either side of up to `limit` transitions, evenly chosen: every ten
/// minutes, and the instant, a millisecond and a second either side of it.
fn near_transitions(found: &[i64], limit: usize) -> Vec<i64> {
    let stride = found.len().div_ceil(limit).max(1);
    let mut times = Vec::new();
    for &t in found.iter().step_by(stride) {
        for minutes in (-180..=180).step_by(10) {
            times.push(t + minutes * MINUTE);
        }
        for d in [-1000, -1, 0, 1, 999, 1000] {
            times.push(t + d);
        }
        // The same wall-clock minute as the transition's, from either side.
        times.push(t - 1);
        times.push(t + 1);
    }
    times
}

fn pad(value: f64, width: usize) -> String {
    format!("{:0width$}", value as i64)
}

/// Strings for a wall-clock reading, in the ES5 format and two legacy ones. Only for years that
/// all three can express.
fn date_strings(fields: [f64; 7]) -> Vec<String> {
    let [year, month, day, hour, minute, second, ms] = fields;
    if !(1000.0..=9999.0).contains(&year) {
        return Vec::new();
    }
    let month_name = crate::calendar::MONTH_NAME[month as usize];
    vec![
        format!(
            "{}-{}-{}T{}:{}:{}.{}",
            pad(year, 4),
            pad(month + 1.0, 2),
            pad(day, 2),
            pad(hour, 2),
            pad(minute, 2),
            pad(second, 2),
            pad(ms, 3)
        ),
        format!(
            "{month_name} {} {} {}:{}:{}",
            day as i64,
            year as i64,
            pad(hour, 2),
            pad(minute, 2),
            pad(second, 2)
        ),
        format!(
            "{}/{}/{} {}:{}",
            month as i64 + 1,
            day as i64,
            year as i64,
            hour as i64,
            pad(minute, 2)
        ),
    ]
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_around_every_kind_of_transition() {
    let mut total = 0;
    for &zone_id in ZONES {
        let mut zone = cache(zone_id);
        let found = transitions(&mut zone);
        if zone_id != "UTC" {
            assert!(
                found.len() >= 2,
                "{zone_id} has {} transitions",
                found.len()
            );
        }
        let mut times = near_transitions(&found, 60);
        // And a sweep across the whole period, so that a zone with no transitions still runs.
        times.extend((0..400).map(|i| RANGE_START_MS + i * 180 * 86_400_000 + 12_345));
        let mut cases: Vec<Case> = Vec::new();
        let mut strings: Vec<String> = Vec::new();
        for &ms in &times {
            for method in [
                "getHours",
                "getMinutes",
                "getTimezoneOffset",
                "getDate",
                "toString",
            ] {
                cases.push((ms as f64, method, Vec::new()));
            }
            // Read the wall clock, then ask both sides to turn it back into an instant. That
            // is where gaps and overlaps decide the answer.
            if let Some(fields) = local_fields(&mut zone, ms) {
                cases.push((0.0, "Date", fields.to_vec()));
                cases.push((0.0, "Date", fields[..5].to_vec()));
                cases.push((ms as f64, "setHours", vec![fields[3], fields[4]]));
                cases.push((ms as f64, "setMinutes", vec![fields[4], fields[5]]));
                cases.push((ms as f64, "setDate", vec![fields[2]]));
                cases.push((
                    ms as f64,
                    "setFullYear",
                    vec![fields[0], fields[1], fields[2]],
                ));
                // And the same readings shifted across the transition's neighbourhood.
                for shift in [-1.0, 1.0, 60.0, -60.0] {
                    cases.push((ms as f64, "setMinutes", vec![fields[4] + shift]));
                }
                strings.extend(date_strings(fields));
            }
        }
        let valid = compare_ops(Some(zone_id), &mut zone, &cases);
        assert!(
            valid > cases.len() / 2,
            "{zone_id}: only {valid} of {} valid",
            cases.len()
        );
        let parsed = compare_parse(Some(zone_id), &mut zone, &strings);
        assert!(
            strings.is_empty() || parsed > strings.len() / 2,
            "{zone_id}: only {parsed} parsed"
        );
        eprintln!(
            "{zone_id}: {} transitions, {} operations, {} strings",
            found.len(),
            cases.len(),
            strings.len()
        );
        total += cases.len() + strings.len();
    }
    assert!(total > 100_000, "{total}");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_on_boundaries_and_random_operations() {
    let times = boundary_times();
    let mut total = 0;
    for (index, &zone_id) in ZONES.iter().enumerate() {
        let mut zone = cache(zone_id);
        let mut rng = Lcg(0x7a0e + index as u64);
        let mut cases: Vec<Case> = Vec::new();
        // Every getter and formatter at every boundary time.
        for &time in &times {
            for &method in GETTERS {
                cases.push((time, method, Vec::new()));
            }
        }
        // Every setter with every single argument at every boundary time.
        for &time in &times {
            for &(method, _) in SETTERS {
                cases.push((time, method, Vec::new()));
                for &a in ARGUMENTS {
                    cases.push((time, method, vec![a]));
                }
            }
        }
        // Random operations, mostly in the years people use.
        let methods: Vec<&'static str> = GETTERS
            .iter()
            .copied()
            .chain(SETTERS.iter().map(|s| s.0))
            .collect();
        for _ in 0..12_000 {
            let time = match rng.below(4) {
                0 => rng.pick(&times),
                1 => (rng.next() % 17_280_000_000_000_001) as f64 - 8_640_000_000_000_000.0,
                _ => (rng.next() % 6_000_000_000_000) as f64 - 1_500_000_000_000.0,
            };
            let method = rng.pick(&methods);
            let args = (0..rng.below(6))
                .map(|_| match rng.below(3) {
                    0 => rng.pick(ARGUMENTS),
                    1 => (rng.next() % 4001) as f64 - 2000.0,
                    _ => (rng.next() % 100) as f64,
                })
                .collect();
            cases.push((time, method, args));
        }
        // The local constructor with two to seven arguments.
        for _ in 0..8_000 {
            let args: Vec<f64> = (0..2 + rng.below(6))
                .map(|i| match i {
                    0 => 1800.0 + rng.below(400) as f64,
                    1 => rng.below(14) as f64 - 1.0,
                    2 => rng.below(34) as f64 - 1.0,
                    3 => rng.below(26) as f64 - 1.0,
                    _ => rng.below(62) as f64 - 1.0,
                })
                .collect();
            cases.push((0.0, "Date", args));
        }
        let valid = compare_ops(Some(zone_id), &mut zone, &cases);
        assert!(
            valid > cases.len() / 3,
            "{zone_id}: only {valid} of {} valid",
            cases.len()
        );
        eprintln!("{zone_id}: {} operations, {valid} valid", cases.len());
        total += cases.len();
    }
    assert!(total > 100_000, "{total}");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_when_parsing_strings() {
    let months = [
        "Jan", "February", "mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let zones = [
        "",
        " GMT",
        " UTC",
        " EST",
        " PDT",
        " +0100",
        " -0800",
        " GMT+05:45",
        " Z",
    ];
    let times = [
        "",
        " 00:00",
        " 02:30",
        " 01:30",
        " 12:00 AM",
        " 12:30 PM",
        " 23:59:59",
        " 3:05:07 am",
    ];
    for (index, &zone_id) in ZONES.iter().enumerate() {
        let mut zone = cache(zone_id);
        let mut rng = Lcg(0x9a85 + index as u64);
        let mut strings: Vec<String> = Vec::new();
        for _ in 0..6000 {
            let (year, month, day) = (1950 + rng.below(100), rng.below(12), 1 + rng.below(28));
            let (time, tz) = (rng.pick(&times), rng.pick(&zones));
            strings.push(match rng.below(6) {
                0 => format!("{} {day} {year}{time}{tz}", months[month]),
                1 => format!("{day} {} {year}{time}{tz}", months[month]),
                2 => format!("{}/{day}/{year}{time}{tz}", month + 1),
                3 => format!(
                    "{year}-{:02}-{day:02}T{:02}:{:02}:00{}",
                    month + 1,
                    rng.below(24),
                    rng.below(60),
                    rng.pick(&["", "Z", "+01:00", "-08:00", "+05:45"])
                ),
                4 => format!("{year}-{:02}-{day:02}", month + 1),
                _ => format!("{year}/{}/{day}{time}{tz}", month + 1),
            });
        }
        // Local readings on the wall-clock edges of every kind of transition.
        let found = transitions(&mut zone);
        for t in near_transitions(&found, 40) {
            if let Some(fields) = local_fields(&mut zone, t) {
                strings.extend(date_strings(fields));
            }
        }
        strings.sort();
        strings.dedup();
        let parsed = compare_parse(Some(zone_id), &mut zone, &strings);
        assert!(
            parsed > strings.len() / 3,
            "{zone_id}: only {parsed} of {} parsed",
            strings.len()
        );
        eprintln!("{zone_id}: {} strings, {parsed} parsed", strings.len());
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_in_the_host_zone() {
    // The shell inherits this process's environment, so both see the same `TZ` or system
    // setting; the zone is whichever ICU makes of it.
    let mut zone = DateCache::host().expect("a host time zone");
    let mut rng = Lcg(0x4057);
    let times = boundary_times();
    let mut cases: Vec<Case> = Vec::new();
    for &time in &times {
        for &method in GETTERS {
            cases.push((time, method, Vec::new()));
        }
    }
    for _ in 0..10_000 {
        let time = (rng.next() % 6_000_000_000_000) as f64 - 1_500_000_000_000.0;
        cases.push((time, rng.pick(GETTERS), Vec::new()));
        cases.push((
            time,
            "setHours",
            vec![rng.pick(ARGUMENTS), rng.pick(ARGUMENTS)],
        ));
        cases.push((
            0.0,
            "Date",
            vec![
                1990.0 + rng.below(40) as f64,
                rng.below(12) as f64,
                1.0 + rng.below(28) as f64,
                rng.below(24) as f64,
                rng.below(60) as f64,
            ],
        ));
    }
    let valid = compare_ops(None, &mut zone, &cases);
    eprintln!(
        "host zone {}: {} operations, {valid} valid",
        zone.time_zone_id(),
        cases.len()
    );
    assert!(valid > cases.len() / 3);
}
