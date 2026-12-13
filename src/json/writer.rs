// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND MPL-2.0
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts WebKit code:
//
//   Source/JavaScriptCore/runtime/JSONObject.cpp
//   Source/WTF/wtf/text/StringBuilderJSON.h
//   Source/WTF/wtf/text/StringBuilderJSON.cpp
//   Source/WTF/wtf/text/EscapedFormsForJSON.h
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The adapted code is covered by the following notice:
//
// Copyright (C) 2009-2024 Apple Inc. All rights reserved.
// Copyright (C) 2012 Mathias Bynens (mathias@qiwi.be)
// Copyright (C) 2020 Alexey Shvayka <shvaikalesh@gmail.com>.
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
// PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
//
// The JSON string escaping rules are covered by the following notice:
//
// Copyright (C) 2010-2025 Apple Inc. All rights reserved.
// Copyright (C) 2012 Google Inc. All rights reserved.
// Copyright (C) 2017 Yusuke Suzuki <utatane.tea@gmail.com>. All rights reserved.
// Copyright (C) 2017 Mozilla Foundation. All rights reserved.
//
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Serialization with indentation, to UTF-16.
//!
//! [`Writer`] is the output half of `JSON.stringify`: JavaScriptCore's
//! `Stringifier` emits punctuation, indentation and quoted strings in this
//! order. The caller owns the traversal, so the same writer serves the
//! interpreter's object graph and a [`Value`] tree. Output is UTF-16 because a
//! gap may itself contain an unpaired surrogate, which the compact
//! [`stringify`](super::stringify) never needs to emit raw.
//!
//! The writer has a size limit instead of an allocation failure: once the
//! output passes it, [`Writer::exceeded`] is true and a caller stops.

use super::{
    BACKSLASH, COLON, COMMA, LEFT_BRACE, LEFT_BRACKET, QUOTE, RIGHT_BRACE, RIGHT_BRACKET, Value,
    is_high_surrogate, is_low_surrogate, is_surrogate,
};

/// The longest gap `JSON.stringify` uses, in UTF-16 code units.
pub const MAX_GAP: usize = 10;

pub(crate) struct Writer {
    out: Vec<u16>,
    gap: Vec<u16>,
    depth: usize,
    limit: usize,
}

fn push_ascii(out: &mut Vec<u16>, text: &str) {
    out.extend(text.bytes().map(u16::from));
}

/// Appends `units` as a quoted JSON string. Control characters, quotes and
/// backslashes are escaped, and an unpaired surrogate becomes a lowercase
/// `\uXXXX` escape so the text is well formed.
pub(crate) fn push_quoted(out: &mut Vec<u16>, units: &[u16]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let escape = |out: &mut Vec<u16>, unit: u16| {
        push_ascii(out, "\\u");
        for shift in [12, 8, 4, 0] {
            out.push(u16::from(HEX[usize::from((unit >> shift) & 0xf)]));
        }
    };
    out.push(QUOTE);
    let mut index = 0;
    while index < units.len() {
        let unit = units[index];
        match unit {
            0x08 => push_ascii(out, "\\b"),
            0x09 => push_ascii(out, "\\t"),
            0x0a => push_ascii(out, "\\n"),
            0x0c => push_ascii(out, "\\f"),
            0x0d => push_ascii(out, "\\r"),
            QUOTE => push_ascii(out, "\\\""),
            BACKSLASH => push_ascii(out, "\\\\"),
            0x00..=0x1f => escape(out, unit),
            _ if is_high_surrogate(unit)
                && units.get(index + 1).copied().is_some_and(is_low_surrogate) =>
            {
                out.push(unit);
                out.push(units[index + 1]);
                index += 1;
            }
            _ if is_surrogate(unit) => escape(out, unit),
            _ => out.push(unit),
        }
        index += 1;
    }
    out.push(QUOTE);
}

impl Writer {
    /// A writer that indents with the first ten code units of `gap`.
    pub(crate) fn new(gap: &[u16], limit: usize) -> Self {
        Self {
            out: Vec::new(),
            gap: gap[..gap.len().min(MAX_GAP)].to_vec(),
            depth: 0,
            limit,
        }
    }

    /// Whether the output has outgrown the limit.
    pub(crate) fn exceeded(&self) -> bool {
        self.out.len() > self.limit
    }

    /// The number of code units still available before the limit.
    pub(crate) fn remaining(&self) -> usize {
        self.limit.saturating_sub(self.out.len())
    }

    pub(crate) fn finish(self) -> Vec<u16> {
        self.out
    }

    pub(crate) fn null(&mut self) {
        push_ascii(&mut self.out, "null");
    }

    pub(crate) fn boolean(&mut self, value: bool) {
        push_ascii(&mut self.out, if value { "true" } else { "false" });
    }

    /// A number: non-finite values are `null`, and `-0` is `0`.
    pub(crate) fn number(&mut self, value: f64) {
        if value.is_finite() {
            push_ascii(&mut self.out, &crate::number_format::to_string(value));
        } else {
            self.null();
        }
    }

    /// Append the validated, immutable text of a raw JSON object.
    pub(crate) fn raw(&mut self, units: &[u16]) {
        self.out.extend_from_slice(units);
    }

    pub(crate) fn string(&mut self, units: &[u16]) {
        push_quoted(&mut self.out, units);
    }

    pub(crate) fn begin_array(&mut self) {
        self.out.push(LEFT_BRACKET);
        self.depth += 1;
    }

    pub(crate) fn begin_object(&mut self) {
        self.out.push(LEFT_BRACE);
        self.depth += 1;
    }

    fn newline(&mut self, depth: usize) {
        if self.gap.is_empty() {
            return;
        }
        self.out.push(0x0a);
        for _ in 0..depth {
            self.out.extend_from_slice(&self.gap);
            if self.exceeded() {
                return;
            }
        }
    }

    /// Starts an element or member: the separating comma unless `first`, then
    /// the line break and indentation of the current depth.
    pub(crate) fn member(&mut self, first: bool) {
        if !first {
            self.out.push(COMMA);
        }
        self.newline(self.depth);
    }

    /// A member's quoted name and the colon, followed by a space under a gap.
    pub(crate) fn key(&mut self, key: &[u16]) {
        push_quoted(&mut self.out, key);
        self.out.push(COLON);
        if !self.gap.is_empty() {
            self.out.push(0x20);
        }
    }

    fn end(&mut self, close: u16, empty: bool) {
        self.depth -= 1;
        if !empty {
            self.newline(self.depth);
        }
        self.out.push(close);
    }

    pub(crate) fn end_array(&mut self, empty: bool) {
        self.end(RIGHT_BRACKET, empty);
    }

    pub(crate) fn end_object(&mut self, empty: bool) {
        self.end(RIGHT_BRACE, empty);
    }
}

/// Serializes `value`, indenting with `gap` (at most ten code units are
/// used). Returns `None` if the output would exceed `limit` code units.
///
/// An empty gap gives the compact form of [`stringify`](super::stringify).
#[must_use]
pub fn stringify_with_gap(value: &Value, gap: &[u16], limit: usize) -> Option<Vec<u16>> {
    enum Task<'a> {
        Value(&'a Value),
        Array(&'a [Value], usize),
        Object(&'a [(Vec<u16>, Value)], usize),
    }
    let mut writer = Writer::new(gap, limit);
    let mut stack = vec![Task::Value(value)];
    while let Some(task) = stack.pop() {
        if writer.exceeded() {
            return None;
        }
        match task {
            Task::Value(Value::Null) => writer.null(),
            Task::Value(Value::Bool(value)) => writer.boolean(*value),
            Task::Value(Value::Number(number)) => writer.number(*number),
            Task::Value(Value::String(string)) => writer.string(string),
            Task::Value(Value::Array(elements)) => {
                writer.begin_array();
                stack.push(Task::Array(elements, 0));
            }
            Task::Value(Value::Object(object)) => {
                writer.begin_object();
                stack.push(Task::Object(&object.entries, 0));
            }
            Task::Array(elements, next) => {
                if next == elements.len() {
                    writer.end_array(elements.is_empty());
                } else {
                    writer.member(next == 0);
                    stack.push(Task::Array(elements, next + 1));
                    stack.push(Task::Value(&elements[next]));
                }
            }
            Task::Object(entries, next) => {
                if next == entries.len() {
                    writer.end_object(entries.is_empty());
                } else {
                    writer.member(next == 0);
                    writer.key(&entries[next].0);
                    stack.push(Task::Object(entries, next + 1));
                    stack.push(Task::Value(&entries[next].1));
                }
            }
        }
    }
    (!writer.exceeded()).then(|| writer.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{parse_utf8, stringify};

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn render(document: &str, gap: &[u16]) -> String {
        let value = parse_utf8(document).unwrap();
        let out = stringify_with_gap(&value, gap, usize::MAX).unwrap();
        String::from_utf16(&out).unwrap()
    }

    /// The expectations were produced by `JSON.stringify(value, null, gap)` in
    /// the pinned JavaScriptCore.
    #[test]
    fn indentation_matches_javascriptcore() {
        let cases: &[(&str, &str, &str)] = &[
            ("null", "", "null"),
            ("null", "  ", "null"),
            ("null", "\u{9}", "null"),
            ("null", "--", "null"),
            ("null", "abcdefghijklmnop", "null"),
            ("null", "x", "null"),
            ("null", "a\u{1f600}b", "null"),
            ("[]", "", "[]"),
            ("[]", "  ", "[]"),
            ("[]", "\u{9}", "[]"),
            ("[]", "--", "[]"),
            ("[]", "abcdefghijklmnop", "[]"),
            ("[]", "x", "[]"),
            ("[]", "a\u{1f600}b", "[]"),
            ("{}", "", "{}"),
            ("{}", "  ", "{}"),
            ("{}", "\u{9}", "{}"),
            ("{}", "--", "{}"),
            ("{}", "abcdefghijklmnop", "{}"),
            ("{}", "x", "{}"),
            ("{}", "a\u{1f600}b", "{}"),
            ("[[]]", "", "[[]]"),
            ("[[]]", "  ", "[\u{a}  []\u{a}]"),
            ("[[]]", "\u{9}", "[\u{a}\u{9}[]\u{a}]"),
            ("[[]]", "--", "[\u{a}--[]\u{a}]"),
            ("[[]]", "abcdefghijklmnop", "[\u{a}abcdefghij[]\u{a}]"),
            ("[[]]", "x", "[\u{a}x[]\u{a}]"),
            ("[[]]", "a\u{1f600}b", "[\u{a}a\u{1f600}b[]\u{a}]"),
            ("[{}]", "", "[{}]"),
            ("[{}]", "  ", "[\u{a}  {}\u{a}]"),
            ("[{}]", "\u{9}", "[\u{a}\u{9}{}\u{a}]"),
            ("[{}]", "--", "[\u{a}--{}\u{a}]"),
            ("[{}]", "abcdefghijklmnop", "[\u{a}abcdefghij{}\u{a}]"),
            ("[{}]", "x", "[\u{a}x{}\u{a}]"),
            ("[{}]", "a\u{1f600}b", "[\u{a}a\u{1f600}b{}\u{a}]"),
            ("{\"a\":[]}", "", "{\"a\":[]}"),
            ("{\"a\":[]}", "  ", "{\u{a}  \"a\": []\u{a}}"),
            ("{\"a\":[]}", "\u{9}", "{\u{a}\u{9}\"a\": []\u{a}}"),
            ("{\"a\":[]}", "--", "{\u{a}--\"a\": []\u{a}}"),
            (
                "{\"a\":[]}",
                "abcdefghijklmnop",
                "{\u{a}abcdefghij\"a\": []\u{a}}",
            ),
            ("{\"a\":[]}", "x", "{\u{a}x\"a\": []\u{a}}"),
            (
                "{\"a\":[]}",
                "a\u{1f600}b",
                "{\u{a}a\u{1f600}b\"a\": []\u{a}}",
            ),
            ("{\"a\":{}}", "", "{\"a\":{}}"),
            ("{\"a\":{}}", "  ", "{\u{a}  \"a\": {}\u{a}}"),
            ("{\"a\":{}}", "\u{9}", "{\u{a}\u{9}\"a\": {}\u{a}}"),
            ("{\"a\":{}}", "--", "{\u{a}--\"a\": {}\u{a}}"),
            (
                "{\"a\":{}}",
                "abcdefghijklmnop",
                "{\u{a}abcdefghij\"a\": {}\u{a}}",
            ),
            ("{\"a\":{}}", "x", "{\u{a}x\"a\": {}\u{a}}"),
            (
                "{\"a\":{}}",
                "a\u{1f600}b",
                "{\u{a}a\u{1f600}b\"a\": {}\u{a}}",
            ),
            ("[1,2,3]", "", "[1,2,3]"),
            ("[1,2,3]", "  ", "[\u{a}  1,\u{a}  2,\u{a}  3\u{a}]"),
            (
                "[1,2,3]",
                "\u{9}",
                "[\u{a}\u{9}1,\u{a}\u{9}2,\u{a}\u{9}3\u{a}]",
            ),
            ("[1,2,3]", "--", "[\u{a}--1,\u{a}--2,\u{a}--3\u{a}]"),
            (
                "[1,2,3]",
                "abcdefghijklmnop",
                "[\u{a}abcdefghij1,\u{a}abcdefghij2,\u{a}abcdefghij3\u{a}]",
            ),
            ("[1,2,3]", "x", "[\u{a}x1,\u{a}x2,\u{a}x3\u{a}]"),
            (
                "[1,2,3]",
                "a\u{1f600}b",
                "[\u{a}a\u{1f600}b1,\u{a}a\u{1f600}b2,\u{a}a\u{1f600}b3\u{a}]",
            ),
            (
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
                "",
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
            ),
            (
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
                "  ",
                "{\u{a}  \"a\": 1,\u{a}  \"b\": [\u{a}    true,\u{a}    null,\u{a}    \"x\"\u{a}  ],\u{a}  \"c\": {\u{a}    \"d\": {\u{a}      \"e\": [\u{a}        [\u{a}          1\u{a}        ],\u{a}        [\u{a}          2,\u{a}          [\u{a}            3\u{a}          ]\u{a}        ]\u{a}      ]\u{a}    }\u{a}  }\u{a}}",
            ),
            (
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
                "\u{9}",
                "{\u{a}\u{9}\"a\": 1,\u{a}\u{9}\"b\": [\u{a}\u{9}\u{9}true,\u{a}\u{9}\u{9}null,\u{a}\u{9}\u{9}\"x\"\u{a}\u{9}],\u{a}\u{9}\"c\": {\u{a}\u{9}\u{9}\"d\": {\u{a}\u{9}\u{9}\u{9}\"e\": [\u{a}\u{9}\u{9}\u{9}\u{9}[\u{a}\u{9}\u{9}\u{9}\u{9}\u{9}1\u{a}\u{9}\u{9}\u{9}\u{9}],\u{a}\u{9}\u{9}\u{9}\u{9}[\u{a}\u{9}\u{9}\u{9}\u{9}\u{9}2,\u{a}\u{9}\u{9}\u{9}\u{9}\u{9}[\u{a}\u{9}\u{9}\u{9}\u{9}\u{9}\u{9}3\u{a}\u{9}\u{9}\u{9}\u{9}\u{9}]\u{a}\u{9}\u{9}\u{9}\u{9}]\u{a}\u{9}\u{9}\u{9}]\u{a}\u{9}\u{9}}\u{a}\u{9}}\u{a}}",
            ),
            (
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
                "--",
                "{\u{a}--\"a\": 1,\u{a}--\"b\": [\u{a}----true,\u{a}----null,\u{a}----\"x\"\u{a}--],\u{a}--\"c\": {\u{a}----\"d\": {\u{a}------\"e\": [\u{a}--------[\u{a}----------1\u{a}--------],\u{a}--------[\u{a}----------2,\u{a}----------[\u{a}------------3\u{a}----------]\u{a}--------]\u{a}------]\u{a}----}\u{a}--}\u{a}}",
            ),
            (
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
                "abcdefghijklmnop",
                "{\u{a}abcdefghij\"a\": 1,\u{a}abcdefghij\"b\": [\u{a}abcdefghijabcdefghijtrue,\u{a}abcdefghijabcdefghijnull,\u{a}abcdefghijabcdefghij\"x\"\u{a}abcdefghij],\u{a}abcdefghij\"c\": {\u{a}abcdefghijabcdefghij\"d\": {\u{a}abcdefghijabcdefghijabcdefghij\"e\": [\u{a}abcdefghijabcdefghijabcdefghijabcdefghij[\u{a}abcdefghijabcdefghijabcdefghijabcdefghijabcdefghij1\u{a}abcdefghijabcdefghijabcdefghijabcdefghij],\u{a}abcdefghijabcdefghijabcdefghijabcdefghij[\u{a}abcdefghijabcdefghijabcdefghijabcdefghijabcdefghij2,\u{a}abcdefghijabcdefghijabcdefghijabcdefghijabcdefghij[\u{a}abcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghij3\u{a}abcdefghijabcdefghijabcdefghijabcdefghijabcdefghij]\u{a}abcdefghijabcdefghijabcdefghijabcdefghij]\u{a}abcdefghijabcdefghijabcdefghij]\u{a}abcdefghijabcdefghij}\u{a}abcdefghij}\u{a}}",
            ),
            (
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
                "x",
                "{\u{a}x\"a\": 1,\u{a}x\"b\": [\u{a}xxtrue,\u{a}xxnull,\u{a}xx\"x\"\u{a}x],\u{a}x\"c\": {\u{a}xx\"d\": {\u{a}xxx\"e\": [\u{a}xxxx[\u{a}xxxxx1\u{a}xxxx],\u{a}xxxx[\u{a}xxxxx2,\u{a}xxxxx[\u{a}xxxxxx3\u{a}xxxxx]\u{a}xxxx]\u{a}xxx]\u{a}xx}\u{a}x}\u{a}}",
            ),
            (
                "{\"a\":1,\"b\":[true,null,\"x\"],\"c\":{\"d\":{\"e\":[[1],[2,[3]]]}}}",
                "a\u{1f600}b",
                "{\u{a}a\u{1f600}b\"a\": 1,\u{a}a\u{1f600}b\"b\": [\u{a}a\u{1f600}ba\u{1f600}btrue,\u{a}a\u{1f600}ba\u{1f600}bnull,\u{a}a\u{1f600}ba\u{1f600}b\"x\"\u{a}a\u{1f600}b],\u{a}a\u{1f600}b\"c\": {\u{a}a\u{1f600}ba\u{1f600}b\"d\": {\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}b\"e\": [\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b[\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b1\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b],\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b[\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b2,\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b[\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b3\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b]\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}ba\u{1f600}b]\u{a}a\u{1f600}ba\u{1f600}ba\u{1f600}b]\u{a}a\u{1f600}ba\u{1f600}b}\u{a}a\u{1f600}b}\u{a}}",
            ),
            (
                "\"s\\u0000\\ud800\\u2028\"",
                "",
                "\"s\\u0000\\ud800\u{2028}\"",
            ),
            (
                "\"s\\u0000\\ud800\\u2028\"",
                "  ",
                "\"s\\u0000\\ud800\u{2028}\"",
            ),
            (
                "\"s\\u0000\\ud800\\u2028\"",
                "\u{9}",
                "\"s\\u0000\\ud800\u{2028}\"",
            ),
            (
                "\"s\\u0000\\ud800\\u2028\"",
                "--",
                "\"s\\u0000\\ud800\u{2028}\"",
            ),
            (
                "\"s\\u0000\\ud800\\u2028\"",
                "abcdefghijklmnop",
                "\"s\\u0000\\ud800\u{2028}\"",
            ),
            (
                "\"s\\u0000\\ud800\\u2028\"",
                "x",
                "\"s\\u0000\\ud800\u{2028}\"",
            ),
            (
                "\"s\\u0000\\ud800\\u2028\"",
                "a\u{1f600}b",
                "\"s\\u0000\\ud800\u{2028}\"",
            ),
            ("-0", "", "0"),
            ("-0", "  ", "0"),
            ("-0", "\u{9}", "0"),
            ("-0", "--", "0"),
            ("-0", "abcdefghijklmnop", "0"),
            ("-0", "x", "0"),
            ("-0", "a\u{1f600}b", "0"),
            ("1e21", "", "1e+21"),
            ("1e21", "  ", "1e+21"),
            ("1e21", "\u{9}", "1e+21"),
            ("1e21", "--", "1e+21"),
            ("1e21", "abcdefghijklmnop", "1e+21"),
            ("1e21", "x", "1e+21"),
            ("1e21", "a\u{1f600}b", "1e+21"),
            ("0.1", "", "0.1"),
            ("0.1", "  ", "0.1"),
            ("0.1", "\u{9}", "0.1"),
            ("0.1", "--", "0.1"),
            ("0.1", "abcdefghijklmnop", "0.1"),
            ("0.1", "x", "0.1"),
            ("0.1", "a\u{1f600}b", "0.1"),
            (
                "[1.5e300,1e-7,123456789.125]",
                "",
                "[1.5e+300,1e-7,123456789.125]",
            ),
            (
                "[1.5e300,1e-7,123456789.125]",
                "  ",
                "[\u{a}  1.5e+300,\u{a}  1e-7,\u{a}  123456789.125\u{a}]",
            ),
            (
                "[1.5e300,1e-7,123456789.125]",
                "\u{9}",
                "[\u{a}\u{9}1.5e+300,\u{a}\u{9}1e-7,\u{a}\u{9}123456789.125\u{a}]",
            ),
            (
                "[1.5e300,1e-7,123456789.125]",
                "--",
                "[\u{a}--1.5e+300,\u{a}--1e-7,\u{a}--123456789.125\u{a}]",
            ),
            (
                "[1.5e300,1e-7,123456789.125]",
                "abcdefghijklmnop",
                "[\u{a}abcdefghij1.5e+300,\u{a}abcdefghij1e-7,\u{a}abcdefghij123456789.125\u{a}]",
            ),
            (
                "[1.5e300,1e-7,123456789.125]",
                "x",
                "[\u{a}x1.5e+300,\u{a}x1e-7,\u{a}x123456789.125\u{a}]",
            ),
            (
                "[1.5e300,1e-7,123456789.125]",
                "a\u{1f600}b",
                "[\u{a}a\u{1f600}b1.5e+300,\u{a}a\u{1f600}b1e-7,\u{a}a\u{1f600}b123456789.125\u{a}]",
            ),
            (
                "{\"2\":1,\"1\":2,\"b\":3,\"a\":4}",
                "",
                "{\"1\":2,\"2\":1,\"b\":3,\"a\":4}",
            ),
            (
                "{\"2\":1,\"1\":2,\"b\":3,\"a\":4}",
                "  ",
                "{\u{a}  \"1\": 2,\u{a}  \"2\": 1,\u{a}  \"b\": 3,\u{a}  \"a\": 4\u{a}}",
            ),
            (
                "{\"2\":1,\"1\":2,\"b\":3,\"a\":4}",
                "\u{9}",
                "{\u{a}\u{9}\"1\": 2,\u{a}\u{9}\"2\": 1,\u{a}\u{9}\"b\": 3,\u{a}\u{9}\"a\": 4\u{a}}",
            ),
            (
                "{\"2\":1,\"1\":2,\"b\":3,\"a\":4}",
                "--",
                "{\u{a}--\"1\": 2,\u{a}--\"2\": 1,\u{a}--\"b\": 3,\u{a}--\"a\": 4\u{a}}",
            ),
            (
                "{\"2\":1,\"1\":2,\"b\":3,\"a\":4}",
                "abcdefghijklmnop",
                "{\u{a}abcdefghij\"1\": 2,\u{a}abcdefghij\"2\": 1,\u{a}abcdefghij\"b\": 3,\u{a}abcdefghij\"a\": 4\u{a}}",
            ),
            (
                "{\"2\":1,\"1\":2,\"b\":3,\"a\":4}",
                "x",
                "{\u{a}x\"1\": 2,\u{a}x\"2\": 1,\u{a}x\"b\": 3,\u{a}x\"a\": 4\u{a}}",
            ),
            (
                "{\"2\":1,\"1\":2,\"b\":3,\"a\":4}",
                "a\u{1f600}b",
                "{\u{a}a\u{1f600}b\"1\": 2,\u{a}a\u{1f600}b\"2\": 1,\u{a}a\u{1f600}b\"b\": 3,\u{a}a\u{1f600}b\"a\": 4\u{a}}",
            ),
            ("{\"\":1,\"\\n\":[ ]}", "", "{\"\":1,\"\\n\":[]}"),
            (
                "{\"\":1,\"\\n\":[ ]}",
                "  ",
                "{\u{a}  \"\": 1,\u{a}  \"\\n\": []\u{a}}",
            ),
            (
                "{\"\":1,\"\\n\":[ ]}",
                "\u{9}",
                "{\u{a}\u{9}\"\": 1,\u{a}\u{9}\"\\n\": []\u{a}}",
            ),
            (
                "{\"\":1,\"\\n\":[ ]}",
                "--",
                "{\u{a}--\"\": 1,\u{a}--\"\\n\": []\u{a}}",
            ),
            (
                "{\"\":1,\"\\n\":[ ]}",
                "abcdefghijklmnop",
                "{\u{a}abcdefghij\"\": 1,\u{a}abcdefghij\"\\n\": []\u{a}}",
            ),
            (
                "{\"\":1,\"\\n\":[ ]}",
                "x",
                "{\u{a}x\"\": 1,\u{a}x\"\\n\": []\u{a}}",
            ),
            (
                "{\"\":1,\"\\n\":[ ]}",
                "a\u{1f600}b",
                "{\u{a}a\u{1f600}b\"\": 1,\u{a}a\u{1f600}b\"\\n\": []\u{a}}",
            ),
        ];
        for (document, gap, expected) in cases {
            assert_eq!(
                &render(document, &units(gap)),
                expected,
                "{document} / {gap:?}"
            );
        }
    }

    #[test]
    fn an_empty_gap_is_the_compact_form() {
        for document in [
            "[]",
            r#"{"a":[1,{"b":null}],"2":true,"c":"x\u0000\ud800"}"#,
            "[1e21,-0,0.5]",
        ] {
            let value = parse_utf8(document).unwrap();
            let compact = String::from_utf16(&stringify_with_gap(&value, &[], usize::MAX).unwrap());
            assert_eq!(compact.unwrap(), stringify(&value));
        }
    }

    #[test]
    fn a_gap_with_an_unpaired_surrogate_is_written_raw() {
        let value = parse_utf8("[1]").unwrap();
        let out = stringify_with_gap(&value, &[0xd800], usize::MAX).unwrap();
        assert_eq!(out, [0x5b, 0x0a, 0xd800, 0x31, 0x0a, 0x5d]);
    }

    #[test]
    fn the_gap_is_cut_to_ten_code_units() {
        let value = parse_utf8("[1]").unwrap();
        let out = stringify_with_gap(&value, &units("0123456789ABC"), usize::MAX).unwrap();
        assert_eq!(String::from_utf16(&out).unwrap(), "[\n01234567891\n]");
    }

    #[test]
    fn quoting_agrees_with_the_compact_serializer() {
        let mut state = 0x9e37_79b9_u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let pool = [
            0x00, 0x08, 0x09, 0x0a, 0x0c, 0x0d, 0x1f, 0x22, 0x5c, 0x41, 0xe9, 0x2028, 0xd7ff,
            0xd800, 0xdbff, 0xdc00, 0xdfff, 0xe000,
        ];
        for _ in 0..2000 {
            let length = next() % 9;
            let string: Vec<u16> = (0..length)
                .map(|_| pool[next() as usize % pool.len()])
                .collect();
            let mut quoted = Vec::new();
            push_quoted(&mut quoted, &string);
            assert_eq!(
                String::from_utf16_lossy(&quoted),
                // The compact serializer renders surrogate pairs and escapes
                // the rest, so the two agree on every well-formed output.
                stringify(&Value::String(string.clone())),
                "{string:x?}"
            );
        }
    }

    #[test]
    fn output_over_the_limit_is_reported() {
        let value = parse_utf8("[[1,2,3],[4,5,6]]").unwrap();
        assert!(stringify_with_gap(&value, &[], 100).is_some());
        assert!(stringify_with_gap(&value, &[], 8).is_none());
        assert!(stringify_with_gap(&value, &units("          "), 40).is_none());
    }

    #[test]
    fn nesting_does_not_use_the_native_stack() {
        let depth = 300_000;
        let mut value = Value::Null;
        for _ in 0..depth {
            value = Value::Array(vec![value]);
        }
        let out = stringify_with_gap(&value, &[], usize::MAX).unwrap();
        assert_eq!(out.len(), 2 * depth + 4);
        // A recursive drop of such a tree would overflow, so leak it.
        std::mem::forget(value);
    }
}
