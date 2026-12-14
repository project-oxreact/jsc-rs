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
use crate::intl_date_time_format::temporal::Kind as InputKind;
use crate::intl_date_time_format::{
    DateKey, DateTimeFormat, FormatError, Month, Numeric, Options, TextStyle,
};

pub(super) struct Formatter {
    key: DateKey,
    core: Rc<DateTimeFormat>,
    pub(super) bound: Value,
}

// Eight entries across the realm's globals. The active global is part
// of the key, and no JS objects, bound functions or user strings are held.
#[derive(Default)]
pub(super) struct Cache(std::collections::VecDeque<(usize, DateKey, Rc<DateTimeFormat>)>);
impl Cache {
    fn resolve(&mut self, global: usize, key: &DateKey) -> Result<Rc<DateTimeFormat>, FormatError> {
        if let Some(i) = self.0.iter().position(|(g, k, _)| *g == global && k == key) {
            let item = self.0.remove(i).unwrap();
            let value = item.2.clone();
            self.0.push_front(item);
            return Ok(value);
        }
        let fmt = Rc::new(DateTimeFormat::from_key(key)?);
        self.0.truncate(7);
        self.0.push_front((global, key.clone(), fmt.clone()));
        Ok(fmt)
    }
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
    pub(crate) fn intl_datetime_create(
        &self,
        args: &[R],
        defaults: Option<crate::intl_date_time_format::DateDefaults>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = self.realm();
        let roots = realm.prototypes()?;
        let parent = match &args[1] {
            R::Object(o) if o.is_proxy() => return Err(proxy::unsupported()),
            R::Object(o) => o.identity(),
            _ if undefined(&args[0]) => roots.date_time_format,
            _ => realm.constructor_roots(&args[0])?.date_time_format,
        };
        let key = self.datetime_key(&args[2..], defaults, site)?;
        let datetime = self.cached_datetime(&key, site)?;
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
                key,
                core: datetime,
                bound: function,
            }),
        );
        Ok(object)
    }

    // Both frames supply an already canonicalized locale list followed by
    // converted DateTimeFormat options. Never repeat observable field reads.
    fn datetime_key(
        &self,
        args: &[R],
        defaults: Option<crate::intl_date_time_format::DateDefaults>,
        site: Site<'_>,
    ) -> Result<DateKey, Error> {
        let option = |index: usize| text(&argument(args, index));
        let calendar = option(1)?;
        let numbering_system = option(2)?;
        let hour_cycle = option(4)?;
        let time_zone = option(5)?;
        let weekday = option(6)?;
        let year = option(8)?;
        let month_option = option(9)?;
        let day = option(10)?;
        let hour = option(12)?;
        let minute = option(13)?;
        let second = option(14)?;
        if (!undefined(&args[18]) || !undefined(&args[19]))
            && args[6..=16].iter().any(|v| !undefined(v))
        {
            return Err(self.throw_type_error(
                "dateStyle and timeStyle may not be used with other DateTimeFormat options",
                site,
            ));
        }
        let zone_name = option(16)?;
        let date_style = option(18)?;
        let time_style = option(19)?;
        let mut options = Options {
            era: text_style(option(7)?, "era").map_err(|msg| self.throw_range_error(&msg, site))?,
            day_period: text_style(option(11)?, "dayPeriod")
                .map_err(|msg| self.throw_range_error(&msg, site))?,
            fractional_digits: if undefined(&args[15]) {
                None
            } else {
                Some(args[15].try_to_number()? as u8)
            },
            zone_name: zone_name.as_deref(),
            date_style: date_style.as_deref(),
            time_style: time_style.as_deref(),
            calendar: calendar.as_deref(),
            numbering_system: numbering_system.as_deref(),
            time_zone: time_zone.as_deref(),
            hour12: if undefined(&argument(args, 3)) {
                None
            } else {
                Some(argument(args, 3).truthy())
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
        if let Some(mode) = defaults {
            use crate::intl_date_time_format::DateDefaults;
            let date = mode != DateDefaults::Time;
            let time = mode != DateDefaults::Date;
            if (!time && time_style.is_some()) || (!date && date_style.is_some()) {
                return Err(self.throw_type_error("incompatible date or time style", site));
            }
            let has_date = options.weekday.is_some()
                || options.year.is_some()
                || options.month.is_some()
                || options.day.is_some();
            let has_time = options.day_period.is_some()
                || options.hour.is_some()
                || options.minute.is_some()
                || options.second.is_some()
                || options.fractional_digits.is_some();
            if !(date && has_date
                || time && has_time
                || date_style.is_some()
                || time_style.is_some())
            {
                if date {
                    options.year = Some(Numeric::Numeric);
                    options.month = Some(Month::Numeric);
                    options.day = Some(Numeric::Numeric);
                }
                if time {
                    options.hour = Some(Numeric::Numeric);
                    options.minute = Some(Numeric::Numeric);
                    options.second = Some(Numeric::Numeric);
                }
            }
        }
        DateKey::resolve(&list(&args[0])?, options).map_err(|e| self.datetime_error(e, site))
    }

    fn cached_datetime(&self, key: &DateKey, site: Site<'_>) -> Result<Rc<DateTimeFormat>, Error> {
        let realm = self.realm();
        realm
            .locales
            .date_cache
            .borrow_mut()
            .resolve(realm.current_global(), key)
            .map_err(|e| self.datetime_error(e, site))
    }

    fn date_input(
        &self,
        value: &R,
        calendar: &str,
        site: Site<'_>,
    ) -> Result<(InputKind, f64), Error> {
        if let Some(record) = self.temporal_input(value) {
            if !record.matches_calendar(calendar) {
                return Err(self.throw_range_error(
                    "Temporal object's calendar does not match DateTimeFormat calendar",
                    site,
                ));
            }
            let ms = record.milliseconds().ok_or_else(|| self.throw_type_error(
                "Temporal.ZonedDateTime is not supported in Intl.DateTimeFormat; use toLocaleString() or convert to PlainDateTime first",
                site,
            ))?;
            return Ok((record.kind(), ms));
        }
        let time = if undefined(value) {
            now_ms()
        } else {
            crate::calendar::time_clip(value.try_to_number()?)
        };
        Ok((InputKind::Ordinary, time))
    }

    fn date_format_for(
        &self,
        base: &DateKey,
        core: &Rc<DateTimeFormat>,
        kind: InputKind,
        site: Site<'_>,
    ) -> Result<Rc<DateTimeFormat>, Error> {
        if kind == InputKind::Ordinary {
            return Ok(core.clone());
        }
        let key = base.projected(kind, core).ok_or_else(|| {
            self.throw_type_error(
                "DateTimeFormat has no fields applicable to this Temporal type",
                site,
            )
        })?;
        if &key == base {
            return Ok(core.clone());
        }
        self.cached_datetime(&key, site)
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
            "partialLocale" => {
                let key = self.datetime_key(&args[1..], None, site)?;
                let base = self.cached_datetime(&key, site)?;
                let (kind, time) = self.date_input(first, base.calendar, site)?;
                let projected = self.date_format_for(&key, &base, kind, site)?;
                let parts = projected
                    .parts(time)
                    .ok_or_else(|| self.throw_type_error("failed to format date value", site))?;
                return self.datetime_output(parts, false, false);
            }
            "preserveInput" => {
                return Ok(Word::from_bool(
                    undefined(first) || self.temporal_input(first).is_some(),
                )
                .into());
            }
            "dateNumber" => return Ok(Word::from_number_purified(first.try_to_number()?).into()),
            "prototype" => return self.realm.load(self.realm.prototypes()?.date_time_format),
            "isFormatter" => {
                let branded = matches!(first, R::Object(o) if self.realm.locales.dates.borrow().contains_key(&o.identity()));
                return Ok(Word::from_bool(branded).into());
            }
            "legacySymbol" => {
                let realm = self.realm();
                let global = realm.current_global();
                let symbols = &realm.locales.legacy_symbols;
                if let Some(&id) = symbols.borrow().get(&global)
                    && let Some(symbol) = realm.symbol_value(id)?
                {
                    return Ok(symbol);
                }
                let symbol = realm
                    .new_symbol_described(Some(R::text("IntlLegacyConstructedSymbol")), None)?;
                let R::Symbol(cell) = &symbol else {
                    return Err(Error::Heap);
                };
                symbols.borrow_mut().insert(global, cell.symbol_id()?);
                return Ok(symbol);
            }
            "chain" => {
                self.realm.define_data(
                    first,
                    args[1].clone(),
                    args[2].clone(),
                    crate::interpreter::PROTOTYPE_ATTRIBUTES,
                    site.offset,
                )?;
                return Ok(first.clone());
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
                // Both ordinary conversions have already run in the compiler
                // frame. Compare brands before validating either calendar.
                let kind_of = |v: &R| self.temporal_input(v).map(|record| record.kind());
                if kind_of(&args[1]) != kind_of(&args[2]) {
                    return Err(self.throw_type_error(
                        "formatRange requires both arguments to be the same Temporal type",
                        site,
                    ));
                }
                let calendar = formatter.core.calendar;
                let (kind, start) = self.date_input(&args[1], calendar, site)?;
                let (_, end) = self.date_input(&args[2], calendar, site)?;
                let core = self.date_format_for(&formatter.key, &formatter.core, kind, site)?;
                if !start.is_finite() || !end.is_finite() {
                    return Err(self.throw_range_error("Passed date is out of range", site));
                }
                let parts = core
                    .range(start, end)
                    .ok_or_else(|| self.throw_type_error("failed to format date range", site))?;
                self.datetime_output(parts, name == "formatRangeToParts", true)
            }
            "get format" => self.realm().load(formatter.bound),
            "resolvedOptions" => self.datetime_resolved(&formatter),
            "" | "formatToParts" => {
                let (kind, time) = self.date_input(&args[1], formatter.core.calendar, site)?;
                let core = self.date_format_for(&formatter.key, &formatter.core, kind, site)?;
                if time.is_nan() {
                    return Err(self.throw_range_error(
                        "date value is not finite in DateTimeFormat format()",
                        site,
                    ));
                }
                let parts = core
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temporal::{CalendarId, partial_date::PartialKind};

    #[test]
    fn partial_locale_uses_converted_temporal_arguments() {
        let realm = Rc::new(Realm::default());
        let runtime = Runtime::new(&realm);
        let value = PartialKind::YearMonth
            .new_date(1976, 11, 1)
            .unwrap()
            .with_calendar(CalendarId::Gregory);
        let receiver = realm.create(None).unwrap();
        realm
            .partial_dates
            .borrow_mut()
            .insert(receiver.object().unwrap().identity(), value);
        let locales = runtime.array(vec![R::text("en-US")]).unwrap();
        let mut args = vec![receiver, locales];
        assert_eq!(
            crate::temporal::partial_date::LOCALE_OPTIONS,
            crate::intl_date_time_format::OPTION_KEYS
        );
        args.resize(
            2 + crate::intl_date_time_format::OPTION_KEYS.len(),
            Word::UNDEFINED.into(),
        );
        args[2] = R::text("gregory");
        args[6] = R::text("UTC");
        let result = runtime
            .intl_datetime_method(
                "partialLocale",
                &args,
                Site {
                    offset: 0,
                    text: &[],
                },
            )
            .unwrap();
        assert_eq!(result.to_string(), "11/1976");
    }

    #[test]
    fn formatter_cache_is_bounded_and_isolates_globals() {
        let mut cache = Cache::default();
        let key = DateKey::resolve(
            &[],
            Options {
                time_zone: Some("UTC"),
                ..Options::default()
            },
        )
        .unwrap();
        let first = cache.resolve(0, &key).unwrap();
        assert!(Rc::ptr_eq(&first, &cache.resolve(0, &key).unwrap()));
        assert!(!Rc::ptr_eq(&first, &cache.resolve(1, &key).unwrap()));
        let witness = Rc::downgrade(&first);
        drop(first);
        for i in 1..=9 {
            let zone = format!("+{i:02}");
            let other = DateKey::resolve(
                &[],
                Options {
                    time_zone: Some(&zone),
                    ..Options::default()
                },
            )
            .unwrap();
            cache.resolve(0, &other).unwrap();
        }
        assert!(witness.upgrade().is_none());
        assert_eq!(cache.0.len(), 8);
        let last = Rc::downgrade(&cache.resolve(0, &key).unwrap());
        drop(cache);
        assert!(last.upgrade().is_none());
    }
}
