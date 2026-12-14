// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
//
// The tests and original Rust portions of this file are available under the
// BSD 3-Clause license in the repository's LICENSE file. The string
// algorithms are adapted from WebKit; the applicable original notices and
// license terms are retained below, and adapted portions remain subject to
// those terms.
//
// Adapted from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//     stringProtoFuncAt, stringProtoFuncCharAt, stringProtoFuncCharCodeAt,
//     stringProtoFuncCodePointAt, stringProtoFuncIndexOf,
//     stringProtoFuncLastIndexOf, stringProtoFuncSlice,
//     stringProtoFuncSubstr, stringProtoFuncSubstring,
//     stringProtoFuncTrim, stringProtoFuncTrimStart,
//     stringProtoFuncTrimEnd, stringProtoFuncStartsWith,
//     stringProtoFuncEndsWith, stringProtoFuncIncludes,
//     stringProtoFuncIsWellFormed, stringProtoFuncToWellFormed and
//     stringSplitFast
//
//   Source/JavaScriptCore/runtime/StringPrototypeInlines.h
//     TrimKind, extractTrimOffsets and stringTrim
//
//   Source/JavaScriptCore/runtime/JSCJSValue.h
//     JSValue::toIntegerOrInfinity
//
//   Source/JavaScriptCore/parser/SourceCharacters.cpp
//     whiteSpaceTable
//
//   Source/JavaScriptCore/parser/SourceCharacters.h
//     isWhiteSpace and isLineTerminator
//
//   Source/JavaScriptCore/parser/LexerUnicodePropertyTables.h (generated)
//     isNonLatin1WhiteSpace
//
//   Source/WTF/wtf/text/StringCommon.cpp
//     WTF::isWellFormedUTF16 and WTF::toWellFormedUTF16
//
//   Source/WTF/wtf/text/StringCommon.h
//     find and reverseFindInner
//
//   Source/WTF/wtf/text/StringView.cpp
//     StringView::find, StringView::reverseFind,
//     StringView::hasInfixStartingAt and StringView::hasInfixEndingAt
//
//   Source/JavaScriptCore/COPYING.LIB
//     The complete GNU Library General Public License, version 2.
//
// The notices below are reproduced from the adapted files. The LGPL-covered
// portions remain under the GNU Library General Public License, version 2;
// the BSD-2-Clause-covered portions remain under the license reproduced with
// them.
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
// Source/JavaScriptCore/runtime/JSCJSValue.h
// ---------------------------------------------------------------------------
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2001 Peter Kelly (pmk@post.com)
 *  Copyright (C) 2003-2021 Apple Inc. All rights reserved.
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
// Source/WTF/wtf/text/StringCommon.cpp
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2022 Apple Inc. All rights reserved.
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
// Source/WTF/wtf/text/StringCommon.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2015-2023 Apple Inc. All rights reserved.
 * Copyright (C) 2022 Jarred Sumner. All rights reserved.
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
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */
// ---------------------------------------------------------------------------
// Source/WTF/wtf/text/StringView.cpp
// Source/WTF/wtf/text/StringView.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2014-2019 Apple Inc. All rights reserved.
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
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */
// ---------------------------------------------------------------------------
// Source/JavaScriptCore/parser/SourceCharacters.cpp
// Source/JavaScriptCore/parser/SourceCharacters.h
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2026 Anthropic PBC.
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
// Source/JavaScriptCore/parser/LexerUnicodePropertyTables.h (generated)
// Source/JavaScriptCore/parser/generateLexerUnicodePropertyTables.py
// ---------------------------------------------------------------------------
/*
 * Copyright (C) 2026 Anthropic PBC.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 *
 * 1.  Redistributions of source code must retain the above copyright
 *     notice, this list of conditions and the following disclaimer.
 * 2.  Redistributions in binary form must reproduce the above copyright
 *     notice, this list of conditions and the following disclaimer in the
 *     documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE AND ITS CONTRIBUTORS "AS IS" AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
 * WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
 * DISCLAIMED. IN NO EVENT SHALL APPLE OR ITS CONTRIBUTORS BE LIABLE FOR ANY
 * DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
 * (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
 * LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
 * ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
 * THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

//! Pure UTF-16 implementations of selected JavaScript `String.prototype`
//! algorithms.
//!
//! The functions take `[u16]` slices rather than `str` because JavaScript
//! strings are sequences of UTF-16 code units and may contain unpaired
//! surrogates. They mirror JavaScriptCore's observable behaviour, including
//! its treatment of empty searches, unpaired surrogates and argument
//! coercion.
//!
//! Numeric arguments arrive as `f64` values that have already been converted
//! with `ToNumber`. Each function then applies the conversion the
//! specification applies to that argument: positions and slice bounds use
//! `ToIntegerOrInfinity`, and the `split` limit uses `ToUint32`. This keeps
//! `NaN`, the infinities and negative zero observable in the same places as
//! in JavaScript. Optional arguments use `Option` so that `None` can mean
//! `undefined`, which differs from `NaN` and `0` for `slice`, `substr`,
//! `substring` and `lastIndexOf`.
//!
//! Results are returned as owned `Vec<u16>` values. `char_at`, `at` and
//! `char_code_at` return `Option<u16>` instead: `None` corresponds to the
//! empty string returned by `charAt`, the `undefined` returned by `at`, and
//! the `NaN` returned by `charCodeAt`. `code_point_at` returns `None` for
//! `undefined`. `index_of` and `last_index_of` return `None` for `-1`.
//!
//! The string-building operations return [`StringError`] when an argument is
//! out of range or when the result would exceed [`MAX_STRING_LENGTH`], the
//! same `i32::MAX` code-unit bound JavaScriptCore's `JSString` uses.
//!
//! # Unicode versions
//!
//! `to_lower_case` and `to_upper_case` delegate the default full case mapping,
//! including the `Final_Sigma` context rule, to the Rust standard library's
//! Unicode tables. For the pinned Rust toolchain those tables are Unicode
//! 17.0. The live differential tests compare against a native `jsc` built
//! against ICU 78, which is also Unicode 17.0. The Unicode data files checked
//! into the pinned WebKit source are Unicode 16.0, but WebKit's
//! `u_strToUpper`/`u_strToLower` calls use the linked ICU data, not those
//! files. A reference linked against a different ICU version, or a future
//! Rust toolchain with newer Unicode tables, can therefore disagree for code
//! points whose case mappings were added or changed after Unicode 17.0.
//!
//! Only the non-regular-expression paths are implemented. Callers are
//! responsible for rejecting or dispatching regular-expression arguments
//! before calling these functions.

/// Applies `ToIntegerOrInfinity` to an already-numeric value.
///
/// Mirrors `JSValue::toIntegerOrInfinity` in `JSCJSValue.h`: `NaN` becomes
/// positive zero, other values are truncated toward zero, and negative zero
/// becomes positive zero.
fn to_integer_or_infinity(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.trunc() + 0.0
    }
}

/// Applies `ToIntegerOrInfinity`, but preserves `NaN`.
///
/// `String.prototype.lastIndexOf` uses `ToIntegerPreserveNaN`: an undefined
/// or `NaN` position is treated as `+∞` by its caller.
fn to_integer_preserve_nan(value: f64) -> f64 {
    if value.is_nan() {
        f64::NAN
    } else {
        value.trunc() + 0.0
    }
}

use crate::numeric::to_uint32;
use std::fmt;

/// Clamps a `ToIntegerOrInfinity` result to `0..=length`.
fn clamp_to_length(value: f64, length: usize) -> usize {
    if value <= 0.0 {
        0
    } else if value >= length as f64 {
        length
    } else {
        value as usize
    }
}

/// Finds `needle` in `haystack` at or after `start`, allowing an empty match.
///
/// Specializes single-unit searches, uses first/last-unit filtering on short
/// needles, and applies a 256-entry low-byte Horspool skip table on longer
/// needles across Latin-1 and UTF-16 mixed strings with zero heap allocation.
pub(crate) fn find_from(haystack: &[u16], needle: &[u16], start: usize) -> Option<usize> {
    let n = needle.len();
    if n == 0 {
        return (start <= haystack.len()).then_some(start);
    }
    if start > haystack.len() || haystack.len() - start < n {
        return None;
    }

    let first = needle[0];
    if n == 1 {
        return haystack[start..]
            .iter()
            .position(|&unit| unit == first)
            .map(|offset| start + offset);
    }

    let last = n - 1;
    let last_unit = needle[last];
    let middle = &needle[1..last];
    let last_start = haystack.len() - n;

    if n >= 8 && n <= u16::MAX as usize && last_start - start >= 64 {
        let mut skip = [n as u16; 256];
        for (i, &unit) in needle[..last].iter().enumerate() {
            // Multiple UTF-16 code units sharing a low byte keep the minimum
            // conservative shift, so valid alignments are never skipped.
            skip[(unit & 0xFF) as usize] = (last - i) as u16;
        }
        let mut pos = start;
        while pos <= last_start {
            let tail = haystack[pos + last];
            if tail == last_unit
                && haystack[pos] == first
                && haystack[pos + 1..pos + last] == *middle
            {
                return Some(pos);
            }
            pos += usize::from(skip[(tail & 0xFF) as usize]);
        }
        return None;
    }

    let mut pos = start;
    while pos <= last_start {
        let delta = haystack[pos..=last_start]
            .iter()
            .position(|&unit| unit == first)?;
        let hit = pos + delta;
        if haystack[hit + last] == last_unit && haystack[hit + 1..hit + last] == *middle {
            return Some(hit);
        }
        pos = hit + 1;
    }
    None
}

/// Finds the last occurrence of `needle` whose start is at most `max_start`.
pub(crate) fn rfind_from(haystack: &[u16], needle: &[u16], max_start: usize) -> Option<usize> {
    let n = needle.len();
    if n == 0 {
        return Some(max_start.min(haystack.len()));
    }
    if n > haystack.len() {
        return None;
    }

    let highest = max_start.min(haystack.len() - n);
    let first = needle[0];
    if n == 1 {
        return haystack[..=highest].iter().rposition(|&unit| unit == first);
    }

    let last = n - 1;
    let last_unit = needle[last];
    let middle = &needle[1..last];

    if n >= 8 && n <= u16::MAX as usize && highest >= 64 {
        let mut skip = [n as u16; 256];
        for i in (1..n).rev() {
            skip[(needle[i] & 0xFF) as usize] = i as u16;
        }
        let mut pos = highest;
        loop {
            let head = haystack[pos];
            if head == first
                && haystack[pos + last] == last_unit
                && haystack[pos + 1..pos + last] == *middle
            {
                return Some(pos);
            }
            let step = usize::from(skip[(head & 0xFF) as usize]);
            if pos < step {
                return None;
            }
            pos -= step;
        }
    }

    let mut limit = highest;
    loop {
        let hit = haystack[..=limit].iter().rposition(|&unit| unit == first)?;
        if haystack[hit + last] == last_unit && haystack[hit + 1..hit + last] == *middle {
            return Some(hit);
        }
        if hit == 0 {
            return None;
        }
        limit = hit - 1;
    }
}

/// `String.prototype.charAt`: the code unit at `index`, or `None` for the
/// empty string JavaScript returns when the index is out of range.
pub fn char_at(string: &[u16], index: f64) -> Option<u16> {
    let index = to_integer_or_infinity(index);
    if index >= 0.0 && index < string.len() as f64 {
        Some(string[index as usize])
    } else {
        None
    }
}

/// `String.prototype.at`: the code unit at `index`, where a negative index
/// counts from the end, or `None` for `undefined` when out of range.
pub fn at(string: &[u16], index: f64) -> Option<u16> {
    let index = to_integer_or_infinity(index);
    let position = if index < 0.0 {
        string.len() as f64 + index
    } else {
        index
    };
    if position >= 0.0 && position < string.len() as f64 {
        Some(string[position as usize])
    } else {
        None
    }
}

/// `String.prototype.charCodeAt`: the code unit at `index`, or `None` for
/// `NaN` when the index is out of range.
pub fn char_code_at(string: &[u16], index: f64) -> Option<u16> {
    char_at(string, index)
}

/// `String.prototype.codePointAt`: the Unicode code point starting at
/// `index`, combining a valid surrogate pair, or `None` for `undefined`.
pub fn code_point_at(string: &[u16], index: f64) -> Option<u32> {
    let index = to_integer_or_infinity(index);
    if index < 0.0 || index >= string.len() as f64 {
        return None;
    }

    let position = index as usize;
    let unit = string[position];
    if (0xD800..=0xDBFF).contains(&unit)
        && let Some(&trail) = string.get(position + 1)
        && (0xDC00..=0xDFFF).contains(&trail)
    {
        return Some(0x10000 + ((u32::from(unit) - 0xD800) << 10) + (u32::from(trail) - 0xDC00));
    }
    Some(u32::from(unit))
}

/// Computes the clamped UTF-16 code-unit range for `String.prototype.slice`.
pub fn slice_range(length: usize, start: f64, end: Option<f64>) -> (usize, usize) {
    let length = length as f64;
    let start = to_integer_or_infinity(start);
    let end = end.map_or(length, to_integer_or_infinity);

    let mut from = if start < 0.0 { length + start } else { start };
    let mut to = if end < 0.0 { length + end } else { end };

    if to > from && to > 0.0 && from < length {
        if from < 0.0 {
            from = 0.0;
        }
        if to > length {
            to = length;
        }
        (from as usize, to as usize)
    } else {
        (0, 0)
    }
}

/// `String.prototype.slice`: the code units from `start` up to `end`.
///
/// Negative bounds count from the end. `None` for `end` means `undefined`,
/// which selects the end of the string; `Some(NaN)` instead means zero.
pub fn slice(string: &[u16], start: f64, end: Option<f64>) -> Vec<u16> {
    let (from, to) = slice_range(string.len(), start, end);
    string[from..to].to_vec()
}

/// The Annex B `String.prototype` methods that wrap the receiver in an HTML
/// element, as `createHTML` in the pinned `StringPrototype.cpp` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HtmlMethod {
    Anchor,
    Big,
    Blink,
    Bold,
    Fixed,
    Fontcolor,
    Fontsize,
    Italics,
    Link,
    Small,
    Strike,
    Sub,
    Sup,
}

impl HtmlMethod {
    /// Every method, in the order of the engine's property table.
    pub const ALL: [Self; 13] = [
        Self::Anchor,
        Self::Big,
        Self::Bold,
        Self::Blink,
        Self::Fixed,
        Self::Fontcolor,
        Self::Fontsize,
        Self::Italics,
        Self::Link,
        Self::Small,
        Self::Strike,
        Self::Sub,
        Self::Sup,
    ];

    /// The property and function name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Anchor => "anchor",
            Self::Big => "big",
            Self::Blink => "blink",
            Self::Bold => "bold",
            Self::Fixed => "fixed",
            Self::Fontcolor => "fontcolor",
            Self::Fontsize => "fontsize",
            Self::Italics => "italics",
            Self::Link => "link",
            Self::Small => "small",
            Self::Strike => "strike",
            Self::Sub => "sub",
            Self::Sup => "sup",
        }
    }

    /// The element's tag name, which is not always the method's name.
    const fn tag(self) -> &'static str {
        match self {
            Self::Anchor | Self::Link => "a",
            Self::Bold => "b",
            Self::Fixed => "tt",
            Self::Fontcolor | Self::Fontsize => "font",
            Self::Italics => "i",
            Self::Big => "big",
            Self::Blink => "blink",
            Self::Small => "small",
            Self::Strike => "strike",
            Self::Sub => "sub",
            Self::Sup => "sup",
        }
    }

    /// The attribute the method's one argument sets, if it takes one.
    pub const fn attribute(self) -> Option<&'static str> {
        match self {
            Self::Anchor => Some("name"),
            Self::Fontcolor => Some("color"),
            Self::Fontsize => Some("size"),
            Self::Link => Some("href"),
            _ => None,
        }
    }
}

/// `<tag attribute="value">string</tag>`. Only `"` is escaped, and only in the
/// value. `None` when the result would pass `limit` code units, which is known
/// before anything is allocated.
pub fn create_html(
    method: HtmlMethod,
    string: &[u16],
    value: &[u16],
    limit: usize,
) -> Option<Vec<u16>> {
    const QUOTE: u16 = b'"' as u16;
    let tag = method.tag();
    let attribute = method.attribute();
    // `<`, `>`, `</`, `>` and the tag twice.
    let mut length = string.len().checked_add(2 * tag.len() + 5)?;
    if let Some(name) = attribute {
        // A space, the name, `="`, the value and `"`; `&quot;` is five longer.
        let quotes = value.iter().filter(|&&unit| unit == QUOTE).count();
        length = length
            .checked_add(name.len() + 4)?
            .checked_add(value.len())?
            .checked_add(quotes.checked_mul(5)?)?;
    }
    if length > limit {
        return None;
    }
    let mut out = Vec::with_capacity(length);
    out.push(u16::from(b'<'));
    out.extend(tag.encode_utf16());
    if let Some(name) = attribute {
        out.push(u16::from(b' '));
        out.extend(name.encode_utf16());
        out.extend("=\"".encode_utf16());
        for &unit in value {
            if unit == QUOTE {
                out.extend("&quot;".encode_utf16());
            } else {
                out.push(unit);
            }
        }
        out.push(QUOTE);
    }
    out.push(u16::from(b'>'));
    out.extend_from_slice(string);
    out.extend("</".encode_utf16());
    out.extend(tag.encode_utf16());
    out.push(u16::from(b'>'));
    Some(out)
}

/// Computes the clamped UTF-16 code-unit range for `String.prototype.substr`.
pub fn substr_range(string_length: usize, start: f64, length: Option<f64>) -> (usize, usize) {
    let string_length = string_length as f64;
    let mut start = to_integer_or_infinity(start);
    let mut length = length.map_or(string_length, to_integer_or_infinity);

    if start >= string_length || length <= 0.0 {
        return (0, 0);
    }
    if start < 0.0 {
        start += string_length;
        if start < 0.0 {
            start = 0.0;
        }
    }
    if start + length > string_length {
        length = string_length - start;
    }

    let start = start as usize;
    let length = length as usize;
    (start, start + length)
}

/// `String.prototype.substr`: `length` code units starting at `start`.
///
/// A negative start counts from the end. `None` for `length` means
/// `undefined`, which selects the rest of the string; `Some(NaN)` is zero.
pub fn substr(string: &[u16], start: f64, length: Option<f64>) -> Vec<u16> {
    let (from, to) = substr_range(string.len(), start, length);
    string[from..to].to_vec()
}

/// Computes the clamped UTF-16 code-unit range for `String.prototype.substring`.
pub fn substring_range(length: usize, start: f64, end: Option<f64>) -> (usize, usize) {
    let start = clamp_to_length(to_integer_or_infinity(start), length);
    let end = end.map_or(length, |value| {
        clamp_to_length(to_integer_or_infinity(value), length)
    });

    if start <= end {
        (start, end)
    } else {
        (end, start)
    }
}

/// `String.prototype.substring`: the code units between `start` and `end`.
///
/// Bounds are clamped to `0..=length`; a negative or `NaN` bound becomes
/// zero, and the two bounds are swapped when `start` is greater than `end`.
/// `None` for `end` means `undefined`, which selects the end of the string.
pub fn substring(string: &[u16], start: f64, end: Option<f64>) -> Vec<u16> {
    let (from, to) = substring_range(string.len(), start, end);
    string[from..to].to_vec()
}

/// `String.prototype.indexOf`: the first index of `search` at or after
/// `position`, or `None` for `-1`.
///
/// `None` for `position` means `undefined`, which is zero. An empty search
/// matches at the clamped position.
pub fn index_of(string: &[u16], search: &[u16], position: Option<f64>) -> Option<usize> {
    let start = clamp_to_length(position.map_or(0.0, to_integer_or_infinity), string.len());
    if string.len() - start < search.len() {
        return None;
    }
    find_from(string, search, start)
}

/// `String.prototype.lastIndexOf`: the last index of `search` whose start is
/// at or before `position`, or `None` for `-1`.
///
/// `None` for `position` means `undefined`, which behaves like `+∞`. An
/// empty search matches at the clamped position.
pub fn last_index_of(string: &[u16], search: &[u16], position: Option<f64>) -> Option<usize> {
    let position = position.map_or(f64::NAN, to_integer_preserve_nan);
    if string.len() < search.len() {
        return None;
    }

    let max_start = string.len() - search.len();
    let start = if position < 0.0 {
        0
    } else if position.is_nan() || position > max_start as f64 {
        // A NaN or positive-infinite position searches from the end.
        max_start
    } else {
        position as usize
    };

    rfind_from(string, search, start)
}

/// `String.prototype.includes`: whether `search` occurs at or after
/// `position`.
///
/// `None` for `position` means `undefined`, which is zero.
pub fn includes(string: &[u16], search: &[u16], position: Option<f64>) -> bool {
    let start = clamp_to_length(position.map_or(0.0, to_integer_or_infinity), string.len());
    if string.len() - start < search.len() {
        return false;
    }
    find_from(string, search, start).is_some()
}

/// `String.prototype.startsWith`: whether the string begins with `search`
/// at `position`.
///
/// `None` for `position` means `undefined`, which is zero.
pub fn starts_with(string: &[u16], search: &[u16], position: Option<f64>) -> bool {
    let start = clamp_to_length(position.map_or(0.0, to_integer_or_infinity), string.len());
    if string.len() - start < search.len() {
        return false;
    }
    &string[start..start + search.len()] == search
}

/// `String.prototype.endsWith`: whether the string ends with `search` at
/// `end_position`.
///
/// `None` for `end_position` means `undefined`, which selects the string's
/// length.
pub fn ends_with(string: &[u16], search: &[u16], end_position: Option<f64>) -> bool {
    let end = end_position.map_or(string.len(), |value| {
        clamp_to_length(to_integer_or_infinity(value), string.len())
    });
    if end < search.len() {
        return false;
    }
    &string[end - search.len()..end] == search
}

/// Returns whether `unit` is ECMAScript `WhiteSpace` or a `LineTerminator`.
///
/// This reproduces `isStrWhiteSpace` (`ParseInt.h`) built from
/// `SourceCharacters.h`. It includes U+FEFF and the non-Latin-1 Unicode
/// space separators, but not U+0085 (NEXT LINE) or U+180E.
pub(crate) const fn is_ecmascript_whitespace(unit: u16) -> bool {
    matches!(
        unit,
        0x0009 | 0x000A | 0x000B | 0x000C | 0x000D | 0x0020 | 0x00A0 | 0x1680 | 0x2000
            ..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000 | 0xFEFF
    )
}

fn trim_with(string: &[u16], trim_start: bool, trim_end: bool) -> Vec<u16> {
    let mut left = 0;
    let mut right = string.len();

    if trim_start {
        while left < right && is_ecmascript_whitespace(string[left]) {
            left += 1;
        }
    }
    if trim_end {
        while right > left && is_ecmascript_whitespace(string[right - 1]) {
            right -= 1;
        }
    }

    string[left..right].to_vec()
}

/// `String.prototype.trim`: removes leading and trailing ECMAScript
/// whitespace and line terminators.
pub fn trim(string: &[u16]) -> Vec<u16> {
    trim_with(string, true, true)
}

/// `String.prototype.trimStart`: removes leading ECMAScript whitespace and
/// line terminators.
pub fn trim_start(string: &[u16]) -> Vec<u16> {
    trim_with(string, true, false)
}

/// `String.prototype.trimEnd`: removes trailing ECMAScript whitespace and
/// line terminators.
pub fn trim_end(string: &[u16]) -> Vec<u16> {
    trim_with(string, false, true)
}

fn split_parts(string: &[u16], separator_length: usize, ends: &[usize]) -> Vec<Vec<u16>> {
    let mut parts = Vec::with_capacity(ends.len());
    let mut start = 0;
    for &end in ends {
        parts.push(string[start..end].to_vec());
        start = end + separator_length;
    }
    parts
}

/// `String.prototype.split` with a string separator.
///
/// The separator is already converted to a string; the regular-expression
/// dispatch and the `undefined`-separator case are intentionally not part of
/// this function. `None` for `limit` means `undefined` (`u32::MAX`); other
/// limits are converted with `ToUint32`. Splitting on an empty separator
/// yields single UTF-16 code units, not code points.
pub fn split(string: &[u16], separator: &[u16], limit: Option<f64>) -> Vec<Vec<u16>> {
    let limit = limit.map_or(u32::MAX, to_uint32);
    if limit == 0 {
        return Vec::new();
    }

    if string.is_empty() {
        return if separator.is_empty() {
            Vec::new()
        } else {
            vec![Vec::new()]
        };
    }

    if separator.is_empty() {
        let count = string.len().min(limit as usize);
        return string[..count].iter().map(|&unit| vec![unit]).collect();
    }

    let limit = limit as usize;
    let mut ends = Vec::new();
    let mut position = 0;
    while let Some(found) = find_from(string, separator, position) {
        ends.push(found);
        if ends.len() == limit {
            return split_parts(string, separator.len(), &ends);
        }
        position = found + separator.len();
    }

    ends.push(string.len());
    split_parts(string, separator.len(), &ends)
}

/// `String.prototype.isWellFormed`: whether the string contains no unpaired
/// surrogates.
pub fn is_well_formed(string: &[u16]) -> bool {
    let mut index = 0;
    while index < string.len() {
        let unit = string[index];
        if (0xD800..=0xDBFF).contains(&unit) {
            match string.get(index + 1) {
                Some(&trail) if (0xDC00..=0xDFFF).contains(&trail) => index += 2,
                _ => return false,
            }
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            return false;
        } else {
            index += 1;
        }
    }
    true
}

/// `String.prototype.toWellFormed`: replaces every unpaired surrogate with
/// U+FFFD REPLACEMENT CHARACTER.
pub fn to_well_formed(string: &[u16]) -> Vec<u16> {
    let mut result = Vec::with_capacity(string.len());
    let mut index = 0;
    while index < string.len() {
        let unit = string[index];
        if (0xD800..=0xDBFF).contains(&unit) {
            match string.get(index + 1) {
                Some(&trail) if (0xDC00..=0xDFFF).contains(&trail) => {
                    result.push(unit);
                    result.push(trail);
                    index += 2;
                }
                _ => {
                    result.push(0xFFFD);
                    index += 1;
                }
            }
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            result.push(0xFFFD);
            index += 1;
        } else {
            result.push(unit);
            index += 1;
        }
    }
    result
}

/// The maximum number of UTF-16 code units in a JavaScript string.
///
/// This mirrors `JSString::MaxLength` and `String::MaxLength` in
/// JavaScriptCore, both of which are `std::numeric_limits<int32_t>::max()`.
pub const MAX_STRING_LENGTH: usize = i32::MAX as usize;

/// The largest integer that `ToLength` can produce.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// A failure from a string-building operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StringError {
    /// An argument is outside the range the ECMAScript method accepts.
    RangeError,
    /// The result would exceed [`MAX_STRING_LENGTH`] code units.
    OutputTooLarge,
    /// The backing storage for the result could not be reserved.
    AllocationFailed,
}

impl fmt::Display for StringError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::RangeError => "string argument is outside the allowed range",
            Self::OutputTooLarge => "string result exceeds the maximum length",
            Self::AllocationFailed => "string result storage could not be allocated",
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for StringError {}

fn push_units(result: &mut Vec<u16>, units: &[u16]) -> Result<(), StringError> {
    let length = result
        .len()
        .checked_add(units.len())
        .ok_or(StringError::OutputTooLarge)?;
    if length > MAX_STRING_LENGTH {
        return Err(StringError::OutputTooLarge);
    }
    result
        .try_reserve(units.len())
        .map_err(|_| StringError::AllocationFailed)?;
    result.extend_from_slice(units);
    Ok(())
}

fn push_unit(result: &mut Vec<u16>, unit: u16) -> Result<(), StringError> {
    push_units(result, &[unit])
}

/// Applies `ToLength` to an already-numeric value.
fn to_length(value: f64) -> f64 {
    let integer = to_integer_or_infinity(value);
    if integer <= 0.0 {
        0.0
    } else {
        integer.min(MAX_SAFE_INTEGER)
    }
}

/// `String.prototype.repeat`: repeats the string `count` times.
///
/// `count` is converted with `ToIntegerOrInfinity`. A negative or infinite
/// count is a [`StringError::RangeError`], and a result longer than
/// [`MAX_STRING_LENGTH`] is [`StringError::OutputTooLarge`]. An empty string
/// is returned unchanged even for a huge finite count, matching
/// JavaScriptCore's early return.
pub fn repeat(string: &[u16], count: f64) -> Result<Vec<u16>, StringError> {
    let count = to_integer_or_infinity(count);
    if count < 0.0 || !count.is_finite() {
        return Err(StringError::RangeError);
    }
    if string.is_empty() {
        return Ok(Vec::new());
    }
    if count > MAX_STRING_LENGTH as f64 {
        return Err(StringError::OutputTooLarge);
    }

    let count = count as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let length = string
        .len()
        .checked_mul(count)
        .ok_or(StringError::OutputTooLarge)?;
    if length > MAX_STRING_LENGTH {
        return Err(StringError::OutputTooLarge);
    }

    let mut result = Vec::new();
    result
        .try_reserve(length)
        .map_err(|_| StringError::AllocationFailed)?;
    result.extend_from_slice(string);
    while result.len() < length {
        let copy_length = result.len().min(length - result.len());
        result.extend_from_within(..copy_length);
    }
    Ok(result)
}

fn append_padding(result: &mut Vec<u16>, fill: &[u16], length: usize) -> Result<(), StringError> {
    if length == 0 {
        return Ok(());
    }

    let start = result.len();
    let first = fill.len().min(length);
    push_units(result, &fill[..first])?;
    while result.len() - start < length {
        let copied = result.len() - start;
        let copy_length = copied.min(length - copied);
        result.extend_from_within(start..start + copy_length);
    }
    Ok(())
}

fn pad_with(
    string: &[u16],
    max_length: f64,
    fill: Option<&[u16]>,
    at_start: bool,
) -> Result<Vec<u16>, StringError> {
    let max_length = to_length(max_length);
    if max_length <= string.len() as f64 {
        return Ok(string.to_vec());
    }

    let fill = fill.unwrap_or(&[0x0020]);
    if fill.is_empty() {
        return Ok(string.to_vec());
    }

    if max_length > MAX_STRING_LENGTH as f64 {
        return Err(StringError::OutputTooLarge);
    }
    let max_length = max_length as usize;
    let fill_length = max_length - string.len();

    let mut result = Vec::new();
    result
        .try_reserve(max_length)
        .map_err(|_| StringError::AllocationFailed)?;
    if at_start {
        append_padding(&mut result, fill, fill_length)?;
        push_units(&mut result, string)?;
    } else {
        push_units(&mut result, string)?;
        append_padding(&mut result, fill, fill_length)?;
    }
    Ok(result)
}

/// `String.prototype.padStart`: pads the start with `fill` until the result
/// has `max_length` code units.
///
/// `max_length` is converted with `ToLength`. `None` for `fill` means
/// `undefined`, which pads with U+0020 SPACE. A result longer than
/// [`MAX_STRING_LENGTH`] is [`StringError::OutputTooLarge`]. Padding copies
/// UTF-16 code units, so a surrogate pair in `fill` can be split.
pub fn pad_start(
    string: &[u16],
    max_length: f64,
    fill: Option<&[u16]>,
) -> Result<Vec<u16>, StringError> {
    pad_with(string, max_length, fill, true)
}

/// `String.prototype.padEnd`: pads the end with `fill` until the result has
/// `max_length` code units.
///
/// `max_length` is converted with `ToLength`. `None` for `fill` means
/// `undefined`, which pads with U+0020 SPACE. A result longer than
/// [`MAX_STRING_LENGTH`] is [`StringError::OutputTooLarge`]. Padding copies
/// UTF-16 code units, so a surrogate pair in `fill` can be split.
pub fn pad_end(
    string: &[u16],
    max_length: f64,
    fill: Option<&[u16]>,
) -> Result<Vec<u16>, StringError> {
    pad_with(string, max_length, fill, false)
}

/// Converts a string to lower case without a locale.
///
/// The conversion follows the Unicode default case mapping, including the
/// `Final_Sigma` context rule for U+03A3 GREEK CAPITAL LETTER SIGMA. It uses
/// the Rust standard library's Unicode tables (Unicode 17.0 for the pinned
/// toolchain). The pinned native reference uses its linked ICU data, which is
/// Unicode 17.0 as well; see the module documentation for the version caveat.
///
/// Unpaired surrogates are copied unchanged. The input is processed in runs of
/// well-formed code points because a lone surrogate is not case-ignorable, so
/// it breaks the `Final_Sigma` context exactly as it does in the reference.
pub fn to_lower_case(string: &[u16]) -> Result<Vec<u16>, StringError> {
    map_case(string, false)
}

/// Converts a string to upper case without a locale.
///
/// The conversion follows the Unicode default full case mapping, so some code
/// points expand (for example U+00DF LATIN SMALL LETTER SHARP S becomes `SS`).
/// It uses the Rust standard library's Unicode tables (Unicode 17.0 for the
/// pinned toolchain); see the module documentation for the version caveat.
///
/// Unpaired surrogates are copied unchanged.
pub fn to_upper_case(string: &[u16]) -> Result<Vec<u16>, StringError> {
    map_case(string, true)
}

fn map_case(string: &[u16], upper: bool) -> Result<Vec<u16>, StringError> {
    let mut result = Vec::new();
    result
        .try_reserve(string.len())
        .map_err(|_| StringError::AllocationFailed)?;

    let mut run = String::new();
    let mut index = 0;
    while index < string.len() {
        let unit = string[index];
        if let Some(character) = decode_code_point(string, index) {
            let width = character.len_utf16();
            run.push(character);
            index += width;
        } else {
            append_case_mapped(&mut result, &run, upper)?;
            run.clear();
            push_unit(&mut result, unit)?;
            index += 1;
        }
    }
    append_case_mapped(&mut result, &run, upper)?;
    Ok(result)
}

/// Decodes a well-formed code point at `index`, or `None` for an unpaired
/// surrogate.
fn decode_code_point(string: &[u16], index: usize) -> Option<char> {
    let unit = string[index];
    if (0xD800..=0xDBFF).contains(&unit) {
        let trail = *string.get(index + 1)?;
        if (0xDC00..=0xDFFF).contains(&trail) {
            let scalar =
                0x1_0000 + ((u32::from(unit) - 0xD800) << 10) + (u32::from(trail) - 0xDC00);
            return char::from_u32(scalar);
        }
        return None;
    }
    if (0xDC00..=0xDFFF).contains(&unit) {
        return None;
    }
    char::from_u32(u32::from(unit))
}

fn append_case_mapped(result: &mut Vec<u16>, run: &str, upper: bool) -> Result<(), StringError> {
    if run.is_empty() {
        return Ok(());
    }
    let mapped = if upper {
        run.to_uppercase()
    } else {
        run.to_lowercase()
    };
    let units: Vec<u16> = mapped.encode_utf16().collect();
    push_units(result, &units)
}

/// `String.fromCharCode`: builds a string from UTF-16 code units.
///
/// Each value is converted with `ToUint16`, which is the low 16 bits of
/// JavaScriptCore's `ToUint32` conversion. `NaN` and the infinities become
/// zero, and fractional values truncate toward zero.
pub fn from_char_code(values: &[f64]) -> Result<Vec<u16>, StringError> {
    let mut result = Vec::new();
    result
        .try_reserve(values.len())
        .map_err(|_| StringError::AllocationFailed)?;
    for &value in values {
        push_unit(&mut result, to_uint32(value) as u16)?;
    }
    Ok(result)
}

/// `String.fromCodePoint`: builds a string from Unicode code points.
///
/// Each value must be an integer in `0..=0x10FFFF`; otherwise the result is
/// [`StringError::RangeError`]. Code points above U+FFFF become surrogate
/// pairs, and surrogate code points themselves become lone surrogates. The
/// result is bounded by [`MAX_STRING_LENGTH`].
pub fn from_code_point(code_points: &[f64]) -> Result<Vec<u16>, StringError> {
    let mut result = Vec::new();
    result
        .try_reserve(code_points.len())
        .map_err(|_| StringError::AllocationFailed)?;
    for &value in code_points {
        if !value.is_finite() || value.fract() != 0.0 || !(0.0..=0x10_FFFF as f64).contains(&value)
        {
            return Err(StringError::RangeError);
        }
        let code_point = value as u32;
        if code_point <= 0xFFFF {
            push_unit(&mut result, code_point as u16)?;
        } else {
            let scalar = code_point - 0x1_0000;
            push_units(
                &mut result,
                &[
                    0xD800 + (scalar >> 10) as u16,
                    0xDC00 + (scalar & 0x3FF) as u16,
                ],
            )?;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_STRING_LENGTH, StringError, at, char_at, char_code_at, code_point_at, ends_with,
        from_char_code, from_code_point, includes, index_of, is_well_formed, last_index_of,
        pad_end, pad_start, repeat, slice, split, starts_with, substr, substring,
        to_integer_or_infinity, to_integer_preserve_nan, to_lower_case, to_uint32, to_upper_case,
        to_well_formed, trim, trim_end, trim_start,
    };

    use std::fmt::Write as _;
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    /// Encodes a UTF-16 string as a JavaScript literal without relying on the
    /// source file's encoding, so lone surrogates survive.
    fn js_string(value: &[u16]) -> String {
        let mut literal = String::from("\"");
        for &unit in value {
            literal.push_str(&format!("\\u{unit:04x}"));
        }
        literal.push('"');
        literal
    }

    fn js_number(value: f64) -> String {
        if value.is_nan() {
            "NaN".to_owned()
        } else if value == f64::INFINITY {
            "Infinity".to_owned()
        } else if value == f64::NEG_INFINITY {
            "-Infinity".to_owned()
        } else if value == 0.0 {
            if value.is_sign_negative() {
                "-0".to_owned()
            } else {
                "0".to_owned()
            }
        } else {
            format!("{value:?}")
        }
    }

    fn js_position(value: Option<f64>) -> String {
        value.map_or_else(|| "undefined".to_owned(), js_number)
    }

    fn hex(value: &[u16]) -> String {
        if value.is_empty() {
            "-".to_owned()
        } else {
            value
                .iter()
                .map(|unit| format!("{unit:04x}"))
                .collect::<String>()
        }
    }

    /// A result shape produced by one of the ported operations.
    enum Expected {
        Undefined,
        Boolean(bool),
        Number(f64),
        String(Vec<u16>),
        Strings(Vec<Vec<u16>>),
    }

    impl Expected {
        fn encode(&self) -> String {
            match self {
                Self::Undefined => "u".to_owned(),
                Self::Boolean(value) => format!("b:{value}"),
                Self::Number(value) => format!("n:{}", encode_number(*value)),
                Self::String(value) => format!("s:{}", hex(value)),
                Self::Strings(values) => {
                    let encoded = values
                        .iter()
                        .map(|value| format!("s:{}", hex(value)))
                        .collect::<Vec<_>>()
                        .join(",");
                    format!("a:{encoded}")
                }
            }
        }
    }

    fn encode_number(value: f64) -> String {
        if value.is_nan() {
            "NaN".to_owned()
        } else if value == f64::INFINITY {
            "Infinity".to_owned()
        } else if value == f64::NEG_INFINITY {
            "-Infinity".to_owned()
        } else if value == 0.0 {
            "0".to_owned()
        } else {
            format!("{value}")
        }
    }

    /// Accumulates checks whose expected values came from the Rust port, then
    /// runs them against the native shell in one process. The JavaScript
    /// encoder mirrors `Expected::encode`, so a mismatch is reported both by
    /// label and by the two encodings.
    struct Differential {
        script: String,
        checks: usize,
    }

    impl Differential {
        fn new() -> Self {
            Self {
                script: String::from(
                    r#""use strict";
let failures = 0;
function encodeString(value) {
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
function encode(value) {
    if (typeof value === "string")
        return "s:" + encodeString(value);
    if (typeof value === "number")
        return "n:" + String(value);
    if (typeof value === "boolean")
        return "b:" + value;
    if (value === undefined)
        return "u";
    if (Array.isArray(value))
        return "a:" + value.map(item => "s:" + encodeString(item)).join(",");
    throw new Error("unsupported result");
}
function check(label, actual, expected) {
    const got = encode(actual);
    if (got !== expected) {
        failures++;
        print("FAIL " + label + " got=" + got + " expected=" + expected);
    }
}
"#,
                ),
                checks: 0,
            }
        }

        fn check(&mut self, label: &str, actual: String, expected: &Expected) {
            self.checks += 1;
            let label = js_string(&label.encode_utf16().collect::<Vec<_>>());
            let expected = js_string(&expected.encode().encode_utf16().collect::<Vec<_>>());
            self.script
                .push_str(&format!("check({label}, {actual}, {expected});\n"));
        }

        fn run(mut self, name: &str) {
            let jsc =
                std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to a native jsc binary");
            assert!(self.checks > 0, "differential test {name} had no cases");
            self.script.push_str(
                "\nif (failures)\n    throw new Error(failures + \" differential mismatches\");\n",
            );
            let path = std::env::temp_dir()
                .join(format!("jsc-rs-strings-{}-{name}.js", std::process::id()));
            {
                use std::io::Write;
                let mut file = std::fs::File::create_new(&path).expect("create jsc script");
                file.write_all(self.script.as_bytes())
                    .expect("write jsc script");
            }
            let output = Command::new(&jsc)
                .arg(&path)
                .output()
                .expect("run native jsc");
            let _ = std::fs::remove_file(&path);

            assert!(
                output.status.success(),
                "jsc differential test {name} failed with {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
        }
    }

    /// Strings that exercise empty input, ASCII, every ECMAScript space, NUL,
    /// surrogate pairs and each kind of unpaired surrogate.
    fn sample_strings() -> Vec<Vec<u16>> {
        let mut strings = vec![
            Vec::new(),
            utf16("a"),
            utf16("abc"),
            utf16("aaa"),
            utf16("hello world"),
            utf16("  a b  "),
            utf16("\ta\r\n"),
            utf16("\u{00A0}\u{1680}\u{2000}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}"),
            utf16("\u{0085}\u{180E}"),
            vec![0x0000],
            utf16("a\u{0000}b"),
            vec![0xD83D, 0xDE00],
            vec![0xD800],
            vec![0xDC00],
            vec![0xD800, 0x0061],
            vec![0x0061, 0xDC00],
            vec![0xDBFF, 0xDFFF],
            vec![0xD800, 0xD800, 0xDC00],
            vec![0xDC00, 0xD800],
            utf16("abababa"),
            utf16(",a,,b,"),
            utf16("😀a😀"),
            vec![0xFFFF, 0xFFFE, 0xFEFF],
        ];

        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };

        for _ in 0..24 {
            let length = (next() % 17) as usize;
            let mut string = Vec::with_capacity(length);
            for _ in 0..length {
                let unit = match next() % 6 {
                    0 => (0xD800 + next() % 0x400) as u16,
                    1 => (0xDC00 + next() % 0x400) as u16,
                    2 => (next() % 0x80) as u16,
                    3 => (next() % 0x800) as u16,
                    _ => next() as u16,
                };
                string.push(unit);
            }
            strings.push(string);
        }

        strings
    }

    fn numeric_edges() -> Vec<f64> {
        vec![
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.0,
            0.0,
            0.5,
            -0.5,
            1.0,
            1.5,
            1.9,
            -1.0,
            -1.5,
            -1.9,
            2.0,
            3.0,
            5.0,
            24.0,
            100.0,
            4_294_967_295.0,
            4_294_967_296.0,
            4_294_967_297.0,
            -4_294_967_295.0,
            2_147_483_647.0,
            2_147_483_648.0,
            -2_147_483_648.0,
            1e20,
            -1e20,
        ]
    }

    fn search_terms() -> Vec<Vec<u16>> {
        vec![
            Vec::new(),
            utf16("a"),
            utf16("b"),
            utf16("ab"),
            utf16("aba"),
            utf16(","),
            utf16("abc"),
            utf16("aa"),
            vec![0xD83D, 0xDE00],
            vec![0xD800],
            vec![0xDC00],
            vec![0xD800, 0x0061],
            utf16("\u{00A0}"),
        ]
    }

    fn search_positions() -> Vec<Option<f64>> {
        vec![
            None,
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(f64::NEG_INFINITY),
            Some(-0.0),
            Some(0.0),
            Some(1.0),
            Some(2.0),
            Some(1.5),
            Some(-1.0),
            Some(-100.0),
            Some(100.0),
            Some(4_294_967_297.0),
        ]
    }

    fn split_limits() -> Vec<Option<f64>> {
        vec![
            None,
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(f64::NEG_INFINITY),
            Some(-0.0),
            Some(0.0),
            Some(1.0),
            Some(2.0),
            Some(3.0),
            Some(100.0),
            Some(4_294_967_295.0),
            Some(4_294_967_296.0),
            Some(4_294_967_297.0),
            Some(-1.0),
            Some(1e20),
            Some(-1e20),
        ]
    }

    #[test]
    fn numeric_coercion_matches_javascript() {
        assert_eq!(
            to_integer_or_infinity(f64::NAN).to_bits(),
            0.0_f64.to_bits()
        );
        assert_eq!(to_integer_or_infinity(-0.0).to_bits(), 0.0_f64.to_bits());
        assert_eq!(to_integer_or_infinity(-1.9), -1.0);
        assert_eq!(to_integer_or_infinity(1.9), 1.0);
        assert_eq!(to_integer_or_infinity(0.5), 0.0);
        assert_eq!(to_integer_or_infinity(f64::INFINITY), f64::INFINITY);
        assert_eq!(to_integer_or_infinity(f64::NEG_INFINITY), f64::NEG_INFINITY);
        assert!(to_integer_preserve_nan(f64::NAN).is_nan());
        assert_eq!(to_integer_preserve_nan(-1.9), -1.0);

        assert_eq!(to_uint32(f64::NAN), 0);
        assert_eq!(to_uint32(f64::INFINITY), 0);
        assert_eq!(to_uint32(f64::NEG_INFINITY), 0);
        assert_eq!(to_uint32(-1.0), u32::MAX);
        assert_eq!(to_uint32(-4_294_967_295.0), 1);
        assert_eq!(to_uint32(4_294_967_295.0), u32::MAX);
        assert_eq!(to_uint32(4_294_967_296.0), 0);
        assert_eq!(to_uint32(4_294_967_297.0), 1);
        assert_eq!(to_uint32(1e20), 1_661_992_960);
        assert_eq!(to_uint32(-1e20), 2_632_974_336);
        assert_eq!(to_uint32(1e300), 0);
        assert_eq!(to_uint32(1.9), 1);
        assert_eq!(to_uint32(-1.9), u32::MAX);
    }

    #[test]
    fn accessors_handle_code_units_and_surrogates() {
        let abc = utf16("abc");
        assert_eq!(char_at(&abc, -0.0), Some(u16::from(b'a')));
        assert_eq!(char_at(&abc, f64::NAN), Some(u16::from(b'a')));
        assert_eq!(char_at(&abc, 1.9), Some(u16::from(b'b')));
        assert_eq!(char_at(&abc, 3.0), None);
        assert_eq!(char_at(&abc, f64::NEG_INFINITY), None);
        assert_eq!(at(&abc, -1.0), Some(u16::from(b'c')));
        assert_eq!(at(&abc, -4.0), None);
        assert_eq!(at(&abc, f64::INFINITY), None);
        assert_eq!(char_code_at(&abc, 2.0), Some(u16::from(b'c')));
        assert_eq!(char_code_at(&abc, 3.0), None);

        let emoji = [0xD83D, 0xDE00];
        assert_eq!(code_point_at(&emoji, 0.0), Some(0x1F600));
        assert_eq!(code_point_at(&emoji, 1.0), Some(0xDE00));
        assert_eq!(code_point_at(&[0xD800, 0x0061], 0.0), Some(0xD800));
        assert_eq!(code_point_at(&emoji, 2.0), None);
        assert_eq!(code_point_at(&emoji, f64::NEG_INFINITY), None);
    }

    #[test]
    fn slicing_bounds_follow_javascript_coercion() {
        let abc = utf16("abc");
        assert_eq!(slice(&abc, 1.0, None), utf16("bc"));
        assert_eq!(slice(&abc, -1.0, None), utf16("c"));
        assert_eq!(slice(&abc, -1.0, Some(-2.0)), Vec::<u16>::new());
        assert_eq!(slice(&abc, f64::NEG_INFINITY, None), abc);
        assert_eq!(slice(&abc, f64::INFINITY, None), Vec::<u16>::new());
        assert_eq!(slice(&abc, 0.0, Some(f64::NAN)), Vec::<u16>::new());
        assert_eq!(slice(&abc, 0.0, Some(f64::INFINITY)), abc);

        assert_eq!(substr(&abc, 1.0, None), utf16("bc"));
        assert_eq!(substr(&abc, 1.0, Some(f64::INFINITY)), utf16("bc"));
        assert_eq!(substr(&abc, f64::NAN, Some(2.0)), utf16("ab"));
        assert_eq!(substr(&abc, -1.0, Some(1.0)), utf16("c"));
        assert_eq!(substr(&abc, 1.0, Some(-1.0)), Vec::<u16>::new());
        assert_eq!(substr(&abc, f64::INFINITY, None), Vec::<u16>::new());

        assert_eq!(substring(&abc, 2.0, Some(0.0)), utf16("ab"));
        assert_eq!(substring(&abc, -1.0, None), abc);
        assert_eq!(substring(&abc, f64::NAN, Some(2.0)), utf16("ab"));
        assert_eq!(substring(&abc, 1.0, Some(f64::INFINITY)), utf16("bc"));
    }

    #[test]
    fn searching_handles_empty_needles_and_positions() {
        let abc = utf16("abc");
        assert_eq!(index_of(&abc, &[], Some(f64::INFINITY)), Some(3));
        assert_eq!(index_of(&abc, &[], Some(f64::NAN)), Some(0));
        assert_eq!(index_of(&abc, &[], Some(-1.0)), Some(0));
        assert_eq!(index_of(&abc, &utf16("bc"), Some(1.0)), Some(1));
        assert_eq!(index_of(&abc, &utf16("bc"), Some(2.0)), None);
        assert_eq!(index_of(&abc, &utf16("z"), None), None);

        assert_eq!(last_index_of(&abc, &[], None), Some(3));
        assert_eq!(last_index_of(&abc, &[], Some(f64::NEG_INFINITY)), Some(0));
        assert_eq!(last_index_of(&abc, &[], Some(1.9)), Some(1));
        assert_eq!(
            last_index_of(&utf16("abab"), &utf16("ab"), Some(1.0)),
            Some(0)
        );
        assert_eq!(
            last_index_of(&utf16("abab"), &utf16("ab"), Some(2.0)),
            Some(2)
        );
        assert_eq!(last_index_of(&abc, &utf16("z"), None), None);

        assert!(includes(&abc, &[], Some(f64::INFINITY)));
        assert!(includes(&abc, &utf16("b"), Some(1.0)));
        assert!(!includes(&abc, &utf16("b"), Some(2.0)));
        assert!(starts_with(&abc, &utf16("ab"), None));
        assert!(starts_with(&abc, &[], Some(f64::INFINITY)));
        assert!(starts_with(&abc, &utf16("bc"), Some(1.0)));
        assert!(!starts_with(&abc, &utf16("ab"), Some(1.0)));
        assert!(ends_with(&abc, &utf16("bc"), None));
        assert!(ends_with(&abc, &[], Some(f64::NAN)));
        assert!(ends_with(&abc, &utf16("ab"), Some(2.0)));
        assert!(!ends_with(&abc, &utf16("ab"), Some(1.0)));
    }

    #[test]
    fn trimming_matches_the_ecmascript_whitespace_set() {
        for unit in [
            0x0009, 0x000A, 0x000B, 0x000C, 0x000D, 0x0020, 0x00A0, 0x1680, 0x2000, 0x2001, 0x2002,
            0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200A, 0x2028, 0x2029, 0x202F,
            0x205F, 0x3000, 0xFEFF,
        ] {
            assert_eq!(trim(&[unit]), Vec::<u16>::new(), "{unit:04X}");
            assert_eq!(trim(&[unit, 0x0061, unit]), utf16("a"), "{unit:04X}");
        }

        for unit in [0x0085, 0x180E, 0x200B, 0x2060] {
            assert_eq!(trim(&[unit]), vec![unit], "{unit:04X}");
        }

        assert_eq!(trim(&utf16("  a \t")), utf16("a"));
        assert_eq!(trim_start(&utf16("  a ")), utf16("a "));
        assert_eq!(trim_end(&utf16("  a ")), utf16("  a"));
    }

    #[test]
    fn splitting_follows_limit_and_empty_separator_rules() {
        assert_eq!(
            split(&utf16("a,b"), &utf16(","), Some(1.0)),
            vec![utf16("a")]
        );
        assert_eq!(
            split(&utf16("a,b"), &utf16(","), Some(f64::NAN)),
            Vec::<Vec<u16>>::new()
        );
        assert_eq!(
            split(&utf16("a,b"), &utf16(","), None),
            vec![utf16("a"), utf16("b")]
        );
        assert_eq!(
            split(&utf16("a,b"), &utf16(","), Some(4_294_967_297.0)),
            vec![utf16("a")]
        );
        assert_eq!(
            split(&utf16("a,b"), &utf16(","), Some(-1.0)),
            vec![utf16("a"), utf16("b")]
        );
        assert_eq!(split(&utf16(""), &utf16(""), None), Vec::<Vec<u16>>::new());
        assert_eq!(
            split(&utf16(""), &utf16(","), None),
            vec![Vec::<u16>::new()]
        );
        assert_eq!(
            split(&utf16("a,"), &utf16(","), None),
            vec![utf16("a"), Vec::new()]
        );
        assert_eq!(
            split(&utf16("abc"), &utf16(""), None),
            vec![utf16("a"), utf16("b"), utf16("c")]
        );
        assert_eq!(
            split(&utf16("abc"), &utf16(""), Some(2.0)),
            vec![utf16("a"), utf16("b")]
        );
        assert_eq!(
            split(&utf16("a😀b"), &utf16(""), None),
            vec![vec![0x0061], vec![0xD83D], vec![0xDE00], vec![0x0062]]
        );
        assert_eq!(
            split(&utf16("abc"), &utf16("abcd"), None),
            vec![utf16("abc")]
        );
    }

    #[test]
    fn well_formedness_replaces_only_unpaired_surrogates() {
        assert!(is_well_formed(&[]));
        assert!(is_well_formed(&utf16("abc")));
        assert!(is_well_formed(&[0xD800, 0xDC00]));
        assert!(is_well_formed(&[0xDBFF, 0xDFFF]));
        assert!(!is_well_formed(&[0xD800]));
        assert!(!is_well_formed(&[0xDC00]));
        assert!(!is_well_formed(&[0xD800, 0x0061]));
        assert!(!is_well_formed(&[0x0061, 0xDC00]));
        assert!(!is_well_formed(&[0xD800, 0xD800, 0xDC00]));

        assert_eq!(
            to_well_formed(&[0xD800, 0x0061, 0xDC00, 0xD83D, 0xDE00]),
            vec![0xFFFD, 0x0061, 0xFFFD, 0xD83D, 0xDE00]
        );
        assert_eq!(to_well_formed(&[],), Vec::<u16>::new());

        // Non-BMP pairs stay whole; a trail after a completed pair, and a
        // lead followed by another lead, are both lone.
        assert!(is_well_formed(&[0xD83D, 0xDE00, 0xD83D, 0xDE00]));
        assert!(!is_well_formed(&[0xD83D, 0xD83D, 0xDE00]));
        assert_eq!(
            to_well_formed(&[0xD83D, 0xD83D, 0xDE00]),
            vec![0xFFFD, 0xD83D, 0xDE00]
        );
        assert_eq!(to_well_formed(&[0xDC00, 0xD800]), vec![0xFFFD, 0xFFFD]);
        // Well-formed input is returned unchanged, including BMP edge units.
        assert_eq!(
            to_well_formed(&[0xFFFF, 0xFFFE, 0xFEFF]),
            vec![0xFFFF, 0xFFFE, 0xFEFF]
        );
        assert!(is_well_formed(&[0xFFFF, 0xFFFE, 0xFEFF]));
    }

    #[test]
    fn repeat_is_code_unit_based_and_bounded() {
        assert_eq!(repeat(&utf16("ab"), 3.0), Ok(utf16("ababab")));
        assert_eq!(repeat(&utf16("a"), f64::NAN), Ok(Vec::new()));
        assert_eq!(repeat(&utf16("a"), -0.0), Ok(Vec::new()));
        assert_eq!(repeat(&utf16("a"), 1.9), Ok(utf16("a")));
        assert_eq!(repeat(&[], 1e20), Ok(Vec::new()));
        assert_eq!(
            repeat(&[0xD83D, 0xDE00], 2.0),
            Ok(vec![0xD83D, 0xDE00, 0xD83D, 0xDE00])
        );
        assert_eq!(repeat(&utf16("a"), -1.0), Err(StringError::RangeError));
        assert_eq!(
            repeat(&utf16("a"), f64::INFINITY),
            Err(StringError::RangeError)
        );
        assert_eq!(repeat(&[], f64::INFINITY), Err(StringError::RangeError));
        assert_eq!(
            repeat(&utf16("a"), 2_147_483_648.0),
            Err(StringError::OutputTooLarge)
        );
        assert_eq!(
            repeat(&utf16("ab"), 2_000_000_000.0),
            Err(StringError::OutputTooLarge)
        );
    }

    #[test]
    fn padding_uses_to_length_and_copies_utf16_code_units() {
        assert_eq!(
            pad_start(&utf16("x"), 3.0, Some(&utf16("ab"))),
            Ok(utf16("abx"))
        );
        assert_eq!(
            pad_end(&utf16("x"), 3.0, Some(&utf16("ab"))),
            Ok(utf16("xab"))
        );
        assert_eq!(pad_start(&utf16("x"), 2.0, None), Ok(utf16(" x")));
        assert_eq!(pad_end(&utf16("x"), 2.0, None), Ok(utf16("x ")));

        let emoji = [0xD83D, 0xDE00];
        assert_eq!(
            pad_start(&utf16("x"), 2.0, Some(&emoji)),
            Ok(vec![0xD83D, 0x78])
        );
        assert_eq!(
            pad_end(&utf16("x"), 2.0, Some(&emoji)),
            Ok(vec![0x78, 0xD83D])
        );
        assert_eq!(
            pad_start(&utf16("x"), 3.0, Some(&emoji)),
            Ok(vec![0xD83D, 0xDE00, 0x78])
        );

        assert_eq!(
            pad_start(&utf16("x"), f64::NAN, Some(&utf16("a"))),
            Ok(utf16("x"))
        );
        assert_eq!(
            pad_start(&utf16("x"), -1.0, Some(&utf16("a"))),
            Ok(utf16("x"))
        );
        assert_eq!(pad_end(&utf16("x"), 1.9, Some(&utf16("a"))), Ok(utf16("x")));
        assert_eq!(
            pad_end(&utf16("x"), 2.9, Some(&utf16("a"))),
            Ok(utf16("xa"))
        );
        assert_eq!(pad_start(&utf16("x"), 5.0, Some(&[])), Ok(utf16("x")));
        assert_eq!(pad_start(&utf16("x"), 1e20, Some(&[])), Ok(utf16("x")));

        assert_eq!(
            pad_start(&utf16("x"), f64::INFINITY, None),
            Err(StringError::OutputTooLarge)
        );
        assert_eq!(
            pad_end(&utf16("x"), 2_147_483_648.0, None),
            Err(StringError::OutputTooLarge)
        );
    }

    #[test]
    fn case_mapping_handles_full_mappings_and_preserves_surrogates() {
        assert_eq!(to_lower_case(&utf16("ABC")), Ok(utf16("abc")));
        assert_eq!(to_upper_case(&utf16("abc")), Ok(utf16("ABC")));
        assert_eq!(to_upper_case(&utf16("ß")), Ok(utf16("SS")));
        assert_eq!(to_lower_case(&utf16("ẞ")), Ok(utf16("ß")));
        assert_eq!(to_lower_case(&utf16("İ")), Ok(utf16("i\u{0307}")));
        assert_eq!(to_upper_case(&utf16("ı")), Ok(utf16("I")));
        assert_eq!(to_upper_case(&utf16("ﬃ")), Ok(utf16("FFI")));
        assert_eq!(to_upper_case(&utf16("ﬅ")), Ok(utf16("ST")));
        assert_eq!(to_lower_case(&utf16("ǅ")), Ok(utf16("ǆ")));
        assert_eq!(to_upper_case(&utf16("ǅ")), Ok(utf16("Ǆ")));
        assert_eq!(to_lower_case(&utf16("𐐀")), Ok(utf16("𐐨")));
        assert_eq!(to_upper_case(&utf16("ᏣᎳᎩ")), Ok(utf16("ᏣᎳᎩ")));
        assert_eq!(to_lower_case(&utf16("ᏣᎳᎩ")), Ok(utf16("ꮳꮃꭹ")));

        let with_surrogates = [0xD800, 0x0061, 0xDC00];
        assert_eq!(
            to_lower_case(&with_surrogates),
            Ok(with_surrogates.to_vec())
        );
        assert_eq!(
            to_upper_case(&with_surrogates),
            Ok(vec![0xD800, 0x0041, 0xDC00])
        );

        for (input, expected) in [
            ("ΟΣ", "ος"),
            ("ΟΣΑ", "οσα"),
            ("Σ", "σ"),
            ("ΑΣ", "ας"),
            ("ΑΣΑ", "ασα"),
            ("ΣΣ", "σς"),
            ("ΑΣ\u{0301}", "ας\u{0301}"),
            ("ΑΣ\u{0301}Α", "ασ\u{0301}α"),
            ("ΑΣ\u{00B7}", "ας\u{00B7}"),
            ("ΑΣ\u{00B7}Α", "ασ\u{00B7}α"),
            ("ΑΣ\u{2019}", "ας\u{2019}"),
            ("ΑΣ\u{2019}Α", "ασ\u{2019}α"),
            ("AΣ1", "aς1"),
            ("AΣ_", "aς_"),
            ("ΑΣ\u{1F600}Α", "ας\u{1F600}α"),
        ] {
            assert_eq!(
                to_lower_case(&utf16(input)),
                Ok(utf16(expected)),
                "{input:?}"
            );
        }

        assert_eq!(
            to_lower_case(&[0x0391, 0x03A3, 0xD800]),
            Ok(vec![0x03B1, 0x03C2, 0xD800])
        );
        assert_eq!(
            to_lower_case(&[0x0391, 0x03A3, 0xD800, 0x0391]),
            Ok(vec![0x03B1, 0x03C2, 0xD800, 0x03B1])
        );
    }

    #[test]
    fn from_char_code_and_code_point_follow_coercion() {
        assert_eq!(
            from_char_code(&[65.0, 66.0, 0x1F600 as f64, -1.0, f64::NAN, 65.9]),
            Ok(vec![0x0041, 0x0042, 0xF600, 0xFFFF, 0x0000, 0x0041])
        );
        assert_eq!(from_char_code(&[]), Ok(Vec::new()));
        assert_eq!(from_char_code(&[0x10041 as f64]), Ok(vec![0x0041]));

        assert_eq!(
            from_code_point(&[
                0x41 as f64,
                0x1F600 as f64,
                0.0,
                0x10FFFF as f64,
                0xD800 as f64,
            ]),
            Ok(vec![0x0041, 0xD83D, 0xDE00, 0x0000, 0xDBFF, 0xDFFF, 0xD800,])
        );
        assert_eq!(from_code_point(&[-0.0]), Ok(vec![0x0000]));
        assert_eq!(from_code_point(&[]), Ok(Vec::new()));

        for value in [
            -1.0,
            0x110000 as f64,
            1.5,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert_eq!(
                from_code_point(&[value]),
                Err(StringError::RangeError),
                "{value}"
            );
        }
    }

    #[test]
    fn string_limit_matches_javascript_core() {
        assert_eq!(MAX_STRING_LENGTH, i32::MAX as usize);
    }

    #[test]
    #[ignore = "requires the NATIVE_JSC shell"]
    fn differential_code_unit_accessors() {
        let mut differential = Differential::new();
        for string in sample_strings() {
            let subject = js_string(&string);
            for index in numeric_edges() {
                let argument = js_number(index);
                let name = hex(&string);

                let label = format!("charAt {name} {argument}");
                let actual = format!("({subject}).charAt({argument})");
                let expected = char_at(&string, index).map_or_else(
                    || Expected::String(Vec::new()),
                    |unit| Expected::String(vec![unit]),
                );
                differential.check(&label, actual, &expected);

                let label = format!("at {name} {argument}");
                let actual = format!("({subject}).at({argument})");
                let expected = at(&string, index)
                    .map_or(Expected::Undefined, |unit| Expected::String(vec![unit]));
                differential.check(&label, actual, &expected);

                let label = format!("charCodeAt {name} {argument}");
                let actual = format!("({subject}).charCodeAt({argument})");
                let expected = char_code_at(&string, index)
                    .map_or(Expected::Number(f64::NAN), |unit| {
                        Expected::Number(f64::from(unit))
                    });
                differential.check(&label, actual, &expected);

                let label = format!("codePointAt {name} {argument}");
                let actual = format!("({subject}).codePointAt({argument})");
                let expected = code_point_at(&string, index).map_or(Expected::Undefined, |point| {
                    Expected::Number(f64::from(point))
                });
                differential.check(&label, actual, &expected);
            }
        }
        differential.run("accessors");
    }

    #[test]
    #[ignore = "requires the NATIVE_JSC shell"]
    fn differential_slicing() {
        let starts = [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            -0.0,
            0.0,
            1.0,
            2.0,
            5.0,
            -1.0,
            -2.0,
            -100.0,
            24.0,
            0.5,
            -0.5,
            1.9,
            2.9,
        ];
        let ends = [
            None,
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(f64::NEG_INFINITY),
            Some(-0.0),
            Some(0.0),
            Some(1.0),
            Some(2.0),
            Some(5.0),
            Some(-1.0),
            Some(-2.0),
            Some(24.0),
            Some(0.5),
            Some(1.9),
        ];

        let mut differential = Differential::new();
        for string in sample_strings() {
            let subject = js_string(&string);
            let name = hex(&string);
            for start in starts {
                let start_arg = js_number(start);

                let label = format!("slice {name} {start_arg}");
                let actual = format!("({subject}).slice({start_arg})");
                differential.check(
                    &label,
                    actual,
                    &Expected::String(slice(&string, start, None)),
                );

                let label = format!("substr {name} {start_arg}");
                let actual = format!("({subject}).substr({start_arg})");
                differential.check(
                    &label,
                    actual,
                    &Expected::String(substr(&string, start, None)),
                );

                let label = format!("substring {name} {start_arg}");
                let actual = format!("({subject}).substring({start_arg})");
                differential.check(
                    &label,
                    actual,
                    &Expected::String(substring(&string, start, None)),
                );

                for end in ends {
                    let end_arg = js_position(end);

                    let label = format!("slice {name} {start_arg} {end_arg}");
                    let actual = format!("({subject}).slice({start_arg}, {end_arg})");
                    differential.check(
                        &label,
                        actual,
                        &Expected::String(slice(&string, start, end)),
                    );

                    let label = format!("substr {name} {start_arg} {end_arg}");
                    let actual = format!("({subject}).substr({start_arg}, {end_arg})");
                    differential.check(
                        &label,
                        actual,
                        &Expected::String(substr(&string, start, end)),
                    );

                    let label = format!("substring {name} {start_arg} {end_arg}");
                    let actual = format!("({subject}).substring({start_arg}, {end_arg})");
                    differential.check(
                        &label,
                        actual,
                        &Expected::String(substring(&string, start, end)),
                    );
                }
            }
        }
        differential.run("slicing");
    }

    #[test]
    #[ignore = "requires the NATIVE_JSC shell"]
    fn differential_searching() {
        let mut differential = Differential::new();
        for string in sample_strings() {
            let subject = js_string(&string);
            let subject_hex = hex(&string);
            for search in search_terms() {
                let needle = js_string(&search);
                let search_hex = hex(&search);
                for position in search_positions() {
                    let position_arg = js_position(position);
                    let prefix = format!("{subject_hex} {search_hex} {position_arg}");

                    let label = format!("indexOf {prefix}");
                    let actual = format!("({subject}).indexOf({needle}, {position_arg})");
                    let expected = index_of(&string, &search, position)
                        .map_or(Expected::Number(-1.0), |index| {
                            Expected::Number(index as f64)
                        });
                    differential.check(&label, actual, &expected);

                    let label = format!("lastIndexOf {prefix}");
                    let actual = format!("({subject}).lastIndexOf({needle}, {position_arg})");
                    let expected = last_index_of(&string, &search, position)
                        .map_or(Expected::Number(-1.0), |index| {
                            Expected::Number(index as f64)
                        });
                    differential.check(&label, actual, &expected);

                    let label = format!("includes {prefix}");
                    let actual = format!("({subject}).includes({needle}, {position_arg})");
                    differential.check(
                        &label,
                        actual,
                        &Expected::Boolean(includes(&string, &search, position)),
                    );

                    let label = format!("startsWith {prefix}");
                    let actual = format!("({subject}).startsWith({needle}, {position_arg})");
                    differential.check(
                        &label,
                        actual,
                        &Expected::Boolean(starts_with(&string, &search, position)),
                    );

                    let label = format!("endsWith {prefix}");
                    let actual = format!("({subject}).endsWith({needle}, {position_arg})");
                    differential.check(
                        &label,
                        actual,
                        &Expected::Boolean(ends_with(&string, &search, position)),
                    );
                }
            }
        }
        differential.run("searching");
    }

    #[test]
    #[ignore = "requires the NATIVE_JSC shell"]
    fn differential_trim_split_well_formed() {
        let mut differential = Differential::new();
        for string in sample_strings() {
            let subject = js_string(&string);
            let name = hex(&string);

            let label = format!("trim {name}");
            differential.check(
                &label,
                format!("({subject}).trim()"),
                &Expected::String(trim(&string)),
            );

            let label = format!("trimStart {name}");
            differential.check(
                &label,
                format!("({subject}).trimStart()"),
                &Expected::String(trim_start(&string)),
            );

            let label = format!("trimEnd {name}");
            differential.check(
                &label,
                format!("({subject}).trimEnd()"),
                &Expected::String(trim_end(&string)),
            );

            let label = format!("isWellFormed {name}");
            differential.check(
                &label,
                format!("({subject}).isWellFormed()"),
                &Expected::Boolean(is_well_formed(&string)),
            );

            let label = format!("toWellFormed {name}");
            differential.check(
                &label,
                format!("({subject}).toWellFormed()"),
                &Expected::String(to_well_formed(&string)),
            );
        }

        for string in sample_strings() {
            let subject = js_string(&string);
            let subject_hex = hex(&string);
            for separator in search_terms() {
                let separator_literal = js_string(&separator);
                let separator_hex = hex(&separator);
                for limit in split_limits() {
                    let limit_arg = js_position(limit);
                    let label = format!("split {subject_hex} {separator_hex} {limit_arg}");
                    let actual = format!("({subject}).split({separator_literal}, {limit_arg})");
                    differential.check(
                        &label,
                        actual,
                        &Expected::Strings(split(&string, &separator, limit)),
                    );
                }
            }
        }

        differential.run("trim-split-wellformed");
    }

    // -----------------------------------------------------------------------
    // Live differential tests for the string-building and case operations.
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

    fn native_error_name(error: StringError) -> &'static str {
        match error {
            StringError::RangeError
            | StringError::OutputTooLarge
            | StringError::AllocationFailed => "RangeError",
        }
    }

    fn encode_result(result: Result<Vec<u16>, StringError>) -> String {
        match result {
            Ok(value) => format!("ok\t{}", hex(&value)),
            Err(error) => format!("err\t{}", native_error_name(error)),
        }
    }

    fn repeat_arguments() -> Vec<f64> {
        vec![
            f64::NEG_INFINITY,
            -1_000.0,
            -1.9,
            -1.0,
            -0.5,
            -0.0,
            0.0,
            0.5,
            1.0,
            1.9,
            2.0,
            3.0,
            5.0,
            10.0,
            24.0,
            f64::NAN,
            f64::INFINITY,
            2_147_483_648.0,
            1e20,
        ]
    }

    fn padding_fills() -> Vec<Option<Vec<u16>>> {
        vec![
            None,
            Some(Vec::new()),
            Some(utf16(" ")),
            Some(utf16("ab")),
            Some(utf16("abcdef")),
            Some(utf16("\u{1F600}")),
            Some(vec![0xD800]),
            Some(vec![0xDC00, 0x0078]),
        ]
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn differential_repeat_and_padding() {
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
function capture(action) {
    try {
        return "ok\t" + encode(action());
    } catch (error) {
        return "err\t" + error.name;
    }
}
const count = +readline();
for (let index = 0; index < count; index++) {
    const fields = readline().split("\t");
    const input = decode(fields[0]);
    const argument = Number(fields[1]);
    const fill = fields[2] === "u" ? undefined : decode(fields[2]);
    print([
        capture(() => input.repeat(argument)),
        capture(() => input.padStart(argument, fill)),
        capture(() => input.padEnd(argument, fill)),
    ].join("\t"));
}
"#;

        let mut inputs = sample_strings();
        inputs.extend([
            utf16("ß"),
            utf16("ǅ"),
            utf16("ΟΣ"),
            vec![0xD800, 0x0061, 0xDC00],
        ]);

        let mut input = String::new();
        let mut expected = String::new();
        let mut cases = 0;
        for text in &inputs {
            for argument in repeat_arguments() {
                for fill in padding_fills() {
                    cases += 1;
                    writeln!(
                        input,
                        "{}\t{}\t{}",
                        escape(text),
                        js_number(argument),
                        fill.as_deref().map_or_else(|| "u".to_owned(), escape)
                    )
                    .unwrap();
                    writeln!(
                        expected,
                        "{}\t{}\t{}",
                        encode_result(repeat(text, argument)),
                        encode_result(pad_start(text, argument, fill.as_deref())),
                        encode_result(pad_end(text, argument, fill.as_deref())),
                    )
                    .unwrap();
                }
            }
        }

        let actual = run_native(SCRIPT, &format!("{cases}\n{input}"));
        assert_eq!(actual.lines().count(), cases);
        for (index, (line, expected)) in actual.lines().zip(expected.lines()).enumerate() {
            assert_eq!(line, expected, "case {index}");
        }
    }

    fn contextual_case_strings() -> Vec<Vec<u16>> {
        let mut strings = sample_strings();
        strings.extend([
            utf16("ΟΣ"),
            utf16("ΟΣΑ"),
            utf16("Σ"),
            utf16("ΑΣ"),
            utf16("ΑΣΑ"),
            utf16("ΣΣ"),
            utf16("ΑΣ\u{0301}"),
            utf16("ΑΣ\u{0301}Α"),
            utf16("ΑΣ\u{00B7}"),
            utf16("ΑΣ\u{00B7}Α"),
            utf16("ΑΣ\u{2019}"),
            utf16("ΑΣ\u{2019}Α"),
            utf16("AΣ1"),
            utf16("AΣ_"),
            utf16("ΑΣ\u{1F600}Α"),
            vec![0x0391, 0x03A3, 0xD800],
            vec![0x0391, 0x03A3, 0xD800, 0x0391],
            vec![0xD800, 0x0391, 0x03A3, 0xDC00, 0x0391],
            utf16("ßẞﬁﬂﬃﬅǅǄǆ"),
            utf16("İIıſ"),
            utf16("𐐀𐐨"),
            utf16("ᏣᎳᎩꭰ"),
            utf16("ǰΰΪΐ"),
        ]);

        let alphabet = [
            0x0391, 0x039F, 0x03A3, 0x03C3, 0x03C2, 0x0041, 0x0061, 0x0031, 0x005F, 0x0301, 0x00B7,
            0x2019, 0xD800, 0xDC00, 0xD83D, 0xDE00,
        ];
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        for _ in 0..2_000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let length = (state % 9) as usize;
            let mut string = Vec::with_capacity(length);
            for _ in 0..length {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                string.push(alphabet[(state % alphabet.len() as u64) as usize]);
            }
            strings.push(string);
        }
        strings
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn differential_case_mapping_context() {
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
for (let index = 0; index < count; index++)
    print([encode(decode(readline()).toLowerCase()), encode(decode(readline()).toUpperCase())].join("\t"));
"#;

        // The script consumes two lines per case, so interleave lower and upper
        // input copies to keep the helper simple and explicit.
        let strings = contextual_case_strings();
        let mut input = format!("{}\n", strings.len());
        let mut expected = String::new();
        for text in &strings {
            writeln!(input, "{}", escape(text)).unwrap();
            writeln!(input, "{}", escape(text)).unwrap();
            writeln!(
                expected,
                "{}\t{}",
                hex(&to_lower_case(text).unwrap()),
                hex(&to_upper_case(text).unwrap())
            )
            .unwrap();
        }

        let actual = run_native(SCRIPT, &input);
        assert_eq!(actual.lines().count(), strings.len());
        for (index, (line, expected)) in actual.lines().zip(expected.lines()).enumerate() {
            assert_eq!(line, expected, "case {index}: {:?}", strings[index]);
        }
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn differential_case_mapping_every_code_point() {
        const SCRIPT: &str = r#""use strict";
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
for (let codePoint = 0; codePoint <= 0x10FFFF; codePoint++) {
    const value = String.fromCodePoint(codePoint);
    print(codePoint.toString(16) + "\t" + encode(value.toLowerCase()) + "\t" + encode(value.toUpperCase()));
}
"#;

        let actual = run_native(SCRIPT, "");
        assert_eq!(actual.lines().count(), 0x11_0000);
        for (index, line) in actual.lines().enumerate() {
            let code_point = index as u32;
            let mut fields = line.split('\t');
            let code_point_text = format!("{code_point:x}");
            assert_eq!(fields.next(), Some(code_point_text.as_str()));
            let lower = fields.next().unwrap();
            let upper = fields.next().unwrap();
            assert!(fields.next().is_none());

            let units = if (0xD800..=0xDFFF).contains(&code_point) {
                vec![code_point as u16]
            } else {
                let character = char::from_u32(code_point).unwrap();
                let mut buffer = [0u16; 2];
                character.encode_utf16(&mut buffer).to_vec()
            };
            assert_eq!(
                hex(&to_lower_case(&units).unwrap()),
                lower,
                "U+{code_point:04X} lower"
            );
            assert_eq!(
                hex(&to_upper_case(&units).unwrap()),
                upper,
                "U+{code_point:04X} upper"
            );
        }
    }

    fn from_code_point_cases() -> Vec<Vec<f64>> {
        let mut cases = vec![
            Vec::new(),
            vec![0.0],
            vec![0x41 as f64],
            vec![0x1F600 as f64],
            vec![0x10FFFF as f64],
            vec![0xD800 as f64],
            vec![0xDFFF as f64],
            vec![0x41 as f64, 0x1F600 as f64, 0.0, 0x10FFFF as f64],
            vec![-0.0],
            vec![0x110000 as f64],
            vec![2_147_483_648.0],
            vec![1e20],
            vec![-1.0],
            vec![1.5],
            vec![f64::NAN],
            vec![f64::INFINITY],
            vec![f64::NEG_INFINITY],
        ];
        for value in numeric_edges() {
            cases.push(vec![value]);
        }
        cases
    }

    #[test]
    #[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
    fn differential_from_char_code_and_code_point() {
        const SCRIPT: &str = r#""use strict";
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
    const kind = fields[0];
    const values = fields.slice(1).map(Number);
    try {
        const result = kind === "c" ? String.fromCharCode(...values) : String.fromCodePoint(...values);
        print("ok\t" + encode(result));
    } catch (error) {
        print("err\t" + error.name);
    }
}
"#;

        let mut cases: Vec<(char, Vec<f64>)> = from_code_point_cases()
            .into_iter()
            .map(|values| ('p', values))
            .collect();
        cases.push(('c', Vec::new()));
        cases.push(('c', vec![65.0]));
        cases.push(('c', vec![65.0, 66.0]));
        cases.push((
            'c',
            vec![
                65.0,
                66.0,
                0x1F600 as f64,
                -1.0,
                0x10041 as f64,
                65.9,
                f64::NAN,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ],
        ));
        for value in numeric_edges() {
            cases.push(('c', vec![value]));
        }

        let mut input = format!("{}\n", cases.len());
        let mut expected = String::new();
        for (kind, values) in &cases {
            write!(input, "{kind}").unwrap();
            for value in values {
                write!(input, "\t{}", js_number(*value)).unwrap();
            }
            input.push('\n');

            let result = if *kind == 'c' {
                from_char_code(values)
            } else {
                from_code_point(values)
            };
            writeln!(expected, "{}", encode_result(result)).unwrap();
        }

        let actual = run_native(SCRIPT, &input);
        assert_eq!(actual.lines().count(), cases.len());
        for (index, (line, expected)) in actual.lines().zip(expected.lines()).enumerate() {
            assert_eq!(line, expected, "case {index}: {:?}", cases[index]);
        }
    }

    #[test]
    fn optimized_find_and_rfind_match_naive_across_latin1_and_utf16() {
        fn naive_find(h: &[u16], n: &[u16], start: usize) -> Option<usize> {
            if n.is_empty() {
                return (start <= h.len()).then_some(start);
            }
            if start > h.len() || h.len() - start < n.len() {
                return None;
            }
            (start..=h.len() - n.len()).find(|&i| h[i..i + n.len()] == *n)
        }
        fn naive_rfind(h: &[u16], n: &[u16], max_start: usize) -> Option<usize> {
            if n.is_empty() {
                return Some(max_start.min(h.len()));
            }
            if n.len() > h.len() {
                return None;
            }
            let hi = max_start.min(h.len() - n.len());
            (0..=hi).rev().find(|&i| h[i..i + n.len()] == *n)
        }

        // Mix Latin-1, BMP sharing low bytes (0x0141 vs 'A'=0x0041), surrogates, and repeats.
        let mut hay: Vec<u16> = Vec::new();
        for i in 0..160u16 {
            hay.push(match i % 9 {
                0 => b'A' as u16,
                1 => 0x0141, // same low byte 0x41 as 'A'
                2 => 0xD83D,
                3 => 0xDE00,
                4 => 0x03B1,
                5 => b'a' as u16,
                6 => 0x0161, // same low byte 0x61 as 'a'
                7 => 0xD800,
                _ => b'-' as u16,
            });
        }
        let target: Vec<u16> = vec![
            0x0141,
            0xD83D,
            0xDE00,
            b'A' as u16,
            0x0161,
            0xD800,
            0x03B1,
            b'Z' as u16,
            0x0241,
        ];
        hay.extend_from_slice(&target);
        hay.extend_from_slice(&[b'A' as u16, 0x0141, 0x0241, 0xD83D, 0xDE00]);

        let needles: Vec<&[u16]> = vec![
            &[],
            &[b'A' as u16],
            &[0x0141],
            &[0xD83D, 0xDE00],
            &[0x0141, 0xD83D, 0xDE00],
            &target,
            &hay[18..31],
            &[b'Z' as u16; 10],
            &[
                b'A' as u16,
                0x0141,
                0x0241,
                0xD83D,
                0xDE00,
                b'X' as u16,
                b'Y' as u16,
                b'Z' as u16,
            ],
        ];

        for needle in needles {
            for pos in [
                0,
                1,
                7,
                35,
                90,
                hay.len().saturating_sub(15),
                hay.len(),
                hay.len() + 5,
            ] {
                assert_eq!(
                    super::find_from(&hay, needle, pos),
                    naive_find(&hay, needle, pos),
                    "find_from mismatch at pos={pos}, needle={needle:?}"
                );
                assert_eq!(
                    super::rfind_from(&hay, needle, pos),
                    naive_rfind(&hay, needle, pos),
                    "rfind_from mismatch at pos={pos}, needle={needle:?}"
                );
            }
        }
    }
}

#[cfg(feature = "system-icu")]
pub(crate) mod locale_case;
