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
use crate::regex_exec::{ExecResult, RegExp, advance_string_index};
use crate::regex_replace::{self, RegexReplaceError};
use crate::string_replace::{self, LimitedBuffer, ReplaceError};
use crate::yarr::NamedGroup;
use std::collections::VecDeque;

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
    fn string_replace_regex(
        &self,
        string: &[u16],
        pattern: &R,
        replacement: &[u16],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = pattern else {
            return Err(unsupported(site));
        };
        let Some(regex) = self.realm().regexes.get(object.identity()) else {
            return Err(unsupported(site));
        };
        let mut regex = regex.borrow().clone();
        let global = regex.global();
        // A global replacement resets lastIndex before matching. A non-global
        // replacement searches from zero even when it is sticky, and does not
        // update the property.
        if global {
            object.set_last_index(0)?;
        }
        regex.set_last_index(0);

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

#[derive(Clone, Copy)]
pub(crate) enum ReplaceStep {
    Fast,
    FastText,
    Stream,
    Begin,
    Builtin,
    Execute,
    Record,
    Advance,
    Next,
    Groups,
    Prepare,
    Capture,
    Arguments,
    Commit,
    Substitute,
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
    regex: Option<Box<RegexJob>>,
    search: Arc<[u16]>,
    from: Option<usize>,
    all: bool,
}

impl Job {
    pub(super) fn trace_results(&self, mut mark: impl FnMut(Value)) {
        if let Some(state) = &self.regex {
            for result in &state.pending {
                if let Found::Custom(R::Object(object)) = result {
                    mark(object.identity());
                }
            }
        }
    }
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
            (Fast, [R::Object(rx), R::Object(method)]) => {
                Ok(boolean(self.fast_replace(rx, method)?))
            }
            (Fast, _) => Ok(boolean(false)),
            (FastText, [input, rx, text]) => {
                self.string_replace_regex(&units(input)?, rx, &units(text)?, site)
            }
            (Stream, [input, R::Object(rx)]) => {
                let cell = self.realm.regexes.get(rx.identity()).ok_or(Error::Heap)?;
                let mut pattern = cell.borrow().clone();
                if pattern.global() {
                    rx.set_last_index(0)?;
                }
                pattern.set_last_index(0);
                let flags = pattern.flags();
                let unicode = flags.contains(Flags::UNICODE) || flags.contains(Flags::UNICODE_SETS);
                self.regex_job(input, unicode, None, Some(pattern))
            }
            (Begin, [input, flags, template]) => {
                let flags = units(flags)?;
                let unicode = flags.contains(&u16::from(b'u')) || flags.contains(&u16::from(b'v'));
                self.regex_job(input, unicode, optional_text(template)?, None)
            }
            (Builtin, [rx, exec]) => {
                if let R::Object(function) = exec
                    && function.is_callable()?
                    && (!self.local_method(function, BuiltinFrame::RegExpExec) || !rx.is_regexp())
                {
                    return Ok(boolean(false));
                }
                if !rx.is_regexp() {
                    return Err(self.throw_type_error(
                        "Builtin RegExp exec can only be called on a RegExp object",
                        site,
                    ));
                }
                Ok(boolean(true))
            }
            (Literal(all), [input, pattern, replacement]) => {
                let input = units(input)?;
                let replacement = units(replacement)?;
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
                regex: None,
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
                    regex: _,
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
                    _ => self.regex_step(step, rest, &mut job, site),
                }
            }
            _ => Err(Error::Heap),
        }
    }
}

// The generic protocol retains all results until exec returns null. Store
// ranges for native matches, but keep custom results rooted by identity.
enum Found {
    Native(ExecResult, Rc<[NamedGroup]>),
    Custom(R),
}

struct RegexJob {
    unicode: bool,
    template: Option<Arc<[u16]>>,
    stream: Option<RegExp>,
    pending: VecDeque<Found>,
    slots: usize,
    names: Rc<[NamedGroup]>,
    name_units: usize,
    current: Replacement,
}

#[derive(Default)]
struct Replacement {
    position: usize,
    matched: Arc<[u16]>,
    captures: Vec<Option<Arc<[u16]>>>,
    count: usize,
    capture_units: usize,
    groups: Option<R>,
    cursor: usize,
    fragment: Option<LimitedBuffer>,
}

fn boolean(value: bool) -> R {
    Word::from_bool(value).into()
}

fn optional_text(value: &R) -> Result<Option<Arc<[u16]>>, Error> {
    if value.as_scalar().is_some_and(Word::is_undefined) {
        Ok(None)
    } else {
        units(value).map(Some)
    }
}

fn length(value: &R) -> usize {
    value.to_number().clamp(0., 9_007_199_254_740_991.) as usize
}

impl Replacement {
    fn next_capture(&self) -> R {
        if self.captures.len() < self.count {
            Word::from_u32((self.captures.len() + 1) as u32).into()
        } else {
            Word::UNDEFINED.into()
        }
    }
    fn commit(
        &self,
        input: &[u16],
        end: &mut usize,
        output: &mut LimitedBuffer,
        text: &[u16],
    ) -> Result<(), ReplaceError> {
        if self.position >= *end {
            output.push(&input[*end..self.position])?;
            output.push(text)?;
            *end = self.position + self.matched.len();
        }
        Ok(())
    }

    // Consume one maximal non-observable fragment. Each unescaped named
    // reference needs its own Get and ToString, including repeated names.
    fn substitute(
        &mut self,
        input: &[u16],
        template: &[u16],
        named: bool,
        previous: Option<Arc<[u16]>>,
    ) -> Result<Option<R>, ReplaceError> {
        let buffer = self
            .fragment
            .get_or_insert_with(|| LimitedBuffer::new(REPLACE_LIMIT));
        if let Some(text) = previous {
            buffer.push(&text)?;
        }
        let mut at = self.cursor;
        let mut key = None;
        if named {
            while at + 1 < template.len() {
                if template[at] != u16::from(b'$') {
                    at += 1;
                    continue;
                }
                if template[at + 1] == u16::from(b'$') {
                    at += 2;
                    continue;
                }
                if template[at + 1] == u16::from(b'<') {
                    let start = at + 2;
                    if let Some(len) = template[start..].iter().position(|&c| c == u16::from(b'>'))
                    {
                        key = Some((
                            R::String(template[start..start + len].into()),
                            start + len + 1,
                        ));
                    }
                    break;
                }
                at += 1;
            }
        }
        let stop = if key.is_some() { at } else { template.len() };
        string_replace::substitute_fragment(
            buffer,
            &self.matched,
            input,
            self.position,
            &self.captures,
            None,
            &template[self.cursor..stop],
        )?;
        Ok(key.map(|(key, after)| {
            self.cursor = after;
            key
        }))
    }
}

impl Runtime<'_> {
    fn local_method(&self, method: &ObjectRef, frame: BuiltinFrame) -> bool {
        method.host_constructor() == Some(HostConstructor::Builtin(frame))
            && self.realm.intrinsic_global(method) == Some(self.realm.current_global())
    }

    fn fast_replace(&self, rx: &ObjectRef, method: &ObjectRef) -> Result<bool, Error> {
        if !rx.is_regexp() || !self.local_method(method, BuiltinFrame::RegExpReplace) {
            return Ok(false);
        }
        let proto = self.realm.prototypes()?.regexp;
        if self
            .realm
            .space
            .get_prototype_of(rx.identity())
            .map_err(|_| Error::Heap)?
            != Some(proto)
            || rx.own_keys()?.len() != 1
            || !rx.has_primordial_flags_getter()?
        {
            return Ok(false);
        }
        let index = rx.own_data_property(&"lastIndex".into())?;
        if !index.writable || index.value.as_scalar().and_then(Word::as_number).is_none() {
            return Ok(false);
        }
        let object = self.realm.root(proto)?;
        let key = self
            .realm
            .well_known_key(WellKnown::Replace)
            .map_err(|_| Error::Heap)?;
        if !matches!(object.own_data_property(&key), Ok(DataProperty{value:R::Object(f),..}) if f.identity()==method.identity())
            || !matches!(object.own_data_property(&"exec".into()), Ok(DataProperty{value:R::Object(f),..}) if self.local_method(&f,BuiltinFrame::RegExpExec))
        {
            return Ok(false);
        }
        for (name, flag, _) in regex::REGEXP_FLAG_ACCESSORS {
            let Ok(Some(Property::Accessor { get, .. })) =
                self.realm.space.get_own_property(proto, &name.into())
            else {
                return Ok(false);
            };
            if !matches!(self.realm.collection_functions.borrow().get(&get), Some((_,CollectionFunction::RegExpProtoFlag(actual,_))) if *actual==flag)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn regex_job(
        &self,
        input: &R,
        unicode: bool,
        template: Option<Arc<[u16]>>,
        stream: Option<RegExp>,
    ) -> Result<R, Error> {
        self.replacement_job(Job {
            input: units(input)?,
            output: LimitedBuffer::new(REPLACE_LIMIT),
            end: 0,
            search: Arc::default(),
            from: None,
            all: false,
            regex: Some(Box::new(RegexJob {
                unicode,
                template,
                stream,
                pending: VecDeque::new(),
                slots: 0,
                names: Rc::default(),
                name_units: 0,
                current: Replacement::default(),
            })),
        })
    }

    fn materialize_match(
        &self,
        input: &[u16],
        matched: ExecResult,
        names: &[NamedGroup],
        site: Site<'_>,
    ) -> Result<Replacement, Error> {
        // Even a short match can contain many overlapping lookahead
        // captures. Bound their total materialized size before copying.
        let mut remaining = REPLACE_LIMIT;
        for &(start, end) in matched.captures.iter().skip(1).flatten() {
            remaining = remaining
                .checked_sub(end - start)
                .ok_or_else(|| self.throw_range_error("Out of memory", site))?;
        }
        let groups = if names.is_empty() {
            Word::UNDEFINED.into()
        } else {
            R::Object(self.realm.regex_named_groups_object(
                &matched,
                &|start, end| Ok(R::String(input[start..end].into())),
                names,
                false,
            )?)
        };
        Ok(Replacement {
            position: matched.index,
            matched: input[matched.index..matched.end].into(),
            captures: matched
                .captures
                .into_iter()
                .skip(1)
                .map(|slot| slot.map(|(a, b)| input[a..b].into()))
                .collect(),
            groups: Some(groups),
            ..Default::default()
        })
    }

    fn regex_step(
        &self,
        step: ReplaceStep,
        args: &[R],
        job: &mut Job,
        site: Site<'_>,
    ) -> Result<R, Error> {
        use ReplaceStep::*;
        let Job {
            input,
            output,
            end,
            regex,
            ..
        } = job;
        let state = regex.as_deref_mut().ok_or(Error::Heap)?;
        let current = &mut state.current;
        let oom = || self.throw_range_error("Out of memory", site);
        let undefined = || R::from(Word::UNDEFINED);
        match (step, args) {
            (Execute, [R::Object(rx), index]) => {
                let cell = self.realm.regexes.get(rx.identity()).ok_or(Error::Heap)?;
                let mut pattern = cell.borrow_mut();
                pattern.set_last_index(length(index));
                let matched = pattern.exec_utf16(input).map_err(|_| unsupported(site))?;
                if pattern.uses_last_index() {
                    rx.set_last_index(pattern.last_index())?;
                }
                let Some(mut matched) = matched else {
                    return Ok(Word::NULL.into());
                };
                let empty = matched.index == matched.end;
                self.realm
                    .record_shared_legacy_match(input.clone(), &matched);
                matched.indices = None;
                // A subsequent exec can recompile the pattern. Share one
                // immutable name table until a different one is observed.
                let names = pattern.named_groups();
                if state.names.as_ref() != names {
                    for group in names {
                        state.name_units += group.name.len();
                        if state.name_units > REPLACE_LIMIT {
                            return Err(oom());
                        }
                    }
                    state.names = names.into();
                }
                state
                    .enqueue(Found::Native(matched, state.names.clone()))
                    .map_err(|_| oom())?;
                Ok(boolean(empty))
            }
            (Record, [result]) => {
                state
                    .enqueue(Found::Custom(result.clone()))
                    .map_err(|_| oom())?;
                Ok(undefined())
            }
            (Advance, [index]) => Ok(Word::from_number_purified(advance_string_index(
                input,
                length(index),
                state.unicode,
            ) as f64)
            .into()),
            (Next, []) => {
                // The String builtin's unobservable fast path streams matches,
                // preserving the per-callback legacy RegExp state.
                if let Some(pattern) = &mut state.stream {
                    let Some(matched) = pattern.exec_utf16(input).map_err(|_| unsupported(site))?
                    else {
                        return Ok(undefined());
                    };
                    if matched.index == matched.end {
                        pattern.set_last_index(advance_string_index(
                            input,
                            matched.end,
                            state.unicode,
                        ));
                    }
                    self.realm
                        .record_shared_legacy_match(input.clone(), &matched);
                    *current =
                        self.materialize_match(input, matched, pattern.named_groups(), site)?;
                    if !pattern.global() {
                        state.stream = None;
                    }
                    return Ok(boolean(true));
                }
                match state.pending.pop_front() {
                    None => Ok(undefined()),
                    Some(Found::Custom(result)) => Ok(result),
                    Some(Found::Native(matched, names)) => {
                        *current = self.materialize_match(input, matched, &names, site)?;
                        Ok(boolean(true))
                    }
                }
            }
            (Groups, []) => current.groups.take().ok_or(Error::Heap),
            (Prepare, [matched, index, size]) => {
                let count = length(size).saturating_sub(1);
                if count > 1 << 16 {
                    return Err(oom());
                }
                *current = Replacement {
                    position: length(index).min(input.len()),
                    matched: units(matched)?,
                    count,
                    ..Default::default()
                };
                Ok(current.next_capture())
            }
            (Capture, [value]) => {
                current.capture_units += value.string_len().unwrap_or(0);
                if current.capture_units > REPLACE_LIMIT {
                    return Err(oom());
                }
                current.captures.push(optional_text(value)?);
                Ok(current.next_capture())
            }
            (Arguments, [groups]) => {
                let mut items = Vec::with_capacity(current.captures.len() + 4);
                items.push(R::String(current.matched.clone()));
                items.extend(
                    current
                        .captures
                        .iter()
                        .map(|v| v.clone().map_or_else(undefined, R::String)),
                );
                items.push(Word::from_u32(current.position as u32).into());
                items.push(R::String(input.clone()));
                if !groups.as_scalar().is_some_and(Word::is_undefined) {
                    items.push(groups.clone())
                }
                self.array(items)
            }
            (Commit, [text]) => {
                current
                    .commit(input, end, output, &units(text)?)
                    .map_err(|_| oom())?;
                Ok(undefined())
            }
            (Substitute, [groups, previous]) => {
                if groups.as_scalar().is_some_and(Word::is_null) {
                    return Err(self.throw_type_error("null is not an object", site));
                }
                let template = state.template.as_deref().ok_or(Error::Heap)?;
                let named = !groups.as_scalar().is_some_and(Word::is_undefined);
                if let Some(key) = current
                    .substitute(input, template, named, optional_text(previous)?)
                    .map_err(|_| oom())?
                {
                    return Ok(key);
                }
                let text = current.fragment.take().ok_or(Error::Heap)?.finish();
                current
                    .commit(input, end, output, &text)
                    .map_err(|_| oom())?;
                Ok(undefined())
            }
            _ => Err(Error::Heap),
        }
    }
}

impl RegexJob {
    fn enqueue(&mut self, found: Found) -> Result<(), ()> {
        self.slots += match &found {
            Found::Native(m, _) => m.captures.len(),
            Found::Custom(_) => 1,
        };
        if self.slots > 1 << 20 || self.pending.len() >= 1 << 18 {
            return Err(());
        }
        self.pending.try_reserve(1).map_err(|_| ())?;
        self.pending.push_back(found);
        Ok(())
    }
}
