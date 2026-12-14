// SPDX-License-Identifier: LGPL-2.0-or-later
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp and Parser.h
// (statement lists, declarations, functions, loops, parseSwitchStatement,
// parseSwitchClauses, parseSwitchDefaultClause and ASI).
// See NOTICE and COPYING.LIB.

use super::expression::{ASSIGN, COMMA};
use super::*;

enum Body {
    Ordinary,
    Method {
        kind: MethodKind,
        derived_constructor: bool,
    },
    Arrow {
        allow_in: bool,
    },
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

    fn starts_label(&self) -> bool {
        expression::possible_identifier(&self.token)
            && self.lexer.clone().next_token().kind == TokenKind::Punctuator(":")
    }

    // All consecutive labels share a target. In particular, continue may
    // name any label immediately enclosing the same iteration statement.
    fn labelled_statement(&mut self, list_item: bool) -> Parsed<StmtId> {
        let base = self.labels.len();
        let depth = self.depth - 1;
        loop {
            let name = self.identifier()?;
            self.expect(":")?;
            if self
                .labels
                .iter()
                .any(|(label, scope, _)| *scope == self.function_scope && *label == name)
            {
                return Err(self.error("duplicate label"));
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
        if declaration {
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

    pub(super) fn statement(&mut self, list_item: bool) -> Parsed<StmtId> {
        self.enter()?;
        if self.starts_label() {
            return self.labelled_statement(list_item);
        }
        if self.at("{") {
            let block = self.required_block(None)?;
            self.depth -= 1;
            return Ok(block);
        }
        let start = self.token.span.start;
        if let Some(kind) = self.non_expression_statement(list_item)? {
            return Ok(self.finish_statement(start, kind));
        }
        // An expression statement needs only the expression's nesting
        // level. Drop the declaration/control-flow frame before descending
        // into a potentially nested function expression.
        self.depth -= 1;
        let expr = self.expression(COMMA, true)?;
        self.semicolon()?;
        Ok(self.push_statement(start, StmtKind::Expression(expr)))
    }

    fn non_expression_statement(&mut self, list_item: bool) -> Parsed<Option<StmtKind>> {
        let kind = if self.eat(";") {
            StmtKind::Empty
        } else if self.word("class") {
            if !list_item {
                return Err(self.error("class declarations require a statement list"));
            }
            StmtKind::Class(self.class(true)?)
        } else if self.word("function") || self.async_function() {
            if !list_item {
                return Err(self.error("function declaration requires a statement list"));
            }
            StmtKind::Function(self.function(true)?)
        } else if let Some(kind) = self
            .declaration_kind()
            // In a single-statement context sloppy `let` can be an
            // expression terminated by ASI. `let [` is still prohibited.
            .filter(|kind| {
                if list_item || *kind != DeclKind::Let || self.strict() {
                    return true;
                }
                let next = self.lexer.clone().next_token();
                !next.line_break_before || next.kind == TokenKind::Punctuator("[")
            })
            .or_else(|| self.resource_kind(false))
        {
            if kind.is_resource() {
                if self.scopes.len() == 1 && self.lexer.mode != Mode::Module {
                    return Err(self.error(
                        "'using' declaration is not allowed at the top level of a script or eval.",
                    ));
                }
                if self.scopes.last().unwrap().is_switch {
                    return Err(self.error("resource declaration directly in a switch clause"));
                }
            }
            if !list_item && kind != DeclKind::Var {
                return Err(self.error("lexical declaration requires a statement list"));
            }
            let decl = self.declaration(kind, true)?;
            self.semicolon()?;
            match decl.simplify() {
                Ok(simple) => StmtKind::Declaration(simple),
                Err(patterns) => StmtKind::PatternDeclaration(patterns),
            }
        } else if self.word("with") {
            if self.strict() {
                return Err(self.error("'with' statements are not valid in strict mode."));
            }
            self.bump();
            let object = self.condition()?;
            let body = self.statement(false)?;
            StmtKind::With { object, body }
        } else if self.word("if") {
            self.bump();
            let test = self.condition()?;
            let consequent = self.if_arm()?;
            let alternate = if self.word("else") {
                self.bump();
                Some(self.if_arm()?)
            } else {
                None
            };
            StmtKind::If {
                test,
                consequent,
                alternate,
            }
        } else if self.word("switch") {
            self.switch_statement()?
        } else if self.word("while") {
            self.bump();
            let test = self.condition()?;
            let body = self.loop_body()?;
            StmtKind::While { test, body }
        } else if self.word("for") {
            self.for_statement()?
        } else if self.word("break") || self.word("continue") {
            let is_break = self.word("break");
            self.bump();
            if self.loops == 0 && self.can_end() {
                if !is_break {
                    return Err(self.error("continue requires an enclosing loop"));
                }
                if !self.scopes[self.function_scope..]
                    .iter()
                    .any(|s| s.is_switch)
                {
                    return Err(self.error("break requires an enclosing loop or switch"));
                }
            }
            let jump = if !self.can_end() {
                let name = self.identifier()?;
                let (_, _, target) = self
                    .labels
                    .iter()
                    .rev()
                    .find(|(label, scope, _)| *scope == self.function_scope && *label == name)
                    .ok_or_else(|| self.error("unknown label"))?;
                Some(match target {
                    LabelTarget::Loop(depth) => StmtKind::LoopJump {
                        is_break,
                        skip: self.loops - depth - 1,
                    },
                    LabelTarget::Statement(offset) if is_break => StmtKind::LabelledBreak(*offset),
                    _ => return Err(self.error("continue requires a loop label")),
                })
            } else {
                None
            };
            self.semicolon()?;
            if let Some(jump) = jump {
                jump
            } else if is_break {
                StmtKind::Break
            } else {
                StmtKind::Continue
            }
        } else if self.word("throw") {
            self.bump();
            if self.token.line_break_before || self.token.kind == TokenKind::Eof {
                return Err(self.error("line break after throw"));
            }
            let value = self.expression(COMMA, true)?;
            self.semicolon()?;
            StmtKind::Throw(value)
        } else if self.word("try") {
            self.bump();
            let body = self.required_block(None)?;
            let handler = if self.word("catch") {
                self.bump();
                let binding = if self.eat("(") {
                    let parameter = self.catch_parameter()?;
                    self.expect(")")?;
                    Some(Box::new(parameter))
                } else {
                    None
                };
                let block = self.required_block(binding.as_deref())?;
                Some((binding, block))
            } else {
                None
            };
            let finalizer = if self.word("finally") {
                self.bump();
                Some(self.required_block(None)?)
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
            return Ok(None);
        };
        Ok(Some(kind))
    }

    fn finish_statement(&mut self, start: Position, kind: StmtKind) -> StmtId {
        self.depth -= 1;
        self.push_statement(start, kind)
    }

    pub(super) fn push_statement(&mut self, start: Position, kind: StmtKind) -> StmtId {
        let id = StmtId(self.program.statements.len());
        self.program.statements.push(Stmt {
            kind,
            span: self.span_since(start),
        });
        id
    }

    fn check_statement_function(&self) -> Parsed<()> {
        if self.lexer.clone().next_token().kind == TokenKind::Punctuator("*") {
            return Err(self.error("generator declaration requires a statement list"));
        }
        Ok(())
    }

    // Annex B treats a function in a sloppy if arm as a singleton
    // block. This exception does not apply to a bare loop body.
    fn if_arm(&mut self) -> Parsed<StmtId> {
        if self.strict() || !self.word("function") {
            return self.statement(false);
        }
        self.check_statement_function()?;
        self.enter()?;
        let start = self.token.span.start;
        self.scopes.push(Scope::default());
        let decl = self.statement(true)?;
        self.pop_block();
        Ok(self.finish_statement(start, StmtKind::Block(vec![decl])))
    }

    // Parser.h: bubbleSloppyModeFunctionHoistingCandidates. Wait until
    // the scope closes so a later lexical declaration can block a hoist.
    // The simple catch name is in vars, which deliberately permits it.
    fn pop_block(&mut self) {
        let scope = self.scopes.pop().unwrap();
        let parent = self.scopes.last_mut().unwrap();
        for id in scope.candidates {
            let name = self.program.function(id).name.as_ref().unwrap();
            if !scope.lexical.contains(name) {
                parent.candidates.push(id);
            }
        }
    }

    pub(super) fn finish_hoists(&mut self, owner: Option<FunctionId>, params: &[BindingElement]) {
        let scope = &mut self.scopes[self.function_scope];
        if scope.candidates.is_empty() {
            return;
        }
        let mut names = Vec::new();
        for param in params {
            param.names(&mut names);
        }
        let parameters: HashSet<_> = names.into_iter().map(|(name, _)| name).collect();
        let mut candidates = std::mem::take(&mut scope.candidates);
        candidates.retain(|&id| {
            let name = self.program.function(id).name.as_ref().unwrap();
            !scope.lexical.contains(name) && !parameters.contains(name.as_str())
        });
        if !candidates.is_empty() {
            self.program.sloppy_hoists.insert(owner, candidates);
        }
    }

    // A try statement and its mandatory braces share one nesting level.
    // Every statement within the block still enters its own level.
    fn required_block(&mut self, catch: Option<&BindingElement>) -> Parsed<StmtId> {
        let start = self.token.span.start;
        self.expect("{")?;
        let mut scope = Scope::default();
        // The simple parameter alone permits var redeclaration (Annex B).
        // Pattern names also block var declarations nested in this body.
        if let Some(parameter) = catch {
            let mut names = Vec::new();
            parameter.names(&mut names);
            for (name, span) in names {
                if self.strict() {
                    check_strict_binding(name, span)?;
                }
                if parameter.is_simple_parameter() {
                    scope.vars.insert(name.into());
                } else if !scope.lexical.insert(name.into()) {
                    return Err(ParseError {
                        span,
                        message: format!("Cannot declare a lexical variable twice: '{name}'."),
                    });
                }
            }
        }
        self.scopes.push(scope);
        let body = self.statement_list()?;
        self.expect("}")?;
        self.pop_block();
        Ok(self.push_statement(start, StmtKind::Block(body)))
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

    fn switch_statement(&mut self) -> Parsed<StmtKind> {
        self.bump();
        let discriminant = self.condition()?;
        self.expect("{")?;
        // All clauses share one lexical environment, including case tests.
        self.scopes.push(Scope {
            is_switch: true,
            ..Scope::default()
        });
        let mut cases = Vec::new();
        let mut has_default = false;
        while !self.at("}") {
            let start = self.token.span.start;
            let test = if self.word("case") {
                self.bump();
                Some(self.expression(COMMA, true)?)
            } else if self.word("default") {
                if has_default {
                    return Err(self.error("duplicate default clause"));
                }
                has_default = true;
                self.bump();
                None
            } else {
                return Err(self.error("expected case, default or '}'"));
            };
            self.expect(":")?;
            let mut body = Vec::new();
            while !self.word("case") && !self.word("default") && !self.at("}") {
                body.push(self.statement(true)?);
            }
            cases.push(SwitchCase {
                test,
                body,
                span: self.span_since(start),
            });
        }
        self.bump();
        self.scopes.pop();
        Ok(StmtKind::Switch {
            discriminant,
            cases,
        })
    }

    fn for_statement(&mut self) -> Parsed<StmtKind> {
        self.bump();
        let asynchronous = self.word("await");
        if asynchronous {
            if self.await_mode != KeywordMode::Operator {
                return Err(self.error("for-await-of requires an async function body"));
            }
            // A loop can suspend the module even without an await expression.
            self.top_level_await |= self.function_scope == 0;
            self.bump();
        }
        self.expect("(")?;
        self.scopes.push(Scope::default());
        // These restrictions concern the opening tokens, so parentheses
        // around an identifier change whether it can start a for-of head.
        let starts_let = self.word("let");
        let starts_async = self.contextual("async");
        let init = if self.at(";") {
            None
        } else if let Some(kind) = self.declaration_kind().or_else(|| self.resource_kind(true)) {
            Some(match self.declaration(kind, false)?.simplify() {
                Ok(simple) => ForInit::Declaration(simple),
                Err(patterns) => ForInit::PatternDeclaration(patterns),
            })
        } else {
            Some(ForInit::Expression(self.expression(COMMA, false)?))
        };
        let of = self.contextual("of");
        if asynchronous && !of {
            return Err(self.error("expected 'of' in for-await-of"));
        }
        if of || self.word("in") {
            let left = init.ok_or_else(|| self.error("expected a loop target"))?;
            match &left {
                ForInit::PatternDeclaration(decl) => {
                    if !matches!(decl.bindings.as_slice(), [binding] if binding.init.is_none()) {
                        return Err(self.error("expected one uninitialized loop pattern"));
                    }
                }
                ForInit::Declaration(decl) => {
                    if !of && decl.kind.is_resource() {
                        return Err(self.error("resource declarations are not allowed in for-in"));
                    }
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
                            || (!asynchronous
                                && starts_async
                                && matches!(target, ExprKind::Identifier(_))))
                    {
                        return Err(self.error("invalid left side of for-of"));
                    }
                    self.check_assignment_target(*id)?;
                }
            }
            self.bump();
            let right = self.expression(if of { ASSIGN } else { COMMA }, true)?;
            self.expect(")")?;
            let body = self.loop_body()?;
            self.pop_block();
            return Ok(if asynchronous {
                StmtKind::ForAwaitOf { left, right, body }
            } else if of {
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
        self.pop_block();
        Ok(StmtKind::For {
            init,
            test,
            update,
            body,
        })
    }

    // Contextual declarations require an identifier on the same line.
    // In a loop, "using of iterable" assigns to an ordinary identifier.
    fn resource_kind(&self, in_loop: bool) -> Option<DeclKind> {
        let mut lexer = self.lexer.clone();
        let kind = if self.contextual("using") {
            DeclKind::Using
        } else if self.word("await") && self.await_mode == KeywordMode::Operator {
            let using = lexer.next_token();
            if using.escaped
                || using.line_break_before
                || !matches!(&using.kind, TokenKind::Identifier(name) if name == "using")
            {
                return None;
            }
            DeclKind::AwaitUsing
        } else {
            return None;
        };
        let next = lexer.next_token();
        if next.line_break_before
            || !matches!(
                next.kind,
                TokenKind::Identifier(_) | TokenKind::Keyword("await" | "yield" | "let")
            )
        {
            return None;
        }
        // Only plain using has the for-of lookahead restriction.
        // In "for (await using of of items)" the binding is named "of".
        if in_loop
            && kind == DeclKind::Using
            && !next.escaped
            && matches!(&next.kind, TokenKind::Identifier(s) if s == "of")
            && lexer.next_token().kind != TokenKind::Punctuator("=")
        {
            return None;
        }
        Some(kind)
    }

    pub(super) fn declaration_kind(&self) -> Option<DeclKind> {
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

    pub(super) fn function(&mut self, declaration: bool) -> Parsed<FunctionId> {
        let start = self.token.span.start;
        let is_async = self.contextual("async");
        if is_async {
            self.bump();
        }
        self.bump();
        let is_generator = self.eat("*");
        if self.lexer.mode == Mode::Module && self.token.kind == TokenKind::Keyword("await") {
            return Err(self.error("Cannot declare function named 'await' in a module."));
        }
        if is_generator && !declaration && self.word("yield") {
            return Err(self.error("invalid generator function name"));
        }
        if is_async && !declaration && self.word("await") {
            return Err(self.error("invalid async function name"));
        }
        let name_span = self.token.span;
        let mut module_conflict = None;
        let block = declaration && self.scopes.len() > self.function_scope + 1;
        let name = if declaration || !self.at("(") {
            // A nested ordinary function expression parses its private
            // name in its own yield context. Declarations bind outside.
            let outer = self.yield_mode;
            if !declaration && !is_generator {
                self.yield_mode = KeywordMode::Identifier;
            }
            let name = self.identifier()?;
            self.yield_mode = outer;
            if block {
                if is_generator
                    || is_async
                    || self.strict()
                    || self
                        .scopes
                        .last_mut()
                        .unwrap()
                        .block_functions
                        .insert(name.clone())
                {
                    self.declare(DeclKind::Let, &name, name_span)?;
                }
            } else if declaration {
                if self.lexer.mode == Mode::Module && self.function_scope == 0 {
                    if let Err(mut conflict) = self.declare(DeclKind::Let, &name, name_span) {
                        let label = if is_async {
                            "an async function"
                        } else {
                            "a function"
                        };
                        conflict.message = format!(
                            "Cannot declare {label} that shadows a let/const/class/function variable '{name}'."
                        );
                        module_conflict = Some(conflict);
                    }
                } else {
                    self.declare(DeclKind::Var, &name, name_span)?;
                }
            }
            Some(name)
        } else {
            None
        };
        let (id, _) = self.function_body(
            start,
            name.map(|n| (n, name_span)),
            Body::Ordinary,
            is_async,
            is_generator,
        )?;
        if let Some(error) = module_conflict {
            return Err(error);
        }
        if block && !self.strict() && !is_async && !is_generator {
            // Skip the declaring block's own lexical binding.
            let parent = self.scopes.len() - 2;
            self.scopes[parent].candidates.push(id);
        }
        Ok(id)
    }

    pub(super) fn method(
        &mut self,
        start: Position,
        kind: MethodKind,
        derived_constructor: bool,
        is_async: bool,
        is_generator: bool,
    ) -> Parsed<FunctionId> {
        self.function_body(
            start,
            None,
            Body::Method {
                kind,
                derived_constructor,
            },
            is_async,
            is_generator,
        )
        .map(|(id, _)| id)
    }

    pub(super) fn arrow(&mut self, allow_in: bool, is_async: bool) -> Parsed<ExprKind> {
        let start = self.token.span.start;
        if is_async {
            self.bump();
        }
        let (function, expression_body) =
            self.function_body(start, None, Body::Arrow { allow_in }, is_async, false)?;
        Ok(ExprKind::Arrow {
            function,
            expression_body,
        })
    }

    fn function_body(
        &mut self,
        start: Position,
        name: Option<(String, Span)>,
        kind: Body,
        is_async: bool,
        is_generator: bool,
    ) -> Parsed<(FunctionId, bool)> {
        // Defaults and computed keys already run in the function's context.
        let outer_context = self.context;
        let outer_yield = self.yield_mode;
        self.yield_mode = if is_generator
            || (matches!(kind, Body::Arrow { .. }) && outer_yield != KeywordMode::Identifier)
        {
            KeywordMode::Reserved
        } else {
            KeywordMode::Identifier
        };
        let outer_await = self.await_mode;
        self.await_mode = if is_async
            || (matches!(kind, Body::Arrow { .. }) && outer_await != KeywordMode::Identifier)
        {
            KeywordMode::Reserved
        } else {
            KeywordMode::Identifier
        };
        self.context = match kind {
            Body::Ordinary => Context::Function,
            Body::Method {
                derived_constructor: true,
                ..
            } => Context::DerivedConstructor,
            Body::Method { .. } => Context::Method,
            Body::Arrow { .. } => match outer_context {
                Context::StaticBlock => Context::Method,
                other => other,
            },
        };
        let scope = Scope {
            enclosing_classes: match kind {
                Body::Arrow { .. } => self.scopes[self.function_scope].enclosing_classes,
                _ => self.private_scopes.len(),
            },
            ..Scope::default()
        };
        let outer_scope = self.function_scope;
        let outer_loops = self.loops;
        self.function_scope = self.scopes.len();
        self.scopes.push(scope);
        self.loops = 0;
        let params = match kind {
            Body::Arrow { .. } if !self.at("(") => {
                let span = self.token.span;
                vec![BindingElement {
                    pattern: BindingPattern::Identifier(self.identifier()?),
                    rest: false,
                    init: None,
                    span,
                }]
            }
            Body::Method { kind, .. } => self.parameters(kind)?,
            _ => self.parameters(MethodKind::Ordinary)?,
        };
        if matches!(kind, Body::Arrow { .. }) {
            if self.token.line_break_before {
                return Err(self.error("line break before arrow"));
            }
            self.expect("=>")?;
        }
        let block = self.at("{");
        if !block && !matches!(kind, Body::Arrow { .. }) {
            return Err(self.error("expected a function body"));
        }
        // A comment, literal or unmatched delimiter must not let supplied
        // formals consume body text, or end the generated parameter list early.
        if outer_scope == 0
            && self
                .dynamic_parameters_end
                .is_some_and(|end| self.end.offset != end)
        {
            return Err(self.error(
                "Parameters should match arguments offered as parameters in Function constructor.",
            ));
        }
        let simple = params.iter().all(BindingElement::is_simple_parameter);
        let outer_mode = self.lexer.mode;
        let directive = block && strict_prologue(self.lexer.clone()).is_some();
        if directive && !simple {
            return Err(self.error("strict directive with non-simple parameters"));
        }
        let strict = self.strict() || directive;
        if strict {
            if outer_mode != Mode::Module {
                self.lexer.mode = Mode::StrictScript;
            }
            if let Some((name, span)) = &name {
                check_strict_binding(name, *span)?;
            }
        }
        let mut names = Vec::new();
        for param in &params {
            param.names(&mut names);
        }
        for (param, span) in names {
            if strict {
                check_strict_binding(param, span)?;
            }
            if !self.scopes[self.function_scope].vars.insert(param.into())
                && (strict || !simple || !matches!(kind, Body::Ordinary))
            {
                if self.dynamic_parameters_end.is_some() && !simple {
                    let reason = if params.iter().any(|p| p.init.is_some()) {
                        "default parameter values"
                    } else if params
                        .iter()
                        .any(|p| !matches!(p.pattern, BindingPattern::Identifier(_)))
                    {
                        "destructuring parameters"
                    } else {
                        "a rest parameter"
                    };
                    return Err(ParseError {
                        span: Span {
                            start: self.end,
                            end: self.end,
                        },
                        message: format!(
                            "Duplicate parameter '{param}' not allowed in function with {reason}."
                        ),
                    });
                }
                return Err(ParseError {
                    span,
                    message: "duplicate parameter".into(),
                });
            }
        }
        self.yield_mode = if is_generator {
            KeywordMode::Operator
        } else {
            KeywordMode::Identifier
        };
        self.await_mode = if is_async {
            KeywordMode::Operator
        } else {
            KeywordMode::Identifier
        };
        let outer_field = self.in_field_initializer;
        self.in_field_initializer &= matches!(kind, Body::Arrow { .. });
        let body = if let Body::Arrow { allow_in } = kind
            && !block
        {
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
        let id = FunctionId(self.program.functions.len());
        self.finish_hoists(Some(id), &params);
        self.scopes.pop();
        self.function_scope = outer_scope;
        self.loops = outer_loops;
        self.context = outer_context;
        self.await_mode = outer_await;
        self.yield_mode = outer_yield;
        self.in_field_initializer = outer_field;
        self.lexer.mode = outer_mode;
        if block {
            self.expect("}")?;
        }
        let params = if simple {
            params.into_iter().map(|b| b.into_binding().name).collect()
        } else {
            self.program.parameter_patterns.insert(id, params);
            Vec::new()
        };
        self.program.functions.push(Function {
            is_async,
            is_generator,
            name: name.map(|(n, _)| n),
            params,
            body,
            strict,
            span: self.span_since(start),
        });
        Ok((id, !block))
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
