// SPDX-License-Identifier: LGPL-2.0-or-later AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp (expression
// grammar) and ParserTokens.h (precedence). See NOTICE and COPYING.LIB.

use super::*;
use crate::lexer::Goal;
use crate::regexp::parse_flags_latin1;

pub(super) const COMMA: u8 = 1;
pub(super) const ASSIGN: u8 = 2;
const CONDITIONAL: u8 = 3;
const OR: u8 = 4;
const AND: u8 = 5;
const BIT_OR: u8 = 6;
const RELATIONAL: u8 = 10;
const POWER: u8 = 14;
const PREFIX: u8 = POWER + 1;

fn binary(token: &Token) -> Option<(BinaryOp, u8)> {
    use BinaryOp::*;
    let text = match token.kind {
        TokenKind::Punctuator(p) => p,
        TokenKind::Keyword(k) if !token.escaped => k,
        _ => return None,
    };
    Some(match text {
        "," => (Comma, COMMA),
        "||" => (Or, OR),
        "??" => (Nullish, OR),
        "&&" => (And, AND),
        "|" => (BitOr, BIT_OR),
        "^" => (BitXor, 7),
        "&" => (BitAnd, 8),
        "==" => (Eq, 9),
        "!=" => (Ne, 9),
        "===" => (StrictEq, 9),
        "!==" => (StrictNe, 9),
        "<" => (Lt, RELATIONAL),
        "<=" => (Le, RELATIONAL),
        ">" => (Gt, RELATIONAL),
        ">=" => (Ge, RELATIONAL),
        "in" => (In, RELATIONAL),
        "instanceof" => (Instanceof, RELATIONAL),
        "<<" => (Shl, 11),
        ">>" => (Shr, 11),
        ">>>" => (UShr, 11),
        "+" => (Add, 12),
        "-" => (Sub, 12),
        "*" => (Mul, 13),
        "/" => (Div, 13),
        "%" => (Rem, 13),
        "**" => (Pow, POWER),
        _ => return None,
    })
}

fn assignment(token: &Token) -> Option<AssignOp> {
    use AssignOp::*;
    let TokenKind::Punctuator(p) = token.kind else {
        return None;
    };
    Some(match p {
        "=" => Assign,
        "+=" => Add,
        "-=" => Sub,
        "*=" => Mul,
        "/=" => Div,
        "%=" => Rem,
        "**=" => Pow,
        "<<=" => Shl,
        ">>=" => Shr,
        ">>>=" => UShr,
        "&=" => BitAnd,
        "|=" => BitOr,
        "^=" => BitXor,
        "&&=" => And,
        "||=" => Or,
        "??=" => Nullish,
        _ => return None,
    })
}

fn unary(token: &Token) -> Option<UnaryOp> {
    use UnaryOp::*;
    Some(match token.kind {
        TokenKind::Punctuator("+") => Plus,
        TokenKind::Punctuator("-") => Minus,
        TokenKind::Punctuator("!") => Not,
        TokenKind::Punctuator("~") => BitNot,
        TokenKind::Keyword("typeof") if !token.escaped => Typeof,
        TokenKind::Keyword("void") if !token.escaped => Void,
        TokenKind::Keyword("delete") if !token.escaped => Delete,
        _ => return None,
    })
}

fn update(token: &Token) -> Option<UpdateOp> {
    match token.kind {
        TokenKind::Punctuator("++") => Some(UpdateOp::Increment),
        TokenKind::Punctuator("--") => Some(UpdateOp::Decrement),
        _ => None,
    }
}

pub(super) fn possible_identifier(token: &Token) -> bool {
    matches!(
        token.kind,
        TokenKind::Identifier(_) | TokenKind::Keyword("let" | "await" | "yield")
    )
}

pub(super) fn continues_string(token: &Token) -> bool {
    binary(token).is_some()
        || assignment(token).is_some()
        || matches!(
            token.kind,
            TokenKind::Punctuator("." | "?." | "[" | "(" | "?") | TokenKind::Template { .. }
        )
}

impl Parser<'_> {
    fn add_expr(&mut self, start: Position, kind: ExprKind) -> ExprId {
        let id = ExprId(self.program.expressions.len());
        let divot = match &kind {
            ExprKind::Identifier(_)
            | ExprKind::Unary {
                op: UnaryOp::Delete,
                ..
            } => self.end.offset,
            ExprKind::Binary {
                op: BinaryOp::In | BinaryOp::Instanceof,
                right,
                ..
            } => self.program.expr(*right).span.start.offset,
            ExprKind::Unary {
                op: UnaryOp::Await,
                argument: target,
            }
            | ExprKind::Assignment { target, .. }
            | ExprKind::Update {
                argument: target, ..
            } => self.program.expr(*target).divot,
            _ => start.offset,
        };
        self.program.expressions.push(Expr {
            divot,
            kind,
            span: self.span_since(start),
        });
        id
    }

    // Annex B permits a call as a simple target only outside strict code.
    // Keep check_target strict for logical assignments and nested patterns.
    pub(super) fn check_simple_target(&self, id: ExprId) -> Parsed<()> {
        if !self.strict() && matches!(self.program.expr(id).kind, ExprKind::Call { .. }) {
            return Ok(());
        }
        self.check_target(id)
    }

    pub(super) fn check_target(&self, id: ExprId) -> Parsed<()> {
        let expr = self.program.expr(id);
        let message = match &expr.kind {
            ExprKind::Identifier(name)
                if self.strict() && matches!(name.as_str(), "arguments" | "eval") =>
            {
                "invalid strict-mode assignment target"
            }
            ExprKind::Identifier(_) | ExprKind::Member { .. } => return Ok(()),
            ExprKind::ImportMeta => {
                "import.meta can't be the left hand side of an assignment expression."
            }
            _ => "invalid assignment or update target",
        };
        Err(ParseError {
            span: expr.span,
            message: message.into(),
        })
    }

    // Climb binding powers. The comma operator and assignment expressions
    // share this entry so list grammars can exclude unparenthesized commas.
    pub(super) fn expression(&mut self, min: u8, allow_in: bool) -> Parsed<ExprId> {
        self.enter()?;
        let start = self.token.span.start;
        let mut left = self.assignment_or_higher(min.max(ASSIGN), allow_in)?;
        // An unparenthesized arrow ends an assignment expression. Only
        // commas can extend it here, including after a block body.
        while min == COMMA && self.eat(",") {
            let right = self.assignment_or_higher(ASSIGN, allow_in)?;
            left = self.add_expr(
                start,
                ExprKind::Binary {
                    op: BinaryOp::Comma,
                    left,
                    right,
                },
            );
        }
        self.depth -= 1;
        Ok(left)
    }

    // Probe only the supported binding syntax. A failed probe leaves the
    // cursor and arenas untouched for ordinary parenthesized expressions.
    fn arrow_head(&mut self) -> bool {
        if self.context == Context::StaticBlock {
            if self.word("await") {
                return false;
            }
            if self.at("(") {
                return self.pattern_arrow_head();
            }
        }
        let mut probe = self.lexer.clone();
        if self.at("(") {
            let mut next = probe.next_token();
            while possible_identifier(&next) {
                next = probe.next_token();
                if next.kind != TokenKind::Punctuator(",") {
                    break;
                }
                next = probe.next_token();
            }
            if matches!(next.kind, TokenKind::Punctuator("=" | "..." | "[" | "{")) {
                return self.pattern_arrow_head();
            }
            if next.kind != TokenKind::Punctuator(")") {
                return false;
            }
        } else if !possible_identifier(&self.token) {
            return false;
        }
        let arrow = probe.next_token();
        arrow.kind == TokenKind::Punctuator("=>") && !arrow.line_break_before
    }

    fn assignment_or_higher(&mut self, min: u8, allow_in: bool) -> Parsed<ExprId> {
        let start = self.token.span.start;
        // Yield binds at assignment precedence. A line terminator
        // separates even a following star from the yield expression.
        if min == ASSIGN && self.yield_mode == KeywordMode::Operator && self.word("yield") {
            return self.yield_expression(start, allow_in);
        }
        if min == ASSIGN && self.arrow_head() {
            let kind = self.arrow(allow_in, false)?;
            return Ok(self.add_expr(start, kind));
        }
        if min == ASSIGN && self.contextual("async") {
            let mut probe = self.head_probe();
            probe.bump();
            let arrow = !probe.token.line_break_before && probe.arrow_head();
            self.arrow_heads = probe.arrow_heads;
            if arrow {
                let kind = self.arrow(allow_in, true)?;
                return Ok(self.add_expr(start, kind));
            }
        }
        let prefix = if self.await_mode == KeywordMode::Operator && self.word("await") {
            self.top_level_await |= self.function_scope == 0;
            Some(UnaryOp::Await)
        } else {
            unary(&self.token)
        };
        let left = if matches!(self.token.kind, TokenKind::PrivateName(_)) {
            if !allow_in || min > RELATIONAL {
                return Err(self.error("unexpected private name"));
            }
            let name = self.private_reference()?;
            if !self.word("in") {
                return Err(self.error("expected 'in' after private name"));
            }
            self.bump();
            let object = self.expression(RELATIONAL + 1, true)?;
            self.add_expr(start, ExprKind::PrivateIn { name, object })
        } else {
            self.prefix(start, prefix)?
        };
        if prefix.is_some() && self.at("**") {
            return Err(self.error("parenthesize unary operand before '**'"));
        }
        self.expression_tail(start, left, min, allow_in)
    }

    fn yield_expression(&mut self, start: Position, allow_in: bool) -> Parsed<ExprId> {
        self.bump();
        let bare = self.token.line_break_before
            || matches!(
                self.token.kind,
                TokenKind::Eof | TokenKind::Punctuator(";" | "," | ":" | ")" | "]" | "}")
            );
        let delegate = !bare && self.eat("*");
        let value = if bare {
            None
        } else {
            Some(self.expression(ASSIGN, allow_in)?)
        };
        Ok(self.add_expr(start, ExprKind::Yield { value, delegate }))
    }

    // Keep the precedence loop off the stack during nested arrow probes.
    fn expression_tail(
        &mut self,
        start: Position,
        mut left: ExprId,
        min: u8,
        allow_in: bool,
    ) -> Parsed<ExprId> {
        let mut coalescing = None;
        while let Some((op, precedence)) = binary(&self.token) {
            if precedence < min || (!allow_in && op == BinaryOp::In) {
                break;
            }
            // Both sides of ?? are at most bitwise expressions. Keep
            // && and || visible at this level to diagnose illegal mixes.
            if matches!(op, BinaryOp::Or | BinaryOp::And | BinaryOp::Nullish) {
                let is_nullish = op == BinaryOp::Nullish;
                if coalescing.is_some_and(|previous| previous != is_nullish) {
                    return Err(self.error("parenthesize mixed '??' and logical operators"));
                }
                coalescing = Some(is_nullish);
            }
            self.bump();
            let right_min = match op {
                BinaryOp::Pow => precedence,
                BinaryOp::Nullish => BIT_OR,
                _ => precedence + 1,
            };
            let right = self.expression(right_min, allow_in)?;
            left = self.add_expr(start, ExprKind::Binary { op, left, right });
        }

        // The right operand consumes a complete assignment expression.
        // Resuming the binary loop here would accept 'a = x => {} + 1'.
        if min <= CONDITIONAL && self.eat("?") {
            // The consequent allows 'in' even in a for initializer.
            let consequent = self.expression(ASSIGN, true)?;
            self.expect(":")?;
            let alternate = self.expression(ASSIGN, allow_in)?;
            left = self.add_expr(
                start,
                ExprKind::Conditional {
                    test: left,
                    consequent,
                    alternate,
                },
            );
        } else if min <= ASSIGN
            && let Some(op) = assignment(&self.token)
        {
            match op {
                AssignOp::Assign => self.check_assignment_target(left)?,
                AssignOp::And | AssignOp::Or | AssignOp::Nullish => self.check_target(left)?,
                _ => self.check_simple_target(left)?,
            }
            self.bump();
            let value = self.expression(ASSIGN, allow_in)?;
            left = self.add_expr(
                start,
                ExprKind::Assignment {
                    op,
                    target: left,
                    value,
                },
            );
        }
        Ok(left)
    }

    fn prefix(&mut self, start: Position, prefix: Option<UnaryOp>) -> Parsed<ExprId> {
        if let Some(op) = prefix {
            self.bump();
            let argument = self.expression(PREFIX, true)?;
            let target = match self.program.expr(argument).kind {
                ExprKind::OptionalChain(inner) => inner,
                _ => argument,
            };
            if op == UnaryOp::Delete
                && let ExprKind::Member {
                    property: Property::Private(name),
                    ..
                } = &self.program.expr(target).kind
            {
                return Err(ParseError {
                    span: self.span_since(start),
                    message: format!("Cannot delete private field {name}."),
                });
            }
            if op == UnaryOp::Delete
                && self.strict()
                && matches!(self.program.expr(argument).kind, ExprKind::Identifier(_))
            {
                return Err(ParseError {
                    span: self.span_since(start),
                    message: "cannot delete a name in strict mode".into(),
                });
            }
            return Ok(self.add_expr(start, ExprKind::Unary { op, argument }));
        }
        if let Some(op) = update(&self.token) {
            self.bump();
            let argument = self.expression(PREFIX, true)?;
            self.check_simple_target(argument)?;
            return Ok(self.add_expr(
                start,
                ExprKind::Update {
                    op,
                    argument,
                    prefix: true,
                },
            ));
        }
        let mut base = self.member()?;
        if !self.token.line_break_before
            && let Some(op) = update(&self.token)
        {
            self.check_simple_target(base)?;
            self.bump();
            base = self.add_expr(
                start,
                ExprKind::Update {
                    op,
                    argument: base,
                    prefix: false,
                },
            );
        }
        Ok(base)
    }

    // Heritage admits a left-hand-side expression, excluding postfix
    // operators and unparenthesized unary and binary expressions.
    pub(super) fn member(&mut self) -> Parsed<ExprId> {
        // As in Parser::parseMemberExpression, a pending new consumes
        // the next argument list after any intervening property accesses.
        let mut constructors = Vec::new();
        let mut base_start;
        let base = loop {
            base_start = self.token.span.start;
            if self.word("import") {
                self.bump();
                let deferred = self.eat(".");
                if deferred && self.contextual("meta") {
                    if self.lexer.mode != Mode::Module {
                        return Err(self.error("import.meta is only valid inside modules."));
                    }
                    self.bump();
                    break self.add_expr(base_start, ExprKind::ImportMeta);
                }
                if deferred {
                    if !self.contextual("defer") {
                        return Err(self.syntax_expected(
                            r#""import." can only be followed with meta or defer."#,
                        ));
                    }
                    self.bump();
                }
                if !constructors.is_empty() {
                    return Err(self.error("cannot construct import directly"));
                }
                if !self.eat("(") {
                    return Err(self.syntax_expected("import call expects one or two arguments."));
                }
                let specifier = self.expression(ASSIGN, true)?;
                let options = if self.eat(",") && !self.at(")") {
                    let options = self.expression(ASSIGN, true)?;
                    self.eat(",");
                    Some(options)
                } else {
                    None
                };
                if !self.eat(")") {
                    return Err(self.syntax_expected("import call expects one or two arguments."));
                }
                let call = self.add_expr(base_start, ExprKind::DynamicImport(specifier));
                if deferred || options.is_some() {
                    self.program
                        .import_options
                        .insert(call, ImportOptions { deferred, options });
                }
                break call;
            }
            if !self.word("new") {
                break self.primary(base_start)?;
            }
            self.bump();
            if self.eat(".") {
                if self.context == Context::Script || !self.contextual("target") {
                    return Err(self.error("invalid new.target"));
                }
                self.bump();
                break self.add_expr(base_start, ExprKind::NewTarget);
            }
            constructors.push(base_start);
        };
        self.member_tail(base, base_start, constructors)
    }

    // Keep the storage for calls and property accesses off the stack
    // while descending into a primary expression's parameter defaults.
    fn member_tail(
        &mut self,
        mut base: ExprId,
        mut base_start: Position,
        mut constructors: Vec<Position>,
    ) -> Parsed<ExprId> {
        let mut chain = false;
        loop {
            // Property operations point at the accessor token. Calls point
            // just past the callee, before whitespace and arguments.
            let accessor = self.token.span.start.offset;
            let optional = self.eat("?.");
            let call_site = self.end.offset;
            if optional {
                if !constructors.is_empty() {
                    return Err(self.error("cannot construct an optional chain"));
                }
                chain = true;
            }
            let dot = if optional {
                !self.at("[") && !self.at("(")
            } else {
                self.eat(".")
            };
            let kind = if dot {
                let property = if matches!(self.token.kind, TokenKind::PrivateName(_)) {
                    if matches!(self.program.expr(base).kind, ExprKind::Super) {
                        return Err(self.syntax_expected("Cannot access private names from super."));
                    }
                    Property::Private(self.private_reference()?)
                } else {
                    Property::Named(self.property_name()?)
                };
                ExprKind::Member {
                    optional,
                    object: base,
                    property,
                }
            } else if self.eat("[") {
                let key = self.expression(COMMA, true)?;
                self.expect("]")?;
                ExprKind::Member {
                    optional,
                    object: base,
                    property: Property::Computed(key),
                }
            } else if self.eat("(") {
                if !constructors.is_empty()
                    && matches!(self.program.expr(base).kind, ExprKind::Super)
                {
                    return Err(self.error("cannot construct super directly"));
                }
                let mut arguments = Vec::new();
                while !self.at(")") {
                    arguments.push(self.element()?);
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(")")?;
                if let Some(pos) = constructors.pop() {
                    base_start = pos;
                    ExprKind::Construct {
                        callee: base,
                        arguments,
                    }
                } else {
                    ExprKind::Call {
                        optional,
                        callee: base,
                        arguments,
                    }
                }
            } else if matches!(self.token.kind, TokenKind::Template { .. }) {
                if chain {
                    return Err(self.error("cannot tag a template in an optional chain"));
                }
                let template = self.template(true)?;
                ExprKind::TaggedTemplate {
                    tag: base,
                    template,
                }
            } else {
                break;
            };
            let divot = if matches!(
                kind,
                ExprKind::Call { .. }
                    | ExprKind::Construct { .. }
                    | ExprKind::TaggedTemplate { .. }
            ) {
                call_site
            } else {
                accessor
            };
            base = self.add_expr(base_start, kind);
            self.program.expressions[base.0].divot = divot;
        }
        if chain {
            return Ok(self.add_expr(base_start, ExprKind::OptionalChain(base)));
        }
        while let Some(pos) = constructors.pop() {
            base = self.add_expr(
                pos,
                ExprKind::Construct {
                    callee: base,
                    arguments: Vec::new(),
                },
            );
        }
        Ok(base)
    }

    fn primary(&mut self, start: Position) -> Parsed<ExprId> {
        if self.word("function") || self.async_function() {
            let function = self.function(false)?;
            return Ok(self.add_expr(start, ExprKind::Function(function)));
        }
        self.primary_operand(start)
    }

    fn primary_operand(&mut self, start: Position) -> Parsed<ExprId> {
        let kind = if self.eat("(") {
            let id = self.expression(COMMA, true)?;
            self.expect(")")?;
            if matches!(self.program.expr(id).kind, ExprKind::Identifier(_)) {
                self.program.parenthesized_identifiers.insert(id);
            } else if self.program.expr(id).kind.is_pattern()
                || matches!(self.program.expr(id).kind, ExprKind::Assignment { .. })
            {
                self.cover.grouped.insert(id);
            }
            let inner = self.program.expr(id).span;
            self.program
                .operation_spans
                .entry(id)
                .or_insert((inner.start.offset, inner.end.offset));
            self.program.expressions[id.0].span = self.span_since(start);
            return Ok(id);
        } else if self.word("class") {
            ExprKind::Class(self.class(false)?)
        } else if self.word("super") {
            if matches!(self.context, Context::Script | Context::Function)
                && self.private_scopes.len() == self.scopes[self.function_scope].enclosing_classes
            {
                return Err(self.error("super is not valid in this context."));
            }
            self.bump();
            if self.at("(") {
                if self.context == Context::FieldEval {
                    return Err(self
                        .error("Unexpected token '('. super call is not valid in this context."));
                }
                if self.context != Context::DerivedConstructor || self.in_field_initializer {
                    return Err(self.error("super is not valid in this context."));
                }
            } else if matches!(self.token.kind, TokenKind::Template { .. }) {
                return Err(self.error("Cannot use super as tag for tagged templates."));
            } else if self.at("?.") {
                return Err(self.error("Cannot use super as the base of an optional chain."));
            } else if !self.at(".") && !self.at("[") {
                return Err(self.error("super is not valid in this context."));
            }
            ExprKind::Super
        } else if self.eat("[") {
            self.array()?
        } else if self.eat("{") {
            self.object(start)?
        } else if possible_identifier(&self.token) {
            if matches!(&self.token.kind, TokenKind::Identifier(name) if name == "arguments") {
                if self.context == Context::FieldEval {
                    return Err(self.error("Unexpected identifier 'arguments'. arguments is not valid in this context."));
                }
                if self.in_field_initializer || self.context == Context::StaticBlock {
                    return Err(self.error("cannot use arguments in a class initializer"));
                }
            }
            ExprKind::Identifier(self.identifier()?)
        } else if matches!(self.token.kind, TokenKind::Template { .. }) {
            return self.template(false);
        } else {
            if self.at("/") || self.at("/=") {
                self.rescan(Goal::RegExp);
            }
            let span = self.token.span;
            let escaped = self.token.escaped;
            if matches!(self.token.kind, TokenKind::Error(_) | TokenKind::Eof) {
                return Err(self.error("expected an expression"));
            }
            match self.bump() {
                TokenKind::Number { value, .. } => ExprKind::Number(value),
                TokenKind::BigInt { digits, radix } => ExprKind::BigInt { digits, radix },
                TokenKind::String(value) => ExprKind::String(value),
                TokenKind::RegExp { pattern, flags } => {
                    let flags = parse_flags_latin1(flags.as_bytes()).ok_or_else(|| ParseError {
                        span,
                        message: "invalid regular expression flags".into(),
                    })?;
                    if !pattern::valid_structure(&pattern, flags) {
                        // The matcher's own reason, as the constructor reports it.
                        let message = crate::regex_exec::RegExp::new_with_flags(&pattern, flags)
                            .err()
                            .map_or_else(
                                || "invalid regular expression pattern".into(),
                                |error| error.syntax_message(),
                            );
                        return Err(ParseError { span, message });
                    }
                    ExprKind::RegExp { pattern, flags }
                }
                TokenKind::Keyword("true") if !escaped => ExprKind::Bool(true),
                TokenKind::Keyword("false") if !escaped => ExprKind::Bool(false),
                TokenKind::Keyword("this") if !escaped => ExprKind::This,
                TokenKind::Keyword("null") if !escaped => ExprKind::Null,
                _ => {
                    return Err(ParseError {
                        span,
                        message: "expected a supported expression".into(),
                    });
                }
            }
        };
        Ok(self.add_expr(start, kind))
    }

    fn template(&mut self, tagged: bool) -> Parsed<ExprId> {
        let start = self.token.span.start;
        let mut chunks = Vec::new();
        let mut substitutions = Vec::new();
        loop {
            let span = self.token.span;
            if !matches!(self.token.kind, TokenKind::Template { .. }) {
                return Err(self.error("expected a template segment"));
            }
            let TokenKind::Template { raw, cooked, tail } = self.bump() else {
                unreachable!()
            };
            if !tagged && cooked.is_none() {
                return Err(ParseError {
                    span,
                    message: "invalid template escape".into(),
                });
            }
            chunks.push(TemplateChunk { raw, cooked, span });
            if tail {
                break;
            }
            substitutions.push(self.expression(COMMA, true)?);
            if !self.at("}") {
                return Err(self.error("expected '}' after template expression"));
            }
            // Nested blocks, object literals and templates have consumed
            // their own braces. Only this brace begins the continuation.
            self.rescan(Goal::TemplateTail);
        }
        Ok(self.add_expr(
            start,
            ExprKind::Template {
                chunks,
                substitutions,
            },
        ))
    }

    // Spread is only available in specific list positions. Its operand is
    // one assignment expression, leaving the separator for the caller.
    fn element(&mut self) -> Parsed<ExprId> {
        let start = self.token.span.start;
        if self.eat("...") {
            let argument = self.expression(ASSIGN, true)?;
            Ok(self.add_expr(start, ExprKind::Spread(argument)))
        } else {
            self.expression(ASSIGN, true)
        }
    }

    fn array(&mut self) -> Parsed<ExprKind> {
        let mut elements = Vec::new();
        while !self.at("]") {
            if self.eat(",") {
                elements.push(None);
                continue;
            }
            let id = self.element()?;
            elements.push(Some(id));
            if self.at(",")
                && let ExprKind::Spread(target) = self.program.expr(id).kind
            {
                self.cover.comma_after_rest.insert(target);
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect("]")?;
        Ok(ExprKind::Array(elements))
    }

    pub(super) fn object_key(&mut self) -> Parsed<ObjectKey> {
        if self.eat("[") {
            let key = self.expression(ASSIGN, true)?;
            self.expect("]")?;
            return Ok(ObjectKey::Computed(key));
        }
        match self.token.kind {
            TokenKind::Number { .. } | TokenKind::BigInt { .. } => {
                Ok(ObjectKey::Numeric(self.primary(self.token.span.start)?))
            }
            TokenKind::String(_) => {
                let TokenKind::String(key) = self.bump() else {
                    unreachable!()
                };
                Ok(ObjectKey::Named(key))
            }
            _ => Ok(ObjectKey::Named(
                self.property_name()?.encode_utf16().collect(),
            )),
        }
    }

    fn object_property(&mut self, object: Position) -> Parsed<ObjectProperty> {
        let start = self.token.span.start;
        if self.eat("...") {
            return Ok(ObjectProperty::Spread(self.expression(ASSIGN, true)?));
        }
        // get and set can themselves be names, including method names.
        let mut kind = MethodKind::Ordinary;
        let mut is_async = false;
        // JSC's parseProperty also treats ESCAPED_KEYWORD as a name here.
        // Keep that exception local to shorthand, outside binding syntax.
        let escaped_keyword =
            self.token.escaped && matches!(self.token.kind, TokenKind::Keyword(_));
        if possible_identifier(&self.token) || escaped_keyword {
            match self.lexer.clone().next_token().kind {
                TokenKind::Punctuator("=") if !escaped_keyword => {
                    // CoverInitializedName is valid only if this exact
                    // object becomes a pattern, never in a default RHS.
                    let name = self.identifier()?;
                    self.cover
                        .literal_error(object, self.error("invalid shorthand initializer"));
                    let key = ObjectKey::Named(name.encode_utf16().collect());
                    let target = self.add_expr(start, ExprKind::Identifier(name));
                    self.expect("=")?;
                    let value = self.expression(ASSIGN, true)?;
                    let value = self.add_expr(
                        start,
                        ExprKind::Assignment {
                            op: AssignOp::Assign,
                            target,
                            value,
                        },
                    );
                    return Ok(ObjectProperty::Data { key, value });
                }
                TokenKind::Punctuator("," | "}") => {
                    // Shorthand checks the name after consuming it. Static
                    // block arrow lookahead distinguishes this from an
                    // error at an await identifier expression.
                    if self.context == Context::StaticBlock && self.word("await") {
                        let error = self.error("cannot use await in a static block");
                        self.bump();
                        return Err(error);
                    }
                    let name = if escaped_keyword {
                        self.property_name()?
                    } else {
                        self.identifier()?
                    };
                    let reference = self.add_expr(start, ExprKind::Identifier(name));
                    if escaped_keyword {
                        self.cover.escaped_keywords.insert(reference);
                    }
                    return Ok(ObjectProperty::Shorthand(reference));
                }
                TokenKind::Punctuator(":" | "(") => {}
                _ if self.contextual("async")
                    && !self.lexer.clone().next_token().line_break_before =>
                {
                    self.bump();
                    is_async = true;
                }
                _ if self.contextual("get") || self.contextual("set") => {
                    kind = if self.contextual("get") {
                        MethodKind::Getter
                    } else {
                        MethodKind::Setter
                    };
                    self.bump();
                }
                _ => {}
            }
        }
        let is_generator = kind == MethodKind::Ordinary && self.eat("*");
        let key = self.object_key()?;
        if is_generator || is_async || kind != MethodKind::Ordinary || self.at("(") {
            let function = self.method(start, kind, false, is_async, is_generator)?;
            return Ok(ObjectProperty::Method {
                key,
                kind,
                function,
            });
        }
        self.expect(":")?;
        let value = self.expression(ASSIGN, true)?;
        if matches!(&key, ObjectKey::Named(name) if name.iter().copied().eq("__proto__".encode_utf16()))
        {
            return Ok(ObjectProperty::Prototype(value));
        }
        Ok(ObjectProperty::Data { key, value })
    }

    fn object(&mut self, start: Position) -> Parsed<ExprKind> {
        let mut plain = Vec::new();
        let mut properties = Vec::new();
        let mut seen_proto = false;
        while !self.at("}") {
            let span = self.token.span;
            let property = self.object_property(start)?;
            if self.at(",")
                && let ObjectProperty::Spread(target) = property
            {
                self.cover.comma_after_rest.insert(target);
            }
            if matches!(property, ObjectProperty::Prototype(_)) {
                if seen_proto {
                    self.cover.literal_error(
                        start,
                        ParseError {
                            span,
                            message: "duplicate prototype setter".into(),
                        },
                    );
                }
                seen_proto = true;
            }
            // Preserve the existing Object representation until the first
            // extended property, then promote its prefix in source order.
            match property {
                ObjectProperty::Data {
                    key: ObjectKey::Named(name),
                    value,
                } if properties.is_empty() => {
                    plain.push((name, value));
                }
                other => {
                    if !plain.is_empty() {
                        properties.extend(std::mem::take(&mut plain).into_iter().map(
                            |(name, value)| ObjectProperty::Data {
                                key: ObjectKey::Named(name),
                                value,
                            },
                        ));
                    }
                    properties.push(other);
                }
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(if properties.is_empty() {
            ExprKind::Object(plain)
        } else {
            ExprKind::ObjectLiteral(properties)
        })
    }
}
