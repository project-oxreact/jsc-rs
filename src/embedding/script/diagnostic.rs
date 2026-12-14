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
        let offset = error.span.start.line.saturating_sub(1);
        let line = first
            .max(1)
            .saturating_add(i32::try_from(offset).unwrap_or(i32::MAX));
        Self {
            message: message(source, &error),
            line,
        }
    }
}

fn message(source: &[u16], error: &ParseError) -> String {
    let reason = error.message.as_str();
    match reason {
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
        "lexical error: UnterminatedString" => return "Unexpected EOF".into(),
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
    if matches!(
        reason,
        "expected an identifier"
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
            previous = Some(token.kind);
        }
    }
    if reason == "expected an identifier"
        && matches!(previous, Some(TokenKind::Keyword("function")))
    {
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
