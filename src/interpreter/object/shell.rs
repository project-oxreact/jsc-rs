// SPDX-License-Identifier: BSD-3-Clause
//! The shell-only `describe(value)` diagnostic. It reports the engine's own
//! value representation without running the value's conversion hooks or
//! exposing host addresses.

use super::typed::Slot;
use super::*;

// The native shell truncates after five million units. This engine's host
// string bound is lower, so use the same truncation shape at that bound.
const TRUNCATE_AT: usize = crate::interpreter::HOST_STRING_LIMIT;
const TRUNCATE_TO: usize = 1_000;

fn push_ascii(out: &mut Vec<u16>, text: &str) {
    out.extend(text.encode_utf16());
}

fn push_number(out: &mut Vec<u16>, word: Word) {
    if word.is_int32() {
        push_ascii(out, &format!("Int32: {}", word.as_i32().unwrap_or(0)));
        return;
    }
    let Some(number) = word.as_double() else {
        push_ascii(out, "INVALID");
        return;
    };
    push_ascii(out, &format!("Double: {}, ", number.to_bits() as i64));
    if number.is_nan() {
        push_ascii(out, "nan");
    } else if number == f64::INFINITY {
        push_ascii(out, "inf");
    } else if number == f64::NEG_INFINITY {
        push_ascii(out, "-inf");
    } else {
        push_ascii(out, &format!("{number:.6}"));
    }
}

impl Runtime<'_> {
    fn describe_string(&self, out: &mut Vec<u16>, value: &R, site: Site<'_>) -> Result<(), Error> {
        let length = value.string_len().unwrap_or(0);
        let truncated = length > TRUNCATE_AT;
        let content = if truncated {
            let mut prefix = Vec::with_capacity(TRUNCATE_TO);
            for index in 0..TRUNCATE_TO {
                prefix.push(value.code_unit_at(index).unwrap_or(0));
            }
            prefix
        } else {
            value
                .try_string_units(length)
                .map_err(|_| self.throw_range_error("Out of memory.", site))?
                .into_owned()
        };
        let is_eight_bit = content.iter().all(|&unit| unit <= u16::from(u8::MAX));
        push_ascii(out, "String");
        if value.is_rope() {
            push_ascii(out, " (rope)");
        }
        push_ascii(
            out,
            &format!(",8Bit:({}),length:({length}): ", u8::from(is_eight_bit)),
        );
        out.extend_from_slice(&content);
        if truncated {
            push_ascii(
                out,
                &format!(
                    "...[{} characters not shown]",
                    length.saturating_sub(TRUNCATE_TO)
                ),
            );
        }
        Ok(())
    }

    fn describe_object_class(&self, object: &ObjectRef) -> Result<String, Error> {
        if let Some(slot) = object.typed_slot() {
            return Ok(match slot {
                Slot::View(view) => format!("{}Array", view.element_type().name()),
                Slot::Buffer { .. } => "ArrayBuffer".into(),
                Slot::DataView(_) => "DataView".into(),
                Slot::Sort { .. } => "Sort".into(),
            });
        }
        if object.is_proxy() {
            return Ok("Proxy".into());
        }
        if object.is_array()? {
            return Ok("Array".into());
        }
        if object.is_arguments() {
            return Ok("Arguments".into());
        }
        if object.date_value().is_some() {
            return Ok("Date".into());
        }
        if object.is_regexp() {
            return Ok("RegExp".into());
        }
        if object.is_error() {
            return Ok("Error".into());
        }
        if object.is_promise() {
            return Ok("Promise".into());
        }
        if let Ok(Some(kind)) = self.realm.space.weak_collection_kind(object.identity()) {
            return Ok(match kind {
                crate::objects::CollectionKind::Map => "WeakMap".into(),
                crate::objects::CollectionKind::Set => "WeakSet".into(),
            });
        }
        if let Some(kind) = object.collection_kind() {
            return Ok(match kind {
                crate::objects::CollectionKind::Map => "Map".into(),
                crate::objects::CollectionKind::Set => "Set".into(),
            });
        }
        if let Some((kind, _)) = object.boxed_value() {
            return Ok(match kind {
                super::primitive_objects::Primitive::Number => "Number".into(),
                super::primitive_objects::Primitive::Boolean => "Boolean".into(),
                super::primitive_objects::Primitive::String => "String".into(),
                super::primitive_objects::Primitive::BigInt => "BigInt".into(),
            });
        }
        if object.is_symbol_wrapper() {
            return Ok("Symbol".into());
        }
        if object.is_callback() || object.is_callable().unwrap_or(false) {
            if object.generator_method().is_some() {
                return Ok("GeneratorFunction".into());
            }
            return Ok("Function".into());
        }
        Ok("Object".into())
    }

    fn describe_object(
        &self,
        out: &mut Vec<u16>,
        object: &ObjectRef,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let class = self.describe_object_class(object)?;
        push_ascii(out, "Object: ");
        push_ascii(out, &class);
        if class == "Array" {
            push_ascii(out, &format!(", length: {}", object.array_length()?));
        } else if let Some(slot) = object.typed_slot() {
            match slot {
                Slot::View(view) => push_ascii(out, &format!(", length: {}", view.length())),
                Slot::Buffer { buffer, .. } => {
                    push_ascii(out, &format!(", byteLength: {}", buffer.byte_length()));
                }
                Slot::DataView(_) | Slot::Sort { .. } => {}
            }
        }
        if matches!(class.as_str(), "Object" | "Error") {
            let keys = object.own_keys()?;
            let mut names = Vec::new();
            for key in keys {
                let Some(units) = key.as_string() else {
                    continue;
                };
                if names.is_empty() {
                    push_ascii(out, " {");
                } else {
                    push_ascii(out, ",");
                }
                let take = units.len().min(32);
                out.extend_from_slice(&units[..take]);
                if take < units.len() {
                    push_ascii(out, "...");
                }
                names.push(());
                if names.len() >= 8 {
                    break;
                }
            }
            if !names.is_empty() {
                push_ascii(out, "}");
            }
        }
        let _ = site;
        Ok(())
    }

    /// `describe(value)`: the shell's diagnostic description.
    pub(crate) fn describe(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        let Some(value) = args.first() else {
            return Ok(Word::UNDEFINED.into());
        };
        let mut out = Vec::new();
        match value {
            R::Scalar(word) if word.is_undefined() => push_ascii(&mut out, "Undefined"),
            R::Scalar(word) if word.is_null() => push_ascii(&mut out, "Null"),
            R::Scalar(word) if word.is_true() => push_ascii(&mut out, "True"),
            R::Scalar(word) if word.is_false() => push_ascii(&mut out, "False"),
            R::Scalar(word) if word.is_number() => push_number(&mut out, *word),
            R::Scalar(_) => push_ascii(&mut out, "INVALID"),
            R::String(_) | R::Rope(_) => self.describe_string(&mut out, value, site)?,
            R::Symbol(symbol) => {
                push_ascii(&mut out, "Symbol");
                if let Some(description) = symbol.symbol_description_string()
                    && description.string_len().is_some_and(|length| length <= 64)
                    && let Ok(units) = description.try_string_units(64)
                {
                    push_ascii(&mut out, ": ");
                    out.extend_from_slice(&units);
                }
            }
            R::BigInt(big) => {
                let length = big.bit_length().div_ceil(64);
                push_ascii(
                    &mut out,
                    &format!(
                        "BigInt[heap-allocated]: length={length}, sign={}",
                        big.is_negative()
                    ),
                );
            }
            R::Object(object) => self.describe_object(&mut out, object, site)?,
            R::RegExp { .. } => push_ascii(&mut out, "RegExp"),
        }
        if out.len() > crate::rope::MAX_STRING_LENGTH {
            return Err(self.throw_range_error("Out of memory.", site));
        }
        Ok(R::String(out.into()))
    }
}
