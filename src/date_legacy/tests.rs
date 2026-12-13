// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the legacy date parser.
//!
//! The always-run tests use values recorded once from the pinned native `jsc` shell
//! (`TZ=UTC`) and hand-checked properties. The live differential tests are `#[ignore]`d:
//! they run generated strings and mutations of them through the shell and compare every
//! result with [`date_parse`], and they need two environment variables,
//! `NATIVE_JSC` (the shell) and `WEBKIT_RELEASE` (the build directory, whose `lib` holds
//! the shared library the shell loads):
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release cargo test -- --include-ignored
//! ```
//!
//! Run explicitly, they fail, rather than skip, if either is missing, and the shell is
//! killed if it does not finish in two minutes.

use super::*;
use crate::date_parse::{Es5Parse, parse_es5_date};
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn utc_zone(_: i64, _: TimeType) -> LocalTimeOffset {
    LocalTimeOffset::new(false, 0)
}

/// Asia/Kolkata has been a fixed UTC+05:30 without DST since 1945.
fn kolkata(_: i64, _: TimeType) -> LocalTimeOffset {
    LocalTimeOffset::new(false, 19_800_000)
}

fn no_zone(_: i64, _: TimeType) -> LocalTimeOffset {
    panic!("this result must not consult the time zone");
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn legacy(s: &str) -> ParsedDate {
    parse_legacy_date(s.as_bytes())
}

fn same(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a == b
}

/// `Date.parse` of each string in the native shell with `TZ=UTC` (`None` is NaN).
const NATIVE_UTC: &[(&str, Option<i64>)] = &[
    ("Sat, 01 Jan 2000 08:00:00 GMT", Some(946713600000)),
    ("Sat, 01-Jan-2000 08:00:00 GMT", Some(946713600000)),
    ("Tuesday, 09-Nov-99 23:12:40 GMT", Some(942189160000)),
    ("01 Jan 99 22:00 +0100", Some(915224400000)),
    ("Wednesday January 09 1999 23:12:40 GMT", Some(915923560000)),
    ("January 09 23:12:40 GMT 1999", Some(915923560000)),
    ("Jan 1 2000", Some(946684800000)),
    ("1 Jan 2000", Some(946684800000)),
    ("JANUARY 2, 2000", Some(946771200000)),
    ("sept 5 2005", Some(1125878400000)),
    ("Sep 5 2005", Some(1125878400000)),
    ("Septembxyz 5 2005", Some(1125878400000)),
    ("Janu 5 2005", Some(1104883200000)),
    ("Ja 5 2005", None),
    ("January29 2001", Some(980726400000)),
    ("Jan 1", Some(946684800000)),
    ("Feb 29", Some(951782400000)),
    ("Feb 31 2000", Some(951955200000)),
    ("Apr 31 2001", Some(988675200000)),
    ("Dec 25 49", Some(2524003200000)),
    ("Dec 25 50", Some(-600220800000)),
    ("Dec 25 99", Some(946080000000)),
    ("Dec 25 00", Some(977702400000)),
    ("Dec 25 100", Some(-58980528000000)),
    ("Dec 25 0049", Some(2524003200000)),
    ("Jan 1 -5", Some(-62324985600000)),
    ("Jan 1 2000 (comment (nested)) 10:00", Some(946720800000)),
    ("(leading) Jan 1 2000", Some(946684800000)),
    ("Jan 1 2000 (unclosed", Some(946684800000)),
    ("12/31/1999", Some(946598400000)),
    ("12/31/1999 11:59 PM", Some(946684740000)),
    ("1/2/2000 10:00", Some(946807200000)),
    ("13/1/2000", None),
    ("0/1/2000", None),
    ("12/0/2000", None),
    ("12/32/2000", None),
    ("2000/01/02", Some(946771200000)),
    ("2000/1/2 10:00", Some(946807200000)),
    ("2000/13/02", None),
    ("2000/01", None),
    ("99999999999/01/01", None),
    ("Jan 1 2000 10:00", Some(946720800000)),
    ("Jan 1 2000 10:00 GMT", Some(946720800000)),
    ("Jan 1 2000 10:00 UTC", Some(946720800000)),
    ("Jan 1 2000 10:00 UT", Some(946720800000)),
    ("Jan 1 2000 10:00 est", Some(946738800000)),
    ("Jan 1 2000 10:00 EDT", Some(946735200000)),
    ("Jan 1 2000 10:00 CST", Some(946742400000)),
    ("Jan 1 2000 10:00 CDT", Some(946738800000)),
    ("Jan 1 2000 10:00 MST", Some(946746000000)),
    ("Jan 1 2000 10:00 MDT", Some(946742400000)),
    ("Jan 1 2000 10:00 PST", Some(946749600000)),
    ("Jan 1 2000 10:00 PDT", Some(946746000000)),
    ("Jan 1 2000 10:00 PSTX", None),
    ("Jan 1 2000 10:00 XYZ", None),
    ("Jan 1 2000 10:00 +0100", Some(946717200000)),
    ("Jan 1 2000 10:00 -0800", Some(946749600000)),
    ("Jan 1 2000 10:00 +01:00", Some(946717200000)),
    ("Jan 1 2000 10:00 GMT+05:30", Some(946701000000)),
    ("Jan 1 2000 10:00 GMT-0800", Some(946749600000)),
    ("Jan 1 2000 10:00 +5", Some(946702800000)),
    ("Jan 1 2000 10:00 +24", Some(946719360000)),
    ("Jan 1 2000 10:00 +23", Some(946638000000)),
    ("Jan 1 2000 10:00 +2400", Some(946634400000)),
    ("Jan 1 2000 10:00 +9959", Some(946360860000)),
    ("Jan 1 2000 10:00 +9960", None),
    ("Jan 1 2000 10:00 +10000", None),
    ("Jan 1 2000 10:00 -9959", Some(947080740000)),
    ("Jan 1 2000 10:00 +05:", None),
    ("Jan 1 2000 10:00 +05:99", Some(946696860000)),
    ("Jan 1 2000 10:00 +1:2147483646", Some(129795736200000)),
    ("Jan 1 2000 10:00 -1:2147483646", Some(-127902294600000)),
    ("Jan 1 2000 10:00 +100:0", Some(946360800000)),
    ("Jan 1 2000 10:00:30", Some(946720830000)),
    ("Jan 1 2000 10:00:60", None),
    ("Jan 1 2000 10:60", None),
    ("Jan 1 2000 24:00", None),
    ("Jan 1 2000 23:59:59", Some(946771199000)),
    ("Jan 1 2000 12:00 AM", Some(946684800000)),
    ("Jan 1 2000 12:30 am", Some(946686600000)),
    ("Jan 1 2000 12:30 PM", Some(946729800000)),
    ("Jan 1 2000 1:00pm", None),
    ("Jan 1 2000 11:59:59 PM", Some(946771199000)),
    ("Jan 1 2000 13:00 PM", None),
    ("Jan 1 2000 13:00 AM", None),
    ("Jan 1 2000 0:00 AM", Some(946684800000)),
    ("Jan 1 2000 at 10:00", Some(946720800000)),
    ("Jan 1 2000, 10:00", Some(946720800000)),
    ("Jan 1 2000 10:00 foo", None),
    ("Jan 1 2000 10", None),
    ("Jan 1 10:00:00 2000", Some(946720800000)),
    ("Jan 1 10:00:00 GMT 2000", Some(946720800000)),
    ("Jan 1 10:00:00 2000 GMT", Some(946720800000)),
    ("Jan 1 10:00 +0100 2000", Some(946717200000)),
    ("Jan 1 2000 10:00 2001", None),
    ("10 Jan 2000", Some(947462400000)),
    ("Jan 0 2000", None),
    ("Jan 32 2000", None),
    ("Jan 31 2000", Some(949276800000)),
    ("Feb 29 2001", Some(983404800000)),
    ("Foo 1 2000", None),
    ("Jan Foo 1 2000", None),
    ("Jan Sat 1 2000", None),
    ("Sat Jan 1 2000", Some(946684800000)),
    ("Sat, Jan 1 2000", Some(946684800000)),
    ("Sat Foo 1 2000", None),
    ("275760 Sep 13 00:00:00 GMT", None),
    ("Sep 13 275760 00:00:00 GMT", Some(8640000000000000)),
    ("Sep 13 275760 00:00:01 GMT", None),
    ("Sep 13 275760 00:00:00 -0100", None),
    ("Sep 13 275760 01:00:00 +0100", None),
    ("Apr 20 -271821 00:00:00 GMT", Some(-8640000000000000)),
    ("Jan 1 1970 00:00:00 GMT", Some(0)),
    ("Jan 1 1970 00:00:00", Some(0)),
    ("Dec 31 1969 23:59:59 GMT", Some(-1000)),
    ("Jan 1 0000 GMT", Some(946684800000)),
    ("Jan 1 100 GMT", Some(-59011459200000)),
    ("Jan 1 99999 GMT", Some(3093496444800000)),
    ("Jan 1 2147483646 GMT", None),
    ("Jan 1 2147483647 GMT", None),
    ("Jan 1 12345678901 GMT", None),
    ("1 2 2000", None),
    ("1-2-2000", None),
    ("1-Jan-2000", Some(946684800000)),
    ("01-Jan", None),
    ("Jan-01-2000", Some(946684800000)),
    ("Jan,1,2000", Some(946684800000)),
    ("Jan, 1, 2000", Some(946684800000)),
    ("Jan 1,2000", Some(946684800000)),
    ("Jan1 2000", Some(946684800000)),
    ("Jan 1 2000 GMT+", None),
    ("Jan 1 2000 GMT +0100", None),
    ("Jan 1 2000 GMT EST", None),
    ("Jan 1 2000 EST GMT", None),
    ("Jan 1 2000 UTC+0100", Some(946681200000)),
    ("Jan 1 2000 10:00 UTC-5", Some(946738800000)),
    (" Jan 1 2000", Some(946684800000)),
    ("Jan 1 2000 ", Some(946684800000)),
    ("Jan   1   2000", Some(946684800000)),
    ("Jan\t1\t2000", Some(946684800000)),
];

#[test]
fn matches_recorded_native_results() {
    for &(text, expected) in NATIVE_UTC {
        let actual = date_parse(&units(text), utc_zone);
        let expected = expected.map_or(f64::NAN, |v| v as f64);
        assert!(
            same(actual, expected),
            "{text:?}: rust {actual}, jsc {expected}"
        );
    }
}

#[test]
fn month_names_match_on_the_first_three_letters() {
    let names = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    for (index, name) in names.iter().enumerate() {
        let index = index as i64;
        assert_eq!(find_month(name.as_bytes()), index, "{name}");
        assert_eq!(find_month(&name.as_bytes()[..3]), index, "{name}");
        assert_eq!(find_month(name.to_uppercase().as_bytes()), index, "{name}");
        assert_eq!(find_month(format!("{name}xyz").as_bytes()), index, "{name}");
    }
    assert_eq!(find_month(b"Sept"), 8);
    assert_eq!(find_month(b"mAy"), 4);
    // Too short, not a month, or a match that is not aligned to a name ("anf" is inside
    // "janfeb").
    for s in [
        &b""[..],
        b"ja",
        b"jx",
        b"foo",
        b"anf",
        b"ebm",
        b"nfe",
        b"1an",
        b"\xe9an",
    ] {
        assert_eq!(find_month(s), -1, "{s:?}");
    }
}

#[test]
fn comments_nest_and_count_as_space() {
    let rest = |s: &str| {
        let mut bytes = s.as_bytes();
        skip_spaces_and_comments(&mut bytes);
        String::from_utf8(bytes.to_vec()).unwrap()
    };
    assert_eq!(rest("  \t\n x"), "x");
    assert_eq!(rest("(a) x"), "x");
    assert_eq!(rest("(a (b) c) (d) x"), "x");
    assert_eq!(rest("(a (b) c x"), "");
    assert_eq!(rest("x (a)"), "x (a)");
    // A stray ')' is not a comment and stops the scan.
    assert_eq!(rest(") x"), ") x");
}

#[test]
fn two_digit_years_pivot_at_fifty() {
    let year_of = |s: &str| {
        let value = legacy(s).value;
        assert!(!value.is_nan(), "{s}");
        crate::calendar::ms_to_year(value)
    };
    assert_eq!(year_of("Jan 1 00 GMT"), 2000);
    assert_eq!(year_of("Jan 1 49 GMT"), 2049);
    assert_eq!(year_of("Jan 1 50 GMT"), 1950);
    assert_eq!(year_of("Jan 1 99 GMT"), 1999);
    // Three digits or a leading zero in four are not two-digit years.
    assert_eq!(year_of("Jan 1 100 GMT"), 100);
    assert_eq!(year_of("Jan 1 0049 GMT"), 2049);
    assert_eq!(year_of("Jan 1 -5 GMT"), -5);
    // No year at all is 2000, a leap year.
    assert_eq!(year_of("Jan 1"), 2000);
    assert_eq!(year_of("Feb 29"), 2000);
    assert_eq!(legacy("Feb 29"), legacy("Feb 29 2000"));
}

#[test]
fn only_field_ranges_are_validated() {
    let value = |s: &str| legacy(s).value;
    // The day is checked against 1..=31 only, so it rolls over into the next month.
    assert_eq!(value("Feb 30 2000 GMT"), value("Mar 1 2000 GMT"));
    assert_eq!(value("Feb 31 2000 GMT"), value("Mar 2 2000 GMT"));
    assert_eq!(value("Feb 29 2001 GMT"), value("Mar 1 2001 GMT"));
    assert_eq!(value("Apr 31 2001 GMT"), value("May 1 2001 GMT"));
    for bad in [
        "Jan 0 2000",
        "Jan 32 2000",
        "13/1/2000",
        "0/1/2000",
        "12/0/2000",
        "12/32/2000",
        "2000/13/1",
        "Jan 1 2000 24:00",
        "Jan 1 2000 23:60",
        "Jan 1 2000 10:00:60",
        "Jan 1 2000 13:00 pm",
        "Jan 1 2000 13:00 am",
        "Jan 1 2000 10:00 +10000",
        "Jan 1 2000 10:00 +9960",
        "Jan 1 2000 10:00 foo",
        "Jan 1 2000 10:00 2001",
        "Foo 1 2000",
        "Jan 1 2000 GMT EST",
        "",
        " ",
        "2000",
        "Jan",
    ] {
        assert!(legacy(bad).value.is_nan(), "{bad:?}");
    }
}

#[test]
fn a_string_with_no_zone_is_local_time() {
    let utc_midnight = 946_684_800_000.0;
    // Timezone-less: left as local milliseconds, flagged for the caller.
    for s in [
        "Jan 1 2000",
        "Jan 1 2000 00:00",
        "Jan 1 2000 00:00:00",
        "1/1/2000",
        "2000/01/01",
        "Sat, 01 Jan 2000",
        "Jan 1 2000 (GMT)",
        "Jan 1 2000 12:00 AM",
    ] {
        assert_eq!(
            legacy(s),
            ParsedDate {
                value: utc_midnight,
                is_local_time: true
            },
            "{s}"
        );
    }
    // Any explicit zone, GMT/UTC included, applies here and clears the flag.
    for s in [
        "Jan 1 2000 GMT",
        "Jan 1 2000 UTC",
        "Jan 1 2000 00:00 UT",
        "Jan 1 2000 00:00 +0000",
        "Jan 1 2000 00:00 -00:00",
        "Jan 1 2000 00:00 GMT+0",
    ] {
        assert_eq!(
            legacy(s),
            ParsedDate {
                value: utc_midnight,
                is_local_time: false
            },
            "{s}"
        );
    }
    assert_eq!(legacy("Jan 1 2000 01:00 +0100").value, utc_midnight);
    assert_eq!(legacy("Jan 1 2000 01:00 GMT+01:00").value, utc_midnight);
    assert_eq!(legacy("Dec 31 1999 19:00 EST").value, utc_midnight);
    assert_eq!(legacy("Dec 31 1999 16:00 PST").value, utc_midnight);
    assert_eq!(legacy("Dec 31 1999 17:00 PDT").value, utc_midnight);
    assert_eq!(
        legacy("Jan 1 2000 02:00 -22:00").value,
        utc_midnight + 86_400_000.0
    );
    // A failed parse is NaN, flagged as local.
    let failed = legacy("not a date");
    assert!(failed.value.is_nan() && failed.is_local_time);
}

#[test]
fn numeric_offsets_follow_the_original_rules() {
    // A number straight after the year would be read as an hour, so the zone follows a time.
    let midnight = legacy("Jan 1 2000 00:00 GMT").value;
    let at = |zone: &str| midnight - legacy(&format!("Jan 1 2000 00:00 {zone}")).value;
    // Under 24 an offset is hours, otherwise hhmm, and a colon makes it hours and minutes.
    assert_eq!(at("+5"), 5.0 * 3_600_000.0);
    assert_eq!(at("+05"), 5.0 * 3_600_000.0);
    assert_eq!(at("+23"), 23.0 * 3_600_000.0);
    assert_eq!(at("+24"), 24.0 * 60_000.0);
    assert_eq!(at("+0530"), 330.0 * 60_000.0);
    assert_eq!(at("+05:30"), 330.0 * 60_000.0);
    assert_eq!(at("-0800"), -480.0 * 60_000.0);
    assert_eq!(at("GMT-08:00"), -480.0 * 60_000.0);
    assert_eq!(at("+9959"), (99.0 * 60.0 + 59.0) * 60_000.0);
    assert_eq!(at("+05:99"), (5.0 * 60.0 + 99.0) * 60_000.0);
    assert_eq!(at("+100:0"), 6000.0 * 60_000.0);
    assert!(legacy("Jan 1 2000 00:00 +9960").value.is_nan());
    assert!(legacy("Jan 1 2000 00:00 -10000").value.is_nan());
    assert!(legacy("Jan 1 2000 00:00 +05:").value.is_nan());
    // The minutes after a colon are not range checked. 60 + 2147483646 overflows an int; the
    // native shell wraps it (recorded in `NATIVE_UTC`), and so does this port.
    assert_eq!(at("+1:2147483646"), -2_147_483_590.0 * 60_000.0);
    assert_eq!(at("-1:2147483646"), 2_147_483_590.0 * 60_000.0);
}

#[test]
fn time_forms_and_twelve_hour_clock() {
    let value = |s: &str| legacy(s).value;
    let base = value("Jan 1 2000 GMT");
    let hours = |h: f64, m: f64, s: f64| base + ((h * 60.0 + m) * 60.0 + s) * 1000.0;
    assert_eq!(value("Jan 1 2000 10:20 GMT"), hours(10.0, 20.0, 0.0));
    assert_eq!(value("Jan 1 2000 10:20:30 GMT"), hours(10.0, 20.0, 30.0));
    assert_eq!(value("Jan 1 2000, 10:20 GMT"), hours(10.0, 20.0, 0.0));
    assert_eq!(value("Jan 1 2000 at 10:20 GMT"), hours(10.0, 20.0, 0.0));
    assert_eq!(value("Jan 1 2000 AT 10:20 GMT"), hours(10.0, 20.0, 0.0));
    assert_eq!(value("Jan 1 2000 12:00 AM GMT"), hours(0.0, 0.0, 0.0));
    assert_eq!(value("Jan 1 2000 12:15 am GMT"), hours(0.0, 15.0, 0.0));
    assert_eq!(value("Jan 1 2000 1:15 AM GMT"), hours(1.0, 15.0, 0.0));
    assert_eq!(value("Jan 1 2000 12:00 PM GMT"), hours(12.0, 0.0, 0.0));
    assert_eq!(value("Jan 1 2000 1:15 pm GMT"), hours(13.0, 15.0, 0.0));
    assert_eq!(value("Jan 1 2000 11:59:59 PM GMT"), hours(23.0, 59.0, 59.0));
    // The year may follow the time, with or without a zone between.
    assert_eq!(value("Jan 1 10:20 GMT 2000"), hours(10.0, 20.0, 0.0));
    assert_eq!(value("Jan 1 10:20 2000 GMT"), hours(10.0, 20.0, 0.0));
    assert_eq!(
        value("January 09 23:12:40 GMT 1999"),
        value("January 09 1999 23:12:40 GMT")
    );
}

#[test]
fn numeric_date_forms() {
    let value = |s: &str| legacy(s).value;
    assert_eq!(value("12/31/1999 GMT"), value("Dec 31 1999 GMT"));
    assert_eq!(value("2/3/99 GMT"), value("Feb 3 1999 GMT"));
    assert_eq!(value("1999/12/31 GMT"), value("Dec 31 1999 GMT"));
    assert_eq!(value("1999/1/2 GMT"), value("Jan 2 1999 GMT"));
    assert_eq!(value("1-Jan-2000 GMT"), value("Jan 1 2000 GMT"));
    assert_eq!(value("Jan-01-2000 GMT"), value("Jan 1 2000 GMT"));
    assert_eq!(value("01 Jan 2000 GMT"), value("Jan 1 2000 GMT"));
    assert_eq!(value("Jan1 2000 GMT"), value("Jan 1 2000 GMT"));
    // A weekday is ignored whatever it says.
    assert_eq!(value("Mon Jan 1 2000 GMT"), value("Sat Jan 1 2000 GMT"));
    // 1/2/2000 is January the 2nd, not February the 1st.
    assert_eq!(value("1/2/2000 GMT"), value("Jan 2 2000 GMT"));
    assert!(value("1 2 2000").is_nan());
    assert!(value("1-2-2000").is_nan());
}

#[test]
fn time_range_limits() {
    assert_eq!(legacy("Sep 13 275760 00:00:00 GMT").value, 8.64e15);
    assert_eq!(legacy("Apr 20 -271821 00:00:00 GMT").value, -8.64e15);
    // One second past either end fails the range check before the offset is applied.
    assert!(legacy("Sep 13 275760 00:00:01 GMT").value.is_nan());
    assert!(legacy("Apr 19 -271821 23:59:59 GMT").value.is_nan());
    // An offset can carry an accepted value across the limit: timeClip then makes it NaN.
    let past = legacy("Sep 13 275760 00:00:00 -0100").value;
    assert_eq!(past, 8.64e15 + 3_600_000.0);
    assert!(time_clip(past).is_nan());
    assert!(date_parse(&units("Sep 13 275760 00:00:00 -0100"), utc_zone).is_nan());
    assert_eq!(
        parse_date(&units("Sep 13 275760 00:00:00 -0100"), utc_zone),
        past
    );
    assert_eq!(
        date_parse(&units("Sep 13 275760 00:00:00 +0100"), utc_zone),
        8.64e15 - 3_600_000.0
    );
}

#[test]
fn parse_date_completes_the_fallback_with_the_zone_closure() {
    let midnight = 946_684_800_000.0;
    let ahead = 19_800_000.0;

    // A legacy string with no zone is local: the closure is called once, with the local
    // value and `LocalTime`.
    let mut calls = Vec::new();
    let value = parse_date(&units("Jan 1 2000"), |ms, ty| {
        calls.push((ms, ty));
        LocalTimeOffset::new(false, 19_800_000)
    });
    assert_eq!(calls, vec![(946_684_800_000, TimeType::LocalTime)]);
    assert_eq!(value, midnight - ahead);

    // A legacy string with a zone does not consult it.
    assert_eq!(parse_date(&units("Jan 1 2000 GMT"), no_zone), midnight);
    assert_eq!(
        parse_date(&units("Jan 1 2000 00:00 +0100"), no_zone),
        midnight - 3_600_000.0
    );

    // The ES5 path is tried first and keeps its own local-time rule: date-only is UTC.
    assert_eq!(parse_date(&units("2000-01-01"), no_zone), midnight);
    assert_eq!(
        parse_date(&units("2000-01-01T00:00"), kolkata),
        midnight - ahead
    );
    assert_eq!(parse_date(&units("2000-01-01T00:00Z"), no_zone), midnight);
    // ... whereas the legacy day-first form of the same date is local.
    assert_eq!(parse_date(&units("1/1/2000"), kolkata), midnight - ahead);

    // A rejected string is NaN from both parsers, and never calls the closure.
    assert!(parse_date(&units("2000-13-01"), no_zone).is_nan());
    assert!(parse_date(&units("garbage"), no_zone).is_nan());
}

#[test]
fn date_only_forms_take_a_trailing_zone() {
    // With no time of day the parser still reads the zone after the year. These forms are not
    // in the recorded corpus, which mostly pairs a zone with a time.
    let gmt = legacy("Jan 1 2000 GMT");
    assert_eq!(gmt.value, 946_684_800_000.0);
    assert!(!gmt.is_local_time);
    assert_eq!(legacy("Jan 1 2000 UTC").value, 946_684_800_000.0);
    assert_eq!(legacy("Jan 1 2000 GMT+0100").value, 946_681_200_000.0);
    // A named zone applies its own offset: 00:00 EST is 05:00 UTC.
    assert_eq!(legacy("Jan 1 2000 EST").value, 946_702_800_000.0);
    assert_eq!(legacy("12/31/1999 GMT").value, 946_598_400_000.0);
    // A space between GMT and the numeric offset leaves trailing garbage.
    assert!(legacy("Jan 1 2000 GMT +0100").value.is_nan());
}

#[test]
fn non_ascii_input_is_normalised_before_the_legacy_parser() {
    let expected = date_parse(&units("January 1, 2000, 12:00:00 AM"), utc_zone);
    assert_eq!(expected, 946_684_800_000.0);
    // ICU's narrow no-break space is a plain space for the parser.
    assert_eq!(
        date_parse(&units("January 1, 2000, 12:00:00\u{202f}AM"), utc_zone),
        expected
    );
    assert_eq!(
        date_parse(&units("1/1/2000, 12:00:00\u{202f}AM"), utc_zone),
        expected
    );
    // Other non-ASCII is not white space.
    assert!(date_parse(&units("Jan 1 2000\u{a0}10:00"), utc_zone).is_nan());
    assert!(date_parse(&units("Jan 1 2000 \u{e9}"), utc_zone).is_nan());
    assert!(date_parse(&[0xd800], utc_zone).is_nan());
    // Non-ASCII letters in a leading word are skipped like any other letter.
    assert_eq!(
        date_parse(&units("\u{e9}t\u{e9} Jan 1 2000"), utc_zone),
        946_684_800_000.0
    );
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

/// Escapes UTF-16 so a string is one ASCII line that `JSON.parse` in the shell reads back.
fn escape(s: &[u16]) -> String {
    let mut out = String::new();
    for &unit in s {
        match u8::try_from(unit) {
            Ok(b) if b.is_ascii_alphanumeric() || b"+-:.,/()".contains(&b) => {
                out.push(char::from(b));
            }
            _ => write!(out, "\\u{unit:04x}").unwrap(),
        }
    }
    out
}

const NATIVE_TIMEOUT: Duration = Duration::from_secs(120);

/// Runs `Date.parse` in the native shell over `strings` with the given `TZ`. Kills the shell
/// and fails if it takes longer than [`NATIVE_TIMEOUT`].
fn run_native(tz: &str, strings: &[Vec<u16>]) -> Vec<f64> {
    const SCRIPT: &str = r#"var n = +readline(); for (var i = 0; i < n; i++) print(Date.parse(JSON.parse('"' + readline() + '"')));"#;
    let (jsc, release) = native();
    let mut child = Command::new(jsc)
        .env("TZ", tz)
        .env("LD_LIBRARY_PATH", release.join("lib"))
        .args(["-e", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start the native shell");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut input = format!("{}\n", strings.len());
    for s in strings {
        input.push_str(&escape(s));
        input.push('\n');
    }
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
    let output = receiver.recv().unwrap();
    let results: Vec<f64> = output
        .lines()
        .map(|line| {
            if line == "NaN" {
                f64::NAN
            } else {
                line.parse().unwrap()
            }
        })
        .collect();
    assert_eq!(results.len(), strings.len());
    results
}

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const WEEKDAYS: &[&str] = &[
    "",
    "",
    "Sat, ",
    "Tuesday, ",
    "Wed ",
    "(note) ",
    "Xyz ",
    "mon ",
];
const MONTHS: &[&str] = &[
    "Jan",
    "January",
    "jan",
    "JANUARY",
    "Feb",
    "February",
    "Mar",
    "March",
    "Apr",
    "May",
    "Jun",
    "Jul",
    "Aug",
    "Sep",
    "Sept",
    "September",
    "Oct",
    "Nov",
    "Dec",
    "December",
    "Janu",
    "Ja",
    "Foo",
    "Marx",
    "mAy",
    "Nove",
    "Decem",
    "ebm",
];
const DAYS: &[&str] = &[
    "1", "01", "9", "09", "15", "28", "29", "30", "31", "32", "0", "00", "100", "1st",
];
const YEARS: &[&str] = &[
    "",
    "99",
    "00",
    "49",
    "50",
    "1999",
    "2000",
    "2001",
    "1970",
    "1969",
    "275760",
    "-271821",
    "-1",
    "0",
    "100",
    "12345",
    "2147483646",
    "2147483647",
    "99999999999",
    "0049",
];
const TIMES: &[&str] = &[
    "",
    "00:00",
    "23:59:59",
    "12:00",
    "12:00 AM",
    "12:30 pm",
    "0:00 AM",
    "13:00 PM",
    "24:00",
    "23:60",
    "1:2:3",
    "9:05:07 am",
    "11:59:59pm",
    "12:00:00 at",
    "10:00:60",
    "00:00:00",
    "7:08 PM",
    "10",
];
const ZONES: &[&str] = &[
    "",
    "",
    "",
    " GMT",
    " UTC",
    " UT",
    " Z",
    " EST",
    " edt",
    " PST",
    " pdt",
    " MST",
    " CDT",
    " CST",
    " XYZ",
    " +0100",
    " -0800",
    " +01:00",
    " GMT+05:30",
    " GMT-0800",
    " +24",
    " +23",
    " +9959",
    " +9960",
    " +10000",
    " +05:",
    " +05:99",
    " +1:2147483646",
    " -0000",
    " (c)",
    " 2001",
    " +0100 (CET)",
];

/// Strings in the shapes the legacy parser handles, in many spellings and many wrong ones.
fn corpus() -> Vec<Vec<u16>> {
    let mut rng = Lcg(0x1e6a_c1de);
    let mut out: Vec<String> = Vec::new();
    for _ in 0..24_000 {
        let (wd, month, day, year, time, zone) = (
            rng.pick(WEEKDAYS),
            rng.pick(MONTHS),
            rng.pick(DAYS),
            rng.pick(YEARS),
            rng.pick(TIMES),
            rng.pick(ZONES),
        );
        let sp = |s: &str| {
            if s.is_empty() {
                String::new()
            } else {
                format!(" {s}")
            }
        };
        out.push(match rng.below(9) {
            0 => format!("{wd}{month} {day}{}{}{zone}", sp(year), sp(time)),
            1 => format!("{wd}{day} {month}{}{}{zone}", sp(year), sp(time)),
            2 => format!("{wd}{month} {day}{}{}{zone}", sp(time), sp(year)),
            3 => format!("{wd}{day}-{month}-{year}{}{zone}", sp(time)),
            4 => format!("{wd}{month}{day}, {year}{}{zone}", sp(time)),
            5 => format!("{}/{day}/{year}{}{zone}", rng.below(14), sp(time)),
            6 => format!("{year}/{}/{day}{}{zone}", rng.below(14), sp(time)),
            7 => format!(
                "{wd}{day} {month}{}{zone}",
                sp(&format!("{year}{}", sp(time)))
            ),
            _ => format!(
                "{wd}{month} {day}{}{}{zone}{}",
                sp(year),
                sp(time),
                sp(year)
            ),
        });
    }
    // The same shapes with only well-formed pieces, so a good share of them parse.
    let months = [
        "Jan", "February", "mar", "April", "May", "Jun", "July", "aug", "Sep", "October", "Nov",
        "December",
    ];
    let years = ["1999", "2000", "2024", "99", "05", "1971", "2030", "1985"];
    let times = [
        "",
        "10:00",
        "23:59:59",
        "12:30 PM",
        "7:05 am",
        "00:00",
        "11:11:11 AM",
    ];
    let zones = [
        "", "", " GMT", " +0100", " EST", " -0800", " UTC", " PDT", " +05:30",
    ];
    for _ in 0..12_000 {
        let (wd, month, year, time, zone) = (
            rng.pick(WEEKDAYS),
            rng.pick(&months),
            rng.pick(&years),
            rng.pick(&times),
            rng.pick(&zones),
        );
        let day = 1 + rng.below(28);
        let sp = |s: &str| {
            if s.is_empty() {
                String::new()
            } else {
                format!(" {s}")
            }
        };
        out.push(match rng.below(4) {
            0 => format!("{wd}{month} {day} {year}{}{zone}", sp(time)),
            1 => format!("{wd}{day} {month} {year}{}{zone}", sp(time)),
            2 => format!("{wd}{month} {day}{} {year}{zone}", sp(time)),
            _ => format!("{}/{day}/{year}{}{zone}", 1 + rng.below(12), sp(time)),
        });
    }
    // Strings the ES5 path decides, so that the two parsers are checked together.
    for s in [
        "2000-01-01",
        "2000-01-01T00:00",
        "2000-01-01T00:00Z",
        "2000-01-01T24:00:00Z",
        "2000-13-01",
        "2000-02-30",
        "+275760-09-13T00:00:00.001Z",
        "2000-1-1",
        "2000-1-1 10:00",
        "2000-01-01 10:00 PM",
        "2000-01-01 (c)",
        "Jan 1 2000T10:00",
        "2000-01-01 GMT",
        "2000-01-01 10:00:00 GMT+0100",
    ] {
        out.push(s.to_owned());
    }
    let mut strings: Vec<Vec<u16>> = out.iter().map(|s| units(s)).collect();
    strings.extend(NATIVE_UTC.iter().map(|(s, _)| units(s)));
    strings.sort();
    strings.dedup();
    strings
}

fn mutate(rng: &mut Lcg, base: &[Vec<u16>], count: usize) -> Vec<Vec<u16>> {
    let alphabet: Vec<u16> = "0123456789-:.,/()+ aApPmMGTUZEDSCtz"
        .encode_utf16()
        .collect();
    let mut out = Vec::new();
    for _ in 0..count {
        let mut s = rng.pick(base).clone();
        for _ in 0..=rng.below(3) {
            let at = rng.below(s.len() + 1);
            match rng.below(3) {
                0 if at < s.len() => {
                    s.remove(at);
                }
                1 => s.insert(at, *rng.pick(&alphabet)),
                _ if at < s.len() => s[at] = *rng.pick(&alphabet),
                _ => {}
            }
        }
        out.push(s);
    }
    out
}

fn compare(strings: &[Vec<u16>], tz: &str, offset: fn(i64, TimeType) -> LocalTimeOffset) -> usize {
    let native = run_native(tz, strings);
    let mut accepted = 0;
    for (s, expected) in strings.iter().zip(&native) {
        let actual = date_parse(s, offset);
        assert!(
            same(actual, *expected),
            "{}: rust {actual}, jsc {expected}",
            escape(s)
        );
        accepted += usize::from(!actual.is_nan());
    }
    accepted
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_under_utc() {
    let mut strings = corpus();
    let mut rng = Lcg(0xdec0_ded5);
    let mutations = mutate(&mut rng, &strings, 30_000);
    strings.extend(mutations);
    strings.sort();
    strings.dedup();
    let accepted = compare(&strings, "UTC", utc_zone);
    eprintln!("{} strings, {accepted} parsed", strings.len());
    // The corpus is mostly well-formed, so most of it must parse; otherwise the comparison
    // would be one of NaN with NaN.
    assert!(accepted > 10_000, "only {accepted} strings parsed");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_jsc_agrees_in_a_fixed_offset_zone() {
    // Only strings whose local value is far from 1970 and 2037 are compared: the closure is
    // a stand-in for a zone that has been a fixed +05:30 only since 1945.
    let pre_zone = |s: &[u16]| {
        let bytes = crate::date_parse::normalize_date_string(s);
        match parse_es5_date(&bytes) {
            Es5Parse::Accepted(parsed) => parsed,
            Es5Parse::Rejected => parse_legacy_date(&bytes),
        }
    };
    let strings: Vec<Vec<u16>> = corpus()
        .into_iter()
        .filter(|s| {
            let parsed = pre_zone(s);
            parsed.value.is_nan()
                || !parsed.is_local_time
                || (3.0e10..2.0e12).contains(&parsed.value)
        })
        .collect();
    let local = strings
        .iter()
        .filter(|s| {
            let parsed = pre_zone(s);
            !parsed.value.is_nan() && parsed.is_local_time
        })
        .count();
    assert!(local > 1000, "only {local} local-time strings");
    compare(&strings, "Asia/Kolkata", kolkata);
}
