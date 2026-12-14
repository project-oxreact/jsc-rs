// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Realm-owned `Temporal` namespace and `Temporal.PlainDate`.
//!
//! The namespace and the `PlainDate` constructor/prototype are installed per realm,
//! so identity, `new.target` handling and branding are realm-local. Each branded
//! `Temporal.PlainDate` stores its [`crate::temporal::PlainDate`] in a side table
//! keyed by heap object identity and pruned alongside the other realm slot tables.

use super::*;
use crate::calendar;
use crate::property::Descriptor;
use crate::temporal::iso::{
    day_of_week, day_of_year, days_in_month, format_plain_date, is_valid_duration, iso_date_add,
    iso_date_compare, month_code, plain_date_with, to_date_duration_record_without_time,
    validate_and_create_plain_date, week_of_year, year_of_week,
};
use crate::temporal::parse::{
    parse_calendar_identifier, parse_duration, parse_month_code, parse_plain_date_string,
    plain_date_from_string,
};
use crate::temporal::{
    CalendarFields, CalendarId, Duration, ErrorKind, Overflow, PlainDate, ShowCalendarName,
    TemporalError, double_to_i64_saturating, double_to_i128_saturating,
};
use std::rc::Rc;

/// Branded `Temporal.PlainDate` slots for one realm.
#[derive(Default)]
pub(super) struct PlainDateSlots(std::cell::RefCell<std::collections::HashMap<Value, PlainDate>>);

impl PlainDateSlots {
    pub(super) fn get(&self, id: Value) -> Option<PlainDate> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, date: PlainDate) {
        self.0.borrow_mut().insert(id, date);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

/// The realm roots the `Temporal` namespace owns.
pub(super) struct TemporalRoots {
    pub(super) namespace: Value,
    pub(super) plain_date_prototype: Value,
    pub(super) plain_date_constructor: Value,
}

const PLAIN_DATE_METHODS: &[&str] = &[
    "withCalendar",
    "add",
    "subtract",
    "with",
    "equals",
    "toString",
    "toJSON",
    "valueOf",
];

const PLAIN_DATE_GETTERS: &[&str] = &[
    "calendarId",
    "year",
    "month",
    "monthCode",
    "day",
    "dayOfWeek",
    "dayOfYear",
    "weekOfYear",
    "yearOfWeek",
    "daysInWeek",
    "daysInMonth",
    "daysInYear",
    "monthsInYear",
    "inLeapYear",
    "era",
    "eraYear",
];

pub(super) fn plain_date_method_arity(name: &str) -> u32 {
    match name {
        "withCalendar" | "add" | "subtract" | "with" | "equals" => 1,
        _ => 0,
    }
}

impl Realm {
    pub(super) fn install_temporal(
        self: &Rc<Self>,
        global: Value,
        object: Value,
        function: Value,
    ) -> Result<TemporalRoots, ObjError> {
        let namespace = self.space.new_object(Some(object))?;
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        define(global, "Temporal", namespace, true)?;
        self.define_tag(namespace, "Temporal")?;

        let prototype = self.space.new_object(Some(object))?;
        let constructor =
            self.dynamic_intrinsic(function, "PlainDate", HostConstructor::TemporalPlainDate)?;
        define(namespace, "PlainDate", constructor, true)?;
        define(constructor, "prototype", prototype, false)?;

        let from = self.dynamic_intrinsic(
            function,
            "from",
            HostConstructor::Builtin(BuiltinFrame::TemporalPlainDateFrom),
        )?;
        define(constructor, "from", from, true)?;

        let compare = self.dynamic_intrinsic(
            function,
            "compare",
            HostConstructor::Builtin(BuiltinFrame::TemporalPlainDateCompare),
        )?;
        define(constructor, "compare", compare, true)?;

        for &name in PLAIN_DATE_METHODS {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::TemporalPlainDateMethod(name)),
            )?;
            define(prototype, name, method, true)?;
        }

        for &name in PLAIN_DATE_GETTERS {
            let label = format!("get {name}");
            let getter = self.dynamic_intrinsic(
                function,
                &label,
                HostConstructor::Builtin(BuiltinFrame::TemporalPlainDateMethod(name)),
            )?;
            self.space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }

        define(prototype, "constructor", constructor, true)?;
        self.define_tag(prototype, "Temporal.PlainDate")?;

        Ok(TemporalRoots {
            namespace,
            plain_date_prototype: prototype,
            plain_date_constructor: constructor,
        })
    }
}

fn argument(args: &[R], index: usize) -> R {
    args.get(index)
        .cloned()
        .unwrap_or(R::Scalar(Word::UNDEFINED))
}

fn value_to_string(value: &R) -> Result<String, Error> {
    let units = value.try_string_units(HOST_STRING_LIMIT)?;
    Ok(String::from_utf16_lossy(&units))
}

fn is_undefined(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined)
}

impl Runtime<'_> {
    fn throw_temporal_error(&self, error: TemporalError, site: Site<'_>) -> Error {
        match error.kind {
            ErrorKind::Range => self.throw_range_error(&error.message, site),
            ErrorKind::Type => self.throw_type_error(&error.message, site),
        }
    }

    fn plain_date_slot(&self, value: &R) -> Option<PlainDate> {
        match value {
            R::Object(object) => self.realm.plain_dates.get(object.identity()),
            _ => None,
        }
    }

    fn require_plain_date(
        &self,
        value: &R,
        member: &str,
        site: Site<'_>,
    ) -> Result<PlainDate, Error> {
        self.plain_date_slot(value).ok_or_else(|| {
            self.throw_type_error(
                &format!(
                    "Temporal.PlainDate.prototype.{member} called on value that's not a PlainDate"
                ),
                site,
            )
        })
    }

    fn create_plain_date_intrinsic(&self, date: PlainDate) -> Result<R, Error> {
        let prototype = self.realm.prototypes()?.temporal_plain_date;
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.realm.plain_dates.set(id, date);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_plain_date_derived(
        &self,
        target: &R,
        prototype: &R,
        date: PlainDate,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(object) if object.is_proxy() => return Err(proxy::unsupported()),
            R::Object(object) => object.identity(),
            _ => self.realm.constructor_roots(target)?.temporal_plain_date,
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.plain_dates.set(id, date);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn parse_overflow_arg(&self, value: &R, site: Site<'_>) -> Result<Overflow, Error> {
        if is_undefined(value) {
            return Ok(Overflow::Constrain);
        }
        let text = value_to_string(value)?;
        Overflow::parse(&text).map_err(|err| self.throw_temporal_error(err, site))
    }

    fn extract_calendar_fields(
        &self,
        day_arg: &R,
        month_arg: &R,
        month_code_arg: &R,
        year_arg: &R,
        site: Site<'_>,
    ) -> Result<CalendarFields, Error> {
        let day = if is_undefined(day_arg) {
            None
        } else {
            Some(double_to_i64_saturating(day_arg.try_to_number()?))
        };
        let month = if is_undefined(month_arg) {
            None
        } else {
            Some(double_to_i64_saturating(month_arg.try_to_number()?))
        };
        let month_code = if is_undefined(month_code_arg) {
            None
        } else {
            let text = value_to_string(month_code_arg)?;
            let parsed = parse_month_code(&text)
                .ok_or_else(|| self.throw_range_error("Invalid monthCode", site))?;
            Some(parsed)
        };
        let year = if is_undefined(year_arg) {
            None
        } else {
            Some(double_to_i64_saturating(year_arg.try_to_number()?))
        };
        Ok(CalendarFields {
            year,
            month,
            month_code,
            day,
        })
    }

    fn extract_duration_fields(&self, args: &[R]) -> Result<Duration, Error> {
        // Order matches alphabetical property reads:
        // 0: days, 1: hours, 2: microseconds, 3: milliseconds, 4: minutes,
        // 5: months, 6: nanoseconds, 7: seconds, 8: weeks, 9: years.
        let i64_field = |idx: usize| -> Result<i64, Error> {
            let v = argument(args, idx);
            if is_undefined(&v) {
                Ok(0)
            } else {
                Ok(double_to_i64_saturating(v.try_to_number()?))
            }
        };
        let i128_field = |idx: usize| -> Result<i128, Error> {
            let v = argument(args, idx);
            if is_undefined(&v) {
                Ok(0)
            } else {
                Ok(double_to_i128_saturating(v.try_to_number()?))
            }
        };
        Ok(Duration {
            days: i64_field(0)?,
            hours: i64_field(1)?,
            microseconds: i128_field(2)?,
            milliseconds: i64_field(3)?,
            minutes: i64_field(4)?,
            months: i64_field(5)?,
            nanoseconds: i128_field(6)?,
            seconds: i64_field(7)?,
            weeks: i64_field(8)?,
            years: i64_field(9)?,
        })
    }

    pub(crate) fn temporal_op(
        &self,
        op: crate::compiler::temporal::TemporalOp,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use crate::compiler::temporal::TemporalOp;
        let first = argument(args, 0);
        match op {
            TemporalOp::IsPlainDate => {
                Ok(Word::from_bool(self.plain_date_slot(&first).is_some()).into())
            }
            TemporalOp::IsObject => {
                Ok(Word::from_bool(matches!(first, R::Object(_) | R::RegExp { .. })).into())
            }
            TemporalOp::IsString => Ok(Word::from_bool(first.is_string_like()).into()),
            TemporalOp::RequirePlainDate(name) => {
                self.require_plain_date(&first, name, site)?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::ValidateOptionsObject(message) => {
                if !is_undefined(&first) && !matches!(first, R::Object(_) | R::RegExp { .. }) {
                    return Err(self.throw_type_error(message, site));
                }
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::ToIntegerWithTruncation(message) => {
                let n = first.try_to_number()?;
                if !n.is_finite() {
                    return Err(self.throw_range_error(message, site));
                }
                Ok(Word::from_number_purified(n.trunc() + 0.0).into())
            }
            TemporalOp::ToPositiveIntegerWithTruncation(message) => {
                let n = first.try_to_number()?;
                if !n.is_finite() {
                    return Err(self.throw_range_error(message, site));
                }
                let truncated = n.trunc() + 0.0;
                if truncated <= 0.0 {
                    return Err(self.throw_range_error(message, site));
                }
                Ok(Word::from_number_purified(truncated).into())
            }
            TemporalOp::ToIntegerIfIntegral => {
                let n = first.try_to_number()? + 0.0;
                if !n.is_finite() || n.trunc() != n {
                    return Err(self
                        .throw_range_error("Temporal.Duration properties must be integers", site));
                }
                Ok(Word::from_number_purified(n).into())
            }
            TemporalOp::ParseMonthCode => {
                if !first.is_string_like() {
                    return Err(self.throw_type_error("monthCode must be a string", site));
                }
                let text = value_to_string(&first)?;
                if parse_month_code(&text).is_none() {
                    return Err(self.throw_range_error("Invalid monthCode", site));
                }
                Ok(first)
            }
            TemporalOp::ValidateConstructorCalendar => {
                if is_undefined(&first) {
                    return Ok(Word::UNDEFINED.into());
                }
                if !first.is_string_like() {
                    return Err(self.throw_type_error("calendarId must be a string", site));
                }
                let text = value_to_string(&first)?;
                if CalendarId::from_builtin_str(&text).is_none() {
                    return Err(self.throw_range_error("invalid calendar ID", site));
                }
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::ValidateCalendarIdentifier => {
                if self.plain_date_slot(&first).is_some() {
                    return Ok(Word::UNDEFINED.into());
                }
                if !first.is_string_like() {
                    return Err(
                        self.throw_type_error("calendar must be a string or Temporal object", site)
                    );
                }
                let text = value_to_string(&first)?;
                parse_calendar_identifier(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::ValidateOverflow => {
                let _ = self.parse_overflow_arg(&first, site)?;
                Ok(first)
            }
            TemporalOp::ValidatePlainDateComponents => {
                let y = argument(args, 0).try_to_number()?;
                let m = argument(args, 1).try_to_number()?;
                let d = argument(args, 2).try_to_number()?;
                validate_and_create_plain_date(y, m, d, CalendarId::Iso8601)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::PlainDateCreate => {
                let target = argument(args, 0);
                let prototype = argument(args, 1);
                let y = argument(args, 2).try_to_number()?;
                let m = argument(args, 3).try_to_number()?;
                let d = argument(args, 4).try_to_number()?;
                let date = validate_and_create_plain_date(y, m, d, CalendarId::Iso8601)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_derived(&target, &prototype, date)
            }
            TemporalOp::PlainDateClone => {
                let date = self.plain_date_slot(&first).ok_or(Error::Heap)?;
                self.create_plain_date_intrinsic(date)
            }
            TemporalOp::CheckPlainDateStringBeforeOptions => {
                let text = value_to_string(&first)?;
                let parsed = parse_plain_date_string(&text)
                    .ok_or_else(|| self.throw_range_error("invalid date string", site))?;
                if let Some(cal) = parsed.calendar
                    && CalendarId::from_builtin_str(cal).is_none()
                {
                    return Err(self.throw_range_error(
                        &format!("'{cal}' is not a valid calendar identifier"),
                        site,
                    ));
                }
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::PlainDateFromString => {
                let text = value_to_string(&first)?;
                let date = plain_date_from_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_intrinsic(date)
            }
            TemporalOp::PlainDateFromFields => {
                let fields = self.extract_calendar_fields(
                    &argument(args, 0),
                    &argument(args, 1),
                    &argument(args, 2),
                    &argument(args, 3),
                    site,
                )?;
                let overflow = self.parse_overflow_arg(&argument(args, 4), site)?;
                let date =
                    crate::temporal::iso::date_from_fields(fields, overflow, CalendarId::Iso8601)
                        .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_intrinsic(date)
            }
            TemporalOp::PlainDateCompare => {
                let one = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_date_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                Ok(Word::from_i32(iso_date_compare(one, two)).into())
            }
            TemporalOp::PlainDateEquals => {
                let one = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_date_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                Ok(Word::from_bool(one == two).into())
            }
            TemporalOp::PlainDateWithCalendar => {
                let date = self.require_plain_date(&argument(args, 0), "withCalendar", site)?;
                let cal_arg = argument(args, 1);
                let cal_id = if let Some(other) = self.plain_date_slot(&cal_arg) {
                    other.calendar
                } else if cal_arg.is_string_like() {
                    let text = value_to_string(&cal_arg)?;
                    parse_calendar_identifier(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                } else {
                    return Err(
                        self.throw_type_error("calendar must be a string or Temporal object", site)
                    );
                };
                self.create_plain_date_intrinsic(PlainDate::new_unchecked(
                    date.year, date.month, date.day, cal_id,
                ))
            }
            TemporalOp::PlainDateToString => {
                let date = self.require_plain_date(&argument(args, 0), "toString", site)?;
                let cal_name_arg = argument(args, 1);
                let show = if is_undefined(&cal_name_arg) {
                    ShowCalendarName::Auto
                } else {
                    let text = value_to_string(&cal_name_arg)?;
                    ShowCalendarName::parse(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                Ok(R::text(&format_plain_date(date, show)))
            }
            TemporalOp::PlainDateGet(name) => {
                if name == "valueOf" {
                    return Err(self.throw_type_error(
                        "Temporal.PlainDate.prototype.valueOf must not be called. To compare PlainDate values, use Temporal.PlainDate.compare",
                        site,
                    ));
                }
                let date = self.require_plain_date(&first, name, site)?;
                Ok(match name {
                    "toJSON" => R::text(&format_plain_date(date, ShowCalendarName::Auto)),
                    "calendarId" => R::text(date.calendar.as_str()),
                    "year" => Word::from_i32(date.year).into(),
                    "month" => Word::from_i32(i32::from(date.month)).into(),
                    "monthCode" => R::text(&month_code(date.month)),
                    "day" => Word::from_i32(i32::from(date.day)).into(),
                    "dayOfWeek" => Word::from_i32(i32::from(day_of_week(date))).into(),
                    "dayOfYear" => Word::from_i32(i32::from(day_of_year(date))).into(),
                    "weekOfYear" => Word::from_i32(i32::from(week_of_year(date))).into(),
                    "yearOfWeek" => Word::from_i32(year_of_week(date)).into(),
                    "daysInWeek" => Word::from_i32(7).into(),
                    "daysInMonth" => {
                        Word::from_i32(i32::from(days_in_month(date.year, date.month))).into()
                    }
                    "daysInYear" => Word::from_i32(calendar::days_in_year(date.year)).into(),
                    "monthsInYear" => Word::from_i32(12).into(),
                    "inLeapYear" => Word::from_bool(calendar::is_leap_year(date.year)).into(),
                    "era" | "eraYear" => Word::UNDEFINED.into(),
                    _ => {
                        return Err(Error::Unsupported {
                            offset: site.offset,
                            opcode: "Temporal.PlainDate method",
                        });
                    }
                })
            }
            TemporalOp::PlainDateWith => {
                let current = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let partial = self.extract_calendar_fields(
                    &argument(args, 1),
                    &argument(args, 2),
                    &argument(args, 3),
                    &argument(args, 4),
                    site,
                )?;
                let overflow = self.parse_overflow_arg(&argument(args, 5), site)?;
                let next = plain_date_with(current, partial, overflow)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_intrinsic(next)
            }
            TemporalOp::CheckDurationStringBeforeOptions => {
                let text = value_to_string(&first)?;
                let dur = parse_duration(&text).ok_or_else(|| {
                    self.throw_range_error(
                        &format!("'{text}' is not a valid Duration string"),
                        site,
                    )
                })?;
                if !is_valid_duration(dur) {
                    return Err(self.throw_range_error(
                        "Temporal.Duration properties must be finite and of consistent sign",
                        site,
                    ));
                }
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::CheckDurationFieldsBeforeOptions => {
                let dur = self.extract_duration_fields(args)?;
                if !is_valid_duration(dur) {
                    return Err(self.throw_range_error(
                        "Temporal.Duration properties must be finite and of consistent sign",
                        site,
                    ));
                }
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::PlainDateAddString { subtract } => {
                let date = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let text = value_to_string(&argument(args, 1))?;
                let overflow = self.parse_overflow_arg(&argument(args, 2), site)?;
                let mut dur = parse_duration(&text).ok_or_else(|| {
                    self.throw_range_error(
                        &format!("'{text}' is not a valid Duration string"),
                        site,
                    )
                })?;
                if subtract {
                    dur = dur.negated();
                }
                let date_dur = to_date_duration_record_without_time(dur)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let next = iso_date_add(date, date_dur, overflow)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_intrinsic(next)
            }
            TemporalOp::PlainDateAddFields { subtract } => {
                let date = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let mut dur = self.extract_duration_fields(&args[1..11])?;
                let overflow = self.parse_overflow_arg(&argument(args, 11), site)?;
                if subtract {
                    dur = dur.negated();
                }
                let date_dur = to_date_duration_record_without_time(dur)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let next = iso_date_add(date, date_dur, overflow)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_intrinsic(next)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PlainDateSlots;
    use crate::objects::{ObjectSpace, Value};
    use crate::temporal::{CalendarId, PlainDate};

    #[test]
    fn plain_date_slots_release_dead_entries() {
        let space = ObjectSpace::new();
        let slots = PlainDateSlots::default();
        let keep = space.new_object(None).unwrap();
        let drop_id = space.new_object(None).unwrap();
        let date = PlainDate::new_unchecked(2024, 2, 29, CalendarId::Iso8601);
        slots.set(keep, date);
        slots.set(drop_id, date);
        assert_eq!(slots.len(), 2);

        slots.retain(|id: Value| id == keep);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.get(keep), Some(date));
        assert_eq!(slots.get(drop_id), None);
    }
}
