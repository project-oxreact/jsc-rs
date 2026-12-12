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

/// Applies `ToUint32` to an already-numeric value.
fn to_uint32(value: f64) -> u32 {
    if !value.is_finite() {
        return 0;
    }

    let truncated = value.trunc();
    let modulo = truncated % 4_294_967_296.0;
    let normalized = if modulo < 0.0 {
        modulo + 4_294_967_296.0
    } else {
        modulo
    };
    normalized as u32
}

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
fn find_from(haystack: &[u16], needle: &[u16], start: usize) -> Option<usize> {
    if needle.is_empty() {
        return (start <= haystack.len()).then_some(start);
    }
    if start > haystack.len() || haystack.len() - start < needle.len() {
        return None;
    }

    let last_start = haystack.len() - needle.len();
    (start..=last_start).find(|&index| haystack[index..index + needle.len()] == *needle)
}

/// Finds the last occurrence of `needle` whose start is at most `max_start`.
fn rfind_from(haystack: &[u16], needle: &[u16], max_start: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(max_start.min(haystack.len()));
    }
    if needle.len() > haystack.len() {
        return None;
    }

    let highest = max_start.min(haystack.len() - needle.len());
    (0..=highest)
        .rev()
        .find(|&index| haystack[index..index + needle.len()] == *needle)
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

/// `String.prototype.slice`: the code units from `start` up to `end`.
///
/// Negative bounds count from the end. `None` for `end` means `undefined`,
/// which selects the end of the string; `Some(NaN)` instead means zero.
pub fn slice(string: &[u16], start: f64, end: Option<f64>) -> Vec<u16> {
    let length = string.len() as f64;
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
        string[from as usize..to as usize].to_vec()
    } else {
        Vec::new()
    }
}

/// `String.prototype.substr`: `length` code units starting at `start`.
///
/// A negative start counts from the end. `None` for `length` means
/// `undefined`, which selects the rest of the string; `Some(NaN)` is zero.
pub fn substr(string: &[u16], start: f64, length: Option<f64>) -> Vec<u16> {
    let string_length = string.len() as f64;
    let mut start = to_integer_or_infinity(start);
    let mut length = length.map_or(string_length, to_integer_or_infinity);

    if start >= string_length || length <= 0.0 {
        return Vec::new();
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
    string[start..start + length].to_vec()
}

/// `String.prototype.substring`: the code units between `start` and `end`.
///
/// Bounds are clamped to `0..=length`; a negative or `NaN` bound becomes
/// zero, and the two bounds are swapped when `start` is greater than `end`.
/// `None` for `end` means `undefined`, which selects the end of the string.
pub fn substring(string: &[u16], start: f64, end: Option<f64>) -> Vec<u16> {
    let length = string.len();
    let start = clamp_to_length(to_integer_or_infinity(start), length);
    let end = end.map_or(length, |value| {
        clamp_to_length(to_integer_or_infinity(value), length)
    });

    let (from, to) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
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
const fn is_ecmascript_whitespace(unit: u16) -> bool {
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

#[cfg(test)]
mod tests {
    use super::{
        at, char_at, char_code_at, code_point_at, ends_with, includes, index_of, is_well_formed,
        last_index_of, slice, split, starts_with, substr, substring, to_integer_or_infinity,
        to_integer_preserve_nan, to_uint32, to_well_formed, trim, trim_end, trim_start,
    };

    use std::process::Command;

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
}
