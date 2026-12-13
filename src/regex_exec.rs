// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in the
// repository's LICENSE file. This file adapts the observable object behavior of
// JavaScriptCore's RegExp object and String regular-expression methods; those
// adapted rules remain subject to the upstream terms reproduced below.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/RegExpObject.cpp
//   Source/JavaScriptCore/runtime/RegExpObject.h
//   Source/JavaScriptCore/runtime/RegExpObjectInlines.h
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//   Source/JavaScriptCore/runtime/RegExpPrototypeInlines.h
//   Source/JavaScriptCore/runtime/RegExpMatchesArray.cpp
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//   Source/JavaScriptCore/runtime/JSRegExpStringIterator.cpp
//   Source/JavaScriptCore/runtime/JSRegExpStringIterator.h
//
// The regular-expression grammar and matching engine remain in `crate::yarr`;
// flag parsing and serialization remain in `crate::regexp`. This module only
// implements the object state and call-sequence rules around them.
//
// The adapted JavaScriptCore files are available under the GNU Lesser General
// Public License, version 2 or later. See COPYING.LIB in this repository.
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2003-2021 Apple Inc. All rights reserved.
// Copyright (C) 2003-2023 Apple Inc. All rights reserved.
// Copyright (C) 2004-2024 Apple Inc. All rights reserved.
// Copyright (C) 2009 Torch Mobile, Inc.
// Copyright (C) 2015 Jordan Harband (ljharb@gmail.com)
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
//
// `RegExpMatchesArray.cpp`, `JSRegExpStringIterator.cpp` and
// `JSRegExpStringIterator.h` use the following BSD 2-Clause notice:
//
// Copyright (C) 2012-2026 Apple Inc. All rights reserved.
// Copyright (C) 2024 Sosuke Suzuki <aosukeke@gmail.com>.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR CONTRIBUTORS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
// CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
// SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
// INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
// CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
// ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED
// OF THE POSSIBILITY OF SUCH DAMAGE.

//! JavaScript `RegExp` object state around the Yarr parser and matcher.
//!
//! [`RegExp`] owns the mutable `lastIndex` property, dispatches `exec` and
//! `test` with the global/sticky rules, and exposes the string methods that
//! depend on those rules. Pattern compilation and matching are delegated to
//! [`crate::yarr`]; flags are parsed and serialized only by
//! [`crate::regexp`]. There is no second pattern parser in this module.
//!
//! The implemented semantics are:
//!
//! - `exec` ignores `lastIndex` for a non-global, non-sticky pattern, and
//!   never changes it. Global and sticky patterns start at `lastIndex`, reset
//!   it to zero when matching fails or the index is past the input, and set it
//!   to the end of a successful match.
//! - `test` uses the same search and `lastIndex` updates as `exec`.
//! - `String.prototype.match` delegates to `exec` for a non-global pattern. A
//!   global pattern starts at zero and collects the matched strings; an empty
//!   match advances by one UTF-16 code unit, or one code point under `u`,
//!   before the next search.
//! - `String.prototype.matchAll` requires a global pattern, copies the current
//!   `lastIndex` into an internal clone, and leaves the original object's
//!   `lastIndex` untouched. Its iterator uses the same zero-width advance.
//! - A `d` pattern includes the `indices` array: one optional `(start, end)`
//!   pair per capture slot. A group that did not participate is `None`, as is
//!   the whole `indices` array when `d` is absent.
//!
//! Unicode mode (`u`) is passed through to [`crate::yarr`], whose supported
//! subset matches UTF-16 surrogate pairs as single code points. Unicode Sets
//! (`v`) accepts flat literal classes and structural patterns such as
//! empty groups and wildcard repetitions.
//! Empty-match advances use [`advance_string_index`] so Unicode patterns
//! never stop between a high and low surrogate.
//!
//! All input and capture offsets are UTF-16 code-unit indices. Results that
//! expose text borrow it from the caller when possible; the global `match`
//! result and the `matchAll` iterator own a bounded copy of the input because
//! their lifetime outlives the individual search call.

use core::fmt;
use std::borrow::Cow;
use std::error::Error;

use crate::regexp::{self, Flags};
use crate::yarr::{self, CaptureSlot, CompileError, MatchError};

/// Input accepted by the object methods.
///
/// Implemented for UTF-16 slices and for Rust strings. A string is encoded as
/// UTF-16 once for the operation; a slice is borrowed without copying. The
/// trait exists so callers can pass either representation without a second
/// method for every operation.
pub trait Utf16Input<'a> {
    /// Convert this value to UTF-16 code units.
    fn into_utf16(self) -> Cow<'a, [u16]>;
}

impl<'a> Utf16Input<'a> for &'a str {
    fn into_utf16(self) -> Cow<'a, [u16]> {
        Cow::Owned(self.encode_utf16().collect())
    }
}

impl<'a> Utf16Input<'a> for &'a String {
    fn into_utf16(self) -> Cow<'a, [u16]> {
        Cow::Owned(self.as_str().encode_utf16().collect())
    }
}

impl<'a> Utf16Input<'a> for &'a [u16] {
    fn into_utf16(self) -> Cow<'a, [u16]> {
        Cow::Borrowed(self)
    }
}

impl<'a> Utf16Input<'a> for &'a Vec<u16> {
    fn into_utf16(self) -> Cow<'a, [u16]> {
        Cow::Borrowed(self.as_slice())
    }
}

impl<'a, const N: usize> Utf16Input<'a> for &'a [u16; N] {
    fn into_utf16(self) -> Cow<'a, [u16]> {
        Cow::Borrowed(self.as_slice())
    }
}

impl Utf16Input<'static> for String {
    fn into_utf16(self) -> Cow<'static, [u16]> {
        Cow::Owned(self.encode_utf16().collect())
    }
}

impl Utf16Input<'static> for Vec<u16> {
    fn into_utf16(self) -> Cow<'static, [u16]> {
        Cow::Owned(self)
    }
}

/// The result of one successful `exec`, including capture and `d`-flag data.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecResult {
    /// `index`: the code-unit offset of the whole match.
    pub index: usize,
    /// The same value as [`Self::index`], named like [`crate::yarr::Match`].
    pub start: usize,
    /// The code-unit offset just past the whole match.
    pub end: usize,
    /// Capture slots in opening-parenthesis order. Slot zero is the whole
    /// match; an unmatched group is `None`.
    pub captures: Vec<CaptureSlot>,
    /// The `indices` array produced by a `d` pattern. `None` when `d` is
    /// absent. When present it has the same shape as [`Self::captures`].
    pub indices: Option<Vec<CaptureSlot>>,
}

impl ExecResult {
    /// Return one capture span. Slot zero is the whole match.
    #[must_use]
    pub fn capture(&self, index: usize) -> CaptureSlot {
        self.captures.get(index).copied().flatten()
    }

    /// Return the whole match span.
    #[must_use]
    pub const fn span(&self) -> (usize, usize) {
        (self.index, self.end)
    }

    /// Return the whole matched text from `input`.
    #[must_use]
    pub fn matched<'a>(&self, input: &'a [u16]) -> Option<&'a [u16]> {
        input.get(self.index..self.end)
    }

    /// Return the text of one capture from `input`, or `None` when the group
    /// did not participate or the index is out of range.
    #[must_use]
    pub fn capture_text<'a>(&self, input: &'a [u16], index: usize) -> Option<&'a [u16]> {
        let (start, end) = self.capture(index)?;
        input.get(start..end)
    }

    /// Return the `indices` slots when the pattern had the `d` flag.
    #[must_use]
    pub fn indices(&self) -> Option<&[CaptureSlot]> {
        self.indices.as_deref()
    }

    /// Return one `indices` slot when the pattern had the `d` flag.
    #[must_use]
    pub fn index_capture(&self, index: usize) -> CaptureSlot {
        self.indices
            .as_ref()
            .and_then(|indices| indices.get(index).copied().flatten())
    }
}

/// The two shapes returned by `String.prototype.match`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StringMatch {
    /// A non-global pattern returns the same object `exec` would return.
    Match(ExecResult),
    /// A global pattern returns the matched strings in order. There are no
    /// capture or index arrays in this shape.
    Global(Vec<Vec<u16>>),
}

impl StringMatch {
    /// Return whether this is the global array shape.
    #[must_use]
    pub const fn is_global(&self) -> bool {
        matches!(self, Self::Global(_))
    }

    /// Return the `exec` result for a non-global match.
    #[must_use]
    pub const fn as_match(&self) -> Option<&ExecResult> {
        match self {
            Self::Match(result) => Some(result),
            Self::Global(_) => None,
        }
    }

    /// Return the matched strings for a global match.
    #[must_use]
    pub fn as_global(&self) -> Option<&[Vec<u16>]> {
        match self {
            Self::Global(matches) => Some(matches),
            Self::Match(_) => None,
        }
    }

    /// Consume the value and return the matched strings for a global match.
    #[must_use]
    pub fn into_global(self) -> Option<Vec<Vec<u16>>> {
        match self {
            Self::Global(matches) => Some(matches),
            Self::Match(_) => None,
        }
    }
}

/// A failure that belongs to the string method rather than to compilation or
/// matching.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MatchAllError {
    /// `String.prototype.matchAll` rejects a non-global pattern.
    NonGlobal,
}

impl fmt::Display for MatchAllError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonGlobal => formatter.write_str(
                "String.prototype.matchAll argument must not be a non-global regular expression",
            ),
        }
    }
}

impl Error for MatchAllError {}

/// A compiled JavaScript regular expression with mutable `lastIndex` state.
#[derive(Clone, Debug)]
pub struct RegExp {
    regex: yarr::Regex,
    /// The parsed flag set. Also available through [`Self::flags`].
    pub flags: Flags,
    /// The pattern source. Also available through [`Self::source`].
    pub source: Vec<u16>,
    /// The JavaScript `lastIndex` value. It is a `usize` because only numeric
    /// non-negative values can reach a match attempt in this model.
    pub last_index: usize,
}

/// Alias for callers that name the type after the module.
pub type Regex = RegExp;

impl RegExp {
    /// Compile a pattern and flags from Rust strings.
    ///
    /// Flags are parsed by [`crate::regexp::parse_flags`]. Invalid or
    /// unsupported flags produce
    /// [`CompileError::InvalidRegularExpressionFlags`] or
    /// [`CompileError::Unsupported`]; pattern errors are reported by Yarr.
    pub fn new(pattern: &str, flags: &str) -> Result<Self, CompileError> {
        let code_units: Vec<u16> = pattern.encode_utf16().collect();
        let flag_units: Vec<u16> = flags.encode_utf16().collect();
        Self::new_utf16(&code_units, &flag_units)
    }

    /// Compile a UTF-16 pattern and UTF-16 flags, as a JavaScript source
    /// string stores them.
    pub fn new_utf16(pattern: &[u16], flags: &[u16]) -> Result<Self, CompileError> {
        let parsed =
            regexp::parse_flags(flags).ok_or(CompileError::InvalidRegularExpressionFlags)?;
        Self::new_with_flags(pattern, parsed)
    }

    /// Compile a pattern with an already parsed flag set.
    ///
    /// The structural subset and flat Unicode sets can use the existing
    /// code-point matcher. Reject other set syntax before passing it to
    /// Yarr: in particular, subtraction is not a range.
    pub fn new_with_flags(pattern: &[u16], flags: Flags) -> Result<Self, CompileError> {
        if flags.contains(Flags::UNICODE_SETS)
            && (flags.contains(Flags::UNICODE) || !supported_unicode_sets_pattern(pattern))
        {
            return Err(CompileError::Unsupported("Unicode Sets flag"));
        }

        let yarr_flags = yarr::Flags {
            has_indices: flags.contains(Flags::HAS_INDICES),
            global: flags.contains(Flags::GLOBAL),
            ignore_case: flags.contains(Flags::IGNORE_CASE),
            multiline: flags.contains(Flags::MULTILINE),
            dot_all: flags.contains(Flags::DOT_ALL),
            unicode: flags.contains(Flags::UNICODE) || flags.contains(Flags::UNICODE_SETS),
            sticky: flags.contains(Flags::STICKY),
        };
        let regex = yarr::Regex::new_utf16(pattern, yarr_flags)?;
        Ok(Self {
            regex,
            flags,
            source: pattern.to_vec(),
            last_index: 0,
        })
    }

    /// Return the parsed flags.
    #[must_use]
    pub const fn flags(&self) -> Flags {
        self.flags
    }

    /// Serialize the flags with [`crate::regexp::flags_string`].
    #[must_use]
    pub fn flags_string(&self) -> regexp::FlagsString {
        regexp::flags_string(self.flags)
    }

    /// Return the pattern source as UTF-16 code units.
    #[must_use]
    pub fn source(&self) -> &[u16] {
        &self.source
    }

    /// Named capture declarations. A duplicate name in disjoint alternatives
    /// is one entry with several capture indices.
    #[must_use]
    pub fn named_groups(&self) -> &[yarr::NamedGroup] {
        self.regex.named_groups()
    }

    /// Return whether the `g` flag is set.
    #[must_use]
    pub const fn global(&self) -> bool {
        self.flags.contains(Flags::GLOBAL)
    }

    /// Return whether the `y` flag is set.
    #[must_use]
    pub const fn sticky(&self) -> bool {
        self.flags.contains(Flags::STICKY)
    }

    /// Return whether the `d` flag is set.
    #[must_use]
    pub const fn has_indices(&self) -> bool {
        self.flags.contains(Flags::HAS_INDICES)
    }

    /// Return whether the pattern is global or sticky, the two modes that use
    /// and update `lastIndex`.
    #[must_use]
    pub const fn uses_last_index(&self) -> bool {
        self.global() || self.sticky()
    }

    /// Set `lastIndex` directly.
    pub fn set_last_index(&mut self, last_index: usize) {
        self.last_index = last_index;
    }

    /// Return `lastIndex`.
    #[must_use]
    pub const fn last_index(&self) -> usize {
        self.last_index
    }

    /// Execute with `RegExp.prototype.exec` state rules.
    ///
    /// Non-global, non-sticky patterns ignore and preserve `lastIndex`.
    /// Global and sticky patterns start at `lastIndex`, reset it to zero when
    /// there is no match or the index is past the input, and store the end of
    /// a successful match.
    pub fn exec<'a, I: Utf16Input<'a>>(
        &mut self,
        input: I,
    ) -> Result<Option<ExecResult>, MatchError> {
        let input = input.into_utf16();
        let uses_last_index = self.uses_last_index();
        let start = if uses_last_index { self.last_index } else { 0 };

        let found = self.regex.exec(input.as_ref(), start)?;
        let Some(matched) = found else {
            if uses_last_index {
                self.last_index = 0;
            }
            return Ok(None);
        };

        if uses_last_index {
            self.last_index = matched.end;
        }

        let captures = matched.captures;
        let indices = self.has_indices().then(|| captures.clone());
        Ok(Some(ExecResult {
            index: matched.start,
            start: matched.start,
            end: matched.end,
            captures,
            indices,
        }))
    }

    /// Execute a Rust string with `exec` semantics.
    pub fn exec_str(&mut self, input: &str) -> Result<Option<ExecResult>, MatchError> {
        self.exec(input)
    }

    /// Execute UTF-16 code units with `exec` semantics.
    pub fn exec_utf16(&mut self, input: &[u16]) -> Result<Option<ExecResult>, MatchError> {
        self.exec(input)
    }

    /// Execute with `RegExp.prototype.test` state rules.
    ///
    /// `test` performs the same search as [`Self::exec`] and therefore applies
    /// the same `lastIndex` updates.
    pub fn test<'a, I: Utf16Input<'a>>(&mut self, input: I) -> Result<bool, MatchError> {
        Ok(self.exec(input)?.is_some())
    }

    /// Test a Rust string.
    pub fn test_str(&mut self, input: &str) -> Result<bool, MatchError> {
        self.test(input)
    }

    /// Test UTF-16 code units.
    pub fn test_utf16(&mut self, input: &[u16]) -> Result<bool, MatchError> {
        self.test(input)
    }

    /// Apply `String.prototype.match`.
    ///
    /// A non-global pattern returns [`StringMatch::Match`] from one `exec`
    /// call. A global pattern resets `lastIndex` to zero, repeatedly executes,
    /// and returns [`StringMatch::Global`] with the matched strings, or `None`
    /// when nothing matched. A zero-width match advances `lastIndex` by one
    /// code unit so the collection terminates.
    pub fn string_match<'a, I: Utf16Input<'a>>(
        &mut self,
        input: I,
    ) -> Result<Option<StringMatch>, MatchError> {
        let input = input.into_utf16();

        if !self.global() {
            return Ok(self.exec(input.as_ref())?.map(StringMatch::Match));
        }

        self.last_index = 0;
        let mut matches: Vec<Vec<u16>> = Vec::new();
        while let Some(matched) = self.exec(input.as_ref())? {
            matches.push(input[matched.index..matched.end].to_vec());

            if matched.index == matched.end {
                self.last_index =
                    advance_string_index(input.as_ref(), self.last_index, self.full_unicode());
            }
        }

        if matches.is_empty() {
            Ok(None)
        } else {
            Ok(Some(StringMatch::Global(matches)))
        }
    }

    /// Apply `String.prototype.match` to a Rust string.
    pub fn match_str(&mut self, input: &str) -> Result<Option<StringMatch>, MatchError> {
        self.string_match(input)
    }

    /// Apply `String.prototype.match` to UTF-16 code units.
    pub fn match_utf16(&mut self, input: &[u16]) -> Result<Option<StringMatch>, MatchError> {
        self.string_match(input)
    }

    /// Alias for [`Self::string_match`].
    pub fn match_string<'a, I: Utf16Input<'a>>(
        &mut self,
        input: I,
    ) -> Result<Option<StringMatch>, MatchError> {
        self.string_match(input)
    }

    /// Alias for [`Self::string_match`] using a raw identifier for the builtin
    /// method name.
    pub fn r#match<'a, I: Utf16Input<'a>>(
        &mut self,
        input: I,
    ) -> Result<Option<StringMatch>, MatchError> {
        self.string_match(input)
    }

    /// Apply `String.prototype.matchAll`.
    ///
    /// The method requires a global pattern, exactly as the builtin does. It
    /// clones the compiled pattern and copies `lastIndex` into the clone; the
    /// original `lastIndex` is not modified. The returned iterator drives the
    /// clone and performs the same zero-width advance as [`Self::string_match`].
    pub fn match_all<'a, I: Utf16Input<'a>>(
        &self,
        input: I,
    ) -> Result<MatchAll<'a>, MatchAllError> {
        if !self.global() {
            return Err(MatchAllError::NonGlobal);
        }

        Ok(MatchAll {
            regex: self.clone(),
            input: input.into_utf16(),
            full_unicode: self.full_unicode(),
            done: false,
        })
    }

    /// Apply `String.prototype.matchAll` to a Rust string.
    pub fn match_all_str<'a>(&self, input: &'a str) -> Result<MatchAll<'a>, MatchAllError> {
        self.match_all(input)
    }

    /// Apply `String.prototype.matchAll` to UTF-16 code units.
    pub fn match_all_utf16<'a>(&self, input: &'a [u16]) -> Result<MatchAll<'a>, MatchAllError> {
        self.match_all(input)
    }

    const fn full_unicode(&self) -> bool {
        self.flags.contains(Flags::UNICODE) || self.flags.contains(Flags::UNICODE_SETS)
    }
}

// Restrict the common subset to ClassSetCharacter literals with no
// reserved ASCII punctuators, escapes, strings, nesting or set operations.
// Yarr validates range ordering and handles supplementary code points.
fn supported_unicode_sets_pattern(pattern: &[u16]) -> bool {
    // Empty groups, anchors and wildcard repetitions have no set syntax
    // but still require code-point matching and Unicode empty advancement.
    // Leave structural syntax validation to the regular expression parser.
    if pattern
        .iter()
        .all(|&unit| u8::try_from(unit).is_ok_and(|c| b"^$().?:*+|".contains(&c)))
    {
        return true;
    }
    let [91, body @ .., 93] = pattern else {
        return false;
    };
    let body = body.strip_prefix(&[94]).unwrap_or(body);
    let literal = |c: char| !c.is_ascii() || c.is_ascii_alphanumeric() || matches!(c, ' ' | '_');
    let mut chars = char::decode_utf16(body.iter().copied()).peekable();
    while let Some(start) = chars.next() {
        if !start.is_ok_and(literal) {
            return false;
        }
        if matches!(chars.peek(), Some(Ok('-'))) {
            chars.next();
            if !chars.next().is_some_and(|end| end.is_ok_and(literal)) {
                return false;
            }
        }
    }
    true
}

/// The lazy iterator returned by [`RegExp::match_all`].
///
/// This reproduces the `RegExpStringIterator`: each item is one `exec` result,
/// the search stops after the first failure, and an empty match advances the
/// internal clone's `lastIndex` by one code unit before the next item.
#[derive(Clone, Debug)]
pub struct MatchAll<'a> {
    regex: RegExp,
    input: Cow<'a, [u16]>,
    full_unicode: bool,
    done: bool,
}

impl Iterator for MatchAll<'_> {
    type Item = Result<ExecResult, MatchError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }

        match self.regex.exec(self.input.as_ref()) {
            Ok(Some(matched)) => {
                if matched.index == matched.end {
                    self.regex.last_index = advance_string_index(
                        self.input.as_ref(),
                        self.regex.last_index,
                        self.full_unicode,
                    );
                }
                Some(Ok(matched))
            }
            Ok(None) => {
                self.done = true;
                None
            }
            Err(error) => {
                self.done = true;
                Some(Err(error))
            }
        }
    }
}

/// `AdvanceStringIndex` from ES2026 22.2.7.3 and
/// `advanceStringIndex` in `RegExpObjectInlines.h`.
///
/// The non-Unicode path increments by one. The Unicode path keeps a surrogate
/// pair together for both Unicode and Unicode Sets.
pub fn advance_string_index(input: &[u16], index: usize, full_unicode: bool) -> usize {
    if !full_unicode {
        return index.saturating_add(1);
    }

    if index >= input.len().saturating_sub(1) {
        return index.saturating_add(1);
    }

    let first = input[index];
    if !(0xd800..=0xdbff).contains(&first) {
        return index + 1;
    }

    let second = input[index + 1];
    if !(0xdc00..=0xdfff).contains(&second) {
        return index + 1;
    }

    index + 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn regex(pattern: &str, flags: &str) -> RegExp {
        RegExp::new(pattern, flags).expect("pattern compiles")
    }

    fn span(result: &Option<ExecResult>) -> Option<(usize, usize)> {
        result.as_ref().map(ExecResult::span)
    }

    #[test]
    fn non_global_exec_ignores_and_preserves_last_index() {
        let mut pattern = regex("a", "");
        pattern.last_index = 1;
        assert_eq!(span(&pattern.exec("ba").unwrap()), Some((1, 2)));
        assert_eq!(pattern.last_index, 1);

        pattern.last_index = 99;
        assert_eq!(span(&pattern.exec("ba").unwrap()), Some((1, 2)));
        assert_eq!(pattern.last_index, 99);
    }

    #[test]
    fn lookahead_captures_are_visible_in_exec_results() {
        let mut pattern = regex("(?=(a+))a", "d");
        let matched = pattern.exec("aa").unwrap().unwrap();
        assert_eq!(matched.span(), (0, 1));
        assert_eq!(matched.captures, vec![Some((0, 1)), Some((0, 2))]);
        assert_eq!(matched.indices, Some(vec![Some((0, 1)), Some((0, 2))]));

        let mut negative = regex("(?!(a)b)(a)c", "");
        let matched = negative.exec("ac").unwrap().unwrap();
        assert_eq!(matched.span(), (0, 2));
        assert_eq!(matched.captures, vec![Some((0, 2)), None, Some((0, 1))]);
    }

    #[test]
    fn global_exec_updates_and_resets_last_index() {
        let mut pattern = regex("a", "g");
        assert_eq!(span(&pattern.exec("ba").unwrap()), Some((1, 2)));
        assert_eq!(pattern.last_index, 2);

        assert_eq!(span(&pattern.exec("ba").unwrap()), None);
        assert_eq!(pattern.last_index, 0);

        pattern.last_index = 99;
        assert_eq!(span(&pattern.exec("ba").unwrap()), None);
        assert_eq!(pattern.last_index, 0);
    }

    #[test]
    fn sticky_exec_starts_only_at_last_index() {
        let mut pattern = regex("a", "y");
        pattern.last_index = 1;
        assert_eq!(span(&pattern.exec("ba").unwrap()), Some((1, 2)));
        assert_eq!(pattern.last_index, 2);

        pattern.last_index = 0;
        assert_eq!(span(&pattern.exec("ba").unwrap()), None);
        assert_eq!(pattern.last_index, 0);
    }

    #[test]
    fn test_uses_exec_state_rules() {
        let mut global = regex("a", "g");
        assert!(global.test("ba").unwrap());
        assert_eq!(global.last_index, 2);
        assert!(!global.test("ba").unwrap());
        assert_eq!(global.last_index, 0);

        let mut plain = regex("a", "");
        plain.last_index = 1;
        assert!(plain.test("ba").unwrap());
        assert_eq!(plain.last_index, 1);
    }

    #[test]
    fn captures_and_indices_follow_the_d_flag() {
        let input: Vec<u16> = "ab".encode_utf16().collect();

        let mut plain = regex("((a)|(z))b", "");
        let matched = plain.exec(input.as_slice()).unwrap().unwrap();
        assert_eq!(matched.index, 0);
        assert_eq!(
            matched.captures,
            vec![Some((0, 2)), Some((0, 1)), Some((0, 1)), None]
        );
        assert_eq!(matched.indices, None);
        assert_eq!(
            matched.capture_text(input.as_slice(), 2),
            Some(&input[0..1])
        );

        let mut indexed = regex("((a)|(z))b", "d");
        let matched = indexed.exec(input.as_slice()).unwrap().unwrap();
        assert_eq!(matched.indices, Some(matched.captures.clone()));
        assert_eq!(matched.index_capture(3), None);
        assert_eq!(matched.index_capture(2), Some((0, 1)));
    }

    #[test]
    fn match_returns_exec_result_without_global_flag() {
        let mut pattern = regex("(a)", "d");
        pattern.last_index = 1;
        let matched = pattern.string_match("ba").unwrap().unwrap();
        let result = matched.as_match().expect("non-global shape");
        assert_eq!(result.span(), (1, 2));
        assert_eq!(result.captures, vec![Some((1, 2)), Some((1, 2))]);
        assert_eq!(result.indices, Some(result.captures.clone()));
        assert_eq!(pattern.last_index, 1);
    }

    #[test]
    fn sticky_match_without_global_uses_exec_state() {
        let mut pattern = regex("a", "y");
        pattern.last_index = 1;
        let matched = pattern.string_match("ba").unwrap().unwrap();
        assert_eq!(matched.as_match().expect("exec shape").span(), (1, 2));
        assert_eq!(pattern.last_index, 2);
    }

    #[test]
    fn global_match_collects_strings_and_advances_empty_matches() {
        let mut pattern = regex("a", "g");
        pattern.last_index = 1;
        let matched = pattern.string_match("baaa").unwrap().unwrap();
        assert_eq!(
            matched.as_global(),
            Some(&[vec![b'a' as u16], vec![b'a' as u16], vec![b'a' as u16]][..])
        );
        assert_eq!(pattern.last_index, 0);

        let mut empty = regex("(?:)", "g");
        empty.last_index = 1;
        let matched = empty.string_match("ab").unwrap().unwrap();
        assert_eq!(
            matched.as_global(),
            Some(&[Vec::new(), Vec::new(), Vec::new()][..])
        );
        assert_eq!(empty.last_index, 0);

        let mut none = regex("z", "g");
        assert_eq!(none.string_match("ab").unwrap(), None);
        assert_eq!(none.last_index, 0);
    }

    #[test]
    fn match_all_requires_global_and_clones_last_index() {
        let original = regex("a", "y");
        assert_eq!(
            original.match_all("a").unwrap_err(),
            MatchAllError::NonGlobal
        );

        let mut original = regex("a", "g");
        original.last_index = 1;
        let collected: Vec<_> = original
            .match_all("ba")
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(collected.len(), 1);
        assert_eq!(collected[0].span(), (1, 2));
        assert_eq!(original.last_index, 1);
    }

    #[test]
    fn match_all_advances_zero_width_matches() {
        let pattern = regex("(?:)", "g");
        let collected: Vec<_> = pattern
            .match_all("ab")
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(collected.len(), 3);
        assert_eq!(collected[0].span(), (0, 0));
        assert_eq!(collected[1].span(), (1, 1));
        assert_eq!(collected[2].span(), (2, 2));
        assert_eq!(pattern.last_index, 0);
    }

    #[test]
    fn match_all_preserves_captures_and_indices() {
        let pattern = regex("(a)?b", "gd");
        let collected: Vec<_> = pattern
            .match_all("b ab")
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(collected.len(), 2);
        assert_eq!(collected[0].span(), (0, 1));
        assert_eq!(collected[0].captures, vec![Some((0, 1)), None]);
        assert_eq!(collected[0].indices, Some(vec![Some((0, 1)), None]));
        assert_eq!(collected[1].span(), (2, 4));
        assert_eq!(collected[1].captures, vec![Some((2, 4)), Some((2, 3))]);
        assert_eq!(collected[1].indices, Some(vec![Some((2, 4)), Some((2, 3))]));
    }

    #[test]
    fn unicode_set_classes_keep_their_flag_and_use_code_points() {
        let empty = regex("(?:)", "gv");
        assert_eq!(
            empty
                .match_all_str("😀")
                .unwrap()
                .map(|m| m.unwrap().index)
                .collect::<Vec<_>>(),
            [0, 2]
        );
        let mut pattern = regex("[a-c😀]", "gv");
        assert_eq!(pattern.flags_string().as_str(), "gv");
        assert_eq!(pattern.exec_str("d😀b").unwrap().unwrap().end, 3);
        assert_eq!(pattern.exec_str("d😀b").unwrap().unwrap().index, 3);
        for source in ["[a--b]", "[a&&b]", "[[ab]]", "[a-]", "[a-b-c]", r"[\q{ab}]"] {
            assert!(
                matches!(RegExp::new(source, "v"), Err(CompileError::Unsupported(_))),
                "{source}"
            );
        }
    }

    #[test]
    fn flags_and_source_use_regexp_helpers() {
        let pattern = regex("a", "midg");
        assert_eq!(pattern.flags_string().as_str(), "dgim");
        assert_eq!(pattern.source(), &[b'a' as u16]);
        assert!(pattern.global());
        assert!(!pattern.sticky());
        assert!(pattern.has_indices());

        assert!(RegExp::new("a", "u").is_ok());
        assert_eq!(
            RegExp::new("a", "v").unwrap_err(),
            CompileError::Unsupported("Unicode Sets flag")
        );
        assert_eq!(
            RegExp::new("a", "uv").unwrap_err(),
            CompileError::InvalidRegularExpressionFlags
        );
        assert_eq!(
            RegExp::new("a", "gg").unwrap_err(),
            CompileError::InvalidRegularExpressionFlags
        );
    }

    #[test]
    fn utf16_input_accepts_strings_and_slices() {
        let units: Vec<u16> = "ba".encode_utf16().collect();
        let mut from_slice = regex("a", "g");
        assert_eq!(
            from_slice.exec(units.as_slice()).unwrap().unwrap().span(),
            (1, 2)
        );

        let mut from_string = regex("a", "g");
        assert_eq!(from_string.exec("ba").unwrap().unwrap().span(), (1, 2));
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn differential_exec_and_string_methods_against_native_jsc() {
        use std::io::Write;
        use std::process::{Command, Stdio};
        use std::thread;
        use std::time::{Duration, Instant};

        let executable = std::env::var("NATIVE_JSC")
            .expect("set NATIVE_JSC to a JavaScriptCore shell to run the differential test");

        let cases = [
            ("", "", "abc", 0usize),
            ("a", "", "ba", 7),
            ("a", "g", "ba", 0),
            ("a", "g", "ba", 1),
            ("a", "g", "ba", 2),
            ("a", "g", "ba", 99),
            ("a", "y", "ba", 0),
            ("a", "y", "ba", 1),
            ("a", "y", "ba", 2),
            ("(a)?b", "g", "b ab", 0),
            ("(a)?b", "gd", "b ab", 0),
            ("a*", "g", "ba", 0),
            ("(?:)", "g", "ab", 0),
            ("(?:)", "g", "ab", 1),
            ("(?:)", "g", "ab", 2),
            ("(?:)", "g", "", 0),
            ("(?:)", "y", "ab", 0),
            ("(?:)", "gy", "ab", 0),
            ("a*", "g", "", 0),
            ("a*", "gy", "ba", 0),
            ("a*", "gy", "aa b", 0),
            ("$", "g", "ab", 0),
            ("^", "gm", "a\nb", 0),
            ("(a)?b", "g", "b ab", 2),
            ("(a)?b", "gd", "b ab", 2),
            ("(a)?b", "", "b", 99),
            ("a", "y", "ba", 2),
            ("a", "g", "aaa", 1),
            ("(?:ab)*", "g", "abab", 0),
            ("(a|)*", "g", "aa", 0),
            ("(?:(a)|(b))+", "gd", "ab", 0),
        ];

        let mut source = String::from("const cases = [\n");
        for (pattern, flags, input, start) in cases {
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
        source.push_str(
            r#"];
function units(s) {
    const out = [];
    for (let i = 0; i < s.length; ++i) out.push(s.charCodeAt(i).toString(16));
    return out.join(",");
}
function execLine(m) {
    if (m === null) return "null";
    const out = [m.index, m.index + m[0].length, m.length];
    for (let i = 0; i < m.length; ++i) {
        const r = m.indices ? m.indices[i] : undefined;
        out.push(r === undefined ? "u" : (r[0] + "," + r[1]));
    }
    return out.join("|");
}
for (const [pattern, flags, input, start] of cases) {
    let re = new RegExp(pattern, flags);
    re.lastIndex = start;
    print("E|" + execLine(re.exec(input)) + "|" + re.lastIndex);

    re = new RegExp(pattern, flags);
    re.lastIndex = start;
    print("T|" + re.test(input) + "|" + re.lastIndex);

    re = new RegExp(pattern, flags);
    re.lastIndex = start;
    const global = flags.includes("g");
    if (!global) {
        const m = re.exec(input);
        print("M|" + execLine(m) + "|" + re.lastIndex);
    } else {
        const all = input.match(re);
        const encoded = all === null ? "null" :
            all.map(s => s.length + ":" + units(s)).join(";");
        print("M|" + encoded + "|" + re.lastIndex);
    }
}

for (const [pattern, flags, input, start] of cases) {
    if (!flags.includes("g")) continue;
    const re = new RegExp(pattern, flags);
    re.lastIndex = start;
    const iterator = input.matchAll(re);
    const items = [];
    for (const m of iterator) items.push(execLine(m));
    print("A|" + items.join(";") + "|" + re.lastIndex);
}
"#,
        );

        let path = std::env::temp_dir().join(format!(
            "jsc-rs-regex-exec-differential-{}.js",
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
        let mut expected = native.lines();
        let mut checked = 0usize;

        for &(pattern, flags, input, start) in &cases {
            let mut re = regex(pattern, flags);
            re.last_index = start;

            let exec = re.exec(input).unwrap();
            let actual = format!(
                "E|{}|{}",
                exec_encoding(exec.as_ref(), re.has_indices()),
                re.last_index
            );
            assert_eq!(
                actual,
                next_line(&mut expected),
                "exec {pattern:?} {flags:?}"
            );

            re = regex(pattern, flags);
            re.last_index = start;
            let test = re.test(input).unwrap();
            let actual = format!("T|{test}|{}", re.last_index);
            assert_eq!(
                actual,
                next_line(&mut expected),
                "test {pattern:?} {flags:?}"
            );

            re = regex(pattern, flags);
            re.last_index = start;
            if re.global() {
                let matched = re.string_match(input).unwrap();
                let encoded = match matched {
                    None => "null".to_string(),
                    Some(StringMatch::Global(matches)) => matches
                        .iter()
                        .map(|matched| {
                            let units: Vec<String> =
                                matched.iter().map(|unit| format!("{unit:x}")).collect();
                            format!("{}:{}", matched.len(), units.join(","))
                        })
                        .collect::<Vec<_>>()
                        .join(";"),
                    Some(StringMatch::Match(_)) => unreachable!("global match shape"),
                };
                let actual = format!("M|{encoded}|{}", re.last_index);
                assert_eq!(
                    actual,
                    next_line(&mut expected),
                    "match {pattern:?} {flags:?}"
                );
            } else {
                let matched = re.string_match(input).unwrap();
                let actual = format!(
                    "M|{}|{}",
                    exec_encoding(
                        matched.as_ref().and_then(StringMatch::as_match),
                        re.has_indices()
                    ),
                    re.last_index
                );
                assert_eq!(
                    actual,
                    next_line(&mut expected),
                    "match {pattern:?} {flags:?}"
                );
            }
            checked += 1;
        }

        for &(pattern, flags, input, start) in &cases {
            if !flags.contains('g') {
                continue;
            }
            let mut re = regex(pattern, flags);
            re.last_index = start;
            let mut results = Vec::new();
            for matched in re.match_all(input).unwrap() {
                let matched = matched.unwrap();
                results.push(exec_encoding(Some(&matched), re.has_indices()));
            }
            let actual = format!("A|{}|{}", results.join(";"), re.last_index);
            assert_eq!(
                actual,
                next_line(&mut expected),
                "matchAll {pattern:?} {flags:?}"
            );
            checked += 1;
        }

        assert!(expected.next().is_none(), "native emitted extra lines");
        assert_eq!(
            checked,
            cases.len() + cases.iter().filter(|case| case.1.contains('g')).count()
        );
    }

    fn next_line<'a>(lines: &mut impl Iterator<Item = &'a str>) -> String {
        lines.next().expect("native output has a line").to_string()
    }

    fn exec_encoding(matched: Option<&ExecResult>, include_indices: bool) -> String {
        let Some(matched) = matched else {
            return "null".to_string();
        };
        let mut out = vec![
            matched.index.to_string(),
            matched.end.to_string(),
            matched.captures.len().to_string(),
        ];
        for slot in &matched.captures {
            out.push(match slot {
                Some((start, end)) if include_indices => format!("{start},{end}"),
                Some(_) => "u".to_string(),
                None => "u".to_string(),
            });
        }
        out.join("|")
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
}
