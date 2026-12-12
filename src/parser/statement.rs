// SPDX-License-Identifier: LGPL-2.0-or-later
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp and Parser.h
// (statement lists, declarations, functions, loops and ASI).
// See NOTICE and COPYING.LIB.

use super::expression::{ASSIGN, COMMA};
use super::*;

enum Body {
    Ordinary,
    Method { derived_constructor: bool },
    ArrowBlock,
    ArrowExpression { allow_in: bool },
}

impl Parser<'_> {
    pub(super) fn statement_list(&mut self) -> Parsed<Vec<StmtId>> {
        let mut body = Vec::new();
        while !self.at("}") && self.token.kind != TokenKind::Eof {
            body.push(self.statement(true)?);
        }
        Ok(body)
    }

    fn can_end(&self) -> bool {
        self.at(";")
            || self.at("}")
            || self.token.kind == TokenKind::Eof
            || self.token.line_break_before
    }

    pub(super) fn semicolon(&mut self) -> Parsed<()> {
        if !self.can_end() {
            return Err(self.error("expected ';' or a line break"));
        }
        self.eat(";");
        Ok(())
    }

    fn statement(&mut self, list_item: bool) -> Parsed<StmtId> {
        self.enter()?;
        let start = self.token.span.start;
        let kind = if self.eat(";") {
            StmtKind::Empty
        } else if self.eat("{") {
            self.scopes.push(Scope::default());
            let body = self.statement_list()?;
            self.expect("}")?;
            self.scopes.pop();
            StmtKind::Block(body)
        } else if self.word("class") {
            if !list_item {
                return Err(self.error("class declarations require a statement list"));
            }
            StmtKind::Class(self.class(true)?)
        } else if self.word("function") {
            if !list_item || self.scopes.len() != self.function_scope + 1 {
                return Err(self.error("function declarations require a script or function body"));
            }
            StmtKind::Function(self.function(true)?)
        } else if let Some(kind) = self.declaration_kind() {
            if !list_item && kind != DeclKind::Var {
                return Err(self.error("lexical declaration requires a statement list"));
            }
            let decl = self.declaration(kind, true)?;
            self.semicolon()?;
            StmtKind::Declaration(decl)
        } else if self.word("if") {
            self.bump();
            let test = self.condition()?;
            let consequent = self.statement(false)?;
            let alternate = if self.word("else") {
                self.bump();
                Some(self.statement(false)?)
            } else {
                None
            };
            StmtKind::If {
                test,
                consequent,
                alternate,
            }
        } else if self.word("while") {
            self.bump();
            let test = self.condition()?;
            let body = self.loop_body()?;
            StmtKind::While { test, body }
        } else if self.word("for") {
            self.for_statement()?
        } else if self.word("break") || self.word("continue") {
            if self.loops == 0 {
                return Err(self.error("break and continue require an enclosing loop"));
            }
            let is_break = self.word("break");
            self.bump();
            self.semicolon()?;
            if is_break {
                StmtKind::Break
            } else {
                StmtKind::Continue
            }
        } else if self.word("throw") {
            self.bump();
            if self.token.line_break_before {
                return Err(self.error("line break after throw"));
            }
            let value = self.expression(COMMA, true)?;
            self.semicolon()?;
            StmtKind::Throw(value)
        } else if self.word("try") {
            self.bump();
            let body = self.required_block()?;
            let handler = if self.word("catch") {
                self.bump();
                let binding = if self.eat("(") {
                    let span = self.token.span;
                    let name = self.identifier()?;
                    if self.strict() {
                        check_strict_binding(&name, span)?;
                    }
                    self.expect(")")?;
                    Some(name)
                } else {
                    None
                };
                let block = self.required_block()?;
                // A simple catch parameter permits var redeclarations,
                // but no lexical declaration in the same block.
                if let (Some(name), StmtKind::Block(body)) =
                    (&binding, &self.program.stmt(block).kind)
                {
                    for &id in body {
                        let item = self.program.stmt(id);
                        if let StmtKind::Class(class) = &item.kind
                            && class.name.as_ref() == Some(name)
                        {
                            return Err(ParseError {
                                span: item.span,
                                message: "duplicate catch binding".into(),
                            });
                        }
                        if let StmtKind::Declaration(d) = &item.kind
                            && d.kind != DeclKind::Var
                            && let Some(b) = d.bindings.iter().find(|b| &b.name == name)
                        {
                            return Err(ParseError {
                                span: b.span,
                                message: "duplicate catch binding".into(),
                            });
                        }
                    }
                }
                Some((binding, block))
            } else {
                None
            };
            let finalizer = if self.word("finally") {
                self.bump();
                Some(self.required_block()?)
            } else {
                None
            };
            if handler.is_none() && finalizer.is_none() {
                return Err(self.error("expected catch or finally"));
            }
            StmtKind::Try {
                body,
                handler,
                finalizer,
            }
        } else if self.word("do") {
            self.bump();
            let body = self.loop_body()?;
            if !self.word("while") {
                return Err(self.error("expected while after do body"));
            }
            self.bump();
            let test = self.condition()?;
            self.eat(";");
            StmtKind::DoWhile { body, test }
        } else if self.word("debugger") {
            self.bump();
            self.semicolon()?;
            StmtKind::Debugger
        } else if self.word("return") {
            if self.function_scope == 0 || self.context == Context::StaticBlock {
                return Err(self.error("return requires an enclosing function"));
            }
            self.bump();
            let value = if self.can_end() {
                None
            } else {
                Some(self.expression(COMMA, true)?)
            };
            self.semicolon()?;
            StmtKind::Return(value)
        } else {
            let expr = self.expression(COMMA, true)?;
            self.semicolon()?;
            StmtKind::Expression(expr)
        };
        self.depth -= 1;
        let id = StmtId(self.program.statements.len());
        self.program.statements.push(Stmt {
            kind,
            span: self.span_since(start),
        });
        Ok(id)
    }

    fn required_block(&mut self) -> Parsed<StmtId> {
        if !self.at("{") {
            return Err(self.error("expected a block"));
        }
        self.statement(false)
    }

    fn condition(&mut self) -> Parsed<ExprId> {
        self.expect("(")?;
        let test = self.expression(COMMA, true)?;
        self.expect(")")?;
        Ok(test)
    }

    fn loop_body(&mut self) -> Parsed<StmtId> {
        self.loops += 1;
        let body = self.statement(false)?;
        self.loops -= 1;
        Ok(body)
    }

    fn for_statement(&mut self) -> Parsed<StmtKind> {
        self.bump();
        self.expect("(")?;
        self.scopes.push(Scope::default());
        // These restrictions concern the opening tokens, so parentheses
        // around an identifier change whether it can start a for-of head.
        let starts_let = self.word("let");
        let starts_async = self.contextual("async");
        let init = if self.at(";") {
            None
        } else if let Some(kind) = self.declaration_kind() {
            Some(ForInit::Declaration(self.declaration(kind, false)?))
        } else {
            Some(ForInit::Expression(self.expression(COMMA, false)?))
        };
        let of = self.contextual("of");
        if of || self.word("in") {
            let left = init.ok_or_else(|| self.error("expected a loop target"))?;
            match &left {
                ForInit::Declaration(decl) => {
                    let [binding] = decl.bindings.as_slice() else {
                        return Err(self.error("expected a single loop binding"));
                    };
                    // Annex B permits an initializer only for a simple var
                    // binding in a non-strict for-in statement.
                    if binding.init.is_some() && (of || self.strict() || decl.kind != DeclKind::Var)
                    {
                        return Err(self.error("invalid initializer in loop binding"));
                    }
                }
                ForInit::Expression(id) => {
                    let target = &self.program.expr(*id).kind;
                    if of
                        && (starts_let
                            || (starts_async && matches!(target, ExprKind::Identifier(_))))
                    {
                        return Err(self.error("invalid left side of for-of"));
                    }
                    // JSC defers the reference error for sloppy call targets.
                    if self.strict() || !matches!(target, ExprKind::Call { .. }) {
                        self.check_target(*id)?;
                    }
                }
            }
            self.bump();
            let right = self.expression(if of { ASSIGN } else { COMMA }, true)?;
            self.expect(")")?;
            let body = self.loop_body()?;
            self.scopes.pop();
            return Ok(if of {
                StmtKind::ForOf { left, right, body }
            } else {
                StmtKind::ForIn { left, right, body }
            });
        }
        // Neither separator in a classic for header is eligible for ASI.
        self.expect(";")?;
        let test = if self.at(";") {
            None
        } else {
            Some(self.expression(COMMA, true)?)
        };
        self.expect(";")?;
        let update = if self.at(")") {
            None
        } else {
            Some(self.expression(COMMA, true)?)
        };
        self.expect(")")?;
        let body = self.loop_body()?;
        self.scopes.pop();
        Ok(StmtKind::For {
            init,
            test,
            update,
            body,
        })
    }

    fn declaration_kind(&self) -> Option<DeclKind> {
        if self.word("var") {
            Some(DeclKind::Var)
        } else if self.word("const") {
            Some(DeclKind::Const)
        } else if self.word("let")
            && (self.strict()
                || matches!(
                    self.lexer.clone().next_token().kind,
                    TokenKind::Identifier(_)
                        | TokenKind::Keyword("yield" | "await" | "let")
                        | TokenKind::Punctuator("[" | "{")
                ))
        {
            Some(DeclKind::Let)
        } else {
            None
        }
    }

    pub(super) fn declare(&mut self, kind: DeclKind, name: &str, span: Span) -> Parsed<()> {
        let conflict = if kind == DeclKind::Var {
            let mut conflict = false;
            for scope in &mut self.scopes[self.function_scope..] {
                if scope.lexical.contains(name) {
                    conflict = true;
                    break;
                }
                scope.vars.insert(name.into());
            }
            conflict
        } else {
            let scope = self.scopes.last_mut().unwrap();
            scope.vars.contains(name) || !scope.lexical.insert(name.into())
        };
        if conflict {
            return Err(ParseError {
                span,
                message: format!("conflicting declaration of '{name}'"),
            });
        }
        Ok(())
    }

    fn declaration(&mut self, kind: DeclKind, allow_in: bool) -> Parsed<Declaration> {
        self.bump();
        let mut bindings = Vec::new();
        loop {
            let span = self.token.span;
            let name = self.identifier()?;
            if kind != DeclKind::Var && name == "let" {
                return Err(ParseError {
                    span,
                    message: "invalid lexical binding 'let'".into(),
                });
            }
            if self.strict() {
                check_strict_binding(&name, span)?;
            }
            self.declare(kind, &name, span)?;
            let init = if self.eat("=") {
                Some(self.expression(ASSIGN, allow_in)?)
            } else if kind == DeclKind::Const
                && (allow_in || !(self.word("in") || self.contextual("of")))
            {
                return Err(self.error("const requires an initializer"));
            } else {
                None
            };
            bindings.push(Binding {
                name,
                init,
                span: self.span_since(span.start),
            });
            if !self.eat(",") {
                break;
            }
        }
        Ok(Declaration { kind, bindings })
    }

    pub(super) fn function(&mut self, declaration: bool) -> Parsed<FunctionId> {
        let start = self.token.span.start;
        self.bump();
        let name_span = self.token.span;
        let name = if declaration || !self.at("(") {
            let name = self.identifier()?;
            if declaration {
                self.declare(DeclKind::Var, &name, name_span)?;
            }
            Some(name)
        } else {
            None
        };
        let params = self.parameters()?;
        self.function_body(start, name.map(|n| (n, name_span)), params, Body::Ordinary)
    }

    fn parameters(&mut self) -> Parsed<Vec<(String, Span)>> {
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.at(")") {
            let span = self.token.span;
            params.push((self.identifier()?, span));
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(params)
    }

    pub(super) fn method(
        &mut self,
        start: Position,
        kind: MethodKind,
        derived_constructor: bool,
    ) -> Parsed<FunctionId> {
        let params = match kind {
            MethodKind::Ordinary => self.parameters()?,
            MethodKind::Getter | MethodKind::Setter => {
                self.expect("(")?;
                let mut params = Vec::new();
                if kind == MethodKind::Setter {
                    let span = self.token.span;
                    params.push((self.identifier()?, span));
                }
                self.expect(")")?;
                params
            }
        };
        self.function_body(
            start,
            None,
            params,
            Body::Method {
                derived_constructor,
            },
        )
    }

    pub(super) fn arrow(&mut self, allow_in: bool) -> Parsed<ExprKind> {
        let span = self.token.span;
        let params = if self.at("(") {
            self.parameters()?
        } else {
            vec![(self.identifier()?, span)]
        };
        self.expect("=>")?;
        let expression_body = !self.at("{");
        let body = if expression_body {
            Body::ArrowExpression { allow_in }
        } else {
            Body::ArrowBlock
        };
        let function = self.function_body(span.start, None, params, body)?;
        Ok(ExprKind::Arrow {
            function,
            expression_body,
        })
    }

    fn function_body(
        &mut self,
        start: Position,
        name: Option<(String, Span)>,
        params: Vec<(String, Span)>,
        kind: Body,
    ) -> Parsed<FunctionId> {
        let block = !matches!(kind, Body::ArrowExpression { .. });
        if block && !self.at("{") {
            return Err(self.error("expected a function body"));
        }
        // Only a block has a directive prologue. Switch before reading the
        // first body token and restore before reading past the matching '}'.
        let outer_mode = self.lexer.mode;
        let strict = self.strict() || (block && strict_prologue(self.lexer.clone()));
        if strict {
            self.lexer.mode = Mode::StrictScript;
            if let Some((name, span)) = &name {
                check_strict_binding(name, *span)?;
            }
        }

        let outer_context = self.context;
        self.context = match kind {
            Body::Ordinary => Context::Function,
            Body::Method {
                derived_constructor: true,
            } => Context::DerivedConstructor,
            Body::Method { .. } => Context::Method,
            Body::ArrowBlock | Body::ArrowExpression { .. } => match outer_context {
                // A nested arrow can return and inherits the block's super binding.
                Context::StaticBlock => Context::Method,
                other => other,
            },
        };
        let mut scope = Scope {
            enclosing_classes: match kind {
                Body::ArrowBlock | Body::ArrowExpression { .. } => {
                    self.scopes[self.function_scope].enclosing_classes
                }
                _ => self.private_scopes.len(),
            },
            ..Scope::default()
        };
        for (param, span) in &params {
            if strict {
                check_strict_binding(param, *span)?;
            }
            if !scope.vars.insert(param.clone()) && (strict || !matches!(kind, Body::Ordinary)) {
                return Err(ParseError {
                    span: *span,
                    message: if strict {
                        "duplicate strict-mode parameter"
                    } else if matches!(kind, Body::Method { .. }) {
                        "duplicate method parameter"
                    } else {
                        "duplicate arrow parameter"
                    }
                    .into(),
                });
            }
        }
        let outer_scope = self.function_scope;
        let outer_loops = self.loops;
        self.function_scope = self.scopes.len();
        self.scopes.push(scope);
        self.loops = 0;
        let body = if let Body::ArrowExpression { allow_in } = kind {
            let value = self.expression(ASSIGN, allow_in)?;
            let id = StmtId(self.program.statements.len());
            self.program.statements.push(Stmt {
                kind: StmtKind::Return(Some(value)),
                span: self.program.expr(value).span,
            });
            vec![id]
        } else {
            self.bump();
            self.statement_list()?
        };
        self.scopes.pop();
        self.function_scope = outer_scope;
        self.loops = outer_loops;
        self.context = outer_context;
        self.lexer.mode = outer_mode;
        if block {
            self.expect("}")?;
        }
        let id = FunctionId(self.program.functions.len());
        self.program.functions.push(Function {
            name: name.map(|(n, _)| n),
            params: params.into_iter().map(|(name, _)| name).collect(),
            body,
            strict,
            span: self.span_since(start),
        });
        Ok(id)
    }
}

// A body's own directive can retroactively restrict names that were lexed
// under the containing script's sloppy keyword rules.
pub(super) fn check_strict_binding(name: &str, span: Span) -> Parsed<()> {
    if matches!(
        name,
        "eval"
            | "arguments"
            | "let"
            | "yield"
            | "implements"
            | "interface"
            | "package"
            | "private"
            | "protected"
            | "public"
            | "static"
    ) {
        return Err(ParseError {
            span,
            message: format!("invalid strict-mode binding '{name}'"),
        });
    }
    Ok(())
}
