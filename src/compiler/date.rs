// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. The constructor, static and prototype entry
// points follow WebKit Source/JavaScriptCore/runtime/{DateConstructor,DatePrototype}.cpp.
// See WEBKIT-LICENSES and the repository's COPYING.LIB.

//! Date values live in traced object slots. The VM evaluates conversions,
//! captures setter receivers, and performs new.target lookup. Calendar
//! operations share the script execution's zone cache.

mod frame;
mod zone;
use crate::calendar;
use crate::date_utc::{self, UtcDate};
use crate::interpreter::{Error, ObjectRef, Runtime, RuntimeValue, Site};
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
    ToString(Format),
}

#[derive(Clone, Copy)]
pub(super) enum Date {
    Construct,
    CopyInput,
    Create,
    Call,
    ReadTime,
    Invoke(Method),
    Utc,
    Parse,
    Now,
    JsonReceiver,
    NonFinite,
    /// Missing property on an unrelated receiver.
    Missing,
}

impl Date {
    pub(super) fn takes_receiver(self) -> bool {
        matches!(self, Self::Missing)
    }

    /// `<expression>.<name>(...)` for a Date method. None if the name is not supported.
    pub(super) fn method(name: &str) -> Option<Method> {
        let method = match name {
            "getTime" => Method::GetTime,
            "setTime" => Method::SetTime,
            "toISOString" => Method::ToIsoString,
            "toUTCString" | "toGMTString" => Method::ToUtcString,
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
        Some(method)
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
            Self::Call => to_string_or_value_of(false, now(), offset, zone),
            Self::ReadTime => number(
                args[0]
                    .date_value()
                    .ok_or_else(|| runtime.throw_type_error("Type error", site))?,
            ),
            Self::CopyInput => match args[0].date_value() {
                Some(time) => number(time),
                None => Ok(args[0].clone()),
            },
            Self::Create => runtime.create_date(&args[0], &args[1], args[2].try_to_number()?),
            Self::Construct => {
                let time = match args {
                    [] => now(),
                    [text] if text.is_string_like() => zone
                        .parse(&text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?)
                        .ok_or(unsupported)?,
                    [value] => value.try_to_number()?,
                    _ => zone
                        .components(&numbers(args, 7).ok_or_else(|| unsupported.clone())?)
                        .ok_or(unsupported)?,
                };
                number(calendar::time_clip(time))
            }
            Self::Invoke(method) => {
                let RuntimeValue::Object(object) = &args[0] else {
                    return Err(Error::Heap);
                };
                method.call(
                    offset,
                    object,
                    args[1].try_to_number()?,
                    &args[2..],
                    runtime,
                    site,
                    zone,
                )
            }
            Self::Utc => number(date_utc::date_utc(&numbers(args, 7).ok_or(unsupported)?)),
            Self::Parse => {
                let units = args[0].try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
                let time = zone.parse(&units).ok_or(unsupported)?;
                number(calendar::time_clip(time))
            }
            Self::Now => number(now()),
            Self::Missing => Err(unsupported),
            Self::JsonReceiver => {
                if args[0].as_scalar().is_some_and(Word::is_undefined_or_null) {
                    return Err(
                        runtime.throw_type_error("Date.prototype.toJSON requires an object", site)
                    );
                }
                runtime.construct_object(args.first(), offset)
            }
            Self::NonFinite => Ok(Word::from_bool(
                args[0]
                    .as_scalar()
                    .and_then(Word::as_number)
                    .is_some_and(|n| !n.is_finite()),
            )
            .into()),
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
                // The frame captured [[DateValue]] before ToNumber. On an invalid
                // base, only the year setters may replace it. Other setters must
                // preserve any writes made by the argument conversion hooks.
                if time.is_nan() && !matches!(field, SetField::Year | SetField::FullYear) {
                    return number(f64::NAN);
                }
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
            Self::ToString(format) => {
                let text = zone.format(format, time).ok_or_else(unsupported)?;
                Ok(RuntimeValue::text(&text))
            }
        }
    }
}

/// The VM has already converted these arguments, including any hooks.
/// Missing arguments stay absent for the calendar operation's defaults.
fn numbers(args: &[RuntimeValue], limit: usize) -> Option<Vec<f64>> {
    args.iter()
        .take(limit)
        .map(|v| v.as_scalar()?.as_number())
        .collect()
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
            Some(_) if matches!(arg,RuntimeValue::Object(o) if !o.can_format_date()?) => {
                Err(Error::Unsupported {
                    offset,
                    opcode: "Date print conversion",
                })
            }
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

pub(super) fn is_method_key(key: &RuntimeValue) -> bool {
    key.as_utf16().is_some_and(|units| {
        units.len() <= 24 && {
            let name = String::from_utf16_lossy(units);
            matches!(name.as_ref(), "valueOf" | "toString" | "toJSON")
                || Date::method(&name).is_some()
        }
    })
}
