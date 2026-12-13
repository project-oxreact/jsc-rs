// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The String.prototype
// replace dispatch and lastIndex handling are adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//
// Those files are available under the GNU Lesser General Public License,
// version 2 or later. See COPYING.LIB in this repository.
//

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

// StringPrototype.cpp
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2024 Apple Inc. All rights reserved.
 *  Copyright (C) 2009 Torch Mobile, Inc.
 *  Copyright (C) 2015 Jordan Harband (ljharb@gmail.com)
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

//! Replacement state lives only in a private VM register. A callback may
//! collect, throw or enter a second replacement without sharing cursors.

use super::*;
use crate::regex_replace::{self, RegexReplaceError};
use crate::string_replace::ReplaceError;

/// Match the compiler's `MAX_UNITS` host bound for direct string results.
const REPLACE_LIMIT: usize = 1 << 24;

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl Runtime<'_> {
    /// Run `replace` or `replaceAll` with a branded regular expression.
    pub(crate) fn string_replace_regex(
        &self,
        string: &[u16],
        pattern: &R,
        replacement: &[u16],
        all: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = pattern else {
            return Err(unsupported(site));
        };
        let Some(regex) = self.realm().regexes.get(object.identity()) else {
            return Err(unsupported(site));
        };
        let mut regex = regex.borrow_mut();
        let global = regex.global();
        if all && !global {
            return Err(self.throw_type_error(
                "String.prototype.replaceAll argument must not be a non-global regular expression",
                site,
            ));
        }

        // A global replacement resets lastIndex before matching. A non-global
        // replacement searches from zero even when it is sticky, and does not
        // update the property.
        if global {
            object.set_last_index(0)?;
        } else {
            regex.set_last_index(0);
        }

        let outcome =
            regex_replace::replace_with_limit_last(string, &mut regex, replacement, REPLACE_LIMIT);
        drop(regex);

        match outcome {
            Ok((units, last_match)) => {
                if let Some(matched) = last_match {
                    self.realm().record_legacy_match(string, &matched);
                }
                Ok(R::String(units.into()))
            }
            Err(RegexReplaceError::Replace(
                ReplaceError::OutputTooLarge | ReplaceError::AllocationFailed,
            )) => Err(self.throw_range_error("Out of memory", site)),
            Err(RegexReplaceError::Replace(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Match(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Compile(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Abrupt(never)) => match never {},
        }
    }
}

use crate::string_replace::{self, LimitedBuffer};

#[derive(Clone, Copy)]
pub(crate) enum ReplaceStep {
    Literal(bool),
    Start(bool),
    Find,
    Append,
    Finish,
}

pub(super) struct Job {
    input: Arc<[u16]>,
    output: LimitedBuffer,
    end: usize,
    search: Arc<[u16]>,
    from: Option<usize>,
    all: bool,
}

fn units(value: &R) -> Result<Arc<[u16]>, Error> {
    match value {
        R::String(text) if text.len() <= REPLACE_LIMIT => Ok(text.clone()),
        _ => Ok(value.try_string_units(REPLACE_LIMIT)?.into_owned().into()),
    }
}

impl Runtime<'_> {
    fn replacement_job(&self, job: Job) -> Result<R, Error> {
        let R::Object(mut token) = self.realm.create(None)? else {
            return Err(Error::Heap);
        };
        Rc::get_mut(&mut token.0).ok_or(Error::Heap)?.replacement =
            Some(Box::new(RefCell::new(job)));
        Ok(R::Object(token))
    }

    pub(crate) fn replace_step(
        &self,
        step: ReplaceStep,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use ReplaceStep::*;
        let oom = |_: ReplaceError| self.throw_range_error("Out of memory", site);
        match (step, args) {
            (Literal(all), [input, pattern, replacement]) => {
                let input = units(input)?;
                if !replacement.is_string_like() {
                    return Err(unsupported(site));
                }
                let replacement = units(replacement)?;
                if pattern.is_regexp() {
                    return self.string_replace_regex(&input, pattern, &replacement, all, site);
                }
                let replace = if all {
                    string_replace::replace_all_with_limit
                } else {
                    string_replace::replace_with_limit
                };
                Ok(R::String(
                    replace(&input, &units(pattern)?, &replacement, REPLACE_LIMIT)
                        .map_err(oom)?
                        .into(),
                ))
            }
            (Start(all), [input, search]) => self.replacement_job(Job {
                input: units(input)?,
                output: LimitedBuffer::new(REPLACE_LIMIT),
                end: 0,
                search: units(search)?,
                from: Some(0),
                all,
            }),
            (_, [R::Object(token), rest @ ..]) => {
                let mut job = token
                    .0
                    .replacement
                    .as_ref()
                    .ok_or(Error::Heap)?
                    .try_borrow_mut()
                    .map_err(|_| Error::Heap)?;
                let Job {
                    input,
                    output,
                    end,
                    search,
                    from,
                    all,
                } = &mut *job;
                match (step, rest) {
                    (Find, []) => {
                        let Some(position) =
                            from.and_then(|at| crate::strings::find_from(input, search, at))
                        else {
                            return Ok(Word::UNDEFINED.into());
                        };
                        output.push(&input[*end..position]).map_err(oom)?;
                        *end = position + search.len();
                        *from = all.then_some(position + search.len().max(1));
                        Ok(Word::from_u32(position as u32).into())
                    }
                    (Append, [text]) => {
                        output.push(&units(text)?).map_err(oom)?;
                        Ok(Word::UNDEFINED.into())
                    }
                    (Finish, []) => {
                        output
                            .push(&input[(*end).min(input.len())..])
                            .map_err(oom)?;
                        let result = std::mem::replace(output, LimitedBuffer::new(0)).finish();
                        Ok(R::String(result.into()))
                    }
                    _ => Err(Error::Heap),
                }
            }
            _ => Err(Error::Heap),
        }
    }
}
