// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
// Original Rust glue is BSD-3-Clause. Adaptations of WebKit
// Source/JavaScriptCore/runtime/{DateConstructor,DateConversion,DatePrototype}.cpp
// retain their upstream terms. See src/embedding/NOTICE and COPYING.LIB.

use super::prototypes::Intrinsic;
use super::{
    Chain, Entry, Failure, Key, Object, OpaqueJSContext, Properties, Property, Value, Values,
    fresh_id, regexp, value,
};
use crate::date_utc::UtcDate;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

// An ICU calendar is local to the operation. It never enters the group heap.
#[cfg(feature = "system-icu")]
fn zone() -> Result<crate::date_zone::DateCache, Failure> {
    crate::date_zone::DateCache::host().map_err(|_| Failure::Unsupported)
}

fn parse(text: &[u16]) -> Result<UtcDate, Failure> {
    #[cfg(feature = "system-icu")]
    let time = zone()?.date_parse(text);
    #[cfg(not(feature = "system-icu"))]
    let time = crate::date_legacy::date_parse(text, |_, _| Default::default());
    Ok(UtcDate::new(time))
}

fn components(args: &[f64]) -> Result<UtcDate, Failure> {
    #[cfg(feature = "system-icu")]
    let time = zone()?.date_from_components(args, crate::calendar::TimeType::LocalTime);
    #[cfg(not(feature = "system-icu"))]
    let time = crate::date_utc::date_utc(args);
    Ok(UtcDate::new(time))
}

pub(super) fn format_date(date: UtcDate) -> Result<String, Failure> {
    if !date.get_time().is_finite() {
        return Ok("Invalid Date".into());
    }
    #[cfg(feature = "system-icu")]
    {
        Ok(zone()?.to_date_time_string(date.get_time()))
    }
    #[cfg(not(feature = "system-icu"))]
    {
        use crate::calendar::{MONTH_NAME, WEEKDAY_NAME, ms_to_utc_gregorian_date_time};
        let t = ms_to_utc_gregorian_date_time(date.get_time());
        Ok(format!(
            "{} {} {:02} {}{:04} {:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
            WEEKDAY_NAME[((t.week_day() + 6) % 7) as usize],
            MONTH_NAME[t.month() as usize],
            t.month_day(),
            if t.year() < 0 { "-" } else { "" },
            t.year().unsigned_abs(),
            t.hour(),
            t.minute(),
            t.second()
        ))
    }
}

impl Value {
    pub(in crate::embedding) fn date(&self) -> Option<UtcDate> {
        if let Self::Object(object) = self
            && let Object::Data { properties, .. } = object.as_ref()
        {
            return properties.date;
        }
        None
    }
}

// Only the built-in conversions can run. A data slot with the same name
// shadows the corresponding method, including on Date.prototype itself.
fn methods<const N: usize>(
    values: &Values,
    id: usize,
    names: [&str; N],
    mut probes: Option<&mut usize>,
) -> Result<[bool; N], Failure> {
    let keys = names.map(|name| name.encode_utf16().collect::<Vec<_>>());
    let mut available = [true; N];
    for level in Chain::new(values, Some(id)) {
        // A repeated Date under a long prototype chain must also fit the
        // serializer's total lookup budget.
        if let Some(left) = probes.as_deref_mut() {
            *left = left.checked_sub(1).ok_or(Failure::Execution)?;
        }
        let (_, _, props) = level?;
        for (found, key) in available.iter_mut().zip(&keys) {
            *found &= !props.lookup.contains_key(key.as_slice());
        }
        if props.intrinsic == Some(Intrinsic::Date) {
            return Ok(available);
        }
    }
    Ok([false; N])
}

pub(super) fn uses_date_json(
    values: &Values,
    id: usize,
    date: UtcDate,
    probes: &mut usize,
) -> Result<bool, Failure> {
    let [json, number, text, iso] = methods(
        values,
        id,
        ["toJSON", "valueOf", "toString", "toISOString"],
        Some(probes),
    )?;
    if !json {
        return Ok(false);
    }
    // A non-finite numeric primitive short-circuits before toISOString.
    // If valueOf is shadowed, the string fallback cannot take that path.
    if !date.get_time().is_finite() && number {
        return Ok(true);
    }
    if (!number && !text) || !iso || !date.get_time().is_finite() {
        return Err(Failure::Unsupported);
    }
    Ok(true)
}

#[derive(Clone, Copy)]
enum Hint {
    Number,
    String,
}

// Dates prefer a string for the default hint used by loose equality.
fn primitive(values: &Values, id: usize, hint: Hint) -> Result<Value, Failure> {
    let input = value(values, id)?;
    if let Some(function) = input.function() {
        return function.primitive(values, id);
    }
    if let Some(text) = super::typed::primitive(values, id)? {
        return Ok(text);
    }
    if let Some(receiver) = input.regexp_receiver() {
        return regexp::primitive(values, id, receiver);
    }
    if matches!(input, Value::Object(object) if matches!(object.as_ref(), Object::Data { .. }))
        && let Some(text) = error_text(values, id)?
    {
        return Ok(text);
    }
    let Some(date) = input.date() else {
        return Ok(input.clone());
    };
    let [numeric, string] = methods(values, id, ["valueOf", "toString"], None)?;
    if numeric && matches!(hint, Hint::Number) {
        return Ok(Value::Number(date.get_time()));
    }
    if string {
        return Ok(Value::String(format_date(date)?.encode_utf16().collect()));
    }
    if numeric {
        return Ok(Value::Number(date.get_time()));
    }
    Err(Failure::Unsupported)
}

// An Error converts through Error.prototype.toString once Object.prototype's
// valueOf has returned the object itself. A data slot that shadows either
// method, or a name or message that is not a primitive, is outside the subset.
fn error_text(values: &Values, id: usize) -> Result<Option<Value>, Failure> {
    let keys = ["valueOf", "toString"].map(|name| name.encode_utf16().collect::<Vec<_>>());
    let mut shadowed = false;
    let mut error = false;
    for level in Chain::new(values, Some(id)) {
        let (_, _, props) = level?;
        shadowed |= keys
            .iter()
            .any(|key| props.lookup.contains_key(key.as_slice()));
        if props.intrinsic == Some(Intrinsic::Error) {
            error = true;
            break;
        }
    }
    if !error {
        return Ok(None);
    }
    if shadowed {
        return Err(Failure::Unsupported);
    }
    let field = |name: &str, default: &str| -> Result<Vec<u16>, Failure> {
        let key: Vec<_> = name.encode_utf16().collect();
        let found = match OpaqueJSContext::property(values, id, Key::Name(&key))? {
            None => Value::Undefined,
            Some(Property::Handle(token)) => value(values, token)?.clone(),
            Some(_) => return Err(Failure::Unsupported),
        };
        match found {
            Value::Undefined => Ok(default.encode_utf16().collect()),
            Value::Object(_) | Value::Symbol(_) => Err(Failure::Unsupported),
            other => Ok(other.text()?.into_owned()),
        }
    };
    let name = field("name", "Error")?;
    let message = field("message", "")?;
    let text = match (name.is_empty(), message.is_empty()) {
        (true, _) => message,
        (false, true) => name,
        (false, false) => {
            let mut text = name;
            text.extend(": ".encode_utf16());
            text.extend(message);
            text
        }
    };
    Ok(Some(Value::String(text.into())))
}

pub(super) fn string_input(values: &Values, id: usize) -> Result<Value, Failure> {
    primitive(values, id, Hint::String)
}

pub(super) fn number(values: &Values, id: usize) -> Result<f64, Failure> {
    primitive(values, id, Hint::Number)?.number()
}

fn construct(values: &Values, args: &[usize]) -> Result<UtcDate, Failure> {
    // Validate even ignored arguments, without coercing any past the seventh.
    for &id in args {
        value(values, id)?;
    }
    match args {
        [] => {
            let ms = match SystemTime::now().duration_since(UNIX_EPOCH) {
                Ok(elapsed) => elapsed.as_millis() as f64,
                Err(before) => -(before.duration().as_secs_f64() * 1000.0).ceil(),
            };
            Ok(UtcDate::clipped(ms))
        }
        &[id] => {
            let input = value(values, id)?;
            // Copy the internal time directly, even when valueOf is shadowed.
            if let Some(date) = input.date() {
                return Ok(date);
            }
            let input = match input {
                Value::Object(o) => o.unbox()?,
                Value::Exception(_) => return Err(Failure::Unsupported),
                other => other,
            };
            match input {
                Value::String(text) => parse(text),
                _ => Ok(UtcDate::clipped(input.number()?)),
            }
        }
        _ => {
            let mut fields = [0.0; 7];
            for (field, &id) in fields.iter_mut().zip(args) {
                *field = number(values, id)?;
            }
            components(&fields[..args.len().min(7)])
        }
    }
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn make_date(&self, args: &[usize]) -> Result<usize, Failure> {
        // Copying a Date reads its internal time even if valueOf is shadowed.
        let live = match args {
            [id] => self.live_date_slot(*id).transpose()?.map(UtcDate::new),
            _ => None,
        };
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let date = match live {
            Some(date) => date,
            None => construct(&values, args)?,
        };
        let id = fresh_id().ok_or(Failure::Execution)?;
        self.register_objects([id]).ok_or(Failure::Execution)?;
        let properties = Properties {
            prototype: Some(self.prototypes.date),
            date: Some(date),
            ..Properties::default()
        };
        let object = Object::Data {
            id,
            array: false,
            properties: Box::new(properties),
        };
        values.insert(
            id,
            Entry {
                value: Value::Object(Arc::new(object)),
                protections: 0,
            },
        );
        Ok(id)
    }

    pub(in crate::embedding) fn numeric_input(&self, id: usize) -> Result<Value, Failure> {
        let values = self.values.lock().map_err(|_| Failure::Execution)?;
        if let Some(owner) = conversion_owner(&values, id) {
            drop(values);
            return self.live_conversion(owner, id, true);
        }
        numeric_input(&values, id)
    }

    pub(in crate::embedding) fn string_input(&self, id: usize) -> Result<Value, Failure> {
        let values = self.values.lock().map_err(|_| Failure::Execution)?;
        if let Some(owner) = conversion_owner(&values, id) {
            drop(values);
            return self.live_conversion(owner, id, false);
        }
        string_input(&values, id)
    }

    pub(in crate::embedding) fn equal(&self, a: usize, b: usize) -> Result<bool, Failure> {
        let values = self.values.lock().map_err(|_| Failure::Execution)?;
        equal(&values, a, b)
    }
}

fn conversion_owner(values: &Values, id: usize) -> Option<usize> {
    let (_, p) = super::mutation::data(values.get(&id))?;
    if p.date.is_some() || p.regexp.is_some() || p.error_kind.is_some() || p.typed.is_some() {
        return p.live_owner;
    }
    None
}

pub(super) fn numeric_input(values: &Values, id: usize) -> Result<Value, Failure> {
    primitive(values, id, Hint::Number)
}

pub(super) fn equal(values: &Values, a: usize, b: usize) -> Result<bool, Failure> {
    let (left, right) = (value(values, a)?, value(values, b)?);
    if left.ty() == right.ty()
        || matches!(left, Value::Null | Value::Undefined)
        || matches!(right, Value::Null | Value::Undefined)
    {
        return left.equal(right);
    }
    primitive(values, a, Hint::String)?.equal(&primitive(values, b, Hint::String)?)
}
