// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! ISO 8601 / RFC 9557 string parsers for `Temporal.PlainDate`, `MonthCode`,
//! `Duration`, and calendar identifiers.
//!
//! Adapted from WebKit `Source/JavaScriptCore/runtime/ISO8601.cpp` at revision
//! `6468bf53e0a3a1fb364fc0bd894b35dbc50af01b`.

use super::instant::ExactTime;
use super::iso::{
    NS_PER_DAY, NS_PER_HOUR, NS_PER_MICROSECOND, NS_PER_MILLISECOND, NS_PER_MINUTE, NS_PER_SECOND,
    days_in_month, get_utc_epoch_nanoseconds, is_iso_date_within_limits, is_year_within_limits,
};
use super::plain_date_time::PlainDateTime;
use super::zoned_date_time::{MatchBehaviour, OffsetBehaviour, StartOfDayMode, TimeZoneId};
use super::{
    CalendarId, Duration, ParsedMonthCode, PlainDate, PlainTime, RelativeTo, TemporalError,
};
use crate::calendar;

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(input: &'a str) -> Option<Self> {
        if !input.is_ascii() {
            return None;
        }
        Some(Self {
            bytes: input.as_bytes(),
            pos: 0,
        })
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn at_end(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn rest(&self) -> &'a [u8] {
        &self.bytes[self.pos..]
    }

    fn advance(&mut self) {
        self.pos += 1;
    }

    fn advance_by(&mut self, n: usize) {
        self.pos += n;
    }

    fn checkpoint(&self) -> usize {
        self.pos
    }

    fn restore(&mut self, pos: usize) {
        self.pos = pos;
    }
}

/// `ISO8601::parseMonthCode`:
/// `M00L` | `M0[1-9]L?` | `M[1-9][0-9]L?`.
pub(crate) fn parse_month_code(input: &str) -> Option<ParsedMonthCode> {
    let b = input.as_bytes();
    if b.len() < 3
        || b.len() > 4
        || b[0] != b'M'
        || !b[1].is_ascii_digit()
        || !b[2].is_ascii_digit()
    {
        return None;
    }
    if b.len() == 4 && b[3] != b'L' {
        return None;
    }
    if b[1] == b'0' && b[2] == b'0' && b.len() == 3 {
        return None;
    }
    let month_number = (b[1] - b'0') * 10 + (b[2] - b'0');
    Some(ParsedMonthCode {
        month_number,
        is_leap_month: b.len() == 4,
    })
}

fn parse_decimal_i32(digits: &[u8]) -> i32 {
    let mut acc = 0_i32;
    for &b in digits {
        acc = acc * 10 + i32::from(b - b'0');
    }
    acc
}

fn parse_decimal_f64(digits: &[u8]) -> f64 {
    // WebKit uses parseInt(..., 10) returning double; float64 saturates to inf on huge digit runs,
    // which double_to_i64_saturating / isValidDuration then rejects cleanly.
    let s = std::str::from_utf8(digits).unwrap_or("");
    s.parse::<f64>().unwrap_or(f64::INFINITY)
}

fn handle_duration_fraction(
    duration: &mut Duration,
    factor: i64,
    fraction_digits: &[u8],
    unit: u8,
) {
    let mut padded = [b'0'; 9];
    padded[..fraction_digits.len()].copy_from_slice(fraction_digits);
    let mut fraction = factor * i64::from(parse_decimal_i32(&padded));
    if fraction == 0 {
        return;
    }
    const DIVISOR: i64 = 1_000_000_000;
    if unit == b'H' {
        fraction *= 60;
        duration.minutes = fraction / DIVISOR;
        fraction %= DIVISOR;
        if fraction == 0 {
            return;
        }
    }
    if unit != b'S' {
        fraction *= 60;
        duration.seconds = fraction / DIVISOR;
        fraction %= DIVISOR;
        if fraction == 0 {
            return;
        }
    }
    duration.milliseconds = fraction / (NS_PER_MILLISECOND as i64);
    duration.microseconds =
        i128::from((fraction % (NS_PER_MILLISECOND as i64)) / (NS_PER_MICROSECOND as i64));
    duration.nanoseconds = i128::from(fraction % (NS_PER_MICROSECOND as i64));
}

/// `ISO8601::parseDuration` (`[+-]?P...T...`).
pub(crate) fn parse_duration(input: &str) -> Option<Duration> {
    let mut cur = Cursor::new(input)?;
    if cur.remaining() < 3 {
        return None;
    }
    let mut result = Duration::default();
    let factor: i64 = match cur.peek()? {
        b'+' => {
            cur.advance();
            1
        }
        b'-' => {
            cur.advance();
            -1
        }
        _ => 1,
    };
    if !cur.peek()?.eq_ignore_ascii_case(&b'P') {
        return None;
    }
    cur.advance();

    let mut has_any = false;
    let mut date_part_index: u8 = 0;
    while date_part_index < 4 && cur.peek().is_some_and(|b| b.is_ascii_digit()) {
        let mut digits = 1;
        while cur.peek_at(digits).is_some_and(|b| b.is_ascii_digit()) {
            digits += 1;
        }
        let val_f64 = (factor as f64) * parse_decimal_f64(&cur.rest()[..digits]);
        cur.advance_by(digits);
        let designator = cur.peek()?.to_ascii_uppercase();
        cur.advance();
        let val_i64 = super::double_to_i64_saturating(val_f64);
        match designator {
            b'Y' => {
                if date_part_index > 0 {
                    return None;
                }
                result.years = val_i64;
                date_part_index = 1;
            }
            b'M' => {
                if date_part_index >= 2 {
                    return None;
                }
                result.months = val_i64;
                date_part_index = 2;
            }
            b'W' => {
                if date_part_index >= 3 {
                    return None;
                }
                result.weeks = val_i64;
                date_part_index = 3;
            }
            b'D' => {
                result.days = val_i64;
                date_part_index = 4;
            }
            _ => return None,
        }
        has_any = true;
    }

    if cur.at_end() {
        return has_any.then_some(result);
    }

    if cur.remaining() < 3 || !cur.peek()?.eq_ignore_ascii_case(&b'T') {
        return None;
    }
    cur.advance();

    let mut has_time = false;
    let mut time_part_index: u8 = 0;
    while time_part_index < 3 && cur.peek().is_some_and(|b| b.is_ascii_digit()) {
        let mut digits = 1;
        while cur.peek_at(digits).is_some_and(|b| b.is_ascii_digit()) {
            digits += 1;
        }
        let val_f64 = (factor as f64) * parse_decimal_f64(&cur.rest()[..digits]);
        cur.advance_by(digits);
        if cur.at_end() {
            return None;
        }

        let mut frac: Option<&[u8]> = None;
        if matches!(cur.peek(), Some(b'.' | b',')) {
            cur.advance();
            let mut fdigits = 0;
            while cur.peek_at(fdigits).is_some_and(|b| b.is_ascii_digit()) {
                fdigits += 1;
            }
            if fdigits == 0 || fdigits > 9 {
                return None;
            }
            frac = Some(&cur.rest()[..fdigits]);
            cur.advance_by(fdigits);
            if cur.at_end() {
                return None;
            }
        }

        let designator = cur.peek()?.to_ascii_uppercase();
        cur.advance();
        let val_i64 = super::double_to_i64_saturating(val_f64);
        match designator {
            b'H' => {
                if time_part_index > 0 {
                    return None;
                }
                result.hours = val_i64;
                if let Some(f) = frac {
                    handle_duration_fraction(&mut result, factor, f, b'H');
                    time_part_index = 3;
                } else {
                    time_part_index = 1;
                }
            }
            b'M' => {
                if time_part_index >= 2 {
                    return None;
                }
                result.minutes = val_i64;
                if let Some(f) = frac {
                    handle_duration_fraction(&mut result, factor, f, b'M');
                    time_part_index = 3;
                } else {
                    time_part_index = 2;
                }
            }
            b'S' => {
                result.seconds = val_i64;
                if let Some(f) = frac {
                    handle_duration_fraction(&mut result, factor, f, b'S');
                }
                time_part_index = 3;
            }
            _ => return None,
        }
        has_time = true;
    }

    if !cur.at_end() || !has_time {
        return None;
    }
    Some(result)
}

#[derive(Clone, Copy)]
struct ParsedDateRaw {
    year: i32,
    month: u8,
    day: u8,
    in_year_limits: bool,
}

fn parse_date_year(cur: &mut Cursor<'_>) -> Option<i32> {
    let (extended, factor) = match cur.peek()? {
        b'+' => {
            cur.advance();
            (true, 1)
        }
        b'-' => {
            cur.advance();
            (true, -1)
        }
        _ => (false, 1),
    };
    let digits = if extended { 6 } else { 4 };
    if cur.remaining() < digits {
        return None;
    }
    let slice = &cur.rest()[..digits];
    if !slice.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let year = parse_decimal_i32(slice) * factor;
    if year == 0 && factor < 0 {
        return None;
    }
    cur.advance_by(digits);
    Some(year)
}

fn parse_date_month(cur: &mut Cursor<'_>) -> Option<u8> {
    if cur.remaining() < 2 {
        return None;
    }
    let c1 = cur.peek()?;
    let c2 = cur.peek_at(1)?;
    if !matches!(c1, b'0' | b'1') || !c2.is_ascii_digit() {
        return None;
    }
    let month = (c1 - b'0') * 10 + (c2 - b'0');
    if !(1..=12).contains(&month) {
        return None;
    }
    cur.advance_by(2);
    Some(month)
}

fn parse_date_day(cur: &mut Cursor<'_>, year: i32, month: u8) -> Option<u8> {
    if cur.remaining() < 2 {
        return None;
    }
    let c1 = cur.peek()?;
    let c2 = cur.peek_at(1)?;
    if !(b'0'..=b'3').contains(&c1) || !c2.is_ascii_digit() {
        return None;
    }
    let day = (c1 - b'0') * 10 + (c2 - b'0');
    if day == 0 || day > days_in_month(year, month) {
        return None;
    }
    cur.advance_by(2);
    Some(day)
}

fn parse_date(cur: &mut Cursor<'_>) -> Option<ParsedDateRaw> {
    let year = parse_date_year(cur)?;
    let extended = if cur.peek() == Some(b'-') {
        cur.advance();
        true
    } else {
        false
    };
    let month = parse_date_month(cur)?;
    if extended {
        if cur.peek() != Some(b'-') {
            return None;
        }
        cur.advance();
    } else if cur.peek() == Some(b'-') {
        return None;
    }
    let day = parse_date_day(cur, year, month)?;
    Some(ParsedDateRaw {
        year,
        month,
        day,
        in_year_limits: is_year_within_limits(year),
    })
}

fn parse_date_spec_year_month(cur: &mut Cursor<'_>) -> Option<(i32, u8)> {
    let year = parse_date_year(cur)?;
    if cur.peek() == Some(b'-') {
        cur.advance();
    }
    let month = parse_date_month(cur)?;
    Some((year, month))
}

fn parse_date_spec_month_day(cur: &mut Cursor<'_>) -> Option<(u8, u8)> {
    if cur.remaining() >= 2 && cur.peek() == Some(b'-') && cur.peek_at(1) == Some(b'-') {
        cur.advance_by(2);
    }
    let month = parse_date_month(cur)?;
    if cur.peek() == Some(b'-') {
        cur.advance();
    }
    let day = parse_date_day(cur, 1972, month)?;
    Some((month, day))
}

#[derive(Clone, Copy)]
struct ParsedTime {
    hour: u8,
    minute: u8,
    second: u8,
    millisecond: u16,
    microsecond: u16,
    nanosecond: u16,
    has_seconds: bool,
}

fn parse_time_spec(
    cur: &mut Cursor<'_>,
    accept_second_60: bool,
    allow_sub_minute: bool,
) -> Option<ParsedTime> {
    if cur.remaining() < 2 {
        return None;
    }
    let h1 = cur.peek()?;
    let h2 = cur.peek_at(1)?;
    if !(b'0'..=b'2').contains(&h1) || !h2.is_ascii_digit() {
        return None;
    }
    let hour = (h1 - b'0') * 10 + (h2 - b'0');
    if hour >= 24 {
        return None;
    }
    cur.advance_by(2);

    let Some(next) = cur.peek() else {
        return Some(ParsedTime {
            hour,
            minute: 0,
            second: 0,
            millisecond: 0,
            microsecond: 0,
            nanosecond: 0,
            has_seconds: false,
        });
    };
    let split_by_colon = if next == b':' {
        cur.advance();
        true
    } else if (b'0'..=b'5').contains(&next) {
        false
    } else {
        return Some(ParsedTime {
            hour,
            minute: 0,
            second: 0,
            millisecond: 0,
            microsecond: 0,
            nanosecond: 0,
            has_seconds: false,
        });
    };

    if cur.remaining() < 2 {
        return None;
    }
    let m1 = cur.peek()?;
    let m2 = cur.peek_at(1)?;
    if !(b'0'..=b'5').contains(&m1) || !m2.is_ascii_digit() {
        return None;
    }
    let minute = (m1 - b'0') * 10 + (m2 - b'0');
    cur.advance_by(2);

    let Some(next) = cur.peek() else {
        return Some(ParsedTime {
            hour,
            minute,
            second: 0,
            millisecond: 0,
            microsecond: 0,
            nanosecond: 0,
            has_seconds: false,
        });
    };
    if split_by_colon {
        if next == b':' {
            cur.advance();
        } else {
            return Some(ParsedTime {
                hour,
                minute,
                second: 0,
                millisecond: 0,
                microsecond: 0,
                nanosecond: 0,
                has_seconds: false,
            });
        }
    } else {
        let max_s1 = if accept_second_60 { b'6' } else { b'5' };
        if !(b'0'..=max_s1).contains(&next) {
            return Some(ParsedTime {
                hour,
                minute,
                second: 0,
                millisecond: 0,
                microsecond: 0,
                nanosecond: 0,
                has_seconds: false,
            });
        }
    }

    if !allow_sub_minute {
        return None;
    }
    if cur.remaining() < 2 {
        return None;
    }
    let s1 = cur.peek()?;
    let s2 = cur.peek_at(1)?;
    let second = if (b'0'..=b'5').contains(&s1) {
        if !s2.is_ascii_digit() {
            return None;
        }
        cur.advance_by(2);
        (s1 - b'0') * 10 + (s2 - b'0')
    } else if accept_second_60 && s1 == b'6' && s2 == b'0' {
        cur.advance_by(2);
        59
    } else {
        return None;
    };

    let (mut millisecond, mut microsecond, mut nanosecond) = (0_u16, 0_u16, 0_u16);
    if matches!(cur.peek(), Some(b'.' | b',')) {
        cur.advance();
        let mut digits = 0;
        let max_count = cur.remaining().min(9);
        while digits < max_count && cur.peek_at(digits).is_some_and(|b| b.is_ascii_digit()) {
            digits += 1;
        }
        if digits == 0 {
            return None;
        }
        let mut padded = [b'0'; 9];
        padded[..digits].copy_from_slice(&cur.rest()[..digits]);
        cur.advance_by(digits);
        millisecond = parse_decimal_i32(&padded[0..3]) as u16;
        microsecond = parse_decimal_i32(&padded[3..6]) as u16;
        nanosecond = parse_decimal_i32(&padded[6..9]) as u16;
    }

    Some(ParsedTime {
        hour,
        minute,
        second,
        millisecond,
        microsecond,
        nanosecond,
        has_seconds: true,
    })
}

fn parse_utc_offset(cur: &mut Cursor<'_>, allow_sub_minute: bool) -> Option<(i64, bool)> {
    if cur.remaining() < 3 {
        return None;
    }
    let factor: i64 = match cur.peek()? {
        b'+' => {
            cur.advance();
            1
        }
        b'-' => {
            cur.advance();
            -1
        }
        _ => return None,
    };
    let t = parse_time_spec(cur, false, allow_sub_minute)?;
    let ns = (i64::from(t.hour) * (NS_PER_HOUR as i64)
        + i64::from(t.minute) * (NS_PER_MINUTE as i64)
        + i64::from(t.second) * (NS_PER_SECOND as i64)
        + i64::from(t.millisecond) * (NS_PER_MILLISECOND as i64)
        + i64::from(t.microsecond) * (NS_PER_MICROSECOND as i64)
        + i64::from(t.nanosecond))
        * factor;
    Some((ns, t.has_seconds))
}

fn can_be_rfc9557_annotation(cur: &Cursor<'_>) -> bool {
    let rest = cur.rest();
    if rest.len() < 5 || rest[0] != b'[' {
        return false;
    }
    let mut i = 1;
    if rest[i] == b'!' {
        i += 1;
    }
    if i >= rest.len() || !(rest[i].is_ascii_lowercase() || rest[i] == b'_') {
        return false;
    }
    i += 1;
    while i < rest.len() {
        let b = rest[i];
        if b == b'=' {
            return true;
        }
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_' {
            i += 1;
        } else {
            return false;
        }
    }
    false
}

fn is_tz_leading_char(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'.' || b == b'_'
}

fn is_tz_char(b: u8) -> bool {
    is_tz_leading_char(b) || b.is_ascii_digit() || b == b'-' || b == b'+'
}

fn parse_time_zone_iana_name(cur: &mut Cursor<'_>) -> bool {
    let rest = cur.rest();
    let mut len = 0;
    let mut at_start = true;
    while len < rest.len() {
        let b = rest[len];
        if b == b'/' {
            if at_start {
                break;
            }
            at_start = true;
        } else if (at_start && is_tz_leading_char(b)) || (!at_start && is_tz_char(b)) {
            at_start = false;
        } else {
            break;
        }
        len += 1;
    }
    if at_start {
        return false;
    }
    cur.advance_by(len);
    true
}

enum ParsedTzAnnotation<'a> {
    Name(&'a str),
    OffsetNs(i64),
}

fn parse_time_zone_annotation<'a>(cur: &mut Cursor<'a>) -> Option<ParsedTzAnnotation<'a>> {
    if cur.remaining() < 3 || cur.peek() != Some(b'[') {
        return None;
    }
    cur.advance();
    if cur.peek() == Some(b'!') {
        cur.advance();
    }
    let start = cur.pos;
    let parsed = if parse_time_zone_iana_name(cur) {
        ParsedTzAnnotation::Name(std::str::from_utf8(&cur.bytes[start..cur.pos]).ok()?)
    } else {
        let (off_ns, _) = parse_utc_offset(cur, false)?;
        ParsedTzAnnotation::OffsetNs(off_ns)
    };
    if cur.peek() != Some(b']') {
        return None;
    }
    cur.advance();
    Some(parsed)
}

fn parse_annotations<'a>(cur: &mut Cursor<'a>) -> Option<Option<&'a str>> {
    if !can_be_rfc9557_annotation(cur) {
        return None;
    }
    let mut first_calendar: Option<&'a str> = None;
    let mut calendar_count = 0_usize;
    let mut calendar_was_critical = false;

    while can_be_rfc9557_annotation(cur) {
        let critical = cur.peek_at(1) == Some(b'!');
        cur.advance_by(if critical { 2 } else { 1 });

        let key_start = cur.pos;
        while cur.peek() != Some(b'=') {
            cur.advance();
        }
        let key = &cur.bytes[key_start..cur.pos];
        if key.is_empty() {
            return None;
        }
        cur.advance(); // '='

        let val_start = cur.pos;
        while let Some(b) = cur.peek() {
            if b == b']' {
                break;
            }
            if !(b.is_ascii_alphanumeric() || b == b'-') {
                return None;
            }
            cur.advance();
        }
        let val = &cur.bytes[val_start..cur.pos];
        if val.is_empty() || cur.peek() != Some(b']') {
            return None;
        }
        cur.advance(); // ']'

        if key == b"u-ca" {
            // Validate calendar value components: each 3..=8 alphanumerics separated by '-'.
            let mut comp_len = 0_usize;
            for &b in val {
                if b == b'-' {
                    if !(3..=8).contains(&comp_len) {
                        return None;
                    }
                    comp_len = 0;
                } else if b.is_ascii_alphanumeric() {
                    comp_len += 1;
                } else {
                    return None;
                }
            }
            if !(3..=8).contains(&comp_len) {
                return None;
            }
            calendar_count += 1;
            if first_calendar.is_none() {
                first_calendar = std::str::from_utf8(val).ok();
            }
            if critical {
                if calendar_count == 1 {
                    calendar_was_critical = true;
                } else {
                    return None;
                }
            }
            if calendar_was_critical && calendar_count > 1 {
                return None;
            }
        } else if critical {
            return None;
        }
    }
    Some(first_calendar)
}

fn parse_trailing_tokens_with_tz<'a>(
    cur: &mut Cursor<'a>,
    tz_required: bool,
) -> Option<(Option<ParsedTzAnnotation<'a>>, Option<&'a str>)> {
    let tz = if cur.peek() == Some(b'[') && !can_be_rfc9557_annotation(cur) {
        Some(parse_time_zone_annotation(cur)?)
    } else if tz_required {
        return None;
    } else {
        None
    };
    let cal = if !cur.at_end() && can_be_rfc9557_annotation(cur) {
        parse_annotations(cur)?
    } else {
        None
    };
    Some((tz, cal))
}

fn parse_trailing_tokens<'a>(cur: &mut Cursor<'a>, tz_required: bool) -> Option<Option<&'a str>> {
    parse_trailing_tokens_with_tz(cur, tz_required).map(|(_, cal)| cal)
}

/// Parsed unzoned ISO date-time string for `Temporal.PlainDate.from(string)`.
pub(crate) struct ParsedPlainDateString<'a> {
    pub(crate) year: i32,
    pub(crate) month: u8,
    pub(crate) day: u8,
    pub(crate) in_year_limits: bool,
    pub(crate) calendar: Option<&'a str>,
}

/// `ParseISODateTime(string, « TemporalDateTimeString[~Zoned] »)`.
pub(crate) fn parse_plain_date_string(input: &str) -> Option<ParsedPlainDateString<'_>> {
    let mut cur = Cursor::new(input)?;
    let date = parse_date(&mut cur)?;
    if matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
        cur.advance();
        parse_time_spec(&mut cur, true, true)?;
        if let Some(b) = cur.peek() {
            if matches!(b, b'Z' | b'z') {
                return None; // [~Zoned] forbids Z
            }
            if matches!(b, b'+' | b'-') {
                parse_utc_offset(&mut cur, true)?;
            }
        }
    }
    let calendar = parse_trailing_tokens(&mut cur, false)?;
    if !cur.at_end() {
        return None;
    }
    Some(ParsedPlainDateString {
        year: date.year,
        month: date.month,
        day: date.day,
        in_year_limits: date.in_year_limits,
        calendar,
    })
}

/// Short partial dates admit annotations but no time. Full forms validate
/// the complete date before discarding the unrepresented component.
pub(super) fn parse_partial_date(
    input: &str,
    year_month: bool,
) -> Option<(i32, u8, u8, CalendarId)> {
    let (year, month, day, calendar) = if let Some(date) = parse_plain_date_string(input) {
        (date.year, date.month, date.day, date.calendar)
    } else {
        let mut cur = Cursor::new(input)?;
        let (year, month, day) = if year_month {
            let (y, m) = parse_date_spec_year_month(&mut cur)?;
            (y, m, 1)
        } else {
            let (m, d) = parse_date_spec_month_day(&mut cur)?;
            (1972, m, d)
        };
        let calendar = parse_trailing_tokens(&mut cur, false)?;
        if !cur.at_end() || calendar.is_some_and(|id| !id.eq_ignore_ascii_case("iso8601")) {
            return None;
        }
        (year, month, day, calendar)
    };
    let id = CalendarId::from_builtin_str(calendar.unwrap_or("iso8601"))?;
    // ISO month-days can drop the input year immediately. Other calendars
    // must first convert the entire ISO date to a calendar date.
    if !year_month && id != CalendarId::Iso8601 && !is_iso_date_within_limits(year, month, day) {
        return None;
    }
    Some(if year_month {
        (year, month, 1, id)
    } else {
        (1972, month, day, id)
    })
}

/// Validates and constructs a [`PlainDate`] from an ISO date-time string.
pub(crate) fn plain_date_from_string(input: &str) -> Result<PlainDate, TemporalError> {
    let parsed = parse_plain_date_string(input)
        .ok_or_else(|| TemporalError::range("invalid date string"))?;
    let calendar_id = match parsed.calendar {
        Some(cal) => CalendarId::from_builtin_str(cal).ok_or_else(|| {
            TemporalError::range(format!("'{cal}' is not a valid calendar identifier"))
        })?,
        None => CalendarId::Iso8601,
    };
    if !parsed.in_year_limits || !is_iso_date_within_limits(parsed.year, parsed.month, parsed.day) {
        return Err(TemporalError::range(
            "date time is out of range of ECMAScript representation",
        ));
    }
    Ok(PlainDate::new_unchecked(
        parsed.year,
        parsed.month,
        parsed.day,
        calendar_id,
    ))
}

fn try_parse_calendar_from_iso_string(input: &str) -> Option<Option<&str>> {
    // Try DateTimeZoned, DateTimeUnzoned, Instant, YearMonth, MonthDay, Time in order
    // (mirroring ToTemporalCalendarIdentifier -> ParseTemporalCalendarString).
    let mut cur = Cursor::new(input)?;
    let start = cur.checkpoint();

    // 1. Instant / DateTimeZoned / DateTimeUnzoned
    for (zoned, require_z_or_offset) in [(false, true), (true, false), (false, false)] {
        cur.restore(start);
        if parse_date(&mut cur).is_some() {
            let mut ok = true;
            if matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
                cur.advance();
                if parse_time_spec(&mut cur, true, true).is_none() {
                    ok = false;
                } else {
                    let has_z_or_off = match cur.peek() {
                        Some(b'Z' | b'z') if zoned || require_z_or_offset => {
                            cur.advance();
                            true
                        }
                        Some(b'Z' | b'z') => {
                            ok = false;
                            false
                        }
                        Some(b'+' | b'-') => {
                            if parse_utc_offset(&mut cur, true).is_none() {
                                ok = false;
                            }
                            true
                        }
                        _ => false,
                    };
                    if require_z_or_offset && !has_z_or_off {
                        ok = false;
                    }
                }
            } else if require_z_or_offset {
                ok = false;
            }
            if ok
                && let Some(cal) = parse_trailing_tokens(&mut cur, zoned)
                && cur.at_end()
            {
                return Some(cal);
            }
        }
    }

    // 2. YearMonth short form
    cur.restore(start);
    if parse_date_spec_year_month(&mut cur).is_some()
        && let Some(cal) = parse_trailing_tokens(&mut cur, false)
        && cur.at_end()
        && cal.is_none_or(|c| c.eq_ignore_ascii_case("iso8601"))
    {
        return Some(cal);
    }

    // 3. MonthDay short form
    cur.restore(start);
    if parse_date_spec_month_day(&mut cur).is_some()
        && let Some(cal) = parse_trailing_tokens(&mut cur, false)
        && cur.at_end()
        && cal.is_none_or(|c| c.eq_ignore_ascii_case("iso8601"))
    {
        return Some(cal);
    }

    // 4. AnnotatedTime
    cur.restore(start);
    let had_t = matches!(cur.peek(), Some(b'T' | b't'));
    if had_t {
        cur.advance();
    }
    if parse_time_spec(&mut cur, true, true).is_some() {
        let mut ok = true;
        if let Some(b) = cur.peek()
            && (matches!(b, b'Z' | b'z')
                || (matches!(b, b'+' | b'-') && parse_utc_offset(&mut cur, true).is_none()))
        {
            ok = false;
        }
        let prefix_end = cur.pos;
        if ok
            && let Some(cal) = parse_trailing_tokens(&mut cur, false)
            && cur.at_end()
        {
            // Check AnnotatedTime ambiguity when leading T was absent.
            let ambiguous = if !had_t {
                let prefix = &input[..prefix_end];
                let md = Cursor::new(prefix)
                    .is_some_and(|mut c| parse_date_spec_month_day(&mut c).is_some() && c.at_end());
                let ym = Cursor::new(prefix).is_some_and(|mut c| {
                    parse_date_spec_year_month(&mut c).is_some() && c.at_end()
                });
                md || ym
            } else {
                false
            };
            if !ambiguous {
                return Some(cal);
            }
        }
    }

    None
}

/// `ToTemporalCalendarIdentifier` for string inputs.
pub(crate) fn parse_calendar_identifier(input: &str) -> Result<CalendarId, TemporalError> {
    if let Some(id) = CalendarId::from_builtin_str(input) {
        return Ok(id);
    }
    if let Some(cal_opt) = try_parse_calendar_from_iso_string(input) {
        return match cal_opt {
            None => Ok(CalendarId::Iso8601),
            Some(cal) => CalendarId::from_builtin_str(cal).ok_or_else(|| {
                TemporalError::range(format!("'{cal}' is not a valid calendar identifier"))
            }),
        };
    }
    Err(TemporalError::range(format!(
        "'{input}' is not a valid calendar identifier"
    )))
}

/// `ParseISODateTime(string, « TemporalInstantString »)` + `ExactTime::fromISOPartsAndOffset`.
pub(crate) fn parse_instant_string(input: &str) -> Result<ExactTime, TemporalError> {
    let invalid =
        || TemporalError::range(format!("'{input}' is not a valid Temporal.Instant string"));
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let date = parse_date(&mut cur).ok_or_else(invalid)?;
    if !matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
        return Err(invalid());
    }
    cur.advance();
    let time = parse_time_spec(&mut cur, true, true).ok_or_else(invalid)?;
    let offset_ns: i64 = match cur.peek().ok_or_else(invalid)? {
        b'Z' | b'z' => {
            cur.advance();
            0
        }
        b'+' | b'-' => parse_utc_offset(&mut cur, true).ok_or_else(invalid)?.0,
        _ => return Err(invalid()),
    };
    parse_trailing_tokens(&mut cur, false).ok_or_else(invalid)?;
    if !cur.at_end() {
        return Err(invalid());
    }

    // Reject years far outside Temporal bounds before epoch-day math.
    if !date.in_year_limits {
        return Err(invalid());
    }
    let date_days =
        calendar::date_to_days_from_1970(date.year, i32::from(date.month) - 1, i32::from(date.day))
            as i128;
    let utc_ns = date_days * NS_PER_DAY
        + i128::from(time.hour) * NS_PER_HOUR
        + i128::from(time.minute) * NS_PER_MINUTE
        + i128::from(time.second) * NS_PER_SECOND
        + i128::from(time.millisecond) * NS_PER_MILLISECOND
        + i128::from(time.microsecond) * NS_PER_MICROSECOND
        + i128::from(time.nanosecond)
        - i128::from(offset_ns);
    let exact = ExactTime(utc_ns);
    if !exact.is_valid() {
        return Err(invalid());
    }
    Ok(exact)
}

fn is_utc_iana_alias(name: &str) -> bool {
    const UTC_ALIASES: &[&str] = &[
        "UTC",
        "Etc/UTC",
        "Etc/UCT",
        "Etc/GMT",
        "Etc/GMT0",
        "Etc/GMT+0",
        "Etc/GMT-0",
        "Etc/Greenwich",
        "Etc/Universal",
        "Etc/Zulu",
        "GMT",
        "GMT+0",
        "GMT-0",
        "GMT0",
        "Greenwich",
        "UCT",
        "Universal",
        "Zulu",
    ];
    UTC_ALIASES
        .iter()
        .any(|&alias| name.eq_ignore_ascii_case(alias))
}

/// `ToTemporalTimeZoneIdentifier` for string inputs: resolves UTC aliases and
/// fixed UTC offsets (`±HH:MM` / `±HHMM` / `±HH`) without duplicating ICU zone data.
pub(crate) fn parse_time_zone_offset_or_utc(input: &str) -> Result<i64, TemporalError> {
    let invalid = || TemporalError::range(format!("'{input}' is not a valid time zone identifier"));
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let start = cur.checkpoint();

    // 1. Direct TimeZoneIdentifier: IANA name or UTCOffset[~SubMinutePrecision].
    if parse_time_zone_iana_name(&mut cur) && cur.at_end() {
        return if is_utc_iana_alias(input) {
            Ok(0)
        } else {
            Err(invalid())
        };
    }
    cur.restore(start);
    if let Some((off_ns, _)) = parse_utc_offset(&mut cur, false)
        && cur.at_end()
    {
        return Ok(off_ns);
    }

    // 2. ParseISODateTime across Instant / DateTimeZoned / YearMonth / MonthDay / Time / DateTimeUnzoned.
    let resolve_tz = |tz: Option<ParsedTzAnnotation<'_>>,
                      has_z: bool,
                      offset: Option<(i64, bool)>|
     -> Option<Result<i64, TemporalError>> {
        if let Some(ann) = tz {
            return Some(match ann {
                ParsedTzAnnotation::OffsetNs(ns) => Ok(ns),
                ParsedTzAnnotation::Name(name) => {
                    if is_utc_iana_alias(name) {
                        Ok(0)
                    } else {
                        Err(invalid())
                    }
                }
            });
        }
        if has_z {
            return Some(Ok(0));
        }
        if let Some((off_ns, sub_min)) = offset {
            return Some(if sub_min { Err(invalid()) } else { Ok(off_ns) });
        }
        None
    };

    for (zoned, require_z_or_offset) in [(false, true), (true, false), (false, false)] {
        cur.restore(start);
        if parse_date(&mut cur).is_some() {
            let mut ok = true;
            let mut has_z = false;
            let mut offset = None;
            if matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
                cur.advance();
                if parse_time_spec(&mut cur, true, true).is_none() {
                    ok = false;
                } else {
                    match cur.peek() {
                        Some(b'Z' | b'z') if zoned || require_z_or_offset => {
                            cur.advance();
                            has_z = true;
                        }
                        Some(b'Z' | b'z') => ok = false,
                        Some(b'+' | b'-') => {
                            if let Some(off) = parse_utc_offset(&mut cur, true) {
                                offset = Some(off);
                            } else {
                                ok = false;
                            }
                        }
                        _ => {
                            if require_z_or_offset {
                                ok = false;
                            }
                        }
                    }
                }
            } else if require_z_or_offset {
                ok = false;
            }
            if ok
                && let Some((tz, _)) = parse_trailing_tokens_with_tz(&mut cur, zoned)
                && cur.at_end()
            {
                return resolve_tz(tz, has_z, offset).unwrap_or_else(|| Err(invalid()));
            }
        }
    }

    // Short YearMonth / MonthDay / AnnotatedTime.
    cur.restore(start);
    if parse_date_spec_year_month(&mut cur).is_some()
        && let Some((tz, cal)) = parse_trailing_tokens_with_tz(&mut cur, false)
        && cur.at_end()
        && cal.is_none_or(|c| c.eq_ignore_ascii_case("iso8601"))
    {
        return resolve_tz(tz, false, None).unwrap_or_else(|| Err(invalid()));
    }
    cur.restore(start);
    if parse_date_spec_month_day(&mut cur).is_some()
        && let Some((tz, cal)) = parse_trailing_tokens_with_tz(&mut cur, false)
        && cur.at_end()
        && cal.is_none_or(|c| c.eq_ignore_ascii_case("iso8601"))
    {
        return resolve_tz(tz, false, None).unwrap_or_else(|| Err(invalid()));
    }
    cur.restore(start);
    let had_t = matches!(cur.peek(), Some(b'T' | b't'));
    if had_t {
        cur.advance();
    }
    if parse_time_spec(&mut cur, true, true).is_some() {
        let mut ok = true;
        let mut offset = None;
        if let Some(b) = cur.peek() {
            if matches!(b, b'Z' | b'z') {
                ok = false;
            } else if matches!(b, b'+' | b'-') {
                if let Some(off) = parse_utc_offset(&mut cur, true) {
                    offset = Some(off);
                } else {
                    ok = false;
                }
            }
        }
        let prefix_end = cur.pos;
        if ok
            && let Some((tz, _)) = parse_trailing_tokens_with_tz(&mut cur, false)
            && cur.at_end()
        {
            let ambiguous = if !had_t {
                let prefix = &input[..prefix_end];
                let md = Cursor::new(prefix)
                    .is_some_and(|mut c| parse_date_spec_month_day(&mut c).is_some() && c.at_end());
                let ym = Cursor::new(prefix).is_some_and(|mut c| {
                    parse_date_spec_year_month(&mut c).is_some() && c.at_end()
                });
                md || ym
            } else {
                false
            };
            if !ambiguous {
                return resolve_tz(tz, false, offset).unwrap_or_else(|| Err(invalid()));
            }
        }
    }

    Err(invalid())
}

/// Parses an ISO UTC offset string (`±HH[:MM[:SS[.fffffffff]]]`) for `offset` fields.
pub(crate) fn parse_offset_string(input: &str) -> Result<(i64, bool), TemporalError> {
    let invalid = || TemporalError::range(format!("'{input}' is not a valid UTC offset string"));
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let res = parse_utc_offset(&mut cur, true).ok_or_else(invalid)?;
    if !cur.at_end() {
        return Err(invalid());
    }
    Ok(res)
}

/// Parses `relativeTo` string (`TemporalDateTimeString[+Zoned]` or `TemporalDateTimeString[~Zoned]`).
pub(crate) fn parse_relative_to_string(input: &str) -> Result<RelativeTo, TemporalError> {
    let invalid = || {
        TemporalError::range(format!(
            "'{input}' is not a valid date or ZonedDateTime string"
        ))
    };
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let start = cur.checkpoint();

    for zoned in [true, false] {
        cur.restore(start);
        let Some(date) = parse_date(&mut cur) else {
            continue;
        };
        let mut ok = true;
        let mut time: Option<PlainTime> = None;
        let mut has_z = false;
        let mut offset: Option<(i64, bool)> = None;

        if matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
            cur.advance();
            let Some(t) = parse_time_spec(&mut cur, true, true) else {
                continue;
            };
            time = Some(PlainTime::new_unchecked(
                t.hour,
                t.minute,
                t.second,
                t.millisecond,
                t.microsecond,
                t.nanosecond,
            ));
            match cur.peek() {
                Some(b'Z' | b'z') => {
                    if zoned {
                        cur.advance();
                        has_z = true;
                    } else {
                        ok = false;
                    }
                }
                Some(b'+' | b'-') => {
                    if let Some(off) = parse_utc_offset(&mut cur, true) {
                        offset = Some(off);
                    } else {
                        ok = false;
                    }
                }
                _ => {}
            }
        }
        if !ok {
            continue;
        }
        let Some((tz_ann, cal_opt)) = parse_trailing_tokens_with_tz(&mut cur, zoned) else {
            continue;
        };
        if !cur.at_end() {
            continue;
        }

        // Validate calendar identifier.
        let calendar = match cal_opt {
            None => CalendarId::Iso8601,
            Some(c) => CalendarId::from_builtin_str(c).ok_or_else(|| {
                TemporalError::range(format!("'{c}' is not a valid calendar identifier"))
            })?,
        };

        if zoned {
            let tz_offset_ns = match tz_ann {
                Some(ParsedTzAnnotation::OffsetNs(ns)) => ns,
                Some(ParsedTzAnnotation::Name(name)) => {
                    if is_utc_iana_alias(name) {
                        0
                    } else {
                        return Err(TemporalError::range(format!(
                            "'{input}' contains an invalid time zone identifier"
                        )));
                    }
                }
                None => return Err(invalid()),
            };

            if !date.in_year_limits {
                return Err(TemporalError::range(format!(
                    "'{input}' is outside the representable range for a relativeTo parameter"
                )));
            }
            let plain_date = PlainDate::new_unchecked(date.year, date.month, date.day, calendar);
            let plain_time = time.unwrap_or(PlainTime::MIDNIGHT);
            if time.is_some() {
                PlainDateTime::from_date_time(plain_date, plain_time)?;
            } else if !is_iso_date_within_limits(date.year, date.month, date.day) {
                return Err(TemporalError::range(format!(
                    "'{input}' is outside the representable range for a relativeTo parameter"
                )));
            }
            let wall_ns = get_utc_epoch_nanoseconds(plain_date, plain_time);

            let exact = if has_z {
                ExactTime::from_epoch_nanoseconds(wall_ns)?
            } else if let Some((off_ns, has_sub_min)) = offset {
                let epoch_days = calendar::date_to_days_from_1970(
                    date.year,
                    i32::from(date.month) - 1,
                    i32::from(date.day),
                ) as i64;
                if epoch_days.abs() > 100_000_000 {
                    return Err(TemporalError::range(format!(
                        "'{input}' is outside the representable range for a relativeTo parameter"
                    )));
                }
                let matches = if has_sub_min {
                    off_ns == tz_offset_ns
                } else {
                    let ns_per_min = NS_PER_MINUTE as i64;
                    let rounded_tz = if tz_offset_ns < 0 {
                        -(((tz_offset_ns.unsigned_abs() + (ns_per_min as u64) / 2)
                            / (ns_per_min as u64)) as i64)
                            * ns_per_min
                    } else {
                        (((tz_offset_ns.unsigned_abs() + (ns_per_min as u64) / 2)
                            / (ns_per_min as u64)) as i64)
                            * ns_per_min
                    };
                    off_ns == rounded_tz
                };
                if !matches {
                    return Err(TemporalError::range(
                        "offset does not match time zone for relativeTo",
                    ));
                }
                ExactTime::from_epoch_nanoseconds(wall_ns - i128::from(off_ns))?
            } else {
                ExactTime::from_epoch_nanoseconds(wall_ns - i128::from(tz_offset_ns))?
            };

            return Ok(RelativeTo::ZonedFixed {
                exact,
                offset_ns: tz_offset_ns,
                calendar,
            });
        }

        // Unzoned path -> PlainDate relativeTo.
        if !date.in_year_limits || !is_iso_date_within_limits(date.year, date.month, date.day) {
            return Err(TemporalError::range(format!(
                "'{input}' is outside the representable range for a relativeTo parameter"
            )));
        }
        return Ok(RelativeTo::Plain(PlainDate::new_unchecked(
            date.year, date.month, date.day, calendar,
        )));
    }

    Err(invalid())
}

/// `ParseISODateTime(string, « TemporalTimeString »)`.
pub(crate) fn parse_plain_time_string(input: &str) -> Result<PlainTime, TemporalError> {
    let invalid = || TemporalError::range("invalid time string");
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let start = cur.checkpoint();

    // 1. AnnotatedTime: [T|t] TimeSpec [UTCOffset] [Annotations] (no Z).
    let had_t = matches!(cur.peek(), Some(b'T' | b't'));
    if had_t {
        cur.advance();
    }
    if let Some(t) = parse_time_spec(&mut cur, true, true) {
        let ok = match cur.peek() {
            Some(b'Z' | b'z') => false,
            Some(b'+' | b'-') => parse_utc_offset(&mut cur, true).is_some(),
            _ => true,
        };
        let prefix_end = cur.pos;
        if ok && parse_trailing_tokens(&mut cur, false).is_some() && cur.at_end() {
            // Without a leading T/t, reject strings also matching DateSpecMonthDay or DateSpecYearMonth.
            let ambiguous = if !had_t {
                let prefix = &input[..prefix_end];
                let md = Cursor::new(prefix)
                    .is_some_and(|mut c| parse_date_spec_month_day(&mut c).is_some() && c.at_end());
                let ym = Cursor::new(prefix).is_some_and(|mut c| {
                    parse_date_spec_year_month(&mut c).is_some() && c.at_end()
                });
                md || ym
            } else {
                false
            };
            if !ambiguous {
                return Ok(PlainTime::new_unchecked(
                    t.hour,
                    t.minute,
                    t.second,
                    t.millisecond,
                    t.microsecond,
                    t.nanosecond,
                ));
            }
        }
    }

    // 2. DateTime: DateSpec (T|t|' ') TimeSpec [UTCOffset] [Annotations] (no Z).
    cur.restore(start);
    if parse_date(&mut cur).is_some() && matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
        cur.advance();
        if let Some(t) = parse_time_spec(&mut cur, true, true) {
            let ok = match cur.peek() {
                Some(b'Z' | b'z') => false,
                Some(b'+' | b'-') => parse_utc_offset(&mut cur, true).is_some(),
                _ => true,
            };
            if ok && parse_trailing_tokens(&mut cur, false).is_some() && cur.at_end() {
                return Ok(PlainTime::new_unchecked(
                    t.hour,
                    t.minute,
                    t.second,
                    t.millisecond,
                    t.microsecond,
                    t.nanosecond,
                ));
            }
        }
    }

    Err(invalid())
}

/// `ParseISODateTime(string, « TemporalDateTimeString[~Zoned] »)` for `Temporal.PlainDateTime`.
pub(crate) fn parse_plain_date_time_string(input: &str) -> Result<PlainDateTime, TemporalError> {
    let invalid = || TemporalError::range("invalid date time string");
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let date = parse_date(&mut cur).ok_or_else(invalid)?;
    let mut time = PlainTime::MIDNIGHT;
    if matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
        cur.advance();
        let t = parse_time_spec(&mut cur, true, true).ok_or_else(invalid)?;
        time = PlainTime::new_unchecked(
            t.hour,
            t.minute,
            t.second,
            t.millisecond,
            t.microsecond,
            t.nanosecond,
        );
        match cur.peek() {
            Some(b'Z' | b'z') => return Err(invalid()),
            Some(b'+' | b'-') if parse_utc_offset(&mut cur, true).is_none() => {
                return Err(invalid());
            }
            _ => {}
        }
    }
    let cal_opt = parse_trailing_tokens(&mut cur, false).ok_or_else(invalid)?;
    if !cur.at_end() {
        return Err(invalid());
    }
    let calendar = match cal_opt {
        None => CalendarId::Iso8601,
        Some(c) => CalendarId::from_builtin_str(c).ok_or_else(|| {
            TemporalError::range(format!("'{c}' is not a valid calendar identifier"))
        })?,
    };
    if !date.in_year_limits {
        return Err(TemporalError::range(
            "date time is out of range of ECMAScript representation",
        ));
    }
    let plain_date = PlainDate::new_unchecked(date.year, date.month, date.day, calendar);
    PlainDateTime::from_date_time(plain_date, time)
}

/// `ParseTimeZoneIdentifier` for `new Temporal.ZonedDateTime(epochNs, timeZone)`:
/// accepts ONLY a direct IANA time zone name or minute-precision UTC offset (`±HH[:MM]`).
pub(crate) fn parse_time_zone_identifier_direct(input: &str) -> Result<TimeZoneId, TemporalError> {
    let invalid = || TemporalError::range(format!("'{input}' is not a valid time zone identifier"));
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let start = cur.checkpoint();
    if parse_time_zone_iana_name(&mut cur) && cur.at_end() {
        return TimeZoneId::from_named(input).ok_or_else(invalid);
    }
    cur.restore(start);
    if let Some((off_ns, _)) = parse_utc_offset(&mut cur, false)
        && cur.at_end()
    {
        return Ok(TimeZoneId::from_offset_ns(off_ns));
    }
    Err(invalid())
}

/// `ToTemporalTimeZoneIdentifier` for string inputs: resolves any IANA name in
/// `crate::intl::services::named_zone`, fixed minute-precision UTC offsets (`±HH[:MM]`),
/// or ISO 8601 date/time strings carrying a time zone annotation / `Z` / minute-precision offset.
pub(crate) fn parse_time_zone_identifier(input: &str) -> Result<TimeZoneId, TemporalError> {
    let invalid = || TemporalError::range(format!("'{input}' is not a valid time zone identifier"));
    if let Ok(tz) = parse_time_zone_identifier_direct(input) {
        return Ok(tz);
    }
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let start = cur.checkpoint();

    let resolve_tz = |tz: Option<ParsedTzAnnotation<'_>>,
                      has_z: bool,
                      offset: Option<(i64, bool)>|
     -> Option<Result<TimeZoneId, TemporalError>> {
        if let Some(ann) = tz {
            return Some(match ann {
                ParsedTzAnnotation::OffsetNs(ns) => Ok(TimeZoneId::from_offset_ns(ns)),
                ParsedTzAnnotation::Name(name) => TimeZoneId::from_named(name).ok_or_else(invalid),
            });
        }
        if has_z {
            return Some(TimeZoneId::from_named("UTC").ok_or_else(invalid));
        }
        if let Some((off_ns, sub_min)) = offset {
            return Some(if sub_min {
                Err(invalid())
            } else {
                Ok(TimeZoneId::from_offset_ns(off_ns))
            });
        }
        None
    };

    for (zoned, require_z_or_offset) in [(false, true), (true, false), (false, false)] {
        cur.restore(start);
        if parse_date(&mut cur).is_some() {
            let mut ok = true;
            let mut has_z = false;
            let mut offset = None;
            if matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
                cur.advance();
                if parse_time_spec(&mut cur, true, true).is_none() {
                    ok = false;
                } else {
                    match cur.peek() {
                        Some(b'Z' | b'z') if zoned || require_z_or_offset => {
                            cur.advance();
                            has_z = true;
                        }
                        Some(b'Z' | b'z') => ok = false,
                        Some(b'+' | b'-') => {
                            if let Some(off) = parse_utc_offset(&mut cur, true) {
                                offset = Some(off);
                            } else {
                                ok = false;
                            }
                        }
                        _ => {
                            if require_z_or_offset {
                                ok = false;
                            }
                        }
                    }
                }
            } else if require_z_or_offset {
                ok = false;
            }
            if ok
                && let Some((tz, _)) = parse_trailing_tokens_with_tz(&mut cur, zoned)
                && cur.at_end()
            {
                return resolve_tz(tz, has_z, offset).unwrap_or_else(|| Err(invalid()));
            }
        }
    }

    // Short YearMonth / MonthDay / AnnotatedTime.
    cur.restore(start);
    if parse_date_spec_year_month(&mut cur).is_some()
        && let Some((tz, cal)) = parse_trailing_tokens_with_tz(&mut cur, false)
        && cur.at_end()
        && cal.is_none_or(|c| c.eq_ignore_ascii_case("iso8601"))
    {
        return resolve_tz(tz, false, None).unwrap_or_else(|| Err(invalid()));
    }
    cur.restore(start);
    if parse_date_spec_month_day(&mut cur).is_some()
        && let Some((tz, cal)) = parse_trailing_tokens_with_tz(&mut cur, false)
        && cur.at_end()
        && cal.is_none_or(|c| c.eq_ignore_ascii_case("iso8601"))
    {
        return resolve_tz(tz, false, None).unwrap_or_else(|| Err(invalid()));
    }
    cur.restore(start);
    let had_t = matches!(cur.peek(), Some(b'T' | b't'));
    if had_t {
        cur.advance();
    }
    if parse_time_spec(&mut cur, true, true).is_some() {
        let mut ok = true;
        let mut offset = None;
        if let Some(b) = cur.peek() {
            if matches!(b, b'Z' | b'z') {
                ok = false;
            } else if matches!(b, b'+' | b'-') {
                if let Some(off) = parse_utc_offset(&mut cur, true) {
                    offset = Some(off);
                } else {
                    ok = false;
                }
            }
        }
        let prefix_end = cur.pos;
        if ok
            && let Some((tz, _)) = parse_trailing_tokens_with_tz(&mut cur, false)
            && cur.at_end()
        {
            let ambiguous = if !had_t {
                let prefix = &input[..prefix_end];
                let md = Cursor::new(prefix)
                    .is_some_and(|mut c| parse_date_spec_month_day(&mut c).is_some() && c.at_end());
                let ym = Cursor::new(prefix).is_some_and(|mut c| {
                    parse_date_spec_year_month(&mut c).is_some() && c.at_end()
                });
                md || ym
            } else {
                false
            };
            if !ambiguous {
                return resolve_tz(tz, false, offset).unwrap_or_else(|| Err(invalid()));
            }
        }
    }

    Err(invalid())
}

/// Parsed `TemporalDateTimeString[+Zoned]` ready for `InterpretISODateTimeOffset`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ParsedZonedDateTime {
    pub(crate) date: PlainDate,
    pub(crate) time: PlainTime,
    pub(crate) start_of_day_mode: StartOfDayMode,
    pub(crate) offset_behaviour: OffsetBehaviour,
    pub(crate) offset_ns: i64,
    pub(crate) match_behaviour: MatchBehaviour,
    pub(crate) time_zone: TimeZoneId,
    pub(crate) calendar: CalendarId,
}

/// `ParseISODateTime(string, « TemporalDateTimeString[+Zoned] »)` for `Temporal.ZonedDateTime.from`.
pub(crate) fn parse_zoned_date_time_string(
    input: &str,
) -> Result<ParsedZonedDateTime, TemporalError> {
    let invalid = || TemporalError::range("invalid zoned date time string");
    let mut cur = Cursor::new(input).ok_or_else(invalid)?;
    let date = parse_date(&mut cur).ok_or_else(invalid)?;

    let mut has_time = false;
    let mut time = PlainTime::MIDNIGHT;
    let mut has_z = false;
    let mut offset: Option<(i64, bool)> = None;

    if matches!(cur.peek(), Some(b'T' | b't' | b' ')) {
        cur.advance();
        let t = parse_time_spec(&mut cur, true, true).ok_or_else(invalid)?;
        has_time = true;
        time = PlainTime::new_unchecked(
            t.hour,
            t.minute,
            t.second,
            t.millisecond,
            t.microsecond,
            t.nanosecond,
        );
        match cur.peek() {
            Some(b'Z' | b'z') => {
                cur.advance();
                has_z = true;
            }
            Some(b'+' | b'-') => {
                offset = Some(parse_utc_offset(&mut cur, true).ok_or_else(invalid)?);
            }
            _ => {}
        }
    }

    let (tz_ann, cal_opt) = parse_trailing_tokens_with_tz(&mut cur, true).ok_or_else(invalid)?;
    if !cur.at_end() {
        return Err(invalid());
    }

    let time_zone = match tz_ann {
        Some(ParsedTzAnnotation::OffsetNs(ns)) => TimeZoneId::from_offset_ns(ns),
        Some(ParsedTzAnnotation::Name(name)) => TimeZoneId::from_named(name).ok_or_else(|| {
            TemporalError::range(format!("'{name}' is not a valid time zone identifier"))
        })?,
        None => return Err(invalid()),
    };

    let calendar = match cal_opt {
        None => CalendarId::Iso8601,
        Some(c) => CalendarId::from_builtin_str(c).ok_or_else(|| {
            TemporalError::range(format!("'{c}' is not a valid calendar identifier"))
        })?,
    };

    if !date.in_year_limits {
        return Err(TemporalError::range(
            "wall-clock date is outside the representable range for Temporal.ZonedDateTime",
        ));
    }
    let plain_date = PlainDate::new_unchecked(date.year, date.month, date.day, calendar);
    if has_time {
        PlainDateTime::from_date_time(plain_date, time)?;
    } else if !is_iso_date_within_limits(date.year, date.month, date.day) {
        return Err(TemporalError::range(
            "wall-clock date is outside the representable range for Temporal.ZonedDateTime",
        ));
    }

    let (offset_behaviour, offset_ns, match_behaviour) = if has_z {
        (OffsetBehaviour::Exact, 0, MatchBehaviour::MatchMinutes)
    } else if let Some((ns, has_sub_min)) = offset {
        let mb = if has_sub_min {
            MatchBehaviour::MatchExactly
        } else {
            MatchBehaviour::MatchMinutes
        };
        (OffsetBehaviour::Option, ns, mb)
    } else {
        (OffsetBehaviour::Wall, 0, MatchBehaviour::MatchMinutes)
    };

    let start_of_day_mode = if has_time {
        StartOfDayMode::ExplicitTime
    } else {
        StartOfDayMode::StartOfDay
    };

    Ok(ParsedZonedDateTime {
        date: plain_date,
        time,
        start_of_day_mode,
        offset_behaviour,
        offset_ns,
        match_behaviour,
        time_zone,
        calendar,
    })
}
