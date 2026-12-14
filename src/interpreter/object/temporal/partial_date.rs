// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Per-realm partial date constructors and non-observable slot operations.
use super::*;
use crate::compiler::temporal::{PartialFrame, PartialOp};
use crate::temporal::partial_date::{
    PartialDate,
    PartialKind::{self, *},
};

impl Realm {
    pub(super) fn install_partial_dates(
        self: &Rc<Self>,
        namespace: Value,
        object: Value,
        function: Value,
    ) -> Result<[Value; 4], ObjError> {
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        let install = |kind: PartialKind| -> Result<_, ObjError> {
            let prototype = self.space.new_object(Some(object))?;
            let constructor = self.dynamic_intrinsic(
                function,
                kind.name(),
                HostConstructor::TemporalPartial(kind),
            )?;
            define(namespace, kind.name(), constructor, true)?;
            define(constructor, "prototype", prototype, false)?;
            let builtin = |name: &str, frame| {
                self.dynamic_intrinsic(
                    function,
                    name,
                    HostConstructor::Builtin(BuiltinFrame::TemporalPartial(kind, frame)),
                )
            };
            define(
                constructor,
                "from",
                builtin("from", PartialFrame::From)?,
                true,
            )?;
            if kind == YearMonth {
                for name in ["add", "subtract", "until", "since"] {
                    define(
                        prototype,
                        name,
                        builtin(name, PartialFrame::Method(name))?,
                        true,
                    )?;
                }
                define(
                    constructor,
                    "compare",
                    builtin("compare", PartialFrame::Compare)?,
                    true,
                )?;
            }
            for name in [
                "toPlainDate",
                "toString",
                "toJSON",
                "toLocaleString",
                "with",
                "equals",
                "valueOf",
            ] {
                define(
                    prototype,
                    name,
                    builtin(name, PartialFrame::Method(name))?,
                    true,
                )?;
            }
            let getters: &[&str] = match kind {
                YearMonth => &[
                    "calendarId",
                    "year",
                    "month",
                    "monthCode",
                    "daysInMonth",
                    "daysInYear",
                    "monthsInYear",
                    "inLeapYear",
                    "era",
                    "eraYear",
                ],
                MonthDay => &["calendarId", "day", "monthCode"],
            };
            for &name in getters {
                let get = builtin(&format!("get {name}"), PartialFrame::Method(name))?;
                self.space.define_own_property(
                    prototype,
                    &name.into(),
                    &Descriptor::accessor(Some(get), None, Some(false), Some(true)),
                )?;
            }
            define(prototype, "constructor", constructor, true)?;
            self.define_tag(prototype, &format!("Temporal.{}", kind.name()))?;
            Ok((prototype, constructor))
        };
        let (ym, yc) = install(YearMonth)?;
        let (md, mc) = install(MonthDay)?;
        Ok([ym, yc, md, mc])
    }
}

impl Runtime<'_> {
    pub(in crate::interpreter::object) fn partial_slot(&self, value: &R) -> Option<PartialDate> {
        let R::Object(object) = value else {
            return None;
        };
        object
            .0
            .realm
            .partial_dates
            .borrow()
            .get(&object.identity())
            .copied()
    }

    fn create_partial(&self, value: PartialDate, derived: Option<(&R, &R)>) -> Result<R, Error> {
        let index = match value.kind {
            YearMonth => 0,
            MonthDay => 2,
        };
        let parent = match derived {
            Some((_, R::Object(o))) if o.is_proxy() => return Err(proxy::unsupported()),
            Some((_, R::Object(o))) => o.identity(),
            Some((target, _)) => {
                self.realm.constructor_roots(target)?.temporal_roots.partial[index]
            }
            None => self.realm.prototypes()?.temporal_roots.partial[index],
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.partial_dates.borrow_mut().insert(id, value);
        Ok(R::Object(self.realm.root(id)?))
    }

    pub(super) fn partial_op(&self, op: PartialOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let first = &args[0];
        let error = |e| self.throw_temporal_error(e, site);
        let integer = |i: usize| args[i].try_to_number().map(double_to_i64_saturating);
        let slot = |i: usize| self.partial_slot(&args[i]).ok_or(Error::Heap);
        let undefined = R::Scalar(Word::UNDEFINED);
        match op {
            PartialOp::Validate(kind) | PartialOp::Create(kind) => {
                let value = kind
                    .new_date(integer(0)?, integer(1)?, integer(2)?)
                    .map_err(error)?;
                if matches!(op, PartialOp::Validate(_)) {
                    return Ok(undefined);
                }
                self.create_partial(
                    value.with_calendar(validated_calendar(&args[5])?),
                    Some((&args[3], &args[4])),
                )
            }
            PartialOp::Is(kind) => Ok(Word::from_bool(
                self.partial_slot(first).is_some_and(|v| v.kind == kind),
            )
            .into()),
            PartialOp::IsCalendarObject => Ok(Word::from_bool(
                self.partial_slot(first).is_some() || self.plain_date_slot(first).is_some(),
            )
            .into()),
            PartialOp::Require(kind, name) => {
                if name == "valueOf" {
                    return Err(self.throw_type_error(match kind{
                        YearMonth=>"Temporal.PlainYearMonth.prototype.valueOf must not be called. To compare PlainYearMonth values, use Temporal.PlainYearMonth.compare",
                        MonthDay=>"Temporal.PlainMonthDay.prototype.valueOf must not be called. To compare PlainMonthDay values, use Temporal.PlainDate.compare on the corresponding PlainDate objects.",
                    },site));
                }
                if !self.partial_slot(first).is_some_and(|v| v.kind == kind) {
                    return Err(self.throw_type_error(
                        &format!(
                            "Temporal.{0}.prototype.{name} called on value that's not a {0}",
                            kind.name()
                        ),
                        site,
                    ));
                }
                Ok(undefined)
            }
            PartialOp::CheckString(kind) | PartialOp::Parse(kind) => {
                if !first.is_string_like() {
                    return Err(self.throw_type_error(
                        &format!(
                            "can only convert to {} from object or string values",
                            kind.name()
                        ),
                        site,
                    ));
                }
                let (y, m, d, id) = kind.parse(&value_to_string(first)?).map_err(error)?;
                if matches!(op, PartialOp::CheckString(_)) {
                    return Ok(undefined);
                }
                self.create_partial(
                    kind.new_date(y.into(), m.into(), d.into())
                        .map_err(error)?
                        .with_calendar(id),
                    None,
                )
            }
            PartialOp::Difference(since) => {
                use crate::temporal::partial_date::Difference;
                let unit = |i: usize, largest| {
                    let v = &args[i];
                    if is_undefined(v) {
                        return Ok(largest);
                    }
                    match value_to_string(v)?.as_str() {
                        "year" | "years" => Ok(true),
                        "month" | "months" => Ok(false),
                        "auto" if largest => Ok(true),
                        _ => Err(self.throw_range_error(
                            "PlainYearMonth differences require year or month units",
                            site,
                        )),
                    }
                };
                let options = Difference {
                    largest_year: unit(2, true)?,
                    smallest_year: unit(5, false)?,
                    increment: if is_undefined(&args[3]) {
                        1
                    } else {
                        integer(3)?
                    },
                    mode: if is_undefined(&args[4]) {
                        RoundingMode::Trunc
                    } else {
                        RoundingMode::parse(&value_to_string(&args[4])?).map_err(error)?
                    },
                    since,
                };
                let duration = slot(0)?.difference(slot(1)?, options).map_err(error)?;
                self.create_duration_intrinsic(duration)
            }
            PartialOp::AddDuration(subtract)
            | PartialOp::AddFields(subtract)
            | PartialOp::AddString(subtract) => {
                let duration = if matches!(op, PartialOp::AddDuration(_)) {
                    self.duration_slot(&args[1]).ok_or(Error::Heap)?
                } else if matches!(op, PartialOp::AddString(_)) {
                    parse_duration(&value_to_string(&args[1])?).ok_or(Error::Heap)?
                } else {
                    self.extract_duration_fields(&args[1..11])?
                };
                let overflow = self.parse_overflow_arg(args.last().ok_or(Error::Heap)?, site)?;
                let added = slot(0)?
                    .add(
                        if subtract {
                            duration.negated()
                        } else {
                            duration
                        },
                        overflow,
                    )
                    .map_err(error)?;
                self.create_partial(added, None)
            }
            PartialOp::Clone => self.create_partial(slot(0)?, None),
            PartialOp::Fields(_) | PartialOp::With => {
                let (kind, fields, mode) = match op {
                    PartialOp::Fields(kind) => (kind, args, DateFieldMode::Complete),
                    _ => (slot(0)?.kind, &args[1..], DateFieldMode::Partial),
                };
                let (bag, overflow, id) =
                    self.resolve_date_fields(fields, Some(kind), mode, site)?;
                if kind == MonthDay
                    && id != CalendarId::Iso8601
                    && bag.month.is_some()
                    && bag.year.is_none()
                {
                    return Err(self.throw_type_error("year property must be present", site));
                }
                // Calendar month lookup needs a representable year, including
                // when it was derived from the era and eraYear fields.
                if kind == MonthDay
                    && id != CalendarId::Iso8601
                    && bag
                        .year
                        .is_some_and(|year| !crate::temporal::iso::is_year_within_limits_i64(year))
                {
                    return Err(
                        self.throw_range_error("Date is not within representable range", site)
                    );
                }
                let value = if let PartialOp::Fields(kind) = op {
                    kind.resolve_fields(bag, overflow)
                } else {
                    slot(0)?.with(bag, overflow)
                };
                self.create_partial(value.map_err(error)?.with_calendar(id), None)
            }
            PartialOp::Equals => Ok(Word::from_bool(slot(0)? == slot(1)?).into()),
            PartialOp::Compare => {
                Ok(Word::from_i32(iso_date_compare(slot(0)?.iso, slot(1)?.iso)).into())
            }
            PartialOp::Get(name) => {
                let value = slot(0)?;
                let date = value.iso;
                Ok(match name {
                    "toJSON" => R::text(&value.format(ShowCalendarName::Auto)),
                    "calendarId" => R::text(date.calendar.as_str()),
                    "year" => Word::from_i32(date.calendar_year()).into(),
                    "month" => Word::from_i32(date.month.into()).into(),
                    "monthCode" => R::text(&month_code(date.month)),
                    "day" => Word::from_i32(date.day.into()).into(),
                    "daysInMonth" => {
                        Word::from_i32(days_in_month(date.year, date.month).into()).into()
                    }
                    "daysInYear" => Word::from_i32(calendar::days_in_year(date.year)).into(),
                    "monthsInYear" => Word::from_i32(12).into(),
                    "inLeapYear" => Word::from_bool(calendar::is_leap_year(date.year)).into(),
                    "era" | "eraYear" => era_field(date, name),
                    _ => return Err(Error::Heap),
                })
            }
            PartialOp::LocaleOption(key) => {
                if is_undefined(first) || key == "hour12" {
                    return Ok(first.clone());
                }
                // Share Intl's number bounds, time-zone resolution and error
                // diagnostics. All inputs here have already been coerced.
                if matches!(key, "fractionalSecondDigits" | "timeZone")
                    || !crate::temporal::partial_date::valid_locale_option(
                        key,
                        &value_to_string(first)?,
                    )
                {
                    return self.intl_datetime_method(key, args, site);
                }
                Ok(first.clone())
            }
            PartialOp::LocaleFormat => {
                // Unlike DateTimeFormat.format, Temporal.toLocaleString
                // requires a date-only style. Check conflicts after all reads
                // but before looking for a matching calendar.
                let options = &args[2..];
                let [.., date_style, time_style] = options else {
                    return Err(Error::Heap);
                };
                if (!is_undefined(date_style) || !is_undefined(time_style))
                    && options[5..=15].iter().any(|value| !is_undefined(value))
                {
                    return Err(self.throw_type_error(
                        "dateStyle and timeStyle may not be used with other DateTimeFormat options",
                        site,
                    ));
                }
                if !is_undefined(time_style) {
                    return Err(self.throw_type_error(
                        "timeStyle is specified while formatting date is requested",
                        site,
                    ));
                }
                if slot(0)?.iso.calendar != CalendarId::Iso8601 {
                    return self.intl_datetime_method("partialLocale", args, site);
                }
                let locales = args[1].object()?;
                let tag = if locales.array_length()? == 0 {
                    String::from("en-US")
                } else {
                    value_to_string(&locales.array_get(0)?)?
                };
                let mut options = std::collections::HashMap::new();
                for (key, raw) in crate::temporal::partial_date::LOCALE_OPTIONS
                    .into_iter()
                    .zip(&args[2..])
                {
                    if !is_undefined(raw) && key != "hour12" {
                        options.insert(
                            key,
                            if key == "fractionalSecondDigits" {
                                raw.try_to_number()?.to_string()
                            } else {
                                value_to_string(raw)?
                            },
                        );
                    }
                }
                let text = slot(0)?.format_locale(&tag, &options).map_err(error)?;
                Ok(R::text(&text))
            }
            PartialOp::Format => {
                let show = if is_undefined(&args[1]) {
                    ShowCalendarName::Auto
                } else {
                    ShowCalendarName::parse(&value_to_string(&args[1])?).map_err(error)?
                };
                Ok(R::text(&slot(0)?.format(show)))
            }
            PartialOp::ToDate => {
                let value = slot(0)?;
                let component = if value.kind == YearMonth {
                    integer(1)?
                } else {
                    let year = if is_undefined(&args[1]) {
                        None
                    } else {
                        Some(integer(1)?)
                    };
                    if year.is_none() && (is_undefined(&args[2]) || is_undefined(&args[3])) {
                        return Err(self.throw_type_error("Temporal.PlainMonthDay.prototype.toPlainDate: item does not have a year or era/eraYear field",site));
                    }
                    self.calendar_year(value.iso.calendar, year, &args[2], &args[3], site)?
                        .ok_or(Error::Heap)?
                };
                self.create_plain_date_intrinsic(value.to_plain_date(component).map_err(error)?)
            }
            PartialOp::FromDate(kind) => {
                let date = self.require_plain_date(
                    first,
                    if kind == YearMonth {
                        "toPlainYearMonth"
                    } else {
                        "toPlainMonthDay"
                    },
                    site,
                )?;
                let value = kind.new_date(
                    if kind == MonthDay {
                        1972
                    } else {
                        date.year.into()
                    },
                    date.month.into(),
                    if kind == YearMonth {
                        1
                    } else {
                        date.day.into()
                    },
                );
                self.create_partial(value.map_err(error)?.with_calendar(date.calendar), None)
            }
        }
    }
}
