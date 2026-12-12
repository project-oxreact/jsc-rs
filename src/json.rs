// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND MPL-2.0
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts the strict JSON parser and stringifier from WebKit:
//
//   Source/JavaScriptCore/runtime/LiteralParser.h
//   Source/JavaScriptCore/runtime/LiteralParser.cpp
//   Source/JavaScriptCore/runtime/JSONObject.cpp
//   Source/WTF/wtf/text/StringBuilderJSON.h
//   Source/WTF/wtf/text/StringBuilderJSON.cpp
//   Source/WTF/wtf/text/EscapedFormsForJSON.h
//
// at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//
// The parser and the JSONObject stringifier are covered by the following
// notice:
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

//! Strict JSON parsing and compact serialization.
//!
//! This module ports the strict JSON path of `JSC::LiteralParser` and the
//! JSON stringifier in `JSC::Stringifier`, including the escaping rules from
//! WTF's `appendQuotedJSONString`. Input and string values are UTF-16 code
//! unit sequences so that unpaired surrogates survive parsing and are escaped
//! again when serialized. Parsed negative zero keeps its sign, while
//! serialization follows ECMAScript and emits `0`.
//!
//! Object keys use ECMAScript own-property order: canonical array indices
//! appear first in ascending numeric order, followed by the remaining keys in
//! insertion order. A duplicate key keeps its original position and the last
//! value wins, matching `JSON.parse`.
//!
//! Two further layers serve the interpreter's `JSON` object. `events` parses
//! without recursion and without a tree, reporting each value to a sink and
//! failing with JavaScriptCore's own `SyntaxError` text, so nesting is limited
//! only by memory. `writer` serializes with indentation to UTF-16 under an
//! output limit, driven by the caller's traversal; [`stringify_with_gap`] is
//! its use on a [`Value`] tree.
//!
//! Parsing is recursive, so it enforces [`MAX_NESTING_DEPTH`] instead of
//! relying on the native stack. The recursion limit is the main deliberate
//! difference from JavaScriptCore, whose parser falls back to an iterative
//! C++ path when its stack check fails. Error offsets are exposed directly
//! instead of only through JavaScriptCore's error strings.

use core::fmt;

pub(crate) mod events;
mod writer;
pub(crate) use writer::Writer;
pub use writer::{MAX_GAP, stringify_with_gap};

/// The maximum number of nested arrays and objects accepted by [`parse`].
///
/// The top-level value counts as the first level. Parsing stops at the
/// opening bracket of a container that would exceed this limit.
pub const MAX_NESTING_DEPTH: usize = 512;

const QUOTE: u16 = b'"' as u16;
const BACKSLASH: u16 = b'\\' as u16;
const COMMA: u16 = b',' as u16;
const COLON: u16 = b':' as u16;
const LEFT_BRACKET: u16 = b'[' as u16;
const RIGHT_BRACKET: u16 = b']' as u16;
const LEFT_BRACE: u16 = b'{' as u16;
const RIGHT_BRACE: u16 = b'}' as u16;
const MINUS: u16 = b'-' as u16;
const DOT: u16 = b'.' as u16;
const PLUS: u16 = b'+' as u16;
const ZERO: u16 = b'0' as u16;
const NINE: u16 = b'9' as u16;
const UPPER_E: u16 = b'E' as u16;
const LOWER_E: u16 = b'e' as u16;
const SOLIDUS: u16 = b'/' as u16;
const LOWER_B: u16 = b'b' as u16;
const LOWER_F: u16 = b'f' as u16;
const LOWER_N: u16 = b'n' as u16;
const LOWER_R: u16 = b'r' as u16;
const LOWER_T: u16 = b't' as u16;
const LOWER_U: u16 = b'u' as u16;

const UNEXPECTED_END: &str = "unexpected end of input";
const UNEXPECTED_TOKEN: &str = "unexpected token";
const INVALID_LITERAL: &str = "invalid literal";
const INVALID_NUMBER: &str = "invalid number";
const INVALID_ESCAPE: &str = "invalid escape character";
const INVALID_UNICODE_ESCAPE: &str = "invalid unicode escape";
const UNTERMINATED_STRING: &str = "unterminated string";
const CONTROL_CHARACTER_IN_STRING: &str = "control character in string";
const EXPECTED_OBJECT_KEY: &str = "expected a string object key";
const EXPECTED_COLON: &str = "expected ':' before object value";
const EXPECTED_COMMA_OR_BRACE: &str = "expected ',' or '}'";
const EXPECTED_COMMA_OR_BRACKET: &str = "expected ',' or ']'";
const TRAILING_CHARACTERS: &str = "trailing characters";
const NESTING_LIMIT_EXCEEDED: &str = "nesting limit exceeded";

/// A JSON syntax error and the UTF-16 code unit offset where it was found.
///
/// The offset is the position of the offending code unit, or the input length
/// when the input ended unexpectedly.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ParseError {
    offset: usize,
    message: &'static str,
}

impl ParseError {
    const fn new(offset: usize, message: &'static str) -> Self {
        Self { offset, message }
    }

    /// Returns the UTF-16 code unit offset of the error.
    #[must_use]
    pub const fn offset(self) -> usize {
        self.offset
    }

    /// Returns a short description of the error.
    #[must_use]
    pub const fn message(self) -> &'static str {
        self.message
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} at offset {}", self.message, self.offset)
    }
}

impl std::error::Error for ParseError {}

/// A JSON value.
///
/// Strings are stored as UTF-16 code units. A string may contain unpaired
/// surrogates, exactly as a JavaScript string can.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A number. Parsed negative zero is preserved as `-0.0`.
    Number(f64),
    /// A string as UTF-16 code units.
    String(Vec<u16>),
    /// An array.
    Array(Vec<Value>),
    /// An object.
    Object(Object),
}

impl Value {
    /// Returns the contained boolean, if this is a boolean.
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the contained number, if this is a number.
    #[must_use]
    pub const fn as_number(&self) -> Option<f64> {
        match *self {
            Self::Number(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the contained string code units, if this is a string.
    #[must_use]
    pub fn as_str(&self) -> Option<&[u16]> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the contained array, if this is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the contained object, if this is an object.
    #[must_use]
    pub const fn as_object(&self) -> Option<&Object> {
        match self {
            Self::Object(value) => Some(value),
            _ => None,
        }
    }
}

/// A JSON object whose entries follow ECMAScript own-property order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object {
    entries: Vec<(Vec<u16>, Value)>,
}

impl Object {
    /// Creates an empty object.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Returns the number of own properties.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether the object has no own properties.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Looks up a property by UTF-16 key.
    #[must_use]
    pub fn get(&self, key: &[u16]) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(existing, _)| existing.as_slice() == key)
            .map(|(_, value)| value)
    }

    /// Looks up a property by UTF-16 key for mutation.
    pub fn get_mut(&mut self, key: &[u16]) -> Option<&mut Value> {
        self.entries
            .iter_mut()
            .find(|(existing, _)| existing.as_slice() == key)
            .map(|(_, value)| value)
    }

    /// Inserts a property and returns the previous value, if any.
    ///
    /// Replacing a property keeps its original position. A new canonical
    /// array-index key is inserted after the smaller index keys, before every
    /// other key. Other new keys are appended.
    pub fn insert(&mut self, key: Vec<u16>, value: Value) -> Option<Value> {
        if let Some(position) = self
            .entries
            .iter()
            .position(|(existing, _)| *existing == key)
        {
            return Some(core::mem::replace(&mut self.entries[position].1, value));
        }

        let position = match array_index(&key) {
            Some(index) => {
                let numeric_end = self
                    .entries
                    .partition_point(|(existing, _)| array_index(existing).is_some());
                self.entries[..numeric_end].partition_point(|(existing, _)| {
                    array_index(existing).is_some_and(|n| n < index)
                })
            }
            None => self.entries.len(),
        };
        self.entries.insert(position, (key, value));
        None
    }

    /// Iterates over properties in ECMAScript own-property order.
    pub fn iter(&self) -> impl Iterator<Item = (&[u16], &Value)> + '_ {
        self.entries
            .iter()
            .map(|(key, value)| (key.as_slice(), value))
    }

    pub(crate) fn into_entries(self) -> Vec<(Vec<u16>, Value)> {
        self.entries
    }
}

/// Parses a complete strict JSON text from UTF-16 code units.
///
/// Whitespace is limited to space, tab, line feed and carriage return.
/// Unpaired surrogates are accepted inside strings. The returned error offset
/// is measured in UTF-16 code units.
pub fn parse(input: &[u16]) -> Result<Value, ParseError> {
    parse_limited(input, usize::MAX)
}

/// Bound the temporary tree during parsing, including values overwritten
/// by duplicate keys. The embedding API also limits the resulting graph.
pub(crate) fn parse_limited(input: &[u16], remaining: usize) -> Result<Value, ParseError> {
    let mut parser = Parser {
        input,
        position: 0,
        remaining,
    };
    parser.skip_whitespace();
    let value = parser.parse_value(0)?;
    parser.skip_whitespace();
    if parser.position != input.len() {
        return Err(ParseError::new(parser.position, TRAILING_CHARACTERS));
    }
    Ok(value)
}

/// Parses a complete strict JSON text from a UTF-8 string.
///
/// The input is converted to UTF-16 first; returned error offsets are still
/// measured in UTF-16 code units.
pub fn parse_utf8(text: &str) -> Result<Value, ParseError> {
    let code_units = text.encode_utf16().collect::<Vec<_>>();
    parse(&code_units)
}

/// Serializes a value as compact JSON.
///
/// The output contains no insignificant whitespace. Non-finite numbers become
/// `null`, negative zero becomes `0`, and unpaired surrogates are written as
/// lowercase `\uXXXX` escapes.
#[must_use]
pub fn stringify(value: &Value) -> String {
    enum Task<'a> {
        Value(&'a Value),
        String(&'a [u16]),
        Text(&'static str),
    }

    let mut output = String::new();
    let mut stack = vec![Task::Value(value)];
    while let Some(task) = stack.pop() {
        match task {
            Task::Text(text) => output.push_str(text),
            Task::String(string) => push_quoted_json_string(&mut output, string),
            Task::Value(value) => match value {
                Value::Null => output.push_str("null"),
                Value::Bool(true) => output.push_str("true"),
                Value::Bool(false) => output.push_str("false"),
                Value::Number(number) => push_json_number(&mut output, *number),
                Value::String(string) => push_quoted_json_string(&mut output, string),
                Value::Array(elements) => {
                    output.push('[');
                    stack.push(Task::Text("]"));
                    for (index, element) in elements.iter().enumerate().rev() {
                        stack.push(Task::Value(element));
                        if index > 0 {
                            stack.push(Task::Text(","));
                        }
                    }
                }
                Value::Object(object) => {
                    output.push('{');
                    stack.push(Task::Text("}"));
                    for (index, (key, value)) in object.entries.iter().enumerate().rev() {
                        stack.push(Task::Value(value));
                        stack.push(Task::Text(":"));
                        stack.push(Task::String(key));
                        if index > 0 {
                            stack.push(Task::Text(","));
                        }
                    }
                }
            },
        }
    }
    output
}

struct Parser<'a> {
    input: &'a [u16],
    position: usize,
    remaining: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u16> {
        self.input.get(self.position).copied()
    }

    fn error<T>(&self, offset: usize, message: &'static str) -> Result<T, ParseError> {
        Err(ParseError::new(offset, message))
    }

    fn skip_whitespace(&mut self) {
        while let Some(code_unit) = self.peek() {
            if matches!(code_unit, 0x0009 | 0x000a | 0x000d | 0x0020) {
                self.position += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Value, ParseError> {
        if self.remaining == 0 {
            return self.error(self.position, "value limit exceeded");
        }
        self.remaining -= 1;
        match self.peek() {
            None => self.error(self.input.len(), UNEXPECTED_END),
            Some(LEFT_BRACE) => self.parse_object(depth),
            Some(LEFT_BRACKET) => self.parse_array(depth),
            Some(QUOTE) => self.parse_string().map(Value::String),
            Some(LOWER_T) => self.parse_literal(b"true", Value::Bool(true)),
            Some(LOWER_F) => self.parse_literal(b"false", Value::Bool(false)),
            Some(LOWER_N) => self.parse_literal(b"null", Value::Null),
            Some(MINUS | ZERO..=NINE) => self.parse_number().map(Value::Number),
            Some(_) => self.error(self.position, UNEXPECTED_TOKEN),
        }
    }

    fn parse_literal(&mut self, literal: &[u8], value: Value) -> Result<Value, ParseError> {
        for &expected in literal {
            match self.peek() {
                Some(actual) if actual == u16::from(expected) => self.position += 1,
                Some(_) => return self.error(self.position, INVALID_LITERAL),
                None => return self.error(self.input.len(), UNEXPECTED_END),
            }
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<f64, ParseError> {
        let mut bytes = Vec::with_capacity(24);

        if self.peek() == Some(MINUS) {
            bytes.push(b'-');
            self.position += 1;
        }

        match self.peek() {
            Some(ZERO) => {
                bytes.push(b'0');
                self.position += 1;
                if self.peek().is_some_and(is_ascii_digit) {
                    return self.error(self.position, INVALID_NUMBER);
                }
            }
            Some(code_unit) if is_nonzero_digit(code_unit) => {
                bytes.push(code_unit as u8);
                self.position += 1;
                while let Some(code_unit) = self.peek().filter(|&c| is_ascii_digit(c)) {
                    bytes.push(code_unit as u8);
                    self.position += 1;
                }
            }
            _ => return self.error(self.position, INVALID_NUMBER),
        }

        if self.peek() == Some(DOT) {
            bytes.push(b'.');
            self.position += 1;
            if !self.peek().is_some_and(is_ascii_digit) {
                return self.error(self.position, INVALID_NUMBER);
            }
            while let Some(code_unit) = self.peek().filter(|&c| is_ascii_digit(c)) {
                bytes.push(code_unit as u8);
                self.position += 1;
            }
        }

        if matches!(self.peek(), Some(UPPER_E | LOWER_E)) {
            bytes.push(self.input[self.position] as u8);
            self.position += 1;
            if matches!(self.peek(), Some(MINUS | PLUS)) {
                bytes.push(self.input[self.position] as u8);
                self.position += 1;
            }
            if !self.peek().is_some_and(is_ascii_digit) {
                return self.error(self.position, INVALID_NUMBER);
            }
            while let Some(code_unit) = self.peek().filter(|&c| is_ascii_digit(c)) {
                bytes.push(code_unit as u8);
                self.position += 1;
            }
        }

        let text = core::str::from_utf8(&bytes).expect("JSON numbers are ASCII");
        text.parse::<f64>()
            .map_err(|_| ParseError::new(self.position, INVALID_NUMBER))
    }

    fn parse_string(&mut self) -> Result<Vec<u16>, ParseError> {
        debug_assert_eq!(self.peek(), Some(QUOTE));
        self.position += 1;

        let mut code_units = Vec::new();
        loop {
            let Some(code_unit) = self.peek() else {
                return self.error(self.input.len(), UNTERMINATED_STRING);
            };

            match code_unit {
                QUOTE => {
                    self.position += 1;
                    return Ok(code_units);
                }
                BACKSLASH => {
                    self.position += 1;
                    let Some(escaped) = self.peek() else {
                        return self.error(self.input.len(), UNTERMINATED_STRING);
                    };
                    let decoded = match escaped {
                        QUOTE => QUOTE,
                        BACKSLASH => BACKSLASH,
                        SOLIDUS => SOLIDUS,
                        LOWER_B => 0x0008,
                        LOWER_F => 0x000c,
                        LOWER_N => 0x000a,
                        LOWER_R => 0x000d,
                        LOWER_T => 0x0009,
                        LOWER_U => {
                            self.position += 1;
                            code_units.push(self.parse_unicode_escape()?);
                            continue;
                        }
                        _ => return self.error(self.position, INVALID_ESCAPE),
                    };
                    code_units.push(decoded);
                    self.position += 1;
                }
                0x0000..=0x001f => {
                    return self.error(self.position, CONTROL_CHARACTER_IN_STRING);
                }
                _ => {
                    code_units.push(code_unit);
                    self.position += 1;
                }
            }
        }
    }

    fn parse_unicode_escape(&mut self) -> Result<u16, ParseError> {
        let mut value = 0_u16;
        for _ in 0..4 {
            let Some(code_unit) = self.peek() else {
                return self.error(self.input.len(), INVALID_UNICODE_ESCAPE);
            };
            let Some(digit) = hex_value(code_unit) else {
                return self.error(self.position, INVALID_UNICODE_ESCAPE);
            };
            value = (value << 4) | u16::from(digit);
            self.position += 1;
        }
        Ok(value)
    }

    fn parse_array(&mut self, depth: usize) -> Result<Value, ParseError> {
        if depth >= MAX_NESTING_DEPTH {
            return self.error(self.position, NESTING_LIMIT_EXCEEDED);
        }
        debug_assert_eq!(self.peek(), Some(LEFT_BRACKET));
        self.position += 1;
        self.skip_whitespace();

        if self.peek() == Some(RIGHT_BRACKET) {
            self.position += 1;
            return Ok(Value::Array(Vec::new()));
        }

        let mut elements = Vec::new();
        loop {
            elements.push(self.parse_value(depth + 1)?);
            self.skip_whitespace();
            match self.peek() {
                Some(COMMA) => {
                    self.position += 1;
                    self.skip_whitespace();
                }
                Some(RIGHT_BRACKET) => {
                    self.position += 1;
                    return Ok(Value::Array(elements));
                }
                Some(_) => return self.error(self.position, EXPECTED_COMMA_OR_BRACKET),
                None => return self.error(self.input.len(), EXPECTED_COMMA_OR_BRACKET),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Value, ParseError> {
        if depth >= MAX_NESTING_DEPTH {
            return self.error(self.position, NESTING_LIMIT_EXCEEDED);
        }
        debug_assert_eq!(self.peek(), Some(LEFT_BRACE));
        self.position += 1;
        self.skip_whitespace();

        if self.peek() == Some(RIGHT_BRACE) {
            self.position += 1;
            return Ok(Value::Object(Object::new()));
        }

        // Avoid scanning and shifting all preceding keys for each member
        // of a wide object. Keep the first position and the last value.
        let mut members = std::collections::HashMap::new();
        loop {
            if self.peek() != Some(QUOTE) {
                return match self.peek() {
                    None => self.error(self.input.len(), EXPECTED_OBJECT_KEY),
                    Some(_) => self.error(self.position, EXPECTED_OBJECT_KEY),
                };
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.peek() != Some(COLON) {
                return match self.peek() {
                    None => self.error(self.input.len(), EXPECTED_COLON),
                    Some(_) => self.error(self.position, EXPECTED_COLON),
                };
            }
            self.position += 1;
            self.skip_whitespace();
            let value = self.parse_value(depth + 1)?;
            let position = members.len();
            members.entry(key).or_insert((position, Value::Null)).1 = value;
            self.skip_whitespace();

            match self.peek() {
                Some(COMMA) => {
                    self.position += 1;
                    self.skip_whitespace();
                }
                Some(RIGHT_BRACE) => {
                    self.position += 1;
                    let mut entries: Vec<_> = members.into_iter().collect();
                    entries.sort_unstable_by_key(|(key, (position, _))| {
                        (array_index(key).unwrap_or(u32::MAX), *position)
                    });
                    return Ok(Value::Object(Object {
                        entries: entries.into_iter().map(|(k, (_, v))| (k, v)).collect(),
                    }));
                }
                Some(_) => return self.error(self.position, EXPECTED_COMMA_OR_BRACE),
                None => return self.error(self.input.len(), EXPECTED_COMMA_OR_BRACE),
            }
        }
    }
}

fn is_ascii_digit(code_unit: u16) -> bool {
    (ZERO..=NINE).contains(&code_unit)
}

fn is_nonzero_digit(code_unit: u16) -> bool {
    (ZERO + 1..=NINE).contains(&code_unit)
}

fn hex_value(code_unit: u16) -> Option<u8> {
    match code_unit {
        ZERO..=NINE => Some((code_unit - ZERO) as u8),
        code_unit if (b'a' as u16..=b'f' as u16).contains(&code_unit) => {
            Some((code_unit - b'a' as u16 + 10) as u8)
        }
        code_unit if (b'A' as u16..=b'F' as u16).contains(&code_unit) => {
            Some((code_unit - b'A' as u16 + 10) as u8)
        }
        _ => None,
    }
}

fn array_index(key: &[u16]) -> Option<u32> {
    const MAX_ARRAY_INDEX: u64 = (1_u64 << 32) - 2;

    if key.is_empty() || (key.len() > 1 && key[0] == ZERO) {
        return None;
    }

    let mut value = 0_u64;
    for &code_unit in key {
        if !is_ascii_digit(code_unit) {
            return None;
        }
        value = value * 10 + u64::from(code_unit - ZERO);
        if value > MAX_ARRAY_INDEX {
            return None;
        }
    }
    Some(value as u32)
}

pub(crate) fn push_json_number(output: &mut String, number: f64) {
    if number.is_finite() {
        output.push_str(&crate::number_format::to_string(number));
    } else {
        output.push_str("null");
    }
}

fn push_quoted_json_string(output: &mut String, code_units: &[u16]) {
    push_quoted_json_string_limited(output, code_units, usize::MAX);
}

/// Stop during escaping if the JSON byte budget is exhausted. The caller
/// discards the partial output on failure.
pub(crate) fn push_quoted_json_string_limited(
    output: &mut String,
    code_units: &[u16],
    limit: usize,
) -> bool {
    if limit.saturating_sub(output.len()) < code_units.len() + 2 {
        return false;
    }
    output.push('"');
    let mut index = 0;
    while index < code_units.len() {
        if output.len() >= limit {
            return false;
        }
        let code_unit = code_units[index];
        if code_unit <= 0x00ff {
            match code_unit {
                0x0008 => output.push_str("\\b"),
                0x0009 => output.push_str("\\t"),
                0x000a => output.push_str("\\n"),
                0x000c => output.push_str("\\f"),
                0x000d => output.push_str("\\r"),
                QUOTE => output.push_str("\\\""),
                BACKSLASH => output.push_str("\\\\"),
                0x0000..=0x001f => {
                    output.push_str("\\u00");
                    push_hex_byte(output, code_unit as u8);
                }
                _ => output.push(char::from(code_unit as u8)),
            }
            index += 1;
            continue;
        }

        if is_high_surrogate(code_unit)
            && index + 1 < code_units.len()
            && is_low_surrogate(code_units[index + 1])
        {
            let low = code_units[index + 1];
            let scalar =
                0x1_0000 + ((u32::from(code_unit) - 0xd800) << 10) + (u32::from(low) - 0xdc00);
            output.push(char::from_u32(scalar).expect("surrogate pair forms a scalar value"));
            index += 2;
        } else if is_surrogate(code_unit) {
            output.push_str("\\u");
            push_hex_u16(output, code_unit);
            index += 1;
        } else {
            output.push(
                char::from_u32(u32::from(code_unit)).expect("BMP code unit is a scalar value"),
            );
            index += 1;
        }
    }
    if output.len() >= limit {
        return false;
    }
    output.push('"');
    true
}

fn is_high_surrogate(code_unit: u16) -> bool {
    (0xd800..=0xdbff).contains(&code_unit)
}

fn is_low_surrogate(code_unit: u16) -> bool {
    (0xdc00..=0xdfff).contains(&code_unit)
}

fn is_surrogate(code_unit: u16) -> bool {
    (0xd800..=0xdfff).contains(&code_unit)
}

fn push_hex_byte(output: &mut String, byte: u8) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    output.push(char::from(HEX[usize::from(byte >> 4)]));
    output.push(char::from(HEX[usize::from(byte & 0x0f)]));
}

fn push_hex_u16(output: &mut String, value: u16) {
    push_hex_byte(output, (value >> 8) as u8);
    push_hex_byte(output, value as u8);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn parse_ok(text: &str) -> Value {
        parse_utf8(text).expect("input is valid JSON")
    }

    fn parse_error(text: &str) -> ParseError {
        parse_utf8(text).expect_err("input is invalid JSON")
    }

    fn stringify_text(text: &str) -> String {
        stringify(&parse_ok(text))
    }

    #[test]
    fn bounded_escaping_counts_utf8_bytes_and_existing_output() {
        let units = [0xd800, 0, 0xd83d, 0xde00, 0x22];
        let expected = format!("[{}", stringify(&Value::String(units.to_vec())));
        let mut out = String::from("[");
        assert!(push_quoted_json_string_limited(
            &mut out,
            &units,
            expected.len()
        ));
        assert_eq!(out, expected);
        let mut out = String::from("[");
        assert!(!push_quoted_json_string_limited(
            &mut out,
            &units,
            expected.len() - 1
        ));
    }

    #[test]
    fn parses_every_primitive() {
        assert_eq!(parse_ok("null"), Value::Null);
        assert_eq!(parse_ok("true"), Value::Bool(true));
        assert_eq!(parse_ok("false"), Value::Bool(false));
        assert_eq!(parse_ok("0"), Value::Number(0.0));
        assert_eq!(parse_ok("-1.5e2"), Value::Number(-150.0));
        assert_eq!(parse_ok(r#""text""#), Value::String(utf16("text")));
    }

    #[test]
    fn negative_zero_keeps_its_sign() {
        for text in ["-0", "-0.0", "-0e0", "-0E+10"] {
            let Value::Number(number) = parse_ok(text) else {
                panic!("expected a number");
            };
            assert_eq!(number, 0.0);
            assert!(number.is_sign_negative(), "{text}");
            assert_eq!(stringify(&Value::Number(number)), "0");
        }
    }

    #[test]
    fn parses_overflow_and_underflow_like_javascript() {
        assert_eq!(parse_ok("1e400"), Value::Number(f64::INFINITY));
        assert_eq!(parse_ok("-1e400"), Value::Number(f64::NEG_INFINITY));
        assert_eq!(parse_ok("1e-400"), Value::Number(0.0));
        assert_eq!(parse_ok("5e-324"), Value::Number(5e-324));
        assert_eq!(stringify(&parse_ok("1e400")), "null");
    }

    #[test]
    fn accepts_json_whitespace_only() {
        assert_eq!(parse_ok(" \t\r\n[ \t\r\n1 \t\r\n] \t\r\n"), parse_ok("[1]"));
        for text in [
            "\u{000b}null",
            "\u{000c}null",
            "\u{00a0}null",
            "\u{2028}null",
        ] {
            assert_eq!(parse_error(text).offset(), 0);
        }
    }

    #[test]
    fn string_escapes_are_decoded_and_reencoded() {
        let value = parse_ok(r#""\"\\\/\b\f\n\r\t\u0041\u00e9\u20ac\ud83d\ude00""#);
        assert_eq!(
            value,
            Value::String(vec![
                0x0022, 0x005c, 0x002f, 0x0008, 0x000c, 0x000a, 0x000d, 0x0009, 0x0041, 0x00e9,
                0x20ac, 0xd83d, 0xde00,
            ])
        );
        assert_eq!(stringify(&value), "\"\\\"\\\\/\\b\\f\\n\\r\\tAé€😀\"");
    }

    #[test]
    fn unpaired_surrogates_survive_and_are_escaped() {
        let high = parse_ok(r#""\ud800""#);
        assert_eq!(high, Value::String(vec![0xd800]));
        assert_eq!(stringify(&high), r#""\ud800""#);

        let low = parse_ok(r#""\udc00""#);
        assert_eq!(low, Value::String(vec![0xdc00]));
        assert_eq!(stringify(&low), r#""\udc00""#);

        let reversed = parse_ok(r#""\udc00\ud800""#);
        assert_eq!(reversed, Value::String(vec![0xdc00, 0xd800]));
        assert_eq!(stringify(&reversed), r#""\udc00\ud800""#);

        let doubled = parse_ok(r#""\ud800\ud800""#);
        assert_eq!(doubled, Value::String(vec![0xd800, 0xd800]));
        assert_eq!(stringify(&doubled), r#""\ud800\ud800""#);
    }

    #[test]
    fn raw_surrogates_and_scalars_are_preserved() {
        let raw_high = [QUOTE, 0xd800, QUOTE];
        assert_eq!(parse(&raw_high), Ok(Value::String(vec![0xd800])));
        assert_eq!(stringify(&Value::String(vec![0xd800])), r#""\ud800""#);

        let raw_pair = [QUOTE, 0xd83d, 0xde00, QUOTE];
        assert_eq!(parse(&raw_pair), Ok(Value::String(vec![0xd83d, 0xde00])));
        assert_eq!(stringify(&Value::String(vec![0xd83d, 0xde00])), "\"😀\"");

        let scalar = [QUOTE, 0x20ac, QUOTE];
        assert_eq!(parse(&scalar), Ok(Value::String(vec![0x20ac])));
        assert_eq!(stringify(&Value::String(vec![0x20ac])), "\"€\"");
    }

    #[test]
    fn control_characters_must_be_escaped() {
        let error = parse(&[QUOTE, 0x0000, QUOTE]).expect_err("raw NUL is invalid");
        assert_eq!(error.offset(), 1);
        assert_eq!(error.message(), CONTROL_CHARACTER_IN_STRING);

        let error = parse(&[QUOTE, 0x001f, QUOTE]).expect_err("raw control is invalid");
        assert_eq!(error.offset(), 1);

        assert_eq!(
            parse_ok(r#""\u0000\u001f""#),
            Value::String(vec![0x0000, 0x001f])
        );
    }

    #[test]
    fn string_serialization_matches_jsc_escaping() {
        let value = Value::String(vec![
            QUOTE, BACKSLASH, 0x002f, 0x0008, 0x000c, 0x000a, 0x000d, 0x0009, 0x0000, 0x001f,
            0x007f, 0x0080, 0x00ff,
        ]);
        assert_eq!(
            stringify(&value),
            "\"\\\"\\\\/\\b\\f\\n\\r\\t\\u0000\\u001f\u{007f}\u{0080}ÿ\""
        );
    }

    #[test]
    fn rejects_invalid_escapes_with_their_offsets() {
        assert_eq!(parse_error(r#""\x""#).offset(), 2);
        assert_eq!(parse_error(r#""\x""#).message(), INVALID_ESCAPE);
        assert_eq!(parse_error(r#""\u12g4""#).offset(), 5);
        assert_eq!(parse_error(r#""\u12g4""#).message(), INVALID_UNICODE_ESCAPE);
        assert_eq!(parse_error(r#""\u12""#).offset(), 5);
        assert_eq!(parse_error(r#""abc"#).offset(), 4);
        assert_eq!(parse_error(r#""abc"#).message(), UNTERMINATED_STRING);
        assert_eq!(
            parse(&[QUOTE, BACKSLASH])
                .expect_err("truncated escape")
                .offset(),
            2
        );
    }

    #[test]
    fn reports_syntax_error_offsets() {
        let cases = [
            ("", 0, UNEXPECTED_END),
            (" ", 1, UNEXPECTED_END),
            ("01", 1, INVALID_NUMBER),
            ("1.", 2, INVALID_NUMBER),
            ("1e", 2, INVALID_NUMBER),
            ("-", 1, INVALID_NUMBER),
            ("[1,]", 3, UNEXPECTED_TOKEN),
            ("[1,,2]", 3, UNEXPECTED_TOKEN),
            (r#"{"a":1,}"#, 7, EXPECTED_OBJECT_KEY),
            ("{a:1}", 1, EXPECTED_OBJECT_KEY),
            (r#"{"a" 1}"#, 5, EXPECTED_COLON),
            ("tru", 3, UNEXPECTED_END),
            ("truex", 4, TRAILING_CHARACTERS),
            ("nullx", 4, TRAILING_CHARACTERS),
            ("[1]x", 3, TRAILING_CHARACTERS),
            ("}", 0, UNEXPECTED_TOKEN),
            ("[", 1, UNEXPECTED_END),
            (r#"{"a":}"#, 5, UNEXPECTED_TOKEN),
            ("[1 2]", 3, EXPECTED_COMMA_OR_BRACKET),
            (r#"{"a":1 "b":2}"#, 7, EXPECTED_COMMA_OR_BRACE),
        ];

        for (text, offset, message) in cases {
            let error = parse_error(text);
            assert_eq!(error.offset(), offset, "{text}");
            assert_eq!(error.message(), message, "{text}");
            assert_eq!(error.to_string(), format!("{message} at offset {offset}"));
        }
    }

    #[test]
    fn rejects_non_json_tokens() {
        for text in ["NaN", "Infinity", "+1", ".1", "'x'", "undefined"] {
            assert!(parse_utf8(text).is_err(), "{text}");
        }
    }

    #[test]
    fn enforces_the_nesting_limit_at_the_offending_bracket() {
        let allowed = format!(
            "{}1{}",
            "[".repeat(MAX_NESTING_DEPTH),
            "]".repeat(MAX_NESTING_DEPTH)
        );
        assert!(parse_utf8(&allowed).is_ok());

        let too_deep = "[".repeat(MAX_NESTING_DEPTH + 1);
        let error = parse_utf8(&too_deep).expect_err("too much nesting");
        assert_eq!(error.offset(), MAX_NESTING_DEPTH);
        assert_eq!(error.message(), NESTING_LIMIT_EXCEEDED);

        let nested_objects = format!(
            "{}1{}",
            "{\"a\":".repeat(MAX_NESTING_DEPTH),
            "}".repeat(MAX_NESTING_DEPTH)
        );
        assert!(parse_utf8(&nested_objects).is_ok());
    }

    #[test]
    fn duplicate_keys_keep_the_first_position_and_last_value() {
        assert_eq!(stringify_text(r#"{"a":1,"b":2,"a":3}"#), r#"{"a":3,"b":2}"#);
        assert_eq!(
            stringify_text(r#"{"2":"a","1":"b","2":"c"}"#),
            r#"{"1":"b","2":"c"}"#
        );
        assert_eq!(stringify_text(r#"{"a":1,"a":2,"b":3}"#), r#"{"a":2,"b":3}"#);
    }

    #[test]
    fn object_keys_follow_ecmascript_order() {
        assert_eq!(stringify_text(r#"{"b":1,"a":2}"#), r#"{"b":1,"a":2}"#);
        assert_eq!(
            stringify_text(r#"{"4294967294":1,"0":2,"4294967295":3,"00":4}"#),
            r#"{"0":2,"4294967294":1,"4294967295":3,"00":4}"#
        );
        assert_eq!(
            stringify_text(r#"{"1":1,"01":2,"1.0":3}"#),
            r#"{"1":1,"01":2,"1.0":3}"#
        );
        assert_eq!(
            stringify_text(r#"{"a":1,"2":2,"b":3,"1":4}"#),
            r#"{"1":4,"2":2,"a":1,"b":3}"#
        );
        assert_eq!(
            stringify_text(r#"{"a":1,"01":2,"a":3,"1":4}"#),
            r#"{"1":4,"a":3,"01":2}"#
        );
        assert_eq!(
            stringify_text(r#"{"__proto__":1,"a":2}"#),
            r#"{"__proto__":1,"a":2}"#
        );
    }

    #[test]
    fn object_insertion_uses_property_order() {
        let mut object = Object::new();
        assert_eq!(object.insert(utf16("b"), Value::Number(1.0)), None);
        assert_eq!(object.insert(utf16("2"), Value::Number(2.0)), None);
        assert_eq!(object.insert(utf16("a"), Value::Number(3.0)), None);
        assert_eq!(object.insert(utf16("1"), Value::Number(4.0)), None);
        assert_eq!(
            object.insert(utf16("b"), Value::Number(5.0)),
            Some(Value::Number(1.0))
        );

        assert_eq!(
            stringify(&Value::Object(object.clone())),
            r#"{"1":4,"2":2,"b":5,"a":3}"#
        );
        assert_eq!(object.len(), 4);
        assert!(!object.is_empty());
        assert_eq!(object.get(&utf16("a")), Some(&Value::Number(3.0)));
        assert_eq!(object.get(&utf16("missing")), None);
        *object.get_mut(&utf16("a")).expect("property exists") = Value::Null;
        assert_eq!(object.get(&utf16("a")), Some(&Value::Null));
    }

    #[test]
    fn serializes_compact_json() {
        assert_eq!(
            stringify_text(" { \"a\" : [ 1 , true , null , { \"b\" : \"c\" } ] } "),
            r#"{"a":[1,true,null,{"b":"c"}]}"#
        );
        assert_eq!(stringify_text("[]"), "[]");
        assert_eq!(stringify_text("{}"), "{}");
    }

    #[test]
    fn number_serialization_matches_jsc() {
        let cases = [
            (0.0, "0"),
            (-0.0, "0"),
            (1.0, "1"),
            (1.5, "1.5"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (
                123_456_789_012_345_678_901_234_567_890.0,
                "1.2345678901234568e+29",
            ),
            (1_268_558_705_817_303.2, "1268558705817303.2"),
        ];

        for (number, expected) in cases {
            assert_eq!(stringify(&Value::Number(number)), expected);
        }

        assert_eq!(stringify(&Value::Number(f64::NAN)), "null");
        assert_eq!(stringify(&Value::Number(f64::INFINITY)), "null");
        assert_eq!(stringify(&Value::Number(f64::NEG_INFINITY)), "null");
    }

    #[test]
    fn parse_stringify_round_trip() {
        let inputs = [
            "null",
            "true",
            "-0",
            "1.25e-7",
            r#""line\nfeed""#,
            r#""\ud800""#,
            r#"[1,2,{"x":[true,false,null]}]"#,
            r#"{"2":1,"1":2,"b":3,"a":4}"#,
        ];

        for input in inputs {
            let value = parse_ok(input);
            let serialized = stringify(&value);
            assert_eq!(parse_ok(&serialized), value, "{input}");
        }
    }

    #[test]
    fn error_implements_std_error() {
        fn assert_error<T: std::error::Error>(_: &T) {}
        let error = parse_error("");
        assert_error(&error);
        assert_eq!(error.offset(), 0);
        assert_eq!(error.message(), UNEXPECTED_END);
    }
}
