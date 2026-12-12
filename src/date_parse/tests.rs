// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the date-string parser.
//!
//! The differential tests compare against the `jsc` shell built from the pinned WebKit
//! revision. The committed `golden.tsv` holds that shell's `Date.parse` result (run with
//! `TZ=UTC`) for every string of [`corpus`], so that comparison always runs, with no shell
//! installed.
//!
//! The live differential tests are `#[ignore]`d. They run the corpus through the shell
//! again, together with a mutation fuzz and a fixed-offset time zone, and need
//! `NATIVE_JSC` to name the shell:
//! `NATIVE_JSC=/path/to/jsc cargo test -- --include-ignored`. If one is run (explicitly
//! requested) while `NATIVE_JSC` is unset or does not name a file, it fails.
//!
//! To refresh the golden file after changing the corpus, set `NATIVE_JSC` as above and run
//! `JSC_DATE_PARSE_UPDATE_GOLDEN=1 cargo test date_parse::tests::rust_matches_recorded`.

use super::*;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};

const UTC_OFFSET: fn(i64, TimeType) -> LocalTimeOffset = |_, _| LocalTimeOffset::new(false, 0);
/// Asia/Kolkata has been a fixed UTC+05:30 without DST since 1945.
const KOLKATA_OFFSET_MS: i32 = 19_800_000;

fn kolkata(_: i64, _: TimeType) -> LocalTimeOffset {
    LocalTimeOffset::new(false, KOLKATA_OFFSET_MS)
}

fn no_zone(_: i64, _: TimeType) -> LocalTimeOffset {
    panic!("a UTC result must not consult the time zone");
}

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// `Date.parse` for strings the ES5 path accepts; panics if it falls back.
fn iso(s: &str, offset: impl FnOnce(i64, TimeType) -> LocalTimeOffset) -> f64 {
    match parse_date_string(&units(s), offset) {
        DateStringParse::Iso(value) => time_clip(value),
        DateStringParse::LegacyFallback(_) => panic!("{s:?} fell back to the legacy parser"),
    }
}

fn utc(s: &str) -> f64 {
    iso(s, UTC_OFFSET)
}

fn falls_back(s: &str) -> bool {
    matches!(
        parse_date_string(&units(s), UTC_OFFSET),
        DateStringParse::LegacyFallback(_)
    )
}

fn parsed(s: &str) -> Option<ParsedDate> {
    match parse_es5_date(s.as_bytes()) {
        Es5Parse::Accepted(parsed) => Some(parsed),
        Es5Parse::Rejected => None,
    }
}

// ---------------------------------------------------------------------------
// Unit tests.
// ---------------------------------------------------------------------------

#[test]
fn full_iso_forms_with_utc_and_explicit_offsets() {
    assert_eq!(utc("1970-01-01T00:00:00.000Z"), 0.0);
    assert_eq!(utc("2000-01-01T00:00:00Z"), 946_684_800_000.0);
    assert_eq!(utc("2000-01-01T00:00Z"), 946_684_800_000.0);
    assert_eq!(utc("2000-02-29T12:34:56.789Z"), 951_827_696_789.0);
    assert_eq!(
        utc("2000-01-01T00:00:00+01:00"),
        946_684_800_000.0 - 3_600_000.0
    );
    assert_eq!(
        utc("2000-01-01T00:00:00-08:00"),
        946_684_800_000.0 + 8.0 * 3_600_000.0
    );
    assert_eq!(
        utc("2000-01-01T00:00:00+0530"),
        946_684_800_000.0 - 19_800_000.0
    );
    assert_eq!(utc("2000-01-01T00:00:00-0000"), 946_684_800_000.0);
    assert_eq!(
        utc("2000-01-01T00:00:00+23:59"),
        946_684_800_000.0 - 86_340_000.0
    );
    // The offset does not need seconds.
    assert_eq!(
        utc("2000-01-01T00:00+05:30"),
        946_684_800_000.0 - 19_800_000.0
    );
    // A date-only form and a form with Z agree.
    assert_eq!(utc("2000-01-01"), utc("2000-01-01T00:00:00.000Z"));
    assert_eq!(utc("2000-01"), utc("2000-01-01"));
    assert_eq!(utc("2000"), utc("2000-01-01"));
}

#[test]
fn explicit_offset_forms_allowed_after_a_space_only() {
    // "+HH" alone needs a space separator.
    assert_eq!(
        utc("2000-01-01 00:00:00+05"),
        946_684_800_000.0 - 18_000_000.0
    );
    assert!(falls_back("2000-01-01T00:00:00+05"));
    // Without T, numbers may have other widths.
    assert_eq!(
        utc("2000-01-01 5:3Z"),
        946_684_800_000.0 + 5.0 * 3_600_000.0 + 180_000.0
    );
    assert!(falls_back("2000-01-01T5:3Z"));
    assert_eq!(
        utc("2000-01-01 05:03:07.5+5:30"),
        946_684_800_000.0 + 18_187_500.0 - 19_800_000.0
    );
    assert!(falls_back("2000-01-01T05:03:07.5+5:30"));
    // A lowercase t separates like T, but only an uppercase Z means UTC.
    assert_eq!(utc("2000-01-01t00:00Z"), 946_684_800_000.0);
    assert!(falls_back("2000-01-01T00:00z"));
}

#[test]
fn extended_and_negative_years() {
    assert_eq!(utc("+275760-09-13T00:00:00.000Z"), 8.64e15);
    assert_eq!(utc("-271821-04-20T00:00:00.000Z"), -8.64e15);
    assert_eq!(utc("0000-01-01T00:00:00Z"), -62_167_219_200_000.0);
    assert_eq!(utc("+000000-01-01T00:00:00Z"), -62_167_219_200_000.0);
    assert_eq!(utc("-000001-01-01T00:00:00Z"), -62_198_755_200_000.0);
    assert_eq!(utc("0001-01-01T00:00:00Z"), -62_135_596_800_000.0);
    assert_eq!(utc("-000001"), -62_198_755_200_000.0);
    // The year is lenient: any width, up to i32.
    assert_eq!(utc("12345-06-07"), utc("+012345-06-07"));
    assert_eq!(utc("20"), utc("0020"));
    assert_eq!(utc("+2000"), utc("2000"));
    assert!(falls_back("-000000-01-01"));
    // Years that do not fit i32 strictly are not ISO at all.
    assert!(falls_back("2147483647"));
    assert!(falls_back("-2147483648"));
    assert!(falls_back("99999999999"));
    // A year outside the time range is refused by the range check, so it falls back.
    assert!(falls_back("+275761-01-01"));
    assert!(falls_back("-271822-01-01"));
    assert!(falls_back("+999999-09-13T00:00:00.001Z"));
}

#[test]
fn leap_days_follow_the_gregorian_rule() {
    for (year, leap) in [
        ("2000", true),
        ("1900", false),
        ("2100", false),
        ("2400", true),
        ("2024", true),
        ("2023", false),
        ("0000", true),
        ("-000001", false),
        ("-000004", true),
        ("-000100", false),
        ("-000400", true),
    ] {
        let feb29 = format!("{year}-02-29");
        assert_eq!(parsed(&feb29).is_some(), leap, "{feb29}");
        let mar1 = utc(&format!("{year}-03-01"));
        if leap {
            assert_eq!(utc(&feb29) + 86_400_000.0, mar1, "{feb29}");
        } else {
            // The legacy parser is consulted; the ES5 path rejects it.
            assert!(falls_back(&feb29), "{feb29}");
        }
        // The 30th of February never exists.
        assert!(parsed(&format!("{year}-02-30")).is_none());
    }
    assert_eq!(
        utc("2000-02-29T00:00:00Z") - utc("2000-02-28T00:00:00Z"),
        86_400_000.0
    );
    assert_eq!(
        utc("2000-03-01T00:00:00Z") - utc("2000-02-29T00:00:00Z"),
        86_400_000.0
    );
    assert_eq!(
        utc("1900-03-01T00:00:00Z") - utc("1900-02-28T00:00:00Z"),
        86_400_000.0
    );
    // Days per month.
    for (month, days) in [
        (1, 31),
        (3, 31),
        (4, 30),
        (6, 30),
        (9, 30),
        (11, 30),
        (12, 31),
    ] {
        assert!(parsed(&format!("2001-{month:02}-{days:02}")).is_some());
        assert!(parsed(&format!("2001-{month:02}-{:02}", days + 1)).is_none());
    }
}

#[test]
fn fractional_seconds_have_any_number_of_digits() {
    let base = utc("2000-01-01T00:00:00Z");
    assert_eq!(utc("2000-01-01T00:00:00.1Z"), base + 100.0);
    assert_eq!(utc("2000-01-01T00:00:00.12Z"), base + 120.0);
    assert_eq!(utc("2000-01-01T00:00:00.123Z"), base + 123.0);
    assert_eq!(utc("2000-01-01T00:00:00.1239Z"), base + 123.0);
    // 999.999999999 ms added to the day rounds up to the next whole millisecond in a double.
    assert_eq!(utc("2000-01-01T00:00:00.999999999999Z"), base + 1000.0);
    assert_eq!(utc("2000-01-01T00:00:00.0009Z"), base);
    assert_eq!(utc("2000-01-01T00:00:00.0000000000000000000000001Z"), base);
    assert_eq!(utc("2000-01-01T00:00:00.000000000000000000001Z"), base);
    // Fractions only truncate at the end, so -0.1 ms becomes 0, not -1.
    assert_eq!(utc("1969-12-31T23:59:59.9999Z"), 0.0);
    // A '.' needs digits; a ',' is not a decimal separator here.
    assert!(falls_back("2000-01-01T00:00:00.Z"));
    assert!(falls_back("2000-01-01T00:00:00."));
    assert!(falls_back("2000-01-01T00:00:00,5Z"));
    // A fraction too large for a long is refused.
    assert!(falls_back("2000-01-01T00:00:00.12345678901234567890Z"));
    // Seconds are required before a fraction.
    assert!(falls_back("2000-01-01T00:00.5Z"));
}

#[test]
fn twenty_four_hundred_and_leap_seconds() {
    let day = utc("2000-01-01");
    assert_eq!(utc("2000-01-01T24:00"), day + 86_400_000.0 + 0.0);
    assert_eq!(utc("2000-01-01T24:00Z"), utc("2000-01-02"));
    assert_eq!(utc("2000-01-01T24:00:00Z"), utc("2000-01-02"));
    assert_eq!(utc("2000-01-01T24:00:00.000Z"), utc("2000-01-02"));
    assert_eq!(utc("1999-12-31T24:00:00Z"), utc("2000-01-01"));
    assert_eq!(utc("2000-02-28T24:00:00Z"), utc("2000-02-29"));
    assert_eq!(utc("2000-02-29T24:00:00Z"), utc("2000-03-01"));
    // WebKit accepts a fraction after 24:00:00; the ECMAScript grammar does not.
    assert_eq!(utc("2000-01-01T24:00:00.5Z"), utc("2000-01-02") + 500.0);
    assert!(falls_back("2000-01-01T24:00:01Z"));
    assert!(falls_back("2000-01-01T24:01Z"));
    assert!(falls_back("2000-01-01T25:00Z"));
    assert!(falls_back("2000-01-01T00:60Z"));
    // A leap second is clamped to the end of the minute, with its fraction dropped.
    assert_eq!(utc("2000-01-01T00:00:60Z"), utc("2000-01-01T00:01:00Z"));
    assert_eq!(utc("2000-01-01T00:00:60.999Z"), utc("2000-01-01T00:01:00Z"));
    assert!(falls_back("2000-01-01T00:00:61Z"));
}

#[test]
fn limits_of_the_time_range() {
    // At the limit.
    assert_eq!(utc("+275760-09-13T00:00:00.000Z"), 8.64e15);
    assert_eq!(utc("+275760-09-12T23:59:59.999Z"), 8.64e15 - 1.0);
    assert_eq!(utc("-271821-04-20T00:00:00.000Z"), -8.64e15);
    // One millisecond past: the ES5 path refuses it (and the legacy parser is consulted).
    assert!(falls_back("+275760-09-13T00:00:00.001Z"));
    assert!(falls_back("-271821-04-19T23:59:59.999Z"));
    assert!(falls_back("+275760-09-14"));
    // The range is checked before the offset is applied, so an offset can carry an accepted
    // value past the limit, where timeClip makes it NaN instead of falling back.
    let ParsedDate { value, .. } = parsed("+275760-09-13T00:00:00-01:00").unwrap();
    assert_eq!(value, 8.64e15 + 3_600_000.0);
    assert!(utc("+275760-09-13T00:00:00-01:00").is_nan());
    assert!(matches!(
        parse_date_string(&units("+275760-09-13T00:00:00-01:00"), UTC_OFFSET),
        DateStringParse::Iso(_)
    ));
    // And an offset can bring a value just past the limit back inside only if it was
    // accepted first, which it was not.
    assert!(falls_back("+275760-09-13T01:00:00+01:00"));
    assert_eq!(utc("+275760-09-13T00:00:00+01:00"), 8.64e15 - 3_600_000.0);
    assert_eq!(utc("-271821-04-20T00:00:00-01:00"), -8.64e15 + 3_600_000.0);
    assert!(utc("-271821-04-20T00:00:00+01:00").is_nan());
}

#[test]
fn time_zone_absent_is_local_but_date_only_is_utc() {
    // ECMA-262 (ES2016 and later): a date-time with no offset is local; date-only is UTC.
    let date_only = parsed("2000-01-01").unwrap();
    assert!(!date_only.is_local_time);
    assert!(!parsed("2000-01").unwrap().is_local_time);
    assert!(!parsed("2000").unwrap().is_local_time);

    for local in [
        "2000-01-01T00:00",
        "2000-01-01T00:00:00",
        "2000-01-01T00:00:00.5",
        "2000-01-01 00:00",
    ] {
        assert!(parsed(local).unwrap().is_local_time, "{local}");
    }
    for explicit in [
        "2000-01-01T00:00Z",
        "2000-01-01T00:00:00.5Z",
        "2000-01-01T00:00+00:00",
        "2000-01-01T00:00-00:00",
        "2000-01-01T00:00+0100",
        "2000-01-01 00:00+01",
    ] {
        assert!(!parsed(explicit).unwrap().is_local_time, "{explicit}");
    }
    // WebKit treats a single-digit month or day as non-ISO, hence local, even date-only.
    assert!(parsed("2000-1-1").unwrap().is_local_time);
    assert!(parsed("2000-01-1").unwrap().is_local_time);
    assert!(parsed("2000-1").unwrap().is_local_time);
    assert!(parsed("2000-1-1 00:00Z").unwrap().is_local_time);
    // ... and is not allowed with the 'T' separator at all.
    assert!(parsed("2000-1-1T00:00").is_none());
    assert!(parsed("2000-01-1T00:00Z").is_none());

    // In a zone five and a half hours ahead of UTC, only the local forms move.
    let ahead = i64::from(KOLKATA_OFFSET_MS) as f64;
    let utc_midnight = 946_684_800_000.0;
    assert_eq!(iso("2000-01-01", kolkata), utc_midnight);
    assert_eq!(iso("2000", kolkata), utc_midnight);
    assert_eq!(iso("2000-01-01T00:00Z", kolkata), utc_midnight);
    assert_eq!(
        iso("2000-01-01T00:00+01:00", kolkata),
        utc_midnight - 3_600_000.0
    );
    assert_eq!(iso("2000-01-01T00:00", kolkata), utc_midnight - ahead);
    assert_eq!(
        iso("2000-01-01T00:00:00.250", kolkata),
        utc_midnight - ahead + 250.0
    );
    assert_eq!(iso("2000-1-1", kolkata), utc_midnight - ahead);
    assert_eq!(
        iso("2000-01-01 12:00", kolkata),
        utc_midnight + 43_200_000.0 - ahead
    );
}

#[test]
fn zone_lookup_is_made_only_for_local_values_with_the_local_value() {
    let mut seen = Vec::new();
    let value = iso("2000-01-01T00:00:00", |ms, ty| {
        seen.push((ms, ty));
        LocalTimeOffset::new(true, -3_600_000)
    });
    assert_eq!(seen, vec![(946_684_800_000, TimeType::LocalTime)]);
    assert_eq!(value, 946_684_800_000.0 + 3_600_000.0);

    // UTC forms never call it.
    assert_eq!(iso("2000-01-01", no_zone), 946_684_800_000.0);
    assert_eq!(iso("2000-01-01T00:00:00Z", no_zone), 946_684_800_000.0);
    assert_eq!(
        iso("2000-01-01T00:00:00+02:00", no_zone),
        946_684_800_000.0 - 7_200_000.0
    );
}

#[test]
fn local_time_value_at_the_limit_is_adjusted_then_clipped() {
    // The local value is exactly at the limit, so the lookup is made; the adjusted value is
    // then clipped.
    let ahead = iso("+275760-09-13T00:00:00", |_, _| {
        LocalTimeOffset::new(false, 3_600_000)
    });
    assert_eq!(ahead, 8.64e15 - 3_600_000.0);
    let behind = iso("+275760-09-13T00:00:00", |_, _| {
        LocalTimeOffset::new(false, -3_600_000)
    });
    assert!(behind.is_nan(), "{behind}");
}

#[test]
fn integer_reading_quirks_of_the_original() {
    // The year goes through strtol-like reading: leading whitespace and a '+' are skipped.
    assert_eq!(utc(" 2000-01-01"), utc("2000-01-01"));
    assert_eq!(utc("\t\n\x0b\x0c\r 2000"), utc("2000"));
    assert_eq!(utc("+2000-01-01"), utc("2000-01-01"));
    assert_eq!(utc("+-2000"), utc("-2000"));
    assert!(falls_back("++2000"));
    assert!(falls_back("- 2000"));
    assert!(falls_back("2000-01-01 "));
    assert!(falls_back("2000-01-01T00:00:00Z "));
    assert!(falls_back("2000-01-01T00:00 Z"));
    // Month and day need a digit right away, and one or two of them.
    assert!(falls_back("2000- 1-01"));
    assert!(falls_back("2000-+1-01"));
    assert!(falls_back("2000--1-01"));
    assert!(falls_back("2000-001-01"));
    assert!(falls_back("2000-01-001"));
    assert!(falls_back("2000-"));
    assert!(falls_back("2000-01-"));
    assert!(falls_back(""));
    assert!(falls_back("T00:00"));
    assert!(falls_back("-"));
    assert!(falls_back("+"));
    assert!(falls_back("2000T"));
    assert!(falls_back("2000T00:00x"));
}

#[test]
fn read_long_bounds() {
    let read = |s: &str| {
        let mut rest = s.as_bytes();
        let value = read_long(&mut rest);
        (value, rest.len())
    };
    assert_eq!(read("42abc"), (Some(42), 3));
    assert_eq!(read("-42"), (Some(-42), 0));
    assert_eq!(read(" +7-"), (Some(7), 1));
    assert_eq!(read("9223372036854775807"), (Some(i64::MAX), 0));
    assert_eq!(read("-9223372036854775808"), (Some(i64::MIN), 0));
    assert_eq!(read("9223372036854775808").0, None);
    assert_eq!(read("-9223372036854775809").0, None);
    assert_eq!(read("99999999999999999999999999999999999999999999").0, None);
    assert_eq!(
        read("000000000000000000000000000000000000000000012"),
        (Some(12), 0)
    );
    assert_eq!(read("x").0, None);
    assert_eq!(read("").0, None);
    // parseLong and parseInt refuse the extremes of their types.
    let mut s: &[u8] = b"9223372036854775807";
    assert_eq!(parse_long(&mut s), None);
    assert_eq!(s.len(), 19);
    let mut s: &[u8] = b"2147483647";
    assert_eq!(parse_int(&mut s), None);
    let mut s: &[u8] = b"-2147483648";
    assert_eq!(parse_int(&mut s), None);
    let mut s: &[u8] = b"2147483646!";
    assert_eq!(parse_int(&mut s), Some(2_147_483_646));
    assert_eq!(s, b"!");
}

#[test]
fn power_of_ten_matches_correctly_rounded_literals() {
    for exponent in -40_i64..=2 {
        let expected: f64 = format!("1e{exponent}").parse().unwrap();
        assert_eq!(power_of_ten(exponent), expected, "10^{exponent}");
    }
    assert_eq!(power_of_ten(-400), 0.0);
    assert_eq!(power_of_ten(-i64::MAX), 0.0);
}

#[test]
fn strings_are_normalised_as_datecache_does() {
    assert_eq!(normalize_date_string(&units("2000-01-01")), b"2000-01-01");
    // ICU's narrow no-break space becomes a plain space, so this parses as a space-separated time.
    let with_nnbsp = units("2000-01-01\u{202f}00:00Z");
    assert_eq!(normalize_date_string(&with_nnbsp), b"2000-01-01 00:00Z");
    assert_eq!(
        parse_date_string(&with_nnbsp, UTC_OFFSET).date_parse_value(),
        Some(946_684_800_000.0)
    );
    // Other non-ASCII goes through UTF-8.
    assert_eq!(normalize_date_string(&units("é")), [0xc3, 0xa9]);
    assert_eq!(
        normalize_date_string(&units("\u{1f600}")),
        [0xf0, 0x9f, 0x98, 0x80]
    );
    // An unpaired surrogate becomes U+FFFD.
    assert_eq!(
        normalize_date_string(&[0xd800, 0x61]),
        [0xef, 0xbf, 0xbd, 0x61]
    );
    assert_eq!(
        normalize_date_string(&[0x61, 0xdc00]),
        [0x61, 0xef, 0xbf, 0xbd]
    );
    // Non-ASCII anywhere rules out the ES5 path.
    for s in [
        "2000-01-01é",
        "é2000-01-01",
        "２０００-01-01",
        "2000-01-01T00:00Z\u{200b}",
    ] {
        assert!(falls_back(s), "{s}");
    }
}

#[test]
fn legacy_fallback_is_explicit() {
    // RFC 2822-like input is not ISO.
    for s in [
        "Sat, 01 Jan 2000 08:00:00 GMT",
        "January 9 1999 23:12:40 GMT",
        "Tuesday, 09-Nov-99 23:12:40 GMT",
        "1/2/2000",
        "2000/01/02",
        "garbage",
        "2000-13-01",
        "2000-01-32",
        "2000-02-30",
        "2000-00-10",
    ] {
        let DateStringParse::LegacyFallback(fallback) = parse_date_string(&units(s), no_zone)
        else {
            panic!("{s:?} was taken by the ES5 path");
        };
        assert_eq!(fallback.bytes(), s.as_bytes());
        assert_eq!(
            parse_date_string(&units(s), no_zone).date_parse_value(),
            None
        );
    }

    // Completing a fallback applies the same local-time rule as the ES5 path.
    let fallback = LegacyFallback {
        bytes: b"x".to_vec(),
    };
    assert_eq!(
        fallback.clone().finish(
            ParsedDate {
                value: 1_000.0,
                is_local_time: true
            },
            |ms, ty| {
                assert_eq!((ms, ty), (1_000, TimeType::LocalTime));
                LocalTimeOffset::new(false, 250)
            }
        ),
        750.0
    );
    assert_eq!(
        fallback.clone().finish(
            ParsedDate {
                value: 1_000.0,
                is_local_time: false
            },
            no_zone
        ),
        1_000.0
    );
    assert!(
        fallback
            .finish(
                ParsedDate {
                    value: f64::NAN,
                    is_local_time: true
                },
                no_zone
            )
            .is_nan()
    );
}

#[test]
fn date_parse_value_applies_time_clip() {
    let past_limit = DateStringParse::Iso(8.64e15 + 1.0);
    assert!(past_limit.date_parse_value().unwrap().is_nan());
    let fractional = DateStringParse::Iso(12.75);
    assert_eq!(fractional.date_parse_value(), Some(12.0));
    let negative_zero = DateStringParse::Iso(-0.0).date_parse_value().unwrap();
    assert!(negative_zero == 0.0 && !negative_zero.is_sign_negative());
    // A fractional millisecond survives parse_es5_date and is dropped by timeClip.
    let ParsedDate { value, .. } = parsed("1970-01-01T00:00:00.0005Z").unwrap();
    assert_eq!(value, 0.5);
    assert_eq!(utc("1970-01-01T00:00:00.0005Z"), 0.0);
    let ParsedDate { value, .. } = parsed("1970-01-01T00:00:00.1995Z").unwrap();
    assert_eq!(value, 199.5);
    assert_eq!(utc("1969-12-31T23:59:59.9995Z"), 0.0);
}

// ---------------------------------------------------------------------------
// Differential tests against the native jsc shell.
// ---------------------------------------------------------------------------

/// Escapes UTF-16 so a string is a single ASCII line, readable by `JSON.parse` in jsc.
fn escape(s: &[u16]) -> String {
    let mut out = String::new();
    for &unit in s {
        match u8::try_from(unit) {
            Ok(b) if b.is_ascii_alphanumeric() || b"+-:.,/()".contains(&b) => {
                out.push(char::from(b))
            }
            _ => write!(out, "\\u{unit:04x}").unwrap(),
        }
    }
    out
}

fn unescape(s: &str) -> Vec<u16> {
    let mut out = Vec::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            assert_eq!(chars.next(), Some('u'));
            let hex: String = chars.by_ref().take(4).collect();
            out.push(u16::from_str_radix(&hex, 16).unwrap());
        } else {
            out.push(u16::try_from(u32::from(c)).unwrap());
        }
    }
    out
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

const YEARS: &[&str] = &[
    "0000",
    "0001",
    "0004",
    "0099",
    "0100",
    "1600",
    "1900",
    "1969",
    "1970",
    "1971",
    "1999",
    "2000",
    "2001",
    "2004",
    "2024",
    "2038",
    "2100",
    "2400",
    "9999",
    "10000",
    "12345",
    "+000000",
    "-000000",
    "+000001",
    "-000001",
    "-000004",
    "-000100",
    "-000400",
    "+002000",
    "+275760",
    "+275761",
    "-271821",
    "-271822",
    "+999999",
    "-999999",
    "2147483646",
    "2147483647",
    "-2147483647",
    "-2147483648",
    "99999999999",
    "20",
    " 2000",
    "+2000",
    "+-2000",
    "++2000",
    "-2000",
    "\t2000",
    "1",
];

const DATE_TAILS: &[&str] = &[
    "", "-01", "-02", "-12", "-1", "-0", "-00", "-13", "-001", "-01-01", "-01-1", "-1-1", "-01-31",
    "-02-28", "-02-29", "-02-30", "-04-30", "-04-31", "-12-31", "-01-00", "-01-32", "-01-001",
    "-1-01", "-02-29-", "-09-13", "-09-12", "-09-14", "-04-20", "-04-19", "-04-21",
];

const TIME_TAILS: &[&str] = &[
    "",
    "T00:00",
    "T24:00",
    "T24:00:00",
    "T24:00:00.000",
    "T24:00:00.5",
    "T24:00:01",
    "T24:01",
    "T23:59:59.999",
    "T23:59:60",
    "T23:59:60.5",
    "T00:00:00.5",
    "T00:00:00.123456789",
    "T00:00:00.",
    "T00:00:00.1234567890123456789",
    "T00:00:00.00000000000000000000000001",
    "T00:00:00.999999999999999999999999",
    "T05:00",
    "T5:00",
    "T05:0",
    "T05",
    "T05:00:61",
    "T25:00",
    "T00:60",
    "T12:34:56.789",
    "T12:34:56,789",
    "T12:34:5",
    "T12:34:56.7",
    "T00:00:00.9999",
    "T00:00:00.0005",
    "T00:00:00.1995",
    "T00:00:00.5005",
    " 00:00",
    " 5:3",
    " 05:03:07",
    " 5:3:7.5",
    " 24:00",
    " 25:00",
    "t00:00",
    "T00:00:00 ",
    "T00:00:00.12345678901234567890",
    "T00:00:00.001",
    "T23:59:59.999999",
    "T00:00:00.000",
    "T01:00:00",
    "T00:00:01",
];

const ZONES: &[&str] = &[
    "",
    "Z",
    "z",
    "+00:00",
    "-00:00",
    "+0000",
    "-0000",
    "+00",
    "-00",
    "+05:30",
    "-08:00",
    "+0530",
    "-0800",
    "+05",
    "+23:59",
    "-23:59",
    "+24:00",
    "+00:60",
    "+1",
    "+123",
    "+12345",
    "+12:3",
    "+12:345",
    "+1:00",
    "+01:0",
    "+0:00",
    "+01:00:00",
    "+ 01:00",
    "-01:00",
    "+01:00",
    " Z",
    "Z ",
    "+0100",
    "-0100",
];

/// The fixed set of strings that is compared with the native shell and recorded in
/// `golden.tsv`. The construction is deterministic.
fn corpus() -> Vec<Vec<u16>> {
    let mut out: Vec<String> = Vec::new();

    // Every year spelling with every date tail.
    for year in YEARS {
        for tail in DATE_TAILS {
            out.push(format!("{year}{tail}"));
        }
    }

    // The limits of the time range with every zone, and the boundary of each of them.
    for base in [
        "+275760-09-13T00:00:00",
        "+275760-09-13T00:00:00.000",
        "+275760-09-13T00:00:00.001",
        "+275760-09-13T00:00:00.0004",
        "+275760-09-13T00:00:00.9999",
        "+275760-09-12T23:59:59.999",
        "+275760-09-12T23:59:59.9999",
        "+275760-09-12T24:00:00",
        "+275760-09-13T01:00:00",
        "+275760-09-13T23:59:59",
        "+275760-09-14T00:00:00",
        "-271821-04-20T00:00:00",
        "-271821-04-20T00:00:00.001",
        "-271821-04-19T23:59:59.999",
        "-271821-04-19T23:59:59.9999",
        "-271821-04-19T24:00:00",
        "-271821-04-19T23:00:00",
        "-271821-04-20T01:00:00",
        "+275760-09-13",
        "-271821-04-20",
        "+275760-09-14",
        "-271821-04-19",
        "1970-01-01T00:00:00",
        "1970-01-01T00:00:00.001",
        "1969-12-31T23:59:59.999",
    ] {
        for zone in ZONES {
            out.push(format!("{base}{zone}"));
        }
    }

    // A pseudo-random sample of the full product of year, date, time and zone.
    let mut rng = Lcg(0x5eed_da7e);
    for _ in 0..3500 {
        out.push(format!(
            "{}{}{}{}",
            rng.pick(YEARS),
            rng.pick(DATE_TAILS),
            rng.pick(TIME_TAILS),
            rng.pick(ZONES)
        ));
    }
    // Sample again with only well-formed pieces, so most strings are accepted.
    let years = [
        "1970", "1999", "2000", "2024", "1900", "2100", "0000", "-000001", "+012345", "0099",
        "0100",
    ];
    let dates = [
        "-01-01", "-02-29", "-02-28", "-12-31", "-06-15", "-03-01", "-01", "",
    ];
    let times = [
        "T00:00",
        "T24:00",
        "T24:00:00",
        "T12:34:56",
        "T23:59:59.999",
        "T00:00:00.5",
        "T07:08:09.0123456",
        "T23:59:60",
        "T00:00:00.1",
        "",
        " 12:00",
        " 7:08:09.5",
    ];
    let zones = [
        "", "Z", "+00:00", "-00:00", "+05:30", "-08:00", "+0100", "-1130", "+14:00", "-12:00",
    ];
    for _ in 0..1500 {
        out.push(format!(
            "{}{}{}{}",
            rng.pick(&years),
            rng.pick(&dates),
            rng.pick(&times),
            rng.pick(&zones)
        ));
    }

    // Legacy formats, which must be left to the legacy parser, and assorted junk.
    for s in [
        "Sat, 01 Jan 2000 08:00:00 GMT",
        "Tue, 09-Nov-99 23:12:40 GMT",
        "January 9 1999 23:12:40 GMT",
        "Jan 1 2000",
        "1 Jan 2000",
        "1/2/2000",
        "12/31/1999 11:59 PM",
        "2000/01/02",
        "2000/1/2 10:00",
        "garbage",
        "",
        " ",
        "0",
        "1",
        "12",
        "99",
        "100",
        "Z",
        "T",
        "now",
        "undefined",
        "null",
        "NaN",
        "Infinity",
        "-Infinity",
        "1e3",
        "2000-01-01T",
        "2000-01-01T00",
        "2000-01-01T00:",
        "2000-01-01T:00",
        "2000-01-01T00:00:",
        "2000-01-01T00:00:00:",
        "2000-01-01T00:00Z+01:00",
        "2000-01-01TZ",
        "2000-01-01 Z",
        "2000-01-01  00:00",
        "2000-01-01\t00:00",
        "2000-01-01\n00:00",
        "2000-01-01T00:00:00+01:00:00",
        "2000-01-01T00:00:00.5.5Z",
        "2000-01-01T00:00:00..5Z",
        "2000-01-01T00:00:00.-5Z",
        "2000-01-01T00:00:00.+5Z",
        "2000-01-01Z",
        "2000Z",
        "2000-01Z",
        "+0001-01-01",
        "+01-01-01",
        "02000-01-01",
        "2000-01-01T00:00:00 GMT",
        "2000-01-01T00:00:00 +0100",
        "2000-01-01 00:00:00 +0100",
        "2000-01-01 00:00:00 UTC",
        "2000-01-01 00:00:00 EST",
        "2000-01-01 (comment)",
        "2000-01-01T00:00:00.000+05:30",
    ] {
        out.push(s.to_owned());
    }

    let mut strings: Vec<Vec<u16>> = out.iter().map(|s| units(s)).collect();

    // Non-ASCII input, which the string conversion handles before parsing.
    for s in [
        "2000-01-01\u{202f}00:00Z",
        "2000-01-01T00:00:00Z\u{202f}",
        "2000-01-01\u{202f}12:00",
        "\u{202f}2000-01-01",
        "2000-01-01\u{a0}00:00",
        "2000-01-01T00:00:00\u{200b}Z",
        "é2000",
        "2000-01-01é",
        "２０００-01-01",
        "\u{1f600}",
        "2000-01-01\u{1f600}",
        "January 1, 2000, 12:00:00\u{202f}AM",
    ] {
        strings.push(units(s));
    }
    strings.push(vec![0xd800]);
    strings.push(vec![0xdc00]);
    strings.push(units("2000-01-01").into_iter().chain([0xd800]).collect());
    strings.push([0xdc00].into_iter().chain(units("2000-01-01")).collect());
    strings.push(
        units("2000-01-01T00:00:00Z")
            .into_iter()
            .chain([0xd83d])
            .collect(),
    );

    strings.sort();
    strings.dedup();
    strings
}

fn same(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || a == b
}

/// The native shell named by `NATIVE_JSC`. Panics if it is unset or is not a file, because a
/// caller only gets here when the native comparison was asked for.
fn native_jsc() -> PathBuf {
    let value = std::env::var_os("NATIVE_JSC")
        .expect("NATIVE_JSC must name the pinned jsc shell for the live differential tests");
    let path = PathBuf::from(value);
    assert!(
        path.is_file(),
        "NATIVE_JSC does not name a file: {}",
        path.display()
    );
    path
}

/// Runs `Date.parse` in the native shell over `strings`, with the given `TZ`.
fn run_jsc(jsc: &PathBuf, tz: &str, strings: &[Vec<u16>]) -> Vec<f64> {
    const SCRIPT: &str = r#"var n = +readline(); for (var i = 0; i < n; i++) print(Date.parse(JSON.parse('"' + readline() + '"')));"#;
    let mut child = Command::new(jsc)
        .env("TZ", tz)
        .args(["-e", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start jsc");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut input = format!("{}\n", strings.len());
    for s in strings {
        input.push_str(&escape(s));
        input.push('\n');
    }
    let output = std::thread::scope(|scope| {
        scope.spawn(move || {
            stdin.write_all(input.as_bytes()).unwrap();
        });
        let mut output = String::new();
        stdout.read_to_string(&mut output).unwrap();
        output
    });
    assert!(child.wait().unwrap().success(), "jsc failed");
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
    assert_eq!(
        results.len(),
        strings.len(),
        "jsc printed {} results",
        results.len()
    );
    results
}

/// An independent check of the ECMA-262 date-time string format: `true` if `s` is valid
/// per the specification (and in range), with WebKit's allowance for a fraction of any
/// length. Everything it accepts must take the ES5 path in WebKit.
fn spec_valid(s: &str) -> bool {
    let b = s.as_bytes();
    let digits = |from: usize, n: usize| -> Option<i64> {
        let part = b.get(from..from + n)?;
        part.iter().all(u8::is_ascii_digit).then(|| {
            part.iter()
                .fold(0_i64, |acc, d| acc * 10 + i64::from(d - b'0'))
        })
    };
    let (year, mut i) = if let Some(y) = digits(0, 4) {
        (y, 4)
    } else if matches!(b.first(), Some(b'+' | b'-')) {
        let Some(y) = digits(1, 6) else { return false };
        if b[0] == b'-' && y == 0 {
            return false;
        }
        (if b[0] == b'-' { -y } else { y }, 7)
    } else {
        return false;
    };
    let (mut month, mut day) = (1, 1);
    if b.get(i) == Some(&b'-') {
        let Some(m) = digits(i + 1, 2) else {
            return false;
        };
        month = m;
        i += 3;
        if b.get(i) == Some(&b'-') {
            let Some(d) = digits(i + 1, 2) else {
                return false;
            };
            day = d;
            i += 3;
        }
    }
    if !(1..=12).contains(&month) {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let max_day = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ][(month - 1) as usize];
    if !(1..=max_day).contains(&day) {
        return false;
    }
    if i == b.len() {
        return true;
    }
    if b[i] != b'T' {
        return false;
    }
    let (Some(h), Some(mi)) = (
        digits(i + 1, 2),
        (b.get(i + 3) == Some(&b':'))
            .then(|| digits(i + 4, 2))
            .flatten(),
    ) else {
        return false;
    };
    i += 6;
    let mut sec = 0;
    let mut fraction_zero = true;
    if b.get(i) == Some(&b':') {
        let Some(s2) = digits(i + 1, 2) else {
            return false;
        };
        sec = s2;
        i += 3;
        if b.get(i) == Some(&b'.') {
            let start = i + 1;
            let len = b[start.min(b.len())..]
                .iter()
                .take_while(|d| d.is_ascii_digit())
                .count();
            if len == 0 {
                return false;
            }
            fraction_zero = b[start..start + len].iter().all(|&d| d == b'0');
            i = start + len;
        }
    }
    if h > 24 || mi > 59 || sec > 59 || (h == 24 && (mi != 0 || sec != 0 || !fraction_zero)) {
        return false;
    }
    match b.get(i) {
        None => true,
        Some(b'Z') => i + 1 == b.len(),
        Some(b'+' | b'-') => {
            let (Some(zh), Some(zm)) = (
                digits(i + 1, 2),
                (b.get(i + 3) == Some(&b':'))
                    .then(|| digits(i + 4, 2))
                    .flatten(),
            ) else {
                return false;
            };
            i + 6 == b.len() && zh <= 23 && zm <= 59
        }
        Some(_) => false,
    }
}

#[derive(Default)]
struct Tally {
    iso: usize,
    fallback: usize,
    fallback_but_native_parsed: Vec<String>,
}

/// Compares one string, with `offset` as the host zone and `native` as what jsc printed
/// (under the matching `TZ`).
fn check(s: &[u16], native: f64, offset: fn(i64, TimeType) -> LocalTimeOffset, tally: &mut Tally) {
    let shown = escape(s);
    match parse_date_string(s, offset) {
        DateStringParse::Iso(value) => {
            let value = time_clip(value);
            assert!(same(value, native), "{shown}: rust {value}, jsc {native}");
            tally.iso += 1;
        }
        DateStringParse::LegacyFallback(fallback) => {
            // The legacy parser decides, so there is no value to compare. But a string that
            // the specification defines must never be sent there when jsc accepts it.
            if let Ok(text) = String::from_utf8(fallback.bytes().to_vec())
                && !native.is_nan()
            {
                assert!(
                    !spec_valid(&text),
                    "{shown}: spec-valid, jsc {native}, but rust fell back"
                );
            }
            tally.fallback += 1;
            if !native.is_nan() {
                tally.fallback_but_native_parsed.push(shown);
            }
        }
    }
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/date_parse/golden.tsv")
}

fn read_golden() -> Vec<(Vec<u16>, f64)> {
    std::fs::read_to_string(golden_path())
        .unwrap()
        .lines()
        .map(|line| {
            let (text, value) = line.rsplit_once('\t').unwrap();
            (
                unescape(text),
                if value == "NaN" {
                    f64::NAN
                } else {
                    value.parse().unwrap()
                },
            )
        })
        .collect()
}

#[test]
fn rust_matches_recorded_jsc_results() {
    let strings = corpus();
    if std::env::var_os("JSC_DATE_PARSE_UPDATE_GOLDEN").is_some() {
        let jsc = native_jsc();
        let results = run_jsc(&jsc, "UTC", &strings);
        let mut text = String::new();
        for (s, r) in strings.iter().zip(&results) {
            writeln!(
                text,
                "{}\t{}",
                escape(s),
                if r.is_nan() {
                    "NaN".to_owned()
                } else {
                    r.to_string()
                }
            )
            .unwrap();
        }
        std::fs::write(golden_path(), text).unwrap();
    }

    let golden = read_golden();
    assert_eq!(
        golden.iter().map(|(s, _)| s.clone()).collect::<Vec<_>>(),
        strings,
        "the corpus changed: refresh golden.tsv with JSC_DATE_PARSE_UPDATE_GOLDEN=1"
    );
    let mut tally = Tally::default();
    for (s, native) in &golden {
        check(s, *native, UTC_OFFSET, &mut tally);
    }
    assert!(
        tally.iso > 2000,
        "only {} strings took the ES5 path",
        tally.iso
    );
    assert!(
        tally.fallback > 1000,
        "only {} strings fell back",
        tally.fallback
    );
    // Everything jsc accepts that this module hands to the legacy parser is a genuine
    // legacy format; every ISO-shaped string with a bad field is NaN in jsc as well.
    let mut legacy_accepted = tally.fallback_but_native_parsed;
    legacy_accepted.sort();
    let mut expected = [
        "1\\u0020Jan\\u00202000",
        "1/2/2000",
        "12/31/1999\\u002011:59\\u0020PM",
        "2000/01/02",
        "2000/1/2\\u002010:00",
        "Jan\\u00201\\u00202000",
        "January\\u00201,\\u00202000,\\u002012:00:00\\u202fAM",
        "January\\u00209\\u00201999\\u002023:12:40\\u0020GMT",
        "Sat,\\u002001\\u0020Jan\\u00202000\\u002008:00:00\\u0020GMT",
        "Tue,\\u002009-Nov-99\\u002023:12:40\\u0020GMT",
    ];
    expected.sort_unstable();
    assert_eq!(legacy_accepted, expected);
}

#[test]
#[ignore = "needs NATIVE_JSC=<path to the pinned jsc shell>"]
fn live_native_jsc_matches_under_utc() {
    let jsc = native_jsc();
    let mut strings = corpus();

    // Mutations of the corpus: one to three single-character edits.
    let alphabet: Vec<u16> = "0123456789-:.TZtz+ ,/".encode_utf16().collect();
    let mut rng = Lcg(0xfeed_beef);
    let base = strings.clone();
    for _ in 0..20_000 {
        let mut s = rng.pick(&base).clone();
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
        strings.push(s);
    }
    strings.sort();
    strings.dedup();

    let results = run_jsc(&jsc, "UTC", &strings);
    let mut tally = Tally::default();
    for (s, native) in strings.iter().zip(&results) {
        check(s, *native, UTC_OFFSET, &mut tally);
    }
    eprintln!(
        "{} strings: {} ES5 path, {} legacy",
        strings.len(),
        tally.iso,
        tally.fallback
    );
    assert!(tally.iso > 2000);
}

#[test]
#[ignore = "needs NATIVE_JSC=<path to the pinned jsc shell>"]
fn live_native_jsc_matches_in_a_fixed_offset_zone() {
    let jsc = native_jsc();
    // Only strings whose local time value is far from 1970 and 2037 are compared, because
    // the closure stands in for a zone that has been a fixed +05:30 only since 1945.
    let mut strings = corpus();
    let mut rng = Lcg(0x0b5e_55ed);
    let years = [
        "1971", "1980", "1999", "2000", "2004", "2010", "2024", "2030", "2033",
    ];
    for _ in 0..4000 {
        strings.push(units(&format!(
            "{}{}{}{}",
            rng.pick(&years),
            rng.pick(DATE_TAILS),
            rng.pick(TIME_TAILS),
            rng.pick(ZONES)
        )));
    }
    let dates = [
        "-01-01", "-02-29", "-06-15", "-12-31", "-03", "", "-1-1", "-07-04",
    ];
    let times = [
        "T00:00",
        "T12:34:56",
        "T23:59:59.999",
        "T00:00:00.5",
        "T07:08:09.0123456",
        "T24:00",
        "",
        " 12:00",
        " 7:08:09.5",
    ];
    let zones = ["", "", "Z", "+00:00", "+05:30", "-08:00", "+0100"];
    for _ in 0..3000 {
        strings.push(units(&format!(
            "{}{}{}{}",
            rng.pick(&years),
            rng.pick(&dates),
            rng.pick(&times),
            rng.pick(&zones)
        )));
    }
    strings.sort();
    strings.dedup();
    let strings: Vec<Vec<u16>> = strings
        .into_iter()
        .filter(|s| match parse_es5_date(&normalize_date_string(s)) {
            Es5Parse::Accepted(ParsedDate {
                value,
                is_local_time,
            }) => !is_local_time || (3.0e10..2.0e12).contains(&value),
            Es5Parse::Rejected => false,
        })
        .collect();
    assert!(strings.len() > 2000);
    let results = run_jsc(&jsc, "Asia/Kolkata", &strings);
    let mut tally = Tally::default();
    let mut local = 0;
    for (s, native) in strings.iter().zip(&results) {
        check(s, *native, kolkata, &mut tally);
        if matches!(parse_es5_date(&normalize_date_string(s)), Es5Parse::Accepted(p) if p.is_local_time)
        {
            local += 1;
        }
    }
    assert_eq!(tally.fallback, 0);
    assert!(local > 400, "only {local} local-time strings");
}
