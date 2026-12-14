// SPDX-License-Identifier: LGPL-2.0-or-later
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp
// (parseExpressionOrLabelStatement, parseBreakStatement and parseContinueStatement).
// See ../NOTICE and ../COPYING.LIB.

use super::*;

impl Parser<'_> {
    pub(super) fn starts_label(&self) -> bool {
        expression::possible_identifier(&self.token)
            && self.lexer.clone().next_token().kind == TokenKind::Punctuator(":")
    }

    // All consecutive labels share a target. In particular, continue may
    // name any label immediately enclosing the same iteration statement.
    pub(super) fn labelled_statement(&mut self, list_item: bool) -> Parsed<StmtId> {
        // At the beginning of a strict statement list item, unescaped
        // let introduces a declaration before label parsing is considered.
        if list_item && self.strict() && self.word("let") {
            self.bump();
            return Err(
                self.syntax_expected("Expected a parameter pattern or a ')' in parameter list.")
            );
        }
        let base = self.labels.len();
        let depth = self.depth - 1;
        loop {
            self.check_label_name()?;
            let name = self.identifier()?;
            self.expect(":")?;
            if let Some(index) = self
                .labels
                .iter()
                .position(|(label, scope, _)| *scope == self.function_scope && *label == name)
            {
                let detail = if index >= base {
                    format!("Attempted to redeclare the label '{name}'.")
                } else {
                    format!("Cannot find scope for the label '{name}'.")
                };
                return Err(self.syntax_expected(&detail));
            }
            self.labels
                .push((name, self.function_scope, LabelTarget::Loop(self.loops)));
            if !self.starts_label() {
                break;
            }
            self.enter()?;
        }
        let iteration = self.word("for") || self.word("while") || self.word("do");
        if !iteration {
            let target = LabelTarget::Statement(self.token.span.start.offset);
            for (_, _, label) in &mut self.labels[base..] {
                *label = target;
            }
        }
        // Annex B.3.1 permits an ordinary function after labels only
        // where the outermost label itself is a statement list item.
        let declaration = list_item && !self.strict() && self.word("function");
        if self.async_function() {
            self.bump();
            return Err(self.syntax_expected(
                "Cannot use async function declaration in single-statement context.",
            ));
        }
        if self.word("function") {
            if self.strict() {
                return Err(self.error("Function declarations are only allowed inside blocks or switch statements in strict mode."));
            }
            self.check_statement_function()?;
        }
        let body = self.statement(declaration)?;
        if !iteration {
            self.program.labelled_statements.insert(body);
        }
        self.labels.truncate(base);
        self.depth = depth;
        Ok(body)
    }

    fn check_label_name(&self) -> Parsed<()> {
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
