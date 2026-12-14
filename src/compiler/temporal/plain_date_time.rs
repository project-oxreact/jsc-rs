// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Bytecode intrinsic frames for `Temporal.PlainDateTime` and `PlainDate.prototype.toPlainDateTime`.
//!
//! Observable property reads, numeric/string conversions, and `new.target.prototype` lookups
//! execute inside VM frames in TC39 / WebKit order. Pure ISO arithmetic lives in
//! [`crate::temporal::plain_date_time`].

use super::*;
use crate::temporal::plain_date_time::{DateTimeAddOp, DateTimeDiffOp};

/// Host operations invoked by `Temporal.PlainDateTime` intrinsic frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PdtOp {
    Is,
    Require(&'static str),
    ValidateComponents,
    Create,
    Clone,
    FromPlainDate,
    ToPlainDate,
    ToPlainTime,
    CheckStringBeforeOptions,
    FromString,
    FromFields,
    Compare,
    Equals,
    WithCalendar,
    WithPlainTime,
    Get(&'static str),
    With,
    Add(DateTimeAddOp),
    Difference(DateTimeDiffOp),
    Round,
    ToString,
}

impl Compiler<'_> {
    fn pdt_host(&mut self, op: PdtOp, args: &[i32]) -> Result<i32> {
        self.temporal_host(TemporalOp::PlainDateTime(op), args)
    }

    /// Read calendar and time fields in observable alphabetical order.
    fn temporal_read_date_time_fields(
        &mut self,
        obj: i32,
        calendar: i32,
    ) -> Result<([i32; 10], [i32; 2], i32)> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let flag_false = self.constant(Word::from_bool(false))?;
        let flag_true = self.constant(Word::from_bool(true))?;
        let any_present = self.local()?;
        self.mov(any_present, flag_false)?;

        let mut regs = [0_i32; 10];
        for slot in &mut regs {
            let r = self.local()?;
            self.mov(r, undefined)?;
            *slot = r;
        }

        let read_pos = |c: &mut Self, name: &str, dest: i32, msg: &'static str| -> Result<()> {
            let k = c.constant(RuntimeValue::text(name))?;
            let raw = c.get_member((obj, k))?;
            let u = c.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = c.out.new_label();
            c.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = c.numeric_input(raw)?;
            let val = c.temporal_host(TemporalOp::ToPositiveIntegerWithTruncation(msg), &[num])?;
            c.mov(dest, val)?;
            c.mov(any_present, flag_true)?;
            c.out.bind(skip)?;
            Ok(())
        };
        let read_int = |c: &mut Self, name: &str, dest: i32, msg: &'static str| -> Result<()> {
            let k = c.constant(RuntimeValue::text(name))?;
            let raw = c.get_member((obj, k))?;
            let u = c.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = c.out.new_label();
            c.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let num = c.numeric_input(raw)?;
            let val = c.temporal_host(TemporalOp::ToIntegerWithTruncation(msg), &[num])?;
            c.mov(dest, val)?;
            c.mov(any_present, flag_true)?;
            c.out.bind(skip)?;
            Ok(())
        };

        read_pos(self, "day", regs[0], "day must be positive and finite")?;
        let era = self.read_date_era(obj, calendar, any_present)?;
        read_int(
            self,
            "hour",
            regs[1],
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "microsecond",
            regs[2],
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "millisecond",
            regs[3],
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "minute",
            regs[4],
            "Temporal time properties must be finite",
        )?;
        read_pos(self, "month", regs[5], "month must be positive and finite")?;
        {
            let k = self.constant(RuntimeValue::text("monthCode"))?;
            let raw = self.get_member((obj, k))?;
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let parsed = self.temporal_host(TemporalOp::ParseMonthCode, &[prim])?;
            self.mov(regs[6], parsed)?;
            self.mov(any_present, flag_true)?;
            self.out.bind(skip)?;
        }
        read_int(
            self,
            "nanosecond",
            regs[7],
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "second",
            regs[8],
            "Temporal time properties must be finite",
        )?;
        read_int(self, "year", regs[9], "year must be finite")?;

        Ok((regs, era, any_present))
    }

    /// `ToTemporalDateTime(item, options?)`.
    pub(super) fn temporal_to_plain_date_time(
        &mut self,
        item: i32,
        options: Option<i32>,
    ) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        let not_pdt = self.out.new_label();
        let not_pd = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        // Fast path: branded PlainDateTime.
        let is_pdt = self.pdt_host(PdtOp::Is, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pdt)], not_pdt)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let cloned = self.pdt_host(PdtOp::Clone, &[item])?;
        self.mov(result, cloned)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: branded ZonedDateTime.
        self.out.bind(not_pdt)?;
        let not_zdt = self.out.new_label();
        let is_zdt = self.temporal_host(TemporalOp::ZonedDateTime(ZdtOp::Is), &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_zdt)], not_zdt)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_zdt = self.temporal_host(
            TemporalOp::ZonedDateTime(ZdtOp::Get("toPlainDateTime")),
            &[item],
        )?;
        self.mov(result, from_zdt)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Fast path: branded PlainDate -> midnight.
        self.out.bind(not_zdt)?;
        let is_pd = self.temporal_host(TemporalOp::IsPlainDate, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_pd)], not_pd)?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_pd = self.pdt_host(PdtOp::FromPlainDate, &[item])?;
        self.mov(result, from_pd)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Property bag object path.
        self.out.bind(not_pd)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;

        let calendar = self.calendar_for_bag(item)?;
        let (fields, [era, era_year], _) = self.temporal_read_date_time_fields(item, calendar)?;
        let overflow = if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options must be an object")?
        } else {
            self.constant(Word::UNDEFINED)?
        };
        let call_args = [
            // Time components followed by the shared date_fields arguments.
            fields[1], fields[4], fields[8], fields[3], fields[2], fields[7], fields[0], fields[5],
            fields[6], fields[9], overflow, calendar, era, era_year,
        ];
        let from_fields = self.pdt_host(PdtOp::FromFields, &call_args)?;
        self.mov(result, from_fields)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // String path.
        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        self.pdt_host(PdtOp::CheckStringBeforeOptions, &[item])?;
        if let Some(opts) = options {
            self.temporal_read_overflow(opts, "options argument is not an object or undefined")?;
        }
        let from_str = self.pdt_host(PdtOp::FromString, &[item])?;
        self.mov(result, from_str)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Invalid primitive.
        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "can only convert to PlainDateTime from object or string values",
        )?;

        self.out.bind(done)?;
        Ok(result)
    }

    /// `new Temporal.PlainDateTime(y, m, d, hour?, min?, sec?, ms?, us?, ns?, calendar?)`.
    pub(super) fn temporal_plain_date_time_construct(&mut self, count: u8) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let zero = self.constant(Word::from_i32(0))?;
        let mut regs = [zero; 9];

        // First 3 args (year, month, day): required (undefined -> ToNumber -> NaN -> RangeError).
        for (i, msg) in [
            "Temporal.PlainDateTime year property must be finite",
            "Temporal.PlainDateTime month property must be finite",
            "Temporal.PlainDateTime day property must be finite",
        ]
        .iter()
        .enumerate()
        {
            if usize::from(count) > i {
                let num = self.numeric_input(first + i as i32)?;
                regs[i] = self.temporal_host(TemporalOp::ToIntegerWithTruncation(msg), &[num])?;
            }
        }

        // Optional time args 3..9: undefined -> 0.
        for (idx, slot) in regs.iter_mut().enumerate().skip(3) {
            if usize::from(count) > idx {
                let arg = first + idx as i32;
                let local = self.local()?;
                self.mov(local, zero)?;
                let u = self.emit_call(Callee::Host(Host::IsUndefined), &[arg], (0, 0), false)?;
                let skip = self.out.new_label();
                self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
                let num = self.numeric_input(arg)?;
                let val = self.temporal_host(
                    TemporalOp::ToIntegerWithTruncation(
                        "Temporal.PlainDateTime properties must be finite",
                    ),
                    &[num],
                )?;
                self.mov(local, val)?;
                self.out.bind(skip)?;
                *slot = local;
            }
        }

        let calendar = if count > 9 {
            self.temporal_host(TemporalOp::ValidateConstructorCalendar, &[first + 9])?
        } else {
            self.constant(Word::UNDEFINED)?
        };
        self.pdt_host(PdtOp::ValidateComponents, &regs)?;
        let prototype = self.iterator_member(target, "prototype")?;
        let call_args = [
            target, prototype, regs[0], regs[1], regs[2], regs[3], regs[4], regs[5], regs[6],
            regs[7], regs[8], calendar,
        ];
        let object = self.pdt_host(PdtOp::Create, &call_args)?;
        Ok((object, usize::from(count)))
    }

    pub(super) fn temporal_plain_date_time_call(&mut self) -> Result<(i32, usize)> {
        self.throw_error(
            "TypeError",
            "calling PlainDateTime constructor without new is invalid",
        )?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    pub(super) fn temporal_plain_date_time_from(&mut self, first: i32) -> Result<(i32, usize)> {
        let result = self.temporal_to_plain_date_time(first, Some(first + 1))?;
        Ok((result, 2))
    }

    pub(super) fn temporal_plain_date_time_compare(&mut self, first: i32) -> Result<(i32, usize)> {
        let one = self.temporal_to_plain_date_time(first, None)?;
        let two = self.temporal_to_plain_date_time(first + 1, None)?;
        let cmp = self.pdt_host(PdtOp::Compare, &[one, two])?;
        Ok((cmp, 2))
    }

    /// `Temporal.PlainDate.prototype.toPlainDateTime(temporalTime?)`.
    pub(super) fn temporal_plain_date_to_plain_date_time(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let time_arg = first;
        self.temporal_host(TemporalOp::RequirePlainDate("toPlainDateTime"), &[receiver])?;

        let result = self.local()?;
        let is_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[time_arg], (0, 0), false)?;
        let has_time = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], has_time)?;
        let midnight = self.pdt_host(PdtOp::FromPlainDate, &[receiver])?;
        self.mov(result, midnight)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(has_time)?;
        let time = self.temporal_to_plain_time(time_arg, None)?;
        let combined = self.pdt_host(PdtOp::FromPlainDate, &[receiver, time])?;
        self.mov(result, combined)?;

        self.out.bind(done)?;
        Ok((result, 1))
    }

    pub(super) fn require_partial_date_time(
        &mut self,
        bag: i32,
        message: &'static str,
    ) -> Result<()> {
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
        self.throw_error("TypeError", message)?;

        self.out.bind(partial_ok)?;
        Ok(())
    }
    fn temporal_pdt_with(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let bag = first;
        let opts_arg = first + 1;
        self.pdt_host(PdtOp::Require("with"), &[receiver])?;

        self.require_partial_date_time(bag,"First argument to Temporal.PlainDateTime.prototype.with must be a partial Temporal object")?;
        let calendar = self.temporal_host(TemporalOp::CalendarSlot, &[receiver])?;
        let (fields, [era, era_year], any_present) =
            self.temporal_read_date_time_fields(bag, calendar)?;
        let has_any = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(any_present)], has_any)?;
        self.throw_error(
            "TypeError",
            "Object must contain at least one Temporal date-time property",
        )?;
        self.out.bind(has_any)?;

        let overflow = self
            .temporal_read_overflow(opts_arg, "options argument is not an object or undefined")?;
        let call_args = [
            receiver, fields[1], fields[4], fields[8], fields[3], fields[2], fields[7], fields[0],
            fields[5], fields[6], fields[9], overflow, calendar, era, era_year,
        ];
        let result = self.pdt_host(PdtOp::With, &call_args)?;
        Ok((result, 2))
    }

    pub(super) fn temporal_dt_with_plain_time(
        &mut self,
        first: i32,
        zoned: bool,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let time_arg = first;
        let op = if zoned {
            self.temporal_host(
                TemporalOp::ZonedDateTime(ZdtOp::Require("withPlainTime")),
                &[receiver],
            )?;
            TemporalOp::ZonedDateTime(ZdtOp::WithPlainTime)
        } else {
            self.pdt_host(PdtOp::Require("withPlainTime"), &[receiver])?;
            TemporalOp::PlainDateTime(PdtOp::WithPlainTime)
        };

        let result = self.local()?;
        let is_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[time_arg], (0, 0), false)?;
        let has_time = self.out.new_label();
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], has_time)?;
        let midnight = self.temporal_host(op, &[receiver])?;
        self.mov(result, midnight)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(has_time)?;
        let time = self.temporal_to_plain_time(time_arg, None)?;
        let replaced = self.temporal_host(op, &[receiver, time])?;
        self.mov(result, replaced)?;

        self.out.bind(done)?;
        Ok((result, 1))
    }

    pub(super) fn temporal_dt_round(&mut self, first: i32, zoned: bool) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let round_to = first;
        let op = if zoned {
            self.temporal_host(
                TemporalOp::ZonedDateTime(ZdtOp::Require("round")),
                &[receiver],
            )?;
            TemporalOp::ZonedDateTime(ZdtOp::Round)
        } else {
            self.pdt_host(PdtOp::Require("round"), &[receiver])?;
            TemporalOp::PlainDateTime(PdtOp::Round)
        };

        let is_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[round_to], (0, 0), false)?;
        let not_undef = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], not_undef)?;
        self.throw_error(
            "TypeError",
            if zoned {
                "Temporal.ZonedDateTime.prototype.round requires an options argument"
            } else {
                "Temporal.PlainDateTime.prototype.round requires an options argument"
            },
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
        let rounded = self.temporal_host(op, &[receiver, inc_reg, mode_reg, unit_reg])?;
        Ok((rounded, 1))
    }

    fn temporal_pdt_to_string(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let opts_arg = first;
        self.pdt_host(PdtOp::Require("toString"), &[receiver])?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let cal_reg = self.local()?;
        let digits_reg = self.local()?;
        let mode_reg = self.local()?;
        let unit_reg = self.local()?;
        for reg in [cal_reg, digits_reg, mode_reg, unit_reg] {
            self.mov(reg, undefined)?;
        }

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let format_label = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], format_label)?;

        // Alphabetical: calendarName, fractionalSecondDigits, roundingMode, smallestUnit.
        {
            let key = self.constant(RuntimeValue::text("calendarName"))?;
            let raw = self.get_member((opts_arg, key))?;
            let skip = self.out.new_label();
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
            self.mov(cal_reg, text)?;
            self.out.bind(skip)?;
        }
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
        let formatted = self.pdt_host(
            PdtOp::ToString,
            &[receiver, cal_reg, digits_reg, mode_reg, unit_reg],
        )?;
        Ok((formatted, 1))
    }

    /// One `Temporal.PlainDateTime.prototype` method or getter.
    pub(super) fn temporal_plain_date_time_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "toLocaleString" => {
                self.pdt_host(PdtOp::Require(name), &[receiver])?;
                self.temporal_locale(receiver)
            }
            "add" => {
                self.pdt_host(PdtOp::Require("add"), &[receiver])?;
                let dur = self.temporal_to_duration(first)?;
                let overflow = self.temporal_read_overflow(
                    first + 1,
                    "options argument is not an object or undefined",
                )?;
                let res =
                    self.pdt_host(PdtOp::Add(DateTimeAddOp::Add), &[receiver, dur, overflow])?;
                Ok((res, 2))
            }
            "subtract" => {
                self.pdt_host(PdtOp::Require("subtract"), &[receiver])?;
                let dur = self.temporal_to_duration(first)?;
                let overflow = self.temporal_read_overflow(
                    first + 1,
                    "options argument is not an object or undefined",
                )?;
                let res = self.pdt_host(
                    PdtOp::Add(DateTimeAddOp::Subtract),
                    &[receiver, dur, overflow],
                )?;
                Ok((res, 2))
            }
            "with" => self.temporal_pdt_with(first),
            "withPlainTime" => self.temporal_dt_with_plain_time(first, false),
            "withCalendar" => {
                let res = self.pdt_host(PdtOp::WithCalendar, &[receiver, first])?;
                Ok((res, 1))
            }
            "until" => {
                self.pdt_host(PdtOp::Require("until"), &[receiver])?;
                let other = self.temporal_to_plain_date_time(first, None)?;
                let [largest, inc, mode, smallest] =
                    self.temporal_read_difference_options(first + 1)?;
                let dur = self.pdt_host(
                    PdtOp::Difference(DateTimeDiffOp::Until),
                    &[receiver, other, largest, inc, mode, smallest],
                )?;
                Ok((dur, 2))
            }
            "since" => {
                self.pdt_host(PdtOp::Require("since"), &[receiver])?;
                let other = self.temporal_to_plain_date_time(first, None)?;
                let [largest, inc, mode, smallest] =
                    self.temporal_read_difference_options(first + 1)?;
                let dur = self.pdt_host(
                    PdtOp::Difference(DateTimeDiffOp::Since),
                    &[receiver, other, largest, inc, mode, smallest],
                )?;
                Ok((dur, 2))
            }
            "round" => self.temporal_dt_round(first, false),
            "equals" => {
                self.pdt_host(PdtOp::Require("equals"), &[receiver])?;
                let other = self.temporal_to_plain_date_time(first, None)?;
                let eq = self.pdt_host(PdtOp::Equals, &[receiver, other])?;
                Ok((eq, 1))
            }
            "toString" => self.temporal_pdt_to_string(first),
            "toPlainDate" => {
                let res = self.pdt_host(PdtOp::ToPlainDate, &[receiver])?;
                Ok((res, 0))
            }
            "toPlainTime" => {
                let res = self.pdt_host(PdtOp::ToPlainTime, &[receiver])?;
                Ok((res, 0))
            }
            "toZonedDateTime" => self.temporal_pdt_to_zoned_date_time(first),
            _ => {
                let value = self.pdt_host(PdtOp::Get(name), &[receiver])?;
                Ok((value, 0))
            }
        }
    }
}
