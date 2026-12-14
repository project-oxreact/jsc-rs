// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Per-realm `Temporal.ZonedDateTime` constructor, prototype, slot table, and host operations.

use super::*;
use crate::compiler::temporal::ZdtOp;
use crate::temporal::parse::{
    parse_time_zone_identifier, parse_time_zone_identifier_direct, parse_zoned_date_time_string,
};
use crate::temporal::plain_date_time::PlainDateTime;
use crate::temporal::zoned_date_time::{
    Disambiguation, MatchBehaviour, OffsetBehaviour, OffsetDisambiguation, ShowOffset,
    ShowTimeZoneName, StartOfDayMode, TimeZoneId, TransitionDir, ZdtDiffOp, ZonedDateTime,
    format_offset_nanoseconds, get_epoch_nanoseconds_for, get_start_of_day,
    get_time_zone_transition, interpret_iso_date_time_offset,
};

/// Branded `Temporal.ZonedDateTime` slots for one realm.
#[derive(Default)]
pub(super) struct ZonedDateTimeSlots(
    std::cell::RefCell<std::collections::HashMap<Value, ZonedDateTime>>,
);

impl ZonedDateTimeSlots {
    pub(super) fn get(&self, id: Value) -> Option<ZonedDateTime> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, zdt: ZonedDateTime) {
        self.0.borrow_mut().insert(id, zdt);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}

const ZONED_DATE_TIME_METHODS: &[&str] = &[
    "add",
    "subtract",
    "with",
    "withPlainTime",
    "round",
    "toInstant",
    "toPlainDate",
    "toPlainTime",
    "toPlainDateTime",
    "until",
    "since",
    "equals",
    "toString",
    "toLocaleString",
    "toJSON",
    "valueOf",
    "withTimeZone",
    "withCalendar",
    "startOfDay",
    "getTimeZoneTransition",
];

const ZONED_DATE_TIME_GETTERS: &[&str] = &[
    "calendarId",
    "timeZoneId",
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
    "epochMilliseconds",
    "epochNanoseconds",
    "dayOfWeek",
    "dayOfYear",
    "weekOfYear",
    "yearOfWeek",
    "hoursInDay",
    "daysInWeek",
    "daysInMonth",
    "daysInYear",
    "monthsInYear",
    "inLeapYear",
    "offsetNanoseconds",
    "offset",
];

impl Realm {
    pub(super) fn install_zoned_date_time(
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
            "ZonedDateTime",
            HostConstructor::Temporal(TemporalCtor::ZonedDateTime),
        )?;
        define(namespace, "ZonedDateTime", constructor, true)?;
        define(constructor, "prototype", prototype, false)?;

        for (name, frame) in [
            ("from", TemporalFrame::ZonedDateTimeFrom),
            ("compare", TemporalFrame::ZonedDateTimeCompare),
        ] {
            let f = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(frame)),
            )?;
            define(constructor, name, f, true)?;
        }

        for &name in ZONED_DATE_TIME_METHODS {
            let method = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Temporal(
                    TemporalFrame::ZonedDateTimeMethod(name),
                )),
            )?;
            define(prototype, name, method, true)?;
        }

        for &name in ZONED_DATE_TIME_GETTERS {
            let label = format!("get {name}");
            let getter = self.dynamic_intrinsic(
                function,
                &label,
                HostConstructor::Builtin(BuiltinFrame::Temporal(
                    TemporalFrame::ZonedDateTimeMethod(name),
                )),
            )?;
            self.space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }

        define(prototype, "constructor", constructor, true)?;
        self.define_tag(prototype, "Temporal.ZonedDateTime")?;
        Ok((prototype, constructor))
    }
}

impl Runtime<'_> {
    pub(super) fn zoned_date_time_slot(&self, value: &R) -> Option<ZonedDateTime> {
        match value {
            R::Object(object) => self
                .realm
                .temporal_slots
                .zoned_date_times
                .get(object.identity()),
            _ => None,
        }
    }

    fn require_zoned_date_time(
        &self,
        value: &R,
        member: &str,
        site: Site<'_>,
    ) -> Result<ZonedDateTime, Error> {
        self.zoned_date_time_slot(value).ok_or_else(|| {
            self.throw_type_error(
                &format!(
                    "Temporal.ZonedDateTime.prototype.{member} called on value that's not a ZonedDateTime"
                ),
                site,
            )
        })
    }

    pub(super) fn resolve_time_zone_arg(
        &self,
        value: &R,
        site: Site<'_>,
    ) -> Result<TimeZoneId, Error> {
        if let Some(zdt) = self.zoned_date_time_slot(value) {
            return Ok(zdt.time_zone);
        }
        if !value.is_string_like() {
            return Err(self.throw_type_error("timeZone must be a string or ZonedDateTime", site));
        }
        let text = value_to_string(value)?;
        parse_time_zone_identifier(&text).map_err(|err| self.throw_temporal_error(err, site))
    }

    fn resolve_direct_time_zone_arg(&self, value: &R, site: Site<'_>) -> Result<TimeZoneId, Error> {
        if !value.is_string_like() {
            return Err(self.throw_type_error("timeZone must be a string", site));
        }
        let text = value_to_string(value)?;
        parse_time_zone_identifier_direct(&text).map_err(|err| self.throw_temporal_error(err, site))
    }

    fn resolve_constructor_calendar_arg(
        &self,
        value: &R,
        site: Site<'_>,
    ) -> Result<CalendarId, Error> {
        if is_undefined(value) {
            return Ok(CalendarId::Iso8601);
        }
        if !value.is_string_like() {
            return Err(self.throw_type_error("calendar must be a string", site));
        }
        let text = value_to_string(value)?;
        CalendarId::from_builtin_str(&text)
            .ok_or_else(|| self.throw_range_error(&format!("invalid calendar '{text}'"), site))
    }

    pub(super) fn create_zoned_date_time_intrinsic(&self, zdt: ZonedDateTime) -> Result<R, Error> {
        let prototype = self
            .realm
            .prototypes()?
            .temporal_roots
            .zoned_date_time_prototype;
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.zoned_date_times.set(id, zdt);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn create_zoned_date_time_derived(
        &self,
        target: &R,
        prototype: &R,
        zdt: ZonedDateTime,
    ) -> Result<R, Error> {
        let parent = match prototype {
            R::Object(object) if object.is_proxy() => return Err(proxy::unsupported()),
            R::Object(object) => object.identity(),
            _ => {
                self.realm
                    .constructor_roots(target)?
                    .temporal_roots
                    .zoned_date_time_prototype
            }
        };
        self.realm.collect()?;
        let id = self
            .realm
            .space
            .new_object(Some(parent))
            .map_err(|_| Error::Heap)?;
        self.realm.temporal_slots.zoned_date_times.set(id, zdt);
        Ok(R::Object(self.realm.root(id)?))
    }

    fn parse_disambiguation_arg(&self, value: &R, site: Site<'_>) -> Result<Disambiguation, Error> {
        if is_undefined(value) {
            return Ok(Disambiguation::Compatible);
        }
        let text = value_to_string(value)?;
        Disambiguation::parse(&text).map_err(|err| self.throw_temporal_error(err, site))
    }

    fn parse_offset_disambiguation_arg(
        &self,
        value: &R,
        site: Site<'_>,
    ) -> Result<OffsetDisambiguation, Error> {
        if is_undefined(value) {
            return Ok(OffsetDisambiguation::Reject);
        }
        let text = value_to_string(value)?;
        OffsetDisambiguation::parse(&text).map_err(|err| self.throw_temporal_error(err, site))
    }

    fn zdt_components(&self, args: &[R], site: Site<'_>) -> Result<ZonedDateTime, Error> {
        Ok(ZonedDateTime {
            exact: self.bigint_to_exact_time(&args[0], site)?,
            time_zone: self.resolve_direct_time_zone_arg(&args[1], site)?,
            calendar: self.resolve_constructor_calendar_arg(&args[2], site)?,
        })
    }

    pub(super) fn zdt_op(&self, op: ZdtOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let first = argument(args, 0);
        match op {
            ZdtOp::Is => Ok(Word::from_bool(self.zoned_date_time_slot(&first).is_some()).into()),
            ZdtOp::Require(name) => {
                self.require_zoned_date_time(&first, name, site)?;
                Ok(Word::UNDEFINED.into())
            }
            ZdtOp::TryConstruct => {
                // The intrinsic's prototype is a frozen data property. Keep
                // ToBigInt hooks and arbitrary new.target lookups in the VM.
                let roots = self.realm.prototypes()?.temporal_roots;
                if !matches!(&first, R::Object(o) if o.identity() == roots.zoned_date_time_constructor)
                    || !args[1].is_bigint()
                {
                    return Ok(Word::UNDEFINED.into());
                }
                let zdt = self.zdt_components(&args[1..], site)?;
                self.create_zoned_date_time_intrinsic(zdt)
            }
            ZdtOp::ValidateComponents => {
                self.zdt_components(args, site)?;
                Ok(Word::UNDEFINED.into())
            }
            ZdtOp::Create => {
                let target = argument(args, 0);
                let prototype = argument(args, 1);
                let zdt = self.zdt_components(&args[2..], site)?;
                self.create_zoned_date_time_derived(&target, &prototype, zdt)
            }
            ZdtOp::Clone => {
                let zdt = self.zoned_date_time_slot(&first).ok_or(Error::Heap)?;
                self.create_zoned_date_time_intrinsic(zdt)
            }
            ZdtOp::CheckStringBeforeOptions => {
                let text = value_to_string(&first)?;
                parse_zoned_date_time_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(Word::UNDEFINED.into())
            }
            ZdtOp::FromString => {
                let text = value_to_string(&argument(args, 0))?;
                let parsed = parse_zoned_date_time_string(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let disamb = self.parse_disambiguation_arg(&argument(args, 1), site)?;
                let offset_opt = self.parse_offset_disambiguation_arg(&argument(args, 2), site)?;
                let exact = interpret_iso_date_time_offset(
                    parsed.date,
                    parsed.time,
                    parsed.start_of_day_mode,
                    parsed.offset_behaviour,
                    parsed.offset_ns,
                    parsed.match_behaviour,
                    parsed.time_zone,
                    disamb,
                    offset_opt,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_zoned_date_time_intrinsic(ZonedDateTime {
                    exact,
                    time_zone: parsed.time_zone,
                    calendar: parsed.calendar,
                })
            }
            ZdtOp::FromFields | ZdtOp::With => {
                let base = if op == ZdtOp::With {
                    Some(self.zoned_date_time_slot(&args[18]).ok_or(Error::Heap)?)
                } else {
                    None
                };
                let local = base
                    .map(ZonedDateTime::local_date_time)
                    .transpose()
                    .map_err(|e| self.throw_temporal_error(e, site))?;
                let mode = if base.is_some() {
                    DateFieldMode::Partial
                } else {
                    DateFieldMode::Complete
                };
                // 0: cal, 1: day, 2: era, 3: eraYear, 4: hour, 5: us, 6: ms, 7: min,
                // 8: month, 9: monthCode, 10: ns, 11: offset, 12: sec, 13: tz, 14: year,
                // 15: disambiguation, 16: offsetOption, 17: overflow.
                let date_args = [
                    argument(args, 1),
                    argument(args, 8),
                    argument(args, 9),
                    argument(args, 14),
                    argument(args, 17),
                    argument(args, 0),
                    argument(args, 2),
                    argument(args, 3),
                ];
                let (date_fields, overflow, cal_id) =
                    self.resolve_date_fields(&date_args, None, mode, site)?;
                let plain_date = if let Some(dt) = local {
                    crate::temporal::iso::plain_date_with(dt.date, date_fields, overflow)
                } else {
                    crate::temporal::iso::date_from_fields(date_fields, overflow, cal_id)
                }
                .map_err(|err| self.throw_temporal_error(err, site))?;

                let time = local.map_or(PlainTime::MIDNIGHT, |dt| dt.time);
                let field = |idx: usize, default: i64| -> Result<i64, Error> {
                    let v = argument(args, idx);
                    if is_undefined(&v) {
                        Ok(default)
                    } else {
                        Ok(double_to_i64_saturating(v.try_to_number()?))
                    }
                };
                let plain_time = regulate_iso_time(
                    field(4, time.hour.into())?,
                    field(7, time.minute.into())?,
                    field(12, time.second.into())?,
                    field(6, time.millisecond.into())?,
                    field(5, time.microsecond.into())?,
                    field(10, time.nanosecond.into())?,
                    overflow,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;

                let offset_arg = argument(args, 11);
                let (offset_behaviour, offset_ns) = if is_undefined(&offset_arg) {
                    if let Some(z) = base {
                        (
                            OffsetBehaviour::Option,
                            z.offset_nanoseconds()
                                .map_err(|e| self.throw_temporal_error(e, site))?,
                        )
                    } else {
                        (OffsetBehaviour::Wall, 0_i64)
                    }
                } else {
                    let off_text = value_to_string(&offset_arg)?;
                    let (ns, _) = parse_offset_string(&off_text)
                        .map_err(|err| self.throw_temporal_error(err, site))?;
                    (OffsetBehaviour::Option, ns)
                };

                let time_zone = if let Some(z) = base {
                    z.time_zone
                } else {
                    let tz_text = value_to_string(&args[13])?;
                    parse_time_zone_identifier_direct(&tz_text)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let disamb = self.parse_disambiguation_arg(&argument(args, 15), site)?;
                let offset_opt = if base.is_some() && is_undefined(&args[16]) {
                    OffsetDisambiguation::Prefer
                } else {
                    self.parse_offset_disambiguation_arg(&args[16], site)?
                };

                let exact = interpret_iso_date_time_offset(
                    plain_date,
                    plain_time,
                    StartOfDayMode::ExplicitTime,
                    offset_behaviour,
                    offset_ns,
                    MatchBehaviour::MatchExactly,
                    time_zone,
                    disamb,
                    offset_opt,
                )
                .map_err(|err| self.throw_temporal_error(err, site))?;

                self.create_zoned_date_time_intrinsic(ZonedDateTime {
                    exact,
                    time_zone,
                    calendar: cal_id,
                })
            }
            ZdtOp::Compare => {
                let one = self
                    .zoned_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .zoned_date_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                Ok(Word::from_i32(one.exact.compare(two.exact)).into())
            }
            ZdtOp::Equals => {
                let one = self.require_zoned_date_time(&first, "equals", site)?;
                let Some(two) = self.zoned_date_time_slot(&args[1]) else {
                    return Ok(Word::UNDEFINED.into());
                };
                Ok(Word::from_bool(one.equals(two)).into())
            }
            ZdtOp::CheckCalendarMatch => {
                let one = self
                    .zoned_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .zoned_date_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                if one.calendar != two.calendar {
                    return Err(
                        self.throw_range_error("Temporal.ZonedDateTime calendars must match", site)
                    );
                }
                Ok(Word::UNDEFINED.into())
            }
            ZdtOp::Difference(diff_op) => {
                let one = self
                    .zoned_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let two = self
                    .zoned_date_time_slot(&argument(args, 1))
                    .ok_or(Error::Heap)?;
                let settings = self.extract_difference_settings(
                    &args[2..6],
                    UnitGroup::DateTime,
                    TemporalUnit::Nanosecond,
                    TemporalUnit::Hour,
                    diff_op == ZdtDiffOp::Since,
                    site,
                )?;
                let dur = one
                    .difference(two, settings, diff_op)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_duration_intrinsic(dur)
            }
            ZdtOp::Add(subtract) => {
                let z = self.zoned_date_time_slot(&first).ok_or(Error::Heap)?;
                let dur = self.duration_slot(&args[1]).ok_or(Error::Heap)?;
                let overflow = self.parse_overflow_arg(&args[2], site)?;
                let exact = crate::temporal::duration::add_zoned_with_overflow(
                    z,
                    if subtract { dur.negated() } else { dur },
                    overflow,
                )
                .map_err(|e| self.throw_temporal_error(e, site))?;
                self.create_zoned_date_time_intrinsic(ZonedDateTime { exact, ..z })
            }
            ZdtOp::Round => {
                let z = self.zoned_date_time_slot(&first).ok_or(Error::Heap)?;
                let (inc, unit, mode) = self.date_time_round_options(args, site)?;
                self.create_zoned_date_time_intrinsic(
                    z.round(inc, unit, mode)
                        .map_err(|e| self.throw_temporal_error(e, site))?,
                )
            }
            ZdtOp::WithPlainTime => {
                let z = self.zoned_date_time_slot(&first).ok_or(Error::Heap)?;
                let date = z
                    .local_date_time()
                    .map_err(|e| self.throw_temporal_error(e, site))?
                    .date;
                let exact = if let Some(v) = args.get(1) {
                    let time = self.plain_time_slot(v).ok_or(Error::Heap)?;
                    get_epoch_nanoseconds_for(z.time_zone, date, time, Disambiguation::Compatible)
                } else {
                    get_start_of_day(z.time_zone, date)
                }
                .map_err(|e| self.throw_temporal_error(e, site))?;
                self.create_zoned_date_time_intrinsic(ZonedDateTime { exact, ..z })
            }
            ZdtOp::WithTimeZone => {
                let zdt = self.require_zoned_date_time(&first, "withTimeZone", site)?;
                let tz = self.resolve_time_zone_arg(&argument(args, 1), site)?;
                self.create_zoned_date_time_intrinsic(ZonedDateTime {
                    exact: zdt.exact,
                    time_zone: tz,
                    calendar: zdt.calendar,
                })
            }
            ZdtOp::WithCalendar => {
                let zdt = self.require_zoned_date_time(&first, "withCalendar", site)?;
                let cal_arg = argument(args, 1);
                let cal = if let Some(other) = self.zoned_date_time_slot(&cal_arg) {
                    other.calendar
                } else {
                    self.calendar_identifier(&cal_arg, site)?
                };
                self.create_zoned_date_time_intrinsic(ZonedDateTime {
                    exact: zdt.exact,
                    time_zone: zdt.time_zone,
                    calendar: cal,
                })
            }
            ZdtOp::GetTimeZoneTransition => {
                let zdt = self
                    .zoned_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let dir_text = value_to_string(&argument(args, 1))?;
                let dir = TransitionDir::parse(&dir_text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let next = get_time_zone_transition(zdt, dir)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                match next {
                    Some(transition) => self.create_zoned_date_time_intrinsic(transition),
                    None => Ok(Word::NULL.into()),
                }
            }
            ZdtOp::ValidateDisambiguation => {
                let text = value_to_string(&first)?;
                Disambiguation::parse(&text).map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(first)
            }
            ZdtOp::ValidateOffsetDisambiguation => {
                let text = value_to_string(&first)?;
                OffsetDisambiguation::parse(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(first)
            }
            ZdtOp::ValidateShowOffset => {
                let text = value_to_string(&first)?;
                ShowOffset::parse(&text).map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(first)
            }
            ZdtOp::ValidateShowTimeZoneName => {
                let text = value_to_string(&first)?;
                ShowTimeZoneName::parse(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(first)
            }
            ZdtOp::ValidateShowCalendarName => {
                let text = value_to_string(&first)?;
                ShowCalendarName::parse(&text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(first)
            }
            ZdtOp::ValidateTransitionDirection => {
                let text = value_to_string(&first)?;
                TransitionDir::parse(&text).map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(first)
            }
            ZdtOp::ToString => {
                let zdt = self
                    .zoned_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let show_calendar = if is_undefined(&argument(args, 1)) {
                    ShowCalendarName::Auto
                } else {
                    ShowCalendarName::parse(&value_to_string(&argument(args, 1))?)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let digits = if is_undefined(&argument(args, 2)) {
                    None
                } else {
                    Some(argument(args, 2).try_to_number()? as u8)
                };
                let show_offset = if is_undefined(&argument(args, 3)) {
                    ShowOffset::Auto
                } else {
                    ShowOffset::parse(&value_to_string(&argument(args, 3))?)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let mode = if is_undefined(&argument(args, 4)) {
                    RoundingMode::Trunc
                } else {
                    RoundingMode::parse(&value_to_string(&argument(args, 4))?)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let smallest_unit = if is_undefined(&argument(args, 5)) {
                    None
                } else {
                    let unit = TimeUnit::parse_time_unit(&value_to_string(&argument(args, 5))?)
                        .map_err(|err| self.throw_temporal_error(err, site))?;
                    if unit == TimeUnit::Hour {
                        return Err(self.throw_range_error(
                            "smallestUnit cannot be \"hour\" for ZonedDateTime.toString",
                            site,
                        ));
                    }
                    Some(unit)
                };
                let show_tz = if is_undefined(&argument(args, 6)) {
                    ShowTimeZoneName::Auto
                } else {
                    ShowTimeZoneName::parse(&value_to_string(&argument(args, 6))?)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                };
                let prec = to_seconds_string_precision(smallest_unit, digits);
                let text = zdt
                    .to_string_with_options(
                        show_calendar,
                        show_offset,
                        show_tz,
                        prec.precision,
                        prec.increment,
                        prec.unit,
                        mode,
                    )
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                Ok(R::text(&text))
            }
            ZdtOp::InstantToZonedDateTimeISO => {
                let exact = self.instant_slot(&argument(args, 0)).ok_or(Error::Heap)?;
                let tz = self.resolve_time_zone_arg(&argument(args, 1), site)?;
                self.create_zoned_date_time_intrinsic(ZonedDateTime {
                    exact,
                    time_zone: tz,
                    calendar: CalendarId::Iso8601,
                })
            }
            ZdtOp::FromPlainDateTime => {
                let dt = self
                    .plain_date_time_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let tz_text = value_to_string(&argument(args, 1))?;
                let time_zone = parse_time_zone_identifier_direct(&tz_text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let disamb = self.parse_disambiguation_arg(&argument(args, 2), site)?;
                let exact = get_epoch_nanoseconds_for(time_zone, dt.date, dt.time, disamb)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                self.create_zoned_date_time_intrinsic(ZonedDateTime {
                    exact,
                    time_zone,
                    calendar: dt.date.calendar,
                })
            }
            ZdtOp::FromPlainDate => {
                let date = self
                    .plain_date_slot(&argument(args, 0))
                    .ok_or(Error::Heap)?;
                let tz_text = value_to_string(&argument(args, 1))?;
                let time_zone = parse_time_zone_identifier_direct(&tz_text)
                    .map_err(|err| self.throw_temporal_error(err, site))?;
                let time_arg = argument(args, 2);
                let exact = if is_undefined(&time_arg) {
                    get_start_of_day(time_zone, date)
                        .map_err(|err| self.throw_temporal_error(err, site))?
                } else {
                    let time = self.plain_time_slot(&time_arg).ok_or(Error::Heap)?;
                    let dt = PlainDateTime::from_date_time(date, time)
                        .map_err(|err| self.throw_temporal_error(err, site))?;
                    get_epoch_nanoseconds_for(
                        time_zone,
                        dt.date,
                        dt.time,
                        Disambiguation::Compatible,
                    )
                    .map_err(|err| self.throw_temporal_error(err, site))?
                };
                self.create_zoned_date_time_intrinsic(ZonedDateTime {
                    exact,
                    time_zone,
                    calendar: date.calendar,
                })
            }
            ZdtOp::Get(name) => {
                if name == "valueOf" {
                    return Err(self.throw_type_error(
                        "Temporal.ZonedDateTime.prototype.valueOf must not be called. To compare ZonedDateTime values, use Temporal.ZonedDateTime.compare",
                        site,
                    ));
                }
                let zdt = self.require_zoned_date_time(&first, name, site)?;
                match name {
                    "calendarId" => Ok(R::text(zdt.calendar.as_str())),
                    "timeZoneId" => Ok(R::text(&zdt.time_zone.id_string())),
                    "epochMilliseconds" => Ok(Word::from_number_purified(
                        zdt.exact.floor_epoch_milliseconds() as f64,
                    )
                    .into()),
                    "epochNanoseconds" => Ok(R::BigInt(std::sync::Arc::new(
                        crate::bigint::BigInt::from_i128(zdt.exact.0),
                    ))),
                    "offsetNanoseconds" => {
                        let off = zdt
                            .offset_nanoseconds()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        Ok(Word::from_number_purified(off as f64).into())
                    }
                    "offset" => {
                        let off = zdt
                            .offset_nanoseconds()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        Ok(R::text(&format_offset_nanoseconds(off)))
                    }
                    "hoursInDay" => {
                        let hours = zdt
                            .hours_in_day()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        Ok(Word::from_number_purified(hours).into())
                    }
                    "toInstant" => self.create_instant_intrinsic(zdt.exact),
                    "toPlainDate" => {
                        let local = zdt
                            .local_date_time()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        self.create_plain_date_intrinsic(local.date)
                    }
                    "toPlainTime" => {
                        let local = zdt
                            .local_date_time()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        self.create_plain_time_intrinsic(local.time)
                    }
                    "toPlainDateTime" => {
                        let local = zdt
                            .local_date_time()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        self.create_plain_date_time_intrinsic(local)
                    }
                    "startOfDay" => {
                        let start = zdt
                            .start_of_day()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        self.create_zoned_date_time_intrinsic(start)
                    }
                    "toJSON" => {
                        let text = zdt
                            .to_string_with_options(
                                ShowCalendarName::Auto,
                                ShowOffset::Auto,
                                ShowTimeZoneName::Auto,
                                Precision::Auto,
                                1,
                                TimeUnit::Nanosecond,
                                RoundingMode::Trunc,
                            )
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        Ok(R::text(&text))
                    }
                    _ => {
                        let local = zdt
                            .local_date_time()
                            .map_err(|err| self.throw_temporal_error(err, site))?;
                        let d = local.date;
                        let t = local.time;
                        if let Some(v) = calendar_field(d, name) {
                            return Ok(v);
                        }
                        Ok(match name {
                            "hour" => Word::from_i32(i32::from(t.hour)).into(),
                            "minute" => Word::from_i32(i32::from(t.minute)).into(),
                            "second" => Word::from_i32(i32::from(t.second)).into(),
                            "millisecond" => Word::from_i32(i32::from(t.millisecond)).into(),
                            "microsecond" => Word::from_i32(i32::from(t.microsecond)).into(),
                            "nanosecond" => Word::from_i32(i32::from(t.nanosecond)).into(),
                            _ => {
                                return Err(Error::Unsupported {
                                    offset: site.offset,
                                    opcode: "Temporal.ZonedDateTime method",
                                });
                            }
                        })
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ZonedDateTimeSlots;
    use crate::objects::{ObjectSpace, Value};
    use crate::temporal::CalendarId;
    use crate::temporal::instant::ExactTime;
    use crate::temporal::zoned_date_time::{TimeZoneId, ZonedDateTime};

    #[test]
    fn zoned_date_time_slots_release_dead_entries() {
        let space = ObjectSpace::new();
        let slots = ZonedDateTimeSlots::default();
        let live_id = space.new_object(None).expect("live object");
        let dead_id = space.new_object(None).expect("dead object");
        let zdt = ZonedDateTime {
            exact: ExactTime(0),
            time_zone: TimeZoneId::from_offset_ns(0),
            calendar: CalendarId::Iso8601,
        };
        slots.set(live_id, zdt);
        slots.set(dead_id, zdt);
        assert_eq!(slots.len(), 2);

        slots.retain(|id: Value| id == live_id);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.get(live_id), Some(zdt));
        assert_eq!(slots.get(dead_id), None);
    }
}
