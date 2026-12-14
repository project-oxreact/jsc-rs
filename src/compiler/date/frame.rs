// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Diagnostics and conversion order follow
// WebKit Source/JavaScriptCore/runtime/DatePrototype.cpp. See WEBKIT-LICENSES
// and the repository's COPYING.LIB.
//! Date intrinsic frames use the caller's stack, budget and exception handlers.
use super::{Date, Format, Method};
use crate::compiler::{Compiler, Error, Result, builtins::Host, conversion::Hint};
use crate::compiler::{Register, RuntimeValue, Word, opcode};
use crate::interpreter::{Callee, FIRST_ARGUMENT};

impl Compiler<'_> {
    fn date_step(&mut self, step: Date, args: &[i32]) -> Result<i32> {
        self.emit_call(Callee::Host(Host::Date(step)), args, (0, 0), false)
    }

    pub(in crate::compiler) fn date_call(&mut self) -> Result<(i32, usize)> {
        Ok((self.date_step(Date::Call, &[])?, 0))
    }

    pub(in crate::compiler) fn date_constructor(&mut self, count: u8) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let target = first - 1;
        let mut args = Vec::new();
        if count == 1 {
            // An actual Date is copied without asking for its conversion hooks.
            let input = self.date_step(Date::CopyInput, &[first])?;
            args.push(self.primitive(input, (0, 0), Hint::Default)?);
        } else {
            for i in 0..i32::from(count) {
                args.push(self.numeric_input(first + i)?);
            }
        }
        let time = self.date_step(Date::Construct, &args)?;
        let prototype = self.iterator_member(target, "prototype")?;
        Ok((
            self.date_step(Date::Create, &[target, prototype, time])?,
            usize::from(count),
        ))
    }

    pub(in crate::compiler) fn date_method(
        &mut self,
        name: &str,
        count: u8,
    ) -> Result<(i32, usize)> {
        let first = FIRST_ARGUMENT as i32;
        let receiver = first - 1;
        let mut args = Vec::new();
        let op = match name {
            "[Symbol.toPrimitive]" => return self.date_primitive(receiver, first, count),
            "toJSON" => return Ok((self.date_json(receiver)?, 0)),
            "toLocaleString" | "toLocaleDateString" | "toLocaleTimeString" => {
                use crate::intl_date_time_format::DateDefaults;
                let time = self.date_step(Date::ReadTime, &[receiver])?;
                // An invalid date returns before locale iteration or option reads.
                let invalid = self.date_step(Date::NonFinite, &[time])?;
                let valid = self.out.new_label();
                self.out
                    .branch(opcode("op_jfalse"), &[Register(invalid)], valid)?;
                let text = self.constant(RuntimeValue::text("Invalid Date"))?;
                self.emit("op_ret", &[Register(text)])?;
                self.out.bind(valid)?;
                let mode = match name {
                    "toLocaleDateString" => DateDefaults::Date,
                    "toLocaleTimeString" => DateDefaults::Time,
                    _ => DateDefaults::Both,
                };
                let undefined = self.constant(Word::UNDEFINED)?;
                let (formatter, arity) = self.datetime_options(undefined, undefined, Some(mode))?;
                let result = self.emit_call(
                    Callee::Host(Host::IntlDateTimeMethod("")),
                    &[formatter, time],
                    (0, 0),
                    false,
                )?;
                return Ok((result, arity));
            }
            "toTemporalInstant" => {
                let time = self.date_step(Date::ReadTime, &[receiver])?;
                let instant = self.emit_call(
                    Callee::Host(Host::Temporal(
                        crate::compiler::temporal::TemporalOp::InstantFromEpochMilliseconds,
                    )),
                    &[time],
                    (0, 0),
                    false,
                )?;
                return Ok((instant, 0));
            }
            "now" => Date::Now,
            "parse" => {
                let primitive = self.primitive(first, (0, 0), Hint::Join)?;
                args.push(self.emit_call(
                    Callee::Host(Host::ToStringValue),
                    &[primitive],
                    (0, 0),
                    false,
                )?);
                return Ok((self.date_step(Date::Parse, &args)?, 1));
            }
            "UTC" => Date::Utc,
            _ => {
                let method = match name {
                    "toString" => Method::ToString(Format::DateAndTime),
                    "valueOf" => Method::GetTime,
                    _ => match Date::method(name) {
                        Some(method) => method,
                        _ => {
                            return Err(Error::Unsupported {
                                offset: 0,
                                feature: "Date method",
                            });
                        }
                    },
                };
                // Brand check and time snapshot precede any argument hooks.
                args.push(receiver);
                args.push(self.date_step(Date::ReadTime, &[receiver])?);
                if !matches!(method, Method::Set { .. } | Method::SetTime) {
                    return Ok((self.date_step(Date::Invoke(method), &args)?, 0));
                }
                Date::Invoke(method)
            }
        };
        for i in 0..i32::from(count) {
            args.push(self.numeric_input(first + i)?);
        }
        Ok((self.date_step(op, &args)?, usize::from(count)))
    }

    fn date_primitive(&mut self, receiver: i32, hint: i32, count: u8) -> Result<(i32, usize)> {
        let object = self.conversion_test("op_is_object", receiver)?;
        let check = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(object)], check)?;
        self.throw_error(
            "TypeError",
            "Date.prototype[Symbol.toPrimitive] expected |this| to be an object.",
        )?;
        self.out.bind(check)?;
        if count == 0 {
            self.throw_error(
                "TypeError",
                "Date.prototype[Symbol.toPrimitive] expected a first argument.",
            )?;
            return Ok((receiver, 0));
        }
        let string = self.out.new_label();
        let number = self.out.new_label();
        for (name, label) in [("default", string), ("string", string), ("number", number)] {
            let key = self.constant(RuntimeValue::text(name))?;
            self.out.branch(
                opcode("op_jstricteq"),
                &[Register(hint), Register(key)],
                label,
            )?;
        }
        self.throw_error(
            "TypeError",
            "Expected primitive hint to match one of 'default', 'number', 'string'.",
        )?;
        self.out.bind(string)?;
        let value = self.ordinary_primitive(receiver, Hint::Join)?;
        self.emit("op_ret", &[Register(value)])?;
        self.out.bind(number)?;
        Ok((self.ordinary_primitive(receiver, Hint::Element)?, 1))
    }

    fn date_json(&mut self, receiver: i32) -> Result<i32> {
        let object = self.date_step(Date::JsonReceiver, &[receiver])?;
        let value = self.primitive(object, (0, 0), Hint::Element)?;
        let invalid = self.date_step(Date::NonFinite, &[value])?;
        let iso = self.out.new_label();
        self.out
            .branch(opcode("op_jfalse"), &[Register(invalid)], iso)?;
        let null = self.constant(Word::NULL)?;
        self.emit("op_ret", &[Register(null)])?;
        self.out.bind(iso)?;
        let method = self.iterator_member(object, "toISOString")?;
        let callable = self.conversion_test("op_is_callable", method)?;
        let invoke = self.out.new_label();
        self.out
            .branch(opcode("op_jtrue"), &[Register(callable)], invoke)?;
        self.throw_error("TypeError", "toISOString is not a function")?;
        self.out.bind(invoke)?;
        self.emit_call_with_receiver(Callee::Register(method), &[], (0, 0), false, Some(object))
    }
}
