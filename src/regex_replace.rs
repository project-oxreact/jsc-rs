// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// The tests and original Rust portions of this file are available under the
// BSD 3-Clause license in the repository's LICENSE file. The regular
// expression replacement and split rules are adapted from WebKit; the
// applicable original notices and license terms are retained below, and
// adapted portions remain subject to those terms.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//     regExpReplaceGeneric, regExpSplitSlow and regExpProtoFuncSplit
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//     replaceUsingRegExpSearch and substituteBackreferences
//
// The pattern parser and matcher remain in `crate::yarr`; flags and exec state
// remain in `crate::regex_exec`; numbered/named substitution and the bounded
// output buffer remain in `crate::string_replace`. This module only composes
// those pieces into the replace and split algorithms.
//
// The adapted files carry the following notices. The LGPL-covered portions
// remain under the GNU Lesser General Public License, version 2 or later; see
// COPYING.LIB in this repository.
//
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

//! Regular expression replacement and split over [`crate::regex_exec`] and
//! [`crate::string_replace`].
//!
//! [`replace`] follows `RegExp.prototype[@@replace]`: it collects matches with
//! `RegExp.prototype.exec` state rules, then substitutes `$&`, `` $` ``, `$'`,
//! `$$`, `$n` and `$nn` through [`crate::string_replace::get_substitution`].
//! A global pattern starts at zero and replaces every match; a sticky pattern
//! starts at its current `lastIndex` for one match unless it is also global.
//! Empty global matches advance by one UTF-16 code unit, exactly like the
//! builtin collection loop. Captures that did not participate stay `None` and
//! contribute no text.
//!
//! [`replace_with_callback`] uses the same collection loop but calls the
//! supplied function with `(matched, captures, position, input)`. The callback
//! may return either `Vec<u16>` or `Result<Vec<u16>, E>`; the latter models an
//! abrupt completion and stops the operation with
//! [`RegexReplaceError::Abrupt`]. Its return value is inserted literally.
//!
//! [`split`] follows `RegExp.prototype[@@split]`. It builds a sticky clone of
//! the compiled pattern, ignores the original `lastIndex`, and inserts each
//! participating capture as its own result element. An unmatched capture is
//! `None`, which is the array's `undefined`. A zero-length match that would
//! not advance the previous match end advances the search index instead.
//!
//! All offsets are UTF-16 code-unit indices. Output is bounded by
//! [`crate::string_replace::MAX_STRING_LENGTH`]. The pattern is never parsed
//! again by a second parser: the split clone reuses [`crate::yarr`] through
//! [`crate::regex_exec::RegExp::new_with_flags`].

use core::convert::Infallible;
use core::fmt;
use std::error::Error;

use crate::regex_exec::{ExecResult, RegExp, advance_string_index};
use crate::regexp::Flags;
use crate::string_replace::{
    LimitedBuffer, MAX_STRING_LENGTH, NamedCaptureLookup, ReplaceError,
    get_substitution_length_with_limit, substitute_fragment,
};
use crate::yarr::NamedGroup;
use crate::yarr::{CompileError, MatchError};

/// One element of a split result. `None` is the JavaScript array's
/// `undefined`, used for an unmatched capture group.
pub type SplitPart = Option<Vec<u16>>;

/// Bound the number of elements a split can build at once. The builtin's
/// dense result arrays use the same bulk-operation limit.
const MAX_SPLIT_PARTS: usize = 1 << 20;

/// A split limit accepted by [`split`].
///
/// Both an explicit [`u32`] and the builtin's optional [`Option<u32>`] form are
/// supported, so callers can write either `split(input, regex, 2)` or
/// `split(input, regex, None)`.
pub trait SplitLimit {
    /// Return the limit, with `None` meaning the builtin's `2**32 - 1`
    /// default.
    fn into_limit(self) -> Option<u32>;
}

impl SplitLimit for Option<u32> {
    fn into_limit(self) -> Option<u32> {
        self
    }
}

impl SplitLimit for u32 {
    fn into_limit(self) -> Option<u32> {
        Some(self)
    }
}

/// A failure in regular expression replacement or split.
///
/// `E` is the callback's error type. [`replace`] and [`split`] use
/// [`Infallible`] because their substitution and matching paths have no user
/// callback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RegexReplaceError<E = Infallible> {
    /// Recompiling the source with the split-only sticky flag failed.
    Compile(CompileError),
    /// The Yarr matcher failed or exceeded its work limit.
    Match(MatchError),
    /// Building the replacement output failed.
    Replace(ReplaceError),
    /// A replacement callback completed abruptly.
    Abrupt(E),
}

impl<E> From<CompileError> for RegexReplaceError<E> {
    fn from(error: CompileError) -> Self {
        Self::Compile(error)
    }
}

impl<E> From<MatchError> for RegexReplaceError<E> {
    fn from(error: MatchError) -> Self {
        Self::Match(error)
    }
}

impl<E> From<ReplaceError> for RegexReplaceError<E> {
    fn from(error: ReplaceError) -> Self {
        Self::Replace(error)
    }
}

impl<E: fmt::Display> fmt::Display for RegexReplaceError<E> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Compile(error) => fmt::Display::fmt(error, formatter),
            Self::Match(error) => fmt::Display::fmt(error, formatter),
            Self::Replace(error) => fmt::Display::fmt(error, formatter),
            Self::Abrupt(error) => write!(formatter, "replacement callback aborted: {error}"),
        }
    }
}

impl<E: Error + 'static> Error for RegexReplaceError<E> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Compile(error) => Some(error),
            Self::Match(error) => Some(error),
            Self::Replace(error) => Some(error),
            Self::Abrupt(error) => Some(error),
        }
    }
}

/// A callback result that can be inserted into a replacement.
///
/// Implemented for [`Vec<u16>`] and for `Result<Vec<u16>, E>`, so a callback
/// can either return text directly or model an abrupt completion.
pub trait IntoReplacement {
    /// The callback failure type.
    type Error;

    /// Convert this value to UTF-16 replacement text.
    fn into_replacement(self) -> Result<Vec<u16>, Self::Error>;
}

impl IntoReplacement for Vec<u16> {
    type Error = Infallible;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        Ok(self)
    }
}

impl IntoReplacement for String {
    type Error = Infallible;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        Ok(self.encode_utf16().collect())
    }
}

impl IntoReplacement for &[u16] {
    type Error = Infallible;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        Ok(self.to_vec())
    }
}

impl IntoReplacement for &str {
    type Error = Infallible;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        Ok(self.encode_utf16().collect())
    }
}

impl<E> IntoReplacement for Result<Vec<u16>, E> {
    type Error = E;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        self
    }
}

impl<E> IntoReplacement for Result<String, E> {
    type Error = E;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        self.map(|text| text.encode_utf16().collect())
    }
}

impl<E> IntoReplacement for Result<&[u16], E> {
    type Error = E;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        self.map(<[u16]>::to_vec)
    }
}

impl<E> IntoReplacement for Result<&str, E> {
    type Error = E;

    fn into_replacement(self) -> Result<Vec<u16>, Self::Error> {
        self.map(|text| text.encode_utf16().collect())
    }
}

/// Replace matches of `regex` in `input` with a substitution string.
///
/// The pattern's global flag selects all matches; otherwise only the first
/// match is replaced. Sticky non-global patterns start at the RegExp's current
/// `lastIndex`. The result is built with the shared substitution engine and
/// the shared output bound.
pub fn replace(
    input: &[u16],
    regex: &mut RegExp,
    replacement: &[u16],
) -> Result<Vec<u16>, RegexReplaceError<Infallible>> {
    replace_with_limit(input, regex, replacement, MAX_STRING_LENGTH)
}

/// Replace matches with a substitution string and an output bound.
///
/// The substitution length is checked for every match before the output
/// buffer is allocated. An oversized result therefore fails with
/// [`ReplaceError::OutputTooLarge`] without building the giant string first.
pub fn replace_with_limit(
    input: &[u16],
    regex: &mut RegExp,
    replacement: &[u16],
    limit: usize,
) -> Result<Vec<u16>, RegexReplaceError<Infallible>> {
    replace_with_limit_last(input, regex, replacement, limit).map(|(output, _)| output)
}

/// Replace like [`replace_with_limit`] and also return the final successful
/// match, for the realm's legacy `RegExp` static state.
pub fn replace_with_limit_last(
    input: &[u16],
    regex: &mut RegExp,
    replacement: &[u16],
    limit: usize,
) -> Result<(Vec<u16>, Option<ExecResult>), RegexReplaceError<Infallible>> {
    let global = regex.global();
    let named_groups = regex.named_groups().to_vec();
    if global {
        regex.set_last_index(0);
    }

    let mut output = LimitedBuffer::new(limit);
    let mut next_source_position = 0usize;
    let mut last_match = None;

    while let Some(matched) = regex.exec(input).map_err(RegexReplaceError::Match)? {
        if matched.index >= next_source_position {
            // Check and emit against borrowed spans. Nested captures can
            // cover the same input many times, even for a tiny output.
            let captures: Vec<_> = matched
                .captures
                .iter()
                .skip(1)
                .map(|slot| slot.map(|(start, end)| &input[start..end]))
                .collect();
            let matched_text = &input[matched.index..matched.end];
            let named_lookup =
                |name: &[u16]| named_capture_text(input, &matched, &named_groups, name);
            let named = if named_groups.is_empty() {
                None
            } else {
                Some(&named_lookup as &NamedCaptureLookup<'_>)
            };
            let replacement_length = get_substitution_length_with_limit(
                matched_text,
                input,
                matched.index,
                &captures,
                named,
                replacement,
                limit,
            )?;
            let gap = matched.index - next_source_position;
            let next_length = output
                .len()
                .checked_add(gap)
                .and_then(|length| length.checked_add(replacement_length))
                .ok_or(ReplaceError::OutputTooLarge)?;
            if next_length > limit {
                return Err(ReplaceError::OutputTooLarge.into());
            }

            output.push(&input[next_source_position..matched.index])?;
            substitute_fragment(
                &mut output,
                matched_text,
                input,
                matched.index,
                &captures,
                named,
                replacement,
            )?;
            next_source_position = matched.end;
        }

        if !global {
            last_match = Some(matched);
            break;
        }
        if matched.index == matched.end {
            let next = advance_string_index(input, regex.last_index, full_unicode(regex));
            regex.set_last_index(next);
        }
        last_match = Some(matched);
    }

    if next_source_position < input.len() {
        output.push(&input[next_source_position..])?;
    }
    Ok((output.finish(), last_match))
}

/// Replace matches of `regex` in a Rust string with a Rust replacement string.
pub fn replace_str(
    input: &str,
    regex: &mut RegExp,
    replacement: &str,
) -> Result<Vec<u16>, RegexReplaceError<Infallible>> {
    let input: Vec<u16> = input.encode_utf16().collect();
    let replacement: Vec<u16> = replacement.encode_utf16().collect();
    replace(&input, regex, &replacement)
}

/// Replace matches using a callback instead of a substitution string.
///
/// The callback receives the matched text, the capture texts (with `None` for
/// an unmatched group), the match's code-unit offset, and the whole input. A
/// returned `Result` error is reported as [`RegexReplaceError::Abrupt`] after
/// all matches have been collected, matching the builtin's observable
/// `lastIndex` state on a callback throw.
pub fn replace_with_callback<F, R>(
    input: &[u16],
    regex: &mut RegExp,
    mut callback: F,
) -> Result<Vec<u16>, RegexReplaceError<R::Error>>
where
    F: FnMut(&[u16], &[Option<Vec<u16>>], usize, &[u16]) -> R,
    R: IntoReplacement,
{
    accumulate(input, regex, |matched, captures| {
        let matched_text = &input[matched.index..matched.end];
        callback(matched_text, captures, matched.index, input).into_replacement()
    })
}

/// Replace matches in a Rust string using a callback.
pub fn replace_str_with_callback<F, R>(
    input: &str,
    regex: &mut RegExp,
    mut callback: F,
) -> Result<Vec<u16>, RegexReplaceError<R::Error>>
where
    F: FnMut(&[u16], &[Option<Vec<u16>>], usize, &[u16]) -> R,
    R: IntoReplacement,
{
    let input: Vec<u16> = input.encode_utf16().collect();
    replace_with_callback(&input, regex, |matched, captures, position, whole| {
        callback(matched, captures, position, whole)
    })
}

/// Split `input` using `regex`, with an optional JavaScript `limit`.
///
/// `None` means the builtin's `2**32 - 1` default. `Some(0)` returns an empty
/// result without running the matcher. A capture group contributes its text,
/// or `None` when it did not participate. The original RegExp's `lastIndex` is
/// not modified.
pub fn split<L: SplitLimit>(
    input: &[u16],
    regex: &RegExp,
    limit: L,
) -> Result<Vec<SplitPart>, RegexReplaceError<Infallible>> {
    split_observing(input, regex, limit, |_| {})
}

// The VM also needs the last successful match for legacy RegExp statics.
// No script can run while the private sticky matcher is active.
pub(crate) fn split_observing<L: SplitLimit>(
    input: &[u16],
    regex: &RegExp,
    limit: L,
    mut observe: impl FnMut(&ExecResult),
) -> Result<Vec<SplitPart>, RegexReplaceError<Infallible>> {
    let limit = limit.into_limit().unwrap_or(u32::MAX);
    if limit == 0 {
        return Ok(Vec::new());
    }

    let mut splitter = RegExp::new_with_flags(regex.source(), regex.flags().union(Flags::STICKY))?;
    let full_unicode = full_unicode(regex);
    let size = input.len();

    if size == 0 {
        return if let Some(matched) = splitter.exec(input)? {
            observe(&matched);
            Ok(Vec::new())
        } else {
            Ok(vec![Some(Vec::new())])
        };
    }

    let limit = limit as usize;
    let mut parts = Vec::new();
    let mut last_match_end = 0usize;
    let mut search_index = 0usize;

    while search_index < size {
        splitter.set_last_index(search_index);
        let Some(matched) = splitter.exec(input)? else {
            search_index = advance_string_index(input, search_index, full_unicode);
            continue;
        };

        observe(&matched);
        let match_end = splitter.last_index.min(size);
        if match_end == last_match_end {
            search_index = advance_string_index(input, search_index, full_unicode);
            continue;
        }

        if parts.len() >= MAX_SPLIT_PARTS {
            return Err(ReplaceError::OutputTooLarge.into());
        }
        parts.push(Some(input[last_match_end..search_index].to_vec()));
        if parts.len() == limit {
            return Ok(parts);
        }

        last_match_end = match_end;
        for slot in matched.captures.iter().skip(1) {
            if parts.len() >= MAX_SPLIT_PARTS {
                return Err(ReplaceError::OutputTooLarge.into());
            }
            parts.push(slot.map(|(start, end)| input[start..end].to_vec()));
            if parts.len() == limit {
                return Ok(parts);
            }
        }

        search_index = last_match_end;
    }

    if parts.len() >= MAX_SPLIT_PARTS {
        return Err(ReplaceError::OutputTooLarge.into());
    }
    parts.push(Some(input[last_match_end..size].to_vec()));
    Ok(parts)
}

/// Split a Rust string using `regex`.
pub fn split_str<L: SplitLimit>(
    input: &str,
    regex: &RegExp,
    limit: L,
) -> Result<Vec<SplitPart>, RegexReplaceError<Infallible>> {
    let input: Vec<u16> = input.encode_utf16().collect();
    split(&input, regex, limit)
}

/// Split with an explicit numeric limit.
pub fn split_with_limit(
    input: &[u16],
    regex: &RegExp,
    limit: u32,
) -> Result<Vec<SplitPart>, RegexReplaceError<Infallible>> {
    split(input, regex, Some(limit))
}

/// Split with the builtin's unlimited default.
pub fn split_all(
    input: &[u16],
    regex: &RegExp,
) -> Result<Vec<SplitPart>, RegexReplaceError<Infallible>> {
    split(input, regex, None::<u32>)
}

fn full_unicode(regex: &RegExp) -> bool {
    let flags = regex.flags();
    flags.contains(Flags::UNICODE) || flags.contains(Flags::UNICODE_SETS)
}

fn collect_matches(input: &[u16], regex: &mut RegExp) -> Result<Vec<ExecResult>, MatchError> {
    let global = regex.global();
    if global {
        regex.set_last_index(0);
    }

    let mut results = Vec::new();
    while let Some(matched) = regex.exec(input)? {
        let empty = matched.index == matched.end;
        results.push(matched);

        if !global {
            break;
        }
        if empty {
            let next = advance_string_index(input, regex.last_index, full_unicode(regex));
            regex.set_last_index(next);
        }
    }
    Ok(results)
}

fn named_capture_text(
    input: &[u16],
    matched: &ExecResult,
    named_groups: &[NamedGroup],
    name: &[u16],
) -> Option<Vec<u16>> {
    let group = named_groups.iter().find(|group| group.name == name)?;
    group.indices.iter().find_map(|&index| {
        matched
            .captures
            .get(index)
            .copied()
            .flatten()
            .map(|(start, end)| input[start..end].to_vec())
    })
}

fn capture_texts(input: &[u16], matched: &ExecResult) -> Vec<Option<Vec<u16>>> {
    matched
        .captures
        .iter()
        .skip(1)
        .map(|slot| slot.map(|(start, end)| input[start..end].to_vec()))
        .collect()
}

fn accumulate<F, E>(
    input: &[u16],
    regex: &mut RegExp,
    replacement: F,
) -> Result<Vec<u16>, RegexReplaceError<E>>
where
    F: FnMut(&ExecResult, &[Option<Vec<u16>>]) -> Result<Vec<u16>, E>,
{
    let matches = collect_matches(input, regex)?;
    accumulate_matches(input, &matches, MAX_STRING_LENGTH, replacement)
}

fn accumulate_matches<F, E>(
    input: &[u16],
    matches: &[ExecResult],
    limit: usize,
    mut replacement: F,
) -> Result<Vec<u16>, RegexReplaceError<E>>
where
    F: FnMut(&ExecResult, &[Option<Vec<u16>>]) -> Result<Vec<u16>, E>,
{
    let mut output = LimitedBuffer::new(limit);
    let mut next_source_position = 0usize;

    for matched in matches {
        let captures = capture_texts(input, matched);
        let replacement = replacement(matched, &captures).map_err(RegexReplaceError::Abrupt)?;

        if matched.index >= next_source_position {
            output.push(&input[next_source_position..matched.index])?;
            output.push(&replacement)?;
            next_source_position = matched.end;
        }
    }

    if next_source_position < input.len() {
        output.push(&input[next_source_position..])?;
    }
    Ok(output.finish())
}

#[cfg(test)]
mod tests {
    use super::{
        IntoReplacement, RegexReplaceError, SplitPart, replace, replace_str,
        replace_str_with_callback, replace_with_callback, replace_with_limit, split, split_all,
        split_str, split_with_limit,
    };
    use crate::regex_exec::RegExp;
    use crate::string_replace::ReplaceError;

    use std::fmt::Write as _;
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn regex(pattern: &str, flags: &str) -> RegExp {
        RegExp::new(pattern, flags).expect("pattern compiles")
    }

    fn hex(units: &[u16]) -> String {
        if units.is_empty() {
            return "-".to_owned();
        }
        let mut text = String::with_capacity(units.len() * 4);
        for unit in units {
            write!(text, "{unit:04x}").unwrap();
        }
        text
    }

    fn text(result: Vec<u16>) -> String {
        String::from_utf16(&result).expect("test output is UTF-16")
    }

    #[test]
    fn replace_handles_captures_prefix_suffix_and_literals() {
        let input = utf16("b ab");
        let mut pattern = regex("(a)?b", "g");
        let replacement = utf16("[$1|$&|$`|$'|$$]");
        assert_eq!(
            text(replace(&input, &mut pattern, &replacement).unwrap()),
            "[|b|| ab|$] [a|ab|b ||$]"
        );
        assert_eq!(pattern.last_index, 0);
    }

    #[test]
    fn replace_keeps_non_global_and_sticky_state() {
        let mut plain = regex("a", "");
        plain.last_index = 7;
        assert_eq!(
            text(replace(&utf16("ba"), &mut plain, &utf16("X")).unwrap()),
            "bX"
        );
        assert_eq!(plain.last_index, 7);

        let mut sticky = regex("a", "y");
        sticky.last_index = 1;
        assert_eq!(
            text(replace(&utf16("ba"), &mut sticky, &utf16("X")).unwrap()),
            "bX"
        );
        assert_eq!(sticky.last_index, 2);

        let mut sticky_miss = regex("a", "y");
        sticky_miss.last_index = 0;
        assert_eq!(
            text(replace(&utf16("ba"), &mut sticky_miss, &utf16("X")).unwrap()),
            "ba"
        );
        assert_eq!(sticky_miss.last_index, 0);
    }

    #[test]
    fn global_replace_advances_zero_length_matches() {
        let mut empty = regex("(?:)", "g");
        empty.last_index = 1;
        assert_eq!(
            text(replace(&utf16("ab"), &mut empty, &utf16("X")).unwrap()),
            "XaXbX"
        );
        assert_eq!(empty.last_index, 0);

        let mut star = regex("a*", "g");
        assert_eq!(
            text(replace(&utf16("ba"), &mut star, &utf16("X")).unwrap()),
            "XbXX"
        );
        assert_eq!(star.last_index, 0);
    }

    #[test]
    fn replace_returns_the_input_when_nothing_matches() {
        let mut pattern = regex("z", "g");
        pattern.last_index = 3;
        assert_eq!(
            text(replace(&utf16("abc"), &mut pattern, &utf16("X")).unwrap()),
            "abc"
        );
        assert_eq!(pattern.last_index, 0);
    }

    #[test]
    fn callbacks_see_captures_position_and_whole_input() {
        let input = utf16("b ab");
        let mut pattern = regex("(a)?b", "g");
        let mut calls = Vec::new();
        let result = replace_with_callback(
            &input,
            &mut pattern,
            |matched, captures, position, whole| {
                calls.push((
                    hex(matched),
                    captures
                        .iter()
                        .map(|capture| capture.as_deref().map(hex))
                        .collect::<Vec<_>>(),
                    position,
                    hex(whole),
                ));
                format!("<{position}:{}>", hex(matched))
            },
        )
        .unwrap();

        assert_eq!(
            calls,
            vec![
                (
                    "0062".to_owned(),
                    vec![None],
                    0,
                    "0062002000610062".to_owned()
                ),
                (
                    "00610062".to_owned(),
                    vec![Some("0061".to_owned())],
                    2,
                    "0062002000610062".to_owned()
                ),
            ]
        );
        assert_eq!(text(result), "<0:0062> <2:00610062>");
        assert_eq!(pattern.last_index, 0);
    }

    #[test]
    fn callback_result_is_literal_and_can_be_a_rust_string() {
        let mut pattern = regex("a", "g");
        let result = replace_str_with_callback("aba", &mut pattern, |matched, _, _, _| {
            if matched == utf16("a") { "$&" } else { "x" }
        })
        .unwrap();
        assert_eq!(text(result), "$&b$&");
    }

    #[test]
    fn callback_abrupt_completion_propagates_after_collection() {
        #[derive(Debug, Eq, PartialEq)]
        struct Stop;

        let mut pattern = regex("a", "g");
        let result = replace_with_callback(&utf16("aba"), &mut pattern, |_, _, position, _| {
            if position == 2 {
                Err(Stop)
            } else {
                Ok(utf16("X"))
            }
        });

        assert_eq!(result, Err(RegexReplaceError::Abrupt(Stop)));
        assert_eq!(pattern.last_index, 0);
    }

    #[test]
    fn replacement_reuses_shared_substitution_rules() {
        let mut pattern = regex("(a)", "");
        assert_eq!(
            text(replace(&utf16("ab"), &mut pattern, &utf16("[$0][$1][$2][$$]")).unwrap()),
            "[$0][a][$2][$]b"
        );
    }

    #[test]
    fn split_handles_captures_and_undefined_groups() {
        let pattern = regex("(a)?b", "g");
        assert_eq!(
            split(&utf16("b ab"), &pattern, None).unwrap(),
            vec![
                Some(Vec::new()),
                None,
                Some(utf16(" ")),
                Some(utf16("a")),
                Some(Vec::new()),
            ]
        );
    }

    #[test]
    fn split_ignores_the_original_last_index_and_zero_length_progress() {
        let mut pattern = regex("a", "y");
        pattern.last_index = 1;
        assert_eq!(
            split(&utf16("aba"), &pattern, None).unwrap(),
            vec![Some(Vec::new()), Some(utf16("b")), Some(Vec::new())]
        );
        assert_eq!(pattern.last_index, 1);

        let mut empty = regex("(?:)", "g");
        empty.last_index = 1;
        assert_eq!(
            split(&utf16("ab"), &empty, None).unwrap(),
            vec![Some(utf16("a")), Some(utf16("b"))]
        );
        assert_eq!(empty.last_index, 1);
    }

    #[test]
    fn split_limit_and_empty_input_match_the_builtin() {
        let pattern = regex("(?:)", "g");
        assert_eq!(
            split_with_limit(&utf16("ab"), &pattern, 0).unwrap(),
            Vec::<SplitPart>::new()
        );
        assert_eq!(
            split_with_limit(&utf16("ab"), &pattern, 1).unwrap(),
            vec![Some(utf16("a"))]
        );

        let empty_match = regex("(?:)", "");
        assert_eq!(
            split_all(&utf16(""), &empty_match).unwrap(),
            Vec::<SplitPart>::new()
        );
        let no_match = regex("a", "");
        assert_eq!(
            split_all(&utf16(""), &no_match).unwrap(),
            vec![Some(Vec::new())]
        );
    }

    #[test]
    fn split_accepts_optional_numeric_and_string_forms() {
        let pattern = regex(",", "g");
        assert_eq!(
            split_str("a,b,c", &pattern, 2).unwrap(),
            vec![Some(utf16("a")), Some(utf16("b"))]
        );
        assert_eq!(
            split(&utf16("a,b,c"), &pattern, Some(2)).unwrap(),
            vec![Some(utf16("a")), Some(utf16("b"))]
        );
    }

    #[test]
    fn split_without_matches_returns_the_whole_input() {
        let pattern = regex("z", "g");
        assert_eq!(
            split_all(&utf16("abc"), &pattern).unwrap(),
            vec![Some(utf16("abc"))]
        );
    }

    #[test]
    fn split_uses_a_sticky_clone_without_mutating_the_source() {
        let mut pattern = regex("a", "g");
        pattern.last_index = 1;
        assert_eq!(
            split_all(&utf16("ba"), &pattern).unwrap(),
            vec![Some(utf16("b")), Some(Vec::new())]
        );
        assert_eq!(pattern.last_index, 1);
    }

    #[test]
    fn limited_replace_rejects_an_oversized_substitution() {
        let input = vec![b'a' as u16; 4096];
        let mut replacement = Vec::new();
        for _ in 0..4096 {
            replacement.extend("$1".encode_utf16());
        }
        let mut pattern = regex("(.+)", "g");
        assert_eq!(
            replace_with_limit(&input, &mut pattern, &replacement, 1 << 20),
            Err(RegexReplaceError::Replace(ReplaceError::OutputTooLarge))
        );
    }

    #[test]
    fn replacement_result_conversion_is_explicit() {
        assert_eq!(vec![b'A' as u16].into_replacement(), Ok(vec![b'A' as u16]));
        assert_eq!(Err::<Vec<u16>, _>("stop").into_replacement(), Err("stop"));
        assert_eq!(
            replace_str("ba", &mut regex("a", ""), "X").unwrap(),
            utf16("bX")
        );
    }

    #[test]
    fn split_returns_undefined_for_unmatched_captures() {
        let pattern = regex("(a)|(b)", "g");
        assert_eq!(
            split_all(&utf16("ab"), &pattern).unwrap(),
            vec![
                Some(Vec::new()),
                Some(utf16("a")),
                None,
                Some(Vec::new()),
                None,
                Some(utf16("b")),
                Some(Vec::new()),
            ]
        );
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn differential_replace_and_split_against_native_jsc() {
        let executable = std::env::var("NATIVE_JSC")
            .expect("set NATIVE_JSC to a JavaScriptCore shell to run the differential test");

        let replace_cases = [
            ("a", "", "ba", 7usize, "X"),
            ("a", "g", "ba", 1, "X"),
            ("a", "y", "ba", 1, "X"),
            ("a", "y", "ba", 0, "X"),
            ("a", "gy", "ba", 1, "X"),
            ("a", "gy", "aa b", 0, "X"),
            ("a", "g", "ba", 99, "X"),
            ("(a)?b", "g", "b ab", 0, "[$1|$&|$`|$']"),
            ("(a)?b", "gd", "b ab", 0, "[$1|$&|$`|$']"),
            ("(?:)", "g", "ab", 1, "X"),
            ("a*", "g", "ba", 0, "X"),
            ("(a|)*", "g", "aa", 0, "X"),
            ("$", "gm", "a\nb", 0, "X"),
            ("", "", "abc", 99, "X"),
            ("z", "g", "abc", 0, "X"),
            ("(a)|(b)", "g", "ab", 0, "<$1:$2:$&>"),
        ];
        let callback_cases = [
            ("a", "", "ba", 7usize),
            ("a", "g", "ba", 1),
            ("a", "y", "ba", 1),
            ("a", "gy", "aa b", 0),
            ("(a)?b", "g", "b ab", 0),
            ("(a)?b", "gd", "b ab", 0),
            ("(?:)", "g", "ab", 0),
            ("a*", "g", "ba", 0),
            ("(a)|(b)", "g", "ab", 0),
        ];
        let split_cases = [
            ("a", "g", "ba", 1usize, None),
            ("a", "y", "ba", 1, None),
            ("a", "gy", "ba", 1, None),
            ("a", "gy", "aa b", 0, None),
            ("a", "g", "ba", 99, None),
            ("(a)?b", "g", "b ab", 0, None),
            ("(?:)", "g", "ab", 1, None),
            ("(?:)", "g", "", 0, None),
            ("a", "g", "", 0, None),
            ("a", "y", "aba", 0, None),
            ("(a)|(b)", "g", "ab", 0, None),
            (",", "g", "a,b,c", 0, Some(2)),
            ("(?:)", "g", "ab", 0, Some(1)),
            ("", "g", "abc", 0, Some(3)),
        ];

        let mut source = String::from(
            r#"
function enc(units) {
    if (units === undefined) return "u";
    if (!units.length) return "-";
    let text = "";
    for (let i = 0; i < units.length; ++i) {
        let unit = units.charCodeAt(i).toString(16);
        while (unit.length < 4) unit = "0" + unit;
        text += unit;
    }
    return text;
}
function callbackText(matched, ...args) {
    let position = args[args.length - 2];
    let whole = args[args.length - 1];
    let captures = args.slice(0, -2);
    return enc(matched) + "/" + captures.map(enc).join("/") + "/" +
        String(position) + "/" + enc(whole);
}
const replaceCases = [
"#,
        );
        for (pattern, flags, input, start, replacement) in replace_cases {
            source.push('[');
            source.push_str(&js_string(pattern.encode_utf16()));
            source.push(',');
            source.push_str(&js_string(flags.encode_utf16()));
            source.push(',');
            source.push_str(&js_string(input.encode_utf16()));
            source.push(',');
            source.push_str(&start.to_string());
            source.push(',');
            source.push_str(&js_string(replacement.encode_utf16()));
            source.push_str("],\n");
        }
        source.push_str("];\nconst callbackCases = [\n");
        for (pattern, flags, input, start) in callback_cases {
            source.push('[');
            source.push_str(&js_string(pattern.encode_utf16()));
            source.push(',');
            source.push_str(&js_string(flags.encode_utf16()));
            source.push(',');
            source.push_str(&js_string(input.encode_utf16()));
            source.push(',');
            source.push_str(&start.to_string());
            source.push_str("],\n");
        }
        source.push_str("];\nconst splitCases = [\n");
        for (pattern, flags, input, start, limit) in split_cases {
            source.push('[');
            source.push_str(&js_string(pattern.encode_utf16()));
            source.push(',');
            source.push_str(&js_string(flags.encode_utf16()));
            source.push(',');
            source.push_str(&js_string(input.encode_utf16()));
            source.push(',');
            source.push_str(&start.to_string());
            source.push(',');
            match limit {
                Some(limit) => source.push_str(&limit.to_string()),
                None => source.push_str("undefined"),
            }
            source.push_str("],\n");
        }
        source.push_str(
            r#" ];
for (const [pattern, flags, input, start, replacement] of replaceCases) {
    const re = new RegExp(pattern, flags);
    re.lastIndex = start;
    let value;
    try {
        value = RegExp.prototype[Symbol.replace].call(re, input, replacement);
    } catch (error) {
        print("R|abrupt|" + error.name + "|" + re.lastIndex);
        continue;
    }
    print("R|" + enc(value) + "|" + re.lastIndex);
}
for (const [pattern, flags, input, start] of callbackCases) {
    const re = new RegExp(pattern, flags);
    re.lastIndex = start;
    let value;
    try {
        value = RegExp.prototype[Symbol.replace].call(re, input, callbackText);
    } catch (error) {
        print("C|abrupt|" + error.name + "|" + re.lastIndex);
        continue;
    }
    print("C|" + enc(value) + "|" + re.lastIndex);
}
for (const [pattern, flags, input, start, limit] of splitCases) {
    const re = new RegExp(pattern, flags);
    re.lastIndex = start;
    let value;
    try {
        value = RegExp.prototype[Symbol.split].call(re, input, limit);
    } catch (error) {
        print("S|abrupt|" + error.name + "|" + re.lastIndex);
        continue;
    }
    print("S|" + value.map(enc).join(",") + "|" + re.lastIndex);
}
{
    const re = new RegExp("a", "g");
    re.lastIndex = 0;
    try {
        RegExp.prototype[Symbol.replace].call(re, "aba", (matched, ...args) => {
            if (args[args.length - 2] === 2) throw new Error("stop");
            return "X";
        });
        print("X|no|" + re.lastIndex);
    } catch (error) {
        print("X|" + error.message + "|" + re.lastIndex);
    }
}
"#,
        );

        let path = std::env::temp_dir().join(format!(
            "jsc-rs-regex-replace-differential-{}.js",
            std::process::id()
        ));
        {
            let mut file = std::fs::File::create(&path).expect("create differential script");
            file.write_all(source.as_bytes())
                .expect("write differential script");
        }

        let mut child = Command::new(&executable)
            .arg(&path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("failed to run NATIVE_JSC={executable}: {error}"));

        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if child.try_wait().expect("poll native jsc").is_some() {
                break;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("NATIVE_JSC={executable} exceeded the 60 second test timeout");
            }
            thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().expect("read native jsc output");
        let _ = std::fs::remove_file(&path);
        assert!(
            output.status.success(),
            "NATIVE_JSC={executable} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let native = String::from_utf8(output.stdout).expect("native output is UTF-8");
        let mut lines = native.lines();

        for &(pattern, flags, input, start, replacement) in &replace_cases {
            let mut re = regex(pattern, flags);
            re.last_index = start;
            let expected = next_line(&mut lines);
            let actual = match replace(&utf16(input), &mut re, &utf16(replacement)) {
                Ok(value) => format!("R|{}|{}", hex(&value), re.last_index),
                Err(RegexReplaceError::Compile(error)) => {
                    format!("R|abrupt|{error}|{}", re.last_index)
                }
                Err(RegexReplaceError::Match(error)) => {
                    format!("R|abrupt|{error}|{}", re.last_index)
                }
                Err(RegexReplaceError::Replace(error)) => {
                    format!("R|abrupt|{error}|{}", re.last_index)
                }
                Err(RegexReplaceError::Abrupt(error)) => {
                    format!("R|abrupt|{error}|{}", re.last_index)
                }
            };
            assert_eq!(actual, expected, "replace {pattern:?} {flags:?}");
        }

        for &(pattern, flags, input, start) in &callback_cases {
            let mut re = regex(pattern, flags);
            re.last_index = start;
            let expected = next_line(&mut lines);
            let actual = match replace_with_callback(
                &utf16(input),
                &mut re,
                |matched, captures, position, whole| {
                    let mut value = hex(matched);
                    value.push('/');
                    let encoded: Vec<String> = captures
                        .iter()
                        .map(|capture| {
                            capture
                                .as_deref()
                                .map(hex)
                                .unwrap_or_else(|| "u".to_owned())
                        })
                        .collect();
                    value.push_str(&encoded.join("/"));
                    write!(value, "/{position}/{}", hex(whole)).unwrap();
                    Ok::<_, std::convert::Infallible>(utf16(&value))
                },
            ) {
                Ok(value) => format!("C|{}|{}", hex(&value), re.last_index),
                Err(error) => format!("C|abrupt|{error}|{}", re.last_index),
            };
            assert_eq!(actual, expected, "callback {pattern:?} {flags:?}");
        }

        for &(pattern, flags, input, start, limit) in &split_cases {
            let re = regex(pattern, flags);
            let mut re_for_state = re.clone();
            re_for_state.last_index = start;
            let expected = next_line(&mut lines);
            let actual = match split(&utf16(input), &re_for_state, limit) {
                Ok(parts) => {
                    let encoded: Vec<String> = parts
                        .iter()
                        .map(|part| match part {
                            Some(value) => hex(value),
                            None => "u".to_owned(),
                        })
                        .collect();
                    format!("S|{}|{}", encoded.join(","), re_for_state.last_index)
                }
                Err(error) => format!("S|abrupt|{error}|{}", re_for_state.last_index),
            };
            assert_eq!(actual, expected, "split {pattern:?} {flags:?}");
        }

        let expected = next_line(&mut lines);
        let mut re = regex("a", "g");
        let result = replace_with_callback(&utf16("aba"), &mut re, |_, _, position, _| {
            if position == 2 {
                Err("stop")
            } else {
                Ok(utf16("X"))
            }
        });
        let actual = match result {
            Err(RegexReplaceError::Abrupt(error)) => {
                format!("X|{error}|{}", re.last_index)
            }
            other => panic!("unexpected abrupt replacement result: {other:?}"),
        };
        assert_eq!(actual, expected, "abrupt callback");

        assert!(lines.next().is_none(), "native emitted extra lines");
    }

    fn next_line<'a>(lines: &mut impl Iterator<Item = &'a str>) -> String {
        lines.next().expect("native output has a line").to_owned()
    }

    fn js_string(units: impl Iterator<Item = u16>) -> String {
        let mut out = String::from("\"");
        for unit in units {
            out.push_str("\\u");
            out.push_str(&format!("{unit:04x}"));
        }
        out.push('"');
        out
    }

    #[test]
    fn abrupt_replace_error_has_a_message() {
        let mut pattern = regex("a", "g");
        let error = replace_with_callback(&utf16("a"), &mut pattern, |_, _, _, _| {
            Err::<Vec<u16>, _>("stop")
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "replacement callback aborted: stop");
    }
}
