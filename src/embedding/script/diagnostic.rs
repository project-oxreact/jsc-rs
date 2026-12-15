// SPDX-License-Identifier: BSD-3-Clause
//! Translate common parse failures at the script API boundary. Unsupported
//! grammar and limits retain the subset parser's diagnostic.

use crate::lexer::{Lexer, TokenKind};
use crate::parser::ParseError;

#[derive(Debug)]
pub(in crate::embedding) struct Diagnostic {
    pub(in crate::embedding) message: String,
    pub(in crate::embedding) line: i32,
}

impl Diagnostic {
    pub(in crate::embedding) fn new(source: &[u16], error: ParseError, first: i32) -> Self {
        // An unclosed comment or template is found at the end of the source.
        let offset = match error.message.as_str() {
            "lexical error: UnterminatedComment" | "lexical error: UnterminatedTemplate" => {
                line_breaks(source)
            }
            _ => error.span.start.line.saturating_sub(1),
        };
        // The reference counts lines in 32 bits, which wrap.
        let line = first.max(1).wrapping_add(offset as i32);
        Self {
            message: message(source, &error),
            line,
        }
    }
}

/// Line terminators, counting a CR LF pair once.
fn line_breaks(source: &[u16]) -> usize {
    let mut previous = 0;
    source
        .iter()
        .filter(|&&unit| {
            let pair = unit == u16::from(b'\n') && previous == u16::from(b'\r');
            previous = unit;
            !pair && matches!(unit, 0x0a | 0x0d | 0x2028 | 0x2029)
        })
        .count()
}

fn message(source: &[u16], error: &ParseError) -> String {
    let reason = error.message.as_str();
    match reason {
        "invalid new.target" => {
            return "new.target is only valid inside functions or static blocks.".into();
        }
        "duplicate prototype setter" => return "Attempted to redefine __proto__ property.".into(),
        "return requires an enclosing function" => {
            return "Return statements are only valid inside functions.".into();
        }
        "break requires an enclosing loop or switch" => {
            return "'break' is only valid inside a switch or loop statement.".into();
        }
        "continue requires an enclosing loop" => {
            return "'continue' is only valid inside a loop statement.".into();
        }
        "line break after throw" => return "Cannot have a newline after 'throw'.".into(),
        "unexpected closing brace" => return "Parser error".into(),
        "lexical error: UnterminatedString"
        | "lexical error: UnterminatedTemplate"
        | "lexical error: NewlineInString" => return "Unexpected EOF".into(),
        "lexical error: UnterminatedComment" => {
            return "Multiline comment was not closed properly".into();
        }
        "lexical error: UnexpectedCharacter" => {
            let character = String::from_utf16_lossy(&source[error.span.range()]);
            return format!("Invalid character: '{character}'");
        }
        "invalid assignment or update target" => {
            let mut lexer = Lexer::utf16(&source[error.span.end.offset..]);
            if lexer.next_token().kind == TokenKind::Punctuator("=") {
                return "Left side of assignment is not a reference.".into();
            }
        }
        _ => {}
    }
    if !reason.starts_with("expected ") && !reason.starts_with("conflicting declaration") {
        return reason.into();
    }

    // Some errors need the preceding declaration keyword or name. Walk the
    // input only on this error path and never borrow the C source buffer.
    let mut previous = None;
    let mut before_previous = None;
    if matches!(
        reason,
        "expected an identifier"
            | "expected '('"
            | "expected a declaration initializer"
            | "expected an expression"
            | "expected a supported expression"
    ) || reason.starts_with("conflicting declaration")
    {
        let mut lexer = Lexer::utf16(&source[..error.span.start.offset]);
        loop {
            let token = lexer.next_token();
            if matches!(token.kind, TokenKind::Eof | TokenKind::Error(_)) {
                break;
            }
            before_previous = previous;
            previous = Some(token.kind);
        }
    }
    if reason == "expected an identifier"
        && matches!(previous, Some(TokenKind::Keyword("function")))
    {
        if let TokenKind::Keyword(keyword) = Lexer::utf16(&source[error.span.start.offset..])
            .next_token()
            .kind
        {
            return format!("Cannot use the keyword '{keyword}' as a function name.");
        }
        return "Function statements must have a name.".into();
    }
    if reason.starts_with("conflicting declaration of '")
        && let Some(TokenKind::Keyword(kind @ ("let" | "const"))) = previous
        && let Some(name) = reason.strip_prefix("conflicting declaration of ")
    {
        return format!("Cannot declare a {kind} variable twice: {name}.");
    }
    let mut lexer = Lexer::utf16(&source[error.span.start.offset..]);
    let mut token = lexer.next_token();
    if reason == "expected ';' or a line break" && token.kind == TokenKind::Punctuator(":") {
        // JSC can consume the label before diagnosing the following expression.
        token = lexer.next_token();
    }
    let after_throw = matches!(previous, Some(TokenKind::Keyword("throw")));
    let mut text = match token.kind {
        TokenKind::Eof if after_throw => return "Cannot have a newline after 'throw'.".into(),
        TokenKind::Eof => return "Unexpected end of script".into(),
        TokenKind::Punctuator(p) => format!("Unexpected token '{p}'"),
        TokenKind::Identifier(s) => format!("Unexpected identifier '{s}'"),
        TokenKind::Keyword(s) => format!("Unexpected keyword '{s}'"),
        TokenKind::Number { .. } => {
            let spelling = &source[error.span.start.offset..][token.span.range()];
            format!("Unexpected number '{}'", String::from_utf16_lossy(spelling))
        }
        _ => return reason.into(),
    };
    match (reason, previous) {
        ("expected '('", Some(TokenKind::Identifier(_)))
            if matches!(before_previous, Some(TokenKind::Keyword("function"))) =>
        {
            text.push_str(". Expected an opening '(' before a function's parameter list.")
        }
        ("expected an identifier", Some(TokenKind::Punctuator("{"))) => {
            text.push_str(". Expected a property name.")
        }
        ("expected an identifier", _) => {
            text.push_str(". Expected a parameter pattern or a ')' in parameter list.")
        }
        ("expected a declaration initializer", Some(TokenKind::Identifier(name))) => text.push_str(
            &format!(". const declared variable '{name}' must have an initializer."),
        ),
        ("expected a supported expression", Some(TokenKind::Keyword("throw"))) => {
            text.push_str(". Expected expression after 'throw'.")
        }
        _ => {}
    }
    text
}
