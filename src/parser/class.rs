// SPDX-License-Identifier: LGPL-2.0-or-later AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp (parseClass,
// parseGetterSetter and parseMemberExpression) and parser/Parser.h (private
// name scopes), and Source/JavaScriptCore/parser/VariableEnvironment.cpp
// (declarePrivateAccessor). Full upstream terms in NOTICE and COPYING.LIB.

use super::expression::ASSIGN;
use super::statement::check_strict_binding;
use super::*;
use std::collections::HashMap;

struct PrivateDeclaration {
    is_static: bool,
    getter: bool,
    setter: bool,
}

#[derive(Default)]
pub(super) struct PrivateScope {
    declarations: HashMap<String, PrivateDeclaration>,
    uses: Vec<(String, Span)>,
}

fn undeclared(name: &str, span: Span) -> ParseError {
    ParseError {
        span,
        message: format!("Cannot reference undeclared private names: \"{name}\""),
    }
}

impl PrivateScope {
    pub(super) fn check_inherited(self, names: &HashSet<&str>) -> Parsed<()> {
        for (name, span) in self.uses {
            if !names.contains(name.as_str()) {
                return Err(undeclared(&name, span));
            }
        }
        Ok(())
    }

    fn declare(&mut self, name: &str, kind: MethodKind, is_static: bool, span: Span) -> Parsed<()> {
        if name == "#constructor" {
            return Err(ParseError {
                span,
                message: "invalid private name '#constructor'".into(),
            });
        }
        let getter = kind == MethodKind::Getter;
        let setter = kind == MethodKind::Setter;
        if let Some(previous) = self.declarations.get_mut(name) {
            // Pinned JSC tests for the complementary accessor. Once both
            // are present it accepts another accessor of the same staticness.
            if is_static != previous.is_static
                || !(getter && previous.setter || setter && previous.getter)
            {
                return Err(ParseError {
                    span,
                    message: format!("duplicate private name '{name}'"),
                });
            }
            previous.getter |= getter;
            previous.setter |= setter;
        } else {
            self.declarations.insert(
                name.into(),
                PrivateDeclaration {
                    is_static,
                    getter,
                    setter,
                },
            );
        }
        Ok(())
    }
}

impl ClassKey {
    fn named(&self, expected: &str) -> bool {
        matches!(self, Self::Public(ObjectKey::Named(name)) if name.iter().copied().eq(expected.encode_utf16()))
    }
}

impl Parser<'_> {
    pub(super) fn private_reference(&mut self) -> Parsed<String> {
        let span = self.token.span;
        let TokenKind::PrivateName(name) = self.bump() else {
            unreachable!()
        };
        let Some(scope) = self.private_scopes.last_mut() else {
            return Err(undeclared(&name, span));
        };
        scope.uses.push((name.clone(), span));
        Ok(name)
    }

    // Resolve only after the whole body. A use may refer to a later element
    // of this class, or to a later declaration in an enclosing class.
    fn finish_private_scope(&mut self) -> Parsed<()> {
        let scope = self.private_scopes.pop().unwrap();
        for (name, span) in scope.uses {
            if scope.declarations.contains_key(&name) {
                continue;
            }
            if let Some(outer) = self.private_scopes.last_mut() {
                outer.uses.push((name, span));
            } else {
                return Err(undeclared(&name, span));
            }
        }
        Ok(())
    }

    pub(super) fn class(&mut self, declaration: bool) -> Parsed<Class> {
        let start = self.token.span.start;
        // Heritage may directly contain another class expression.
        self.enter()?;
        let outer_mode = self.lexer.mode;
        if outer_mode != Mode::Module {
            self.lexer.mode = Mode::StrictScript;
        }
        self.bump();
        let name = if declaration || !(self.at("{") || self.word("extends")) {
            let span = self.token.span;
            let name = self.identifier()?;
            check_strict_binding(&name, span)?;
            if declaration {
                self.declare(DeclKind::Let, &name, span)?;
            }
            Some(name)
        } else {
            None
        };
        // The class name is visible in the heritage expression. Its private
        // names are visible only from the opening brace onwards.
        let extends = if self.word("extends") {
            self.bump();
            Some(self.member()?)
        } else {
            None
        };
        self.expect("{")?;
        self.private_scopes.push(PrivateScope::default());
        let mut elements = Vec::new();
        let mut has_constructor = false;
        while !self.at("}") {
            if self.eat(";") {
                continue;
            }
            let start = self.token.span.start;
            // static(), static = value and static; use an instance name.
            let is_static = self.word("static")
                && !matches!(
                    self.lexer.clone().next_token().kind,
                    TokenKind::Punctuator("(" | "=" | ";" | "}")
                );
            if is_static {
                self.bump();
            }
            let kind = if is_static && self.at("{") {
                ClassElementKind::StaticBlock(self.static_block()?)
            } else {
                self.class_member(is_static, extends.is_some(), &mut has_constructor)?
            };
            elements.push(ClassElement {
                is_static,
                kind,
                span: self.span_since(start),
            });
        }
        self.finish_private_scope()?;
        // JSC consumes the closing brace before popping the strict class
        // scope. The first lookahead (e.g. legacy octal) is still strict.
        self.bump();
        self.lexer.mode = outer_mode;
        self.before_token.mode = outer_mode;
        self.depth -= 1;
        Ok(Class {
            span: self.span_since(start),
            name,
            extends,
            elements,
        })
    }

    fn class_member(
        &mut self,
        is_static: bool,
        derived: bool,
        has_constructor: &mut bool,
    ) -> Parsed<ClassElementKind> {
        let start = self.token.span.start;
        let mut kind = MethodKind::Ordinary;
        let mut is_async = false;
        if self.contextual("get") || self.contextual("set") || self.contextual("async") {
            let next = self.lexer.clone().next_token();
            if !matches!(next.kind, TokenKind::Punctuator("(" | "=" | ";" | "}")) {
                if self.contextual("async") {
                    if !next.line_break_before {
                        is_async = true;
                        self.bump();
                    }
                } else if !(next.line_break_before && next.kind == TokenKind::Punctuator("*")) {
                    // A generator cannot be an accessor. A line break here
                    // ends a field named "get" or "set" by ASI.
                    kind = if self.contextual("get") {
                        MethodKind::Getter
                    } else {
                        MethodKind::Setter
                    };
                    self.bump();
                }
            }
        }
        let is_generator = kind == MethodKind::Ordinary && self.eat("*");
        let key = if matches!(self.token.kind, TokenKind::PrivateName(_)) {
            let span = self.token.span;
            let TokenKind::PrivateName(name) = self.bump() else {
                unreachable!()
            };
            self.private_scopes
                .last_mut()
                .unwrap()
                .declare(&name, kind, is_static, span)?;
            ClassKey::Private(name)
        } else {
            ClassKey::Public(self.object_key()?)
        };
        let static_prototype = is_static && key.named("prototype");
        if is_generator || is_async || self.at("(") || kind != MethodKind::Ordinary {
            let constructor = !is_static && key.named("constructor");
            if constructor && (is_generator || is_async || kind != MethodKind::Ordinary) {
                return Err(self.error(match (is_async, is_generator) {
                    (true, true) => "Cannot declare an async generator method named 'constructor'.",
                    (true, false) => "Cannot declare an async method named 'constructor'.",
                    (false, true) => "Cannot declare a generator method named 'constructor'.",
                    _ => "Cannot declare a getter or setter named 'constructor'.",
                }));
            }
            // JSC validates duplicates after parsing the method. Preserve the
            // method name for parser clients and the lookahead for the shell.
            let name_span = self.span_since(start);
            let function =
                self.method(start, kind, derived && constructor, is_async, is_generator)?;
            if static_prototype || (constructor && *has_constructor) {
                let mut error = self.error(if static_prototype {
                    "Cannot declare a static method named 'prototype'."
                } else {
                    "Cannot declare multiple constructors in a single class."
                });
                if !self.shell_diagnostic {
                    error.span = name_span;
                }
                return Err(error);
            }
            *has_constructor |= constructor;
            return Ok(if constructor {
                ClassElementKind::Constructor(function)
            } else {
                ClassElementKind::Method {
                    key,
                    kind,
                    function,
                }
            });
        }
        if static_prototype {
            return Err(self.error("Cannot declare a static field named 'prototype'."));
        }
        if key.named("constructor") {
            return Err(self.error("Cannot declare class field named 'constructor'."));
        }
        let initializer = if self.eat("=") {
            let outer = (
                self.context,
                self.in_field_initializer,
                self.await_mode,
                self.yield_mode,
            );
            self.await_mode = KeywordMode::Identifier;
            self.yield_mode = KeywordMode::Identifier;
            self.context = Context::Method;
            self.in_field_initializer = true;
            let value = self.expression(ASSIGN, true)?;
            (
                self.context,
                self.in_field_initializer,
                self.await_mode,
                self.yield_mode,
            ) = outer;
            Some(value)
        } else {
            None
        };
        self.semicolon()?;
        Ok(ClassElementKind::Field { key, initializer })
    }

    fn static_block(&mut self) -> Parsed<Vec<StmtId>> {
        let outer = (
            self.context,
            self.function_scope,
            self.loops,
            self.await_mode,
            self.yield_mode,
        );
        self.await_mode = KeywordMode::Identifier;
        self.yield_mode = KeywordMode::Identifier;
        self.context = Context::StaticBlock;
        self.function_scope = self.scopes.len();
        self.scopes.push(Scope::default());
        self.loops = 0;
        self.expect("{")?;
        let body = self.statement_list()?;
        self.expect("}")?;
        self.scopes.pop();
        (
            self.context,
            self.function_scope,
            self.loops,
            self.await_mode,
            self.yield_mode,
        ) = outer;
        Ok(body)
    }
}
