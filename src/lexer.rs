// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later AND BSD-2-Clause
// Original Rust contributions: BSD-3-Clause. Full WebKit notices and terms
// are in lexer/NOTICE and lexer/COPYING.LIB.
//! JavaScript source scanning for Latin-1 and UTF-16 code units.
//!
//! Adapted from WebKit Source/JavaScriptCore/parser/{Lexer.cpp, Lexer.h,
//! SourceCharacters.h, SourceCharacters.cpp, ParserTokens.h, Keywords.table}.
//! Each token owns its decoded value and leading trivia. Slice the original
//! input with [`Span::range`] for exact spelling, including unpaired surrogates.
//! Trailing trivia belongs to EOF. Errors consume input and may be followed
//! by more tokens, but recovery boundaries and diagnostics can differ from JSC.
//!
//! [`Lexer::next_token`] assumes division and ordinary closing braces.
//! The parser chooses [`Goal`] for regexps and template continuations, sets
//! strictness (including directive prologues), interprets escaped/contextual
//! keywords, and handles automatic semicolon insertion using [`Token::line_break_before`].
//! No implicit semicolons are emitted, even after restricted keywords.
//!
//! # Limits
//!
//! Unicode 17 from the pinned UCD replaces host ICU. This scanner doesn't
//! intern names, recognize JSC-internal @ builtins, validate regexp
//! syntax or flags, or evaluate BigInts. Numeric
//! conversion uses Rust decimal parsing and binary rounding. Malformed numeric
//! adjacency is rejected here even when a parser could reject it later.
//!
//! ```
//! use jsc_rs::lexer::{Lexer, TokenKind};
//! let mut lexer = Lexer::latin1(b"return /*\n*/ x");
//! assert_eq!(lexer.next_token().kind, TokenKind::Keyword("return"));
//! let x = lexer.next_token();
//! assert!(x.line_break_before);
//! assert_eq!(x.span.range(), 13..14);
//! ```

use std::ops::Range;

mod literals;
mod numbers;
mod unicode;

#[cfg(test)]
mod tests;

/// Unicode identifier start for regular-expression group names.
pub(crate) fn is_identifier_start(c: char) -> bool {
    unicode::is_start(c)
}

/// Unicode identifier continuation for regular-expression group names.
pub(crate) fn is_identifier_part(c: char) -> bool {
    unicode::is_part(c)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    /// Zero-based index into the original slice.
    pub offset: usize,
    /// One-based. CRLF counts as one line break.
    pub line: usize,
    /// Zero-based distance from the line start, in input code units.
    pub column: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: Position,
    /// Exclusive.
    pub end: Position,
}

impl Span {
    pub fn range(&self) -> Range<usize> {
        self.start.offset..self.end.offset
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriviaKind {
    Whitespace,
    LineTerminator,
    LineComment,
    BlockComment,
    Hashbang,
    HtmlComment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trivia {
    pub kind: TriviaKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub leading: Vec<Trivia>,
    /// Includes line breaks within leading block comments.
    pub line_break_before: bool,
    /// A backslash escape occurred in this name, keyword, string or template.
    pub escaped: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    Identifier(String),
    /// Includes the leading '#'.
    PrivateName(String),
    /// Decoded spelling, including let, yield and await (see Keywords.table).
    Keyword(&'static str),
    Punctuator(&'static str),
    Number {
        value: f64,
        radix: u8,
        /// JSC integer token classification. A decimal point forces a double.
        integer: bool,
        /// Leading-zero octal or non-octal decimal, only valid in sloppy code.
        legacy: bool,
    },
    /// Original digit case, excluding prefix, separators and suffix.
    BigInt {
        digits: String,
        radix: u8,
    },
    String(Vec<u16>),
    RegExp {
        pattern: Vec<u16>,
        flags: String,
    },
    /// Span includes the opening backtick or '}' and closing backtick or '${'.
    Template {
        /// CR and CRLF normalized to LF, excluding delimiters.
        raw: Vec<u16>,
        /// None means an invalid escape, only allowed in tagged templates.
        cooked: Option<Vec<u16>>,
        /// True when the chunk ends in a backtick.
        tail: bool,
    },
    Error(LexError),
    Eof,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexError {
    UnexpectedCharacter,
    InvalidEncoding,
    InvalidIdentifierCharacter,
    InvalidPrivateName,
    InvalidIdentifierEscape,
    InvalidUnicodeEscape,
    InvalidHexEscape,
    UnterminatedEscape,
    StrictNumericEscape,
    UnterminatedComment,
    UnterminatedString,
    NewlineInString,
    UnterminatedRegExp,
    InvalidRegExpFlag,
    UnterminatedTemplate,
    MissingDigits,
    InvalidDigit,
    InvalidSeparator,
    MissingExponent,
    StrictLeadingZero,
    InvalidBigInt,
    IdentifierAfterNumber,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Script,
    StrictScript,
    Module,
}

/// Parser-selected ECMAScript lexical goal. Opening backticks always start
/// a template. Use a template-tail goal at the matching substitution '}'.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goal {
    #[default]
    Div,
    RegExp,
    TemplateTail,
    RegExpOrTemplateTail,
}

#[derive(Clone, Copy)]
enum Source<'a> {
    Latin1(&'a [u8]),
    Utf16(&'a [u16]),
}

impl Source<'_> {
    fn get(self, index: usize) -> Option<u16> {
        match self {
            Self::Latin1(bytes) => bytes.get(index).copied().map(u16::from),
            Self::Utf16(units) => units.get(index).copied(),
        }
    }
}

/// A clone is a checkpoint with independent cursor and mode.
#[derive(Clone)]
pub struct Lexer<'a> {
    source: Source<'a>,
    pos: Position,
    /// Defaults to non-strict script. Set before scanning the affected tokens.
    pub mode: Mode,
    escaped: bool,
    source_url: Option<Range<usize>>,
    source_mapping_url: Option<Range<usize>>,
}

fn whitespace(c: u16) -> bool {
    matches!(
        c,
        9 | 11 | 12 | 32 | 0xa0 | 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000 | 0xfeff
    )
}

fn terminator(c: u16) -> bool {
    matches!(c, 10 | 13 | 0x2028 | 0x2029)
}

impl<'a> Lexer<'a> {
    /// Each byte represents a Latin-1 character, including bytes above 127.
    pub fn latin1(bytes: &'a [u8]) -> Self {
        Self::new(Source::Latin1(bytes))
    }

    pub fn utf16(units: &'a [u16]) -> Self {
        Self::new(Source::Utf16(units))
    }

    fn new(source: Source<'a>) -> Self {
        Self {
            source,
            pos: Position {
                offset: 0,
                line: 1,
                column: 0,
            },
            mode: Mode::Script,
            escaped: false,
            source_url: None,
            source_mapping_url: None,
        }
    }

    pub fn position(&self) -> Position {
        self.pos
    }

    /// Preserve the spelling of an escaped keyword in a diagnostic.
    pub(crate) fn spelling(&self, span: Span) -> String {
        match self.source {
            Source::Latin1(bytes) => bytes[span.range()]
                .iter()
                .copied()
                .map(char::from)
                .collect(),
            Source::Utf16(units) => String::from_utf16_lossy(&units[span.range()]),
        }
    }

    /// Range of the last sourceURL value scanned so far, in source units.
    /// An empty or malformed directive clears the previous value.
    pub fn source_url(&self) -> Option<Range<usize>> {
        self.source_url.clone()
    }

    /// Like [`Self::source_url`] for sourceMappingURL.
    pub fn source_mapping_url(&self) -> Option<Range<usize>> {
        self.source_mapping_url.clone()
    }

    fn unit(&self) -> Option<u16> {
        self.source.get(self.pos.offset)
    }

    // Only used to match nonzero ASCII syntax. Check unit() for EOF.
    fn ascii(&self, ahead: usize) -> u8 {
        self.source
            .get(self.pos.offset + ahead)
            .filter(|&u| u < 128)
            .unwrap_or(0) as u8
    }

    fn starts_with(&self, s: &str) -> bool {
        s.bytes().enumerate().all(|(i, b)| self.ascii(i) == b)
    }

    fn scalar(&self) -> Option<char> {
        let first = self.unit()?;
        if let Some(c) = char::from_u32(first.into()) {
            return Some(c);
        }
        let second = self.source.get(self.pos.offset + 1)?;
        char::decode_utf16([first, second]).next()?.ok()
    }

    // Only for units within a single line.
    fn advance(&mut self, count: usize) {
        self.pos.offset += count;
        self.pos.column += count;
    }

    fn newline(&mut self) {
        debug_assert!(self.unit().is_some_and(terminator));
        self.pos.offset += if self.starts_with("\r\n") { 2 } else { 1 };
        self.pos.line += 1;
        self.pos.column = 0;
    }

    /// Scan with [`Goal::Div`]. Further reads at EOF return empty EOF tokens.
    pub fn next_token(&mut self) -> Token {
        self.next_with_goal(Goal::Div)
    }

    pub fn next_with_goal(&mut self, goal: Goal) -> Token {
        let before = self.pos;
        let mut leading = Vec::new();
        self.escaped = false;
        loop {
            let start = self.pos;
            let line_break_before = start.line != before.line;
            let at_line_start = before.offset == 0 || line_break_before;
            let result = match self.trivia(at_line_start) {
                Ok(Some(kind)) => {
                    leading.push(Trivia {
                        kind,
                        span: Span {
                            start,
                            end: self.pos,
                        },
                    });
                    continue;
                }
                Ok(None) => self.scan(goal),
                Err(error) => Err(error),
            };
            return Token {
                kind: result.unwrap_or_else(TokenKind::Error),
                span: Span {
                    start,
                    end: self.pos,
                },
                leading,
                line_break_before,
                escaped: self.escaped,
            };
        }
    }

    fn skip_whitespace(&mut self) {
        while self.unit().is_some_and(whitespace) {
            self.advance(1);
        }
    }

    fn trivia(&mut self, at_line_start: bool) -> Result<Option<TriviaKind>, LexError> {
        let Some(c) = self.unit() else {
            return Ok(None);
        };
        if whitespace(c) {
            self.skip_whitespace();
            return Ok(Some(TriviaKind::Whitespace));
        }
        if terminator(c) {
            self.newline();
            return Ok(Some(TriviaKind::LineTerminator));
        }
        if self.starts_with("/*") {
            self.advance(2);
            while let Some(c) = self.unit() {
                if self.starts_with("*/") {
                    self.advance(2);
                    return Ok(Some(TriviaKind::BlockComment));
                }
                if terminator(c) {
                    self.newline();
                } else {
                    self.advance(1);
                }
            }
            return Err(LexError::UnterminatedComment);
        }
        let kind = if self.starts_with("//") {
            self.advance(2);
            self.comment_directive();
            TriviaKind::LineComment
        } else if self.pos.offset == 0 && self.starts_with("#!") {
            TriviaKind::Hashbang
        } else if self.mode != Mode::Module
            && (self.starts_with("<!--") || (at_line_start && self.starts_with("-->")))
        {
            TriviaKind::HtmlComment
        } else {
            return Ok(None);
        };
        while self.unit().is_some_and(|c| !terminator(c)) {
            self.advance(1);
        }
        Ok(Some(kind))
    }

    // JSC only looks for a directive immediately after // and a marker
    // followed by exactly one whitespace unit. The URL itself is unquoted.
    fn comment_directive(&mut self) {
        if !matches!(self.ascii(0), b'#' | b'@')
            || !self.source.get(self.pos.offset + 1).is_some_and(whitespace)
        {
            return;
        }
        self.advance(2);
        let key = if self.starts_with("sourceURL=") {
            "sourceURL="
        } else if self.starts_with("sourceMappingURL=") {
            "sourceMappingURL="
        } else {
            return;
        };
        self.advance(key.len());
        self.skip_whitespace();
        let start = self.pos.offset;
        while self
            .unit()
            .is_some_and(|c| !whitespace(c) && !terminator(c))
            && !matches!(self.ascii(0), b'\'' | b'"')
        {
            self.advance(1);
        }
        let range = start..self.pos.offset;
        self.skip_whitespace();
        let value = (!range.is_empty() && self.unit().is_none_or(terminator)).then_some(range);
        if key == "sourceURL=" {
            self.source_url = value;
        } else {
            self.source_mapping_url = value;
        }
    }

    fn scan(&mut self, goal: Goal) -> Result<TokenKind, LexError> {
        let Some(unit) = self.unit() else {
            return Ok(TokenKind::Eof);
        };
        let first = self.ascii(0);
        match first {
            b'0'..=b'9' => self.number(),
            b'.' if self.ascii(1).is_ascii_digit() => self.number(),
            b'"' | b'\'' => self.string(unit),
            b'`' => self.template(),
            b'}' if matches!(goal, Goal::TemplateTail | Goal::RegExpOrTemplateTail) => {
                self.template()
            }
            b'/' if matches!(goal, Goal::RegExp | Goal::RegExpOrTemplateTail) => self.regexp(),
            b'#' | b'\\' => self.identifier(first == b'#'),
            _ if self.scalar().is_some_and(unicode::is_start) => self.identifier(false),
            _ => {
                if let Some(op) = self.punctuator() {
                    self.advance(op.len());
                    return Ok(TokenKind::Punctuator(op));
                }
                if let Some(c) = self.scalar() {
                    self.advance(c.len_utf16());
                    Err(LexError::UnexpectedCharacter)
                } else {
                    self.advance(1);
                    Err(LexError::InvalidEncoding)
                }
            }
        }
    }

    fn identifier(&mut self, private: bool) -> Result<TokenKind, LexError> {
        let mut name = String::new();
        if private {
            self.advance(1);
            name.push('#');
        }
        let mut first = true;
        loop {
            let valid = if first {
                unicode::is_start
            } else {
                unicode::is_part
            };
            let c = if self.ascii(0) == b'\\' {
                self.escaped = true;
                self.advance(1);
                if self.unit().is_none() {
                    return Err(LexError::UnterminatedEscape);
                }
                if self.ascii(0) != b'u' {
                    return Err(LexError::InvalidIdentifierEscape);
                }
                self.advance(1);
                char::from_u32(self.unicode_escape()?)
                    .filter(|&c| valid(c))
                    .ok_or(LexError::InvalidIdentifierEscape)?
            } else if let Some(c) = self.scalar().filter(|&c| valid(c)) {
                self.advance(c.len_utf16());
                c
            } else if matches!(self.unit(), Some(0xd800..=0xdfff)) {
                // JSC's slow identifier path also validates surrogate pairs
                // immediately following an otherwise complete identifier.
                if self.scalar().is_none() {
                    self.advance(1);
                    return Err(LexError::InvalidEncoding);
                }
                self.advance(2);
                return Err(LexError::InvalidIdentifierCharacter);
            } else {
                break;
            };
            name.push(c);
            first = false;
        }
        if first {
            return Err(LexError::InvalidPrivateName);
        }
        if private {
            return Ok(TokenKind::PrivateName(name));
        }
        if let Some(word) = keyword(&name, self.mode != Mode::Script) {
            return Ok(TokenKind::Keyword(word));
        }
        Ok(TokenKind::Identifier(name))
    }

    fn punctuator(&self) -> Option<&'static str> {
        // Longest first within each group. ?. before a digit is ? followed by a number.
        let choices: &[&'static str] = match self.ascii(0) {
            b'>' => &[">>>=", ">>>", ">>=", ">>", ">=", ">"],
            b'<' => &["<<=", "<<", "<=", "<"],
            b'=' => &["===", "==", "=>", "="],
            b'!' => &["!==", "!=", "!"],
            b'+' => &["++", "+=", "+"],
            b'-' => &["--", "-=", "-"],
            b'*' => &["**=", "**", "*=", "*"],
            b'/' => &["/=", "/"],
            b'%' => &["%=", "%"],
            b'&' => &["&&=", "&&", "&=", "&"],
            b'|' => &["||=", "||", "|=", "|"],
            b'^' => &["^=", "^"],
            b'?' if self.ascii(1) == b'.' && self.ascii(2).is_ascii_digit() => return Some("?"),
            b'?' => &["??=", "??", "?.", "?"],
            b'.' => &["...", "."],
            b'(' => return Some("("),
            b')' => return Some(")"),
            b'[' => return Some("["),
            b']' => return Some("]"),
            b'{' => return Some("{"),
            b'}' => return Some("}"),
            b',' => return Some(","),
            b':' => return Some(":"),
            b';' => return Some(";"),
            b'~' => return Some("~"),
            _ => return None,
        };
        choices.iter().copied().find(|s| self.starts_with(s))
    }
}

fn keyword(name: &str, strict: bool) -> Option<&'static str> {
    const WORDS: &[&str] = &[
        "await",
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "debugger",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "false",
        "finally",
        "for",
        "function",
        "if",
        "import",
        "in",
        "instanceof",
        "let",
        "new",
        "null",
        "return",
        "super",
        "switch",
        "this",
        "throw",
        "true",
        "try",
        "typeof",
        "var",
        "void",
        "while",
        "with",
        "yield",
    ];
    const STRICT: &[&str] = &[
        "implements",
        "interface",
        "package",
        "private",
        "protected",
        "public",
        "static",
    ];
    WORDS
        .binary_search(&name)
        .ok()
        .map(|i| WORDS[i])
        .or_else(|| {
            if strict {
                STRICT.iter().copied().find(|&s| s == name)
            } else {
                None
            }
        })
}
