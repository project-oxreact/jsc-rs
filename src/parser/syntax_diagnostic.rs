// SPDX-License-Identifier: BSD-3-Clause
//! Shell syntax errors are thrown strings. Keep parser spans independent
//! of the line where a later validation pass reports an error.
use super::*;

/// The two shell checks accept source text only. Neither goal performs
/// code generation, loading or module instantiation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ParseGoal {
    Script,
    Module,
}
impl ParseGoal {
    pub(crate) fn shell_name(self) -> &'static str {
        match self {
            Self::Script => "checkScriptSyntax",
            Self::Module => "checkModuleSyntax",
        }
    }
    pub(crate) fn check(self, source: &[u16]) -> Parsed<()> {
        match self {
            Self::Script => {
                let mut parser = script_parser(source, false, Context::Script);
                parser.shell_diagnostic = true;
                parse_script_body(parser, HashSet::new()).map(drop)
            }
            Self::Module => module::parse(source, true).map(drop),
        }
    }
}

fn unexpected(token: &TokenKind) -> String {
    match token {
        TokenKind::Eof => "Unexpected end of script".into(),
        TokenKind::Identifier(name) => format!("Unexpected identifier '{name}'"),
        TokenKind::PrivateName(name) => format!("Unexpected private name {name}"),
        TokenKind::Keyword("enum") => "Unexpected use of reserved word 'enum'".into(),
        TokenKind::Keyword(word) => format!("Unexpected keyword '{word}'"),
        TokenKind::Number { value, .. } => format!("Unexpected number '{value}'"),
        TokenKind::String(text) => format!(
            "Unexpected string literal \"{}\"",
            char::decode_utf16(text.iter().copied()).fold(String::new(), |mut result, unit| {
                use std::fmt::Write;
                match unit {
                    Ok(c) => result.push(c),
                    Err(e) => write!(result, "\\u{:04x}", e.unpaired_surrogate()).unwrap(),
                }
                result
            })
        ),
        TokenKind::Punctuator(p) => format!("Unexpected token '{p}'"),
        _ => "Unexpected token".into(),
    }
}

impl Parser<'_> {
    pub(super) fn escaped_keyword_error(&self) -> ParseError {
        self.error(&format!(
            "Unexpected escaped characters in keyword token: '{}'",
            self.lexer.spelling(self.token.span)
        ))
    }

    pub(super) fn syntax_expected(&self, detail: &str) -> ParseError {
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
    pub(crate) fn syntax_diagnostic(&self, source: &[u16]) -> String {
        let mut line = self.span.start.line;
        let token = || {
            Lexer::utf16(&source[self.span.start.offset..])
                .next_token()
                .kind
        };
        let message = match self.message.as_str() {
            text if text.starts_with("duplicate shorthand binding ") => {
                // The parser has already consumed a shorthand name when
                // validating its binding. Quote the following token.
                let mut lexer = Lexer::utf16(&source[self.span.start.offset..]);
                lexer.mode = Mode::Module;
                lexer.next_token();
                let next = lexer.next_token();
                line += next.span.start.line - 1;
                format!(
                    "{}. Cannot declare a lexical variable twice: {}.",
                    unexpected(&next.kind),
                    &text["duplicate shorthand binding ".len()..]
                )
            }
            // Simple declarations check for conflicts just after consuming
            // the identifier, before an initializer (if any) is parsed.
            text if text.starts_with("Cannot declare a parameter named ")
                || text.starts_with("Cannot declare a var variable that shadows ")
                || text.starts_with("Cannot declare a let variable twice:")
                || text.starts_with("Cannot declare a const variable twice:") =>
            {
                let mut lexer = Lexer::utf16(&source[self.span.start.offset..]);
                lexer.next_token();
                line += lexer.next_token().span.start.line - 1;
                text.into()
            }
            // The analyzer leaves the shell ParserError unset.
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
