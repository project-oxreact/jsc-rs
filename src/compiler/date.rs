// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. The constructor, static and prototype entry
// points follow WebKit Source/JavaScriptCore/runtime/{DateConstructor,DatePrototype}.cpp.
// See WEBKIT-LICENSES and the repository's COPYING.LIB.

//! `Date` for compiled scripts: `new Date(...)`, `Date.UTC`, `Date.parse`, `Date.now` and
//! the instance methods below, resolved by name at compile time like the other builtins.
//!
//! A Date is an object cell of the traced heap with an internal time value
//! ([`crate::interpreter::ObjectRef::date_value`]). Every number crossing this boundary is
//! the plain f64 of [`crate::date_utc`] or [`crate::date_zone`]; this module converts
//! arguments, picks the method and stores the result.
//!
//! # Supported
//!
//! * `new Date()`, `new Date(value)` for a number, a string or another Date, and
//!   `new Date(year, month, ...)`.
//! * `Date.UTC`, `Date.parse`, `Date.now`.
//! * `getTime`, `valueOf`, `setTime`, the UTC getters and setters, `toISOString`,
//!   `toUTCString` (`toGMTString`) and `toJSON`.
//! * The local getters and setters, `getTimezoneOffset`, `getYear`, `setYear`, `toString`,
//!   `toDateString`, `toTimeString`, `print(date)`, a string with no zone of its own, and
//!   `new Date(year, month, ...)`, in the host zone, only with the `system-icu` feature.
//!   Without it these calls fail with `Unsupported`. Nothing assumes a zone.
//!
//! # Unsupported, always with an `Unsupported` error
//!
//! * `Date()` called as a function, and the locale methods, `Symbol.toPrimitive`,
//!   subclassing and `instanceof Date`. A method that is not listed above fails to compile.
//! * A receiver that is not a Date. The VM cannot yet throw a TypeError there.
//! * An argument that is a non-Date object, since converting it would run user code.
//! * String conversion of a Date by `+`, a template, `String`, `parseInt` or a string method
//!   argument, and loose equality with anything but null, undefined or an object. A Date
//!   is fine as a number (`d2 - d1`, `+d`, `Math.floor(d)`) and as a `<` operand.

mod zone;
use super::{Compiler, ExprId, Program, Result, builtins::Host};
use crate::calendar;
use crate::date_utc::{self, UtcDate};
use crate::interpreter::{Callee, Error, ObjectRef, Runtime, RuntimeValue, Site};
use crate::parser::ExprKind;
use crate::values::ValueBits as Word;
use std::borrow::Cow;
pub(super) use zone::Zone;

#[derive(Clone, Copy)]
pub(super) enum Format {
    DateAndTime,
    Date,
    Time,
}

#[derive(Clone, Copy)]
pub(super) enum Field {
    FullYear,
    Month,
    Date,
    Day,
    Hours,
    Minutes,
    Seconds,
    Milliseconds,
    /// Local only.
    TimezoneOffset,
    /// Local only: `getYear`.
    Year,
}

#[derive(Clone, Copy)]
pub(super) enum SetField {
    Milliseconds,
    Seconds,
    Minutes,
    Hours,
    Date,
    Month,
    FullYear,
    /// Local only: `setYear`.
    Year,
}

impl SetField {
    /// The most arguments the setter reads, as in `DatePrototype.cpp`.
    fn arity(self) -> usize {
        match self {
            Self::Milliseconds | Self::Date | Self::Year => 1,
            Self::Seconds | Self::Month => 2,
            Self::Minutes => 3,
            Self::Hours => 4,
            Self::FullYear => 3,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Method {
    Get { field: Field, utc: bool },
    Set { field: SetField, utc: bool },
    GetTime,
    SetTime,
    ToIsoString,
    ToUtcString,
    ToJson,
    ToString(Format),
}

#[derive(Clone, Copy)]
pub(super) enum Date {
    /// `new Date(...)`. The first argument is the fresh object to initialize.
    Construct,
    Utc,
    Parse,
    Now,
    /// The receiver is the first argument.
    Method(Method),
}

impl Date {
    pub(super) fn takes_receiver(self) -> bool {
        matches!(self, Self::Method(_))
    }

    /// `Date.<name>(...)` on the unshadowed global.
    pub(super) fn static_method(name: &str) -> Option<Self> {
        Some(match name {
            "UTC" => Self::Utc,
            "parse" => Self::Parse,
            "now" => Self::Now,
            _ => return None,
        })
    }

    /// `<expression>.<name>(...)` for a Date method. None if the name is not supported.
    pub(super) fn method(name: &str) -> Option<Self> {
        let method = match name {
            "getTime" => Method::GetTime,
            "setTime" => Method::SetTime,
            "toISOString" => Method::ToIsoString,
            "toUTCString" | "toGMTString" => Method::ToUtcString,
            "toJSON" => Method::ToJson,
            "toDateString" => Method::ToString(Format::Date),
            "toTimeString" => Method::ToString(Format::Time),
            "getTimezoneOffset" => Method::Get {
                field: Field::TimezoneOffset,
                utc: false,
            },
            "getYear" => Method::Get {
                field: Field::Year,
                utc: false,
            },
            "setYear" => Method::Set {
                field: SetField::Year,
                utc: false,
            },
            _ => {
                let (setter, rest) = match (name.strip_prefix("get"), name.strip_prefix("set")) {
                    (Some(rest), _) => (false, rest),
                    (_, Some(rest)) => (true, rest),
                    _ => return None,
                };
                let (utc, rest) = rest
                    .strip_prefix("UTC")
                    .map_or((false, rest), |r| (true, r));
                if setter {
                    let field = match rest {
                        "Milliseconds" => SetField::Milliseconds,
                        "Seconds" => SetField::Seconds,
                        "Minutes" => SetField::Minutes,
                        "Hours" => SetField::Hours,
                        "Date" => SetField::Date,
                        "Month" => SetField::Month,
                        "FullYear" => SetField::FullYear,
                        _ => return None,
                    };
                    Method::Set { field, utc }
                } else {
                    let field = match rest {
                        "FullYear" => Field::FullYear,
                        "Month" => Field::Month,
                        "Date" => Field::Date,
                        "Day" => Field::Day,
                        "Hours" => Field::Hours,
                        "Minutes" => Field::Minutes,
                        "Seconds" => Field::Seconds,
                        "Milliseconds" => Field::Milliseconds,
                        _ => return None,
                    };
                    Method::Get { field, utc }
                }
            }
        };
        Some(Self::Method(method))
    }

    pub(super) fn call(
        self,
        offset: usize,
        args: &[RuntimeValue],
        runtime: &Runtime<'_>,
        site: Site<'_>,
        zone: &mut Zone,
    ) -> std::result::Result<RuntimeValue, Error> {
        let unsupported = Error::Unsupported {
            offset,
            opcode: "op_call",
        };
        let number = |n: f64| Ok(Word::from_number_purified(n).into());
        match self {
            Self::Construct => {
                let Some((RuntimeValue::Object(object), args)) = args.split_first() else {
                    return Err(unsupported);
                };
                let time = construct(args, zone).ok_or(unsupported)?;
                object.set_date_value(calendar::time_clip(time));
                Ok(RuntimeValue::Object(object.clone()))
            }
            Self::Utc => number(date_utc::date_utc(&numbers(args, 7).ok_or(unsupported)?)),
            Self::Parse => {
                let units = string(args.first()).ok_or_else(|| unsupported.clone())?;
                let time = zone.parse(&units).ok_or(unsupported)?;
                number(calendar::time_clip(time))
            }
            Self::Now => number(now()),
            Self::Method(method) => {
                let (object, time) = receiver(args).ok_or_else(|| unsupported.clone())?;
                method.call(offset, object, time, &args[1..], runtime, site, zone)
            }
        }
    }
}

/// `toString` and `valueOf` of a Date receiver, called through the names that strings share.
pub(super) fn to_string_or_value_of(
    value_of: bool,
    time: f64,
    offset: usize,
    zone: &mut Zone,
) -> std::result::Result<RuntimeValue, Error> {
    if value_of {
        return Ok(Word::from_number_purified(time).into());
    }
    let text = zone
        .format(Format::DateAndTime, time)
        .ok_or(Error::Unsupported {
            offset,
            opcode: "op_call",
        })?;
    Ok(RuntimeValue::text(&text))
}

impl Method {
    #[allow(clippy::too_many_arguments)]
    fn call(
        self,
        offset: usize,
        object: &ObjectRef,
        time: f64,
        args: &[RuntimeValue],
        runtime: &Runtime<'_>,
        site: Site<'_>,
        zone: &mut Zone,
    ) -> std::result::Result<RuntimeValue, Error> {
        let unsupported = || Error::Unsupported {
            offset,
            opcode: "op_call",
        };
        let number = |n: f64| Ok(Word::from_number_purified(n).into());
        let date = UtcDate::new(time);
        match self {
            Self::GetTime => number(time),
            Self::SetTime => {
                let mut date = date;
                let result = date.set_time(
                    numbers(args, 1)
                        .ok_or_else(unsupported)?
                        .first()
                        .copied()
                        .unwrap_or(f64::NAN),
                );
                object.set_date_value(date.get_time());
                number(result)
            }
            Self::Get { field, utc: true } => number(get_utc(date, field).ok_or_else(unsupported)?),
            Self::Get { field, utc: false } => {
                number(zone.get(field, time).ok_or_else(unsupported)?)
            }
            Self::Set { field, utc } => {
                let args = numbers(args, field.arity()).ok_or_else(unsupported)?;
                let mut stored = time;
                let result = if utc {
                    let mut date = date;
                    let result = set_utc(&mut date, field, &args).ok_or_else(unsupported)?;
                    stored = date.get_time();
                    result
                } else {
                    zone.set(field, &mut stored, &args)
                        .ok_or_else(unsupported)?
                };
                object.set_date_value(stored);
                number(result)
            }
            Self::ToIsoString => match date.to_iso_string() {
                Ok(text) => Ok(RuntimeValue::text(&text)),
                // The original throws a RangeError for an invalid date.
                Err(error) => Err(runtime.throw_range_error(&error.to_string(), site)),
            },
            Self::ToUtcString => Ok(RuntimeValue::text(&date.to_utc_string())),
            // toJSON on a Date: null for a non-finite time value, else toISOString.
            Self::ToJson if !time.is_finite() => Ok(Word::NULL.into()),
            Self::ToJson => date
                .to_iso_string()
                .map(|text| RuntimeValue::text(&text))
                .map_err(|_| unsupported()),
            Self::ToString(format) => {
                let text = zone.format(format, time).ok_or_else(unsupported)?;
                Ok(RuntimeValue::text(&text))
            }
        }
    }
}

/// The Date receiver of a method call, which the compiler passes as the first argument.
fn receiver(args: &[RuntimeValue]) -> Option<(&ObjectRef, f64)> {
    match args.first()? {
        RuntimeValue::Object(object) => Some((object, object.date_value()?)),
        _ => None,
    }
}

/// ToNumber for an argument. A Date converts by `valueOf`. Any other object would need
/// user code, so it is not converted.
fn number_of(value: &RuntimeValue) -> Option<f64> {
    match value {
        RuntimeValue::Object(object) => object.date_value(),
        _ => Some(value.to_number()),
    }
}

/// ToNumber of the first `limit` arguments, as `millisecondsFromComponents` and the setters
/// read them. Missing ones are left out for the callee's own defaults.
fn numbers(args: &[RuntimeValue], limit: usize) -> Option<Vec<f64>> {
    args.iter().take(limit).map(number_of).collect()
}

/// ToString of the argument of `Date.parse`: a string, or a primitive converted to one.
fn string(value: Option<&RuntimeValue>) -> Option<std::sync::Arc<[u16]>> {
    match value {
        None => Some(RuntimeValue::text("undefined").as_utf16()?.into()),
        Some(RuntimeValue::String(units)) => Some(units.clone()),
        Some(RuntimeValue::Object(_)) => None,
        Some(scalar) => Some(scalar.to_js_string().as_utf16()?.into()),
    }
}

/// `constructDate`: the time value for the arguments after the new object, not yet clipped.
fn construct(args: &[RuntimeValue], zone: &mut Zone) -> Option<f64> {
    match args {
        [] => Some(now()),
        [RuntimeValue::Object(object)] => object.date_value(),
        [RuntimeValue::String(units)] => zone.parse(units),
        [value] => number_of(value),
        _ => zone.components(&numbers(args, 7)?),
    }
}

/// `jsCurrentTime`: whole milliseconds since the epoch.
fn now() -> f64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => (elapsed.as_secs_f64() * 1000.0).floor(),
        Err(before) => -(before.duration().as_secs_f64() * 1000.0).ceil(),
    }
}

fn get_utc(date: UtcDate, field: Field) -> Option<f64> {
    Some(match field {
        Field::FullYear => date.get_utc_full_year(),
        Field::Month => date.get_utc_month(),
        Field::Date => date.get_utc_date(),
        Field::Day => date.get_utc_day(),
        Field::Hours => date.get_utc_hours(),
        Field::Minutes => date.get_utc_minutes(),
        Field::Seconds => date.get_utc_seconds(),
        Field::Milliseconds => date.get_utc_milliseconds(),
        // There is no UTC form of these.
        Field::TimezoneOffset | Field::Year => return None,
    })
}

fn set_utc(date: &mut UtcDate, field: SetField, args: &[f64]) -> Option<f64> {
    Some(match field {
        SetField::Milliseconds => date.set_utc_milliseconds(args),
        SetField::Seconds => date.set_utc_seconds(args),
        SetField::Minutes => date.set_utc_minutes(args),
        SetField::Hours => date.set_utc_hours(args),
        SetField::Date => date.set_utc_date(args),
        SetField::Month => date.set_utc_month(args),
        SetField::FullYear => date.set_utc_full_year(args),
        SetField::Year => return None,
    })
}

/// Arguments of `print`, with each Date shown as `toString` does. Without a zone a Date
/// cannot be shown, and the call is unsupported.
pub(super) fn printable<'a>(
    offset: usize,
    args: &'a [RuntimeValue],
    zone: &mut Zone,
) -> std::result::Result<Cow<'a, [RuntimeValue]>, Error> {
    let wrapper = |arg: &RuntimeValue| matches!(arg, RuntimeValue::Object(object) if object.is_primitive_wrapper());
    if args
        .iter()
        .all(|arg| arg.date_value().is_none() && !wrapper(arg))
    {
        return Ok(Cow::Borrowed(args));
    }
    args.iter()
        .map(|arg| match arg.date_value() {
            // A number, boolean or string object prints as the value it holds.
            None => match arg {
                RuntimeValue::Object(object) => {
                    Ok(object.boxed_primitive()?.unwrap_or_else(|| arg.clone()))
                }
                _ => Ok(arg.clone()),
            },
            Some(time) => zone
                .format(Format::DateAndTime, time)
                .map(|text| RuntimeValue::text(&text))
                .ok_or(Error::Unsupported {
                    offset,
                    opcode: "op_call",
                }),
        })
        .collect::<std::result::Result<Vec<_>, _>>()
        .map(Cow::Owned)
}

impl Compiler<'_> {
    /// `new Date(...)` on the unshadowed global. The object is allocated here and
    /// initialized by the call, which has no access to the heap.
    pub(super) fn construct_date(
        &mut self,
        p: &Program,
        callee: ExprId,
        arguments: &[ExprId],
        call: (usize, usize),
        depth: u16,
    ) -> Result<i32> {
        let offset = call.0;
        let ExprKind::Identifier(name) = &p.expr(callee).kind else {
            return Err(super::Error::Unsupported {
                offset,
                feature: "constructor",
            });
        };
        if name != "Date" || self.binding(name).is_some() {
            return Err(super::Error::Unsupported {
                offset,
                feature: "constructor",
            });
        }
        let object = self.local()?;
        self.emit(
            "op_new_object",
            &[super::Register(object), super::Unsigned(0)],
        )?;
        let mut inputs = vec![object];
        for &argument in arguments {
            inputs.push(self.expr(p, argument, depth)?);
        }
        self.emit_call(
            Callee::Host(Host::Date(Date::Construct)),
            &inputs,
            call,
            true,
        )
    }
}
