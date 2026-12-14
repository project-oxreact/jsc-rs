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

mod partial_date;
pub(crate) use partial_date::{PartialFrame, PartialOp};

/// Host operations invoked by `Temporal.PlainDate` intrinsic frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TemporalOp {
    Partial(PartialOp),
    IsPlainDate,
    IsObject,
    IsString,
    RequirePlainDate(&'static str),
    ValidateOptionsObject(&'static str),
    ToIntegerWithTruncation(&'static str),
    ToPositiveIntegerWithTruncation(&'static str),
    ToIntegerIfIntegral,
    ParseMonthCode,
    ValidateConstructorCalendar,
    ValidateCalendarIdentifier,
    ValidateOverflow,
    ValidatePlainDateComponents,
    PlainDateCreate,
    PlainDateClone,
    CheckPlainDateStringBeforeOptions,
    PlainDateFromString,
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
    ValidateRoundingIncrement,
    ValidateRoundingMode,
    ValidateUnitSyntax,
    ValidateFractionalSecondDigits,
    InstantRound,
    InstantToString,
}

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

    /// Reads ISO calendar fields in spec alphabetical order: `day`, `month`, `monthCode`, `year`.
    /// Returns `(day, month, month_code, year, any_present)`.
    fn temporal_read_iso_fields(
        &mut self,
        obj: i32,
        read_day: bool,
    ) -> Result<(i32, i32, i32, i32, i32)> {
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

        Ok((day, month, month_code, year, any_present))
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

        // Property bag object path.
        self.out.bind(not_plain_date)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;

        // Step 2.d: GetTemporalCalendarIdentifierWithISODefault(item).
        {
            let cal_key = self.constant(RuntimeValue::text("calendar"))?;
            let cal_raw = self.get_member((item, cal_key))?;
            let cal_undef =
                self.emit_call(Callee::Host(Host::IsUndefined), &[cal_raw], (0, 0), false)?;
            let cal_done = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(cal_undef)], cal_done)?;
            self.temporal_host(TemporalOp::ValidateCalendarIdentifier, &[cal_raw])?;
            self.out.bind(cal_done)?;
        }

        // Step 2.e: PrepareCalendarFields (alphabetical order before options).
        let (day, month, month_code, year, _) = self.temporal_read_iso_fields(item, true)?;

        // Steps 2.f-2.g: GetOptionsObject + GetTemporalOverflowOption.
        let overflow = if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options must be an object")?
        } else {
            self.constant(Word::UNDEFINED)?
        };

        // Steps 2.h-2.i: CalendarDateFromFields + CreateTemporalDate.
        let from_fields = self.temporal_host(
            TemporalOp::PlainDateFromFields,
            &[day, month, month_code, year, overflow],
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
        if count > 3 {
            self.temporal_host(TemporalOp::ValidateConstructorCalendar, &[first + 3])?;
        }
        self.temporal_host(TemporalOp::ValidatePlainDateComponents, &[y, m, d])?;
        let prototype = self.iterator_member(target, "prototype")?;
        let object =
            self.temporal_host(TemporalOp::PlainDateCreate, &[target, prototype, y, m, d])?;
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
        let result = self.temporal_to_plain_date(first, Some(first + 1))?;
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
        )
    }

    // Read and validate a duration before evaluating the overflow option.
    // The target type applies its unit restrictions after the option read.
    fn temporal_date_add(
        &mut self,
        first: i32,
        fields: TemporalOp,
        string: TemporalOp,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let dur_arg = first;
        let opts_arg = first + 1;

        let result = self.local()?;
        let done = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        // Object duration-like path.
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
        let is_pd = self.temporal_host(TemporalOp::Partial(PartialOp::IsCalendarObject), &[bag])?;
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
        let (day, month, month_code, year, any_present) =
            self.temporal_read_iso_fields(bag, true)?;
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
            &[receiver, day, month, month_code, year, overflow],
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

    /// One `Temporal.PlainDate.prototype` method or getter.
    pub(in crate::compiler) fn temporal_plain_date_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "add" => self.temporal_plain_date_add_or_subtract("add", false, first),
            "subtract" => self.temporal_plain_date_add_or_subtract("subtract", true, first),
            "with" => self.temporal_plain_date_with(first),
            "toString" => self.temporal_plain_date_to_string(first),
            "equals" => {
                self.temporal_host(TemporalOp::RequirePlainDate("equals"), &[receiver])?;
                let other = self.temporal_to_plain_date(first, None)?;
                let eq = self.temporal_host(TemporalOp::PlainDateEquals, &[receiver, other])?;
                Ok((eq, 1))
            }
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

        self.out.bind(not_instant)?;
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
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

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

    /// One `Temporal.Instant.prototype` method or getter.
    pub(in crate::compiler) fn temporal_instant_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "add" => self.temporal_instant_add_or_subtract("add", false, first),
            "subtract" => self.temporal_instant_add_or_subtract("subtract", true, first),
            "round" => self.temporal_instant_round(first),
            "toString" => self.temporal_instant_to_string(first),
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
}
