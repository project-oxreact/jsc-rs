// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// The tests and original Rust portions of this file are available under the
// BSD 3-Clause license in the repository's LICENSE file. The replacement
// algorithms are adapted from WebKit; the applicable original notices and
// license terms are retained below, and adapted portions remain subject to
// those terms.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//     stringProtoFuncReplace, stringProtoFuncReplaceAll,
//     substituteBackreferences and substituteBackreferencesSlow
//
//   Source/JavaScriptCore/runtime/StringPrototypeInlines.h
//     StringReplaceMode, replaceUsingStringSearch, stringReplaceStringString
//     and stringReplaceAllStringString
//
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//     getSubstitution
//
//   Source/JavaScriptCore/runtime/JSString.h
//     JSString::MaxLength (the output bound)
//
// The notices below are reproduced from the adapted files. The LGPL-covered
// portions remain under the GNU Lesser General Public License, version 2 or
// later; the BSD-2-Clause-covered portions remain under the license
// reproduced with them.
//
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/StringPrototype.cpp
// ---------------------------------------------------------------------------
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/StringPrototypeInlines.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2019-2024, 2026 Apple, Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/RegExpPrototype.cpp
// ---------------------------------------------------------------------------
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
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/runtime/JSString.h
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2001 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2003-2023 Apple Inc. All rights reserved.
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Library General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Library General Public License for more details.
 *
 *  You should have received a copy of the GNU Library General Public License
 *  along with this library; see the file COPYING.LIB.  If not, write to
 *  the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 *  Boston, MA 02110-1301, USA.
 *
 */

//! `String.prototype.replace` and `String.prototype.replaceAll` for literal
//! string searches, plus the substitution engine used by regular expression
//! replacement.
//!
//! The functions operate on UTF-16 code units and never inspect code points.
//! A literal search therefore matches code units exactly, including a lone
//! surrogate, and an empty search matches at every code-unit boundary. The
//! replacement string understands the substitution patterns `$$`, `$&`,
//! `` $` ``, `$'`, `$n`, `$nn` and `$<name>`. Because a literal search has no
//! captures, `$n` and `$<name>` are copied literally, exactly as
//! JavaScriptCore does on its string-search path.
//!
//! [`get_substitution`] is the reusable engine for numbered and named regular
//! expression captures. It mirrors the specification's `GetSubstitution`
//! steps: an unmatched capture contributes nothing, a digit reference that
//! exceeds the capture count is literal, `$0` is literal, and a group name is
//! resolved through the supplied callback. Callers pass `None` for the
//! callback when the regular expression has no named captures.
//!
//! Callbacks receive `(matched, offset, whole)` in left-to-right match order.
//! `whole` is always the original input, not the partially built result, and
//! the callback's return value is inserted literally without another
//! substitution pass.
//!
//! Results are bounded by [`MAX_STRING_LENGTH`], the same `i32::MAX` code-unit
//! limit JavaScriptCore uses for `JSString`. Exceeding it, or failing to
//! reserve the backing storage, returns [`ReplaceError`] instead of producing
//! a truncated string.
//!
//! Only the literal string-search paths are implemented. Callers must reject
//! or dispatch regular expression search values before calling [`replace`]
//! or [`replace_all`]. This module reuses `crate::strings::find_from` for
//! code-unit searching.

use crate::strings::find_from;
use core::fmt;

/// The maximum number of UTF-16 code units in a JavaScript string.
///
/// This mirrors `JSString::MaxLength` and `String::MaxLength` in JavaScriptCore,
/// both of which are `std::numeric_limits<int32_t>::max()`.
pub const MAX_STRING_LENGTH: usize = i32::MAX as usize;

const DOLLAR: u16 = b'$' as u16;
const AMPERSAND: u16 = b'&' as u16;
const BACKTICK: u16 = b'`' as u16;
const APOSTROPHE: u16 = b'\'' as u16;
const LESS_THAN: u16 = b'<' as u16;
const GREATER_THAN: u16 = b'>' as u16;

/// A failure while building a replacement result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplaceError {
    /// The match range does not fit inside the input string.
    InvalidMatchRange,
    /// The result would exceed [`MAX_STRING_LENGTH`] code units.
    OutputTooLarge,
    /// The backing storage for the result could not be reserved.
    AllocationFailed,
}

impl fmt::Display for ReplaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::InvalidMatchRange => "replacement match range is outside the input string",
            Self::OutputTooLarge => "replacement result exceeds the maximum string length",
            Self::AllocationFailed => "replacement result storage could not be allocated",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for ReplaceError {}

/// Resolves a named capture group.
///
/// `None` means the group is absent or its value is `undefined`; either way
/// the substitution contributes no code units.
pub type NamedCaptureLookup<'a> = dyn Fn(&[u16]) -> Option<Vec<u16>> + 'a;

pub(crate) struct LimitedBuffer {
    units: Vec<u16>,
    length: usize,
    limit: usize,
    count_only: bool,
}

impl LimitedBuffer {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            units: Vec::new(),
            length: 0,
            limit,
            count_only: false,
        }
    }

    /// Counts the output length without retaining or allocating it.
    pub(crate) fn counter(limit: usize) -> Self {
        Self {
            units: Vec::new(),
            length: 0,
            limit,
            count_only: true,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.length
    }

    pub(crate) fn push(&mut self, units: &[u16]) -> Result<(), ReplaceError> {
        let length = self
            .length
            .checked_add(units.len())
            .ok_or(ReplaceError::OutputTooLarge)?;
        if length > self.limit {
            return Err(ReplaceError::OutputTooLarge);
        }
        if !self.count_only {
            self.units
                .try_reserve(units.len())
                .map_err(|_| ReplaceError::AllocationFailed)?;
            self.units.extend_from_slice(units);
        }
        self.length = length;
        Ok(())
    }

    fn push_unit(&mut self, unit: u16) -> Result<(), ReplaceError> {
        self.push(&[unit])
    }

    pub(crate) fn finish(self) -> Vec<u16> {
        self.units
    }
}

fn ascii_digit(unit: u16) -> Option<usize> {
    (0x0030..=0x0039)
        .contains(&unit)
        .then(|| usize::from(unit - u16::from(b'0')))
}

fn find_dollar(haystack: &[u16], start: usize) -> Option<usize> {
    find_from(haystack, &[DOLLAR], start)
}

/// Applies the `GetSubstitution` operation to a regular expression match.
///
/// `matched` is the matched text, `input` the whole string, and `position`
/// the match's code-unit offset in `input`. `captures` holds capture groups
/// `1..=n`; `None` means the group did not participate. `named_captures`
/// resolves a group name to its value, and must be `None` when the pattern has
/// no named captures.
///
/// The replacement supports `$$`, `$&`, `` $` ``, `$'`, `$n`, `$nn` and
/// `$<name>`. A reference to a capture that does not exist is copied
/// literally, as is `$0`. The result is limited to [`MAX_STRING_LENGTH`].
pub fn get_substitution(
    matched: &[u16],
    input: &[u16],
    position: usize,
    captures: &[Option<Vec<u16>>],
    named_captures: Option<&NamedCaptureLookup<'_>>,
    replacement: &[u16],
) -> Result<Vec<u16>, ReplaceError> {
    get_substitution_with_limit(
        matched,
        input,
        position,
        captures,
        named_captures,
        replacement,
        MAX_STRING_LENGTH,
    )
}

pub(crate) fn get_substitution_with_limit(
    matched: &[u16],
    input: &[u16],
    position: usize,
    captures: &[Option<Vec<u16>>],
    named_captures: Option<&NamedCaptureLookup<'_>>,
    replacement: &[u16],
    limit: usize,
) -> Result<Vec<u16>, ReplaceError> {
    let mut result = LimitedBuffer::new(limit);
    substitute_into(
        &mut result,
        matched,
        input,
        position,
        captures,
        named_captures,
        replacement,
    )?;
    Ok(result.finish())
}

/// Return the length of a substitution without building it.
///
/// This is used to reject an oversized replacement before allocating the
/// output buffer. It runs the same substitution rules as
/// [`get_substitution_with_limit`].
pub(crate) fn get_substitution_length_with_limit<T: AsRef<[u16]>>(
    matched: &[u16],
    input: &[u16],
    position: usize,
    captures: &[Option<T>],
    named_captures: Option<&NamedCaptureLookup<'_>>,
    replacement: &[u16],
    limit: usize,
) -> Result<usize, ReplaceError> {
    let mut result = LimitedBuffer::counter(limit);
    substitute_into(
        &mut result,
        matched,
        input,
        position,
        captures,
        named_captures,
        replacement,
    )?;
    Ok(result.len())
}

fn substitute_into<T: AsRef<[u16]>>(
    result: &mut LimitedBuffer,
    matched: &[u16],
    input: &[u16],
    position: usize,
    captures: &[Option<T>],
    named_captures: Option<&NamedCaptureLookup<'_>>,
    replacement: &[u16],
) -> Result<(), ReplaceError> {
    let match_end = position
        .checked_add(matched.len())
        .ok_or(ReplaceError::InvalidMatchRange)?;
    if match_end > input.len() {
        return Err(ReplaceError::InvalidMatchRange);
    }

    substitute_fragment(
        result,
        matched,
        input,
        position,
        captures,
        named_captures,
        replacement,
    )
}

/// VM callers split at observable named lookups. A custom exec can also
/// return a match extending past the end, in which case the tail is empty.
pub(crate) fn substitute_fragment<T: AsRef<[u16]>>(
    result: &mut LimitedBuffer,
    matched: &[u16],
    input: &[u16],
    position: usize,
    captures: &[Option<T>],
    named_captures: Option<&NamedCaptureLookup<'_>>,
    replacement: &[u16],
) -> Result<(), ReplaceError> {
    let match_end = position.saturating_add(matched.len());
    let replacement_length = replacement.len();
    let Some(mut start) = find_dollar(replacement, 0) else {
        result.push(replacement)?;
        return Ok(());
    };

    let tail_position = match_end;
    let capture_count = captures.len();
    let mut last_start = 0;

    loop {
        if start > last_start {
            result.push(&replacement[last_start..start])?;
        }

        start += 1;
        if start >= replacement_length {
            result.push_unit(DOLLAR)?;
            last_start = start;
            break;
        }

        match replacement[start] {
            DOLLAR => {
                result.push_unit(DOLLAR)?;
                start += 1;
            }
            AMPERSAND => {
                result.push(matched)?;
                start += 1;
            }
            BACKTICK => {
                if position > 0 {
                    result.push(&input[..position])?;
                }
                start += 1;
            }
            APOSTROPHE => {
                if tail_position < input.len() {
                    result.push(&input[tail_position..])?;
                }
                start += 1;
            }
            LESS_THAN => {
                let group_name_start = start + 1;
                let group = named_captures.and_then(|lookup| {
                    find_from(replacement, &[GREATER_THAN], group_name_start)
                        .map(|end| (lookup, end))
                });

                if let Some((lookup, group_name_end)) = group {
                    let group_name = &replacement[group_name_start..group_name_end];
                    if let Some(capture) = lookup(group_name) {
                        result.push(&capture)?;
                    }
                    start = group_name_end + 1;
                } else {
                    result.push(&[DOLLAR, LESS_THAN])?;
                    start += 1;
                }
            }
            unit => {
                let Some(mut number) = ascii_digit(unit) else {
                    result.push_unit(DOLLAR)?;
                    last_start = start;
                    match find_dollar(replacement, last_start) {
                        Some(next) => start = next,
                        None => break,
                    }
                    continue;
                };

                let original_start = start - 1;
                start += 1;

                if number > capture_count {
                    result.push(&replacement[original_start..start])?;
                } else {
                    if start < replacement_length
                        && let Some(next) = ascii_digit(replacement[start])
                    {
                        let two_digit = 10 * number + next;
                        if two_digit <= capture_count {
                            number = two_digit;
                            start += 1;
                        }
                    }

                    if number == 0 {
                        result.push(&replacement[original_start..start])?;
                    } else if let Some(capture) = captures[number - 1].as_ref() {
                        result.push(capture.as_ref())?;
                    }
                }
            }
        }

        last_start = start;
        match find_dollar(replacement, last_start) {
            Some(next) => start = next,
            None => break,
        }
    }

    if last_start < replacement_length {
        result.push(&replacement[last_start..])?;
    }

    Ok(())
}

/// `String.prototype.replace` with a literal string search and a replacement
/// string.
///
/// Only the first match is replaced. When the search is absent the input is
/// returned unchanged. An empty search matches at offset zero.
pub fn replace(
    input: &[u16],
    search: &[u16],
    replacement: &[u16],
) -> Result<Vec<u16>, ReplaceError> {
    replace_with_limit(input, search, replacement, MAX_STRING_LENGTH)
}

pub(crate) fn replace_with_limit(
    input: &[u16],
    search: &[u16],
    replacement: &[u16],
    limit: usize,
) -> Result<Vec<u16>, ReplaceError> {
    let Some(position) = find_from(input, search, 0) else {
        let mut result = LimitedBuffer::new(limit);
        result.push(input)?;
        return Ok(result.finish());
    };
    let match_end = position + search.len();

    let mut result = LimitedBuffer::new(limit);
    result.push(&input[..position])?;
    let substituted = get_substitution_with_limit(
        &input[position..match_end],
        input,
        position,
        &[],
        None,
        replacement,
        limit - result.len(),
    )?;
    result.push(&substituted)?;
    result.push(&input[match_end..])?;
    Ok(result.finish())
}

/// `String.prototype.replace` with a literal string search and a callback.
///
/// The callback receives `(matched, offset, whole)` once, in that order, when
/// the search is present. Its result is inserted literally. When the search is
/// absent the callback is not called and the input is returned unchanged.
pub fn replace_with_callback<F>(
    input: &[u16],
    search: &[u16],
    callback: F,
) -> Result<Vec<u16>, ReplaceError>
where
    F: FnMut(&[u16], usize, &[u16]) -> Vec<u16>,
{
    replace_with_callback_limit(input, search, MAX_STRING_LENGTH, callback)
}

fn replace_with_callback_limit<F>(
    input: &[u16],
    search: &[u16],
    limit: usize,
    mut callback: F,
) -> Result<Vec<u16>, ReplaceError>
where
    F: FnMut(&[u16], usize, &[u16]) -> Vec<u16>,
{
    let Some(position) = find_from(input, search, 0) else {
        let mut result = LimitedBuffer::new(limit);
        result.push(input)?;
        return Ok(result.finish());
    };
    let match_end = position + search.len();

    let mut result = LimitedBuffer::new(limit);
    result.push(&input[..position])?;
    let replacement = callback(&input[position..match_end], position, input);
    result.push(&replacement)?;
    result.push(&input[match_end..])?;
    Ok(result.finish())
}

/// `String.prototype.replaceAll` with a literal string search and a
/// replacement string.
///
/// Every non-overlapping match is replaced in left-to-right order. An empty
/// search matches at every code-unit boundary, including before the first and
/// after the last code unit. Substitutions are evaluated against the original
/// input and the current match's offset.
pub fn replace_all(
    input: &[u16],
    search: &[u16],
    replacement: &[u16],
) -> Result<Vec<u16>, ReplaceError> {
    replace_all_with_limit(input, search, replacement, MAX_STRING_LENGTH)
}

pub(crate) fn replace_all_with_limit(
    input: &[u16],
    search: &[u16],
    replacement: &[u16],
    limit: usize,
) -> Result<Vec<u16>, ReplaceError> {
    let mut result = LimitedBuffer::new(limit);
    let mut last_match_end = 0;
    let mut position = 0;

    while let Some(match_start) = find_from(input, search, position) {
        result.push(&input[last_match_end..match_start])?;
        let match_end = match_start + search.len();
        let substituted = get_substitution_with_limit(
            &input[match_start..match_end],
            input,
            match_start,
            &[],
            None,
            replacement,
            limit - result.len(),
        )?;
        result.push(&substituted)?;

        last_match_end = match_end;
        position = if search.is_empty() {
            match_start + 1
        } else {
            match_end
        };
    }

    result.push(&input[last_match_end..])?;
    Ok(result.finish())
}

/// `String.prototype.replaceAll` with a literal string search and a callback.
///
/// The callback is invoked once per match in left-to-right order with
/// `(matched, offset, whole)`, where `whole` is always the original input. Its
/// result is inserted literally. An empty search matches at every code-unit
/// boundary.
pub fn replace_all_with_callback<F>(
    input: &[u16],
    search: &[u16],
    callback: F,
) -> Result<Vec<u16>, ReplaceError>
where
    F: FnMut(&[u16], usize, &[u16]) -> Vec<u16>,
{
    replace_all_with_callback_limit(input, search, MAX_STRING_LENGTH, callback)
}

fn replace_all_with_callback_limit<F>(
    input: &[u16],
    search: &[u16],
    limit: usize,
    mut callback: F,
) -> Result<Vec<u16>, ReplaceError>
where
    F: FnMut(&[u16], usize, &[u16]) -> Vec<u16>,
{
    let mut result = LimitedBuffer::new(limit);
    let mut last_match_end = 0;
    let mut position = 0;

    while let Some(match_start) = find_from(input, search, position) {
        result.push(&input[last_match_end..match_start])?;
        let match_end = match_start + search.len();
        let replacement = callback(&input[match_start..match_end], match_start, input);
        result.push(&replacement)?;

        last_match_end = match_end;
        position = if search.is_empty() {
            match_start + 1
        } else {
            match_end
        };
    }

    result.push(&input[last_match_end..])?;
    Ok(result.finish())
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_STRING_LENGTH, NamedCaptureLookup, ReplaceError, get_substitution,
        get_substitution_length_with_limit, get_substitution_with_limit, replace, replace_all,
        replace_all_with_callback, replace_all_with_callback_limit, replace_all_with_limit,
        replace_with_callback, replace_with_callback_limit, replace_with_limit,
    };

    use std::fmt::Write as _;
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn hex(value: &[u16]) -> String {
        if value.is_empty() {
            return "-".to_owned();
        }
        let mut encoded = String::with_capacity(value.len() * 4);
        for unit in value {
            write!(encoded, "{unit:04x}").unwrap();
        }
        encoded
    }

    #[test]
    fn literal_replace_substitutes_the_match_and_its_context() {
        let input = utf16("abc");
        let replacement = utf16("[$&][$`][$'][$$][$1][$<x>]");
        assert_eq!(
            replace(&input, &utf16("b"), &replacement),
            Ok(utf16("a[b][a][c][$][$1][$<x>]c"))
        );
        assert_eq!(
            replace_all(&input, &utf16("b"), &replacement),
            Ok(utf16("a[b][a][c][$][$1][$<x>]c"))
        );
    }

    #[test]
    fn literal_replace_all_uses_each_match_offset_in_the_original_input() {
        let input = utf16("abab");
        let replacement = utf16("[$`|$&|$']");
        assert_eq!(
            replace_all(&input, &utf16("ab"), &replacement),
            Ok(utf16("[|ab|ab][ab|ab|]"))
        );
        assert_eq!(
            replace(&input, &utf16("ab"), &replacement),
            Ok(utf16("[|ab|ab]ab"))
        );
    }

    #[test]
    fn empty_search_matches_every_code_unit_boundary() {
        assert_eq!(replace(&utf16("abc"), &[], &utf16("X")), Ok(utf16("Xabc")));
        assert_eq!(
            replace_all(&utf16("abc"), &[], &utf16("X")),
            Ok(utf16("XaXbXcX"))
        );
        assert_eq!(replace(&[], &[], &utf16("X")), Ok(utf16("X")));
        assert_eq!(replace_all(&[], &[], &utf16("X")), Ok(utf16("X")));

        let emoji = vec![0xD83D, 0xDE00];
        let mut expected = Vec::new();
        expected.push(utf16("X")[0]);
        expected.extend_from_slice(&emoji[..1]);
        expected.push(utf16("X")[0]);
        expected.extend_from_slice(&emoji[1..]);
        expected.push(utf16("X")[0]);
        assert_eq!(replace_all(&emoji, &[], &utf16("X")), Ok(expected));
    }

    #[test]
    fn literal_search_matches_unpaired_surrogates_as_code_units() {
        assert_eq!(
            replace(&[0xD83D, 0xDE00], &[0xDE00], &utf16("X")),
            Ok(vec![0xD83D, utf16("X")[0]])
        );
        assert_eq!(
            replace_all(&[0xD800, 0xD800, 0xDC00], &[0xD800], &utf16("X")),
            Ok(vec![utf16("X")[0], utf16("X")[0], 0xDC00])
        );
        assert_eq!(
            replace_all(&[0xD83D, 0xDE00], &[0xD83D, 0xDE00], &utf16("Y")),
            Ok(utf16("Y"))
        );
    }

    #[test]
    fn absent_search_returns_the_input_unchanged() {
        let input = utf16("hello");
        assert_eq!(replace(&input, &utf16("z"), &utf16("!")), Ok(input.clone()));
        assert_eq!(
            replace_all(&input, &utf16("z"), &utf16("!")),
            Ok(input.clone())
        );

        let mut called = false;
        assert_eq!(
            replace_with_callback(&input, &utf16("z"), |_, _, _| {
                called = true;
                utf16("!")
            }),
            Ok(input.clone())
        );
        assert!(!called);
        assert_eq!(
            replace_all_with_callback(&input, &utf16("z"), |_, _, _| {
                called = true;
                utf16("!")
            }),
            Ok(input.clone())
        );
        assert!(!called);
    }

    #[test]
    fn callbacks_receive_matches_in_order_with_the_original_whole_string() {
        let input = utf16("a\u{1F600}b");
        let mut calls = Vec::new();
        let result = replace_all_with_callback(&input, &[], |matched, offset, whole| {
            calls.push((matched.to_vec(), offset, whole.to_vec()));
            utf16(&format!("<{offset}:{}>", hex(matched)))
        })
        .unwrap();

        let mut expected_calls = Vec::new();
        for offset in 0..=input.len() {
            expected_calls.push((Vec::new(), offset, input.clone()));
        }
        assert_eq!(calls, expected_calls);

        let mut expected = utf16("<0:->");
        expected.extend_from_slice(&input[..1]);
        expected.extend_from_slice(&utf16("<1:->"));
        expected.extend_from_slice(&input[1..2]);
        expected.extend_from_slice(&utf16("<2:->"));
        expected.extend_from_slice(&input[2..3]);
        expected.extend_from_slice(&utf16("<3:->"));
        expected.extend_from_slice(&input[3..]);
        expected.extend_from_slice(&utf16("<4:->"));
        assert_eq!(result, expected);
    }

    #[test]
    fn callback_replacement_is_literal() {
        assert_eq!(
            replace_with_callback(&utf16("abc"), &utf16("b"), |_, _, _| utf16("$&")),
            Ok(utf16("a$&c"))
        );
        assert_eq!(
            replace_all_with_callback(&utf16("aba"), &utf16("a"), |matched, offset, _| {
                utf16(&format!("{offset}:{}", hex(matched)))
            }),
            Ok(utf16("0:0061b2:0061"))
        );
    }

    #[test]
    fn numbered_captures_follow_get_substitution_edges() {
        let input = utf16("abc");
        let matched = utf16("abc");
        let captures = vec![Some(utf16("a")), None, Some(utf16("c"))];
        let replacement = utf16("[$&][$`][$'][$$][$1][$2][$3][$4][$0][$01][$10][$99][$<x>]");
        assert_eq!(
            get_substitution(&matched, &input, 0, &captures, None, &replacement),
            Ok(utf16("[abc][][][$][a][][c][$4][$0][a][a0][$99][$<x>]"))
        );
    }

    #[test]
    fn named_captures_use_the_lookup_and_distinguish_missing_groups() {
        let input = utf16("ac");
        let matched = utf16("a");
        let captures = vec![Some(utf16("a")), None];
        let groups = [(utf16("first"), Some(utf16("a"))), (utf16("second"), None)];
        let lookup = |name: &[u16]| -> Option<Vec<u16>> {
            groups
                .iter()
                .find(|(group, _)| group.as_slice() == name)
                .and_then(|(_, value)| value.clone())
        };
        let lookup_ref: &NamedCaptureLookup<'_> = &lookup;
        let replacement = utf16("[$<first>][$<second>][$<missing>][$<first]");
        assert_eq!(
            get_substitution(
                &matched,
                &input,
                0,
                &captures,
                Some(lookup_ref),
                &replacement
            ),
            Ok(utf16("[a][][][$<first]"))
        );
        assert_eq!(
            get_substitution(
                &matched,
                &input,
                0,
                &captures,
                Some(lookup_ref),
                &utf16("$<>")
            ),
            Ok(Vec::new())
        );
    }

    #[test]
    fn substitution_handles_dollars_at_the_end_and_unknown_patterns() {
        let input = utf16("abc");
        let matched = utf16("b");
        for (replacement, expected) in [
            ("$", "$"),
            ("$$", "$"),
            ("$x", "$x"),
            ("$0", "$0"),
            ("$1", "$1"),
            ("$<x", "$<x"),
            ("$<x>", "$<x>"),
            ("a$", "a$"),
            ("$$$", "$$"),
        ] {
            assert_eq!(
                get_substitution(&matched, &input, 1, &[], None, &utf16(replacement)),
                Ok(utf16(expected)),
                "{replacement}"
            );
        }
    }

    #[test]
    fn substitution_rejects_a_match_outside_the_input() {
        assert_eq!(
            get_substitution(&utf16("abc"), &utf16("ab"), 1, &[], None, &[]),
            Err(ReplaceError::InvalidMatchRange)
        );
        assert_eq!(
            get_substitution(&[], &[], usize::MAX, &[], None, &[]),
            Err(ReplaceError::InvalidMatchRange)
        );
    }

    #[test]
    fn output_is_bounded_before_it_is_built() {
        assert_eq!(MAX_STRING_LENGTH, i32::MAX as usize);

        let input = utf16("abc");
        assert_eq!(
            replace_with_limit(&input, &utf16("b"), &utf16("XX"), 4),
            Ok(utf16("aXXc"))
        );
        assert_eq!(
            replace_with_limit(&input, &utf16("b"), &utf16("XXX"), 4),
            Err(ReplaceError::OutputTooLarge)
        );
        assert_eq!(
            replace_all_with_limit(&input, &[], &utf16("XX"), 8),
            Err(ReplaceError::OutputTooLarge)
        );
        assert_eq!(
            replace_with_callback_limit(&input, &utf16("b"), 4, |_, _, _| utf16("XXX")),
            Err(ReplaceError::OutputTooLarge)
        );
        assert_eq!(
            replace_all_with_callback_limit(&input, &[], 3, |_, _, _| utf16("X")),
            Err(ReplaceError::OutputTooLarge)
        );
        assert_eq!(
            get_substitution_with_limit(&utf16("b"), &input, 1, &[], None, &utf16("XX"), 1),
            Err(ReplaceError::OutputTooLarge)
        );
    }

    #[test]
    fn substitution_length_matches_the_built_substitution() {
        let input = utf16("b ab");
        let cases = [
            (
                &[b'b' as u16][..],
                0,
                vec![None],
                &utf16("[$1|$&|$`|$'|$$]")[..],
            ),
            (
                &utf16("ab")[..],
                2,
                vec![Some(utf16("a"))],
                &utf16("[$1|$&|$`|$'|$$]")[..],
            ),
            (
                &utf16("ab")[..],
                2,
                vec![Some(utf16("a"))],
                &utf16("$0$2$")[..],
            ),
            (
                &utf16("ab")[..],
                2,
                vec![Some(utf16("a"))],
                &utf16("$<x>")[..],
            ),
        ];
        for (matched, position, captures, replacement) in cases {
            let built = get_substitution_with_limit(
                matched,
                &input,
                position,
                &captures,
                None,
                replacement,
                usize::MAX,
            )
            .unwrap();
            let length = get_substitution_length_with_limit(
                matched,
                &input,
                position,
                &captures,
                None,
                replacement,
                usize::MAX,
            )
            .unwrap();
            assert_eq!(length, built.len());
        }
        assert_eq!(
            get_substitution_length_with_limit::<Vec<u16>>(
                &utf16("b"),
                &input,
                1,
                &[],
                None,
                &utf16("XX"),
                1,
            ),
            Err(ReplaceError::OutputTooLarge)
        );
    }

    // -----------------------------------------------------------------------
    // Differential tests against the pinned native jsc shell.
    // -----------------------------------------------------------------------

    const NATIVE_TIMEOUT: Duration = Duration::from_secs(120);

    fn native() -> (PathBuf, PathBuf) {
        let jsc = PathBuf::from(
            std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell"),
        );
        let release = PathBuf::from(
            std::env::var_os("WEBKIT_RELEASE")
                .expect("WEBKIT_RELEASE must name the pinned WebKit release directory"),
        );
        assert!(
            jsc.is_file(),
            "NATIVE_JSC does not name a file: {}",
            jsc.display()
        );
        assert!(
            release.join("lib").is_dir(),
            "WEBKIT_RELEASE has no lib directory: {}",
            release.display()
        );
        (jsc, release)
    }

    fn run_native(script: &str, input: &str) -> String {
        let (jsc, release) = native();
        let mut child = Command::new(jsc)
            .env("LD_LIBRARY_PATH", release.join("lib"))
            .args(["-e", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the native shell");

        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let input = input.to_owned();
        let writer = std::thread::spawn(move || {
            // A write error means the shell died; the wait below reports it.
            let _ = stdin.write_all(input.as_bytes());
        });
        let stdout_reader = std::thread::spawn(move || {
            let mut output = String::new();
            stdout.read_to_string(&mut output).unwrap();
            output
        });
        let stderr_reader = std::thread::spawn(move || {
            let mut output = String::new();
            stderr.read_to_string(&mut output).unwrap();
            output
        });

        let deadline = Instant::now() + NATIVE_TIMEOUT;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                writer.join().unwrap();
                let stdout = stdout_reader.join().unwrap();
                let stderr = stderr_reader.join().unwrap();
                panic!(
                    "the native shell did not finish within {NATIVE_TIMEOUT:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        };

        writer.join().unwrap();
        let stdout = stdout_reader.join().unwrap();
        let stderr = stderr_reader.join().unwrap();
        assert!(
            status.success(),
            "the native shell failed: {status}\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        stdout
    }

    fn escape(value: &[u16]) -> String {
        let mut escaped = String::with_capacity(value.len() * 6);
        for unit in value {
            write!(escaped, "\\u{unit:04x}").unwrap();
        }
        escaped
    }

    fn literal_inputs() -> Vec<Vec<u16>> {
        vec![
            Vec::new(),
            utf16("a"),
            utf16("abc"),
            utf16("aaa"),
            utf16("abababa"),
            utf16("hello world"),
            utf16("  spaced  "),
            vec![0x0000],
            utf16("a\u{0000}b"),
            vec![0xD83D, 0xDE00],
            utf16("a\u{1F600}b"),
            vec![0xD800],
            vec![0xDC00],
            vec![0xD800, 0x0061],
            vec![0x0061, 0xDC00],
            vec![0xD800, 0xD800, 0xDC00],
            utf16("\u{FFFF}\u{FFFE}\u{FEFF}"),
        ]
    }

    fn literal_searches() -> Vec<Vec<u16>> {
        vec![
            Vec::new(),
            utf16("a"),
            utf16("b"),
            utf16("ab"),
            utf16("aa"),
            utf16("abc"),
            utf16("aba"),
            utf16("zz"),
            utf16("\u{0000}"),
            utf16("\u{1F600}"),
            vec![0xD800],
            vec![0xDC00],
        ]
    }

    fn literal_replacements() -> Vec<Vec<u16>> {
        vec![
            Vec::new(),
            utf16("X"),
            utf16("$"),
            utf16("$$"),
            utf16("$&"),
            utf16("$`"),
            utf16("$'"),
            utf16("$1"),
            utf16("$0"),
            utf16("$01"),
            utf16("$10"),
            utf16("$99"),
            utf16("$<name>"),
            utf16("$<"),
            utf16("$x"),
            utf16("[&=$&][pre=$`][post=$']"),
            utf16("$$$"),
            utf16("a$b"),
            utf16("\u{1F600}"),
            vec![0x0000],
        ]
    }

    fn callback_replacement(matched: &[u16], offset: usize, whole: &[u16]) -> Vec<u16> {
        format!("[{offset}:{}:{}]", hex(matched), hex(whole))
            .encode_utf16()
            .collect()
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn native_jsc_agrees_on_literal_replacements() {
        const SCRIPT: &str = r#""use strict";
function decode(field) { return JSON.parse('"' + field + '"'); }
function encode(value) {
    if (!value.length)
        return "-";
    let result = "";
    for (let index = 0; index < value.length; index++) {
        let unit = value.charCodeAt(index).toString(16);
        while (unit.length < 4)
            unit = "0" + unit;
        result += unit;
    }
    return result;
}
function callback(matched, offset, whole) {
    return "[" + offset + ":" + encode(matched) + ":" + encode(whole) + "]";
}
const count = +readline();
for (let index = 0; index < count; index++) {
    const fields = readline().split("\t");
    const input = decode(fields[0]);
    const search = decode(fields[1]);
    const replacement = decode(fields[2]);
    print([
        encode(input.replace(search, replacement)),
        encode(input.replaceAll(search, replacement)),
        encode(input.replace(search, callback)),
        encode(input.replaceAll(search, callback)),
    ].join("\t"));
}
"#;

        let mut cases = Vec::new();
        for text in literal_inputs() {
            for search in literal_searches() {
                for replacement in literal_replacements() {
                    cases.push((text.clone(), search.clone(), replacement));
                }
            }
        }

        let mut input = format!("{}\n", cases.len());
        let mut expected = String::new();
        for (text, search, replacement) in &cases {
            writeln!(
                input,
                "{}\t{}\t{}",
                escape(text),
                escape(search),
                escape(replacement)
            )
            .unwrap();

            let first = replace(text, search, replacement).unwrap();
            let all = replace_all(text, search, replacement).unwrap();
            let first_callback = replace_with_callback(text, search, callback_replacement).unwrap();
            let all_callback =
                replace_all_with_callback(text, search, callback_replacement).unwrap();
            writeln!(
                expected,
                "{}\t{}\t{}\t{}",
                hex(&first),
                hex(&all),
                hex(&first_callback),
                hex(&all_callback)
            )
            .unwrap();
        }

        let actual = run_native(SCRIPT, &input);
        assert_eq!(actual.lines().count(), cases.len());
        for (index, (line, expected)) in actual.lines().zip(expected.lines()).enumerate() {
            assert_eq!(line, expected, "case {index}: {:?}", cases[index]);
        }
    }

    fn substitution_patterns() -> Vec<(&'static str, Vec<u16>)> {
        vec![
            ("(a)(b)?(c)?", utf16("abc")),
            ("(a)(b)?(c)?", utf16("ac")),
            ("(a)(b)?(c)?", utf16("a")),
            ("(a)(b)(c)(d)?(e)?(f)?(g)?(h)?(i)?(j)?", utf16("abc")),
            ("(a)?(b)?", utf16("ab")),
            ("(a)?(b)?", Vec::new()),
            ("(?<first>a)(?<second>b)?", utf16("ac")),
            ("(?<first>a)(?<second>b)(?<third>c)", utf16("abc")),
            ("(?<name>a)?", Vec::new()),
            ("(?<x>a)|(?<y>b)", utf16("b")),
            ("((a)(b))", utf16("ab")),
            ("(?:a)(b)", utf16("ab")),
            ("(a*)", utf16("abc")),
            ("(a*)", utf16("aaa")),
            ("(a)|(b)", utf16("a")),
            ("(a)(b)(c)", utf16("abcabc")),
            ("(a)", utf16("\u{1F600}a")),
            ("(a)(\u{1F600})(b)", utf16("a\u{1F600}b")),
            ("(a)", vec![0xD800, 0x0061]),
        ]
    }

    fn substitution_replacements() -> Vec<Vec<u16>> {
        vec![
            Vec::new(),
            utf16("$"),
            utf16("$x"),
            utf16("$$"),
            utf16("$&"),
            utf16("$`"),
            utf16("$'"),
            utf16("$0"),
            utf16("$1"),
            utf16("$2"),
            utf16("$3"),
            utf16("$4"),
            utf16("$9"),
            utf16("$10"),
            utf16("$12"),
            utf16("$01"),
            utf16("$00"),
            utf16("$09"),
            utf16("$99"),
            utf16("[$&][$`][$'][$$][$1][$2][$3][$4][$0][$01][$10][$99]"),
            utf16("$<first>"),
            utf16("$<second>"),
            utf16("$<missing>"),
            utf16("$<>"),
            utf16("$<first"),
            utf16("$<x>"),
            utf16("$<name>"),
            utf16("[$<first>][$<second>][$<missing>][$<first]"),
            utf16("a$b"),
            utf16("$$$"),
            utf16("$ "),
            utf16("\u{1F600}"),
        ]
    }

    fn decode_units(field: &str) -> Vec<u16> {
        if field == "-" {
            return Vec::new();
        }
        assert_eq!(field.len() % 4, 0, "bad encoded field {field:?}");
        (0..field.len())
            .step_by(4)
            .map(|index| u16::from_str_radix(&field[index..index + 4], 16).unwrap())
            .collect()
    }

    fn decode_capture(field: &str) -> Option<Vec<u16>> {
        if field == "u" {
            None
        } else {
            Some(decode_units(field))
        }
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn native_jsc_agrees_on_get_substitution() {
        const SCRIPT: &str = r#""use strict";
function decode(field) { return JSON.parse('"' + field + '"'); }
function encode(value) {
    if (!value.length)
        return "-";
    let result = "";
    for (let index = 0; index < value.length; index++) {
        let unit = value.charCodeAt(index).toString(16);
        while (unit.length < 4)
            unit = "0" + unit;
        result += unit;
    }
    return result;
}
const count = +readline();
for (let index = 0; index < count; index++) {
    const fields = readline().split("\t");
    const input = decode(fields[0]);
    const pattern = decode(fields[1]);
    const replacement = decode(fields[2]);
    const regexp = new RegExp(pattern);
    const match = regexp.exec(input);
    if (!match) {
        print("null");
        continue;
    }
    const values = ["ok", encode(match[0]), String(match.index), String(match.length - 1)];
    for (let capture = 1; capture < match.length; capture++)
        values.push(match[capture] === undefined ? "u" : encode(match[capture]));
    const groups = match.groups ? Object.keys(match.groups) : [];
    values.push(String(groups.length));
    for (const name of groups) {
        values.push(encode(name));
        const value = match.groups[name];
        values.push(value === undefined ? "u" : encode(value));
    }
    values.push(encode(input.replace(regexp, replacement)));
    print(values.join("\t"));
}
"#;

        let mut cases = Vec::new();
        for (pattern, text) in substitution_patterns() {
            for replacement in substitution_replacements() {
                cases.push((pattern, text.clone(), replacement));
            }
        }

        let mut input = format!("{}\n", cases.len());
        for (pattern, text, replacement) in &cases {
            writeln!(
                input,
                "{}\t{}\t{}",
                escape(text),
                escape(&utf16(pattern)),
                escape(replacement)
            )
            .unwrap();
        }

        let output = run_native(SCRIPT, &input);
        assert_eq!(output.lines().count(), cases.len());
        for (index, (line, (pattern, text, replacement))) in
            output.lines().zip(cases.iter()).enumerate()
        {
            assert_ne!(line, "null", "case {index} did not match: {pattern:?}");
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(fields[0], "ok", "case {index}");
            let matched = decode_units(fields[1]);
            let position: usize = fields[2].parse().unwrap();
            let capture_count: usize = fields[3].parse().unwrap();
            let mut cursor = 4;
            let mut captures = Vec::with_capacity(capture_count);
            for _ in 0..capture_count {
                captures.push(decode_capture(fields[cursor]));
                cursor += 1;
            }
            let group_count: usize = fields[cursor].parse().unwrap();
            cursor += 1;
            let mut groups = Vec::with_capacity(group_count);
            for _ in 0..group_count {
                let name = decode_units(fields[cursor]);
                let value = decode_capture(fields[cursor + 1]);
                groups.push((name, value));
                cursor += 2;
            }
            assert_eq!(cursor + 1, fields.len(), "case {index}");
            let expected = decode_units(fields[cursor]);

            let lookup = |name: &[u16]| -> Option<Vec<u16>> {
                groups
                    .iter()
                    .find(|(group, _)| group.as_slice() == name)
                    .and_then(|(_, value)| value.clone())
            };
            let lookup_ref: &NamedCaptureLookup<'_> = &lookup;
            let named = if groups.is_empty() {
                None
            } else {
                Some(lookup_ref)
            };
            let substitution =
                get_substitution(&matched, text, position, &captures, named, replacement).unwrap();
            let mut actual = Vec::new();
            actual.extend_from_slice(&text[..position]);
            actual.extend_from_slice(&substitution);
            actual.extend_from_slice(&text[position + matched.len()..]);
            assert_eq!(
                actual, expected,
                "case {index}: {pattern:?} input={:?} replacement={:?}",
                text, replacement
            );
        }
    }
}
