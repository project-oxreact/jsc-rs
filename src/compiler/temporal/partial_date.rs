// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//! Observable operations run in VM frames. Host operations consume only
//! converted fields, validated options and branded slots.
use super::*;
use crate::temporal::partial_date::PartialKind::{self, *};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PartialFrame {
    Call,
    Construct,
    From,
    Compare,
    Method(&'static str),
}
impl PartialFrame {
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Call | Self::Construct | Self::Compare => 2,
            Self::From
            | Self::Method(
                "equals" | "with" | "toPlainDate" | "add" | "subtract" | "until" | "since",
            ) => 1,
            Self::Method(_) => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartialOp {
    Validate(PartialKind),
    Create(PartialKind),
    Is(PartialKind),
    IsCalendarObject,
    Require(PartialKind, &'static str),
    CheckString(PartialKind),
    Parse(PartialKind),
    Clone,
    Fields(PartialKind),
    With,
    Equals,
    Compare,
    Get(&'static str),
    Format,
    LocaleOption(&'static str),
    LocaleFormat,
    ToDate,
    Difference(bool),
    AddFields(bool),
    AddDuration(bool),
    AddString(bool),
    FromDate(PartialKind),
}

impl Compiler<'_> {
    fn partial(&mut self, op: PartialOp, args: &[i32]) -> Result<i32> {
        self.temporal_host(TemporalOp::Partial(op), args)
    }

    fn partial_construct(&mut self, kind: PartialKind, first: i32) -> Result<(i32, usize)> {
        let (a, b, c, default) = match kind {
            YearMonth => (
                "Temporal.PlainYearMonth year property must be finite",
                "Temporal.PlainYearMonth month property must be finite",
                "Temporal.PlainYearMonth reference day must be finite",
                1,
            ),
            MonthDay => (
                "Temporal.PlainMonthDay month property must be finite",
                "Temporal.PlainMonthDay day property must be finite",
                "Temporal.PlainMonthDay reference year must be finite",
                1972,
            ),
        };
        let number = self.numeric_input(first)?;
        let left = self.temporal_host(TemporalOp::ToIntegerWithTruncation(a), &[number])?;
        let number = self.numeric_input(first + 1)?;
        let right = self.temporal_host(TemporalOp::ToIntegerWithTruncation(b), &[number])?;
        let calendar = self.temporal_host(TemporalOp::ValidateConstructorCalendar, &[first + 2])?;
        let reference = self.local()?;
        let fallback = self.constant(Word::from_i32(default))?;
        self.mov(reference, fallback)?;
        let missing =
            self.emit_call(Callee::Host(Host::IsUndefined), &[first + 3], (0, 0), false)?;
        let skip = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(missing)], skip)?;
        let number = self.numeric_input(first + 3)?;
        let converted = self.temporal_host(TemporalOp::ToIntegerWithTruncation(c), &[number])?;
        self.mov(reference, converted)?;
        self.out.bind(skip)?;
        let [y, m, d] = match kind {
            YearMonth => [left, right, reference],
            MonthDay => [reference, left, right],
        };
        self.partial(PartialOp::Validate(kind), &[y, m, d])?;
        let target = first - 1;
        let prototype = self.iterator_member(target, "prototype")?;
        Ok((
            self.partial(
                PartialOp::Create(kind),
                &[y, m, d, target, prototype, calendar],
            )?,
            4,
        ))
    }

    fn partial_options(&mut self, opts: Option<i32>) -> Result<i32> {
        match opts {
            Some(reg) => {
                self.temporal_read_overflow(reg, "options argument is not an object or undefined")
            }
            None => self.constant(Word::UNDEFINED),
        }
    }

    fn convert_partial(&mut self, kind: PartialKind, item: i32, opts: Option<i32>) -> Result<i32> {
        let result = self.local()?;
        let done = self.out.new_label();
        let normal = self.out.new_label();
        let primitive = self.out.new_label();
        let branded = self.partial(PartialOp::Is(kind), &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(branded)], normal)?;
        self.partial_options(opts)?;
        let cloned = self.partial(PartialOp::Clone, &[item])?;
        self.mov(result, cloned)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(normal)?;
        let obj = self.temporal_host(TemporalOp::IsObject, &[item])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(obj)], primitive)?;
        let calendar = self.calendar_for_bag(item)?;
        let DateFields {
            values: [d, m, code, y],
            era: [era, era_year],
            ..
        } = self.temporal_read_date_fields(item, kind == MonthDay, calendar)?;
        let overflow = self.partial_options(opts)?;
        let from = self.partial(
            PartialOp::Fields(kind),
            &[d, m, code, y, overflow, calendar, era, era_year],
        )?;
        self.mov(result, from)?;
        self.out.branch(opcode("op_jmp"), &[], done)?;

        self.out.bind(primitive)?;
        self.partial(PartialOp::CheckString(kind), &[item])?;
        self.partial_options(opts)?;
        let parsed = self.partial(PartialOp::Parse(kind), &[item])?;
        self.mov(result, parsed)?;
        self.out.bind(done)?;
        Ok(result)
    }

    fn partial_with(&mut self, kind: PartialKind, first: i32) -> Result<(i32, usize)> {
        let bad = self.out.new_label();
        let valid = self.out.new_label();
        let object = self.temporal_host(TemporalOp::IsObject, &[first])?;
        self.out
            .branch(opcode("op_jfalse"), &[Register(object)], bad)?;
        let branded = self.partial(PartialOp::IsCalendarObject, &[first])?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(branded)], bad)?;
        for key in ["calendar", "timeZone"] {
            let raw = self.iterator_member(first, key)?;
            let absent = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            self.out
                .branch(opcode("op_jfalse"), &[Register(absent)], bad)?;
        }
        self.out.branch(opcode("op_jmp"), &[], valid)?;
        self.out.bind(bad)?;
        self.throw_error("TypeError",match kind {
            YearMonth=>"First argument to Temporal.PlainYearMonth.prototype.with must be a partial Temporal object",
            MonthDay=>"First argument to Temporal.PlainMonthDay.prototype.with must be a partial Temporal object",
        })?;
        self.out.bind(valid)?;
        let calendar = self.temporal_host(TemporalOp::CalendarSlot, &[first - 1])?;
        let DateFields {
            values: [d, m, code, y],
            era: [era, era_year],
            any,
        } = self.temporal_read_date_fields(first, kind == MonthDay, calendar)?;
        let fields = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(any)], fields)?;
        self.throw_error(
            "TypeError",
            "Object must contain at least one Temporal date property",
        )?;
        self.out.bind(fields)?;
        let overflow = self.partial_options(Some(first + 1))?;
        Ok((
            self.partial(
                PartialOp::With,
                &[first - 1, d, m, code, y, overflow, calendar, era, era_year],
            )?,
            2,
        ))
    }

    fn partial_to_date(&mut self, kind: PartialKind, first: i32) -> Result<(i32, usize)> {
        let obj = self.temporal_host(TemporalOp::IsObject, &[first])?;
        let valid = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(obj)], valid)?;
        self.throw_error(
            "TypeError",
            match kind {
                YearMonth => "Temporal.PlainYearMonth.prototype.toPlainDate: item is not an object",
                MonthDay => "Temporal.PlainMonthDay.prototype.toPlainDate: item is not an object",
            },
        )?;
        self.out.bind(valid)?;
        if kind == MonthDay {
            let calendar = self.temporal_host(TemporalOp::CalendarSlot, &[first - 1])?;
            let any = self.local()?;
            let [era, era_year] = self.read_date_era(first, calendar, any)?;
            let year = self.local()?;
            let raw = self.iterator_member(first, "year")?;
            self.mov(year, raw)?;
            let missing = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
            let done = self.out.new_label();
            self.out
                .branch(opcode("op_jtrue"), &[Register(missing)], done)?;
            let number = self.numeric_input(raw)?;
            let converted = self.temporal_host(
                TemporalOp::ToIntegerWithTruncation("year must be finite"),
                &[number],
            )?;
            self.mov(year, converted)?;
            self.out.bind(done)?;
            return Ok((
                self.partial(PartialOp::ToDate, &[first - 1, year, era, era_year])?,
                1,
            ));
        }
        let raw = self.iterator_member(first, "day")?;
        let missing = self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
        let present = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(missing)], present)?;
        self.throw_error(
            "TypeError",
            "Temporal.PlainYearMonth.prototype.toPlainDate: item does not have a day field",
        )?;
        self.out.bind(present)?;
        let number = self.numeric_input(raw)?;
        let val = self.temporal_host(
            TemporalOp::ToPositiveIntegerWithTruncation("day property must be a positive integer"),
            &[number],
        )?;
        Ok((self.partial(PartialOp::ToDate, &[first - 1, val])?, 1))
    }

    fn partial_difference(&mut self, first: i32, since: bool) -> Result<(i32, usize)> {
        let other = self.convert_partial(YearMonth, first, None)?;
        let options = first + 1;
        self.temporal_host(
            TemporalOp::ValidateOptionsObject("options argument is not an object or undefined"),
            &[options],
        )?;
        let undefined = self.constant(Word::UNDEFINED)?;
        let mut args = vec![first - 1, other];
        for _ in 0..4 {
            let field = self.local()?;
            self.mov(field, undefined)?;
            args.push(field);
        }
        let done = self.out.new_label();
        let empty = self.emit_call(Callee::Host(Host::IsUndefined), &[options], (0, 0), false)?;
        self.out
            .branch(opcode("op_jtrue"), &[Register(empty)], done)?;
        for (index, key) in [
            "largestUnit",
            "roundingIncrement",
            "roundingMode",
            "smallestUnit",
        ]
        .iter()
        .enumerate()
        {
            let reg = args[index + 2];
            if *key == "roundingIncrement" {
                let raw = self.iterator_member(options, key)?;
                let missing =
                    self.emit_call(Callee::Host(Host::IsUndefined), &[raw], (0, 0), false)?;
                let skip = self.out.new_label();
                self.out
                    .branch(opcode("op_jtrue"), &[Register(missing)], skip)?;
                let number = self.numeric_input(raw)?;
                let valid = self.temporal_host(TemporalOp::ValidateRoundingIncrement, &[number])?;
                self.mov(reg, valid)?;
                self.out.bind(skip)?;
            } else {
                let text = self.intl_option_text(options, key)?;
                let valid = self.temporal_host(
                    if *key == "roundingMode" {
                        TemporalOp::ValidateRoundingMode
                    } else {
                        TemporalOp::ValidateUnitSyntax
                    },
                    &[text],
                )?;
                self.mov(reg, valid)?;
            }
        }
        self.out.bind(done)?;
        Ok((self.partial(PartialOp::Difference(since), &args)?, 2))
    }

    pub(in crate::compiler) fn temporal_partial(
        &mut self,
        kind: PartialKind,
        frame: PartialFrame,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let this = first - 1;
        match frame {
            PartialFrame::Call => {
                self.throw_error(
                    "TypeError",
                    match kind {
                        YearMonth => "calling PlainYearMonth constructor without new is invalid",
                        MonthDay => "calling PlainMonthDay constructor without new is invalid",
                    },
                )?;
                Ok((self.constant(Word::UNDEFINED)?, 0))
            }
            PartialFrame::Construct => self.partial_construct(kind, first),
            PartialFrame::From => Ok((self.convert_partial(kind, first, Some(first + 1))?, 2)),
            PartialFrame::Compare => {
                let a = self.convert_partial(kind, first, None)?;
                let b = self.convert_partial(kind, first + 1, None)?;
                Ok((self.partial(PartialOp::Compare, &[a, b])?, 2))
            }
            PartialFrame::Method(name) => {
                self.partial(PartialOp::Require(kind, name), &[this])?;
                match name {
                    "since" | "until" => self.partial_difference(first, name == "since"),
                    "add" | "subtract" => {
                        let subtract = name == "subtract";
                        self.temporal_date_add(
                            first,
                            TemporalOp::Partial(PartialOp::AddFields(subtract)),
                            TemporalOp::Partial(PartialOp::AddString(subtract)),
                            TemporalOp::Partial(PartialOp::AddDuration(subtract)),
                        )
                    }
                    "equals" => {
                        let other = self.convert_partial(kind, first, None)?;
                        Ok((self.partial(PartialOp::Equals, &[this, other])?, 1))
                    }
                    "with" => self.partial_with(kind, first),
                    "toPlainDate" => self.partial_to_date(kind, first),
                    "toLocaleString" => {
                        let (locales, options) = self.intl_locales_and_options()?;
                        let mut args = vec![this, locales];
                        for key in crate::temporal::partial_date::LOCALE_OPTIONS {
                            let value = match key {
                                "hour12" => self.iterator_member(options, key)?,
                                "fractionalSecondDigits" => {
                                    let v = self.iterator_member(options, key)?;
                                    self.primitive(v, (0, 0), Hint::Number)?
                                }
                                _ => self.intl_option_text(options, key)?,
                            };
                            args.push(self.partial(PartialOp::LocaleOption(key), &[value])?);
                        }
                        Ok((self.partial(PartialOp::LocaleFormat, &args)?, 2))
                    }
                    "toString" => {
                        self.temporal_host(
                            TemporalOp::ValidateOptionsObject(
                                "options argument is not an object or undefined",
                            ),
                            &[first],
                        )?;
                        let show = self.temporal_calendar_name(first)?;
                        Ok((self.partial(PartialOp::Format, &[this, show])?, 1))
                    }
                    _ => Ok((self.partial(PartialOp::Get(name), &[this])?, 0)),
                }
            }
        }
    }
}
