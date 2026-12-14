// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! First script-visible `Intl.DateTimeFormat` slice: Gregorian date fields,
//! numeric and text month/weekday styles, 12- and 24-hour clocks and `UTC`.
//!
//! Rendering is real: epoch milliseconds are converted to Gregorian calendar
//! fields and printed in the resolved locale's field order. Locale data is a
//! bounded `en-US` snapshot, like the NumberFormat slice: an unsupported but
//! well-formed locale falls back to `en-US` through `ResolveLocale`. A calendar
//! other than `gregory`, a numbering system other than `latn`, or a field this
//! slice does not render is reported as unsupported rather than ignored.
//!
//! Both configurations support UTC aliases and fixed offsets. With
//! `system-icu`, named zones and the host zone use the system DateCache.
//!
//! Field boundaries follow WebKit `runtime/IntlDateTimeFormat*.cpp` and
//! ECMA-402 at 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.

use crate::calendar;

/// The only locale with a rendering snapshot in this slice.
pub const SUPPORTED_LOCALES: &[&str] = &["en-US"];
/// Locale used when the requested list matches nothing.
pub const DEFAULT_LOCALE: &str = "en-US";

/// Observable read order after localeMatcher. Keep argument positions in
/// intl_datetime_create in sync with this list.
pub(crate) const OPTION_KEYS: [&str; 19] = [
    "calendar",
    "numberingSystem",
    "hour12",
    "hourCycle",
    "timeZone",
    "weekday",
    "era",
    "year",
    "month",
    "day",
    "dayPeriod",
    "hour",
    "minute",
    "second",
    "fractionalSecondDigits",
    "timeZoneName",
    "formatMatcher",
    "dateStyle",
    "timeStyle",
];

pub(crate) fn validate_option(name: &str, value: &str) -> Result<(), FormatError> {
    let choices = match name {
        "calendar" | "numberingSystem" => {
            if crate::intl::is_unicode_locale_identifier_type(value) {
                return Ok(());
            }
            let label = if name == "calendar" {
                "calendar"
            } else {
                "numbering system"
            };
            return Err(FormatError::Range(format!(
                "{name} is not a well-formed {label} value"
            )));
        }
        "timeZone" => return resolve_time_zone(Some(value)).map(|_| ()),
        "hourCycle" => &["h11", "h12", "h23", "h24"][..],
        "era" | "weekday" | "dayPeriod" => &["narrow", "short", "long"],
        "month" => &["2-digit", "numeric", "narrow", "short", "long"],
        "timeZoneName" => &[
            "short",
            "long",
            "shortOffset",
            "longOffset",
            "shortGeneric",
            "longGeneric",
        ],
        "formatMatcher" => &["basic", "best fit"],
        "dateStyle" | "timeStyle" => &["full", "long", "medium", "short"],
        _ => &["2-digit", "numeric"],
    };
    if choices.contains(&value) {
        return Ok(());
    }
    let last = choices.len() - 1;
    let prefix = if name == "formatMatcher" {
        "either "
    } else {
        ""
    };
    let separator = if last == 1 { " or " } else { ", or " };
    let list = choices[..last]
        .iter()
        .map(|v| format!("{v:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(FormatError::Range(format!(
        "{name} must be {prefix}{list}{separator}{:?}",
        choices[last]
    )))
}

/// A numeric field width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numeric {
    /// `numeric`
    Numeric,
    /// `2-digit`
    TwoDigit,
}

/// A month field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Month {
    /// `numeric`
    Numeric,
    /// `2-digit`
    TwoDigit,
    /// `long`
    Long,
    /// `short`
    Short,
    /// `narrow`
    Narrow,
}

/// A text field style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    /// `long`
    Long,
    /// `short`
    Short,
    /// `narrow`
    Narrow,
}

/// A rejected option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    /// A malformed option value or an invalid time zone.
    Range(String),
    /// A well-formed option this slice does not render.
    Unsupported(&'static str),
}

/// Option values after the compiler frame read them from the options object.
#[derive(Clone, Copy, Debug, Default)]
pub struct Options<'a> {
    /// `calendar`
    pub calendar: Option<&'a str>,
    /// `numberingSystem`
    pub numbering_system: Option<&'a str>,
    /// `timeZone`
    pub time_zone: Option<&'a str>,
    /// `hour12`
    pub hour12: Option<bool>,
    /// `hourCycle`
    pub hour_cycle: Option<&'a str>,
    /// `weekday`
    pub weekday: Option<TextStyle>,
    /// `year`
    pub year: Option<Numeric>,
    /// `month`
    pub month: Option<Month>,
    /// `day`
    pub day: Option<Numeric>,
    /// `hour`
    pub hour: Option<Numeric>,
    /// `minute`
    pub minute: Option<Numeric>,
    /// `second`
    pub second: Option<Numeric>,
    /// Option names this slice does not render. A present entry fails
    /// construction instead of being ignored.
    pub unsupported: &'a [&'static str],
}

/// A resolved formatter. Every field is a concrete value; none is a stub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateTimeFormat {
    /// BCP-47 locale reported by `resolvedOptions`.
    pub locale: String,
    /// Calendar, always `gregory` in this slice.
    pub calendar: &'static str,
    /// Numbering system, always `latn` in this slice.
    pub numbering_system: &'static str,
    /// IANA time zone identifier.
    pub time_zone: String,
    fixed_offset_ms: Option<i32>,
    /// `weekday`
    pub weekday: Option<TextStyle>,
    /// `year`
    pub year: Option<Numeric>,
    /// `month`
    pub month: Option<Month>,
    /// `day`
    pub day: Option<Numeric>,
    /// `hour`
    pub hour: Option<Numeric>,
    /// `minute`
    pub minute: Option<Numeric>,
    /// `second`
    pub second: Option<Numeric>,
    /// Resolved hour cycle when an hour is rendered.
    pub hour_cycle: Option<&'static str>,
}

fn lowercase(value: &str) -> String {
    value.chars().flat_map(char::to_lowercase).collect()
}

impl DateTimeFormat {
    /// Resolves locale and every option. `locales` is already canonical.
    pub fn new(locales: &[String], options: Options) -> Result<Self, FormatError> {
        if let Some(name) = options.unsupported.first() {
            return Err(FormatError::Unsupported(name));
        }
        if let Some(calendar) = options.calendar {
            let calendar = lowercase(calendar);
            if calendar != "gregory" && calendar != "iso8601" {
                return Err(FormatError::Unsupported("Intl.DateTimeFormat calendar"));
            }
        }
        if let Some(system) = options.numbering_system {
            let system = lowercase(system);
            if system != "latn" {
                return Err(FormatError::Unsupported(
                    "Intl.DateTimeFormat numberingSystem",
                ));
            }
        }
        let (time_zone, fixed_offset_ms) = resolve_time_zone(options.time_zone)?;
        let hour_cycle = resolve_hour_cycle(options.hour, options.hour12, options.hour_cycle)?;
        let mut format = Self {
            locale: resolve_locale(locales),
            calendar: "gregory",
            numbering_system: "latn",
            time_zone,
            fixed_offset_ms,
            weekday: options.weekday,
            year: options.year,
            month: options.month,
            day: options.day,
            hour: options.hour,
            minute: options.minute,
            second: options.second,
            hour_cycle,
        };
        // No component requested means the three numeric date fields.
        if format.weekday.is_none()
            && format.year.is_none()
            && format.month.is_none()
            && format.day.is_none()
            && format.hour.is_none()
            && format.minute.is_none()
            && format.second.is_none()
        {
            format.year = Some(Numeric::Numeric);
            format.month = Some(Month::Numeric);
            format.day = Some(Numeric::Numeric);
        }
        // Minute and second are always two-digit when rendered.
        if format.minute.is_some() {
            format.minute = Some(Numeric::TwoDigit);
        }
        if format.second.is_some() {
            format.second = Some(Numeric::TwoDigit);
        }
        Ok(format)
    }

    /// Milliseconds from the UTC epoch added to the resolved zone offset.
    fn local_ms(&self, time: f64) -> f64 {
        time + self
            .fixed_offset_ms
            .map_or_else(|| self.offset_ms(time), i64::from) as f64
    }

    #[cfg(feature = "system-icu")]
    fn offset_ms(&self, time: f64) -> i64 {
        if self.time_zone == "UTC" {
            return 0;
        }
        let Ok(mut cache) = crate::date_zone::DateCache::new(&self.time_zone) else {
            return 0;
        };
        let Ok(ms) = i64::try_from(time.trunc() as i128) else {
            return 0;
        };
        i64::from(
            cache
                .local_time_offset(ms, crate::calendar::TimeType::UtcTime)
                .offset,
        )
    }

    #[cfg(not(feature = "system-icu"))]
    fn offset_ms(&self, _: f64) -> i64 {
        0
    }

    /// `Intl.DateTimeFormat.prototype.format`: the epoch value in milliseconds.
    pub fn format(&self, time: f64) -> String {
        let local = self.local_ms(time);
        let day = (local / 86_400_000.0).floor();
        let within = local - day * 86_400_000.0;
        let (year, month, month_day) = calendar::year_month_day_from_days(day as i32);
        let weekday = (day as i64 + 4).rem_euclid(7) as usize;
        let hour = (within / 3_600_000.0).floor() as u32;
        let minute = ((within % 3_600_000.0) / 60_000.0).floor() as u32;
        let second = ((within % 60_000.0) / 1_000.0).floor() as u32;
        self.render(Civil {
            year,
            month: month as usize,
            day: month_day as u32,
            weekday,
            hour,
            minute,
            second,
        })
    }

    fn render(&self, civil: Civil) -> String {
        let Civil {
            year,
            month,
            day,
            weekday,
            hour,
            minute,
            second,
        } = civil;
        let mut out = String::new();
        if let Some(style) = self.weekday {
            out.push_str(weekday_name(style, weekday));
            out.push_str(", ");
        }
        if let Some(style) = self.month {
            match style {
                Month::Numeric | Month::TwoDigit => {
                    let month_text = if style == Month::TwoDigit {
                        format!("{:02}", month + 1)
                    } else {
                        (month + 1).to_string()
                    };
                    let day_text = match self.day {
                        Some(Numeric::TwoDigit) => format!("{day:02}"),
                        _ => day.to_string(),
                    };
                    out.push_str(&month_text);
                    out.push('/');
                    out.push_str(&day_text);
                    if let Some(year_style) = self.year {
                        out.push('/');
                        push_year(&mut out, year_style, year);
                    }
                }
                Month::Long | Month::Short | Month::Narrow => {
                    out.push_str(month_name(style, month));
                    out.push(' ');
                    match self.day {
                        Some(Numeric::TwoDigit) => out.push_str(&format!("{day:02}")),
                        _ => out.push_str(&day.to_string()),
                    }
                    if let Some(year_style) = self.year {
                        out.push_str(", ");
                        push_year(&mut out, year_style, year);
                    }
                }
            }
        } else if let Some(year_style) = self.year {
            push_year(&mut out, year_style, year);
        }
        if let Some(hour_style) = self.hour {
            if !out.is_empty() {
                // The pinned en-US data joins a long month with " at " and
                // every shorter date form with a comma.
                let joiner = if self.month == Some(Month::Long) {
                    " at "
                } else {
                    ", "
                };
                out.push_str(joiner);
            }
            push_time(&mut out, self, hour_style, hour, minute, second);
        }
        out
    }

    /// `resolvedOptions` fields in the order the native constructor reports.
    pub fn resolved(&self) -> Vec<(&'static str, ResolvedValue)> {
        let mut fields = vec![
            ("locale", ResolvedValue::Text(self.locale.clone())),
            ("calendar", ResolvedValue::Text(self.calendar.into())),
            (
                "numberingSystem",
                ResolvedValue::Text(self.numbering_system.into()),
            ),
            ("timeZone", ResolvedValue::Text(self.time_zone.clone())),
        ];
        let text = |value: &str| ResolvedValue::Text(value.into());
        if let Some(style) = self.weekday {
            fields.push((
                "weekday",
                text(match style {
                    TextStyle::Long => "long",
                    TextStyle::Short => "short",
                    TextStyle::Narrow => "narrow",
                }),
            ));
        }
        if let Some(style) = self.year {
            fields.push(("year", text(numeric_name(style))));
        }
        if let Some(style) = self.month {
            fields.push((
                "month",
                text(match style {
                    Month::Numeric => "numeric",
                    Month::TwoDigit => "2-digit",
                    Month::Long => "long",
                    Month::Short => "short",
                    Month::Narrow => "narrow",
                }),
            ));
        }
        if let Some(style) = self.day {
            fields.push(("day", text(numeric_name(style))));
        }
        if let Some(cycle) = self.hour_cycle {
            fields.push(("hourCycle", text(cycle)));
            fields.push((
                "hour12",
                ResolvedValue::Bool(matches!(cycle, "h11" | "h12")),
            ));
        }
        if let Some(style) = self.hour {
            fields.push(("hour", text(numeric_name(style))));
        }
        if self.minute.is_some() {
            fields.push(("minute", text("2-digit")));
        }
        if self.second.is_some() {
            fields.push(("second", text("2-digit")));
        }
        fields
    }
}

/// Local civil fields for one instant.
struct Civil {
    year: i32,
    month: usize,
    day: u32,
    weekday: usize,
    hour: u32,
    minute: u32,
    second: u32,
}

/// A `resolvedOptions` value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedValue {
    /// A string field.
    Text(String),
    /// A boolean field.
    Bool(bool),
}

fn numeric_name(style: Numeric) -> &'static str {
    match style {
        Numeric::Numeric => "numeric",
        Numeric::TwoDigit => "2-digit",
    }
}

fn resolve_locale(locales: &[String]) -> String {
    struct NoData;
    impl crate::intl::LocaleData for NoData {
        fn supported_values(&mut self, _: &str, _: &str) -> Vec<String> {
            Vec::new()
        }
    }
    let available = SUPPORTED_LOCALES
        .iter()
        .map(|locale| (*locale).to_owned())
        .collect::<Vec<_>>();
    let resolved = crate::intl::resolve_locale(
        &available,
        locales,
        DEFAULT_LOCALE,
        crate::intl::LocaleMatcher::Lookup,
        &crate::intl::ResolveLocaleOptions::new(),
        &[],
        &mut NoData,
    );
    resolved.data_locale
}

fn resolve_hour_cycle(
    hour: Option<Numeric>,
    hour12: Option<bool>,
    hour_cycle: Option<&str>,
) -> Result<Option<&'static str>, FormatError> {
    let cycle = match hour_cycle {
        None => None,
        Some("h11") => Some("h11"),
        Some("h12") => Some("h12"),
        Some("h23") => Some("h23"),
        Some("h24") => Some("h24"),
        Some(_) => {
            return Err(FormatError::Range(
                "hourCycle must be \"h11\", \"h12\", \"h23\", or \"h24\"".into(),
            ));
        }
    };
    if hour.is_none() {
        return Ok(cycle);
    }
    // The pinned en-US data resolves every explicit hour12 to h12/h23, even
    // when an explicit hourCycle was present.
    Ok(Some(match hour12 {
        Some(true) => "h12",
        Some(false) => "h23",
        None => cycle.unwrap_or("h12"),
    }))
}

// ECMA-402 accepts signed HH, HHMM and HH:MM offsets. A sign on zero
// is canonicalized to '+'. Named Etc/GMT zones use the opposite sign.
fn offset_minutes(zone: &str) -> Option<i32> {
    let (sign, rest) = zone.as_bytes().split_first()?;
    if !matches!(sign, b'+' | b'-') {
        return None;
    }
    let digit = |c: u8| c.is_ascii_digit().then(|| i32::from(c - b'0'));
    let (h, m) = match *rest {
        [a, b] => (digit(a)? * 10 + digit(b)?, 0),
        [a, b, c, d] | [a, b, b':', c, d] => {
            (digit(a)? * 10 + digit(b)?, digit(c)? * 10 + digit(d)?)
        }
        _ => return None,
    };
    (h < 24 && m < 60).then_some((h * 60 + m) * if *sign == b'-' { -1 } else { 1 })
}

pub(crate) fn resolve_time_zone(zone: Option<&str>) -> Result<(String, Option<i32>), FormatError> {
    let Some(zone) = zone else {
        return Ok((host_time_zone(), None));
    };
    if let Some(minutes) = offset_minutes(zone) {
        let sign = if minutes < 0 { '-' } else { '+' };
        let id = format!("{sign}{:02}:{:02}", minutes.abs() / 60, minutes.abs() % 60);
        return Ok((id, Some(minutes * 60_000)));
    }
    let invalid = || FormatError::Range(format!("invalid time zone: {zone}"));
    let named = crate::intl::services::named_zone(zone).ok_or_else(invalid)?;
    let zone = named.identifier;
    if named.primary == "UTC" {
        return Ok((zone.to_owned(), Some(0)));
    }
    if zone
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Etc/GMT"))
    {
        let suffix = &zone[7..];
        let (sign, hours) = match suffix.as_bytes() {
            [sign @ (b'+' | b'-'), rest @ ..] => (*sign, rest),
            _ => return Err(invalid()),
        };
        if hours.is_empty()
            || hours.len() > 2
            || hours.len() == 2 && hours[0] == b'0'
            || !hours.iter().all(u8::is_ascii_digit)
        {
            return Err(invalid());
        }
        let n: i32 = suffix[1..].parse().map_err(|_| invalid())?;
        let offset = if sign == b'+' { -n } else { n };
        if !(-12..=14).contains(&offset) {
            return Err(invalid());
        }
        return Ok((format!("Etc/GMT{suffix}"), Some(offset * 3_600_000)));
    }
    #[cfg(feature = "system-icu")]
    if crate::date_zone::DateCache::new(zone).is_ok() {
        return Ok((zone.to_owned(), None));
    }
    Err(invalid())
}

fn host_time_zone() -> String {
    #[cfg(feature = "system-icu")]
    {
        if let Ok(cache) = crate::date_zone::DateCache::host() {
            let id = cache.time_zone_id();
            if let Some(zone) = crate::intl::services::named_zone(id) {
                return zone.primary.to_owned();
            }
        }
    }
    "UTC".into()
}

const WEEKDAYS_LONG: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const WEEKDAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS_LONG: [&str; 12] = [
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
const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn weekday_name(style: TextStyle, weekday: usize) -> &'static str {
    match style {
        TextStyle::Long => WEEKDAYS_LONG[weekday],
        TextStyle::Short => WEEKDAYS_SHORT[weekday],
        TextStyle::Narrow => &WEEKDAYS_LONG[weekday][..1],
    }
}

fn month_name(style: Month, month: usize) -> &'static str {
    match style {
        Month::Long => MONTHS_LONG[month],
        Month::Short | Month::Narrow => MONTHS_SHORT[month],
        Month::Numeric | Month::TwoDigit => unreachable!("numeric month has its own path"),
    }
}

fn push_year(out: &mut String, style: Numeric, year: i32) {
    match style {
        Numeric::TwoDigit => out.push_str(&format!("{:02}", year.rem_euclid(100))),
        Numeric::Numeric => out.push_str(&year.to_string()),
    }
}

fn push_time(
    out: &mut String,
    format: &DateTimeFormat,
    hour_style: Numeric,
    hour: u32,
    minute: u32,
    second: u32,
) {
    let cycle = format.hour_cycle.unwrap_or("h12");
    let (shown, period) = match cycle {
        "h11" => (hour % 12, Some(if hour < 12 { "AM" } else { "PM" })),
        "h12" => {
            let shown = hour % 12;
            (
                if shown == 0 { 12 } else { shown },
                Some(if hour < 12 { "AM" } else { "PM" }),
            )
        }
        "h24" => (if hour == 0 { 24 } else { hour }, None),
        _ => (hour, None),
    };
    // 24-hour cycles are zero-padded even when the hour field is "numeric".
    if hour_style == Numeric::TwoDigit || matches!(cycle, "h23" | "h24") {
        out.push_str(&format!("{shown:02}"));
    } else {
        out.push_str(&shown.to_string());
    }
    if format.minute.is_some() || format.second.is_some() {
        out.push(':');
        out.push_str(&format!("{minute:02}"));
    }
    if format.second.is_some() {
        out.push(':');
        out.push_str(&format!("{second:02}"));
    }
    if let Some(period) = period {
        out.push(' ');
        out.push_str(period);
    }
}
