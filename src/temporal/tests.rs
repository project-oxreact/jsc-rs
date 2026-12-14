// SPDX-License-Identifier: BSD-3-Clause
//! Pure Rust unit tests for `src/temporal/`.

use super::iso::{
    day_of_week, day_of_year, days_in_month, format_plain_date, is_iso_date_within_limits,
    is_valid_duration, iso_date_add, iso_date_compare, month_code, plain_date_with,
    to_date_duration_record_without_time, validate_and_create_plain_date, week_of_year,
    year_of_week,
};
use super::parse::{
    parse_calendar_identifier, parse_duration, parse_month_code, plain_date_from_string,
};
use super::{
    CalendarFields, CalendarId, Duration, ErrorKind, Overflow, ParsedMonthCode, PlainDate,
    ShowCalendarName,
};

#[test]
fn leap_centuries_and_bounds() {
    assert_eq!(days_in_month(2000, 2), 29);
    assert_eq!(days_in_month(1900, 2), 28);
    assert_eq!(days_in_month(2100, 2), 28);
    assert_eq!(days_in_month(0, 2), 29);
    assert_eq!(days_in_month(-4, 2), 29);
    assert_eq!(days_in_month(-100, 2), 28);
    assert_eq!(days_in_month(-400, 2), 29);

    assert!(is_iso_date_within_limits(-271_821, 4, 19));
    assert!(!is_iso_date_within_limits(-271_821, 4, 18));
    assert!(is_iso_date_within_limits(275_760, 9, 13));
    assert!(!is_iso_date_within_limits(275_760, 9, 14));

    assert!(validate_and_create_plain_date(2000.0, 2.0, 29.0, CalendarId::Iso8601).is_ok());
    let err = validate_and_create_plain_date(1900.0, 2.0, 29.0, CalendarId::Iso8601).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Range);
}

#[test]
fn formatting_and_getters() {
    let d = validate_and_create_plain_date(2024.0, 2.0, 29.0, CalendarId::Iso8601).unwrap();
    assert_eq!(format_plain_date(d, ShowCalendarName::Auto), "2024-02-29");
    assert_eq!(
        format_plain_date(d, ShowCalendarName::Always),
        "2024-02-29[u-ca=iso8601]"
    );
    assert_eq!(
        format_plain_date(d, ShowCalendarName::Critical),
        "2024-02-29[!u-ca=iso8601]"
    );
    assert_eq!(day_of_week(d), 4);
    assert_eq!(day_of_year(d), 60);
    assert_eq!(week_of_year(d), 9);
    assert_eq!(year_of_week(d), 2024);
    assert_eq!(month_code(d.month), "M02");

    let y0 = validate_and_create_plain_date(0.0, 1.0, 1.0, CalendarId::Iso8601).unwrap();
    assert_eq!(format_plain_date(y0, ShowCalendarName::Auto), "0000-01-01");
    let neg = validate_and_create_plain_date(-1.0, 1.0, 1.0, CalendarId::Iso8601).unwrap();
    assert_eq!(
        format_plain_date(neg, ShowCalendarName::Auto),
        "-000001-01-01"
    );
    let ext = validate_and_create_plain_date(10_000.0, 1.0, 1.0, CalendarId::Iso8601).unwrap();
    assert_eq!(
        format_plain_date(ext, ShowCalendarName::Auto),
        "+010000-01-01"
    );

    let d2020 = PlainDate::new_unchecked(2020, 12, 31, CalendarId::Iso8601);
    assert_eq!((week_of_year(d2020), year_of_week(d2020)), (53, 2020));
    let d2021 = PlainDate::new_unchecked(2021, 1, 1, CalendarId::Iso8601);
    assert_eq!((week_of_year(d2021), year_of_week(d2021)), (53, 2020));
    let d2024 = PlainDate::new_unchecked(2024, 12, 30, CalendarId::Iso8601);
    assert_eq!((week_of_year(d2024), year_of_week(d2024)), (1, 2025));
}

#[test]
fn add_overflow_and_with() {
    let jan31 = PlainDate::new_unchecked(2024, 1, 31, CalendarId::Iso8601);
    let one_month = Duration {
        months: 1,
        ..Duration::default()
    };
    let constrained = iso_date_add(jan31, one_month, Overflow::Constrain).unwrap();
    assert_eq!(
        constrained,
        PlainDate::new_unchecked(2024, 2, 29, CalendarId::Iso8601)
    );
    assert!(iso_date_add(jan31, one_month, Overflow::Reject).is_err());

    let with_feb = plain_date_with(
        jan31,
        CalendarFields {
            month: Some(2),
            ..CalendarFields::default()
        },
        Overflow::Constrain,
    )
    .unwrap();
    assert_eq!(with_feb, constrained);
    assert_eq!(iso_date_compare(jan31, with_feb), -1);
}

#[test]
fn parsing_and_duration_rollover() {
    assert_eq!(
        plain_date_from_string("2024-02-29").unwrap(),
        PlainDate::new_unchecked(2024, 2, 29, CalendarId::Iso8601)
    );
    assert_eq!(
        plain_date_from_string("20240229").unwrap(),
        PlainDate::new_unchecked(2024, 2, 29, CalendarId::Iso8601)
    );
    assert_eq!(
        plain_date_from_string("2024-02-29T12:34:60.123456789+02:00[u-ca=ISO8601]").unwrap(),
        PlainDate::new_unchecked(2024, 2, 29, CalendarId::Iso8601)
    );
    assert!(plain_date_from_string("2024-02-29T00:00:00Z").is_err());
    assert!(plain_date_from_string("-000000-01-01").is_err());
    assert!(plain_date_from_string("2024-01-01[!foo=bar]").is_err());
    assert!(plain_date_from_string("2024-01-01[foo=bar]").is_ok());

    assert_eq!(
        parse_month_code("M02"),
        Some(ParsedMonthCode {
            month_number: 2,
            is_leap_month: false,
        })
    );
    assert_eq!(parse_month_code("M00"), None);
    assert_eq!(
        parse_month_code("M00L"),
        Some(ParsedMonthCode {
            month_number: 0,
            is_leap_month: true,
        })
    );

    assert_eq!(
        parse_calendar_identifier("ISO8601").unwrap(),
        CalendarId::Iso8601
    );
    assert_eq!(
        parse_calendar_identifier("2024-01-01").unwrap(),
        CalendarId::Iso8601
    );
    assert!(parse_calendar_identifier("gregory").is_err());

    let dur = parse_duration("-PT24.5H").unwrap();
    assert!(is_valid_duration(dur));
    let date_dur = to_date_duration_record_without_time(dur).unwrap();
    assert_eq!(date_dur.days, -1);
}
