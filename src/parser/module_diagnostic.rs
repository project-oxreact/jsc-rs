// SPDX-License-Identifier: BSD-3-Clause
//! Shell module errors are thrown strings. Keep parser spans independent
//! of the line where a later validation pass reports an error.
use super::*;

fn unexpected(token: &TokenKind) -> String {
    match token {
        TokenKind::Eof => "Unexpected end of script".into(),
        TokenKind::Identifier(name) => format!("Unexpected identifier '{name}'"),
        TokenKind::Keyword("enum") => "Unexpected use of reserved word 'enum'".into(),
        TokenKind::Keyword(word) => format!("Unexpected keyword '{word}'"),
        TokenKind::Number { value, .. } => format!("Unexpected number '{value}'"),
        TokenKind::String(text) => format!(
            "Unexpected string literal \"{}\"",
            String::from_utf16_lossy(text)
        ),
        TokenKind::Punctuator(p) => format!("Unexpected token '{p}'"),
        _ => "Unexpected token".into(),
    }
}

impl Parser<'_> {
    pub(super) fn module_expected(&self, detail: &str) -> ParseError {
        let mut message = unexpected(&self.token.kind);
        if !detail.is_empty() && self.token.kind != TokenKind::Eof {
            message.push_str(". ");
            message.push_str(detail);
        }
        ParseError {
            span: self.token.span,
            message,
        }
    }
}

impl ParseError {
    pub(crate) fn module_diagnostic(&self, source: &[u16]) -> String {
        let line = self.span.start.line;
        let token = || {
            Lexer::utf16(&source[self.span.start.offset..])
                .next_token()
                .kind
        };
        let message = match self.message.as_str() {
            // The pinned analyzer fails after the parser has returned,
            // leaving the shell ParserError unset.
            "invalid import attribute" => return "SyntaxError: :-1".into(),
            "return requires an enclosing function" => {
                "Return statements are only valid inside functions.".into()
            }
            "invalid new.target" => {
                "new.target is only valid inside functions or static blocks.".into()
            }
            "cannot construct import directly" => "Cannot use new with import.".into(),
            "line break after throw" => "Cannot have a newline after 'throw'.".into(),
            "invalid local export name" => "Cannot use keyword as exported variable name.".into(),
            "expected an export declaration" => format!(
                "{}. Expected either a declaration or a variable statement.",
                unexpected(&token())
            ),
            "duplicate export 'default'" => "Only one 'default' export is allowed.".into(),
            text if text.starts_with("duplicate export ") => format!(
                "Cannot export a duplicate name {}.",
                &text["duplicate export ".len()..]
            ),
            text if text.starts_with("undeclared export ") => {
                format!(
                    "Exported binding {} needs to refer to a top-level declared variable.",
                    &text["undeclared export ".len()..]
                )
            }
            text if text.starts_with("invalid strict-mode binding ") => {
                let name = text["invalid strict-mode binding ".len()..].trim_matches('\'');
                format!("Cannot declare a variable named {name} in strict mode.")
            }
            text if text.ends_with('.') || text.starts_with("Unexpected ") => text.into(),
            _ => unexpected(&token()),
        };
        format!("SyntaxError: {message}:{line}")
    }
}
