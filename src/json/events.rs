// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// This file adapts WebKit code:
//
//   Source/JavaScriptCore/runtime/LiteralParser.h
//   Source/JavaScriptCore/runtime/LiteralParser.cpp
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

//! An event-driven strict JSON parser with JavaScriptCore's syntax errors.
//!
//! [`parse_with`] follows the token and state structure of
//! `JSC::LiteralParser::parse`, the parser JavaScriptCore falls back to when
//! its recursive fast path runs out of stack. It keeps its own stack in the
//! heap, so nesting depth is limited only by memory, as it is natively for
//! `JSON.parse`. It reports each parsed value to a [`Sink`] instead of building
//! a tree, which lets the interpreter create heap objects directly without a
//! deep intermediate structure that would recurse when dropped.
//!
//! The failure message is the text JavaScriptCore puts in its `SyntaxError`:
//! the lexer's message if the offending token was malformed, otherwise the
//! parser's, otherwise "Unable to parse JSON string". The module-level
//! [`parse`](super::parse) keeps its own offsets and messages.

use super::{BACKSLASH, DOT, MINUS, QUOTE, ZERO, hex_value, is_ascii_digit};

/// A scalar JSON value reported to a [`Sink`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Leaf<'a> {
    Null,
    Bool(bool),
    Number(f64),
    String(&'a [u16]),
}

/// Receives the parse as a flat sequence of events in document order. A
/// member's [`key`](Self::key) precedes its value, and a duplicate key is the
/// sink's to resolve.
pub(crate) trait Sink {
    type Error;

    fn source_range(&mut self, _range: std::ops::Range<usize>) {}
    fn leaf(&mut self, leaf: Leaf<'_>) -> Result<(), Self::Error>;
    fn begin_array(&mut self) -> Result<(), Self::Error>;
    fn end_array(&mut self) -> Result<(), Self::Error>;
    fn begin_object(&mut self) -> Result<(), Self::Error>;
    fn key(&mut self, key: &[u16]) -> Result<(), Self::Error>;
    fn end_object(&mut self) -> Result<(), Self::Error>;
}

/// Why [`parse_with`] stopped.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure<E> {
    /// The complete `SyntaxError` message, "JSON Parse error: ..." included.
    Syntax(String),
    /// The sink refused an event.
    Sink(E),
}

impl<E> From<E> for Failure<E> {
    fn from(error: E) -> Self {
        Self::Sink(error)
    }
}

/// The longest identifier an error message quotes before an ellipsis.
const MAX_QUOTED_IDENTIFIER: usize = 200;

#[derive(Debug, PartialEq)]
enum Token {
    LeftBracket,
    RightBracket,
    LeftBrace,
    RightBrace,
    Colon,
    LeftParen,
    RightParen,
    Comma,
    Dot,
    Assign,
    Semicolon,
    String,
    Identifier {
        start: usize,
        length: usize,
    },
    Number(f64),
    True,
    False,
    Null,
    End,
    /// A malformed token and the lexer's message for it.
    Error(String),
}

struct Lexer<'a> {
    input: &'a [u16],
    position: usize,
    start: usize,
    /// The decoded text of the latest [`Token::String`].
    string: Vec<u16>,
}

fn is_identifier_unit(unit: u16) -> bool {
    matches!(unit, 0x30..=0x39 | 0x41..=0x5a | 0x61..=0x7a | 0x5f | 0x24 | 0x200c | 0x200d)
}

fn lossy(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

impl<'a> Lexer<'a> {
    fn next(&mut self) -> Token {
        let input = self.input;
        while input
            .get(self.position)
            .is_some_and(|&unit| matches!(unit, 0x09 | 0x0a | 0x0d | 0x20))
        {
            self.position += 1;
        }
        self.start = self.position;
        let Some(&unit) = input.get(self.position) else {
            return Token::End;
        };
        let punctuation = match unit {
            0x5b => Some(Token::LeftBracket),
            0x5d => Some(Token::RightBracket),
            0x7b => Some(Token::LeftBrace),
            0x7d => Some(Token::RightBrace),
            0x3a => Some(Token::Colon),
            0x28 => Some(Token::LeftParen),
            0x29 => Some(Token::RightParen),
            0x2c => Some(Token::Comma),
            0x2e => Some(Token::Dot),
            0x3d => Some(Token::Assign),
            0x3b => Some(Token::Semicolon),
            _ => None,
        };
        if let Some(token) = punctuation {
            self.position += 1;
            return token;
        }
        match unit {
            QUOTE => self.string(),
            0x27 => Token::Error("Single quotes (') are not allowed in JSON".into()),
            MINUS | 0x30..=0x39 => self.number(),
            0x74 if self.literal(b"true") => Token::True,
            0x66 if self.literal(b"false") => Token::False,
            0x6e if self.literal(b"null") => Token::Null,
            0x41..=0x5a | 0x61..=0x7a | 0x5f | 0x24 => {
                let start = self.position;
                while input
                    .get(self.position)
                    .copied()
                    .is_some_and(is_identifier_unit)
                {
                    self.position += 1;
                }
                Token::Identifier {
                    start,
                    length: self.position - start,
                }
            }
            _ => Token::Error(format!("Unrecognized token '{}'", lossy(&[unit]))),
        }
    }

    /// Consumes `literal` if the input continues with it.
    fn literal(&mut self, literal: &[u8]) -> bool {
        let rest = &self.input[self.position..];
        if rest.len() >= literal.len() && rest.iter().zip(literal).all(|(&a, &b)| a == u16::from(b))
        {
            self.position += literal.len();
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Token {
        let input = self.input;
        self.string.clear();
        self.position += 1;
        loop {
            let Some(&unit) = input.get(self.position) else {
                return Token::Error("Unterminated string".into());
            };
            match unit {
                QUOTE => {
                    self.position += 1;
                    return Token::String;
                }
                BACKSLASH => {
                    let Some(&escaped) = input.get(self.position + 1) else {
                        return Token::Error("Unterminated string".into());
                    };
                    let decoded = match escaped {
                        0x22 => 0x22,
                        0x5c => 0x5c,
                        0x2f => 0x2f,
                        0x62 => 0x08,
                        0x66 => 0x0c,
                        0x6e => 0x0a,
                        0x72 => 0x0d,
                        0x74 => 0x09,
                        0x75 => {
                            let digits = input.get(self.position + 2..self.position + 6);
                            let value = digits.and_then(|digits| {
                                digits.iter().try_fold(0_u16, |value, &digit| {
                                    hex_value(digit).map(|d| (value << 4) | u16::from(d))
                                })
                            });
                            let Some(value) = value else {
                                return Token::Error(if digits.is_none() {
                                    "\\u must be followed by 4 hex digits".into()
                                } else {
                                    format!(
                                        "\"\\{}\" is not a valid unicode escape",
                                        lossy(&input[self.position + 1..self.position + 6])
                                    )
                                });
                            };
                            self.string.push(value);
                            self.position += 6;
                            continue;
                        }
                        other => {
                            return Token::Error(format!(
                                "Invalid escape character {}",
                                lossy(&[other])
                            ));
                        }
                    };
                    self.string.push(decoded);
                    self.position += 2;
                }
                // Control characters cannot appear in a string unescaped.
                0x00..=0x1f => return Token::Error("Unterminated string".into()),
                _ => {
                    // Copy the whole run up to the next quote, escape or control.
                    let rest = &input[self.position..];
                    let run = rest
                        .iter()
                        .position(|&unit| matches!(unit, QUOTE | BACKSLASH | 0x00..=0x1f))
                        .unwrap_or(rest.len());
                    self.string.extend_from_slice(&rest[..run]);
                    self.position += run;
                }
            }
        }
    }

    /// `-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][+-]?[0-9]+)?`, the longest such
    /// prefix: anything after it is the next token, as in JavaScriptCore. A
    /// point without digits is an error of its own, an incomplete exponent is
    /// not.
    fn number(&mut self) -> Token {
        let input = self.input;
        let start = self.position;
        let digit = |position: usize| input.get(position).copied().is_some_and(is_ascii_digit);
        let mut end = start;
        if input.get(end) == Some(&MINUS) {
            end += 1;
        }
        if !digit(end) {
            return Token::Error("Invalid number".into());
        }
        if input[end] == ZERO {
            end += 1;
        } else {
            while digit(end) {
                end += 1;
            }
        }
        if input.get(end) == Some(&DOT) {
            if !digit(end + 1) {
                return Token::Error("Invalid digits after decimal point".into());
            }
            end += 1;
            while digit(end) {
                end += 1;
            }
        }
        if matches!(input.get(end), Some(0x45 | 0x65)) {
            let mut exponent = end + 1;
            if matches!(input.get(exponent), Some(0x2b | 0x2d)) {
                exponent += 1;
            }
            if digit(exponent) {
                while digit(exponent) {
                    exponent += 1;
                }
                end = exponent;
            }
        }
        self.position = end;
        if let Some(number) = small_integer(&input[start..end]) {
            return Token::Number(number);
        }
        // The scan above admits only ASCII, so each unit is one byte.
        let units = &input[start..end];
        let mut short = [0_u8; 32];
        let long;
        let bytes: &[u8] = match short.get_mut(..units.len()) {
            Some(short) => {
                for (byte, &unit) in short.iter_mut().zip(units) {
                    *byte = unit as u8;
                }
                short
            }
            None => {
                long = units.iter().map(|&unit| unit as u8).collect::<Vec<_>>();
                &long
            }
        };
        let number = std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.parse().ok());
        Token::Number(number.expect("a JSON number is a float literal"))
    }
}

/// An integer of at most 15 digits, which a double holds exactly. The sign is
/// applied last, so that `-0` stays negative.
fn small_integer(text: &[u16]) -> Option<f64> {
    let (negative, digits) = match text.split_first() {
        Some((&MINUS, digits)) => (true, digits),
        _ => (false, text),
    };
    if digits.len() > 15 {
        return None;
    }
    let value = digits.iter().try_fold(0_u64, |value, &unit| {
        is_ascii_digit(unit).then(|| value * 10 + u64::from(unit - ZERO))
    })? as f64;
    Some(if negative { -value } else { value })
}

#[derive(Clone, Copy, PartialEq)]
enum Container {
    Array,
    Object,
}

const PREFIX: &str = "JSON Parse error: ";

fn syntax<E>(token: &Token, parse_message: Option<&str>) -> Failure<E> {
    let message = match token {
        Token::Error(message) => message.as_str(),
        _ => parse_message.unwrap_or("Unable to parse JSON string"),
    };
    Failure::Syntax(format!("{PREFIX}{message}"))
}

fn value_error<E>(input: &[u16], token: Token) -> Failure<E> {
    match token {
        Token::Identifier { start, length } => {
            let shown = length.min(MAX_QUOTED_IDENTIFIER);
            let ellipsis = if shown == length { "" } else { "..." };
            let message = format!(
                "Unexpected identifier \"{}{ellipsis}\"",
                lossy(&input[start..start + shown])
            );
            syntax(&token, Some(&message))
        }
        _ => {
            let message = match token {
                Token::RightBracket => "Unexpected token ']'",
                Token::RightBrace => "Unexpected token '}'",
                Token::Colon => "Unexpected token ':'",
                Token::LeftParen => "Unexpected token '('",
                Token::RightParen => "Unexpected token ')'",
                Token::Comma => "Unexpected token ','",
                Token::Dot => "Unexpected token '.'",
                Token::Assign => "Unexpected token '='",
                Token::Semicolon => "Unexpected token ';'",
                Token::End => "Unexpected EOF",
                _ => "Could not parse value expression",
            };
            syntax(&token, Some(message))
        }
    }
}

/// Validate one primitive token for raw JSON without converting it back
/// to a string. The caller checks leading and trailing whitespace.
pub(crate) fn validate_primitive(input: &[u16]) -> Result<(), String> {
    let mut lexer = Lexer {
        input,
        position: 0,
        start: 0,
        string: Vec::new(),
    };
    match lexer.next() {
        Token::String | Token::Number(_) | Token::True | Token::False | Token::Null => {
            if lexer.next() == Token::End {
                Ok(())
            } else {
                Err(format!("{PREFIX}Unexpected content at end of JSON literal"))
            }
        }
        token => match value_error::<std::convert::Infallible>(input, token) {
            Failure::Syntax(message) => Err(message),
            Failure::Sink(never) => match never {},
        },
    }
}

/// Parses a complete strict JSON text, reporting it to `sink`.
pub(crate) fn parse_with<S: Sink>(input: &[u16], sink: &mut S) -> Result<(), Failure<S::Error>> {
    let mut lexer = Lexer {
        input,
        position: 0,
        start: 0,
        string: Vec::new(),
    };
    let mut token = lexer.next();
    let mut stack: Vec<Container> = Vec::new();
    loop {
        // Only values have source ranges. Property names and surrounding
        // whitespace never belong to the token passed to a reviver.
        if matches!(
            token,
            Token::String | Token::Number(_) | Token::True | Token::False | Token::Null
        ) {
            sink.source_range(lexer.start..lexer.position);
        }
        // `token` starts a value.
        let mut completed = true;
        match token {
            Token::LeftBracket => {
                sink.begin_array()?;
                token = lexer.next();
                if token == Token::RightBracket {
                    sink.end_array()?;
                    token = lexer.next();
                } else {
                    stack.push(Container::Array);
                    completed = false;
                }
            }
            Token::LeftBrace => {
                sink.begin_object()?;
                token = lexer.next();
                match token {
                    Token::String => {
                        sink.key(&lexer.string)?;
                        token = lexer.next();
                        if token != Token::Colon {
                            return Err(syntax(
                                &token,
                                Some("Expected ':' before value in object property definition"),
                            ));
                        }
                        token = lexer.next();
                        stack.push(Container::Object);
                        completed = false;
                    }
                    Token::RightBrace => {
                        sink.end_object()?;
                        token = lexer.next();
                    }
                    _ => return Err(syntax(&token, Some("Expected '}'"))),
                }
            }
            Token::String => {
                sink.leaf(Leaf::String(&lexer.string))?;
                token = lexer.next();
            }
            Token::Number(number) => {
                sink.leaf(Leaf::Number(number))?;
                token = lexer.next();
            }
            Token::True | Token::False => {
                sink.leaf(Leaf::Bool(token == Token::True))?;
                token = lexer.next();
            }
            Token::Null => {
                sink.leaf(Leaf::Null)?;
                token = lexer.next();
            }
            token => return Err(value_error(input, token)),
        }
        if !completed {
            continue;
        }
        // A value is complete: close containers until one wants another.
        loop {
            match stack.last() {
                None => {
                    return if token == Token::End {
                        Ok(())
                    } else {
                        Err(syntax(&token, None))
                    };
                }
                Some(Container::Array) => match token {
                    Token::Comma => {
                        token = lexer.next();
                        if token == Token::RightBracket {
                            return Err(syntax(
                                &token,
                                Some("Unexpected comma at the end of array expression"),
                            ));
                        }
                        break;
                    }
                    Token::RightBracket => {
                        sink.end_array()?;
                        stack.pop();
                        token = lexer.next();
                    }
                    _ => return Err(syntax(&token, Some("Expected ']'"))),
                },
                Some(Container::Object) => match token {
                    Token::Comma => {
                        token = lexer.next();
                        if token != Token::String {
                            return Err(syntax(
                                &token,
                                Some("Property name must be a string literal"),
                            ));
                        }
                        sink.key(&lexer.string)?;
                        token = lexer.next();
                        if token != Token::Colon {
                            return Err(syntax(
                                &token,
                                Some("Expected ':' before value in object property definition"),
                            ));
                        }
                        token = lexer.next();
                        break;
                    }
                    Token::RightBrace => {
                        sink.end_object()?;
                        stack.pop();
                        token = lexer.next();
                    }
                    _ => return Err(syntax(&token, Some("Expected '}'"))),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{Object, Value, parse};

    /// Builds the tree [`parse`] would, from events.
    #[derive(Default)]
    struct Tree {
        open: Vec<(Value, Option<Vec<u16>>)>,
        done: Option<Value>,
    }

    impl Tree {
        fn put(&mut self, value: Value) {
            match self.open.last_mut() {
                None => self.done = Some(value),
                Some((Value::Array(elements), _)) => elements.push(value),
                Some((Value::Object(object), key)) => {
                    object.insert(key.take().expect("a key precedes a value"), value);
                }
                Some(_) => unreachable!(),
            }
        }
    }

    impl Sink for Tree {
        type Error = std::convert::Infallible;

        fn leaf(&mut self, leaf: Leaf<'_>) -> Result<(), Self::Error> {
            self.put(match leaf {
                Leaf::Null => Value::Null,
                Leaf::Bool(value) => Value::Bool(value),
                Leaf::Number(value) => Value::Number(value),
                Leaf::String(units) => Value::String(units.to_vec()),
            });
            Ok(())
        }

        fn begin_array(&mut self) -> Result<(), Self::Error> {
            self.open.push((Value::Array(Vec::new()), None));
            Ok(())
        }

        fn end_array(&mut self) -> Result<(), Self::Error> {
            let (value, _) = self.open.pop().unwrap();
            self.put(value);
            Ok(())
        }

        fn begin_object(&mut self) -> Result<(), Self::Error> {
            self.open.push((Value::Object(Object::new()), None));
            Ok(())
        }

        fn key(&mut self, key: &[u16]) -> Result<(), Self::Error> {
            self.open.last_mut().unwrap().1 = Some(key.to_vec());
            Ok(())
        }

        fn end_object(&mut self) -> Result<(), Self::Error> {
            self.end_array()
        }
    }

    fn units(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    fn events(input: &[u16]) -> Result<Value, String> {
        let mut tree = Tree::default();
        match parse_with(input, &mut tree) {
            Ok(()) => Ok(tree.done.expect("a value was parsed")),
            Err(Failure::Syntax(message)) => Err(message),
            Err(Failure::Sink(never)) => match never {},
        }
    }

    /// Each message was produced by JavaScriptCore's own `JSON.parse` in the
    /// pinned revision.
    #[test]
    fn syntax_errors_carry_the_messages_of_javascriptcore() {
        let cases: &[(&str, Option<&str>)] = &[
            ("", Some("JSON Parse error: Unexpected EOF")),
            (" ", Some("JSON Parse error: Unexpected EOF")),
            ("{", Some("JSON Parse error: Expected '}'")),
            ("}", Some("JSON Parse error: Unexpected token '}'")),
            ("[", Some("JSON Parse error: Unexpected EOF")),
            ("]", Some("JSON Parse error: Unexpected token ']'")),
            ("[1,", Some("JSON Parse error: Unexpected EOF")),
            (
                "[1,]",
                Some("JSON Parse error: Unexpected comma at the end of array expression"),
            ),
            ("[,1]", Some("JSON Parse error: Unexpected token ','")),
            ("[1 2]", Some("JSON Parse error: Expected ']'")),
            ("[1;2]", Some("JSON Parse error: Expected ']'")),
            ("[1}", Some("JSON Parse error: Expected ']'")),
            (
                "{\"a\"",
                Some("JSON Parse error: Expected ':' before value in object property definition"),
            ),
            ("{\"a\":", Some("JSON Parse error: Unexpected EOF")),
            ("{\"a\":1", Some("JSON Parse error: Expected '}'")),
            (
                "{\"a\":1,",
                Some("JSON Parse error: Property name must be a string literal"),
            ),
            (
                "{\"a\":1,}",
                Some("JSON Parse error: Property name must be a string literal"),
            ),
            (
                "{\"a\" 1}",
                Some("JSON Parse error: Expected ':' before value in object property definition"),
            ),
            ("{\"a\":1 \"b\":2}", Some("JSON Parse error: Expected '}'")),
            ("{1:2}", Some("JSON Parse error: Expected '}'")),
            (
                "{'a':1}",
                Some("JSON Parse error: Single quotes (') are not allowed in JSON"),
            ),
            ("{a:1}", Some("JSON Parse error: Expected '}'")),
            (
                "{\"a\":1,b:2}",
                Some("JSON Parse error: Property name must be a string literal"),
            ),
            ("{,}", Some("JSON Parse error: Expected '}'")),
            ("{\"a\":}", Some("JSON Parse error: Unexpected token '}'")),
            ("{\"a\":,}", Some("JSON Parse error: Unexpected token ','")),
            ("{\"a\":]}", Some("JSON Parse error: Unexpected token ']'")),
            ("[}", Some("JSON Parse error: Unexpected token '}'")),
            ("{]", Some("JSON Parse error: Expected '}'")),
            ("{\"a\":[1,2}", Some("JSON Parse error: Expected ']'")),
            ("[{\"a\":1]", Some("JSON Parse error: Expected '}'")),
            (
                "nul",
                Some("JSON Parse error: Unexpected identifier \"nul\""),
            ),
            (
                "tru",
                Some("JSON Parse error: Unexpected identifier \"tru\""),
            ),
            (
                "fals",
                Some("JSON Parse error: Unexpected identifier \"fals\""),
            ),
            (
                "truex",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (
                "nullx",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (
                "undefined",
                Some("JSON Parse error: Unexpected identifier \"undefined\""),
            ),
            (
                "NaN",
                Some("JSON Parse error: Unexpected identifier \"NaN\""),
            ),
            (
                "Infinity",
                Some("JSON Parse error: Unexpected identifier \"Infinity\""),
            ),
            ("-Infinity", Some("JSON Parse error: Invalid number")),
            (
                "True",
                Some("JSON Parse error: Unexpected identifier \"True\""),
            ),
            (
                "abc",
                Some("JSON Parse error: Unexpected identifier \"abc\""),
            ),
            (
                "a1_$b",
                Some("JSON Parse error: Unexpected identifier \"a1_$b\""),
            ),
            (
                "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
                Some(
                    "JSON Parse error: Unexpected identifier \"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx...\"",
                ),
            ),
            (
                "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
                Some(
                    "JSON Parse error: Unexpected identifier \"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\"",
                ),
            ),
            ("\"a", Some("JSON Parse error: Unterminated string")),
            ("\"", Some("JSON Parse error: Unterminated string")),
            ("\"\\", Some("JSON Parse error: Unterminated string")),
            (
                "\"\\x\"",
                Some("JSON Parse error: Invalid escape character x"),
            ),
            (
                "\"\\u12\"",
                Some("JSON Parse error: \\u must be followed by 4 hex digits"),
            ),
            (
                "\"\\u12",
                Some("JSON Parse error: \\u must be followed by 4 hex digits"),
            ),
            (
                "\"\\u12G4\"",
                Some("JSON Parse error: \"\\u12G4\" is not a valid unicode escape"),
            ),
            (
                "\"\\uzzzz\"",
                Some("JSON Parse error: \"\\uzzzz\" is not a valid unicode escape"),
            ),
            ("\"\u{9}\"", Some("JSON Parse error: Unterminated string")),
            ("\"\u{a}\"", Some("JSON Parse error: Unterminated string")),
            ("\"\u{1}\"", Some("JSON Parse error: Unterminated string")),
            (
                "'a'",
                Some("JSON Parse error: Single quotes (') are not allowed in JSON"),
            ),
            ("\"abc\\", Some("JSON Parse error: Unterminated string")),
            ("01", Some("JSON Parse error: Unable to parse JSON string")),
            ("-", Some("JSON Parse error: Invalid number")),
            ("-a", Some("JSON Parse error: Invalid number")),
            (
                "1.",
                Some("JSON Parse error: Invalid digits after decimal point"),
            ),
            (
                "1.e5",
                Some("JSON Parse error: Invalid digits after decimal point"),
            ),
            ("1e", Some("JSON Parse error: Unable to parse JSON string")),
            ("1e+", Some("JSON Parse error: Unable to parse JSON string")),
            (
                "1.5e",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (".5", Some("JSON Parse error: Unexpected token '.'")),
            ("+1", Some("JSON Parse error: Unrecognized token '+'")),
            (
                "0x10",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            ("--1", Some("JSON Parse error: Invalid number")),
            ("-.5", Some("JSON Parse error: Invalid number")),
            ("1_0", Some("JSON Parse error: Unable to parse JSON string")),
            ("00", Some("JSON Parse error: Unable to parse JSON string")),
            ("-01", Some("JSON Parse error: Unable to parse JSON string")),
            ("1 2", Some("JSON Parse error: Unable to parse JSON string")),
            ("1,2", Some("JSON Parse error: Unable to parse JSON string")),
            (
                "[1] x",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (
                "[1]]",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (
                "{} {}",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            ("{}}", Some("JSON Parse error: Unable to parse JSON string")),
            (
                "\u{a0}1",
                Some("JSON Parse error: Unrecognized token '\u{a0}'"),
            ),
            (
                "\u{2028} 1",
                Some("JSON Parse error: Unrecognized token '\u{2028}'"),
            ),
            ("@", Some("JSON Parse error: Unrecognized token '@'")),
            ("#", Some("JSON Parse error: Unrecognized token '#'")),
            ("/", Some("JSON Parse error: Unrecognized token '/'")),
            ("/*c*/1", Some("JSON Parse error: Unrecognized token '/'")),
            ("\\", Some("JSON Parse error: Unrecognized token '\\'")),
            ("`", Some("JSON Parse error: Unrecognized token '`'")),
            ("~", Some("JSON Parse error: Unrecognized token '~'")),
            (
                "\u{0}",
                Some("JSON Parse error: Unrecognized token '\u{0}'"),
            ),
            (
                "1\u{0}",
                Some("JSON Parse error: Unrecognized token '\u{0}'"),
            ),
            ("(1)", Some("JSON Parse error: Unexpected token '('")),
            ("(", Some("JSON Parse error: Unexpected token '('")),
            (")", Some("JSON Parse error: Unexpected token ')'")),
            (":", Some("JSON Parse error: Unexpected token ':'")),
            (",", Some("JSON Parse error: Unexpected token ','")),
            (".", Some("JSON Parse error: Unexpected token '.'")),
            ("=", Some("JSON Parse error: Unexpected token '='")),
            (";", Some("JSON Parse error: Unexpected token ';'")),
            ("=1", Some("JSON Parse error: Unexpected token '='")),
            ("[1,2,3", Some("JSON Parse error: Expected ']'")),
            ("[[1,2],", Some("JSON Parse error: Unexpected EOF")),
            (
                "{\"a\":{\"b\":[1,{\"c\":}]}}",
                Some("JSON Parse error: Unexpected token '}'"),
            ),
            ("[true false]", Some("JSON Parse error: Expected ']'")),
            (
                "[null,]",
                Some("JSON Parse error: Unexpected comma at the end of array expression"),
            ),
            (
                "{\"a\":1}x",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (
                "\"a\" \"b\"",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (
                "[1] [2]",
                Some("JSON Parse error: Unable to parse JSON string"),
            ),
            (
                "{\"a\":1,\"a\"}",
                Some("JSON Parse error: Expected ':' before value in object property definition"),
            ),
            (
                "{\"a\":1,\"a\":}",
                Some("JSON Parse error: Unexpected token '}'"),
            ),
            ("[", Some("JSON Parse error: Unexpected EOF")),
            ("[[", Some("JSON Parse error: Unexpected EOF")),
            ("{{", Some("JSON Parse error: Expected '}'")),
            ("[{", Some("JSON Parse error: Expected '}'")),
            ("{[", Some("JSON Parse error: Expected '}'")),
            ("{\"a\":[", Some("JSON Parse error: Unexpected EOF")),
            ("{\"a\":{", Some("JSON Parse error: Expected '}'")),
            ("]]", Some("JSON Parse error: Unexpected token ']'")),
            ("}}", Some("JSON Parse error: Unexpected token '}'")),
            ("[]]", Some("JSON Parse error: Unable to parse JSON string")),
            (
                "{\"\\u12\":1}",
                Some("JSON Parse error: \"\\u12\":\" is not a valid unicode escape"),
            ),
            (
                "{\"a\\q\":1}",
                Some("JSON Parse error: Invalid escape character q"),
            ),
        ];
        for (input, message) in cases {
            assert_eq!(
                events(&units(input)).err().as_deref(),
                *message,
                "{input:?}"
            );
        }
    }

    #[test]
    fn an_unpaired_surrogate_is_an_unrecognized_token() {
        assert_eq!(
            events(&[0xd800]).unwrap_err(),
            "JSON Parse error: Unrecognized token '\u{fffd}'"
        );
    }

    #[test]
    fn events_build_the_tree_that_the_tree_parser_builds() {
        for text in [
            "null",
            " true ",
            "-0",
            "1.5e+3",
            r#""aA\ud800\n""#,
            "[]",
            "{}",
            r#"[1,[2,[3,[]]],{"a":{}}]"#,
            r#"{"b":1,"a":2,"1":"x","0":"y","b":3}"#,
            r#"{"__proto__":{"x":[null]},"":""}"#,
            "[1E3,0.1,123456789012345678901234567890,1e-400,1e400]",
            "1.e5x",
        ] {
            let input = units(text);
            match parse(&input) {
                Ok(tree) => assert_eq!(events(&input), Ok(tree), "{text}"),
                // Both reject; the tree parser only differs in its messages.
                Err(_) => assert!(events(&input).is_err(), "{text}"),
            }
        }
    }

    #[test]
    fn both_parsers_agree_on_what_is_valid() {
        let alphabet: Vec<u16> = r#"[]{},:"\ 0-1ae.tnfulrs"#.encode_utf16().collect();
        let mut state = 0x2545_f491_u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        let mut accepted = 0;
        for _ in 0..20_000 {
            let length = (next() % 14) as usize;
            let input: Vec<u16> = (0..length)
                .map(|_| alphabet[next() as usize % alphabet.len()])
                .collect();
            let tree = parse(&input);
            let by_events = events(&input);
            assert_eq!(
                tree.is_ok(),
                by_events.is_ok(),
                "{:?}",
                String::from_utf16_lossy(&input)
            );
            if let (Ok(a), Ok(b)) = (tree, by_events) {
                assert_eq!(a, b);
                accepted += 1;
            }
        }
        assert!(
            accepted > 50,
            "the generator should hit valid documents ({accepted})"
        );
    }

    #[test]
    fn nesting_is_limited_by_memory_not_the_native_stack() {
        for depth in [1, 600, 200_000] {
            let mut text = "[".repeat(depth);
            text.push_str(&"]".repeat(depth));
            let mut counter = Counting::default();
            parse_with(&units(&text), &mut counter).unwrap();
            assert_eq!((counter.begins, counter.ends), (depth, depth));
            let object = "{\"a\":".repeat(depth) + "1" + &"}".repeat(depth);
            let mut counter = Counting::default();
            parse_with(&units(&object), &mut counter).unwrap();
            assert_eq!((counter.begins, counter.ends), (depth, depth));
        }
    }

    #[derive(Default)]
    struct Counting {
        begins: usize,
        ends: usize,
    }

    impl Sink for Counting {
        type Error = ();

        fn leaf(&mut self, _: Leaf<'_>) -> Result<(), ()> {
            Ok(())
        }

        fn begin_array(&mut self) -> Result<(), ()> {
            self.begins += 1;
            Ok(())
        }

        fn end_array(&mut self) -> Result<(), ()> {
            self.ends += 1;
            Ok(())
        }

        fn begin_object(&mut self) -> Result<(), ()> {
            self.begin_array()
        }

        fn key(&mut self, _: &[u16]) -> Result<(), ()> {
            Ok(())
        }

        fn end_object(&mut self) -> Result<(), ()> {
            self.end_array()
        }
    }

    #[test]
    fn a_sink_error_stops_the_parse() {
        struct Refuses(usize);
        impl Sink for Refuses {
            type Error = &'static str;

            fn leaf(&mut self, _: Leaf<'_>) -> Result<(), Self::Error> {
                self.0 += 1;
                if self.0 == 2 { Err("full") } else { Ok(()) }
            }

            fn begin_array(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }

            fn end_array(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }

            fn begin_object(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }

            fn key(&mut self, _: &[u16]) -> Result<(), Self::Error> {
                Ok(())
            }

            fn end_object(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }
        }
        let mut sink = Refuses(0);
        assert_eq!(
            parse_with(&units("[1,2,3"), &mut sink),
            Err(Failure::Sink("full"))
        );
        assert_eq!(sink.0, 2);
    }
}
