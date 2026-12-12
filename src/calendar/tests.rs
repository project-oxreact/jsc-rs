// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the calendar module. The golden table in `golden.tsv` was produced by the
//! `jsc` shell built from the pinned WebKit revision, with `TZ=UTC`: `D` rows are
//! `new Date(ms).getUTC*()` and `C` rows are `Date.UTC(...)`.

use super::*;

/// Howard Hinnant's `civil_from_days`, as an independent reference. Months are zero-based.
fn reference_civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m - 1, d)
}

/// Howard Hinnant's `days_from_civil`. Months are zero-based.
fn reference_days_from_civil(y: i64, m0: i64, d: i64) -> i64 {
    let m = m0 + 1;
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn reference_is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

const MIN_DAY: i32 = -100_000_001;
const MAX_DAY: i32 = 100_000_001;

fn no_zone(_: i64, _: TimeType) -> LocalTimeOffset {
    panic!("a UTC computation must not consult the time zone");
}

fn is_negative_zero(x: f64) -> bool {
    x == 0.0 && x.is_sign_negative()
}

#[test]
fn constants_match_the_originals() {
    assert_eq!(MS_PER_DAY, 86_400_000.0);
    assert_eq!(MS_PER_HOUR, 3_600_000.0);
    assert_eq!(MS_PER_MINUTE, 60_000.0);
    assert_eq!(SECONDS_PER_DAY, 86_400.0);
    assert_eq!(MAX_ECMASCRIPT_TIME, 8.64e15);
    assert_eq!(MIN_ECMASCRIPT_TIME, -8.64e15);
    assert_eq!(MAX_ECMASCRIPT_TIME / MS_PER_DAY, 100_000_000.0);
    assert_eq!(Int64Milliseconds::MS_PER_DAY, 86_400_000);
    assert_eq!(Int64Milliseconds::DAYS_IN_4_YEARS, 1461);
    assert_eq!(Int64Milliseconds::DAYS_IN_100_YEARS, 36_524);
    assert_eq!(Int64Milliseconds::DAYS_IN_400_YEARS, 146_097);
    assert_eq!(Int64Milliseconds::DAYS_1970_TO_2000, 10_957);
    assert_eq!(Int64Milliseconds::DAYS_OFFSET, 146_816_528);
    assert_eq!(
        Int64Milliseconds::MAX_ECMASCRIPT_TIME as f64,
        MAX_ECMASCRIPT_TIME
    );
    assert_eq!(
        Int64Milliseconds::MIN_ECMASCRIPT_TIME as f64,
        MIN_ECMASCRIPT_TIME
    );
    assert_eq!(Int64Milliseconds::new(-7).value(), -7);
    assert_eq!(Int64Milliseconds::new(-7).as_double(), -7.0);
    assert_eq!(
        DAYS_IN_MONTHS.iter().map(|&d| i32::from(d)).sum::<i32>(),
        365
    );
    assert_eq!(WEEKDAY_NAME[0], "Mon");
    assert_eq!(MONTH_NAME[11], "Dec");
    assert_eq!(MONTH_FULL_NAME[8], "September");
}

#[test]
fn first_day_of_month_table_matches_month_lengths() {
    for (row, leap) in [false, true].into_iter().enumerate() {
        let mut total = 0;
        for month in 0..12 {
            assert_eq!(FIRST_DAY_OF_MONTH[row][month], total);
            total += i32::from(DAYS_IN_MONTHS[month]) + i32::from(leap && month == 1);
        }
        assert_eq!(total, 365 + i32::from(leap));
    }
}

#[test]
fn leap_years_follow_the_gregorian_rule() {
    for (year, leap) in [
        (2000, true),
        (1900, false),
        (2100, false),
        (2400, true),
        (2004, true),
        (2023, false),
        (1970, false),
        (0, true),
        (-4, true),
        (-1, false),
        (-100, false),
        (-400, true),
        (-401, false),
        (-271_821, false),
        (275_760, true),
    ] {
        assert_eq!(is_leap_year(year), leap, "year {year}");
        assert_eq!(days_in_year(year), if leap { 366 } else { 365 });
    }
    for year in -5000..5000 {
        assert_eq!(is_leap_year(year), reference_is_leap(i64::from(year)));
    }
    for year in [i32::MIN, i32::MAX, i32::MIN + 1] {
        assert_eq!(is_leap_year(year), reference_is_leap(i64::from(year)));
    }
}

#[test]
fn days_from_1970_to_year_known_values() {
    assert_eq!(days_from_1970_to_year(1970), 0.0);
    assert_eq!(days_from_1970_to_year(1971), 365.0);
    assert_eq!(days_from_1970_to_year(1972), 730.0);
    assert_eq!(days_from_1970_to_year(1973), 1096.0);
    assert_eq!(days_from_1970_to_year(2000), 10_957.0);
    assert_eq!(days_from_1970_to_year(1969), -365.0);
    assert_eq!(days_from_1970_to_year(1968), -731.0);
    assert_eq!(days_from_1970_to_year(1900), -25_567.0);
    assert_eq!(days_from_1970_to_year(1), -719_162.0);
    assert_eq!(days_from_1970_to_year(0), -719_528.0);
    assert_eq!(days_from_1970_to_year(-1), -719_893.0);
    assert_eq!(days_from_1970_to_year(-4), -720_989.0);
}

#[test]
fn days_from_1970_to_year_matches_reference_for_negative_and_positive_years() {
    for year in -300_000..=300_000 {
        assert_eq!(
            days_from_1970_to_year(year),
            reference_days_from_civil(i64::from(year), 0, 1) as f64,
            "year {year}"
        );
    }
    for year in [i32::MIN, -2_000_000_000, 2_000_000_000, i32::MAX] {
        assert_eq!(
            days_from_1970_to_year(year),
            reference_days_from_civil(i64::from(year), 0, 1) as f64,
            "year {year}"
        );
    }
}

#[test]
fn clipped_positive_variant_agrees_for_years_from_1970() {
    for year in 1970..=275_760 {
        assert_eq!(
            days_from_1970_to_year_time_clipped_positive(year),
            days_from_1970_to_year(year) as i64,
            "year {year}"
        );
    }
}

#[test]
fn year_month_day_from_days_known_values() {
    assert_eq!(year_month_day_from_days(0), (1970, 0, 1));
    assert_eq!(year_month_day_from_days(-1), (1969, 11, 31));
    assert_eq!(year_month_day_from_days(59), (1970, 2, 1));
    assert_eq!(year_month_day_from_days(11_016), (2000, 1, 29));
    assert_eq!(year_month_day_from_days(11_017), (2000, 2, 1));
    assert_eq!(year_month_day_from_days(-25_508), (1900, 2, 1));
    assert_eq!(year_month_day_from_days(-25_509), (1900, 1, 28));
    assert_eq!(year_month_day_from_days(-719_528), (0, 0, 1));
    assert_eq!(year_month_day_from_days(-719_529), (-1, 11, 31));
    assert_eq!(year_month_day_from_days(-719_893), (-1, 0, 1));
    assert_eq!(year_month_day_from_days(100_000_000), (275_760, 8, 13));
    assert_eq!(year_month_day_from_days(-100_000_000), (-271_821, 3, 20));
}

#[test]
fn year_month_day_from_days_matches_reference_across_the_whole_range() {
    let check = |days: i32| {
        let (y, m, d) = reference_civil_from_days(i64::from(days));
        assert_eq!(
            year_month_day_from_days(days),
            (y as i32, m as i32, d as i32),
            "day {days}"
        );
    };
    // Every day for roughly 11,000 years around the epoch, which crosses the 400-year
    // boundaries and negative years.
    for days in -2_000_000..=2_000_000 {
        check(days);
    }
    // A coarse but exhaustive-in-residue sweep of the rest, including the extremes.
    let mut days = MIN_DAY;
    while days <= MAX_DAY {
        check(days);
        days += 997;
    }
    for days in (MIN_DAY..MIN_DAY + 800).chain(MAX_DAY - 800..=MAX_DAY) {
        check(days);
    }
}

#[test]
fn day_conversions_round_trip() {
    let mut days = MIN_DAY;
    while days <= MAX_DAY {
        let (year, month, day) = year_month_day_from_days(days);
        assert_eq!(
            date_to_days_from_1970(year, month, day),
            f64::from(days),
            "day {days}"
        );
        assert_eq!(
            days_from_year_month(year, month) + day - 1,
            days,
            "day {days}"
        );
        days += 1009;
    }
}

#[test]
fn days_from_year_month_carries_months_into_years() {
    assert_eq!(days_from_year_month(1970, 0), 0);
    assert_eq!(days_from_year_month(1970, 12), 365);
    assert_eq!(days_from_year_month(1970, -1), -31);
    assert_eq!(days_from_year_month(1970, 24), 730);
    assert_eq!(days_from_year_month(2000, 2), 10_957 + 31 + 29);
    assert_eq!(
        days_from_year_month(1999, 14),
        days_from_year_month(2000, 2)
    );
    assert_eq!(
        days_from_year_month(2001, -10),
        days_from_year_month(2000, 2)
    );
}

#[test]
fn date_to_days_from_1970_known_values_and_carry() {
    assert_eq!(date_to_days_from_1970(1970, 0, 1), 0.0);
    assert_eq!(date_to_days_from_1970(1970, 0, 0), -1.0);
    assert_eq!(date_to_days_from_1970(1970, 12, 1), 365.0);
    assert_eq!(date_to_days_from_1970(1970, -1, 1), -31.0);
    assert_eq!(date_to_days_from_1970(1970, -12, 1), -365.0);
    assert_eq!(date_to_days_from_1970(2000, 1, 29), 11_016.0);
    assert_eq!(date_to_days_from_1970(2000, 1, 30), 11_017.0);
    assert_eq!(
        date_to_days_from_1970(1900, 1, 29),
        date_to_days_from_1970(1900, 2, 1)
    );
    assert_eq!(date_to_days_from_1970(-1, 0, 1), -719_893.0);
    assert_eq!(date_to_days_from_1970(0, 1, 29), -719_528.0 + 31.0 + 28.0);
    assert_eq!(
        date_to_days_from_1970(-1, 12, 1),
        date_to_days_from_1970(0, 0, 1)
    );
}

#[test]
fn day_in_year_functions() {
    assert_eq!(day_in_year(2000, 0, 1), 0);
    assert_eq!(day_in_year(2000, 11, 31), 365);
    assert_eq!(day_in_year(2001, 11, 31), 364);
    assert_eq!(day_in_year(2000, 2, 1), 60);
    assert_eq!(day_in_year(2001, 2, 1), 59);
    // 2000-03-01 is day 11017 and January 1 2000 is day 10957.
    assert_eq!(day_in_year_from_ms(11_017.0 * MS_PER_DAY, 2000), 60);
    assert_eq!(day_in_year_from_ms(-1.0, 1969), 364);
    assert_eq!(day_in_year_from_ms(f64::NAN, 2000), 0);
}

#[test]
fn month_and_day_from_day_in_year_agree_with_decomposition() {
    for year in [
        1970, 1971, 1972, 1900, 2000, 2100, -1, 0, -4, -100, -400, 275_760,
    ] {
        let leap = is_leap_year(year);
        let first = days_from_year_month(year, 0);
        for day_of_year in 0..days_in_year(year) {
            let (y, m, d) = year_month_day_from_days(first + day_of_year);
            assert_eq!(y, year);
            assert_eq!(
                month_from_day_in_year(day_of_year, leap),
                m,
                "{year} {day_of_year}"
            );
            assert_eq!(
                day_in_month_from_day_in_year(day_of_year, leap),
                d,
                "{year} {day_of_year}"
            );
            assert_eq!(day_in_year(year, m, d), day_of_year);
        }
    }
}

#[test]
fn month_and_day_from_day_in_year_out_of_range_behaviour_matches_the_original() {
    assert_eq!(month_from_day_in_year(-1, false), 0);
    assert_eq!(day_in_month_from_day_in_year(-1, false), 0);
    assert_eq!(month_from_day_in_year(365, false), 11);
    assert_eq!(month_from_day_in_year(366, true), 11);
    // Past December 31 the original keeps counting from the start of December.
    assert_eq!(day_in_month_from_day_in_year(365, false), 32);
    assert_eq!(day_in_month_from_day_in_year(366, true), 32);
}

#[test]
fn ms_to_days_floors_toward_negative_infinity() {
    assert_eq!(ms_to_days(0.0), 0.0);
    assert_eq!(ms_to_days(86_399_999.0), 0.0);
    assert_eq!(ms_to_days(86_400_000.0), 1.0);
    assert_eq!(ms_to_days(-1.0), -1.0);
    assert_eq!(ms_to_days(-86_400_000.0), -1.0);
    assert_eq!(ms_to_days(-86_400_001.0), -2.0);
    assert!(ms_to_days(f64::NAN).is_nan());
    for ms in [
        0_i64,
        1,
        -1,
        86_399_999,
        86_400_000,
        -86_400_000,
        -86_400_001,
    ] {
        assert_eq!(
            f64::from(ms_to_days_int64(Int64Milliseconds::new(ms))),
            ms_to_days(ms as f64)
        );
    }
    let t = Int64Milliseconds::new(-1);
    let days = ms_to_days_int64(t);
    assert_eq!(days, -1);
    assert_eq!(time_in_day(t, days), 86_399_999);
}

#[test]
fn ms_to_days_int64_and_time_in_day_cover_the_whole_time_range() {
    let mut ms = -8_640_000_000_000_000_i64;
    while ms <= 8_640_000_000_000_000 {
        let t = Int64Milliseconds::new(ms);
        let days = ms_to_days_int64(t);
        let within = time_in_day(t, days);
        assert_eq!(i64::from(days), ms.div_euclid(86_400_000));
        assert_eq!(i64::from(within), ms.rem_euclid(86_400_000));
        ms += 86_400_000 * 997 + 12_345_677;
    }
}

#[test]
fn ms_to_year_matches_decomposition() {
    assert_eq!(ms_to_year(0.0), 1970);
    assert_eq!(ms_to_year(-1.0), 1969);
    assert_eq!(ms_to_year(MAX_ECMASCRIPT_TIME), 275_760);
    assert_eq!(ms_to_year(MIN_ECMASCRIPT_TIME), -271_821);
    assert_eq!(ms_to_year(f64::NAN), 1970);
    let mut ms = MIN_ECMASCRIPT_TIME;
    while ms <= MAX_ECMASCRIPT_TIME {
        let days = ms_to_days_int64(Int64Milliseconds::new(ms as i64));
        assert_eq!(ms_to_year(ms), year_month_day_from_days(days).0, "ms {ms}");
        ms += 86_400_000.0 * 1013.0 + 7_654_321.0;
    }
    // Year boundaries.
    for year in [
        -300, -5, -1, 0, 1, 4, 100, 1899, 1900, 1969, 1970, 2000, 2038, 100_000,
    ] {
        let start = days_from_1970_to_year(year) * MS_PER_DAY;
        assert_eq!(ms_to_year(start), year);
        assert_eq!(ms_to_year(start - 1.0), year - 1);
        assert_eq!(
            ms_to_year(start + MS_PER_DAY * f64::from(days_in_year(year)) - 1.0),
            year
        );
    }
}

#[test]
fn time_of_day_components_handle_negative_times() {
    // 1969-12-31T23:59:59.999Z
    assert_eq!(ms_to_hours(-1.0), 23);
    assert_eq!(ms_to_minutes(-1.0), 59);
    assert_eq!(ms_to_seconds(-1.0), 59);
    assert_eq!(ms_in_day(-1.0), 86_399_999.0);
    // 1970-01-01T01:02:03.004Z
    let t = ((1.0 * 60.0 + 2.0) * 60.0 + 3.0) * 1000.0 + 4.0;
    assert_eq!(ms_to_hours(t), 1);
    assert_eq!(ms_to_minutes(t), 2);
    assert_eq!(ms_to_seconds(t), 3);
    assert_eq!(ms_in_day(t), t);
    assert_eq!(ms_in_day(MS_PER_DAY * 5.0 + 17.0), 17.0);
    assert_eq!(ms_to_hours(-3_600_000.0), 23);
    assert_eq!(ms_to_minutes(-60_000.0), 59);
    assert_eq!(ms_to_seconds(-1000.0), 59);
    assert_eq!(ms_to_seconds(-1001.0), 58);
    assert_eq!(ms_to_hours(f64::NAN), 0);
    for ms in [MIN_ECMASCRIPT_TIME, MAX_ECMASCRIPT_TIME, -123_456_789_012.0] {
        let r = ms.rem_euclid(MS_PER_DAY);
        assert_eq!(ms_to_hours(ms), (r / MS_PER_HOUR).floor() as i32);
        assert_eq!(
            ms_to_minutes(ms),
            ((r / MS_PER_MINUTE).floor() % 60.0) as i32
        );
        assert_eq!(
            ms_to_seconds(ms),
            ((r / MS_PER_SECOND).floor() % 60.0) as i32
        );
    }
}

#[test]
fn week_day_matches_modular_arithmetic_over_the_whole_i32_range() {
    for days in [
        i32::MIN,
        i32::MIN + 1,
        -1,
        0,
        1,
        2,
        3,
        6,
        7,
        i32::MAX - 1,
        i32::MAX,
    ] {
        assert_eq!(
            i64::from(week_day(days)),
            (i64::from(days) + 4).rem_euclid(7),
            "day {days}"
        );
    }
    let mut days = i32::MIN;
    loop {
        assert_eq!(
            i64::from(week_day(days)),
            (i64::from(days) + 4).rem_euclid(7),
            "day {days}"
        );
        match days.checked_add(65_537) {
            Some(next) => days = next,
            None => break,
        }
    }
    for days in -100_000..100_000 {
        assert_eq!(
            i64::from(week_day(days)),
            (i64::from(days) + 4).rem_euclid(7)
        );
    }
    assert_eq!(week_day(0), 4); // Thursday
    assert_eq!(week_day(-1), 3);
    assert_eq!(week_day(3), 0); // 1970-01-04, Sunday
}

#[test]
fn time_clip_follows_ecmascript() {
    assert_eq!(time_clip(0.0), 0.0);
    assert_eq!(time_clip(8.64e15), 8.64e15);
    assert_eq!(time_clip(-8.64e15), -8.64e15);
    assert!(time_clip(8.64e15 + 1.0).is_nan());
    assert!(time_clip(-8.64e15 - 1.0).is_nan());
    assert!(time_clip(f64::NAN).is_nan());
    assert!(time_clip(f64::INFINITY).is_nan());
    assert!(time_clip(f64::NEG_INFINITY).is_nan());
    assert_eq!(time_clip(1.9), 1.0);
    assert_eq!(time_clip(-1.9), -1.0);
    assert_eq!(time_clip(0.5), 0.0);
    assert!(!time_clip(-0.0).is_sign_negative());
    assert!(!time_clip(-0.5).is_sign_negative());
    assert_eq!(time_clip(-0.5), 0.0);
    assert_eq!(time_clip(8.64e15 + 0.5), 8.64e15 + 0.5_f64.trunc());
}

#[test]
fn to_int32_follows_ecmascript() {
    assert_eq!(to_int32(0.0), 0);
    assert_eq!(to_int32(-0.0), 0);
    assert_eq!(to_int32(f64::NAN), 0);
    assert_eq!(to_int32(f64::INFINITY), 0);
    assert_eq!(to_int32(f64::NEG_INFINITY), 0);
    assert_eq!(to_int32(1.9), 1);
    assert_eq!(to_int32(-1.9), -1);
    assert_eq!(to_int32(2_147_483_647.0), i32::MAX);
    assert_eq!(to_int32(2_147_483_648.0), i32::MIN);
    assert_eq!(to_int32(4_294_967_295.0), -1);
    assert_eq!(to_int32(4_294_967_296.0), 0);
    assert_eq!(to_int32(4_294_967_297.0), 1);
    assert_eq!(to_int32(-2_147_483_648.0), i32::MIN);
    assert_eq!(to_int32(-2_147_483_649.0), i32::MAX);
    assert_eq!(to_int32(-4_294_967_297.0), -1);
    assert_eq!(to_int32(1e20), 1e20_f64 as u128 as u32 as i32);
    assert_eq!(
        to_int32(9_007_199_254_740_993.0),
        9_007_199_254_740_992_i64 as i32
    );
    assert_eq!(to_int32(1.8446744073709552e19), 0);
    assert_eq!(to_int32(-1e300), 0);
}

#[test]
fn make_day_known_values() {
    assert_eq!(make_day(1970.0, 0.0, 1.0), 0.0);
    assert_eq!(make_day(1970.0, 0.0, 2.0), 1.0);
    assert_eq!(make_day(1970.0, 0.0, 0.0), -1.0);
    assert_eq!(make_day(2000.0, 1.0, 29.0), 11_016.0);
    assert_eq!(make_day(2000.0, 1.0, 30.0), 11_017.0);
    assert_eq!(make_day(1999.0, 1.0, 29.0), make_day(1999.0, 2.0, 1.0));
    assert_eq!(make_day(1900.0, 1.0, 29.0), make_day(1900.0, 2.0, 1.0));
    assert_eq!(make_day(2000.0, 12.0, 1.0), make_day(2001.0, 0.0, 1.0));
    assert_eq!(make_day(2000.0, -1.0, 1.0), make_day(1999.0, 11.0, 1.0));
    assert_eq!(make_day(2000.0, -13.0, 1.0), make_day(1998.0, 11.0, 1.0));
    assert_eq!(make_day(2000.0, 24.0, 1.0), make_day(2002.0, 0.0, 1.0));
    assert_eq!(make_day(1970.0, 0.0, 1e9), 1e9 - 1.0);
    assert_eq!(
        make_day(1970.0, 1e6, 1.0),
        // Same as Date.UTC(1970, 1e6) in jsc: 2629745827200000 ms.
        2_629_745_827_200_000.0 / MS_PER_DAY
    );
    assert_eq!(make_day(1970.0, 0.0, 1.5), 0.5);
}

#[test]
fn make_day_handles_negative_years_and_leap_days() {
    assert_eq!(make_day(0.0, 0.0, 1.0), -719_528.0);
    assert_eq!(make_day(-1.0, 0.0, 1.0), -719_893.0);
    assert_eq!(make_day(-4.0, 1.0, 29.0), -720_989.0 + 31.0 + 28.0);
    assert_eq!(make_day(-4.0, 1.0, 30.0), make_day(-4.0, 2.0, 1.0));
    assert_eq!(make_day(-100.0, 1.0, 29.0), make_day(-100.0, 2.0, 1.0));
    assert_eq!(
        make_day(-400.0, 1.0, 29.0) + 1.0,
        make_day(-400.0, 2.0, 1.0)
    );
    assert_eq!(make_day(-1.0, 12.0, 1.0), make_day(0.0, 0.0, 1.0));
    assert_eq!(make_day(1.0, -1.0, 1.0), make_day(0.0, 11.0, 1.0));
    for year in -2000..=2000 {
        for month in 0..12 {
            let expected = reference_days_from_civil(i64::from(year), month, 1) as f64;
            assert_eq!(make_day(f64::from(year), month as f64, 1.0), expected);
        }
    }
}

#[test]
fn make_day_rejects_values_that_do_not_fit() {
    assert!(make_day(f64::NAN, 0.0, 1.0).is_nan());
    assert!(make_day(1970.0, f64::NAN, 1.0).is_nan());
    assert!(make_day(f64::INFINITY, 0.0, 1.0).is_nan());
    assert!(make_day(1970.0, f64::INFINITY, 1.0).is_nan());
    assert!(make_day(1970.0, f64::NEG_INFINITY, 1.0).is_nan());
    assert!(make_day(1970.0, 0.0, f64::NAN).is_nan());
    assert!(make_day(2_147_483_648.0, 0.0, 1.0).is_nan());
    assert!(make_day(-2_147_483_649.0, 0.0, 1.0).is_nan());
    assert!(make_day(4_294_969_296.0, 0.0, 1.0).is_nan());
    assert!(make_day(1970.0, 2_147_483_647.0 * 12.0 + 12.0, 1.0).is_nan());
    assert!(make_day(1970.5, 0.0, 1.0).is_nan());
    assert!(make_day(1970.0, 0.5, 1.0).is_nan());
    assert!(!make_day(2_147_483_647.0, 0.0, 1.0).is_nan());
    assert!(!make_day(-2_147_483_648.0, 0.0, 1.0).is_nan());
    assert_eq!(make_day(1970.0, 0.0, f64::INFINITY), f64::INFINITY);
}

#[test]
fn make_date_and_make_time() {
    assert_eq!(make_time(1.0, 2.0, 3.0, 4.0), 3_723_004.0);
    assert_eq!(make_time(-1.0, 0.0, 0.0, 0.0), -3_600_000.0);
    assert_eq!(make_time(24.0, 0.0, 0.0, 0.0), MS_PER_DAY);
    assert_eq!(make_date(1.0, 5.0), 86_400_005.0);
    assert_eq!(make_date(-1.0, 0.0), -86_400_000.0);
    assert!(make_date(f64::NAN, 0.0).is_nan());
    assert_eq!(time_to_ms(1.0, 2.0, 3.0, 4.0), 3_723_004.0);
    assert_eq!(
        time_to_ms(1.0, 2.0, 3.0, 4.0),
        make_time(1.0, 2.0, 3.0, 4.0)
    );
}

#[test]
fn decomposition_of_notable_time_values() {
    let d = PlainGregorianDateTime::from_milliseconds(0.0);
    assert!(d.is_valid());
    assert_eq!(
        (
            d.year(),
            d.month(),
            d.month_day(),
            d.week_day(),
            d.hour(),
            d.minute(),
            d.second()
        ),
        (1970, 0, 1, 4, 0, 0, 0)
    );
    assert_eq!((d.utc_offset_in_minute(), d.is_dst()), (0, false));

    let d = PlainGregorianDateTime::from_milliseconds(-1.0);
    assert_eq!(
        (
            d.year(),
            d.month(),
            d.month_day(),
            d.week_day(),
            d.hour(),
            d.minute(),
            d.second()
        ),
        (1969, 11, 31, 3, 23, 59, 59)
    );

    // Sat, 13 Sep 275760 00:00:00 GMT
    let d = PlainGregorianDateTime::from_milliseconds(MAX_ECMASCRIPT_TIME);
    assert_eq!(
        (
            d.year(),
            d.month(),
            d.month_day(),
            d.week_day(),
            d.hour(),
            d.minute(),
            d.second()
        ),
        (275_760, 8, 13, 6, 0, 0, 0)
    );
    // Tue, 20 Apr -271821 00:00:00 GMT
    let d = PlainGregorianDateTime::from_milliseconds(MIN_ECMASCRIPT_TIME);
    assert_eq!(
        (
            d.year(),
            d.month(),
            d.month_day(),
            d.week_day(),
            d.hour(),
            d.minute(),
            d.second()
        ),
        (-271_821, 3, 20, 2, 0, 0, 0)
    );

    // 2000-02-29T12:34:56.789Z, a Tuesday.
    let ms = make_date(
        make_day(2000.0, 1.0, 29.0),
        make_time(12.0, 34.0, 56.0, 789.0),
    );
    assert_eq!(ms, 951_827_696_789.0);
    let d = PlainGregorianDateTime::from_milliseconds(ms);
    assert_eq!(
        (
            d.year(),
            d.month(),
            d.month_day(),
            d.week_day(),
            d.hour(),
            d.minute(),
            d.second()
        ),
        (2000, 1, 29, 2, 12, 34, 56)
    );

    // 1900 is not a leap year: the day after February 28 is March 1.
    let feb28 = make_date(make_day(1900.0, 1.0, 28.0), 0.0);
    let d = PlainGregorianDateTime::from_milliseconds(feb28 + MS_PER_DAY);
    assert_eq!((d.year(), d.month(), d.month_day()), (1900, 2, 1));
    // 2100 likewise; 2400 is.
    let d = PlainGregorianDateTime::from_milliseconds(
        make_date(make_day(2100.0, 1.0, 28.0), 0.0) + MS_PER_DAY,
    );
    assert_eq!((d.year(), d.month(), d.month_day()), (2100, 2, 1));
    let d = PlainGregorianDateTime::from_milliseconds(
        make_date(make_day(2400.0, 1.0, 28.0), 0.0) + MS_PER_DAY,
    );
    assert_eq!((d.year(), d.month(), d.month_day()), (2400, 1, 29));

    // Negative years: year 0 is a leap year, year -1 is not.
    let d = PlainGregorianDateTime::from_milliseconds(make_date(make_day(0.0, 1.0, 29.0), 0.0));
    assert_eq!((d.year(), d.month(), d.month_day()), (0, 1, 29));
    let d = PlainGregorianDateTime::from_milliseconds(
        make_date(make_day(-1.0, 1.0, 28.0), 0.0) + MS_PER_DAY,
    );
    assert_eq!((d.year(), d.month(), d.month_day()), (-1, 2, 1));
}

#[test]
fn decomposition_rejects_what_it_cannot_represent() {
    for ms in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        MAX_ECMASCRIPT_TIME + MS_PER_DAY + 1.0,
        MIN_ECMASCRIPT_TIME - MS_PER_DAY - 1.0,
        1e300,
    ] {
        let d = PlainGregorianDateTime::from_milliseconds(ms);
        assert!(!d.is_valid(), "{ms}");
        assert!(d.has_never_been_computed());
        assert_eq!(d, PlainGregorianDateTime::default());
        assert!(
            !compute_gregorian_date_time(
                ms,
                TimeType::UtcTime,
                no_zone,
                &mut YearMonthDayCache::new()
            )
            .is_valid()
        );
    }
    // The one day of slack on either side still decomposes.
    let d = PlainGregorianDateTime::from_milliseconds(MAX_ECMASCRIPT_TIME + MS_PER_DAY);
    assert_eq!((d.year(), d.month(), d.month_day()), (275_760, 8, 14));
    let d = PlainGregorianDateTime::from_milliseconds(MIN_ECMASCRIPT_TIME - MS_PER_DAY);
    assert_eq!((d.year(), d.month(), d.month_day()), (-271_821, 3, 19));
}

#[test]
fn decomposition_matches_jsc() {
    let golden = include_str!("golden.tsv");
    let mut rows = 0;
    for line in golden.lines().filter(|line| line.starts_with("D\t")) {
        let f: Vec<&str> = line.split('\t').collect();
        let ms: f64 = f[1].parse().unwrap();
        let n = |i: usize| -> i32 { f[i].parse().unwrap() };
        let d = PlainGregorianDateTime::from_milliseconds(ms);
        assert!(d.is_valid(), "{line}");
        assert_eq!(
            (
                d.year(),
                d.month(),
                d.month_day(),
                d.week_day(),
                d.hour(),
                d.minute(),
                d.second()
            ),
            (n(2), n(3), n(4), n(5), n(6), n(7), n(8)),
            "{line}"
        );
        let ms_part = (ms as i64).rem_euclid(1000) as i32;
        assert_eq!(ms_part, n(9), "{line}");
        // And back again.
        let fields = GregorianDateTimeFields {
            year: d.year(),
            month: d.month(),
            month_day: d.month_day(),
            hour: d.hour(),
            minute: d.minute(),
            second: d.second(),
            milliseconds: f64::from(ms_part),
        };
        assert_eq!(
            gregorian_date_time_to_ms(fields, TimeType::UtcTime, no_zone),
            ms,
            "{line}"
        );
        assert_eq!(ms_to_year(ms), n(2), "{line}");
        assert_eq!(ms_to_hours(ms), n(6), "{line}");
        assert_eq!(ms_to_minutes(ms), n(7), "{line}");
        assert_eq!(ms_to_seconds(ms), n(8), "{line}");
        rows += 1;
    }
    assert!(rows > 500, "only {rows} golden rows");
}

#[test]
fn date_constructor_components_match_jsc() {
    let golden = include_str!("golden.tsv");
    let mut rows = 0;
    for line in golden.lines().filter(|line| line.starts_with("C\t")) {
        let f: Vec<&str> = line.split('\t').collect();
        let args: Vec<f64> = f[1]
            .split(',')
            .map(|arg| arg.parse::<f64>().unwrap())
            .collect();
        let expected: f64 = f[2].parse().unwrap();
        let actual = milliseconds_from_components(&args, TimeType::UtcTime, no_zone);
        if expected.is_nan() {
            assert!(actual.is_nan(), "{line}: got {actual}");
        } else {
            assert_eq!(actual, expected, "{line}");
            assert!(!is_negative_zero(actual), "{line}");
        }
        rows += 1;
    }
    assert!(rows >= 55, "only {rows} golden rows");
}

#[test]
fn milliseconds_from_components_defaults_and_two_digit_years() {
    let utc = |args: &[f64]| milliseconds_from_components(args, TimeType::UtcTime, no_zone);
    assert!(utc(&[]).is_nan());
    assert_eq!(utc(&[2000.0]), 946_684_800_000.0);
    assert_eq!(
        utc(&[2000.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0]),
        946_684_800_000.0
    );
    // Years 0..=99 mean 1900..=1999.
    assert_eq!(utc(&[99.0, 0.0]), utc(&[1999.0, 0.0]));
    assert_eq!(utc(&[0.0]), utc(&[1900.0]));
    assert_eq!(utc(&[-0.0]), utc(&[1900.0]));
    assert_ne!(utc(&[100.0]), utc(&[2000.0]));
    assert_eq!(
        utc(&[100.0, 0.0, 1.0]),
        make_day(100.0, 0.0, 1.0) * MS_PER_DAY
    );
    // Fractions are truncated toward zero; -0.5 is the year 0, then 1900.
    assert_eq!(utc(&[2000.9, 0.9, 1.9]), utc(&[2000.0, 0.0, 1.0]));
    assert_eq!(utc(&[-0.5]), utc(&[1900.0]));
    // Only seven arguments are looked at.
    assert_eq!(
        utc(&[2000.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, f64::NAN, 1.0]),
        946_684_800_000.0
    );
    // Anything non-finite among the used arguments is NaN.
    assert!(utc(&[2000.0, f64::INFINITY]).is_nan());
    assert!(utc(&[2000.0, 0.0, 1.0, 0.0, 0.0, 0.0, f64::NAN]).is_nan());
    // The time range limits.
    assert_eq!(utc(&[275_760.0, 8.0, 13.0]), 8.64e15);
    assert!(utc(&[275_760.0, 8.0, 13.0, 0.0, 0.0, 0.0, 1.0]).is_nan());
    assert_eq!(utc(&[-271_821.0, 3.0, 20.0]), -8.64e15);
    assert!(utc(&[-271_821.0, 3.0, 19.0, 23.0, 59.0, 59.0, 999.0]).is_nan());
}

#[test]
fn local_time_conversion_uses_the_supplied_offset() {
    // A zone at UTC+05:30 with no DST.
    let zone = |_: i64, _: TimeType| LocalTimeOffset::new(false, 19_800_000);
    let utc = milliseconds_from_components(&[2000.0, 0.0, 1.0], TimeType::UtcTime, zone);
    let local = milliseconds_from_components(&[2000.0, 0.0, 1.0], TimeType::LocalTime, zone);
    assert_eq!(utc, 946_684_800_000.0);
    assert_eq!(local, 946_684_800_000.0 - 19_800_000.0);

    let mut seen = Vec::new();
    let r = local_time_to_ms(1000.9, TimeType::LocalTime, |ms, ty| {
        seen.push((ms, ty));
        LocalTimeOffset::new(true, -3_600_000)
    });
    assert_eq!(r, 1000.9 + 3_600_000.0);
    assert_eq!(seen, vec![(1000, TimeType::LocalTime)]);

    // UTC input and values far outside the range never consult the zone.
    assert_eq!(local_time_to_ms(5.0, TimeType::UtcTime, no_zone), 5.0);
    assert!(local_time_to_ms(f64::NAN, TimeType::LocalTime, no_zone).is_nan());
    assert_eq!(local_time_to_ms(1e18, TimeType::LocalTime, no_zone), 1e18);
    assert_eq!(
        local_time_to_ms(8.64e15 + 86_400_000.0, TimeType::LocalTime, |_, _| {
            LocalTimeOffset::new(false, 1)
        }),
        8.64e15 + 86_400_000.0 - 1.0
    );

    // A local time that lands outside the range after conversion is clipped to NaN.
    let r = milliseconds_from_components(&[275_760.0, 8.0, 13.0], TimeType::LocalTime, |_, _| {
        LocalTimeOffset::new(false, -1)
    });
    assert!(r.is_nan());
}

#[test]
fn compute_gregorian_date_time_in_local_time() {
    let mut cache = YearMonthDayCache::new();
    // 2000-01-01T00:00:00Z seen from UTC-08:00 (PST) and from UTC+14:00.
    let pst = compute_gregorian_date_time(
        946_684_800_000.0,
        TimeType::LocalTime,
        |ms, ty| {
            assert_eq!((ms, ty), (946_684_800_000, TimeType::UtcTime));
            LocalTimeOffset::new(false, -8 * 3_600_000)
        },
        &mut cache,
    );
    assert_eq!(
        (
            pst.year(),
            pst.month(),
            pst.month_day(),
            pst.week_day(),
            pst.hour(),
            pst.minute()
        ),
        (1999, 11, 31, 5, 16, 0)
    );
    assert_eq!((pst.utc_offset_in_minute(), pst.is_dst()), (-480, false));

    let kiritimati = compute_gregorian_date_time(
        946_684_800_000.0,
        TimeType::LocalTime,
        |_, _| LocalTimeOffset::new(true, 14 * 3_600_000),
        &mut cache,
    );
    assert_eq!(
        (
            kiritimati.year(),
            kiritimati.month(),
            kiritimati.month_day(),
            kiritimati.hour()
        ),
        (2000, 0, 1, 14)
    );
    assert_eq!(
        (kiritimati.utc_offset_in_minute(), kiritimati.is_dst()),
        (840, true)
    );

    // Output in UTC never consults the zone, and carries no offset.
    let utc =
        compute_gregorian_date_time(946_684_800_000.0, TimeType::UtcTime, no_zone, &mut cache);
    assert_eq!(
        (utc.hour(), utc.utc_offset_in_minute(), utc.is_dst()),
        (0, 0, false)
    );

    // The edge of the range: the shifted value may go one day past it, but not further.
    let edge = compute_gregorian_date_time(
        MAX_ECMASCRIPT_TIME,
        TimeType::LocalTime,
        |_, _| LocalTimeOffset::new(false, 3_600_000),
        &mut cache,
    );
    assert_eq!(
        (edge.year(), edge.month(), edge.month_day(), edge.hour()),
        (275_760, 8, 13, 1)
    );
    let beyond = compute_gregorian_date_time(
        MAX_ECMASCRIPT_TIME + MS_PER_DAY,
        TimeType::LocalTime,
        |_, _| LocalTimeOffset::new(false, 1),
        &mut cache,
    );
    assert!(!beyond.is_valid());
    // Offsets that do not fit the payload give an invalid result rather than a wrong one.
    let silly = compute_gregorian_date_time(
        0.0,
        TimeType::LocalTime,
        |_, _| LocalTimeOffset::new(false, 3 * 86_400_000),
        &mut cache,
    );
    assert!(!silly.is_valid());
}

#[test]
fn gregorian_date_time_to_ms_composes_fields() {
    let fields = GregorianDateTimeFields {
        year: 2000,
        month: 1,
        month_day: 29,
        hour: 12,
        minute: 34,
        second: 56,
        milliseconds: 789.0,
    };
    assert_eq!(
        gregorian_date_time_to_ms(fields, TimeType::UtcTime, no_zone),
        951_827_696_789.0
    );
    assert_eq!(
        gregorian_date_time_to_ms(fields, TimeType::LocalTime, |_, _| LocalTimeOffset::new(
            false, 60_000
        )),
        951_827_696_789.0 - 60_000.0
    );
    // Out-of-range fields carry.
    let carried = GregorianDateTimeFields {
        year: 1999,
        month: 12,
        month_day: 1,
        hour: 24,
        minute: 0,
        second: 0,
        milliseconds: 0.0,
    };
    assert_eq!(
        gregorian_date_time_to_ms(carried, TimeType::UtcTime, no_zone),
        946_684_800_000.0 + MS_PER_DAY
    );
}

#[test]
fn year_month_day_cache_returns_the_same_answers() {
    let mut cache = YearMonthDayCache::default();
    // Walk forward through every day for a few years, then jump around.
    for days in -800..2500 {
        assert_eq!(
            cache.year_month_day_from_days(days),
            year_month_day_from_days(days)
        );
    }
    let mut x: u32 = 12345;
    for _ in 0..20_000 {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let days = (x >> 3) as i32 % 100_000_000 * if x & 1 == 0 { 1 } else { -1 };
        assert_eq!(
            cache.year_month_day_from_days(days),
            year_month_day_from_days(days)
        );
        for step in 1..5 {
            assert_eq!(
                cache.year_month_day_from_days(days + step),
                year_month_day_from_days(days + step)
            );
        }
        assert_eq!(
            cache.year_month_day_from_days(days - 1),
            year_month_day_from_days(days - 1)
        );
    }
    cache.clear();
    assert_eq!(cache, YearMonthDayCache::new());
}

#[test]
fn equivalent_year_keeps_leapness_and_first_weekday() {
    for year in (-271_821..=275_760)
        .step_by(3)
        .chain([-4, -1, 0, 1, 1900, 2000, 2100])
    {
        let eq = equivalent_year(year);
        assert!((2008..=2035).contains(&eq), "{year} -> {eq}");
        assert_eq!(is_leap_year(eq), is_leap_year(year), "{year}");
        assert_eq!(
            week_day(days_from_year_month(eq, 0)),
            week_day(days_from_year_month(year, 0)),
            "{year}"
        );
    }
    // Years 28 apart in this range are equivalent, and an equivalent year maps to itself.
    assert_eq!(equivalent_year(2008), 2008);
    assert_eq!(equivalent_year(2036), 2008);
    assert_eq!(equivalent_year(1980), 2008);
}

#[test]
fn equivalent_time_keeps_month_day_and_time_of_day() {
    let mut ms = -8_640_000_000_000_000_i64 - 86_400_000;
    while ms <= 8_640_000_000_000_000 + 86_400_000 {
        let eq = equivalent_time(ms);
        let (y, m, d) = year_month_day_from_days(ms_to_days_int64(Int64Milliseconds::new(ms)));
        let (ey, em, ed) = year_month_day_from_days(ms_to_days_int64(Int64Milliseconds::new(eq)));
        assert_eq!((m, d), (em, ed), "{ms}");
        assert!((2008..=2035).contains(&ey), "{ms}");
        assert_eq!(ey, equivalent_year(y), "{ms}");
        assert_eq!(eq.rem_euclid(86_400_000), ms.rem_euclid(86_400_000), "{ms}");
        ms += 86_400_000 * 1_237 + 55_555_555;
    }
}

#[test]
fn ymdhms_to_milliseconds_uses_a_one_based_month() {
    assert_eq!(ymdhms_to_milliseconds(1970, 1, 1, 0, 0, 0, 0.0), 0.0);
    assert_eq!(
        ymdhms_to_milliseconds(2000, 2, 29, 12, 34, 56, 789.0),
        951_827_696_789.0
    );
    assert_eq!(
        ymdhms_to_milliseconds(1969, 12, 31, 23, 59, 59, 999.0),
        -1.0
    );
    assert_eq!(
        ymdhms_to_milliseconds(275_760, 9, 13, 0, 0, 0, 0.0),
        8.64e15
    );
    assert!(ymdhms_to_milliseconds(275_760, 9, 13, 0, 0, 0, 1.0).is_nan());
    assert_eq!(
        ymdhms_to_milliseconds(-271_821, 4, 20, 0, 0, 0, 0.0),
        -8.64e15
    );
    assert!(ymdhms_to_milliseconds(-271_821, 4, 19, 0, 0, 0, 0.0).is_nan());
    assert!(ymdhms_to_milliseconds(2000, 0, 1, 0, 0, 0, 0.0).is_nan());
    assert!(ymdhms_to_milliseconds(2000, 13, 1, 0, 0, 0, 0.0).is_nan());
    assert!(ymdhms_to_milliseconds(2000, i64::MIN, 1, 0, 0, 0, 0.0).is_nan());
}

#[test]
fn packed_date_round_trips_every_field() {
    let mut count = 0;
    for year in [
        -271_821, -271_820, -100_000, -1, 0, 1, 1970, 2024, 100_000, 275_759, 275_760,
    ] {
        for month in [0, 1, 6, 11] {
            for month_day in [1, 15, 28, 31] {
                for week_day in [0, 3, 6] {
                    for (hour, minute, second) in [(0, 0, 0), (23, 59, 59), (12, 30, 1)] {
                        for utc_offset in [-1440, -480, -1, 0, 1, 330, 840, 1440] {
                            for is_dst in [false, true] {
                                let d = PlainGregorianDateTime::new(
                                    year, month, month_day, week_day, hour, minute, second,
                                    utc_offset, is_dst,
                                );
                                assert!(d.is_valid());
                                assert!(!d.has_never_been_computed());
                                assert_eq!(d.year(), year);
                                assert_eq!(d.month(), month);
                                assert_eq!(d.month_day(), month_day);
                                assert_eq!(d.week_day(), week_day);
                                assert_eq!(d.hour(), hour);
                                assert_eq!(d.minute(), minute);
                                assert_eq!(d.second(), second);
                                assert_eq!(d.utc_offset_in_minute(), utc_offset);
                                assert_eq!(d.is_dst(), is_dst);
                                assert_eq!(
                                    PlainGregorianDateTime::try_new(
                                        year, month, month_day, week_day, hour, minute, second,
                                        utc_offset, is_dst,
                                    ),
                                    Some(d)
                                );
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(count > 10_000);
}

#[test]
fn packed_date_layout_matches_the_original() {
    // 1970-01-01T00:00:00Z, Thursday, no offset: year 1970 in the top 21 bits, month 0,
    // monthDay 1 at bit 34, weekDay 4 at bit 31.
    let d = PlainGregorianDateTime::new(1970, 0, 1, 4, 0, 0, 0, 0, false);
    assert_eq!(
        d.payload(),
        (1970_u64 << 43) | (1_u64 << 34) | (4_u64 << 31)
    );
    // A negative year occupies the top bits in two's complement.
    let d = PlainGregorianDateTime::new(-1, 0, 1, 0, 0, 0, 0, 0, false);
    assert_eq!(d.payload() >> 43, (1_u64 << 21) - 1);
    // A negative offset is 13-bit two's complement at bit 1; isDST is bit 0.
    let d = PlainGregorianDateTime::new(1970, 0, 1, 0, 0, 0, 0, -1, true);
    assert_eq!((d.payload() >> 1) & 0x1fff, 0x1fff);
    assert_eq!(d.payload() & 1, 1);
}

#[test]
fn packed_date_validity_states() {
    let never = PlainGregorianDateTime::default();
    assert!(!never.is_valid());
    assert!(never.has_never_been_computed());
    assert_eq!(never.payload(), 0);

    let stale = PlainGregorianDateTime::stale_marker();
    assert!(!stale.is_valid());
    assert!(!stale.has_never_been_computed());
    assert_eq!(stale.payload(), 1);

    let real = PlainGregorianDateTime::from_milliseconds(0.0);
    assert!(real.is_valid());
    assert!(!real.has_never_been_computed());
}

#[test]
fn try_new_rejects_out_of_range_fields() {
    let ok = |year, month, day, wd, h, mi, s, off| {
        PlainGregorianDateTime::try_new(year, month, day, wd, h, mi, s, off, false).is_some()
    };
    assert!(ok(2000, 1, 29, 2, 12, 34, 56, 60));
    assert!(!ok(-271_822, 0, 1, 0, 0, 0, 0, 0));
    assert!(!ok(275_761, 0, 1, 0, 0, 0, 0, 0));
    assert!(!ok(2000, 12, 1, 0, 0, 0, 0, 0));
    assert!(!ok(2000, -1, 1, 0, 0, 0, 0, 0));
    assert!(!ok(2000, 0, 0, 0, 0, 0, 0, 0));
    assert!(!ok(2000, 0, 32, 0, 0, 0, 0, 0));
    assert!(!ok(2000, 0, 1, 7, 0, 0, 0, 0));
    assert!(!ok(2000, 0, 1, 0, 24, 0, 0, 0));
    assert!(!ok(2000, 0, 1, 0, 0, 60, 0, 0));
    assert!(!ok(2000, 0, 1, 0, 0, 0, 60, 0));
    assert!(!ok(2000, 0, 1, 0, 0, 0, 0, 1441));
    assert!(!ok(2000, 0, 1, 0, 0, 0, 0, -1441));
}

#[test]
fn full_range_round_trip_through_decomposition() {
    let mut ms = MIN_ECMASCRIPT_TIME;
    while ms <= MAX_ECMASCRIPT_TIME {
        let d = ms_to_utc_gregorian_date_time(ms);
        assert!(d.is_valid());
        let ms_part = (ms as i64).rem_euclid(1000);
        let back = make_date(
            make_day(
                f64::from(d.year()),
                f64::from(d.month()),
                f64::from(d.month_day()),
            ),
            make_time(
                f64::from(d.hour()),
                f64::from(d.minute()),
                f64::from(d.second()),
                ms_part as f64,
            ),
        );
        assert_eq!(back, ms);
        assert_eq!(time_clip(back), ms);
        ms += 86_400_000.0 * 99_991.0 + 123_456_789.0;
    }
}
