// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Per-realm `Temporal.PlainDateTime` constructor, prototype, slot table, and host operations.

use super::*;
use crate::compiler::temporal::PdtOp;
use crate::temporal::parse::parse_plain_date_time_string;
use crate::temporal::plain_date_time::{DateTimeDiffOp, PlainDateTime};

/// Branded `Temporal.PlainDateTime` slots for one realm.
#[derive(Default)]
pub(super) struct PlainDateTimeSlots(
    std::cell::RefCell<std::collections::HashMap<Value, PlainDateTime>>,
);

impl PlainDateTimeSlots {
    pub(super) fn get(&self, id: Value) -> Option<PlainDateTime> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, dt: PlainDateTime) {
        self.0.borrow_mut().insert(id, dt);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

const PLAIN_DATE_TIME_METHODS: &[&str] = &[
    "with",
    "withPlainTime",
    "withCalendar",
    "add",
    "subtract",
    "until",
    "since",
    "round",
    "equals",
    "toString",
    "toJSON",
    "valueOf",
    "toPlainDate",
    "toPlainTime",
];

const PLAIN_DATE_TIME_GETTERS: &[&str] = &[
    "calendarId",
    "era",
    "eraYear",
    "year",
    "month",
    "monthCode",
    "day",
    "hour",
    "minute",
    "second",
    "millisecond",
    "microsecond",
    "nanosecond",
    "dayOfWeek",
    "dayOfYear",
    "weekOfYear",
    "yearOfWeek",
    "daysInWeek",
    "daysInMonth",
    "daysInYear",
    "monthsInYear",
    "inLeapYear",
];

impl Realm {
    pub(super) fn install_plain_date_time(
        self: &Rc<Self>,
        namespace: Value,
        object: Value,
        function: Value,
    ) -> Result<(Value, Value), ObjError> {
        let define = |owner: Value, name: &str, value: Value, mutable: bool| {
            self.space.define_own_property(
                owner,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };

        let prototype = self.space.new_object(Some(object))?;
        let constructor = self.dynamic_intrinsic(
            function,
            "PlainDateTime",
            HostConstructor::Temporal(TemporalCtor::PlainDateTime),
        )?;
        define(namespace, "PlainDateTime", constructor, true)?;
        define(constructor, "prototype", prototype, false)?;

        for (name, frame) in [
            ("from", TemporalFrame::PlainDateTimeFrom),
            ("compare", TemporalFrame::PlainDateTimeCompare),
        ] {
            let f = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(frame)),
            )?;
            define(constructor, name, f, true)?;
        }

        for &name in PLAIN_DATE_TIME_METHODS {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(
                    TemporalFrame::PlainDateTimeMethod(name),
                )),
            )?;
            define(prototype, name, method, true)?;
        }

        for &name in PLAIN_DATE_TIME_GETTERS {
            let label = format!("get {name}");
            let getter = self.dynamic_intrinsic(
                function,
                &label,
                HostConstructor::Builtin(BuiltinFrame::Temporal(
                    TemporalFrame::PlainDateTimeMethod(name),
                )),
            )?;
            self.space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }

        define(prototype, "constructor", constructor, true)?;
        self.define_tag(prototype, "Temporal.PlainDateTime")?;
        Ok((prototype, constructor))
    }
}

impl Runtime<'_> {
    pub(super) fn plain_date_time_slot(&self, value: &R) -> Option<PlainDateTime> {
        match value {
            R::Object(object) => self
                .realm
                .temporal_slots
                .plain_date_times
                .get(object.identity()),
            _ => None,
        }
    }

    fn require_plain_date_time(
        &self,
        value: &R,
        member: &str,
        site: Site<'_>,
    ) -> Result<PlainDateTime, Error> {
        self.plain_date_time_slot(value).ok_or_else(|| {
            self.throw_type_error(
                &format!(
                    "Temporal.PlainDateTime.prototype.{member} called on value that's not a PlainDateTime"
                ),
                site,
            )
        })
    }

    pub(super) fn create_plain_date_time_intrinsic(&self, dt: PlainDateTime) -> Result<R, Error> {
        let prototype = self
            .realm
            .prototypes()?
            .temporal_roots
            .plain_date_time_prototype;
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.plain_date_times.set(id, dt);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_plain_date_time_derived(
        &self,
        target: &R,
        prototype: &R,
        dt: PlainDateTime,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(object) if object.is_proxy() => return Err(proxy::unsupported()),
            R::Object(object) => object.identity(),
            _ => {
                self.realm
                    .constructor_roots(target)?
                    .temporal_roots
                    .plain_date_time_prototype
            }
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.plain_date_times.set(id, dt);
        Ok(R::Object(self.realm.root(id)?))
    }

    pub(super) fn pdt_op(&self, op: PdtOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let first = argument(args, 0);
        match op {
            PdtOp::Is => Ok(Word::from_bool(self.plain_date_time_slot(&first).is_some()).into()),
            PdtOp::Require(name) => {
                self.require_plain_date_time(&first, name, site)?;
                Ok(Word::UNDEFINED.into())
            }
            PdtOp::ValidateComponents => {
                PlainDateTime::from_components(
                    [
                        argument(args, 0).try_to_number()?,
                        argument(args, 1).try_to_number()?,
                        argument(args, 2).try_to_number()?,
                    ],
                    [
                        argument(args, 3).try_to_number()?,
                        argument(args, 4).try_to_number()?,
                        argument(args, 5).try_to_number()?,
                        argument(args, 6).try_to_number()?,
                        argument(args, 7).try_to_number()?,
                        argument(args, 8).try_to_number()?,
                    ],
                    CalendarId::Iso8601,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::UNDEFINED.into())
            }
            PdtOp::Create => {
                let target = argument(args, 0);
                let prototype = argument(args, 1);
                let dt = PlainDateTime::from_components(
                    [
                        argument(args, 2).try_to_number()?,
                        argument(args, 3).try_to_number()?,
                        argument(args, 4).try_to_number()?,
                    ],
                    [
                        argument(args, 5).try_to_number()?,
                        argument(args, 6).try_to_number()?,
                        argument(args, 7).try_to_number()?,
                        argument(args, 8).try_to_number()?,
                        argument(args, 9).try_to_number()?,
                        argument(args, 10).try_to_number()?,
                    ],
                    CalendarId::Iso8601,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_derived(&target, &prototype, dt)
            }
            PdtOp::Clone => {
                let dt = self.plain_date_time_slot(&first).ok_or(Error::Heap)?;
                self.create_plain_date_time_intrinsic(dt)
            }
            PdtOp::FromPlainDate => {
                let date = self.plain_date_slot(&first).ok_or(Error::Heap)?;
                let time = if args.len() > 1 {
                    self.plain_time_slot(&argument(args, 1))
                        .ok_or(Error::Heap)?
                } else {
                    PlainTime::MIDNIGHT
                };
                let dt = PlainDateTime::from_date_time(date, time)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_intrinsic(dt)
            }
            PdtOp::ToPlainDate => {
                let dt = self.require_plain_date_time(&first, "toPlainDate", site)?;
                self.create_plain_date_intrinsic(dt.date)
            }
            PdtOp::ToPlainTime => {
                let dt = self.require_plain_date_time(&first, "toPlainTime", site)?;
                self.create_plain_time_intrinsic(dt.time)
            }
            PdtOp::CheckStringBeforeOptions => {
                let text = value_to_string(&first)?;
                parse_plain_date_time_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::UNDEFINED.into())
            }
            PdtOp::FromString => {
                let text = value_to_string(&first)?;
                let dt = parse_plain_date_time_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_intrinsic(dt)
            }
            PdtOp::FromFields => {
                // 0: day, 1: hour, 2: us, 3: ms, 4: min, 5: month, 6: monthCode, 7: ns, 8: sec, 9: year, 10: overflow.
                let date_fields = self.extract_calendar_fields(
                    &argument(args, 0),
                    &argument(args, 5),
                    &argument(args, 6),
                    &argument(args, 9),
                    site,
                )?;
                let field_or_zero = |idx: usize| -> Result<i64, Error> {
                    let v = argument(args, idx);
                    if is_undefined(&v) {
                        Ok(0)
                    } else {
                        Ok(double_to_i64_saturating(v.try_to_number()?))
                    }
                };
                let time_fields = [
                    field_or_zero(1)?,
                    field_or_zero(4)?,
                    field_or_zero(8)?,
                    field_or_zero(3)?,
                    field_or_zero(2)?,
                    field_or_zero(7)?,
                ];
                let overflow = self.parse_overflow_arg(&argument(args, 10), site)?;
                let dt = PlainDateTime::from_fields(
                    date_fields,
                    time_fields,
                    overflow,
                    CalendarId::Iso8601,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_intrinsic(dt)
            }
            PdtOp::Compare => {
                let one = self
                    .plain_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_date_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                Ok(Word::from_i32(one.compare(two)).into())
            }
            PdtOp::Equals => {
                let one = self
                    .plain_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_date_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                Ok(Word::from_bool(one == two).into())
            }
            PdtOp::WithCalendar => {
                let dt = self.require_plain_date_time(&first, "withCalendar", site)?;
                let cal_arg = argument(args, 1);
                let cal_id = if let Some(other) = self.plain_date_slot(&cal_arg) {
                    other.calendar
                } else if let Some(other) = self.plain_date_time_slot(&cal_arg) {
                    other.date.calendar
                } else if cal_arg.is_string_like() {
                    let text = value_to_string(&cal_arg)?;
                    parse_calendar_identifier(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                } else {
                    return Err(
                        self.throw_type_error("calendar must be a string or Temporal object", site)
                    );
                };
                self.create_plain_date_time_intrinsic(dt.with_calendar(cal_id))
            }
            PdtOp::WithPlainTime => {
                let dt = self.plain_date_time_slot(&first).ok_or(Error::Heap)?;
                let time = if args.len() > 1 {
                    Some(
                        self.plain_time_slot(&argument(args, 1))
                            .ok_or(Error::Heap)?,
                    )
                } else {
                    None
                };
                let next = dt
                    .with_plain_time(time)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_intrinsic(next)
            }
            PdtOp::Get(name) => {
                if name == "valueOf" {
                    return Err(self.throw_type_error(
                        "Temporal.PlainDateTime.prototype.valueOf must not be called. To compare PlainDateTime values, use Temporal.PlainDateTime.compare",
                        site,
                    ));
                }
                let dt = self.require_plain_date_time(&first, name, site)?;
                let d = dt.date;
                let t = dt.time;
                Ok(match name {
                    "toJSON" => R::text(&dt.format(Precision::Auto, ShowCalendarName::Auto)),
                    "calendarId" => R::text(d.calendar.as_str()),
                    "year" => Word::from_i32(d.year).into(),
                    "month" => Word::from_i32(i32::from(d.month)).into(),
                    "monthCode" => R::text(&month_code(d.month)),
                    "day" => Word::from_i32(i32::from(d.day)).into(),
                    "hour" => Word::from_i32(i32::from(t.hour)).into(),
                    "minute" => Word::from_i32(i32::from(t.minute)).into(),
                    "second" => Word::from_i32(i32::from(t.second)).into(),
                    "millisecond" => Word::from_i32(i32::from(t.millisecond)).into(),
                    "microsecond" => Word::from_i32(i32::from(t.microsecond)).into(),
                    "nanosecond" => Word::from_i32(i32::from(t.nanosecond)).into(),
                    "dayOfWeek" => Word::from_i32(i32::from(day_of_week(d))).into(),
                    "dayOfYear" => Word::from_i32(i32::from(day_of_year(d))).into(),
                    "weekOfYear" => Word::from_i32(i32::from(week_of_year(d))).into(),
                    "yearOfWeek" => Word::from_i32(year_of_week(d)).into(),
                    "daysInWeek" => Word::from_i32(7).into(),
                    "daysInMonth" => {
                        Word::from_i32(i32::from(days_in_month(d.year, d.month))).into()
                    }
                    "daysInYear" => Word::from_i32(calendar::days_in_year(d.year)).into(),
                    "monthsInYear" => Word::from_i32(12).into(),
                    "inLeapYear" => Word::from_bool(calendar::is_leap_year(d.year)).into(),
                    "era" | "eraYear" => Word::UNDEFINED.into(),
                    _ => {
                        return Err(Error::Unsupported {
                            offset: site.offset,
                            opcode: "Temporal.PlainDateTime method",
                        });
                    }
                })
            }
            PdtOp::With => {
                let dt = self.plain_date_time_slot(&first).ok_or(Error::Heap)?;
                // 1: day, 2: hour, 3: us, 4: ms, 5: min, 6: month, 7: monthCode, 8: ns, 9: sec, 10: year, 11: overflow.
                let date_partial = self.extract_calendar_fields(
                    &argument(args, 1),
                    &argument(args, 6),
                    &argument(args, 7),
                    &argument(args, 10),
                    site,
                )?;
                let opt_field = |idx: usize| -> Result<Option<i64>, Error> {
                    let v = argument(args, idx);
                    if is_undefined(&v) {
                        Ok(None)
                    } else {
                        Ok(Some(double_to_i64_saturating(v.try_to_number()?)))
                    }
                };
                let time_partial = PartialTime {
                    hour: opt_field(2)?,
                    microsecond: opt_field(3)?,
                    millisecond: opt_field(4)?,
                    minute: opt_field(5)?,
                    nanosecond: opt_field(8)?,
                    second: opt_field(9)?,
                };
                let overflow = self.parse_overflow_arg(&argument(args, 11), site)?;
                let next = dt
                    .with_partial(date_partial, time_partial, overflow)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_intrinsic(next)
            }
            PdtOp::Add(add_op) => {
                let dt = self.plain_date_time_slot(&first).ok_or(Error::Heap)?;
                let dur = self.duration_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                let overflow = self.parse_overflow_arg(&argument(args, 2), site)?;
                let next = dt
                    .add_duration(dur, overflow, add_op)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_intrinsic(next)
            }
            PdtOp::Difference(diff_op) => {
                let one = self.plain_date_time_slot(&first).ok_or(Error::Heap)?;
                let two = self
                    .plain_date_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                let settings = self.extract_difference_settings(
                    &args[2..6],
                    UnitGroup::DateTime,
                    TemporalUnit::Nanosecond,
                    TemporalUnit::Day,
                    diff_op == DateTimeDiffOp::Since,
                    site,
                )?;
                let dur = one
                    .difference(two, settings, diff_op)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(dur)
            }
            PdtOp::Round => {
                let dt = self.plain_date_time_slot(&first).ok_or(Error::Heap)?;
                let inc_arg = argument(args, 1);
                let mode_arg = argument(args, 2);
                let unit_arg = argument(args, 3);

                let increment = if is_undefined(&inc_arg) {
                    1_u64
                } else {
                    inc_arg.try_to_number()? as u64
                };
                let mode = if is_undefined(&mode_arg) {
                    RoundingMode::HalfExpand
                } else {
                    let text = value_to_string(&mode_arg)?;
                    RoundingMode::parse(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                if is_undefined(&unit_arg) {
                    return Err(self.throw_range_error("'smallestUnit' option is required", site));
                }
                let unit_text = value_to_string(&unit_arg)?;
                if unit_text == "auto" {
                    return Err(self.throw_range_error("smallestUnit cannot be \"auto\"", site));
                }
                let unit = TemporalUnit::parse(&unit_text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let rounded = dt
                    .round(increment, unit, mode)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_time_intrinsic(rounded)
            }
            PdtOp::ToString => {
                let dt = self.plain_date_time_slot(&first).ok_or(Error::Heap)?;
                let cal_arg = argument(args, 1);
                let digits_arg = argument(args, 2);
                let mode_arg = argument(args, 3);
                let unit_arg = argument(args, 4);

                let show_cal = if is_undefined(&cal_arg) {
                    ShowCalendarName::Auto
                } else {
                    let text = value_to_string(&cal_arg)?;
                    ShowCalendarName::parse(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let digits = if is_undefined(&digits_arg) {
                    None
                } else {
                    Some(digits_arg.try_to_number()? as u8)
                };
                let mode = if is_undefined(&mode_arg) {
                    RoundingMode::Trunc
                } else {
                    let text = value_to_string(&mode_arg)?;
                    RoundingMode::parse(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let smallest_unit = if is_undefined(&unit_arg) {
                    None
                } else {
                    let text = value_to_string(&unit_arg)?;
                    let unit = TimeUnit::parse_time_unit(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?;
                    if unit == TimeUnit::Hour {
                        return Err(self.throw_range_error(
                            "smallestUnit cannot be \"hour\" for PlainDateTime.toString",
                            site,
                        ));
                    }
                    Some(unit)
                };
                let prec = to_seconds_string_precision(smallest_unit, digits);
                let temporal_unit = match prec.unit {
                    TimeUnit::Hour => TemporalUnit::Hour,
                    TimeUnit::Minute => TemporalUnit::Minute,
                    TimeUnit::Second => TemporalUnit::Second,
                    TimeUnit::Millisecond => TemporalUnit::Millisecond,
                    TimeUnit::Microsecond => TemporalUnit::Microsecond,
                    TimeUnit::Nanosecond => TemporalUnit::Nanosecond,
                };
                let formatted = dt
                    .to_string_with_options(
                        show_cal,
                        prec.precision,
                        prec.increment,
                        temporal_unit,
                        mode,
                    )
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(R::text(&formatted))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PlainDateTimeSlots;
    use crate::objects::{ObjectSpace, Value};
    use crate::temporal::plain_date_time::PlainDateTime;
    use crate::temporal::{CalendarId, PlainDate, PlainTime};

    #[test]
    fn plain_date_time_slots_release_dead_entries() {
        let space = ObjectSpace::new();
        let slots = PlainDateTimeSlots::default();
        let keep = space.new_object(None).expect("keep object");
        let drop_id = space.new_object(None).expect("drop object");
        let dt = PlainDateTime::from_date_time(
            PlainDate::new_unchecked(2024, 2, 29, CalendarId::Iso8601),
            PlainTime::new_unchecked(12, 34, 56, 789, 123, 456),
        )
        .expect("valid PlainDateTime");
        slots.set(keep, dt);
        slots.set(drop_id, dt);
        assert_eq!(slots.len(), 2);

        slots.retain(|id: Value| id == keep);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.get(keep), Some(dt));
        assert_eq!(slots.get(drop_id), None);
    }
}
