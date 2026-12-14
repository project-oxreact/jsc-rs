// SPDX-License-Identifier: LGPL-2.0-or-later
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp
// (parseExpressionOrLabelStatement, parseBreakStatement and parseContinueStatement).
// See ../NOTICE and ../COPYING.LIB.

use super::*;

impl Parser<'_> {
    pub(super) fn check_label_name(&self) -> Parsed<()> {
        let message = match self.token.kind {
            TokenKind::Keyword("await") if self.context == Context::StaticBlock => {
                "Unexpected identifier 'await'. Cannot use 'await' within static block."
            }
            TokenKind::Keyword("await")
                if self.function_scope != 0 && self.await_mode != KeywordMode::Identifier =>
            {
                "Cannot use 'await' as a label in an async function."
            }
            TokenKind::Keyword("await") if self.lexer.mode == Mode::Module => {
                "Cannot use 'await' as a label in a module."
            }
            TokenKind::Keyword("yield") if self.context == Context::StaticBlock => {
                "Unexpected keyword 'yield'. Cannot use 'yield' within static block."
            }
            TokenKind::Keyword("yield") if self.strict() => {
                "Cannot use 'yield' as a label in strict mode."
            }
            TokenKind::Keyword("yield") if self.yield_mode != KeywordMode::Identifier => {
                "Cannot use 'yield' as a label in a generator function."
            }
            TokenKind::Keyword("let") if self.strict() => {
                "Cannot use 'let' as a label in strict mode."
            }
            _ => return Ok(()),
        };
        Err(if self.token.escaped {
            self.escaped_keyword_error()
        } else {
            self.error(message)
        })
    }

    pub(super) fn jump_statement(&mut self) -> Parsed<StmtKind> {
        let is_break = self.word("break");
        let keyword = if is_break { "break" } else { "continue" };
        self.bump();
        let valid = self.loops != 0
            || (is_break
                && self.scopes[self.function_scope..]
                    .iter()
                    .any(|s| s.is_switch));
        if self.context == Context::StaticBlock && !valid {
            return Err(self.error(&format!("'{keyword}' cannot cross static block boundary.")));
        }
        if self.can_end() {
            self.semicolon()?;
            if !valid {
                return Err(self.error(if is_break {
                    "'break' is only valid inside a switch or loop statement."
                } else {
                    "'continue' is only valid inside a loop statement."
                }));
            }
            return Ok(if is_break {
                StmtKind::Break
            } else {
                StmtKind::Continue
            });
        }
        // Resolve the target while the label is still the current token.
        // Advancing first can move a diagnostic across a line terminator.
        let name = match &self.token.kind {
            TokenKind::Identifier(name) => name.as_str(),
            TokenKind::Keyword("await") => "await",
            TokenKind::Keyword("yield")
                if !self.strict() && self.yield_mode == KeywordMode::Identifier =>
            {
                "yield"
            }
            TokenKind::Keyword("let") if !self.strict() => "let",
            TokenKind::Keyword(_) if self.token.escaped => {
                return Err(self.escaped_keyword_error());
            }
            _ => {
                return Err(self.syntax_expected(&format!(
                    "Expected an identifier as the target for a {keyword} statement."
                )));
            }
        };
        let (_, _, target) = self
            .labels
            .iter()
            .rev()
            .find(|(label, scope, _)| *scope == self.function_scope && label == name)
            .ok_or_else(|| self.error(&format!("Cannot use the undeclared label '{name}'.")))?;
        let jump = match target {
            LabelTarget::Loop(depth) => StmtKind::LoopJump {
                is_break,
                skip: self.loops - depth - 1,
            },
            LabelTarget::Statement(offset) if is_break => StmtKind::LabelledBreak(*offset),
            _ => {
                return Err(self.error(&format!(
                    "Cannot continue to the label '{name}' as it is not targeting a loop."
                )));
            }
        };
        self.bump();
        if !self.can_end() {
            return Err(self.syntax_expected(&format!(
                "Expected a ';' following a targeted {keyword} statement."
            )));
        }
        self.semicolon()?;
        Ok(jump)
    }
}
