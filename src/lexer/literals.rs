// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust contributions: BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/parser/Lexer.cpp. See NOTICE and COPYING.LIB.

use super::{LexError, Lexer, Mode, TokenKind, terminator, unicode, whitespace};

impl Lexer<'_> {
    fn hex_digits(&mut self, count: usize, invalid: LexError) -> Result<u32, LexError> {
        let mut value = 0;
        for _ in 0..count {
            let digit = char::from(self.ascii(0))
                .to_digit(16)
                .ok_or(if self.unit().is_none() {
                    LexError::UnterminatedEscape
                } else {
                    invalid
                })?;
            self.advance(1);
            value = value * 16 + digit;
        }
        Ok(value)
    }

    // The caller consumed the backslash and 'u'. Strings allow surrogate
    // values here, even though they cannot form identifier characters.
    pub(super) fn unicode_escape(&mut self) -> Result<u32, LexError> {
        if self.ascii(0) != b'{' {
            return self.hex_digits(4, LexError::InvalidUnicodeEscape);
        }
        self.advance(1);
        let start = self.pos.offset;
        let mut value = 0;
        while let Some(digit) = char::from(self.ascii(0)).to_digit(16) {
            self.advance(1);
            value = value * 16 + digit;
            if value > 0x10ffff {
                return Err(LexError::InvalidUnicodeEscape);
            }
        }
        if self.unit().is_none() {
            return Err(LexError::UnterminatedEscape);
        }
        if start == self.pos.offset || self.ascii(0) != b'}' {
            return Err(LexError::InvalidUnicodeEscape);
        }
        self.advance(1);
        Ok(value)
    }

    // Consume one escape including its backslash. Leave a non-hex unit
    // untouched on failure so it can still delimit a tagged template chunk.
    fn escape(&mut self, strict: bool, out: &mut Vec<u16>) -> Result<(), LexError> {
        self.escaped = true;
        self.advance(1);
        let unit = self.unit().ok_or(LexError::UnterminatedEscape)?;
        if terminator(unit) {
            self.newline();
            return Ok(());
        }
        let code = self.ascii(0);
        self.advance(1);
        let value = match code {
            b'b' => 8,
            b'f' => 12,
            b'n' => 10,
            b'r' => 13,
            b't' => 9,
            b'v' => 11,
            b'x' => self.hex_digits(2, LexError::InvalidHexEscape)? as u16,
            b'u' => {
                let cp = self.unicode_escape()?;
                if cp > 0xffff {
                    let pair = cp - 0x10000;
                    out.push(0xd800 + (pair >> 10) as u16);
                    0xdc00 + (pair & 0x3ff) as u16
                } else {
                    cp as u16
                }
            }
            b'0'..=b'9' if strict => {
                if code != b'0' || self.ascii(0).is_ascii_digit() {
                    return Err(LexError::StrictNumericEscape);
                }
                0
            }
            b'0'..=b'7' => {
                let mut octal = code - b'0';
                let extra = if octal < 4 { 2 } else { 1 };
                for _ in 0..extra {
                    let next = self.ascii(0);
                    if !matches!(next, b'0'..=b'7') {
                        break;
                    }
                    octal = octal * 8 + (next - b'0');
                    self.advance(1);
                }
                octal.into()
            }
            _ => unit,
        };
        out.push(value);
        Ok(())
    }

    pub(super) fn string(&mut self, quote: u16) -> Result<TokenKind, LexError> {
        self.advance(1);
        let mut value = Vec::new();
        while let Some(unit) = self.unit() {
            if unit == quote {
                self.advance(1);
                return Ok(TokenKind::String(value));
            }
            if self.ascii(0) == b'\\' {
                self.escape(self.mode != Mode::Script, &mut value)?;
            } else if matches!(unit, 10 | 13) {
                return Err(LexError::NewlineInString);
            } else {
                // Unescaped LS and PS are both string contents and line breaks.
                value.push(unit);
                if terminator(unit) {
                    self.newline();
                } else {
                    self.advance(1);
                }
            }
        }
        Err(LexError::UnterminatedString)
    }

    pub(super) fn template(&mut self) -> Result<TokenKind, LexError> {
        self.advance(1);
        let mut raw = Vec::new();
        let mut cooked = Vec::new();
        let mut valid = true;
        while let Some(unit) = self.unit() {
            let tail = self.ascii(0) == b'`';
            if tail || self.starts_with("${") {
                self.advance(if tail { 1 } else { 2 });
                return Ok(TokenKind::Template {
                    raw,
                    cooked: valid.then_some(cooked),
                    tail,
                });
            }
            if self.ascii(0) == b'\\' {
                let start = self.pos.offset;
                if self.escape(true, &mut cooked).is_err() {
                    valid = false;
                }
                // A continuation is the only escape containing a raw CR.
                if self.source.get(start + 1) == Some(13) {
                    raw.extend([92, 10]);
                } else {
                    for i in start..self.pos.offset {
                        raw.push(self.source.get(i).expect("consumed unit"));
                    }
                }
            } else {
                let normalized = if unit == 13 { 10 } else { unit };
                raw.push(normalized);
                cooked.push(normalized);
                if terminator(unit) {
                    self.newline();
                } else {
                    self.advance(1);
                }
            }
        }
        Err(LexError::UnterminatedTemplate)
    }

    pub(super) fn regexp(&mut self) -> Result<TokenKind, LexError> {
        self.advance(1);
        let mut pattern = Vec::new();
        let mut in_class = false;
        let mut escaped = false;
        loop {
            let Some(unit) = self.unit().filter(|&c| !terminator(c)) else {
                return Err(LexError::UnterminatedRegExp);
            };
            let code = self.ascii(0);
            self.advance(1);
            if escaped {
                escaped = false;
            } else {
                match code {
                    b'/' if !in_class => break,
                    b'[' => in_class = true,
                    b']' => in_class = false,
                    b'\\' => escaped = true,
                    _ => {}
                }
            }
            pattern.push(unit);
        }
        let mut flags = String::new();
        while let Some(unit) = self.unit() {
            // scanRegExp in JSC only accepts Latin-1 IdentifierPart here.
            if unit > 0xff && !whitespace(unit) && !terminator(unit) {
                return Err(LexError::InvalidRegExpFlag);
            }
            if unit > 0xff || !unicode::is_part(char::from(unit as u8)) {
                break;
            }
            flags.push(char::from(unit as u8));
            self.advance(1);
        }
        Ok(TokenKind::RegExp { pattern, flags })
    }
}
