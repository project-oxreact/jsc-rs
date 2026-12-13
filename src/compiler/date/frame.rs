// SPDX-License-Identifier: BSD-3-Clause
//! Date intrinsic frames use the caller's stack, budget and exception handlers.
use super::{Date, Format, Method};
use crate::compiler::{Compiler, Error, Result, builtins::Host, conversion::Hint};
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
                        Some(Date::Method(method)) => method,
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
}
