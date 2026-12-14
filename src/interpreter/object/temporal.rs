// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Realm-owned `Temporal` namespace and `Temporal.PlainDate`.
//!
//! The namespace and the `PlainDate` constructor/prototype are installed per realm,
//! so identity, `new.target` handling and branding are realm-local. Each branded
//! `Temporal.PlainDate` stores its [`crate::temporal::PlainDate`] in a side table
//! keyed by heap object identity and pruned alongside the other realm slot tables.

mod calendars;
mod now;
use calendars::{DateFieldMode, era_field, validated_calendar};
mod partial_date;
mod plain_date_time;
mod zoned_date_time;
use super::*;
use crate::calendar;
use crate::property::Descriptor;
use crate::temporal::duration::{
    DifferenceSettings, DurationRoundOptions, PartialDuration, UnitGroup, difference_plain_date,
    resolve_difference_settings,
};
use crate::temporal::instant::{
    ExactTime, Precision, RoundingMode, TimeUnit, format_instant, parse_rounding_increment,
    to_seconds_string_precision,
};
use crate::temporal::iso::{
    day_of_week, day_of_year, days_in_month, format_plain_date, is_valid_duration, iso_date_add,
    iso_date_compare, month_code, plain_date_with, regulate_iso_time,
    to_date_duration_record_without_time, validate_and_create_plain_date, week_of_year,
    year_of_week,
};
use crate::temporal::parse::{
    parse_calendar_identifier, parse_duration, parse_instant_string, parse_month_code,
    parse_offset_string, parse_plain_date_string, parse_plain_time_string,
    parse_relative_to_string, parse_time_zone_identifier_direct, plain_date_from_string,
};
use crate::temporal::plain_time::PartialTime;
use crate::temporal::{
    CalendarFields, CalendarId, Duration, ErrorKind, Overflow, PlainDate, PlainTime, RelativeTo,
    ShowCalendarName, TemporalCtor, TemporalError, TemporalFrame, TemporalUnit,
    double_to_i64_saturating, double_to_i128_saturating,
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

/// Branded `Temporal.Instant` slots for one realm.
#[derive(Default)]
pub(super) struct InstantSlots(std::cell::RefCell<std::collections::HashMap<Value, ExactTime>>);

impl InstantSlots {
    pub(super) fn get(&self, id: Value) -> Option<ExactTime> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, exact: ExactTime) {
        self.0.borrow_mut().insert(id, exact);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

/// Branded `Temporal.Duration` slots for one realm.
#[derive(Default)]
pub(super) struct DurationSlots(std::cell::RefCell<std::collections::HashMap<Value, Duration>>);

impl DurationSlots {
    pub(super) fn get(&self, id: Value) -> Option<Duration> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, duration: Duration) {
        self.0.borrow_mut().insert(id, duration);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

/// Internal transient `relativeTo` anchor slots (never exposed to script, GC-pruned).
#[derive(Default)]
pub(super) struct RelativeToSlots(std::cell::RefCell<std::collections::HashMap<Value, RelativeTo>>);

impl RelativeToSlots {
    pub(super) fn get(&self, id: Value) -> Option<RelativeTo> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, rel: RelativeTo) {
        self.0.borrow_mut().insert(id, rel);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }
}

/// Branded `Temporal.PlainTime` slots for one realm.
#[derive(Default)]
pub(super) struct PlainTimeSlots(std::cell::RefCell<std::collections::HashMap<Value, PlainTime>>);

impl PlainTimeSlots {
    pub(super) fn get(&self, id: Value) -> Option<PlainTime> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, time: PlainTime) {
        self.0.borrow_mut().insert(id, time);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

/// Unified per-realm slot tables for all branded Temporal types.
#[derive(Default)]
pub(super) struct TemporalSlots {
    pub(super) plain_dates: PlainDateSlots,
    pub(super) instants: InstantSlots,
    pub(super) durations: DurationSlots,
    pub(super) plain_times: PlainTimeSlots,
    plain_date_times: plain_date_time::PlainDateTimeSlots,
    zoned_date_times: zoned_date_time::ZonedDateTimeSlots,
    pub(super) relative_to: RelativeToSlots,
}

impl TemporalSlots {
    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.plain_dates.retain(&mut live);
        self.instants.retain(&mut live);
        self.durations.retain(&mut live);
        self.plain_times.retain(&mut live);
        self.plain_date_times.retain(&mut live);
        self.zoned_date_times.retain(&mut live);
        self.relative_to.retain(&mut live);
    }
}

/// The realm roots the `Temporal` namespace owns.
#[derive(Clone, Copy)]
pub(super) struct TemporalRoots {
    pub(super) partial: [Value; 4],
    pub(super) namespace: Value,
    pub(super) plain_date_prototype: Value,
    pub(super) plain_date_constructor: Value,
    pub(super) instant_prototype: Value,
    pub(super) instant_constructor: Value,
    pub(super) duration_prototype: Value,
    pub(super) duration_constructor: Value,
    pub(super) plain_time_prototype: Value,
    pub(super) plain_time_constructor: Value,
    pub(super) plain_date_time_prototype: Value,
    pub(super) plain_date_time_constructor: Value,
    pub(super) zoned_date_time_prototype: Value,
    pub(super) zoned_date_time_constructor: Value,
}

impl TemporalRoots {
    pub(super) fn values(self) -> impl Iterator<Item = Value> {
        [
            self.namespace,
            self.partial[0],
            self.partial[1],
            self.partial[2],
            self.partial[3],
            self.plain_date_prototype,
            self.plain_date_constructor,
            self.instant_prototype,
            self.instant_constructor,
            self.duration_prototype,
            self.duration_constructor,
            self.plain_time_prototype,
            self.plain_time_constructor,
            self.plain_date_time_prototype,
            self.plain_date_time_constructor,
            self.zoned_date_time_prototype,
            self.zoned_date_time_constructor,
        ]
        .into_iter()
    }
}

const PLAIN_TIME_METHODS: &[&str] = &[
    "add", "subtract", "with", "until", "since", "round", "equals", "toString", "toJSON", "valueOf",
];

const PLAIN_TIME_GETTERS: &[&str] = &[
    "hour",
    "minute",
    "second",
    "millisecond",
    "microsecond",
    "nanosecond",
];

const DURATION_METHODS: &[&str] = &[
    "with",
    "negated",
    "abs",
    "add",
    "subtract",
    "round",
    "total",
    "toString",
    "toJSON",
    "toLocaleString",
    "valueOf",
];

const DURATION_GETTERS: &[&str] = &[
    "years",
    "months",
    "weeks",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "microseconds",
    "nanoseconds",
    "sign",
    "blank",
];

const PLAIN_DATE_METHODS: &[&str] = &[
    "toPlainDateTime",
    "toPlainYearMonth",
    "toPlainMonthDay",
    "toZonedDateTime",
    "withCalendar",
    "add",
    "subtract",
    "until",
    "since",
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

const INSTANT_METHODS: &[&str] = &[
    "add",
    "subtract",
    "until",
    "since",
    "round",
    "equals",
    "toString",
    "toJSON",
    "valueOf",
    "toZonedDateTimeISO",
];

const INSTANT_GETTERS: &[&str] = &["epochMilliseconds", "epochNanoseconds"];

pub(super) fn plain_date_method_arity(name: &str) -> u32 {
    match name {
        "toZonedDateTime" | "withCalendar" | "add" | "subtract" | "until" | "since" | "with"
        | "equals" => 1,
        _ => 0,
    }
}

pub(super) fn instant_method_arity(name: &str) -> u32 {
    match name {
        "add" | "subtract" | "until" | "since" | "round" | "equals" | "toZonedDateTimeISO" => 1,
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
        let now = self.space.new_object(Some(object))?;
        define(namespace, "Now", now, true)?;
        self.define_tag(now, "Temporal.Now")?;
        for name in [
            "instant",
            "timeZoneId",
            "plainDateISO",
            "plainDateTimeISO",
            "plainTimeISO",
            "zonedDateTimeISO",
        ] {
            let f = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(TemporalFrame::Now(name))),
            )?;
            define(now, name, f, true)?;
        }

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

        let instant_prototype = self.space.new_object(Some(object))?;
        let instant_constructor =
            self.dynamic_intrinsic(function, "Instant", HostConstructor::TemporalInstant)?;
        define(namespace, "Instant", instant_constructor, true)?;
        define(instant_constructor, "prototype", instant_prototype, false)?;

        for (name, frame) in [
            ("from", BuiltinFrame::TemporalInstantFrom),
            (
                "fromEpochMilliseconds",
                BuiltinFrame::TemporalInstantFromEpochMilliseconds,
            ),
            (
                "fromEpochNanoseconds",
                BuiltinFrame::TemporalInstantFromEpochNanoseconds,
            ),
            ("compare", BuiltinFrame::TemporalInstantCompare),
        ] {
            let f = self.dynamic_intrinsic(function, name, HostConstructor::Builtin(frame))?;
            define(instant_constructor, name, f, true)?;
        }

        for &name in INSTANT_METHODS {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::TemporalInstantMethod(name)),
            )?;
            define(instant_prototype, name, method, true)?;
        }

        for &name in INSTANT_GETTERS {
            let label = format!("get {name}");
            let getter = self.dynamic_intrinsic(
                function,
                &label,
                HostConstructor::Builtin(BuiltinFrame::TemporalInstantMethod(name)),
            )?;
            self.space.define_own_property(
                instant_prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }

        define(instant_prototype, "constructor", instant_constructor, true)?;
        self.define_tag(instant_prototype, "Temporal.Instant")?;

        let duration_prototype = self.space.new_object(Some(object))?;
        let duration_constructor = self.dynamic_intrinsic(
            function,
            "Duration",
            HostConstructor::Temporal(TemporalCtor::Duration),
        )?;
        define(namespace, "Duration", duration_constructor, true)?;
        define(duration_constructor, "prototype", duration_prototype, false)?;

        for (name, frame) in [
            ("from", TemporalFrame::DurationFrom),
            ("compare", TemporalFrame::DurationCompare),
        ] {
            let f = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(frame)),
            )?;
            define(duration_constructor, name, f, true)?;
        }

        for &name in DURATION_METHODS {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(TemporalFrame::DurationMethod(
                    name,
                ))),
            )?;
            define(duration_prototype, name, method, true)?;
        }

        for &name in DURATION_GETTERS {
            let label = format!("get {name}");
            let getter = self.dynamic_intrinsic(
                function,
                &label,
                HostConstructor::Builtin(BuiltinFrame::Temporal(TemporalFrame::DurationMethod(
                    name,
                ))),
            )?;
            self.space.define_own_property(
                duration_prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }

        define(
            duration_prototype,
            "constructor",
            duration_constructor,
            true,
        )?;
        self.define_tag(duration_prototype, "Temporal.Duration")?;

        let plain_time_prototype = self.space.new_object(Some(object))?;
        let plain_time_constructor = self.dynamic_intrinsic(
            function,
            "PlainTime",
            HostConstructor::Temporal(TemporalCtor::PlainTime),
        )?;
        define(namespace, "PlainTime", plain_time_constructor, true)?;
        define(
            plain_time_constructor,
            "prototype",
            plain_time_prototype,
            false,
        )?;

        for (name, frame) in [
            ("from", TemporalFrame::PlainTimeFrom),
            ("compare", TemporalFrame::PlainTimeCompare),
        ] {
            let f = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(frame)),
            )?;
            define(plain_time_constructor, name, f, true)?;
        }

        for &name in PLAIN_TIME_METHODS {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(TemporalFrame::PlainTimeMethod(
                    name,
                ))),
            )?;
            define(plain_time_prototype, name, method, true)?;
        }

        for &name in PLAIN_TIME_GETTERS {
            let label = format!("get {name}");
            let getter = self.dynamic_intrinsic(
                function,
                &label,
                HostConstructor::Builtin(BuiltinFrame::Temporal(TemporalFrame::PlainTimeMethod(
                    name,
                ))),
            )?;
            self.space.define_own_property(
                plain_time_prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }

        define(
            plain_time_prototype,
            "constructor",
            plain_time_constructor,
            true,
        )?;
        self.define_tag(plain_time_prototype, "Temporal.PlainTime")?;

        let (plain_date_time_prototype, plain_date_time_constructor) =
            self.install_plain_date_time(namespace, object, function)?;
        let (zoned_date_time_prototype, zoned_date_time_constructor) =
            self.install_zoned_date_time(namespace, object, function)?;

        Ok(TemporalRoots {
            partial: self.install_partial_dates(namespace, object, function)?,
            namespace,
            plain_date_prototype: prototype,
            plain_date_constructor: constructor,
            instant_prototype,
            instant_constructor,
            duration_prototype,
            duration_constructor,
            plain_time_prototype,
            plain_time_constructor,
            plain_date_time_prototype,
            plain_date_time_constructor,
            zoned_date_time_prototype,
            zoned_date_time_constructor,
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
            R::Object(object) => self.realm.temporal_slots.plain_dates.get(object.identity()),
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

    fn instant_slot(&self, value: &R) -> Option<ExactTime> {
        match value {
            R::Object(object) => self.realm.temporal_slots.instants.get(object.identity()),
            _ => None,
        }
    }

    fn require_instant(&self, value: &R, member: &str, site: Site<'_>) -> Result<ExactTime, Error> {
        self.instant_slot(value).ok_or_else(|| {
            self.throw_type_error(
                &format!(
                    "Temporal.Instant.prototype.{member} called on value that's not a Instant"
                ),
                site,
            )
        })
    }

    fn duration_slot(&self, value: &R) -> Option<Duration> {
        match value {
            R::Object(object) => self.realm.temporal_slots.durations.get(object.identity()),
            _ => None,
        }
    }

    fn require_duration(&self, value: &R, member: &str, site: Site<'_>) -> Result<Duration, Error> {
        self.duration_slot(value).ok_or_else(|| {
            self.throw_type_error(
                &format!(
                    "Temporal.Duration.prototype.{member} called on value that's not a Duration"
                ),
                site,
            )
        })
    }

    fn plain_time_slot(&self, value: &R) -> Option<PlainTime> {
        match value {
            R::Object(object) => self.realm.temporal_slots.plain_times.get(object.identity()),
            _ => None,
        }
    }

    fn require_plain_time(
        &self,
        value: &R,
        member: &str,
        site: Site<'_>,
    ) -> Result<PlainTime, Error> {
        self.plain_time_slot(value).ok_or_else(|| {
            self.throw_type_error(
                &format!(
                    "Temporal.PlainTime.prototype.{member} called on value that's not a PlainTime"
                ),
                site,
            )
        })
    }

    /// Copy only genuine date/time slots for Intl. This never invokes
    /// conversion hooks, delegates through a Proxy or retains a JS value.
    pub(super) fn temporal_input(
        &self,
        value: &R,
    ) -> Option<crate::intl_date_time_format::temporal::TemporalInput> {
        use crate::intl_date_time_format::temporal::TemporalInput as Input;
        let R::Object(_) = value else { return None };
        self.instant_slot(value)
            .map(|t| Input::Instant(t.0))
            .or_else(|| self.plain_date_slot(value).map(Input::Date))
            .or_else(|| self.plain_time_slot(value).map(Input::Time))
            .or_else(|| self.plain_date_time_slot(value).map(Input::DateTime))
            .or_else(|| self.partial_slot(value).map(Input::Partial))
            .or_else(|| {
                self.zoned_date_time_slot(value)
                    .map(|_| Input::ZonedDateTime)
            })
    }

    fn is_any_temporal_object(&self, value: &R) -> bool {
        self.plain_date_slot(value).is_some()
            || self.instant_slot(value).is_some()
            || self.partial_slot(value).is_some()
            || self.duration_slot(value).is_some()
            || self.plain_time_slot(value).is_some()
            || self.plain_date_time_slot(value).is_some()
            || self.zoned_date_time_slot(value).is_some()
    }

    fn create_plain_time_intrinsic(&self, time: PlainTime) -> Result<R, Error> {
        let prototype = self.realm.prototypes()?.temporal_roots.plain_time_prototype;
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.plain_times.set(id, time);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_plain_time_derived(
        &self,
        target: &R,
        prototype: &R,
        time: PlainTime,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(object) if object.is_proxy() => return Err(proxy::unsupported()),
            R::Object(object) => object.identity(),
            _ => {
                self.realm
                    .constructor_roots(target)?
                    .temporal_roots
                    .plain_time_prototype
            }
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.plain_times.set(id, time);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_duration_intrinsic(&self, duration: Duration) -> Result<R, Error> {
        let prototype = self.realm.prototypes()?.temporal_roots.duration_prototype;
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.durations.set(id, duration);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_duration_derived(
        &self,
        target: &R,
        prototype: &R,
        duration: Duration,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(object) if object.is_proxy() => return Err(proxy::unsupported()),
            R::Object(object) => object.identity(),
            _ => {
                self.realm
                    .constructor_roots(target)?
                    .temporal_roots
                    .duration_prototype
            }
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.durations.set(id, duration);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_relative_to_handle(&self, rel: RelativeTo) -> Result<R, Error> {
        self.realm.collect()?;
        let id = self.realm.space.new_object(None).map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.relative_to.set(id, rel);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn decode_relative_to(&self, value: &R) -> Option<RelativeTo> {
        if is_undefined(value) {
            return None;
        }
        if let Some(pd) = self.plain_date_slot(value) {
            return Some(RelativeTo::Plain(pd));
        }
        if let Some(pdt) = self.plain_date_time_slot(value) {
            return Some(RelativeTo::Plain(pdt.date));
        }
        if let Some(zdt) = self.zoned_date_time_slot(value) {
            return Some(RelativeTo::Zoned(zdt));
        }
        match value {
            R::Object(object) => self.realm.temporal_slots.relative_to.get(object.identity()),
            _ => None,
        }
    }

    fn create_instant_intrinsic(&self, exact: ExactTime) -> Result<R, Error> {
        let prototype = self.realm.prototypes()?.temporal_roots.instant_prototype;
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.instants.set(id, exact);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_instant_derived(
        &self,
        target: &R,
        prototype: &R,
        exact: ExactTime,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(object) if object.is_proxy() => return Err(proxy::unsupported()),
            R::Object(object) => object.identity(),
            _ => {
                self.realm
                    .constructor_roots(target)?
                    .temporal_roots
                    .instant_prototype
            }
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.instants.set(id, exact);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn bigint_to_exact_time(&self, value: &R, site: Site<'_>) -> Result<ExactTime, Error> {
        let R::BigInt(bi) = value else {
            return Err(Error::Heap);
        };
        if bi.bit_length() <= 127
            && let Ok(ns) = bi.to_string().parse::<i128>()
        {
            return ExactTime::from_epoch_nanoseconds(ns)
                .map_err(|err| self.throw_temporal_error(err, site));
        }
        let label = if bi.bit_length() <= 1024 {
            let s = bi.to_string();
            if s.len() > 100 {
                format!("{}…", &s[..99])
            } else {
                s
            }
        } else {
            "The given number of".to_owned()
        };
        Err(self.throw_range_error(
            &format!(
                "{label} epoch nanoseconds is outside of the supported range for Temporal.Instant"
            ),
            site,
        ))
    }

    fn create_plain_date_intrinsic(&self, date: PlainDate) -> Result<R, Error> {
        let prototype = self.realm.prototypes()?.temporal_roots.plain_date_prototype;
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.plain_dates.set(id, date);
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
            _ => {
                self.realm
                    .constructor_roots(target)?
                    .temporal_roots
                    .plain_date_prototype
            }
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.plain_dates.set(id, date);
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

    fn extract_duration_ctor_fields(&self, args: &[R]) -> Result<Duration, Error> {
        // Constructor positional order:
        // 0: years, 1: months, 2: weeks, 3: days, 4: hours,
        // 5: minutes, 6: seconds, 7: milliseconds, 8: microseconds, 9: nanoseconds.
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
            years: i64_field(0)?,
            months: i64_field(1)?,
            weeks: i64_field(2)?,
            days: i64_field(3)?,
            hours: i64_field(4)?,
            minutes: i64_field(5)?,
            seconds: i64_field(6)?,
            milliseconds: i64_field(7)?,
            microseconds: i128_field(8)?,
            nanoseconds: i128_field(9)?,
        })
    }

    fn extract_partial_duration_fields(&self, args: &[R]) -> Result<PartialDuration, Error> {
        // Alphabetical order:
        // 0: days, 1: hours, 2: microseconds, 3: milliseconds, 4: minutes,
        // 5: months, 6: nanoseconds, 7: seconds, 8: weeks, 9: years.
        let opt_i64 = |idx: usize| -> Result<Option<i64>, Error> {
            let v = argument(args, idx);
            if is_undefined(&v) {
                Ok(None)
            } else {
                Ok(Some(double_to_i64_saturating(v.try_to_number()?)))
            }
        };
        let opt_i128 = |idx: usize| -> Result<Option<i128>, Error> {
            let v = argument(args, idx);
            if is_undefined(&v) {
                Ok(None)
            } else {
                Ok(Some(double_to_i128_saturating(v.try_to_number()?)))
            }
        };
        Ok(PartialDuration {
            days: opt_i64(0)?,
            hours: opt_i64(1)?,
            microseconds: opt_i128(2)?,
            milliseconds: opt_i64(3)?,
            minutes: opt_i64(4)?,
            months: opt_i64(5)?,
            nanoseconds: opt_i128(6)?,
            seconds: opt_i64(7)?,
            weeks: opt_i64(8)?,
            years: opt_i64(9)?,
        })
    }

    fn extract_difference_settings(
        &self,
        args: &[R],
        unit_group: UnitGroup,
        fallback_smallest: TemporalUnit,
        smallest_largest_default: TemporalUnit,
        since: bool,
        site: Site<'_>,
    ) -> Result<DifferenceSettings, Error> {
        let largest_arg = argument(args, 0);
        let inc_arg = argument(args, 1);
        let mode_arg = argument(args, 2);
        let smallest_arg = argument(args, 3);

        let largest_str = if is_undefined(&largest_arg) {
            None
        } else {
            Some(value_to_string(&largest_arg)?)
        };
        let inc = if is_undefined(&inc_arg) {
            None
        } else {
            Some(inc_arg.try_to_number()? as u64)
        };
        let mode_str = if is_undefined(&mode_arg) {
            None
        } else {
            Some(value_to_string(&mode_arg)?)
        };
        let smallest_str = if is_undefined(&smallest_arg) {
            None
        } else {
            Some(value_to_string(&smallest_arg)?)
        };

        resolve_difference_settings(
            largest_str.as_deref(),
            inc,
            mode_str.as_deref(),
            smallest_str.as_deref(),
            unit_group,
            fallback_smallest,
            smallest_largest_default,
            since,
        )
        .map_err(|err| self.throw_temporal_error(err, site))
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
            TemporalOp::Now(name) => self.temporal_now(name, &first, site),
            TemporalOp::Partial(op) => self.partial_op(op, args, site),
            TemporalOp::PlainDateTime(op) => self.pdt_op(op, args, site),
            TemporalOp::ZonedDateTime(op) => self.zdt_op(op, args, site),
            TemporalOp::IsPlainDate => {
                Ok(Word::from_bool(self.plain_date_slot(&first).is_some()).into())
            }
            TemporalOp::IsDuration => {
                Ok(Word::from_bool(self.duration_slot(&first).is_some()).into())
            }
            TemporalOp::IsTemporalObject => {
                Ok(Word::from_bool(self.is_any_temporal_object(&first)).into())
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
                let id = CalendarId::from_builtin_str(&text)
                    .ok_or_else(|| self.throw_range_error("invalid calendar ID", site))?;
                Ok(R::text(id.as_str()))
            }
            TemporalOp::CalendarSlot => Ok(self
                .calendar_slot(&first)
                .or_else(|| self.zoned_date_time_slot(&first).map(|z| z.calendar))
                .map_or_else(|| Word::UNDEFINED.into(), |id| R::text(id.as_str()))),
            TemporalOp::HasEra => Ok(Word::from_bool(validated_calendar(&first)?.has_era()).into()),
            TemporalOp::ValidateCalendarIdentifier => {
                if is_undefined(&first) {
                    return Ok(first);
                }
                if let Some(zdt) = self.zoned_date_time_slot(&first) {
                    return Ok(R::text(zdt.calendar.as_str()));
                }
                Ok(R::text(self.calendar_identifier(&first, site)?.as_str()))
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
                let date = validate_and_create_plain_date(y, m, d, validated_calendar(&args[5])?)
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
                let (fields, overflow, id) =
                    self.resolve_date_fields(args, None, DateFieldMode::Complete, site)?;
                let date = crate::temporal::iso::date_from_fields(fields, overflow, id)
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
                let cal_id = if let Some(zdt) = self.zoned_date_time_slot(&cal_arg) {
                    zdt.calendar
                } else {
                    self.calendar_identifier(&cal_arg, site)?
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
                    "year" => Word::from_i32(date.calendar_year()).into(),
                    "month" => Word::from_i32(i32::from(date.month)).into(),
                    "monthCode" => R::text(&month_code(date.month)),
                    "day" => Word::from_i32(i32::from(date.day)).into(),
                    "dayOfWeek" => Word::from_i32(i32::from(day_of_week(date))).into(),
                    "dayOfYear" => Word::from_i32(i32::from(day_of_year(date))).into(),
                    "weekOfYear" | "yearOfWeek" if date.calendar != CalendarId::Iso8601 => {
                        Word::UNDEFINED.into()
                    }
                    "weekOfYear" => Word::from_i32(i32::from(week_of_year(date))).into(),
                    "yearOfWeek" => Word::from_i32(year_of_week(date)).into(),
                    "daysInWeek" => Word::from_i32(7).into(),
                    "daysInMonth" => {
                        Word::from_i32(i32::from(days_in_month(date.year, date.month))).into()
                    }
                    "daysInYear" => Word::from_i32(calendar::days_in_year(date.year)).into(),
                    "monthsInYear" => Word::from_i32(12).into(),
                    "inLeapYear" => Word::from_bool(calendar::is_leap_year(date.year)).into(),
                    "era" | "eraYear" => era_field(date, name),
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
                let (partial, overflow, _) = self.date_fields(&args[1..], None, site)?;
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
            TemporalOp::PlainDateAddDuration { subtract } => {
                let date = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let mut dur = self.duration_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                let overflow = self.parse_overflow_arg(&argument(args, 2), site)?;
                if subtract {
                    dur = dur.negated();
                }
                let date_dur = to_date_duration_record_without_time(dur)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let next = iso_date_add(date, date_dur, overflow)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_date_intrinsic(next)
            }
            TemporalOp::IsInstant => {
                Ok(Word::from_bool(self.instant_slot(&first).is_some()).into())
            }
            TemporalOp::IsNumber => {
                Ok(Word::from_bool(first.as_scalar().is_some_and(Word::is_number)).into())
            }
            TemporalOp::RequireInstant(name) => {
                self.require_instant(&first, name, site)?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::ValidateBigIntExactTime => {
                self.bigint_to_exact_time(&first, site)?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::InstantCreate => {
                let target = argument(args, 0);
                let prototype = argument(args, 1);
                let exact = self.bigint_to_exact_time(&argument(args, 2), site)?;
                self.create_instant_derived(&target, &prototype, exact)
            }
            TemporalOp::InstantClone => {
                let exact = self.instant_slot(&first).ok_or(Error::Heap)?;
                self.create_instant_intrinsic(exact)
            }
            TemporalOp::InstantFromString => {
                if !first.is_string_like() {
                    return Err(self.throw_type_error(
                        "can only convert to Instant from object or string values",
                        site,
                    ));
                }
                let text = value_to_string(&first)?;
                let exact = parse_instant_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_instant_intrinsic(exact)
            }
            TemporalOp::InstantFromEpochMilliseconds => {
                let ms = first.try_to_number()?;
                let exact = ExactTime::from_epoch_milliseconds(ms)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_instant_intrinsic(exact)
            }
            TemporalOp::InstantFromEpochNanoseconds => {
                let exact = self.bigint_to_exact_time(&first, site)?;
                self.create_instant_intrinsic(exact)
            }
            TemporalOp::InstantCompare => {
                let one = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let two = self.instant_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                Ok(Word::from_i32(one.compare(two)).into())
            }
            TemporalOp::InstantEquals => {
                let one = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let two = self.instant_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                Ok(Word::from_bool(one == two).into())
            }
            TemporalOp::InstantGet(name) => {
                if name == "valueOf" {
                    return Err(self.throw_type_error(
                        "Temporal.Instant.prototype.valueOf must not be called. To compare Instant values, use Temporal.Instant.compare",
                        site,
                    ));
                }
                let exact = self.require_instant(&first, name, site)?;
                Ok(match name {
                    "epochMilliseconds" => {
                        Word::from_number_purified(exact.floor_epoch_milliseconds() as f64).into()
                    }
                    "epochNanoseconds" => R::BigInt(std::sync::Arc::new(
                        crate::bigint::BigInt::from_i128(exact.0),
                    )),
                    "toJSON" => R::text(&format_instant(exact, None, Precision::Auto)),
                    _ => {
                        return Err(Error::Unsupported {
                            offset: site.offset,
                            opcode: "Temporal.Instant method",
                        });
                    }
                })
            }
            TemporalOp::InstantAddString { subtract } => {
                let exact = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let text = value_to_string(&argument(args, 1))?;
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
                let next = exact
                    .add_duration(dur, subtract)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_instant_intrinsic(next)
            }
            TemporalOp::InstantAddFields { subtract } => {
                let exact = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let dur = self.extract_duration_fields(&args[1..11])?;
                if !is_valid_duration(dur) {
                    return Err(self.throw_range_error(
                        "Temporal.Duration properties must be finite and of consistent sign",
                        site,
                    ));
                }
                let next = exact
                    .add_duration(dur, subtract)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_instant_intrinsic(next)
            }
            TemporalOp::InstantAddDuration { subtract } => {
                let exact = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let dur = self.duration_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                let next = exact
                    .add_duration(dur, subtract)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_instant_intrinsic(next)
            }
            TemporalOp::ValidateRoundingIncrement => {
                let n = first.try_to_number()?;
                let inc = parse_rounding_increment(n)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::from_number_purified(inc as f64).into())
            }
            TemporalOp::ValidateRoundingMode => {
                if !is_undefined(&first) {
                    let text = value_to_string(&first)?;
                    RoundingMode::parse(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?;
                }
                Ok(first)
            }
            TemporalOp::ValidateUnitSyntax => {
                if !is_undefined(&first) {
                    let text = value_to_string(&first)?;
                    let singular = text.strip_suffix('s').unwrap_or(&text);
                    let known = text == "auto"
                        || matches!(
                            singular,
                            "year"
                                | "month"
                                | "week"
                                | "day"
                                | "hour"
                                | "minute"
                                | "second"
                                | "millisecond"
                                | "microsecond"
                                | "nanosecond"
                        );
                    if !known {
                        return Err(self.throw_range_error("invalid Temporal unit", site));
                    }
                }
                Ok(first)
            }
            TemporalOp::ValidateFractionalSecondDigits => {
                if is_undefined(&first) {
                    return Ok(Word::UNDEFINED.into());
                }
                if first.as_scalar().is_some_and(Word::is_number) {
                    let floored = first.try_to_number()?.floor();
                    if !(0.0..=9.0).contains(&floored) {
                        return Err(self.throw_range_error(
                            &format!(
                                "fractionalSecondDigits must be 'auto' or 0 through 9, not {floored}"
                            ),
                            site,
                        ));
                    }
                    return Ok(Word::from_i32(floored as i32).into());
                }
                let text = value_to_string(&first)?;
                if text != "auto" {
                    return Err(self.throw_range_error(
                        &format!(
                            "fractionalSecondDigits must be 'auto' or 0 through 9, not {text}"
                        ),
                        site,
                    ));
                }
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::InstantRound => {
                let exact = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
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
                let unit = TimeUnit::parse_time_unit(&unit_text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;

                let rounded = exact
                    .round(increment, unit, mode)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_instant_intrinsic(rounded)
            }
            TemporalOp::InstantToString => {
                let exact = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let digits_arg = argument(args, 1);
                let mode_arg = argument(args, 2);
                let unit_arg = argument(args, 3);
                let tz_arg = argument(args, 4);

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
                            "smallestUnit cannot be \"hour\" for Instant.toString",
                            site,
                        ));
                    }
                    Some(unit)
                };
                let tz = if is_undefined(&tz_arg) {
                    None
                } else {
                    Some(self.resolve_time_zone_arg(&tz_arg, site)?)
                };

                let prec = to_seconds_string_precision(smallest_unit, digits);
                let rounded = if prec.precision != Precision::Auto {
                    exact
                        .round(prec.increment, prec.unit, mode)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                } else {
                    exact
                };
                let offset_ns = match tz {
                    None => None,
                    Some(zone) => Some(
                        crate::temporal::zoned_date_time::offset_nanoseconds_for(zone, rounded)
                            .map_err(|err| self.throw_temporal_error(err, site))?,
                    ),
                };
                Ok(R::text(&format_instant(rounded, offset_ns, prec.precision)))
            }
            TemporalOp::InstantDifference { since } => {
                let one = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let two = self.instant_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                let settings = self.extract_difference_settings(
                    &args[2..6],
                    UnitGroup::Time,
                    TemporalUnit::Nanosecond,
                    TemporalUnit::Second,
                    since,
                    site,
                )?;
                let dur = one
                    .difference(two, settings, since)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(dur)
            }
            TemporalOp::PlainDateDifference { since } => {
                let one = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_date_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                let settings = self.extract_difference_settings(
                    &args[2..6],
                    UnitGroup::Date,
                    TemporalUnit::Day,
                    TemporalUnit::Day,
                    since,
                    site,
                )?;
                let dur = difference_plain_date(one, two, settings, since)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(dur)
            }
            TemporalOp::RequireDuration(name) => {
                self.require_duration(&first, name, site)?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::ValidateDurationComponents => {
                let dur = self.extract_duration_ctor_fields(args)?;
                if !is_valid_duration(dur) {
                    return Err(self.throw_range_error(
                        "Temporal.Duration properties must be finite and of consistent sign",
                        site,
                    ));
                }
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::DurationCreate => {
                let target = argument(args, 0);
                let prototype = argument(args, 1);
                let dur = self.extract_duration_ctor_fields(&args[2..12])?;
                if !is_valid_duration(dur) {
                    return Err(self.throw_range_error(
                        "Temporal.Duration properties must be finite and of consistent sign",
                        site,
                    ));
                }
                self.create_duration_derived(&target, &prototype, dur)
            }
            TemporalOp::DurationClone => {
                let dur = self.duration_slot(&first).ok_or(Error::Heap)?;
                self.create_duration_intrinsic(dur)
            }
            TemporalOp::DurationFromString => {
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
                self.create_duration_intrinsic(dur)
            }
            TemporalOp::DurationFromFields => {
                let dur = self.extract_duration_fields(args)?;
                if !is_valid_duration(dur) {
                    return Err(self.throw_range_error(
                        "Temporal.Duration properties must be finite and of consistent sign",
                        site,
                    ));
                }
                self.create_duration_intrinsic(dur)
            }
            TemporalOp::DurationGet(name) => {
                if name == "valueOf" {
                    return Err(self.throw_type_error(
                        "Temporal.Duration.prototype.valueOf must not be called. To compare Duration values, use Temporal.Duration.compare",
                        site,
                    ));
                }
                let dur = self.require_duration(&first, name, site)?;
                match name {
                    "years" => Ok(Word::from_number_purified(dur.years as f64).into()),
                    "months" => Ok(Word::from_number_purified(dur.months as f64).into()),
                    "weeks" => Ok(Word::from_number_purified(dur.weeks as f64).into()),
                    "days" => Ok(Word::from_number_purified(dur.days as f64).into()),
                    "hours" => Ok(Word::from_number_purified(dur.hours as f64).into()),
                    "minutes" => Ok(Word::from_number_purified(dur.minutes as f64).into()),
                    "seconds" => Ok(Word::from_number_purified(dur.seconds as f64).into()),
                    "milliseconds" => {
                        Ok(Word::from_number_purified(dur.milliseconds as f64).into())
                    }
                    "microseconds" => {
                        Ok(Word::from_number_purified(dur.microseconds as f64).into())
                    }
                    "nanoseconds" => Ok(Word::from_number_purified(dur.nanoseconds as f64).into()),
                    "sign" => Ok(Word::from_i32(dur.sign()).into()),
                    "blank" => Ok(Word::from_bool(dur.is_blank()).into()),
                    "negated" => self.create_duration_intrinsic(dur.negated()),
                    "abs" => self.create_duration_intrinsic(dur.abs()),
                    "toJSON" => Ok(R::text(&dur.format_direct(Precision::Auto))),
                    _ => Err(Error::Unsupported {
                        offset: site.offset,
                        opcode: "Temporal.Duration method",
                    }),
                }
            }
            TemporalOp::DurationWith => {
                let dur = self.duration_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let partial = self.extract_partial_duration_fields(&args[1..11])?;
                let next = dur
                    .with_partial(partial)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(next)
            }
            TemporalOp::DurationAdd { subtract } => {
                let dur = self.duration_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let other = self.duration_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                let next = dur
                    .add_duration(other, subtract)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(next)
            }
            TemporalOp::DurationCompare => {
                let one = self.duration_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let two = self.duration_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                let rel = self.decode_relative_to(&argument(args, 2));
                let cmp = Duration::compare(one, two, rel)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::from_i32(cmp).into())
            }
            TemporalOp::DurationRound => {
                let dur = self.duration_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let largest_arg = argument(args, 1);
                let rel_arg = argument(args, 2);
                let inc_arg = argument(args, 3);
                let mode_arg = argument(args, 4);
                let smallest_arg = argument(args, 5);

                let (largest_unit, largest_unit_auto) = if is_undefined(&largest_arg) {
                    (None, false)
                } else {
                    let text = value_to_string(&largest_arg)?;
                    if text == "auto" {
                        (None, true)
                    } else {
                        let u = TemporalUnit::parse(&text)
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        (Some(u), false)
                    }
                };
                let smallest_unit = if is_undefined(&smallest_arg) {
                    None
                } else {
                    let text = value_to_string(&smallest_arg)?;
                    if text == "auto" {
                        return Err(self.throw_range_error("smallestUnit cannot be \"auto\"", site));
                    }
                    Some(
                        TemporalUnit::parse(&text)
                            .map_err(|err| self.throw_temporal_error(err, site))?,
                    )
                };
                let rounding_increment = if is_undefined(&inc_arg) {
                    1_u64
                } else {
                    inc_arg.try_to_number()? as u64
                };
                let rounding_mode = if is_undefined(&mode_arg) {
                    RoundingMode::HalfExpand
                } else {
                    let text = value_to_string(&mode_arg)?;
                    RoundingMode::parse(&text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let relative_to = self.decode_relative_to(&rel_arg);

                let rounded = dur
                    .round(DurationRoundOptions {
                        largest_unit,
                        largest_unit_auto,
                        smallest_unit,
                        rounding_increment,
                        rounding_mode,
                        relative_to,
                    })
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(rounded)
            }
            TemporalOp::DurationTotal => {
                let dur = self.duration_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let rel = self.decode_relative_to(&argument(args, 1));
                let unit_arg = argument(args, 2);
                if is_undefined(&unit_arg) {
                    return Err(self.throw_range_error("'unit' option is required", site));
                }
                let unit_text = value_to_string(&unit_arg)?;
                let unit = TemporalUnit::parse(&unit_text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let total = dur
                    .total(unit, rel)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::from_number_purified(total).into())
            }
            TemporalOp::DurationToString => {
                let dur = self.duration_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let digits_arg = argument(args, 1);
                let mode_arg = argument(args, 2);
                let unit_arg = argument(args, 3);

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
                    if matches!(unit, TimeUnit::Hour | TimeUnit::Minute) {
                        return Err(self.throw_range_error(
                            "smallestUnit must not be \"minute\" or larger",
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
                let formatted = dur
                    .to_string_with_options(prec.precision, prec.increment, temporal_unit, mode)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(R::text(&formatted))
            }
            TemporalOp::ValidateOffsetString => {
                if !first.is_string_like() {
                    return Err(self.throw_type_error("offset must be a string", site));
                }
                let text = value_to_string(&first)?;
                parse_offset_string(&text).map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(first)
            }
            TemporalOp::ValidateTimeZoneIdentifier => {
                let tz = self.resolve_time_zone_arg(&first, site)?;
                Ok(R::text(&tz.id_string()))
            }
            TemporalOp::ResolveRelativeToString => {
                let text = value_to_string(&first)?;
                let rel = parse_relative_to_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_relative_to_handle(rel)
            }
            TemporalOp::ResolveRelativeToFields => {
                // 0: calendar, 1: day, 2: era, 3: eraYear, 4: hour, 5: us, 6: ms, 7: min,
                // 8: month, 9: monthCode, 10: ns, 11: offset, 12: sec, 13: timeZone, 14: year.
                let date_args = [
                    argument(args, 1),
                    argument(args, 8),
                    argument(args, 9),
                    argument(args, 14),
                    Word::UNDEFINED.into(),
                    argument(args, 0),
                    argument(args, 2),
                    argument(args, 3),
                ];
                let (fields, _overflow, cal_id) =
                    self.resolve_date_fields(&date_args, None, DateFieldMode::Complete, site)?;
                let plain_date =
                    crate::temporal::iso::date_from_fields(fields, Overflow::Constrain, cal_id)
                        .map_err(|err| self.throw_temporal_error(err, site))?;

                let time_indices = [4, 7, 12, 6, 5, 10];
                let all_time_undefined = time_indices
                    .iter()
                    .all(|&idx| is_undefined(&argument(args, idx)));
                let time_field = |idx: usize| -> Result<i64, Error> {
                    let v = argument(args, idx);
                    if is_undefined(&v) {
                        Ok(0)
                    } else {
                        Ok(double_to_i64_saturating(v.try_to_number()?))
                    }
                };
                let plain_time = regulate_iso_time(
                    time_field(4)?,
                    time_field(7)?,
                    time_field(12)?,
                    time_field(6)?,
                    time_field(5)?,
                    time_field(10)?,
                    Overflow::Constrain,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;

                let tz_arg = argument(args, 13);
                if is_undefined(&tz_arg) {
                    return self.create_relative_to_handle(RelativeTo::Plain(plain_date));
                }
                let tz_text = value_to_string(&tz_arg)?;
                let time_zone = parse_time_zone_identifier_direct(&tz_text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;

                let off_arg = argument(args, 11);
                let (start_of_day_mode, offset_behaviour, offset_ns) = if !is_undefined(&off_arg) {
                    let off_text = value_to_string(&off_arg)?;
                    let (ns, _) = parse_offset_string(&off_text)
                        .map_err(|err| self.throw_temporal_error(err, site))?;
                    (
                        crate::temporal::zoned_date_time::StartOfDayMode::ExplicitTime,
                        crate::temporal::zoned_date_time::OffsetBehaviour::Option,
                        ns,
                    )
                } else if all_time_undefined {
                    (
                        crate::temporal::zoned_date_time::StartOfDayMode::StartOfDay,
                        crate::temporal::zoned_date_time::OffsetBehaviour::Wall,
                        0,
                    )
                } else {
                    (
                        crate::temporal::zoned_date_time::StartOfDayMode::ExplicitTime,
                        crate::temporal::zoned_date_time::OffsetBehaviour::Wall,
                        0,
                    )
                };
                let exact = crate::temporal::zoned_date_time::interpret_iso_date_time_offset(
                    plain_date,
                    plain_time,
                    start_of_day_mode,
                    offset_behaviour,
                    offset_ns,
                    crate::temporal::zoned_date_time::MatchBehaviour::MatchExactly,
                    time_zone,
                    crate::temporal::zoned_date_time::Disambiguation::Compatible,
                    crate::temporal::zoned_date_time::OffsetDisambiguation::Reject,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;

                self.create_relative_to_handle(RelativeTo::Zoned(
                    crate::temporal::zoned_date_time::ZonedDateTime {
                        exact,
                        time_zone,
                        calendar: cal_id,
                    },
                ))
            }
            TemporalOp::IsPlainTime => {
                Ok(Word::from_bool(self.plain_time_slot(&first).is_some()).into())
            }
            TemporalOp::RequirePlainTime(name) => {
                self.require_plain_time(&first, name, site)?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::ValidatePlainTimeComponents => {
                PlainTime::from_components(
                    argument(args, 0).try_to_number()?,
                    argument(args, 1).try_to_number()?,
                    argument(args, 2).try_to_number()?,
                    argument(args, 3).try_to_number()?,
                    argument(args, 4).try_to_number()?,
                    argument(args, 5).try_to_number()?,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::PlainTimeCreate => {
                let target = argument(args, 0);
                let prototype = argument(args, 1);
                let time = PlainTime::from_components(
                    argument(args, 2).try_to_number()?,
                    argument(args, 3).try_to_number()?,
                    argument(args, 4).try_to_number()?,
                    argument(args, 5).try_to_number()?,
                    argument(args, 6).try_to_number()?,
                    argument(args, 7).try_to_number()?,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_time_derived(&target, &prototype, time)
            }
            TemporalOp::PlainTimeClone => {
                let time = self.plain_time_slot(&first).ok_or(Error::Heap)?;
                self.create_plain_time_intrinsic(time)
            }
            TemporalOp::CheckPlainTimeStringBeforeOptions => {
                let text = value_to_string(&first)?;
                parse_plain_time_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::UNDEFINED.into())
            }
            TemporalOp::PlainTimeFromString => {
                let text = value_to_string(&first)?;
                let time = parse_plain_time_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_time_intrinsic(time)
            }
            TemporalOp::PlainTimeFromFields => {
                let field_or_zero = |idx: usize| -> Result<i64, Error> {
                    let v = argument(args, idx);
                    if is_undefined(&v) {
                        Ok(0)
                    } else {
                        Ok(double_to_i64_saturating(v.try_to_number()?))
                    }
                };
                let overflow = self.parse_overflow_arg(&argument(args, 6), site)?;
                let time = regulate_iso_time(
                    field_or_zero(0)?,
                    field_or_zero(3)?,
                    field_or_zero(5)?,
                    field_or_zero(2)?,
                    field_or_zero(1)?,
                    field_or_zero(4)?,
                    overflow,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_time_intrinsic(time)
            }
            TemporalOp::PlainTimeCompare => {
                let one = self
                    .plain_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                Ok(Word::from_i32(one.compare(two)).into())
            }
            TemporalOp::PlainTimeEquals => {
                let one = self
                    .plain_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                Ok(Word::from_bool(one == two).into())
            }
            TemporalOp::PlainTimeGet(name) => {
                if name == "valueOf" {
                    return Err(self.throw_type_error(
                        "Temporal.PlainTime.prototype.valueOf must not be called. To compare PlainTime values, use Temporal.PlainTime.compare",
                        site,
                    ));
                }
                let time = self.require_plain_time(&first, name, site)?;
                Ok(match name {
                    "hour" => Word::from_i32(i32::from(time.hour)).into(),
                    "minute" => Word::from_i32(i32::from(time.minute)).into(),
                    "second" => Word::from_i32(i32::from(time.second)).into(),
                    "millisecond" => Word::from_i32(i32::from(time.millisecond)).into(),
                    "microsecond" => Word::from_i32(i32::from(time.microsecond)).into(),
                    "nanosecond" => Word::from_i32(i32::from(time.nanosecond)).into(),
                    "toJSON" => R::text(&time.format_time(Precision::Auto)),
                    _ => {
                        return Err(Error::Unsupported {
                            offset: site.offset,
                            opcode: "Temporal.PlainTime method",
                        });
                    }
                })
            }
            TemporalOp::PlainTimeWith => {
                let time = self
                    .plain_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let opt_field = |idx: usize| -> Result<Option<i64>, Error> {
                    let v = argument(args, idx);
                    if is_undefined(&v) {
                        Ok(None)
                    } else {
                        Ok(Some(double_to_i64_saturating(v.try_to_number()?)))
                    }
                };
                let partial = PartialTime {
                    hour: opt_field(1)?,
                    microsecond: opt_field(2)?,
                    millisecond: opt_field(3)?,
                    minute: opt_field(4)?,
                    nanosecond: opt_field(5)?,
                    second: opt_field(6)?,
                };
                let overflow = self.parse_overflow_arg(&argument(args, 7), site)?;
                let next = time
                    .with_partial(partial, overflow)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_time_intrinsic(next)
            }
            TemporalOp::PlainTimeAdd { subtract } => {
                let time = self
                    .plain_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let dur = self.duration_slot(&argument(args, 1)).ok_or(Error::Heap)?;
                let next = time.add_duration(dur, subtract);
                self.create_plain_time_intrinsic(next)
            }
            TemporalOp::PlainTimeDifference { since } => {
                let one = self
                    .plain_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .plain_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                let settings = self.extract_difference_settings(
                    &args[2..6],
                    UnitGroup::Time,
                    TemporalUnit::Nanosecond,
                    TemporalUnit::Hour,
                    since,
                    site,
                )?;
                let dur = one
                    .difference(two, settings, since)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(dur)
            }
            TemporalOp::PlainTimeRound => {
                let time = self
                    .plain_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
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
                let rounded = time
                    .round(increment, unit, mode)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_plain_time_intrinsic(rounded)
            }
            TemporalOp::PlainTimeToString => {
                let time = self
                    .plain_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let digits_arg = argument(args, 1);
                let mode_arg = argument(args, 2);
                let unit_arg = argument(args, 3);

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
                            "smallestUnit cannot be \"hour\" for PlainTime.toString",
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
                Ok(R::text(&time.to_string_with_options(
                    prec.precision,
                    prec.increment,
                    temporal_unit,
                    mode,
                )))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DurationSlots, InstantSlots, PlainDateSlots, PlainTimeSlots};
    use crate::objects::{ObjectSpace, Value};
    use crate::temporal::instant::ExactTime;
    use crate::temporal::{CalendarId, Duration, PlainDate, PlainTime};

    #[test]
    fn plain_time_slots_release_dead_entries() {
        let space = ObjectSpace::new();
        let slots = PlainTimeSlots::default();
        let keep = space.new_object(None).unwrap();
        let drop_id = space.new_object(None).unwrap();
        let time = PlainTime::new_unchecked(12, 34, 56, 789, 123, 456);
        slots.set(keep, time);
        slots.set(drop_id, time);
        assert_eq!(slots.len(), 2);

        slots.retain(|id: Value| id == keep);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.get(keep), Some(time));
        assert_eq!(slots.get(drop_id), None);
    }

    #[test]
    fn duration_slots_release_dead_entries() {
        let space = ObjectSpace::new();
        let slots = DurationSlots::default();
        let keep = space.new_object(None).unwrap();
        let drop_id = space.new_object(None).unwrap();
        let dur = Duration {
            years: 1,
            days: 2,
            nanoseconds: 3,
            ..Duration::default()
        };
        slots.set(keep, dur);
        slots.set(drop_id, dur);
        assert_eq!(slots.len(), 2);

        slots.retain(|id: Value| id == keep);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.get(keep), Some(dur));
        assert_eq!(slots.get(drop_id), None);
    }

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

    #[test]
    fn instant_slots_release_dead_entries() {
        let space = ObjectSpace::new();
        let slots = InstantSlots::default();
        let keep = space.new_object(None).unwrap();
        let drop_id = space.new_object(None).unwrap();
        let exact = ExactTime::from_epoch_nanoseconds(-1).unwrap();
        slots.set(keep, exact);
        slots.set(drop_id, exact);
        assert_eq!(slots.len(), 2);

        slots.retain(|id: Value| id == keep);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.get(keep), Some(exact));
        assert_eq!(slots.get(drop_id), None);
    }
}
