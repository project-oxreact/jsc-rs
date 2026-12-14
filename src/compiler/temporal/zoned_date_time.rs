// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Bytecode intrinsic frames for `Temporal.ZonedDateTime` and
//! `Temporal.Instant.prototype.toZonedDateTimeISO`.
//!
//! Observable property reads, numeric/BigInt/string conversions, and
//! `new.target.prototype` lookups execute inside VM frames in TC39 / WebKit
//! order. Pure time-zone and offset logic lives in [`crate::temporal::zoned_date_time`].

use super::*;
use crate::temporal::zoned_date_time::ZdtDiffOp;

/// Host operations invoked by `Temporal.ZonedDateTime` intrinsic frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ZdtOp {
    Is,
    Require(&'static str),
    TryConstruct,
    ValidateComponents,
    Create,
    Clone,
    CheckStringBeforeOptions,
    FromString,
    FromFields,
    Add(bool),
    Round,
    WithPlainTime,
    With,
    Compare,
    Equals,
    CheckCalendarMatch,
    Difference(ZdtDiffOp),
    Get(&'static str),
    WithTimeZone,
    WithCalendar,
    GetTimeZoneTransition,
    ValidateDisambiguation,
    ValidateOffsetDisambiguation,
    ValidateShowOffset,
    ValidateShowTimeZoneName,
    ValidateShowCalendarName,
    ValidateTransitionDirection,
    ToString,
    InstantToZonedDateTimeISO,
    FromPlainDateTime,
    FromPlainDate,
}

impl Compiler<'_> {
    fn zdt_host(&mut self, op: ZdtOp, args: &[i32]) -> Result<i32> {
        self.temporal_host(TemporalOp::ZonedDateTime(op), args)
    }

    /// Reads an optional string option `key` from `options` and validates via `op`.
    fn zdt_read_string_option(&mut self, options: i32, key: &str, op: ZdtOp) -> Result<i32> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let dest = self.local()?;
        self.mov(dest, undefined)?;
        let k = self.constant(RuntimeValue::text(key))?;
        let raw = self.get_member((options, k))?;
        let skip = self.out.new_label();
        let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
        self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
        let prim = self.primitive(raw, (0, 0), Hint::String)?;
        let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
        let validated = self.zdt_host(op, &[text])?;
        self.mov(dest, validated)?;
        self.out.bind(skip)?;
        Ok(dest)
    }

    /// Reads `ZonedDateTime.from` options in alphabetical order:
    /// `disambiguation`, `offset`, `overflow`.
    fn temporal_read_zdt_from_options(&mut self, options: i32) -> Result<[i32; 3]> {
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[options],
        )?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let disamb = self.local()?;
        let offset = self.local()?;
        let overflow = self.local()?;
        self.mov(disamb, undefined)?;
        self.mov(offset, undefined)?;
        self.mov(overflow, undefined)?;

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[options], (0, 0), false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], done)?;

        let d =
            self.zdt_read_string_option(options, "disambiguation", ZdtOp::ValidateDisambiguation)?;
        self.mov(disamb, d)?;

        let o =
            self.zdt_read_string_option(options, "offset", ZdtOp::ValidateOffsetDisambiguation)?;
        self.mov(offset, o)?;

        let ov_k = self.constant(RuntimeValue::text("overflow"))?;
        let ov_raw = self.get_member((options, ov_k))?;
        let ov_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[ov_raw], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(ov_undef)], done)?;
        let ov_prim = self.primitive(ov_raw, (0, 0), Hint::String)?;
        let ov_text =
            self.emit_call(Callee::Host(Host::ToStringValue), &[ov_prim], (0, 0), false)?;
        let ov_val = self.temporal_host(TemporalOp::ValidateOverflow, &[ov_text])?;
        self.mov(overflow, ov_val)?;

        self.out.bind(done)?;
        Ok([disamb, offset, overflow])
    }

    /// Reads property-bag fields for `ToTemporalZonedDateTime` in spec alphabetical order:
    /// `day`, (`era`, `eraYear` if calendar has eras), `hour`, `microsecond`, `millisecond`,
    /// `minute`, `month`, `monthCode`, `nanosecond`, `offset`, `second`, `timeZone`, `year`.
    fn temporal_read_zdt_fields(
        &mut self,
        obj: i32,
        calendar: i32,
        partial: bool,
    ) -> Result<[i32; 14]> {
        let undefined = self.constant(Word::UNDEFINED)?;
        let flag_false = self.constant(Word::from_bool(false))?;
        let any_present = self.local()?;
        self.mov(any_present, flag_false)?;

        let mut regs = [0_i32; 14];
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
            c.out.bind(skip)?;
            Ok(())
        };

        read_pos(self, "day", regs[0], "day must be positive and finite")?;
        let [era, era_year] = self.read_date_era(obj, calendar, any_present)?;
        self.mov(regs[1], era)?;
        self.mov(regs[2], era_year)?;
        read_int(
            self,
            "hour",
            regs[3],
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "microsecond",
            regs[4],
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "millisecond",
            regs[5],
            "Temporal time properties must be finite",
        )?;
        read_int(
            self,
            "minute",
            regs[6],
            "Temporal time properties must be finite",
        )?;
        read_pos(self, "month", regs[7], "month must be positive and finite")?;
        {
            let k = self.constant(RuntimeValue::text("monthCode"))?;
            let raw = self.get_member((obj, k))?;
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let parsed = self.temporal_host(TemporalOp::ParseMonthCode, &[prim])?;
            self.mov(regs[8], parsed)?;
            self.out.bind(skip)?;
        }
        read_int(
            self,
            "nanosecond",
            regs[9],
            "Temporal time properties must be finite",
        )?;
        {
            let k = self.constant(RuntimeValue::text("offset"))?;
            let raw = self.get_member((obj, k))?;
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let skip = self.out.new_label();
            self.out.branch(opcode("op_jtrue"), &[Register(u)], skip)?;
            let prim = self.primitive(raw, (0, 0), Hint::String)?;
            let validated = self.temporal_host(TemporalOp::ValidateOffsetString, &[prim])?;
            self.mov(regs[10], validated)?;
            self.out.bind(skip)?;
        }
        read_int(
            self,
            "second",
            regs[11],
            "Temporal time properties must be finite",
        )?;
        if !partial {
            let k = self.constant(RuntimeValue::text("timeZone"))?;
            let raw = self.get_member((obj, k))?;
            let u = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let has_tz = self.out.new_label();
            self.out
                .branch(opcode("op_jfalse"), &[Register(u)], has_tz)?;
            self.throw_error(
                "TypeError",
                "Temporal.ZonedDateTime property bag requires a timeZone property",
            )?;
            self.out.bind(has_tz)?;
            let validated = self.temporal_host(TemporalOp::ValidateTimeZoneIdentifier, &[raw])?;
            self.mov(regs[12], validated)?;
        }
        read_int(self, "year", regs[13], "year must be finite")?;

        if partial {
            let present = self.out.new_label();
            for field in regs {
                let absent =
                    self.emit_call(Callee::Host(Host::IsUndefined), &[field], (0, 0), false)?;
                self.out
                    .branch(opcode("op_jfalse"), &[Register(absent)], present)?;
            }
            self.throw_error(
                "TypeError",
                "Object must contain at least one Temporal date-time property",
            )?;
            self.out.bind(present)?;
        }
        Ok(regs)
    }

    /// `ToTemporalZonedDateTime(item, options?)`.
    pub(super) fn temporal_to_zoned_date_time(
        &mut self,
        item: i32,
        options: Option<i32>,
    ) -> Result<i32> {
        let result = self.local()?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let done = self.out.new_label();
        let not_zdt = self.out.new_label();
        let not_object = self.out.new_label();
        let not_string = self.out.new_label();

        // Fast path: branded ZonedDateTime.
        let is_zdt = self.zdt_host(ZdtOp::Is, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_zdt)], not_zdt)?;
        if let Some(opts) = options {
            let _ = self.temporal_read_zdt_from_options(opts)?;
        }
        let cloned = self.zdt_host(ZdtOp::Clone, &[item])?;
        self.mov(result, cloned)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Property bag object path.
        self.out.bind(not_zdt)?;
        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], not_object)?;
        let calendar = self.calendar_for_bag(item)?;
        let fields = self.temporal_read_zdt_fields(item, calendar, false)?;
        let [disamb, offset_opt, overflow] = if let Some(opts) = options {
            self.temporal_read_zdt_from_options(opts)?
        } else {
            [undefined, undefined, undefined]
        };
        let call_args = [
            calendar, fields[0], fields[1], fields[2], fields[3], fields[4], fields[5], fields[6],
            fields[7], fields[8], fields[9], fields[10], fields[11], fields[12], fields[13],
            disamb, offset_opt, overflow,
        ];
        let from_fields = self.zdt_host(ZdtOp::FromFields, &call_args)?;
        self.mov(result, from_fields)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // String path.
        self.out.bind(not_object)?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], not_string)?;
        self.zdt_host(ZdtOp::CheckStringBeforeOptions, &[item])?;
        let [disamb, offset_opt, _overflow] = if let Some(opts) = options {
            self.temporal_read_zdt_from_options(opts)?
        } else {
            [undefined, undefined, undefined]
        };
        let from_str = self.zdt_host(ZdtOp::FromString, &[item, disamb, offset_opt])?;
        self.mov(result, from_str)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        // Invalid primitive.
        self.out.bind(not_string)?;
        self.throw_error(
            "TypeError",
            "can only convert to ZonedDateTime from object or string values",
        )?;

        self.out.bind(done)?;
        Ok(result)
    }

    /// `new Temporal.ZonedDateTime(epochNanoseconds, timeZone, calendar?)`.
    pub(super) fn temporal_zoned_date_time_construct(&mut self, count: u8) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let undefined = self.constant(Word::UNDEFINED)?;
        let epoch_arg = if count > 0 { first } else { undefined };
        let tz_arg = if count > 1 { first + 1 } else { undefined };
        let cal_arg = if count > 2 { first + 2 } else { undefined };

        let result = self.zdt_host(ZdtOp::TryConstruct, &[target, epoch_arg, tz_arg, cal_arg])?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(result)], done)?;
        let bi = self.temporal_to_bigint(epoch_arg)?;
        self.zdt_host(ZdtOp::ValidateComponents, &[bi, tz_arg, cal_arg])?;
        let prototype = self.iterator_member(target, "prototype")?;
        let object = self.zdt_host(ZdtOp::Create, &[target, prototype, bi, tz_arg, cal_arg])?;
        self.mov(result, object)?;
        self.out.bind(done)?;
        Ok((result, usize::from(count)))
    }

    pub(super) fn temporal_zoned_date_time_call(&mut self) -> Result<(i32, usize)> {
        self.throw_error(
            "TypeError",
            "calling ZonedDateTime constructor without new is invalid",
        )?;
        Ok((self.constant(Word::UNDEFINED)?, 0))
    }

    pub(super) fn temporal_zoned_date_time_from(&mut self, first: i32) -> Result<(i32, usize)> {
        let result = self.temporal_to_zoned_date_time(first, Some(first + 1))?;
        Ok((result, 2))
    }

    pub(super) fn temporal_zoned_date_time_compare(&mut self, first: i32) -> Result<(i32, usize)> {
        let one = self.temporal_to_zoned_date_time(first, None)?;
        let two = self.temporal_to_zoned_date_time(first + 1, None)?;
        let cmp = self.zdt_host(ZdtOp::Compare, &[one, two])?;
        Ok((cmp, 2))
    }

    /// `Temporal.Instant.prototype.toZonedDateTimeISO(timeZone)`.
    pub(super) fn temporal_instant_to_zoned_date_time_iso(
        &mut self,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let tz_arg = first;
        self.temporal_host(
            TemporalOp::RequireInstant("toZonedDateTimeISO"),
            &[receiver],
        )?;
        let zdt = self.zdt_host(ZdtOp::InstantToZonedDateTimeISO, &[receiver, tz_arg])?;
        Ok((zdt, 1))
    }

    /// `Temporal.PlainDateTime.prototype.toZonedDateTime(temporalTimeZoneLike, options?)`.
    pub(super) fn temporal_pdt_to_zoned_date_time(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let tz_arg = first;
        let opts_arg = first + 1;
        self.temporal_host(
            TemporalOp::PlainDateTime(PdtOp::Require("toZonedDateTime")),
            &[receiver],
        )?;
        let tz = self.temporal_host(TemporalOp::ValidateTimeZoneIdentifier, &[tz_arg])?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let disamb = self.local()?;
        self.mov(disamb, undefined)?;
        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let done = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], done)?;
        let d =
            self.zdt_read_string_option(opts_arg, "disambiguation", ZdtOp::ValidateDisambiguation)?;
        self.mov(disamb, d)?;
        self.out.bind(done)?;

        let zdt = self.zdt_host(ZdtOp::FromPlainDateTime, &[receiver, tz, disamb])?;
        Ok((zdt, 2))
    }

    /// `Temporal.PlainDate.prototype.toZonedDateTime(item)`.
    pub(super) fn temporal_pd_to_zoned_date_time(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let item = first;
        self.temporal_host(TemporalOp::RequirePlainDate("toZonedDateTime"), &[receiver])?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let tz_reg = self.local()?;
        let time_reg = self.local()?;
        self.mov(time_reg, undefined)?;

        let is_obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        let direct_path = self.out.new_label();
        let build_label = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_obj)], direct_path)?;

        // Object path: read item.timeZone first; if undefined treat item itself as timeZoneLike.
        let tz_key = self.constant(RuntimeValue::text("timeZone"))?;
        let raw_tz = self.get_member((item, tz_key))?;
        let tz_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[raw_tz], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(tz_undef)], direct_path)?;

        let validated_tz = self.temporal_host(TemporalOp::ValidateTimeZoneIdentifier, &[raw_tz])?;
        self.mov(tz_reg, validated_tz)?;

        let pt_key = self.constant(RuntimeValue::text("plainTime"))?;
        let raw_pt = self.get_member((item, pt_key))?;
        let pt_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[raw_pt], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(pt_undef)], build_label)?;
        let plain_time = self.temporal_to_plain_time(raw_pt, None)?;
        self.mov(time_reg, plain_time)?;
        self.out.branch(opcode("op_jmp"), &[], build_label)?;

        // Non-object or object without timeZone property: validate item itself as timeZoneLike.
        self.out.bind(direct_path)?;
        let direct_tz = self.temporal_host(TemporalOp::ValidateTimeZoneIdentifier, &[item])?;
        self.mov(tz_reg, direct_tz)?;

        self.out.bind(build_label)?;
        let zdt = self.zdt_host(ZdtOp::FromPlainDate, &[receiver, tz_reg, time_reg])?;
        Ok((zdt, 1))
    }

    fn temporal_zdt_to_string(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let opts_arg = first;
        self.zdt_host(ZdtOp::Require("toString"), &[receiver])?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[opts_arg],
        )?;

        let undefined = self.constant(Word::UNDEFINED)?;
        let cal_reg = self.local()?;
        let digits_reg = self.local()?;
        let offset_reg = self.local()?;
        let mode_reg = self.local()?;
        let unit_reg = self.local()?;
        let tz_reg = self.local()?;
        self.mov(cal_reg, undefined)?;
        self.mov(digits_reg, undefined)?;
        self.mov(offset_reg, undefined)?;
        self.mov(mode_reg, undefined)?;
        self.mov(unit_reg, undefined)?;
        self.mov(tz_reg, undefined)?;

        let opts_undef =
            self.emit_call(Callee::Host(Host::IsUndefined), &[opts_arg], (0, 0), false)?;
        let format_label = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(opts_undef)], format_label)?;

        // Alphabetical order: calendarName, fractionalSecondDigits, offset,
        // roundingMode, smallestUnit, timeZoneName.
        let cal =
            self.zdt_read_string_option(opts_arg, "calendarName", ZdtOp::ValidateShowCalendarName)?;
        self.mov(cal_reg, cal)?;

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

        let off = self.zdt_read_string_option(opts_arg, "offset", ZdtOp::ValidateShowOffset)?;
        self.mov(offset_reg, off)?;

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

        let tz =
            self.zdt_read_string_option(opts_arg, "timeZoneName", ZdtOp::ValidateShowTimeZoneName)?;
        self.mov(tz_reg, tz)?;

        self.out.bind(format_label)?;
        let formatted = self.zdt_host(
            ZdtOp::ToString,
            &[
                receiver, cal_reg, digits_reg, offset_reg, mode_reg, unit_reg, tz_reg,
            ],
        )?;
        Ok((formatted, 1))
    }

    fn temporal_zdt_get_time_zone_transition(&mut self, first: i32) -> Result<(i32, usize)> {
        let receiver = first - 1;
        let param = first;
        self.zdt_host(ZdtOp::Require("getTimeZoneTransition"), &[receiver])?;

        let is_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[param], (0, 0), false)?;
        let not_undef = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_undef)], not_undef)?;
        self.throw_error(
            "TypeError",
            "Temporal.ZonedDateTime.prototype.getTimeZoneTransition requires a direction option",
        )?;
        self.out.bind(not_undef)?;

        let dir_reg = self.local()?;
        let is_str = self.temporal_host(TemporalOp::IsString, &[param])?;
        let obj_path = self.out.new_label();
        let do_lookup = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(is_str)], obj_path)?;
        let validated_str = self.zdt_host(ZdtOp::ValidateTransitionDirection, &[param])?;
        self.mov(dir_reg, validated_str)?;
        self.out.branch(opcode("op_jmp"), &[], do_lookup)?;

        self.out.bind(obj_path)?;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("directionParam must be a string or object"),
            &[param],
        )?;
        let key = self.constant(RuntimeValue::text("direction"))?;
        let raw = self.get_member((param, key))?;
        let raw_undef = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
        let has_dir = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(raw_undef)], has_dir)?;
        self.throw_error("RangeError", "direction must be \"next\" or \"previous\"")?;
        self.out.bind(has_dir)?;
        let prim = self.primitive(raw, (0, 0), Hint::String)?;
        let text = self.emit_call(Callee::Host(Host::ToStringValue), &[prim], (0, 0), false)?;
        let validated_opt = self.zdt_host(ZdtOp::ValidateTransitionDirection, &[text])?;
        self.mov(dir_reg, validated_opt)?;

        self.out.bind(do_lookup)?;
        let result = self.zdt_host(ZdtOp::GetTimeZoneTransition, &[receiver, dir_reg])?;
        Ok((result, 1))
    }

    fn temporal_zdt_diff(
        &mut self,
        name: &'static str,
        diff_op: ZdtDiffOp,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        self.zdt_host(ZdtOp::Require(name), &[receiver])?;
        let other = self.temporal_to_zoned_date_time(first, None)?;
        self.zdt_host(ZdtOp::CheckCalendarMatch, &[receiver, other])?;
        let [largest, inc, mode, smallest] = self.temporal_read_difference_options(first + 1)?;
        let dur = self.zdt_host(
            ZdtOp::Difference(diff_op),
            &[receiver, other, largest, inc, mode, smallest],
        )?;
        Ok((dur, 2))
    }

    /// One `Temporal.ZonedDateTime.prototype` method or getter.
    pub(super) fn temporal_zoned_date_time_method(
        &mut self,
        name: &'static str,
        first: i32,
    ) -> Result<(i32, usize)> {
        let receiver = first - 1;
        match name {
            "toLocaleString" => {
                self.zdt_host(ZdtOp::Require(name), &[receiver])?;
                self.temporal_locale(receiver)
            }
            "withPlainTime" => self.temporal_dt_with_plain_time(first, true),
            "round" => self.temporal_dt_round(first, true),
            "with" => {
                self.zdt_host(ZdtOp::Require(name), &[receiver])?;
                self.require_partial_date_time(first,"First argument to Temporal.ZonedDateTime.prototype.with must be a partial Temporal object")?;
                let calendar = self.temporal_host(TemporalOp::CalendarSlot, &[receiver])?;
                let fields = self.temporal_read_zdt_fields(first, calendar, true)?;
                let options = self.temporal_read_zdt_from_options(first + 1)?;
                let mut args = vec![calendar];
                args.extend(fields);
                args.extend(options);
                args.push(receiver);
                Ok((self.zdt_host(ZdtOp::With, &args)?, 2))
            }
            "add" | "subtract" => {
                self.zdt_host(ZdtOp::Require(name), &[receiver])?;
                let dur = self.temporal_to_duration(first)?;
                let overflow = self.temporal_read_overflow(
                    first + 1,
                    "options argument is not an object or undefined",
                )?;
                Ok((
                    self.zdt_host(ZdtOp::Add(name == "subtract"), &[receiver, dur, overflow])?,
                    2,
                ))
            }
            "equals" => {
                // Comparing two branded values needs no intermediate clone.
                let result = self.zdt_host(ZdtOp::Equals, &[receiver, first])?;
                let done = self.out.new_label();
                self.out
                    .branch(opcode("op_jnundefined_or_null"), &[Register(result)], done)?;
                let other = self.temporal_to_zoned_date_time(first, None)?;
                let eq = self.zdt_host(ZdtOp::Equals, &[receiver, other])?;
                self.mov(result, eq)?;
                self.out.bind(done)?;
                Ok((result, 1))
            }
            "until" => self.temporal_zdt_diff("until", ZdtDiffOp::Until, first),
            "since" => self.temporal_zdt_diff("since", ZdtDiffOp::Since, first),
            "withTimeZone" => {
                let res = self.zdt_host(ZdtOp::WithTimeZone, &[receiver, first])?;
                Ok((res, 1))
            }
            "withCalendar" => {
                let res = self.zdt_host(ZdtOp::WithCalendar, &[receiver, first])?;
                Ok((res, 1))
            }
            "getTimeZoneTransition" => self.temporal_zdt_get_time_zone_transition(first),
            "toString" => self.temporal_zdt_to_string(first),
            _ => {
                let value = self.zdt_host(ZdtOp::Get(name), &[receiver])?;
                Ok((value, 0))
            }
        }
    }
}
