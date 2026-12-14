// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust is BSD-3-Clause. The algorithms and diagnostics are
// adapted from WebKit Source/JavaScriptCore/runtime. See COPYING.LIB.

// RegExpPrototype.cpp
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2021 Apple Inc. All rights reserved.
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

//! Primitive operations only. The compiler keeps iteration state and all
//! observable property accesses in the calling VM frame.

use super::*;
use crate::regex_exec::advance_string_index;

#[derive(Clone, Copy)]
pub(crate) enum RegexStep {
    IteratorCreate,
    Construct,
    SetPrototype,
    IteratorStart,
    IteratorMatcher,
    IteratorInput,
    IteratorGlobal,
    IteratorUnicode,
    IteratorDone,
    IteratorYield,
    CheckSpecies,
    Sticky,
    Limit,
    NativeExec,
    FlatInput,
    MatchText,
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
            (
                IteratorStart | IteratorMatcher | IteratorInput | IteratorGlobal | IteratorUnicode
                | IteratorDone,
                [iterator],
            ) => self.regex_iterator_op(step, iterator, site),
            (IteratorCreate, [R::Object(matcher), input, global, unicode]) => {
                self.realm().create_regex_string_iterator(
                    matcher,
                    shared_input(input)?,
                    global.truthy(),
                    unicode.truthy(),
                )
            }
            (SetPrototype, [R::Object(matcher), target, prototype]) => {
                let realm = self.realm();
                let parent = match prototype {
                    R::Object(o) if o.is_proxy() => return Err(super::proxy::unsupported()),
                    R::Object(o) => o.identity(),
                    _ => realm.constructor_roots(target)?.regexp,
                };
                if !realm
                    .space
                    .set_prototype_of(matcher.identity(), Some(parent))
                    .map_err(|_| Error::Heap)?
                {
                    return Err(Error::Heap);
                }
                // Only a subclass construction reaches this step.
                let home = realm.constructor_roots(target)?.regexp;
                realm.regexes.set_origin(matcher.identity(), home, false);
                Ok(R::Object(matcher.clone()))
            }
            (Construct, [pattern, flags]) => {
                // Reuse the compiled pattern only when the effective flags
                // still agree after all observable reads of the source.
                if let R::Object(rx) = pattern
                    && let Some(cell) = self.realm().regexes.get(rx.identity())
                    && (flags.as_scalar().is_some_and(Word::is_undefined)
                        || crate::regexp::parse_flags(&flags.try_string_units(HOST_STRING_LIMIT)?)
                            == Some(cell.borrow().flags()))
                {
                    let clone = cell.borrow().clone();
                    return self.realm().create_compiled_regex(clone);
                }
                self.construct_regex(args, true, site)
            }
            (IteratorYield, [value]) => self.regex_iterator_result(value.clone()),
            (CheckSpecies, [value]) => {
                if matches!(value, R::Object(o) if o.is_array_constructor())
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
            (NativeExec, [R::Object(rx)]) => {
                let valid = self.realm().native_regex_exec(rx)?;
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
            (FlatInput, [input]) => Ok(R::String(shared_input(input)?)),
            (MatchText, [R::Object(rx), R::String(input), unicode]) => {
                let index = rx.last_index(site.offset)?;
                let Some(matched) = rx.regex_exec_match(input, index, site.offset)? else {
                    return Ok(Word::NULL.into());
                };
                if matched.index == matched.end {
                    let next =
                        advance_string_index(input, rx.last_index(site.offset)?, unicode.truthy());
                    rx.set_last_index(next)?;
                }
                Ok(R::String(input[matched.index..matched.end].into()))
            }
            (Exec, [R::Object(rx), input, index]) => {
                let input = shared_input(input)?;
                rx.regex_exec_at(&input, regex::to_length(index.to_number()), site.offset)
            }
            _ => Err(Error::Heap),
        }
    }
}

// The input property of every result can share this immutable allocation,
// even when a script retains earlier matches.
fn shared_input(input: &R) -> Result<Arc<[u16]>, Error> {
    match input {
        R::String(text) if text.len() <= HOST_STRING_LIMIT => Ok(text.clone()),
        _ => Ok(input
            .try_string_units(HOST_STRING_LIMIT)?
            .into_owned()
            .into()),
    }
}

impl Realm {
    pub(super) fn native_regex_exec(self: &Rc<Self>, rx: &ObjectRef) -> Result<bool, Error> {
        let proto = self.prototypes()?.regexp;
        let object = self.root(proto)?;
        let valid = rx.is_regexp()
            && self
                .space
                .get_prototype_of(rx.identity())
                .map_err(|_| Error::Heap)?
                == Some(proto)
            && rx.own_keys()?.len() == 1
            && matches!(
                object.own_data_property(&"exec".into()),
                Ok(DataProperty { value: R::Object(f), .. })
                    if f.host_constructor() == Some(HostConstructor::Builtin(BuiltinFrame::RegExpExec))
                        && self.intrinsic_global(&f) == Some(self.current_global())
            );
        Ok(valid)
    }
}
