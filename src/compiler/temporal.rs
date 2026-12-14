// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! `Temporal.PlainDate` intrinsic frames use the caller's stack, budget and exception handlers.
//!
//! All observable property reads, conversions (`ToNumber`, `ToPrimitive`, `ToString`),
//! `new.target.prototype` lookups, and user hooks execute inside VM frames in TC39 / WebKit
//! order. Pure ISO 8601 calendar arithmetic and string parsing live in [`crate::temporal`].

use crate::compiler::builtins::Host;
use crate::compiler::conversion::Hint;
use crate::compiler::*;
use crate::compiler::{Compiler, Register, RuntimeValue, Word, opcode};
use crate::interpreter::{Callee, FIRST_ARGUMENT};
use crate::temporal::TemporalFrame;

mod calendar;
use calendar::DateFields;
mod partial_date;
pub(crate) use partial_date::{PartialFrame, PartialOp};
mod plain_date_time;
pub(crate) use plain_date_time::PdtOp;
mod zoned_date_time;
pub(crate) use zoned_date_time::ZdtOp;

/// Host operations invoked by Temporal intrinsic frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TemporalOp {
    Now(&'static str),
    Partial(PartialOp),
    PlainDateTime(PdtOp),
    ZonedDateTime(ZdtOp),
    IsPlainDate,
    IsDuration,
    IsTemporalObject,
    IsObject,
    IsString,
    RequirePlainDate(&'static str),
    ValidateOptionsObject(&'static str),
    ToIntegerWithTruncation(&'static str),
    ToPositiveIntegerWithTruncation(&'static str),
    ToIntegerIfIntegral,
    ParseMonthCode,
    CalendarSlot,
    HasEra,
    ValidateConstructorCalendar,
    ValidateCalendarIdentifier,
    ValidateOverflow,
    ValidatePlainDateComponents,
    PlainDateCreate,
    PlainDateClone,
    CheckPlainDateStringBeforeOptions,
    PlainDateFromString,
    TryDateBag,
    PlainDateFromFields,
    PlainDateCompare,
    PlainDateEquals,
    PlainDateWithCalendar,
    PlainDateToString,
    PlainDateGet(&'static str),
    PlainDateWith,
    CheckDurationStringBeforeOptions,
    CheckDurationFieldsBeforeOptions,
    PlainDateAddString { subtract: bool },
    PlainDateAddFields { subtract: bool },
    PlainDateAddDuration { subtract: bool },
    IsInstant,
    IsNumber,
    RequireInstant(&'static str),
    ValidateBigIntExactTime,
    InstantCreate,
    InstantClone,
    InstantFromString,
    InstantFromEpochMilliseconds,
    InstantFromEpochNanoseconds,
    InstantCompare,
    InstantEquals,
    InstantGet(&'static str),
    InstantAddString { subtract: bool },
    InstantAddFields { subtract: bool },
    InstantAddDuration { subtract: bool },
    ValidateRoundingIncrement,
    ValidateRoundingMode,
    ValidateUnitSyntax,
    ValidateFractionalSecondDigits,
    InstantRound,
    InstantToString,
    InstantDifference { since: bool },
    PlainDateDifference { since: bool },
    RequireDuration(&'static str),
    ValidateDurationComponents,
    DurationCreate,
    DurationClone,
    DurationFromString,
    DurationFromFields,
    DurationGet(&'static str),
    DurationWith,
    DurationAdd { subtract: bool },
    DurationCompare,
    DurationRound,
    DurationTotal,
    DurationToString,
    ValidateOffsetString,
    ValidateTimeZoneIdentifier,
    ResolveRelativeToString,
    ResolveRelativeToFields,
    IsPlainTime,
    RequirePlainTime(&'static str),
    ValidatePlainTimeComponents,
    PlainTimeCreate,
    PlainTimeClone,
    CheckPlainTimeStringBeforeOptions,
    PlainTimeFromString,
    PlainTimeFromFields,
    PlainTimeCompare,
    PlainTimeEquals,
    PlainTimeGet(&'static str),
    PlainTimeWith,
    PlainTimeAdd { subtract: bool },
    PlainTimeDifference { since: bool },
    PlainTimeRound,
    PlainTimeToString,
}

const TIME_KEYS: [&str; 6] = [
    "hour",
    "microsecond",
    "millisecond",
    "minute",
    "nanosecond",
    "second",
];

const DURATION_KEYS: [&str; 10] = [
    "days",
    "hours",
    "microseconds",
    "milliseconds",
    "minutes",
    "months",
    "nanoseconds",
    "seconds",
    "weeks",
    "years",
];

impl Compiler<'_> {
    fn temporal_host(&mut self, op: TemporalOp, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::Temporal(op)), args, (0, 0), false)
    }

    /// Validates `options` is undefined or an Object and reads `Get(options, "overflow")`.
    fn temporal_read_overflow(
        &mut self,
        options: i32,
        not_object_msg: &'static str,
    ) -> Result<i32> {
        self.temporal_host(
            TemporalOp::ValidateOptionsObject(not_object_msg),
            &[options],
        )?;
        let overflow = self.local()?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(overflow, undefined)?;

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[options], (0, 0), false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], done)?;

        let key = self.constant(RuntimeValue::text("overflow"))?;
        let raw = self.get_member((options, key))?;
        let raw_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(raw_undef)], done)?;

        let prim = self.primitive(raw, (0, 0), Hint::String)?;
        let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
        let validated = self.temporal_host(TemporalOp::ValidateOverflow, &[text])?;
        self.mov(overflow, validated)?;

        self.out.bind(done)?;
        Ok(overflow)
    }

    /// PrepareCalendarFields reads calendar-specific fields alphabetically.
    fn temporal_read_date_fields(
        &mut self,
        obj: i32,
        read_day: bool,
        calendar: i32,
    ) -> Result<DateFields> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let flag_false = self.constant(Word::from_bool(false))?;
        let flag_true = self.constant(Word::from_bool(true))?;
        let any_present = self.local()?;
        self.mov(any_present, flag_false)?;

        // day (~to-positive-integer-with-truncation~)
        let day = self.local()?;
        self.mov(day, undefined)?;
        if read_day {
            let key = self.constant(RuntimeValue::text("day"))?;
            let raw = self.get_member((obj, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(raw)?;
            let val = self.temporal_host(
                TemporalOp::ToPositiveIntegerWithTruncation("day must be positive and finite"),
                &[num],
            )?;
            self.mov(day, val)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
        }

        let era = self.read_date_era(obj, calendar, any_present)?;

        // month (~to-positive-integer-with-truncation~)
        let month = self.local()?;
        self.mov(month, undefined)?;
        {
            let key = self.constant(RuntimeValue::text("month"))?;
            let raw = self.get_member((obj, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(raw)?;
            let val = self.temporal_host(
                TemporalOp::ToPositiveIntegerWithTruncation("month must be positive and finite"),
                &[num],
            )?;
            self.mov(month, val)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
        }

        // monthCode (~to-month-code~)
        let month_code = self.local()?;
        self.mov(month_code, undefined)?;
        {
            let key = self.constant(RuntimeValue::text("monthCode"))?;
            let raw = self.get_member((obj, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let parsed = self.temporal_host(TemporalOp::ParseMonthCode, &[prim])?;
            self.mov(month_code, parsed)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
        }

        // year (~to-integer-with-truncation~)
        let year = self.local()?;
        self.mov(year, undefined)?;
        {
            let key = self.constant(RuntimeValue::text("year"))?;
            let raw = self.get_member((obj, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(raw)?;
            let val = self.temporal_host(
                TemporalOp::ToIntegerWithTruncation("year must be finite"),
                &[num],
            )?;
            self.mov(year, val)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
        }

        Ok(DateFields {
            values: [day, month, month_code, year],
            era,
            any: any_present,
        })
    }

    /// `ToTemporalDate(item, options)`.
    fn temporal_to_plain_date(&mut self, item: i32, options: Option<i32>) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        let not_plain_date = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        // Fast path: item is already a Temporal.PlainDate.
        let is_pd = self.temporal_host(TemporalOp::IsPlainDate, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pd)], not_plain_date)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let cloned = self.temporal_host(TemporalOp::PlainDateClone, &[item])?;
        self.mov(result, cloned)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: item is a Temporal.PlainDateTime.
        self.out.bind(not_plain_date)?;
        let not_pdt = self.out.new_label();
        let is_pdt = self.temporal_host(TemporalOp::PlainDateTime(PdtOp::Is), &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pdt)], not_pdt)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_pdt =
            self.temporal_host(TemporalOp::PlainDateTime(PdtOp::ToPlainDate), &[item])?;
        self.mov(result, from_pdt)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: item is a Temporal.ZonedDateTime.
        self.out.bind(not_pdt)?;
        let not_zdt = self.out.new_label();
        let is_zdt = self.temporal_host(TemporalOp::ZonedDateTime(ZdtOp::Is), &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_zdt)], not_zdt)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_zdt = self.temporal_host(
            TemporalOp::ZonedDateTime(ZdtOp::Get("toPlainDate")),
            &[item],
        )?;
        self.mov(result, from_zdt)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Property bag object path.
        self.out.bind(not_zdt)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;

        let calendar = self.calendar_for_bag(item)?;
        let DateFields {
            values: [day, month, month_code, year],
            era: [era, era_year],
            ..
        } = self.temporal_read_date_fields(item, true, calendar)?;

        // Steps 2.f-2.g: GetOptionsObject + GetTemporalOverflowOption.
        let overflow = if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options must be an object")?
        } else {
            self.constant(Word::UNDEFINED)?
        };

        // Steps 2.h-2.i: CalendarDateFromFields + CreateTemporalDate.
        let from_fields = self.temporal_host(
            TemporalOp::PlainDateFromFields,
            &[
                day, month, month_code, year, overflow, calendar, era, era_year,
            ],
        )?;
        self.mov(result, from_fields)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // String path.
        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        self.temporal_host(TemporalOp::CheckPlainDateStringBeforeOptions, &[item])?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_str = self.temporal_host(TemporalOp::PlainDateFromString, &[item])?;
        self.mov(result, from_str)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Invalid item primitive.
        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "can only convert to PlainDate from object or string values",
        )?;

        self.out.bind(done)?;
        Ok(result)
    }

    /// `new Temporal.PlainDate(isoYear, isoMonth, isoDay, calendar?)`.
    pub(in crate::compiler) fn temporal_plain_date_construct(
        &mut self,
        count: u8,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let zero = self.constant(Word::from_i32(0))?;

        let y = if count > 0 {
            let num = self.numeric_input(first)?;
            self.temporal_host(
                TemporalOp::ToIntegerWithTruncation(
                    "Temporal.PlainDate year property must be finite",
                ),
                &[num],
            )?
        } else {
            zero
        };
        let m = if count > 1 {
            let num = self.numeric_input(first + 1)?;
            self.temporal_host(
                TemporalOp::ToIntegerWithTruncation(
                    "Temporal.PlainDate month property must be finite",
                ),
                &[num],
            )?
        } else {
            zero
        };
        let d = if count > 2 {
            let num = self.numeric_input(first + 2)?;
            self.temporal_host(
                TemporalOp::ToIntegerWithTruncation(
                    "Temporal.PlainDate day property must be finite",
                ),
                &[num],
            )?
        } else {
            zero
        };
        let calendar = if count > 3 {
            self.temporal_host(TemporalOp::ValidateConstructorCalendar, &[first + 3])?
        } else {
            self.constant(Word::UNDEFINED)?
        };
        self.temporal_host(TemporalOp::ValidatePlainDateComponents, &[y, m, d])?;
        let prototype = self.iterator_member(target, "prototype")?;
        let object = self.temporal_host(
            TemporalOp::PlainDateCreate,
            &[target, prototype, y, m, d, calendar],
        )?;
        Ok((object, usize::from(count)))
    }

    /// `Temporal.PlainDate(...)` without `new`.
    pub(in crate::compiler) fn temporal_plain_date_call(&mut self) -> Result<(i32, usize)> {
        self.throw_error(
            "TypeError",
            "calling PlainDate constructor without new is invalid",
        )?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    /// `Temporal.PlainDate.from(item, options?)`.
    pub(in crate::compiler) fn temporal_plain_date_from(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let result = self.temporal_host(TemporalOp::TryDateBag, &[first, first + 1])?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(result)], done)?;
        let converted = self.temporal_to_plain_date(first, Some(first + 1))?;
        self.mov(result, converted)?;
        self.out.bind(done)?;
        Ok((result, 2))
    }

    /// `Temporal.PlainDate.compare(one, two)`.
    pub(in crate::compiler) fn temporal_plain_date_compare(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let one = self.temporal_to_plain_date(first, None)?;
        let two = self.temporal_to_plain_date(first + 1, None)?;
        let cmp = self.temporal_host(TemporalOp::PlainDateCompare, &[one, two])?;
        Ok((cmp, 2))
    }

    /// `Temporal.PlainDate.prototype.add` and `subtract`.
    fn temporal_plain_date_add_or_subtract(
        &mut self,
        name: &'static str,
        subtract: bool,
        first: i32,
    ) -> Result<(i32, usize)> {
        self.temporal_host(TemporalOp::RequirePlainDate(name), &[first - 1])?;
        self.temporal_date_add(
            first,
            TemporalOp::PlainDateAddFields { subtract },
            TemporalOp::PlainDateAddString { subtract },
            TemporalOp::PlainDateAddDuration { subtract },
        )
    }

    // Read and validate a duration before evaluating the overflow option.
    // The target type applies its unit restrictions after the option read.
    fn temporal_date_add(
        &mut self,
        first: i32,
        fields: TemporalOp,
        string: TemporalOp,
        branded: TemporalOp,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let dur_arg = first;
        let opts_arg = first + 1;

        let result = self.local()?;
        let done = self.out.new_label();
        let not_duration = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        // Branded Temporal.Duration fast path (no property reads).
        let is_dur = self.temporal_host(TemporalOp::IsDuration, &[dur_arg])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_dur)], not_duration)?;
        let overflow = self
            .temporal_read_overflow(opts_arg, "options argument is not an object or undefined")?;
        let added = self.temporal_host(branded, &[receiver, dur_arg, overflow])?;
        self.mov(result, added)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Object duration-like path.
        self.out.bind(not_duration)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[dur_arg])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let flag_false = self.constant(Word::from_bool(false))?;
        let flag_true = self.constant(Word::from_bool(true))?;
        let any_present = self.local()?;
        self.mov(any_present, flag_false)?;

        let mut field_regs = [0_i32; 10];
        for (idx, key_name) in DURATION_KEYS.iter().enumerate() {
            let slot = self.local()?;
            self.mov(slot, undefined)?;
            let key = self.constant(RuntimeValue::text(key_name))?;
            let raw = self.get_member((dur_arg, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(raw)?;
            let integral = self.temporal_host(TemporalOp::ToIntegerIfIntegral, &[num])?;
            self.mov(slot, integral)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
            field_regs[idx] = slot;
        }

        let has_any = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(any_present)], has_any)?;
        self.throw_error(
            "TypeError",
            "Object must contain at least one Temporal.Duration property",
        )?;
        self.out.bind(has_any)?;

        self.temporal_host(TemporalOp::CheckDurationFieldsBeforeOptions, &field_regs)?;
        let overflow = self
            .temporal_read_overflow(opts_arg, "options argument is not an object or undefined")?;
        let call_args = [
            receiver,
            field_regs[0],
            field_regs[1],
            field_regs[2],
            field_regs[3],
            field_regs[4],
            field_regs[5],
            field_regs[6],
            field_regs[7],
            field_regs[8],
            field_regs[9],
            overflow,
        ];
        let added = self.temporal_host(fields, &call_args)?;
        self.mov(result, added)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // String duration path.
        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[dur_arg])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        self.temporal_host(TemporalOp::CheckDurationStringBeforeOptions, &[dur_arg])?;
        let overflow = self
            .temporal_read_overflow(opts_arg, "options argument is not an object or undefined")?;
        let added = self.temporal_host(string, &[receiver, dur_arg, overflow])?;
        self.mov(result, added)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Neither object nor string.
        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "can only convert to Duration from object or string values",
        )?;

        self.out.bind(done)?;
        Ok((result, 2))
    }

    /// `Temporal.PlainDate.prototype.with(temporalDateLike, options?)`.
    fn temporal_plain_date_with(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let bag = first;
        let opts_arg = first + 1;

        self.temporal_host(TemporalOp::RequirePlainDate("with"), &[receiver])?;

        // IsPartialTemporalObject(bag).
        let bad_partial = self.out.new_label();
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[bag])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], bad_partial)?;
        let is_pd = self.temporal_host(TemporalOp::IsTemporalObject, &[bag])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_pd)], bad_partial)?;

        let cal_key = self.constant(RuntimeValue::text("calendar"))?;
        let cal_val = self.get_member((bag, cal_key))?;
        let cal_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[cal_val], (0, 0), false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(cal_undef)], bad_partial)?;

        let tz_key = self.constant(RuntimeValue::text("timeZone"))?;
        let tz_val = self.get_member((bag, tz_key))?;
        let tz_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[tz_val], (0, 0), false)?;
        let partial_ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(tz_undef)], partial_ok)?;

        self.out.bind(bad_partial)?;
        self.throw_error(
            "TypeError",
            "First argument to Temporal.PlainDate.prototype.with must be a partial Temporal object",
        )?;

        self.out.bind(partial_ok)?;
        let calendar = self.temporal_host(TemporalOp::CalendarSlot, &[receiver])?;
        let DateFields {
            values: [day, month, month_code, year],
            era: [era, era_year],
            any: any_present,
        } = self.temporal_read_date_fields(bag, true, calendar)?;
        let has_any = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(any_present)], has_any)?;
        self.throw_error(
            "TypeError",
            "Object must contain at least one Temporal date property",
        )?;
        self.out.bind(has_any)?;

        let overflow = self
            .temporal_read_overflow(opts_arg, "options argument is not an object or undefined")?;
        let result = self.temporal_host(
            TemporalOp::PlainDateWith,
            &[
                receiver, day, month, month_code, year, overflow, calendar, era, era_year,
            ],
        )?;
        Ok((result, 2))
    }

    /// `Temporal.PlainDate.prototype.toString(options?)`.
    fn temporal_plain_date_to_string(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let opts_arg = first;

        self.temporal_host(TemporalOp::RequirePlainDate("toString"), &[receiver])?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;

        let cal_name = self.temporal_calendar_name(opts_arg)?;
        let formatted = self.temporal_host(TemporalOp::PlainDateToString, &[receiver, cal_name])?;
        Ok((formatted, 1))
    }

    fn temporal_calendar_name(&mut self, opts_arg: i32) -> Result<i32> {
        let cal_name = self.local()?;
        let undefined = self.constant(Word::UNDEFINED)?;
        self.mov(cal_name, undefined)?;

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], done)?;

        let key = self.constant(RuntimeValue::text("calendarName"))?;
        let raw = self.get_member((opts_arg, key))?;
        let raw_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(raw_undef)], done)?;
        let prim = self.primitive(raw, (0, 0), Hint::String)?;
        let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
        self.mov(cal_name, text)?;

        self.out.bind(done)?;
        Ok(cal_name)
    }

    /// Reads `GetDifferenceSettings` options in alphabetical order:
    /// `largestUnit`, `roundingIncrement`, `roundingMode`, `smallestUnit`.
    fn temporal_read_difference_options(&mut self, opts_arg: i32) -> Result<[i32; 4]> {
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let largest_reg = self.local()?;
        let inc_reg = self.local()?;
        let mode_reg = self.local()?;
        let smallest_reg = self.local()?;
        for reg in [largest_reg, inc_reg, mode_reg, smallest_reg] {
            self.mov(reg, undefined)?;
        }

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], done)?;

        {
            let key = self.constant(RuntimeValue::text("largestUnit"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(largest_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingIncrement"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = self.numeric_input(raw)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingIncrement, &[num])?;
            self.mov(inc_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingMode"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingMode, &[text])?;
            self.mov(mode_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("smallestUnit"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(smallest_reg, validated)?;
            self.out.bind(skip)?;
        }

        self.out.bind(done)?;
        Ok([largest_reg, inc_reg, mode_reg, smallest_reg])
    }

    /// `Temporal.PlainDate.prototype.until` and `since`.
    fn temporal_plain_date_diff(
        &mut self,
        name: &'static str,
        since: bool,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        self.temporal_host(TemporalOp::RequirePlainDate(name), &[receiver])?;
        let other = self.temporal_to_plain_date(first, None)?;
        let [largest, inc, mode, smallest] = self.temporal_read_difference_options(first + 1)?;
        let dur = self.temporal_host(
            TemporalOp::PlainDateDifference { since },
            &[receiver, other, largest, inc, mode, smallest],
        )?;
        Ok((dur, 2))
    }

    /// One `Temporal.PlainDate.prototype` method or getter.
    pub(in crate::compiler) fn temporal_plain_date_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "toLocaleString" => {
                self.temporal_host(TemporalOp::RequirePlainDate(name), &[receiver])?;
                self.temporal_locale(receiver)
            }
            "add" => self.temporal_plain_date_add_or_subtract("add", false, first),
            "subtract" => self.temporal_plain_date_add_or_subtract("subtract", true, first),
            "until" => self.temporal_plain_date_diff("until", false, first),
            "since" => self.temporal_plain_date_diff("since", true, first),
            "with" => self.temporal_plain_date_with(first),
            "toString" => self.temporal_plain_date_to_string(first),
            "equals" => {
                self.temporal_host(TemporalOp::RequirePlainDate("equals"), &[receiver])?;
                let other = self.temporal_to_plain_date(first, None)?;
                let eq = self.temporal_host(TemporalOp::PlainDateEquals, &[receiver, other])?;
                Ok((eq, 1))
            }
            "toPlainDateTime" => self.temporal_plain_date_to_plain_date_time(first),
            "toZonedDateTime" => self.temporal_pd_to_zoned_date_time(first),
            "toPlainYearMonth" | "toPlainMonthDay" => {
                use crate::temporal::partial_date::PartialKind::*;
                let kind = if name == "toPlainYearMonth" {
                    YearMonth
                } else {
                    MonthDay
                };
                Ok((
                    self.temporal_host(
                        TemporalOp::Partial(PartialOp::FromDate(kind)),
                        &[receiver],
                    )?,
                    0,
                ))
            }
            "withCalendar" => {
                let res =
                    self.temporal_host(TemporalOp::PlainDateWithCalendar, &[receiver, first])?;
                Ok((res, 1))
            }
            _ => {
                let value = self.temporal_host(TemporalOp::PlainDateGet(name), &[receiver])?;
                Ok((value, 0))
            }
        }
    }

    /// `ToTemporalInstant(item)`.
    fn temporal_to_instant(&mut self, item: i32) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        let not_instant = self.out.new_label();
        let not_object = self.out.new_label();

        let is_inst = self.temporal_host(TemporalOp::IsInstant, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_inst)], not_instant)?;
        let cloned = self.temporal_host(TemporalOp::InstantClone, &[item])?;
        self.mov(result, cloned)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: branded ZonedDateTime.
        self.out.bind(not_instant)?;
        let not_zdt = self.out.new_label();
        let is_zdt = self.temporal_host(TemporalOp::ZonedDateTime(ZdtOp::Is), &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_zdt)], not_zdt)?;
        let from_zdt =
            self.temporal_host(TemporalOp::ZonedDateTime(ZdtOp::Get("toInstant")), &[item])?;
        self.mov(result, from_zdt)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_zdt)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;
        let prim = self.primitive(item, (0, 0), Hint::String)?;
        let from_prim = self.temporal_host(TemporalOp::InstantFromString, &[prim])?;
        self.mov(result, from_prim)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_object)?;
        let from_str = self.temporal_host(TemporalOp::InstantFromString, &[item])?;
        self.mov(result, from_str)?;

        self.out.bind(done)?;
        Ok(result)
    }

    /// `ToBigInt(value)` in a VM frame.
    fn temporal_to_bigint(&mut self, value: i32) -> Result<i32> {
        let prim = self.primitive(value, (0, 0), Hint::Number)?;
        self.emit_call(Callee::Host(Host::ToBigInt), &[prim], (0, 0), false)
    }

    /// `new Temporal.Instant(epochNanoseconds)`.
    pub(in crate::compiler) fn temporal_instant_construct(&mut self) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let bi = self.temporal_to_bigint(first)?;
        self.temporal_host(TemporalOp::ValidateBigIntExactTime, &[bi])?;
        let prototype = self.iterator_member(target, "prototype")?;
        let object = self.temporal_host(TemporalOp::InstantCreate, &[target, prototype, bi])?;
        Ok((object, 1))
    }

    /// `Temporal.Instant(...)` without `new`.
    pub(in crate::compiler) fn temporal_instant_call(&mut self) -> Result<(i32, usize)> {
        self.throw_error(
            "TypeError",
            "calling Instant constructor without new is invalid",
        )?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    /// `Temporal.Instant.from(item)`.
    pub(in crate::compiler) fn temporal_instant_from(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let result = self.temporal_to_instant(first)?;
        Ok((result, 1))
    }

    /// `Temporal.Instant.fromEpochMilliseconds(epochMilliseconds)`.
    pub(in crate::compiler) fn temporal_instant_from_epoch_ms(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let num = self.numeric_input(first)?;
        let result = self.temporal_host(TemporalOp::InstantFromEpochMilliseconds, &[num])?;
        Ok((result, 1))
    }

    /// `Temporal.Instant.fromEpochNanoseconds(epochNanoseconds)`.
    pub(in crate::compiler) fn temporal_instant_from_epoch_ns(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let bi = self.temporal_to_bigint(first)?;
        let result = self.temporal_host(TemporalOp::InstantFromEpochNanoseconds, &[bi])?;
        Ok((result, 1))
    }

    /// `Temporal.Instant.compare(one, two)`.
    pub(in crate::compiler) fn temporal_instant_compare(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let one = self.temporal_to_instant(first)?;
        let two = self.temporal_to_instant(first + 1)?;
        let cmp = self.temporal_host(TemporalOp::InstantCompare, &[one, two])?;
        Ok((cmp, 2))
    }

    /// `Temporal.Instant.prototype.add` and `subtract`.
    fn temporal_instant_add_or_subtract(
        &mut self,
        name: &'static str,
        subtract: bool,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let dur_arg = first;

        self.temporal_host(TemporalOp::RequireInstant(name), &[receiver])?;

        let result = self.local()?;
        let done = self.out.new_label();
        let not_duration = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        let is_dur = self.temporal_host(TemporalOp::IsDuration, &[dur_arg])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_dur)], not_duration)?;
        let added = self.temporal_host(
            TemporalOp::InstantAddDuration { subtract },
            &[receiver, dur_arg],
        )?;
        self.mov(result, added)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_duration)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[dur_arg])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let flag_false = self.constant(Word::from_bool(false))?;
        let flag_true = self.constant(Word::from_bool(true))?;
        let any_present = self.local()?;
        self.mov(any_present, flag_false)?;

        let mut field_regs = [0_i32; 10];
        for (idx, key_name) in DURATION_KEYS.iter().enumerate() {
            let slot = self.local()?;
            self.mov(slot, undefined)?;
            let key = self.constant(RuntimeValue::text(key_name))?;
            let raw = self.get_member((dur_arg, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(raw)?;
            let integral = self.temporal_host(TemporalOp::ToIntegerIfIntegral, &[num])?;
            self.mov(slot, integral)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
            field_regs[idx] = slot;
        }

        let has_any = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(any_present)], has_any)?;
        self.throw_error(
            "TypeError",
            "Object must contain at least one Temporal.Duration property",
        )?;
        self.out.bind(has_any)?;

        let call_args = [
            receiver,
            field_regs[0],
            field_regs[1],
            field_regs[2],
            field_regs[3],
            field_regs[4],
            field_regs[5],
            field_regs[6],
            field_regs[7],
            field_regs[8],
            field_regs[9],
        ];
        let added = self.temporal_host(TemporalOp::InstantAddFields { subtract }, &call_args)?;
        self.mov(result, added)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[dur_arg])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        let added = self.temporal_host(
            TemporalOp::InstantAddString { subtract },
            &[receiver, dur_arg],
        )?;
        self.mov(result, added)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "can only convert to Duration from object or string values",
        )?;

        self.out.bind(done)?;
        Ok((result, 1))
    }

    /// `Temporal.Instant.prototype.round(roundTo)`.
    fn temporal_instant_round(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let round_to = first;

        self.temporal_host(TemporalOp::RequireInstant("round"), &[receiver])?;

        let is_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[round_to], (0, 0), false)?;
        let not_undef = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], not_undef)?;
        self.throw_error(
            "TypeError",
            "Temporal.Instant.prototype.round requires a roundTo option",
        )?;
        self.out.bind(not_undef)?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let inc_reg = self.local()?;
        let mode_reg = self.local()?;
        let unit_reg = self.local()?;
        self.mov(inc_reg, undefined)?;
        self.mov(mode_reg, undefined)?;
        self.mov(unit_reg, undefined)?;

        let is_str = self.temporal_host(TemporalOp::IsString, &[round_to])?;
        let obj_path = self.out.new_label();
        let do_round = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], obj_path)?;
        self.mov(unit_reg, round_to)?;
        self.out.branch(opcode("op_jmp"), &[], do_round)?;

        self.out.bind(obj_path)?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[round_to],
        )?;

        // Alphabetical order: roundingIncrement, roundingMode, smallestUnit.
        {
            let key = self.constant(RuntimeValue::text("roundingIncrement"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = self.numeric_input(raw)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingIncrement, &[num])?;
            self.mov(inc_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingMode"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingMode, &[text])?;
            self.mov(mode_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("smallestUnit"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            self.mov(unit_reg, text)?;
            self.out.bind(skip)?;
        }

        self.out.bind(do_round)?;
        let rounded = self.temporal_host(
            TemporalOp::InstantRound,
            &[receiver, inc_reg, mode_reg, unit_reg],
        )?;
        Ok((rounded, 1))
    }

    /// `Temporal.Instant.prototype.toString(options?)`.
    fn temporal_instant_to_string(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let opts_arg = first;

        self.temporal_host(TemporalOp::RequireInstant("toString"), &[receiver])?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let digits_reg = self.local()?;
        let mode_reg = self.local()?;
        let unit_reg = self.local()?;
        let tz_reg = self.local()?;
        self.mov(digits_reg, undefined)?;
        self.mov(mode_reg, undefined)?;
        self.mov(unit_reg, undefined)?;
        self.mov(tz_reg, undefined)?;

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let format_label = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], format_label)?;

        // Alphabetical order: fractionalSecondDigits, roundingMode, smallestUnit, timeZone.
        {
            let key = self.constant(RuntimeValue::text("fractionalSecondDigits"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let is_num = self.temporal_host(TemporalOp::IsNumber, &[raw])?;
            let val_reg = self.local()?;
            let str_path = self.out.new_label();
            let check_digits = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(is_num)], str_path)?;
            self.mov(val_reg, raw)?;
            self.out.branch(opcode("op_jmp"), &[], check_digits)?;
            self.out.bind(str_path)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            self.mov(val_reg, text)?;
            self.out.bind(check_digits)?;
            let validated =
                self.temporal_host(TemporalOp::ValidateFractionalSecondDigits, &[val_reg])?;
            self.mov(digits_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingMode"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingMode, &[text])?;
            self.mov(mode_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("smallestUnit"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(unit_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("timeZone"))?;
            let raw = self.get_member((opts_arg, key))?;
            self.mov(tz_reg, raw)?;
        }

        self.out.bind(format_label)?;
        let formatted = self.temporal_host(
            TemporalOp::InstantToString,
            &[receiver, digits_reg, mode_reg, unit_reg, tz_reg],
        )?;
        Ok((formatted, 1))
    }

    /// `Temporal.Instant.prototype.until` and `since`.
    fn temporal_instant_diff(
        &mut self,
        name: &'static str,
        since: bool,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        self.temporal_host(TemporalOp::RequireInstant(name), &[receiver])?;
        let other = self.temporal_to_instant(first)?;
        let [largest, inc, mode, smallest] = self.temporal_read_difference_options(first + 1)?;
        let dur = self.temporal_host(
            TemporalOp::InstantDifference { since },
            &[receiver, other, largest, inc, mode, smallest],
        )?;
        Ok((dur, 2))
    }

    /// One `Temporal.Instant.prototype` method or getter.
    pub(in crate::compiler) fn temporal_instant_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "toLocaleString" => {
                self.temporal_host(TemporalOp::RequireInstant(name), &[receiver])?;
                self.temporal_locale(receiver)
            }
            "add" => self.temporal_instant_add_or_subtract("add", false, first),
            "subtract" => self.temporal_instant_add_or_subtract("subtract", true, first),
            "until" => self.temporal_instant_diff("until", false, first),
            "since" => self.temporal_instant_diff("since", true, first),
            "round" => self.temporal_instant_round(first),
            "toString" => self.temporal_instant_to_string(first),
            "toZonedDateTimeISO" => self.temporal_instant_to_zoned_date_time_iso(first),
            "equals" => {
                self.temporal_host(TemporalOp::RequireInstant("equals"), &[receiver])?;
                let other = self.temporal_to_instant(first)?;
                let eq = self.temporal_host(TemporalOp::InstantEquals, &[receiver, other])?;
                Ok((eq, 1))
            }
            _ => {
                let value = self.temporal_host(TemporalOp::InstantGet(name), &[receiver])?;
                Ok((value, 0))
            }
        }
    }

    /// Dispatches generic `BuiltinFrame::Temporal` frames.
    pub(in crate::compiler) fn temporal_frame(
        &mut self,
        frame: TemporalFrame,
        first: i32,
    ) -> Result<(i32, usize)> {
        match frame {
            TemporalFrame::Now(name) => {
                Ok((self.temporal_host(TemporalOp::Now(name), &[first])?, 1))
            }
            TemporalFrame::DurationConstruct(count) => self.temporal_duration_construct(count),
            TemporalFrame::DurationCall => self.temporal_duration_call(),
            TemporalFrame::DurationFrom => self.temporal_duration_from(first),
            TemporalFrame::DurationCompare => self.temporal_duration_compare(first),
            TemporalFrame::DurationMethod(name) => self.temporal_duration_method(name, first),
            TemporalFrame::PlainTimeConstruct(count) => self.temporal_plain_time_construct(count),
            TemporalFrame::PlainTimeCall => self.temporal_plain_time_call(),
            TemporalFrame::PlainTimeFrom => self.temporal_plain_time_from(first),
            TemporalFrame::PlainTimeCompare => self.temporal_plain_time_compare(first),
            TemporalFrame::PlainTimeMethod(name) => self.temporal_plain_time_method(name, first),
            TemporalFrame::PlainDateTimeConstruct(count) => {
                self.temporal_plain_date_time_construct(count)
            }
            TemporalFrame::PlainDateTimeCall => self.temporal_plain_date_time_call(),
            TemporalFrame::PlainDateTimeFrom => self.temporal_plain_date_time_from(first),
            TemporalFrame::PlainDateTimeCompare => self.temporal_plain_date_time_compare(first),
            TemporalFrame::PlainDateTimeMethod(name) => {
                self.temporal_plain_date_time_method(name, first)
            }
            TemporalFrame::ZonedDateTimeConstruct(count) => {
                self.temporal_zoned_date_time_construct(count)
            }
            TemporalFrame::ZonedDateTimeCall => self.temporal_zoned_date_time_call(),
            TemporalFrame::ZonedDateTimeFrom => self.temporal_zoned_date_time_from(first),
            TemporalFrame::ZonedDateTimeCompare => self.temporal_zoned_date_time_compare(first),
            TemporalFrame::ZonedDateTimeMethod(name) => {
                self.temporal_zoned_date_time_method(name, first)
            }
        }
    }

    /// Reads the 10 `Temporal.Duration` properties in alphabetical order (`DURATION_KEYS`),
    /// running `ToIntegerIfIntegral` on each defined property and throwing `TypeError` if all are undefined.
    fn temporal_read_duration_bag(&mut self, obj: i32) -> Result<[i32; 10]> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let flag_false = self.constant(Word::from_bool(false))?;
        let flag_true = self.constant(Word::from_bool(true))?;
        let any_present = self.local()?;
        self.mov(any_present, flag_false)?;

        let mut field_regs = [0_i32; 10];
        for (idx, key_name) in DURATION_KEYS.iter().enumerate() {
            let slot = self.local()?;
            self.mov(slot, undefined)?;
            let key = self.constant(RuntimeValue::text(key_name))?;
            let raw = self.get_member((obj, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(raw)?;
            let integral = self.temporal_host(TemporalOp::ToIntegerIfIntegral, &[num])?;
            self.mov(slot, integral)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
            field_regs[idx] = slot;
        }

        let has_any = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(any_present)], has_any)?;
        self.throw_error(
            "TypeError",
            "Object must contain at least one Temporal.Duration property",
        )?;
        self.out.bind(has_any)?;
        Ok(field_regs)
    }

    /// `ToTemporalDuration(item)` returning a newly created branded `Temporal.Duration`.
    pub(in crate::compiler) fn temporal_to_duration(&mut self, item: i32) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        let not_duration = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        let is_dur = self.temporal_host(TemporalOp::IsDuration, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_dur)], not_duration)?;
        let cloned = self.temporal_host(TemporalOp::DurationClone, &[item])?;
        self.mov(result, cloned)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_duration)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;
        let fields = self.temporal_read_duration_bag(item)?;
        let from_fields = self.temporal_host(TemporalOp::DurationFromFields, &fields)?;
        self.mov(result, from_fields)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        let from_str = self.temporal_host(TemporalOp::DurationFromString, &[item])?;
        self.mov(result, from_str)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "can only convert to Duration from object or string values",
        )?;

        self.out.bind(done)?;
        Ok(result)
    }

    /// `GetTemporalRelativeToOption(options)` returning `undefined`, a `PlainDate`,
    /// or an internal `RelativeTo` object handle.
    fn temporal_read_relative_to(&mut self, options: i32) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let result = self.local()?;
        self.mov(result, undefined)?;

        let key = self.constant(RuntimeValue::text("relativeTo"))?;
        let value = self.get_member((options, key))?;
        let is_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[value], (0, 0), false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_undef)], done)?;

        let not_plain_date = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        // Fast path: branded PlainDate.
        let is_pd = self.temporal_host(TemporalOp::IsPlainDate, &[value])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pd)], not_plain_date)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: branded PlainDateTime.
        self.out.bind(not_plain_date)?;
        let not_pdt = self.out.new_label();
        let is_pdt = self.temporal_host(TemporalOp::PlainDateTime(PdtOp::Is), &[value])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pdt)], not_pdt)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: branded ZonedDateTime.
        self.out.bind(not_pdt)?;
        let not_zdt = self.out.new_label();
        let is_zdt = self.temporal_host(TemporalOp::ZonedDateTime(ZdtOp::Is), &[value])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_zdt)], not_zdt)?;
        self.mov(result, value)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Property bag object path.
        self.out.bind(not_zdt)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[value])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;

        // Calendar check first.
        let calendar = self.calendar_for_bag(value)?;

        // Alphabetical fields:
        // day, (era, eraYear if calendar uses eras), hour, microsecond, millisecond, minute,
        // month, monthCode, nanosecond, offset, second, timeZone, year.
        let day = self.local()?;
        let hour = self.local()?;
        let microsecond = self.local()?;
        let millisecond = self.local()?;
        let minute = self.local()?;
        let month = self.local()?;
        let month_code = self.local()?;
        let nanosecond = self.local()?;
        let offset = self.local()?;
        let second = self.local()?;
        let time_zone = self.local()?;
        let year = self.local()?;
        let any_era = self.local()?;
        for reg in [
            day,
            hour,
            microsecond,
            millisecond,
            minute,
            month,
            month_code,
            nanosecond,
            offset,
            second,
            time_zone,
            year,
            any_era,
        ] {
            self.mov(reg, undefined)?;
        }

        let read_pos_int = |c: &mut Self, name: &str, dest: i32, msg: &'static str| -> Result<()> {
            let k = c.constant(RuntimeValue::text(name))?;
            let raw = c.get_member((value, k))?;
            let u = c.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = c.out.new_label();
            c.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = c.numeric_input(raw)?;
            let v = c.temporal_host(TemporalOp::ToPositiveIntegerWithTruncation(msg), &[num])?;
            c.mov(dest, v)?;
            c.out.bind(skip)?;
            Ok(())
        };
        let read_int = |c: &mut Self, name: &str, dest: i32, msg: &'static str| -> Result<()> {
            let k = c.constant(RuntimeValue::text(name))?;
            let raw = c.get_member((value, k))?;
            let u = c.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = c.out.new_label();
            c.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = c.numeric_input(raw)?;
            let v = c.temporal_host(TemporalOp::ToIntegerWithTruncation(msg), &[num])?;
            c.mov(dest, v)?;
            c.out.bind(skip)?;
            Ok(())
        };

        read_pos_int(self, "day", day, "day must be positive and finite")?;
        let [era, era_year] = self.read_date_era(value, calendar, any_era)?;
        read_int(
            self,
            "hour",
            hour,
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "microsecond",
            microsecond,
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "millisecond",
            millisecond,
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "minute",
            minute,
            "Temporal time properties must be finite",
        )?;
        read_pos_int(self, "month", month, "month must be positive and finite")?;
        {
            let k = self.constant(RuntimeValue::text("monthCode"))?;
            let raw = self.get_member((value, k))?;
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let parsed = self.temporal_host(TemporalOp::ParseMonthCode, &[prim])?;
            self.mov(month_code, parsed)?;
            self.out.bind(skip)?;
        }
        read_int(
            self,
            "nanosecond",
            nanosecond,
            "Temporal time properties must be finite",
        )?;
        {
            let k = self.constant(RuntimeValue::text("offset"))?;
            let raw = self.get_member((value, k))?;
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let validated = self.temporal_host(TemporalOp::ValidateOffsetString, &[prim])?;
            self.mov(offset, validated)?;
            self.out.bind(skip)?;
        }
        read_int(
            self,
            "second",
            second,
            "Temporal time properties must be finite",
        )?;
        {
            let k = self.constant(RuntimeValue::text("timeZone"))?;
            let raw = self.get_member((value, k))?;
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let validated = self.temporal_host(TemporalOp::ValidateTimeZoneIdentifier, &[raw])?;
            self.mov(time_zone, validated)?;
            self.out.bind(skip)?;
        }
        read_int(self, "year", year, "year must be finite")?;

        let resolved = self.temporal_host(
            TemporalOp::ResolveRelativeToFields,
            &[
                calendar,
                day,
                era,
                era_year,
                hour,
                microsecond,
                millisecond,
                minute,
                month,
                month_code,
                nanosecond,
                offset,
                second,
                time_zone,
                year,
            ],
        )?;
        self.mov(result, resolved)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // String path.
        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[value])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        let resolved_str = self.temporal_host(TemporalOp::ResolveRelativeToString, &[value])?;
        self.mov(result, resolved_str)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Non-object, non-string primitive.
        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "relativeTo must be a string or Temporal object",
        )?;

        self.out.bind(done)?;
        Ok(result)
    }

    /// `new Temporal.Duration(years?, months?, weeks?, days?, hours?, minutes?, seconds?, milliseconds?, microseconds?, nanoseconds?)`.
    fn temporal_duration_construct(&mut self, count: u8) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let zero = self.constant(Word::from_i32(0))?;
        let mut regs = [zero; 10];
        for (i, reg) in regs.iter_mut().enumerate().take(usize::from(count)) {
            let arg = first + i as i32;
            let slot = self.local()?;
            self.mov(slot, zero)?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[arg], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(arg)?;
            let integral = self.temporal_host(TemporalOp::ToIntegerIfIntegral, &[num])?;
            self.mov(slot, integral)?;
            self.out.bind(skip)?;
            *reg = slot;
        }
        self.temporal_host(TemporalOp::ValidateDurationComponents, &regs)?;
        let prototype = self.iterator_member(target, "prototype")?;
        let call_args = [
            target, prototype, regs[0], regs[1], regs[2], regs[3], regs[4], regs[5], regs[6],
            regs[7], regs[8], regs[9],
        ];
        let object = self.temporal_host(TemporalOp::DurationCreate, &call_args)?;
        Ok((object, usize::from(count)))
    }

    /// `Temporal.Duration(...)` without `new`.
    fn temporal_duration_call(&mut self) -> Result<(i32, usize)> {
        self.throw_error(
            "TypeError",
            "calling Duration constructor without new is invalid",
        )?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    /// `Temporal.Duration.from(item)`.
    fn temporal_duration_from(&mut self, first: i32) -> Result<(i32, usize)> {
        let result = self.temporal_to_duration(first)?;
        Ok((result, 1))
    }

    /// `Temporal.Duration.compare(one, two, options?)`.
    fn temporal_duration_compare(&mut self, first: i32) -> Result<(i32, usize)> {
        let one = self.temporal_to_duration(first)?;
        let two = self.temporal_to_duration(first + 1)?;
        let opts = first + 2;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts],
        )?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let rel = self.local()?;
        self.mov(rel, undefined)?;
        let opts_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[opts], (0, 0), false)?;
        let do_cmp = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], do_cmp)?;
        let resolved = self.temporal_read_relative_to(opts)?;
        self.mov(rel, resolved)?;
        self.out.bind(do_cmp)?;
        let cmp = self.temporal_host(TemporalOp::DurationCompare, &[one, two, rel])?;
        Ok((cmp, 3))
    }

    /// `Temporal.Duration.prototype.with(durationLike)`.
    fn temporal_duration_with(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let bag = first;
        self.temporal_host(TemporalOp::RequireDuration("with"), &[receiver])?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[bag])?;
        let obj_ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_obj)], obj_ok)?;
        self.throw_error(
            "TypeError",
            "First argument to Temporal.Duration.prototype.with must be an object",
        )?;
        self.out.bind(obj_ok)?;
        let fields = self.temporal_read_duration_bag(bag)?;
        let call_args = [
            receiver, fields[0], fields[1], fields[2], fields[3], fields[4], fields[5], fields[6],
            fields[7], fields[8], fields[9],
        ];
        let result = self.temporal_host(TemporalOp::DurationWith, &call_args)?;
        Ok((result, 1))
    }

    /// `Temporal.Duration.prototype.add` and `subtract`.
    fn temporal_duration_add(
        &mut self,
        name: &'static str,
        subtract: bool,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        self.temporal_host(TemporalOp::RequireDuration(name), &[receiver])?;
        let other = self.temporal_to_duration(first)?;
        let result =
            self.temporal_host(TemporalOp::DurationAdd { subtract }, &[receiver, other])?;
        Ok((result, 1))
    }

    /// `Temporal.Duration.prototype.round(roundTo)`.
    fn temporal_duration_round(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let round_to = first;
        self.temporal_host(TemporalOp::RequireDuration("round"), &[receiver])?;

        let is_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[round_to], (0, 0), false)?;
        let not_undef = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], not_undef)?;
        self.throw_error(
            "TypeError",
            "Temporal.Duration.prototype.round requires a roundTo option",
        )?;
        self.out.bind(not_undef)?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let largest_reg = self.local()?;
        let rel_reg = self.local()?;
        let inc_reg = self.local()?;
        let mode_reg = self.local()?;
        let smallest_reg = self.local()?;
        for reg in [largest_reg, rel_reg, inc_reg, mode_reg, smallest_reg] {
            self.mov(reg, undefined)?;
        }

        let is_str = self.temporal_host(TemporalOp::IsString, &[round_to])?;
        let obj_path = self.out.new_label();
        let do_round = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], obj_path)?;
        self.mov(smallest_reg, round_to)?;
        self.out.branch(opcode("op_jmp"), &[], do_round)?;

        self.out.bind(obj_path)?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[round_to],
        )?;

        // Alphabetical order: largestUnit, relativeTo, roundingIncrement, roundingMode, smallestUnit.
        {
            let key = self.constant(RuntimeValue::text("largestUnit"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(largest_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let resolved = self.temporal_read_relative_to(round_to)?;
            self.mov(rel_reg, resolved)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingIncrement"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = self.numeric_input(raw)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingIncrement, &[num])?;
            self.mov(inc_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingMode"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingMode, &[text])?;
            self.mov(mode_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("smallestUnit"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(smallest_reg, validated)?;
            self.out.bind(skip)?;
        }

        self.out.bind(do_round)?;
        let rounded = self.temporal_host(
            TemporalOp::DurationRound,
            &[
                receiver,
                largest_reg,
                rel_reg,
                inc_reg,
                mode_reg,
                smallest_reg,
            ],
        )?;
        Ok((rounded, 1))
    }

    /// `Temporal.Duration.prototype.total(totalOf)`.
    fn temporal_duration_total(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let total_of = first;
        self.temporal_host(TemporalOp::RequireDuration("total"), &[receiver])?;

        let is_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[total_of], (0, 0), false)?;
        let not_undef = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], not_undef)?;
        self.throw_error(
            "TypeError",
            "Temporal.Duration.prototype.total requires an options argument",
        )?;
        self.out.bind(not_undef)?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let rel_reg = self.local()?;
        let unit_reg = self.local()?;
        self.mov(rel_reg, undefined)?;
        self.mov(unit_reg, undefined)?;

        let is_str = self.temporal_host(TemporalOp::IsString, &[total_of])?;
        let obj_path = self.out.new_label();
        let do_total = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], obj_path)?;
        self.mov(unit_reg, total_of)?;
        self.out.branch(opcode("op_jmp"), &[], do_total)?;

        self.out.bind(obj_path)?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[total_of],
        )?;
        // Alphabetical order: relativeTo, unit.
        let resolved = self.temporal_read_relative_to(total_of)?;
        self.mov(rel_reg, resolved)?;
        {
            let key = self.constant(RuntimeValue::text("unit"))?;
            let raw = self.get_member((total_of, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            self.mov(unit_reg, text)?;
            self.out.bind(skip)?;
        }

        self.out.bind(do_total)?;
        let total =
            self.temporal_host(TemporalOp::DurationTotal, &[receiver, rel_reg, unit_reg])?;
        Ok((total, 1))
    }

    /// `Temporal.Duration.prototype.toString(options?)`.
    fn temporal_duration_to_string(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let opts_arg = first;
        self.temporal_host(TemporalOp::RequireDuration("toString"), &[receiver])?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let digits_reg = self.local()?;
        let mode_reg = self.local()?;
        let unit_reg = self.local()?;
        self.mov(digits_reg, undefined)?;
        self.mov(mode_reg, undefined)?;
        self.mov(unit_reg, undefined)?;

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let format_label = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], format_label)?;

        // Alphabetical order: fractionalSecondDigits, roundingMode, smallestUnit.
        {
            let key = self.constant(RuntimeValue::text("fractionalSecondDigits"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let is_num = self.temporal_host(TemporalOp::IsNumber, &[raw])?;
            let val_reg = self.local()?;
            let str_path = self.out.new_label();
            let check_digits = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(is_num)], str_path)?;
            self.mov(val_reg, raw)?;
            self.out.branch(opcode("op_jmp"), &[], check_digits)?;
            self.out.bind(str_path)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            self.mov(val_reg, text)?;
            self.out.bind(check_digits)?;
            let validated =
                self.temporal_host(TemporalOp::ValidateFractionalSecondDigits, &[val_reg])?;
            self.mov(digits_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingMode"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingMode, &[text])?;
            self.mov(mode_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("smallestUnit"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(unit_reg, validated)?;
            self.out.bind(skip)?;
        }

        self.out.bind(format_label)?;
        let formatted = self.temporal_host(
            TemporalOp::DurationToString,
            &[receiver, digits_reg, mode_reg, unit_reg],
        )?;
        Ok((formatted, 1))
    }

    /// One `Temporal.Duration.prototype` method or getter.
    fn temporal_duration_method(&mut self, name: &'static str, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "with" => self.temporal_duration_with(first),
            "add" => self.temporal_duration_add("add", false, first),
            "subtract" => self.temporal_duration_add("subtract", true, first),
            "round" => self.temporal_duration_round(first),
            "total" => self.temporal_duration_total(first),
            "toString" => self.temporal_duration_to_string(first),
            "toLocaleString" => {
                self.temporal_host(TemporalOp::RequireDuration(name), &[receiver])?;
                self.intl_duration_to_locale_string(first)
            }
            _ => {
                let value = self.temporal_host(TemporalOp::DurationGet(name), &[receiver])?;
                Ok((value, 0))
            }
        }
    }

    /// Reads the 6 `Temporal.PlainTime` properties in alphabetical order (`TIME_KEYS`),
    /// running `ToIntegerWithTruncation` on each defined property and throwing `TypeError`
    /// if none are present.
    fn temporal_read_time_fields(&mut self, obj: i32) -> Result<[i32; 6]> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let flag_false = self.constant(Word::from_bool(false))?;
        let flag_true = self.constant(Word::from_bool(true))?;
        let any_present = self.local()?;
        self.mov(any_present, flag_false)?;

        let mut field_regs = [0_i32; 6];
        for (idx, key_name) in TIME_KEYS.iter().enumerate() {
            let slot = self.local()?;
            self.mov(slot, undefined)?;
            let key = self.constant(RuntimeValue::text(key_name))?;
            let raw = self.get_member((obj, key))?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(raw)?;
            let val = self.temporal_host(
                TemporalOp::ToIntegerWithTruncation("Temporal time properties must be finite"),
                &[num],
            )?;
            self.mov(slot, val)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
            field_regs[idx] = slot;
        }

        let has_any = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(any_present)], has_any)?;
        self.throw_error(
            "TypeError",
            "Object must contain at least one Temporal time property",
        )?;
        self.out.bind(has_any)?;
        Ok(field_regs)
    }

    /// `ToTemporalTime(item, options?)`.
    fn temporal_to_plain_time(&mut self, item: i32, options: Option<i32>) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        let not_plain_time = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        // Fast path: item is already a Temporal.PlainTime.
        let is_pt = self.temporal_host(TemporalOp::IsPlainTime, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pt)], not_plain_time)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let cloned = self.temporal_host(TemporalOp::PlainTimeClone, &[item])?;
        self.mov(result, cloned)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: item is a Temporal.PlainDateTime.
        self.out.bind(not_plain_time)?;
        let not_pdt = self.out.new_label();
        let is_pdt = self.temporal_host(TemporalOp::PlainDateTime(PdtOp::Is), &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pdt)], not_pdt)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_pdt =
            self.temporal_host(TemporalOp::PlainDateTime(PdtOp::ToPlainTime), &[item])?;
        self.mov(result, from_pdt)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: item is a Temporal.ZonedDateTime.
        self.out.bind(not_pdt)?;
        let not_zdt = self.out.new_label();
        let is_zdt = self.temporal_host(TemporalOp::ZonedDateTime(ZdtOp::Is), &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_zdt)], not_zdt)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_zdt = self.temporal_host(
            TemporalOp::ZonedDateTime(ZdtOp::Get("toPlainTime")),
            &[item],
        )?;
        self.mov(result, from_zdt)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Property bag object path.
        self.out.bind(not_zdt)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;
        let fields = self.temporal_read_time_fields(item)?;
        let overflow = if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options must be an object")?
        } else {
            self.constant(Word::UNDEFINED)?
        };
        let call_args = [
            fields[0], fields[1], fields[2], fields[3], fields[4], fields[5], overflow,
        ];
        let from_fields = self.temporal_host(TemporalOp::PlainTimeFromFields, &call_args)?;
        self.mov(result, from_fields)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // String path.
        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        self.temporal_host(TemporalOp::CheckPlainTimeStringBeforeOptions, &[item])?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_str = self.temporal_host(TemporalOp::PlainTimeFromString, &[item])?;
        self.mov(result, from_str)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Invalid primitive.
        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "can only convert to PlainTime from object or string values",
        )?;

        self.out.bind(done)?;
        Ok(result)
    }

    /// `new Temporal.PlainTime(hour?, minute?, second?, millisecond?, microsecond?, nanosecond?)`.
    fn temporal_plain_time_construct(&mut self, count: u8) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let zero = self.constant(Word::from_i32(0))?;
        let mut regs = [zero; 6];
        for (i, reg) in regs.iter_mut().take(usize::from(count)).enumerate() {
            let arg = first + i as i32;
            let slot = self.local()?;
            self.mov(slot, zero)?;
            let is_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[arg], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(is_undef)], skip)?;
            let num = self.numeric_input(arg)?;
            let val = self.temporal_host(
                TemporalOp::ToIntegerWithTruncation("Temporal.PlainTime properties must be finite"),
                &[num],
            )?;
            self.mov(slot, val)?;
            self.out.bind(skip)?;
            *reg = slot;
        }
        self.temporal_host(TemporalOp::ValidatePlainTimeComponents, &regs)?;
        let prototype = self.iterator_member(target, "prototype")?;
        let call_args = [
            target, prototype, regs[0], regs[1], regs[2], regs[3], regs[4], regs[5],
        ];
        let object = self.temporal_host(TemporalOp::PlainTimeCreate, &call_args)?;
        Ok((object, usize::from(count)))
    }

    /// `Temporal.PlainTime(...)` without `new`.
    fn temporal_plain_time_call(&mut self) -> Result<(i32, usize)> {
        self.throw_error(
            "TypeError",
            "calling PlainTime constructor without new is invalid",
        )?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    /// `Temporal.PlainTime.from(item, options?)`.
    fn temporal_plain_time_from(&mut self, first: i32) -> Result<(i32, usize)> {
        let result = self.temporal_to_plain_time(first, Some(first + 1))?;
        Ok((result, 2))
    }

    /// `Temporal.PlainTime.compare(one, two)`.
    fn temporal_plain_time_compare(&mut self, first: i32) -> Result<(i32, usize)> {
        let one = self.temporal_to_plain_time(first, None)?;
        let two = self.temporal_to_plain_time(first + 1, None)?;
        let cmp = self.temporal_host(TemporalOp::PlainTimeCompare, &[one, two])?;
        Ok((cmp, 2))
    }

    /// `Temporal.PlainTime.prototype.with(temporalTimeLike, options?)`.
    fn temporal_plain_time_with(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let bag = first;
        let opts_arg = first + 1;

        self.temporal_host(TemporalOp::RequirePlainTime("with"), &[receiver])?;

        // IsPartialTemporalObject(bag).
        let bad_partial = self.out.new_label();
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[bag])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], bad_partial)?;
        let is_temp = self.temporal_host(TemporalOp::IsTemporalObject, &[bag])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(is_temp)], bad_partial)?;

        let cal_key = self.constant(RuntimeValue::text("calendar"))?;
        let cal_val = self.get_member((bag, cal_key))?;
        let cal_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[cal_val], (0, 0), false)?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(cal_undef)], bad_partial)?;

        let tz_key = self.constant(RuntimeValue::text("timeZone"))?;
        let tz_val = self.get_member((bag, tz_key))?;
        let tz_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[tz_val], (0, 0), false)?;
        let partial_ok = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(tz_undef)], partial_ok)?;

        self.out.bind(bad_partial)?;
        self.throw_error(
            "TypeError",
            "First argument to Temporal.PlainTime.prototype.with must be a partial Temporal object",
        )?;

        self.out.bind(partial_ok)?;
        let fields = self.temporal_read_time_fields(bag)?;
        let overflow = self
            .temporal_read_overflow(opts_arg, "options argument is not an object or undefined")?;
        let call_args = [
            receiver, fields[0], fields[1], fields[2], fields[3], fields[4], fields[5], overflow,
        ];
        let result = self.temporal_host(TemporalOp::PlainTimeWith, &call_args)?;
        Ok((result, 2))
    }

    /// `Temporal.PlainTime.prototype.round(roundTo)`.
    fn temporal_plain_time_round(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let round_to = first;

        self.temporal_host(TemporalOp::RequirePlainTime("round"), &[receiver])?;

        let is_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[round_to], (0, 0), false)?;
        let not_undef = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], not_undef)?;
        self.throw_error(
            "TypeError",
            "Temporal.PlainTime.prototype.round requires an options argument",
        )?;
        self.out.bind(not_undef)?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let inc_reg = self.local()?;
        let mode_reg = self.local()?;
        let unit_reg = self.local()?;
        self.mov(inc_reg, undefined)?;
        self.mov(mode_reg, undefined)?;
        self.mov(unit_reg, undefined)?;

        let is_str = self.temporal_host(TemporalOp::IsString, &[round_to])?;
        let obj_path = self.out.new_label();
        let do_round = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], obj_path)?;
        self.mov(unit_reg, round_to)?;
        self.out.branch(opcode("op_jmp"), &[], do_round)?;

        self.out.bind(obj_path)?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[round_to],
        )?;

        // Alphabetical order: roundingIncrement, roundingMode, smallestUnit.
        {
            let key = self.constant(RuntimeValue::text("roundingIncrement"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = self.numeric_input(raw)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingIncrement, &[num])?;
            self.mov(inc_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingMode"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingMode, &[text])?;
            self.mov(mode_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("smallestUnit"))?;
            let raw = self.get_member((round_to, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(unit_reg, validated)?;
            self.out.bind(skip)?;
        }

        self.out.bind(do_round)?;
        let rounded = self.temporal_host(
            TemporalOp::PlainTimeRound,
            &[receiver, inc_reg, mode_reg, unit_reg],
        )?;
        Ok((rounded, 1))
    }

    /// `Temporal.PlainTime.prototype.toString(options?)`.
    fn temporal_plain_time_to_string(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let opts_arg = first;
        self.temporal_host(TemporalOp::RequirePlainTime("toString"), &[receiver])?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let digits_reg = self.local()?;
        let mode_reg = self.local()?;
        let unit_reg = self.local()?;
        self.mov(digits_reg, undefined)?;
        self.mov(mode_reg, undefined)?;
        self.mov(unit_reg, undefined)?;

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let format_label = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], format_label)?;

        // Alphabetical order: fractionalSecondDigits, roundingMode, smallestUnit.
        {
            let key = self.constant(RuntimeValue::text("fractionalSecondDigits"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let is_num = self.temporal_host(TemporalOp::IsNumber, &[raw])?;
            let val_reg = self.local()?;
            let str_path = self.out.new_label();
            let check_digits = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(is_num)], str_path)?;
            self.mov(val_reg, raw)?;
            self.out.branch(opcode("op_jmp"), &[], check_digits)?;
            self.out.bind(str_path)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            self.mov(val_reg, text)?;
            self.out.bind(check_digits)?;
            let validated =
                self.temporal_host(TemporalOp::ValidateFractionalSecondDigits, &[val_reg])?;
            self.mov(digits_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("roundingMode"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateRoundingMode, &[text])?;
            self.mov(mode_reg, validated)?;
            self.out.bind(skip)?;
        }
        {
            let key = self.constant(RuntimeValue::text("smallestUnit"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            let validated = self.temporal_host(TemporalOp::ValidateUnitSyntax, &[text])?;
            self.mov(unit_reg, validated)?;
            self.out.bind(skip)?;
        }

        self.out.bind(format_label)?;
        let formatted = self.temporal_host(
            TemporalOp::PlainTimeToString,
            &[receiver, digits_reg, mode_reg, unit_reg],
        )?;
        Ok((formatted, 1))
    }

    /// One `Temporal.PlainTime.prototype` method or getter.
    fn temporal_plain_time_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "toLocaleString" => {
                self.temporal_host(TemporalOp::RequirePlainTime(name), &[receiver])?;
                self.temporal_locale(receiver)
            }
            "add" => {
                self.temporal_host(TemporalOp::RequirePlainTime("add"), &[receiver])?;
                let dur = self.temporal_to_duration(first)?;
                let res = self.temporal_host(
                    TemporalOp::PlainTimeAdd { subtract: false },
                    &[receiver, dur],
                )?;
                Ok((res, 1))
            }
            "subtract" => {
                self.temporal_host(TemporalOp::RequirePlainTime("subtract"), &[receiver])?;
                let dur = self.temporal_to_duration(first)?;
                let res = self.temporal_host(
                    TemporalOp::PlainTimeAdd { subtract: true },
                    &[receiver, dur],
                )?;
                Ok((res, 1))
            }
            "with" => self.temporal_plain_time_with(first),
            "until" => {
                self.temporal_host(TemporalOp::RequirePlainTime("until"), &[receiver])?;
                let other = self.temporal_to_plain_time(first, None)?;
                let [largest, inc, mode, smallest] =
                    self.temporal_read_difference_options(first + 1)?;
                let dur = self.temporal_host(
                    TemporalOp::PlainTimeDifference { since: false },
                    &[receiver, other, largest, inc, mode, smallest],
                )?;
                Ok((dur, 2))
            }
            "since" => {
                self.temporal_host(TemporalOp::RequirePlainTime("since"), &[receiver])?;
                let other = self.temporal_to_plain_time(first, None)?;
                let [largest, inc, mode, smallest] =
                    self.temporal_read_difference_options(first + 1)?;
                let dur = self.temporal_host(
                    TemporalOp::PlainTimeDifference { since: true },
                    &[receiver, other, largest, inc, mode, smallest],
                )?;
                Ok((dur, 2))
            }
            "round" => self.temporal_plain_time_round(first),
            "equals" => {
                self.temporal_host(TemporalOp::RequirePlainTime("equals"), &[receiver])?;
                let other = self.temporal_to_plain_time(first, None)?;
                let eq = self.temporal_host(TemporalOp::PlainTimeEquals, &[receiver, other])?;
                Ok((eq, 1))
            }
            "toString" => self.temporal_plain_time_to_string(first),
            _ => {
                let value = self.temporal_host(TemporalOp::PlainTimeGet(name), &[receiver])?;
                Ok((value, 0))
            }
        }
    }
}
