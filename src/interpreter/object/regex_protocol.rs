// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust is BSD-3-Clause. Algorithm steps follow WebKit
// Source/JavaScriptCore/runtime/RegExpPrototype.cpp. See regex_replace.rs
// for upstream notices and COPYING.LIB.

//! Primitive operations only. The compiler keeps iteration state and all
//! observable property accesses in the calling VM frame.

use super::*;
use crate::regex_exec::advance_string_index;

#[derive(Clone, Copy)]
pub(crate) enum RegexStep {
    CheckSpecies,
    Sticky,
    Limit,
    FastSplit,
    Split,
    Length,
    Slice,
    Unicode,
    Advance,
    Exec,
}

impl Runtime<'_> {
    pub(crate) fn regex_protocol_step(
        &self,
        step: RegexStep,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use RegexStep::*;
        match (step, args) {
            (CheckSpecies, [value]) => {
                if matches!(value,R::Object(o) if o.is_array_constructor())
                    || self.array_factory_constructor(value)?
                {
                    return Ok(value.clone());
                }
                Err(self.throw_type_error(
                    "|this|.constructor[Symbol.species] is not a constructor",
                    site,
                ))
            }
            (Sticky, [flags]) => {
                let units = flags.try_string_units(HOST_STRING_LIMIT)?;
                if units.contains(&u16::from(b'y')) {
                    return Ok(flags.clone());
                }
                if units.len() >= HOST_STRING_LIMIT {
                    return Err(Error::StringLimit);
                }
                let mut units = units.into_owned();
                units.push(u16::from(b'y'));
                Ok(R::String(units.into()))
            }
            (Limit, [value]) => {
                Ok(Word::from_u32(crate::numeric::to_uint32(value.to_number())).into())
            }
            (Length, [value, rest @ ..]) => {
                let length = regex::to_length(value.to_number());
                let length = rest
                    .first()
                    .map_or(length, |size| length.min(size.to_number() as usize));
                Ok(Word::from_number_purified(length as f64).into())
            }
            (Slice, [input, start, end]) => {
                let text = input.try_string_units(HOST_STRING_LIMIT)?;
                let units = text
                    .get(start.to_number() as usize..end.to_number() as usize)
                    .ok_or(Error::Heap)?;
                Ok(R::String(units.into()))
            }
            (FastSplit, [R::Object(rx)]) => {
                let proto = self.realm().prototypes()?.regexp;
                let object = self.realm().root(proto)?;
                let valid = rx.is_regexp()
                    && self
                        .realm()
                        .space
                        .get_prototype_of(rx.identity())
                        .map_err(|_| Error::Heap)?
                        == Some(proto)
                    && rx.own_keys()?.len() == 1
                    && matches!(object.own_data_property(&"exec".into()),
                        Ok(DataProperty{value:R::Object(f),..})
                        if f.host_constructor()==Some(HostConstructor::Builtin(BuiltinFrame::RegExpExec))
                            && self.realm().intrinsic_global(&f)==Some(self.realm().current_global()));
                Ok(Word::from_bool(valid).into())
            }
            (Split, [input, sep, limit]) => {
                let text = input.try_string_units(HOST_STRING_LIMIT)?;
                self.string_split(&text, Some(sep), Some(limit), site)
            }
            (Unicode, [flags]) => {
                let units = flags.try_string_units(HOST_STRING_LIMIT)?;
                Ok(Word::from_bool(
                    units.contains(&u16::from(b'u')) || units.contains(&u16::from(b'v')),
                )
                .into())
            }
            (Advance, [text, index, unicode]) => {
                let units = text.try_string_units(HOST_STRING_LIMIT)?;
                let next = advance_string_index(
                    &units,
                    regex::to_length(index.to_number()),
                    unicode.truthy(),
                );
                Ok(Word::from_number_purified(next as f64).into())
            }
            (Exec, [R::Object(rx), input, index]) => {
                // The input property of every result can share this immutable
                // allocation, even when a script retains earlier matches.
                let input = match input {
                    R::String(text) if text.len() <= HOST_STRING_LIMIT => text.clone(),
                    _ => input
                        .try_string_units(HOST_STRING_LIMIT)?
                        .into_owned()
                        .into(),
                };
                rx.regex_exec_at(&input, regex::to_length(index.to_number()), site.offset)
            }
            _ => Err(Error::Heap),
        }
    }
}
