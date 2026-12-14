// SPDX-License-Identifier: LGPL-2.0-or-later
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp
// (parseDestructuringPattern, parseDefaultValueForDestructuringPattern,
// parseVariableDeclarationList, parseFormalParameters, isArrowFunctionParameters
// and parseAssignmentExpression).
// See NOTICE and COPYING.LIB.

use super::expression::ASSIGN;
use super::statement::check_strict_binding;
use super::*;

enum Site {
    Declarator { allow_in: bool },
    // Array elements and formal parameters admit a final rest pattern.
    List,
    // A setter parameter or the binding after a property colon.
    Single,
    Catch,
    Shorthand,
    ObjectRest,
}

impl BindingElement {
    pub(crate) fn names<'a>(&'a self, out: &mut Vec<(&'a str, Span)>) {
        match &self.pattern {
            BindingPattern::Identifier(name) => out.push((name, self.span)),
            BindingPattern::Array(items) => {
                for element in items.iter().flatten() {
                    element.names(out);
                }
            }
            BindingPattern::Object(properties) => {
                for property in properties {
                    property.value.names(out);
                }
            }
        }
    }

    pub(crate) fn is_simple_parameter(&self) -> bool {
        !self.rest && self.init.is_none() && matches!(self.pattern, BindingPattern::Identifier(_))
    }

    pub(super) fn into_binding(self) -> Binding {
        let BindingPattern::Identifier(name) = self.pattern else {
            unreachable!("simple binding")
        };
        Binding {
            name,
            init: self.init,
            span: self.span,
        }
    }
}

impl<'a> Parser<'a> {
    pub(super) fn head_probe(&mut self) -> Parser<'a> {
        let scope = Scope {
            enclosing_classes: self.scopes[self.function_scope].enclosing_classes,
            ..Scope::default()
        };
        Parser {
            lexer: self.lexer.clone(),
            before_token: self.before_token.clone(),
            shell_diagnostic: self.shell_diagnostic,
            token: self.token.clone(),
            end: self.end,
            program: Program::default(),
            scopes: vec![scope],
            private_scopes: self
                .private_scopes
                .iter()
                .map(|_| class::PrivateScope::default())
                .collect(),
            context: self.context,
            await_mode: self.await_mode,
            top_level_await: false,
            yield_mode: self.yield_mode,
            in_field_initializer: self.in_field_initializer,
            dynamic_parameters_end: None,
            function_scope: 0,
            loops: 0,
            labels: Vec::new(),
            depth: self.depth,
            cover: Box::default(),
            arrow_heads: std::mem::take(&mut self.arrow_heads),
        }
    }

    // Defaults may contain regexp literals, nested arrow heads and template
    // substitutions. Use the real grammar in isolated arenas and a fresh
    // scope. Memoize probes so nested defaults cannot double the work at
    // each level. The ordinary parse still validates all names and scopes.
    pub(super) fn pattern_arrow_head(&mut self) -> bool {
        let in_static = self.context == Context::StaticBlock;
        let key = (
            self.token.span.start.offset,
            in_static,
            self.await_mode,
            self.yield_mode,
        );
        if let Some(&result) = self.arrow_heads.get(&key) {
            return result;
        }
        let mut probe = self.head_probe();
        if in_static {
            probe.context = Context::Method;
        }
        let mut result = probe.parameters(MethodKind::Ordinary).is_ok()
            && probe.at("=>")
            && !probe.token.line_break_before;
        self.arrow_heads = probe.arrow_heads;
        if result && in_static {
            // JSC tries a parenthesized expression first. A static-block
            // error at 'await' survives reinterpretation as an arrow, but
            // an earlier error (e.g. a rest parameter) ends that probe.
            let mut group = self.head_probe();
            group.bump();
            if let Err(error) = group.expression(expression::COMMA, true)
                && group.word("await")
                && error.span == group.token.span
                // A shorthand initializer already failed the literal
                // grammar before the probe reached await.
                && group.cover.finish().is_ok()
            {
                result = false;
            }
            self.arrow_heads = group.arrow_heads;
        }
        self.arrow_heads.insert(key, result);
        result
    }

    pub(super) fn catch_parameter(&mut self, scope: &mut Scope) -> Parsed<BindingElement> {
        self.binding_element(Site::Catch, Some(scope))
    }

    // A rest element in an array or parameter list can itself be a pattern.
    // In an object it must be an identifier. No rest position allows a
    // default or a following comma.
    fn binding_element(
        &mut self,
        site: Site,
        mut catch: Option<&mut Scope>,
    ) -> Parsed<BindingElement> {
        let start = self.token.span.start;
        let rest = matches!(site, Site::List | Site::ObjectRest) && self.eat("...");
        let name_only = matches!(site, Site::Shorthand | Site::ObjectRest);
        let allow_in = !matches!(site, Site::Declarator { allow_in: false });
        let pattern = if !name_only && self.eat("[") {
            self.enter()?;
            let mut elements = Vec::new();
            while !self.at("]") {
                if self.eat(",") {
                    elements.push(None);
                    continue;
                }
                let element = self.binding_element(Site::List, catch.as_deref_mut())?;
                let last = element.rest;
                elements.push(Some(element));
                if last && !self.at("]") {
                    return Err(self.syntax_expected(
                        "Expected a closing ']' following a rest element destructuring pattern.",
                    ));
                }
                if last || !self.eat(",") {
                    break;
                }
            }
            self.expect("]")?;
            self.depth -= 1;
            BindingPattern::Array(elements)
        } else if !name_only && self.eat("{") {
            self.enter()?;
            let mut properties = Vec::new();
            while !self.at("}") {
                let (key, site) = if self.at("...") {
                    (None, Site::ObjectRest)
                } else if expression::possible_identifier(&self.token)
                    && self.lexer.clone().next_token().kind != TokenKind::Punctuator(":")
                {
                    (None, Site::Shorthand)
                } else {
                    let key = self.object_key()?;
                    self.expect(":")?;
                    (Some(key), Site::Single)
                };
                let value = self.binding_element(site, catch.as_deref_mut())?;
                let rest = value.rest;
                properties.push(ObjectBinding { key, value });
                if rest && !self.at("}") {
                    return Err(self.syntax_expected(
                        "Expected a closing '}' following a rest element destructuring pattern.",
                    ));
                }
                if rest || !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
            self.depth -= 1;
            BindingPattern::Object(properties)
        } else if let Some(scope) = catch {
            BindingPattern::Identifier(self.catch_identifier(&site, scope)?)
        } else {
            BindingPattern::Identifier(self.identifier()?)
        };
        let init = if !rest && !matches!(site, Site::Catch) && self.eat("=") {
            Some(self.expression(ASSIGN, allow_in)?)
        } else {
            None
        };
        Ok(BindingElement {
            pattern,
            init,
            rest,
            span: self.span_since(start),
        })
    }

    // Check names as they are parsed. A rest prefix or initializer is
    // part of the binding element, but not of the offending identifier.
    fn catch_identifier(&mut self, site: &Site, scope: &mut Scope) -> Parsed<String> {
        let span = self.token.span;
        let shorthand = matches!(site, Site::Shorthand);
        let reserved = match self.token.kind {
            TokenKind::Keyword("await")
                if self.function_scope != 0 && self.await_mode != KeywordMode::Identifier =>
            {
                Some(("await", "an async function"))
            }
            TokenKind::Keyword("await") if self.lexer.mode == Mode::Module => {
                Some(("await", "a module"))
            }
            TokenKind::Keyword(word @ ("yield" | "let")) if self.strict() => {
                Some((word, "strict mode"))
            }
            TokenKind::Keyword("yield") if self.yield_mode != KeywordMode::Identifier => {
                Some(("yield", "a generator function"))
            }
            _ => None,
        };
        if let Some((word, context)) = reserved {
            if self.token.escaped {
                return Err(self.escaped_keyword_error());
            }
            if shorthand && self.shell_diagnostic {
                self.bump();
            }
            let message = if shorthand && word != "await" {
                format!("Cannot use abbreviated destructuring syntax for keyword '{word}'.")
            } else {
                format!("Cannot use '{word}' as a catch parameter name in {context}.")
            };
            return Err(self.error(&message));
        }
        let name = self.identifier()?;
        let simple = matches!(site, Site::Catch);
        let error_span = if self.shell_diagnostic {
            self.token.span
        } else {
            span
        };
        if self.strict() && matches!(name.as_str(), "eval" | "arguments") {
            let message = if simple {
                format!("Cannot declare a catch variable named '{name}' in strict mode.")
            } else {
                format!("Cannot destructure to a variable named '{name}' in strict mode.")
            };
            return Err(ParseError {
                span: error_span,
                message,
            });
        }
        // Annex B allows var redeclaration only for a simple catch parameter.
        if simple {
            scope.vars.insert(name.clone());
        } else if !scope.lexical.insert(name.clone()) {
            let detail = format!("Cannot declare a lexical variable twice: '{name}'.");
            let message = if shorthand {
                self.syntax_expected(&detail).message
            } else {
                format!("Unexpected identifier '{name}'. {detail}")
            };
            return Err(ParseError {
                span: error_span,
                message,
            });
        }
        Ok(name)
    }

    pub(super) fn declaration(
        &mut self,
        kind: DeclKind,
        allow_in: bool,
    ) -> Parsed<PatternDeclaration> {
        if kind == DeclKind::AwaitUsing {
            self.top_level_await |= self.function_scope == 0;
            self.bump();
        }
        self.bump();
        let mut bindings = Vec::new();
        loop {
            if kind.is_resource() && (self.at("{") || self.at("[")) {
                return Err(self.error("resource declarations require a binding identifier"));
            }
            if self.lexer.mode == Mode::Module && self.token.kind == TokenKind::Keyword("await") {
                return Err(self.error(if kind == DeclKind::Var {
                    "Cannot use 'await' as a variable name in a module."
                } else {
                    "Cannot use 'await' as a lexical variable name in a module."
                }));
            }
            let first_token = self.token.span;
            let binding = self.binding_element(Site::Declarator { allow_in }, None)?;
            let mut names = Vec::new();
            binding.names(&mut names);
            for (name, span) in names {
                if kind != DeclKind::Var && name == "let" {
                    return Err(ParseError {
                        span,
                        message: "invalid lexical binding 'let'".into(),
                    });
                }
                if self.strict() {
                    check_strict_binding(name, span)?;
                }
                if let Err(error) = self.declare(kind, name, span) {
                    if self.dynamic_parameters_end.is_none() {
                        let message = match kind {
                            DeclKind::Let | DeclKind::Const
                                if !matches!(binding.pattern, BindingPattern::Identifier(_)) =>
                            {
                                let shorthand = matches!(&binding.pattern, BindingPattern::Object(properties)
                                    if properties.iter().any(|property| property.key.is_none() && property.value.span == span));
                                if shorthand {
                                    format!("duplicate shorthand binding '{name}'")
                                } else {
                                    format!(
                                        "Unexpected identifier '{name}'. Cannot declare a lexical variable twice: '{name}'."
                                    )
                                }
                            }
                            DeclKind::Var => format!(
                                "Cannot declare a var variable that shadows a let/const/class variable: '{name}'."
                            ),
                            DeclKind::Const => {
                                format!("Cannot declare a const variable twice: '{name}'.")
                            }
                            DeclKind::Let => {
                                format!("Cannot declare a let variable twice: '{name}'.")
                            }
                            _ => return Err(error),
                        };
                        let span = if matches!(binding.pattern, BindingPattern::Identifier(_)) {
                            first_token
                        } else {
                            span
                        };
                        return Err(ParseError { span, message });
                    }
                    if self.dynamic_parameters_end.is_some()
                        && matches!(kind, DeclKind::Let | DeclKind::Const)
                    {
                        let label = if kind == DeclKind::Let {
                            "let"
                        } else {
                            "const"
                        };
                        // JSC checks for conflicts before reading the initializer.
                        return Err(ParseError {
                            span: if binding.init.is_some() {
                                span
                            } else {
                                self.token.span
                            },
                            message: format!("Cannot declare a {label} variable twice: '{name}'."),
                        });
                    }
                    return Err(error);
                }
            }
            if binding.init.is_none()
                && (allow_in || !(self.word("in") || self.contextual("of")))
                && (kind == DeclKind::Const
                    || kind.is_resource()
                    || !matches!(binding.pattern, BindingPattern::Identifier(_)))
            {
                if self.lexer.mode == Mode::Module
                    && kind == DeclKind::Const
                    && let BindingPattern::Identifier(name) = &binding.pattern
                {
                    return Err(self.syntax_expected(&format!(
                        "const declared variable '{name}' must have an initializer."
                    )));
                }
                return Err(self.error("expected a declaration initializer"));
            }
            bindings.push(binding);
            if !self.eat(",") {
                break;
            }
        }
        Ok(PatternDeclaration { kind, bindings })
    }

    pub(super) fn parameters(&mut self, method: MethodKind) -> Parsed<Vec<BindingElement>> {
        self.expect("(")?;
        let mut params = Vec::new();
        match method {
            MethodKind::Getter => {}
            MethodKind::Setter => params.push(self.binding_element(Site::Single, None)?),
            MethodKind::Ordinary => {
                while !self.at(")") {
                    if self.lexer.mode == Mode::Module
                        && self.token.kind == TokenKind::Keyword("await")
                    {
                        return Err(
                            self.error("Cannot use 'await' as a parameter name in a module.")
                        );
                    }
                    let param = self.binding_element(Site::List, None)?;
                    let last = param.rest;
                    params.push(param);
                    if last || !self.eat(",") {
                        break;
                    }
                }
            }
        }
        if self.dynamic_parameters_end.is_some()
            && self.function_scope == 1
            && let TokenKind::Punctuator(mark) = self.token.kind
            && mark != ")"
        {
            if mark == "," && params.last().is_some_and(|p| p.rest) {
                return Err(self.error("Unexpected token ','. Rest parameter should be the last parameter in a function declaration."));
            }
            return Err(self.error(&format!(
                "Unexpected token '{mark}'. Expected a ')' or a ',' after a parameter declaration."
            )));
        }
        self.expect(")")?;
        Ok(params)
    }
}

impl PatternDeclaration {
    pub(super) fn simplify(self) -> Result<Declaration, Self> {
        if self
            .bindings
            .iter()
            .any(|b| !matches!(b.pattern, BindingPattern::Identifier(_)))
        {
            return Err(self);
        }
        Ok(Declaration {
            kind: self.kind,
            bindings: self
                .bindings
                .into_iter()
                .map(BindingElement::into_binding)
                .collect(),
        })
    }
}
