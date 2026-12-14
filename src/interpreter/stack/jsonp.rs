// SPDX-License-Identifier: BSD-3-Clause
//! The reference runs a program shaped like JSONP, such as `a.b = 1`,
//! without compiling it (`Interpreter::executeProgram`), so the code
//! such a program calls sees no frame of it. This recognizes the shape.

/// Bounds the nesting of one value.
const MAX_DEPTH: usize = 64;

struct Text<'a> {
    units: &'a [u16],
    at: usize,
}

impl Text<'_> {
    fn peek(&mut self) -> Option<char> {
        while self
            .units
            .get(self.at)
            .is_some_and(|&u| matches!(u, 0x09 | 0x0a | 0x0d | 0x20))
        {
            self.at += 1;
        }
        self.next_unit()
    }

    fn next_unit(&self) -> Option<char> {
        let unit = *self.units.get(self.at)?;
        Some(char::from_u32(unit.into()).unwrap_or('\u{fffd}'))
    }

    fn take(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        self.at += usize::from(found);
        found
    }

    fn run(&mut self, accept: impl Fn(char) -> bool) -> usize {
        let start = self.at;
        while self.next_unit().is_some_and(&accept) {
            self.at += 1;
        }
        self.at - start
    }

    fn identifier(&mut self) -> Option<&[u16]> {
        let first = self.peek()?;
        if !(first.is_ascii_alphabetic() || matches!(first, '_' | '$')) {
            return None;
        }
        let start = self.at;
        self.run(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$'));
        Some(&self.units[start..self.at])
    }

    fn string(&mut self) -> bool {
        let Some(quote @ ('"' | '\'')) = self.peek() else {
            return false;
        };
        self.at += 1;
        while let Some(c) = self.next_unit() {
            self.at += 1;
            match c {
                '\\' => self.at += 1,
                c if c == quote => return true,
                c if c < ' ' => return false,
                _ => {}
            }
        }
        false
    }

    fn number(&mut self) -> bool {
        self.take('-');
        let digits = |text: &mut Self| text.run(|c| c.is_ascii_digit()) > 0;
        if !digits(self) {
            return false;
        }
        if self.next_unit() == Some('.') {
            self.at += 1;
            if !digits(self) {
                return false;
            }
        }
        if matches!(self.next_unit(), Some('e' | 'E')) {
            self.at += 1;
            if matches!(self.next_unit(), Some('+' | '-')) {
                self.at += 1;
            }
            return digits(self);
        }
        true
    }

    fn value(&mut self, depth: usize) -> bool {
        if depth == MAX_DEPTH {
            return false;
        }
        match self.peek() {
            Some('"' | '\'') => self.string(),
            Some('-' | '0'..='9') => self.number(),
            Some(open @ ('[' | '{')) => {
                self.at += 1;
                let close = if open == '[' { ']' } else { '}' };
                loop {
                    if self.take(close) {
                        return true;
                    }
                    if open == '{'
                        && !((self.string() || self.identifier().is_some()) && self.take(':'))
                    {
                        return false;
                    }
                    if !self.value(depth + 1) {
                        return false;
                    }
                    if !self.take(',') {
                        return self.take(close);
                    }
                }
            }
            _ => self.identifier().is_some_and(|word| {
                ["true", "false", "null"]
                    .iter()
                    .any(|literal| word.iter().copied().eq(literal.encode_utf16()))
            }),
        }
    }

    /// `var name = value`, or an assignment to a dotted or indexed path. The
    /// call form needs a host without source positions, which this is not.
    fn statement(&mut self) -> bool {
        let Some(first) = self.identifier() else {
            return false;
        };
        if first.iter().copied().eq("var".encode_utf16()) {
            return self.identifier().is_some() && self.take('=') && self.value(0);
        }
        loop {
            if self.take('.') {
                if self.identifier().is_none() {
                    return false;
                }
            } else if self.take('[') {
                self.peek();
                if self.run(|c| c.is_ascii_digit()) == 0 || !self.take(']') {
                    return false;
                }
            } else {
                break;
            }
        }
        self.take('=') && self.value(0)
    }
}

pub(super) fn shaped(units: &[u16]) -> bool {
    let mut text = Text { units, at: 0 };
    loop {
        if !text.statement() {
            return false;
        }
        let separated = text.take(';');
        if text.peek().is_none() {
            return true;
        }
        if !separated {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shaped;

    #[test]
    fn only_whole_programs_of_literal_statements_have_the_shape() {
        let is = |source: &str| shaped(&source.encode_utf16().collect::<Vec<_>>());
        for source in [
            "o.t = 1",
            "a = -1.5e+2;",
            "a.b[0].c = [1, {d: 'e', \"f\": null}, true]; var g = 2",
        ] {
            assert!(is(source), "{source}");
        }
        for source in [
            "",
            "o.t",
            "f()",
            "f({})",
            "o['t'] = 1",
            "o.t = x",
            "o.t = 1 + 1",
            "o.t += 1",
            "o.t = 1 o.u = 2",
            "(o.t = 1)",
            "delete o.t",
        ] {
            assert!(!is(source), "{source}");
        }
    }
}
