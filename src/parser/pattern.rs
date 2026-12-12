// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust contributions are BSD-3-Clause. Pattern structure checks
// adapted from WebKit Source/JavaScriptCore/yarr/YarrParser.h (parseTokens,
// parseQuantifier and parseParenthesesBegin). Full terms in NOTICE.

use crate::regexp::Flags;
use std::{iter::Peekable, str::Chars};

type Input<'a> = Peekable<Chars<'a>>;

fn number(input: &mut Input<'_>) -> Option<u64> {
    let mut n = 0u64;
    input.peek()?.to_digit(10)?;
    while let Some(digit) = input.peek().and_then(|c| c.to_digit(10)) {
        input.next();
        n = n.saturating_mul(10).saturating_add(u64::from(digit));
    }
    Some(n)
}

// Legacy patterns allow a literal '{' when no complete quantifier follows.
fn bounds(input: &mut Input<'_>) -> Option<bool> {
    let mut probe = input.clone();
    let min = number(&mut probe)?;
    let max = if probe.next_if_eq(&',').is_some() {
        number(&mut probe).unwrap_or(u64::MAX)
    } else {
        min
    };
    probe.next_if_eq(&'}')?;
    *input = probe;
    Some(min <= max && min != u64::MAX)
}

// Return whether a quantifier may follow the closing parenthesis.
fn group(input: &mut Input<'_>, unicode: bool) -> Option<bool> {
    if input.next_if_eq(&'?').is_none() {
        return Some(true);
    }
    match input.next()? {
        ':' => Some(true),
        '=' | '!' => Some(!unicode),
        '<' => {
            if input.next_if(|c| matches!(c, '=' | '!')).is_some() {
                return Some(false);
            }
            for (len, c) in input.enumerate() {
                if c == '>' {
                    return (len != 0).then_some(true);
                }
                if c.is_ascii()
                    && !(c.is_ascii_alphabetic()
                        || matches!(c, '_' | '$' | '\\' | '{' | '}')
                        || (len > 0 && c.is_ascii_digit()))
                {
                    return None;
                }
            }
            None
        }
        first @ ('i' | 'm' | 's' | '-') => {
            let mut seen = String::new();
            for c in std::iter::once(first).chain(input) {
                if c == ':' {
                    return (seen != "-").then_some(true);
                }
                if !matches!(c, 'i' | 'm' | 's' | '-') || seen.contains(c) {
                    return None;
                }
                seen.push(c);
            }
            None
        }
        _ => None,
    }
}

fn class(input: &mut Input<'_>, sets: bool) -> bool {
    let mut depth = 1;
    input.next_if_eq(&'^');
    while let Some(c) = input.next() {
        match c {
            '\\' => {
                input.next();
            }
            '/' | '(' | ')' if sets => return false,
            '[' if sets => depth += 1,
            '-' if sets && input.next_if_eq(&'-').is_some() => {}
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return true;
                }
            }
            _ if input.peek() == Some(&'-') => {
                input.next();
                match input.peek().copied() {
                    Some('-') if sets => {
                        input.next();
                    }
                    Some(']' | '\\') | None => {}
                    Some(end) if end.is_ascii() && c.is_ascii() => {
                        if c > end {
                            return false;
                        }
                        input.next();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    false
}

fn unicode_escape(input: &mut Input<'_>) -> bool {
    if input.next_if_eq(&'{').is_none() {
        return (0..4).all(|_| input.next().is_some_and(|c| c.is_ascii_hexdigit()));
    }
    let mut code = 0u32;
    for (index, c) in input.enumerate() {
        if c == '}' {
            return index > 0;
        }
        let Some(digit) = c.to_digit(16) else {
            return false;
        };
        code = code * 16 + digit;
        if code > 0x10ffff {
            return false;
        }
    }
    false
}

// Structural early errors only. Keep the original UTF-16 pattern in the AST.
// This pass doesn't resolve backreferences, properties or Unicode set algebra.
pub(super) fn valid_structure(pattern: &[u16], flags: Flags) -> bool {
    let sets = flags.contains(Flags::UNICODE_SETS);
    let unicode = sets || flags.contains(Flags::UNICODE);
    let text = String::from_utf16_lossy(pattern);
    let mut input = text.chars().peekable();
    let mut groups = Vec::new();
    let mut atom = false;
    while let Some(c) = input.next() {
        atom = match c {
            '(' => {
                let Some(quantifiable) = group(&mut input, unicode) else {
                    return false;
                };
                groups.push(quantifiable);
                false
            }
            ')' => {
                let Some(quantifiable) = groups.pop() else {
                    return false;
                };
                quantifiable
            }
            '[' => {
                if !class(&mut input, sets) {
                    return false;
                }
                true
            }
            ']' | '}' if unicode => return false,
            '|' | '^' | '$' => false,
            '\\' => match input.next() {
                None => return false,
                Some('b' | 'B') => false,
                Some('u') if unicode => {
                    if !unicode_escape(&mut input) {
                        return false;
                    }
                    true
                }
                Some('p' | 'P') if unicode => {
                    if input.next() != Some('{')
                        || input.peek() == Some(&'}')
                        || !input.by_ref().any(|c| c == '}')
                    {
                        return false;
                    }
                    true
                }
                Some('x') if unicode => {
                    if !(0..2).all(|_| input.next().is_some_and(|c| c.is_ascii_hexdigit())) {
                        return false;
                    }
                    true
                }
                Some(c) if unicode && !r"^$\.*+?()[]{}|/dDsSwWfnrtvck0123456789".contains(c) => {
                    return false;
                }
                _ => true,
            },
            '*' | '+' | '?' | '{' => {
                if c == '{' {
                    match bounds(&mut input) {
                        None if !unicode => {
                            atom = true;
                            continue;
                        }
                        Some(true) => {}
                        _ => return false,
                    }
                }
                if !atom {
                    return false;
                }
                input.next_if_eq(&'?');
                false
            }
            _ => true,
        }
    }
    groups.is_empty()
}
