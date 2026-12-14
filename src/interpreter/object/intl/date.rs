// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Script-visible `Intl.DateTimeFormat`: constructor, `format` getter/bound
//! function and `resolvedOptions`. The resolved formatter lives in the realm's
//! branded slot table, like Date's time value and NumberFormat's data, and is
//! pruned with the heap.
//!
//! The constructor frame has already read and converted the option values in
//! the caller's stack frames; this module validates them, creates the object,
//! and renders epoch milliseconds through
//! [`crate::intl_date_time_format::DateTimeFormat`].

use super::*;
use crate::intl_date_time_format::{
    DateTimeFormat, FormatError, Month, Numeric, Options, TextStyle,
};

pub(super) struct Formatter {
    pub(super) core: DateTimeFormat,
    pub(super) bound: Value,
}

fn undefined(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined)
}

fn text(value: &R) -> Result<Option<String>, Error> {
    if undefined(value) {
        return Ok(None);
    }
    let units = value.try_string_units(HOST_STRING_LIMIT)?;
    Ok(Some(String::from_utf16_lossy(&units)))
}

fn list(array: &R) -> Result<Vec<String>, Error> {
    let array = array.object()?;
    (0..array.array_length()?)
        .map(|index| array.array_get(index)?.try_display(HOST_STRING_LIMIT))
        .collect()
}

fn numeric(value: Option<String>, name: &str) -> Result<Option<Numeric>, String> {
    match value.as_deref() {
        None => Ok(None),
        Some("numeric") => Ok(Some(Numeric::Numeric)),
        Some("2-digit") => Ok(Some(Numeric::TwoDigit)),
        Some(other) => Err(format!(
            "{name} must be \"numeric\" or \"2-digit\", got {other:?}"
        )),
    }
}

fn text_style(value: Option<String>, name: &str) -> Result<Option<TextStyle>, String> {
    match value.as_deref() {
        None => Ok(None),
        Some("long") => Ok(Some(TextStyle::Long)),
        Some("short") => Ok(Some(TextStyle::Short)),
        Some("narrow") => Ok(Some(TextStyle::Narrow)),
        Some(other) => Err(format!(
            "{name} must be \"long\", \"short\" or \"narrow\", got {other:?}"
        )),
    }
}

fn month(value: Option<String>) -> Result<Option<Month>, String> {
    match value.as_deref() {
        None => Ok(None),
        Some("numeric") => Ok(Some(Month::Numeric)),
        Some("2-digit") => Ok(Some(Month::TwoDigit)),
        Some("long") => Ok(Some(Month::Long)),
        Some("short") => Ok(Some(Month::Short)),
        Some("narrow") => Ok(Some(Month::Narrow)),
        Some(other) => Err(format!(
            "month is not a valid DateTimeFormat option value: {other:?}"
        )),
    }
}

impl<'a> Runtime<'a> {
    fn datetime_error(&self, error: FormatError, site: Site<'_>) -> Error {
        match error {
            FormatError::Range(message) => self.throw_range_error(&message, site),
            FormatError::Unsupported(opcode) => Error::Unsupported {
                offset: site.offset,
                opcode,
            },
        }
    }

    /// `new Intl.DateTimeFormat(locales, options)` and a call without `new`.
    /// `args` is target, prototype, locale list, then each option in the
    /// constructor's read order.
    pub(crate) fn intl_datetime_create(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let realm = self.realm();
        let roots = realm.prototypes()?;
        let parent = match &args[1] {
            R::Object(o) if o.is_proxy() => return Err(proxy::unsupported()),
            R::Object(o) => o.identity(),
            _ if undefined(&args[0]) => roots.date_time_format,
            _ => realm.constructor_roots(&args[0])?.date_time_format,
        };
        let option = |index: usize| text(&argument(args, index));
        let calendar = option(3)?;
        let numbering_system = option(4)?;
        let hour_cycle = option(6)?;
        let time_zone = option(7)?;
        let weekday = option(8)?;
        let year = option(10)?;
        let month_option = option(11)?;
        let day = option(12)?;
        let hour = option(14)?;
        let minute = option(15)?;
        let second = option(16)?;
        if (!undefined(&args[20]) || !undefined(&args[21]))
            && args[8..=18].iter().any(|v| !undefined(v))
        {
            return Err(self.throw_type_error(
                "dateStyle and timeStyle may not be used with other DateTimeFormat options",
                site,
            ));
        }
        let zone_name = option(18)?;
        let date_style = option(20)?;
        let time_style = option(21)?;
        let options = Options {
            era: text_style(option(9)?, "era").map_err(|msg| self.throw_range_error(&msg, site))?,
            day_period: text_style(option(13)?, "dayPeriod")
                .map_err(|msg| self.throw_range_error(&msg, site))?,
            fractional_digits: if undefined(&args[17]) {
                None
            } else {
                Some(args[17].try_to_number()? as u8)
            },
            zone_name: zone_name.as_deref(),
            date_style: date_style.as_deref(),
            time_style: time_style.as_deref(),
            calendar: calendar.as_deref(),
            numbering_system: numbering_system.as_deref(),
            time_zone: time_zone.as_deref(),
            hour12: if undefined(&argument(args, 5)) {
                None
            } else {
                Some(argument(args, 5).truthy())
            },
            hour_cycle: hour_cycle.as_deref(),
            weekday: text_style(weekday, "weekday")
                .map_err(|message| self.throw_range_error(&message, site))?,
            year: numeric(year, "year")
                .map_err(|message| self.throw_range_error(&message, site))?,
            month: month(month_option).map_err(|message| self.throw_range_error(&message, site))?,
            day: numeric(day, "day").map_err(|message| self.throw_range_error(&message, site))?,
            hour: numeric(hour, "hour")
                .map_err(|message| self.throw_range_error(&message, site))?,
            minute: numeric(minute, "minute")
                .map_err(|message| self.throw_range_error(&message, site))?,
            second: numeric(second, "second")
                .map_err(|message| self.throw_range_error(&message, site))?,
            unsupported: &[],
        };
        let datetime = DateTimeFormat::new(&list(&args[2])?, options)
            .map_err(|error| self.datetime_error(error, site))?;
        realm.collect()?;
        let id = realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        let object = realm.load(id)?;
        let bound = self.bind_function(&[
            realm.load(roots.date_time_format_target)?,
            object.clone(),
            self.array(vec![])?,
            Word::from_i32(1).into(),
            R::text(""),
            realm.load(roots.function_prototype)?,
        ])?;
        realm.define_data(
            &bound,
            R::text("name"),
            R::text(""),
            crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
            0,
        )?;
        let function = bound.object()?.identity();
        realm
            .space
            .set_edge_source(id, Rc::new(move |visit| visit(function)))
            .map_err(|_| Error::Heap)?;
        realm.locales.dates.borrow_mut().insert(
            id,
            Rc::new(Formatter {
                core: datetime,
                bound: function,
            }),
        );
        Ok(object)
    }

    /// One `Intl.DateTimeFormat` method, the bound `format` or `resolvedOptions`.
    pub(crate) fn intl_datetime_method(
        &self,
        name: &str,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let first = &args[0];
        match name {
            "rangeStart" => return Ok(Word::from_number_purified(first.try_to_number()?).into()),
            "target" => {
                return Ok(match first {
                    R::Object(o)
                        if o.is_constructor()
                            || matches!(
                                o.host_constructor(),
                                Some(HostConstructor::IntlDateTimeFormat)
                            ) =>
                    {
                        first.clone()
                    }
                    _ => Word::UNDEFINED.into(),
                });
            }
            "fractionalSecondDigits" if !undefined(first) => {
                let n = first.try_to_number()?;
                if !(1.0..=3.0).contains(&n) {
                    return Err(
                        self.throw_range_error("fractionalSecondDigits is out of range", site)
                    );
                }
                return Ok(Word::from_i32(n as i32).into());
            }
            key if crate::intl_date_time_format::OPTION_KEYS.contains(&key) => {
                if let Some(value) = text(first)? {
                    crate::intl_date_time_format::validate_option(key, &value)
                        .map_err(|e| self.datetime_error(e, site))?;
                }
                return Ok(first.clone());
            }
            "supportedLocalesOf" => {
                let available = crate::intl_date_time_format::available();
                let locales = crate::intl::lookup_supported_locales(available, &list(first)?);
                return self.array(locales.iter().map(|s| R::text(s)).collect());
            }
            _ => {}
        }
        let formatter = match first {
            R::Object(o) => self
                .realm()
                .locales
                .dates
                .borrow()
                .get(&o.identity())
                .cloned(),
            _ => None,
        };
        let Some(formatter) = formatter else {
            let method = match name {
                "checkRange" => "formatRange",
                "checkRangeParts" => "formatRangeToParts",
                "brandParts" => "formatToParts",
                "brand" | "get format" | "" => "format",
                other => other,
            };
            let message = format!(
                "Intl.DateTimeFormat.prototype.{method} called on value that's not a DateTimeFormat"
            );
            return Err(self.throw_type_error(&message, site));
        };
        match name {
            "brand" | "brandParts" => Ok(Word::UNDEFINED.into()),
            "checkRange" | "checkRangeParts" => {
                if undefined(&args[1]) || undefined(&args[2]) {
                    return Err(self.throw_type_error("startDate or endDate is undefined", site));
                }
                Ok(Word::UNDEFINED.into())
            }
            "formatRange" | "formatRangeToParts" => {
                let start = crate::calendar::time_clip(args[1].try_to_number()?);
                let end = crate::calendar::time_clip(args[2].try_to_number()?);
                if !start.is_finite() || !end.is_finite() {
                    return Err(self.throw_range_error("Passed date is out of range", site));
                }
                let parts = formatter
                    .core
                    .range(start, end)
                    .ok_or_else(|| self.throw_type_error("failed to format date range", site))?;
                self.datetime_output(parts, name == "formatRangeToParts", true)
            }
            "get format" => self.realm().load(formatter.bound),
            "resolvedOptions" => self.datetime_resolved(&formatter),
            "" | "formatToParts" => {
                let date = argument(args, 1);
                let time = if undefined(&date) {
                    now_ms()
                } else {
                    crate::calendar::time_clip(date.try_to_number()?)
                };
                if time.is_nan() {
                    return Err(self.throw_range_error(
                        "date value is not finite in DateTimeFormat format()",
                        site,
                    ));
                }
                let parts = formatter
                    .core
                    .parts(time)
                    .ok_or_else(|| self.throw_type_error("failed to format date value", site))?;
                self.datetime_output(parts, name == "formatToParts", false)
            }
            _ => Err(Error::Unsupported {
                offset: site.offset,
                opcode: "Intl.DateTimeFormat method",
            }),
        }
    }

    fn datetime_output(
        &self,
        parts: Vec<crate::intl_date_time_format::Part>,
        as_parts: bool,
        range: bool,
    ) -> Result<R, Error> {
        if !as_parts {
            return Ok(R::text(
                &parts.into_iter().map(|p| p.value).collect::<String>(),
            ));
        }
        let mut values = Vec::with_capacity(parts.len());
        for part in parts {
            let object = self.realm().create(None)?;
            self.datetime_field(&object, "type", R::text(part.kind))?;
            self.datetime_field(&object, "value", R::text(&part.value))?;
            if range {
                self.datetime_field(&object, "source", R::text(part.source))?;
            }
            values.push(object);
        }
        self.array(values)
    }

    fn datetime_field(&self, object: &R, name: &str, value: R) -> Result<(), Error> {
        self.realm().define_data(
            object,
            R::text(name),
            value,
            crate::interpreter::FIELD_ATTRIBUTES,
            0,
        )
    }

    fn datetime_resolved(&self, formatter: &Formatter) -> Result<R, Error> {
        let object = self.realm().create(None)?;
        for (name, value) in formatter.core.resolved() {
            let value = match value {
                crate::intl_date_time_format::ResolvedValue::Text(text) => R::text(&text),
                crate::intl_date_time_format::ResolvedValue::Number(n) => {
                    Word::from_i32(n.into()).into()
                }
                crate::intl_date_time_format::ResolvedValue::Bool(value) => {
                    Word::from_bool(value).into()
                }
            };
            self.datetime_field(&object, name, value)?;
        }
        Ok(object)
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}
