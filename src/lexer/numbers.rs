// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust contributions: BSD-3-Clause. Adapted from WebKit
// Source/JavaScriptCore/parser/Lexer.cpp. See NOTICE and COPYING.LIB.

use super::{LexError, Lexer, Mode, TokenKind, unicode};

impl Lexer<'_> {
    fn digits(&mut self, out: &mut String, radix: u8, separators: bool) -> Result<(), LexError> {
        let start = out.len();
        let valid = |b| char::from(b).is_digit(radix.into());
        loop {
            let b = self.ascii(0);
            if valid(b) {
                out.push(b.into());
            } else if b == b'_' {
                if !separators || out.len() == start || !valid(self.ascii(1)) {
                    return Err(LexError::InvalidSeparator);
                }
            } else {
                break;
            }
            self.advance(1);
        }
        if out.len() == start {
            return Err(LexError::MissingDigits);
        }
        Ok(())
    }

    pub(super) fn number(&mut self) -> Result<TokenKind, LexError> {
        let zero = self.ascii(0) == b'0';
        let mut radix = if zero {
            match self.ascii(1) {
                b'x' | b'X' => 16,
                b'o' | b'O' => 8,
                b'b' | b'B' => 2,
                _ => 10,
            }
        } else {
            10
        };
        let legacy = zero && self.ascii(1).is_ascii_digit();
        let mut text = String::new();
        if radix != 10 {
            self.advance(2);
            self.digits(&mut text, radix, true)?;
        } else if self.ascii(0) != b'.' {
            if legacy && self.mode != Mode::Script {
                self.advance(1);
                return Err(LexError::StrictLeadingZero);
            }
            self.digits(&mut text, 10, !zero)?;
            if legacy && text.bytes().all(|b| b < b'8') {
                radix = 8;
            }
        }

        let point = radix == 10 && self.ascii(0) == b'.';
        if point {
            self.advance(1);
            text.push('.');
            if self.ascii(0).is_ascii_digit() || self.ascii(0) == b'_' {
                self.digits(&mut text, 10, true)?;
            }
        }
        let exponent = radix == 10 && matches!(self.ascii(0), b'e' | b'E');
        if exponent {
            self.advance(1);
            text.push('e');
            if matches!(self.ascii(0), b'+' | b'-') {
                text.push(self.ascii(0).into());
                self.advance(1);
            }
            if !self.ascii(0).is_ascii_digit() {
                return Err(LexError::MissingExponent);
            }
            self.digits(&mut text, 10, true)?;
        }

        let bigint = self.ascii(0) == b'n';
        if bigint {
            self.advance(1);
            if legacy || point || exponent {
                return Err(LexError::InvalidBigInt);
            }
        }
        if self.ascii(0).is_ascii_digit() {
            return Err(LexError::InvalidDigit);
        }
        if self.ascii(0) == b'\\' || self.scalar().is_some_and(unicode::is_start) {
            return Err(LexError::IdentifierAfterNumber);
        }
        if bigint {
            return Ok(TokenKind::BigInt {
                digits: text,
                radix,
            });
        }
        let value = if radix == 10 {
            text.parse::<f64>().map_err(|_| LexError::InvalidDigit)?
        } else {
            binary_integer(&text, radix)
        };
        let integer = !point && value < (1_u64 << 63) as f64 && value.fract() == 0.0;
        Ok(TokenKind::Number {
            value,
            radix,
            integer,
            legacy,
        })
    }
}

// Radices 2, 8 and 16. Round just once, even across a long run of zeros
// followed by a nonzero digit. Keep at least 55 significant bits before
// discarding digits: 53 for the mantissa, a guard bit and a sticky bit.
fn binary_integer(text: &str, radix: u8) -> f64 {
    let width = radix.trailing_zeros() as i32;
    let mut high = 0_u64;
    let mut shift = 0;
    for c in text.chars() {
        let digit = c.to_digit(radix.into()).expect("validated digit");
        if high < 1 << 54 {
            high = (high << width) | u64::from(digit);
        } else {
            high |= u64::from(digit != 0);
            shift += width;
            if shift > 1024 {
                return f64::INFINITY;
            }
        }
    }
    (high as f64) * 2_f64.powi(shift)
}
