// SPDX-License-Identifier: LGPL-2.0-or-later
// Adapted from WebKit Source/JavaScriptCore/parser/Parser.cpp and Parser.h.
// Full upstream notices and license in parser/NOTICE and parser/COPYING.LIB.
//! Parser for a subset of ECMAScript scripts and static modules. The flat arenas contain syntax,
//! including unresolved names, in source order within each statement list.
//! A parse error discards the entire program.
//!
//! Supports ordinary and async functions, arrows, generators and methods, await expressions
//! in async bodies and module code, nested array and object bindings and assignments,
//! defaults and rest in parameters and binding patterns,
//! classic for, for-in, for-of, for-await-of, while and do-while loops, lexical
//! and var declarations, using and await using, if/else, switch, sloppy with,
//! labelled statements, jumps, returns, throw, try, new,
//! optional chains, templates, regexp literals, arrays, object literals and spread elements.
//! Classes support heritage, methods and accessors,
//! fields, static blocks, private names and private brand checks.
//! Strict directives apply to scripts and function bodies.
//! Automatic semicolon insertion uses the lexer's line breaks, including
//! those inside comments. Regexp checks cover flags and pattern structure,
//! but do not implement the full Yarr grammar.
//!
//! Block functions are lexical, with Annex B aliases in sloppy code.
//! Catch bindings support identifiers and destructuring patterns.
//! Excludes dynamic import options, import attributes and decorators.
//! Sloppy scripts defer errors for call targets to runtime except in logical
//! assignment and destructuring, which require ordinary assignment targets.
//! Names and control flow are checked within a script, without a host global
//! environment. The parser bounds recursive descent at 64 active expression
//! and statement calls and nested binding patterns. Left-associative operator
//! and member chains can form deeper trees. Consumers should traverse those
//! iteratively or limit depth.

mod assignment;
pub mod ast;
mod binding;
mod class;
mod dynamic;
mod expression;
mod module;

mod syntax_diagnostic;
pub use module::{
    Export, ExportSource, Import, ImportAttribute, ImportName, Module, RequestInfo, parse_module,
};
pub(crate) use syntax_diagnostic::ParseGoal;
mod pattern;
mod statement;
#[cfg(test)]
mod tests;

use crate::lexer::{Lexer, Mode, Position, Token, TokenKind};
pub use ast::*;
use std::collections::{HashMap, HashSet};
use std::fmt;

type Parsed<T> = Result<T, ParseError>;

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let p = self.span.start;
        write!(f, "{} at {}:{}", self.message, p.line, p.column + 1)
    }
}

impl std::error::Error for ParseError {}

/// Parse one script. Offsets and columns count UTF-16 units from zero.
/// Lines start at one. No token or source storage is borrowed by the result.
///
/// ```
/// use jsc_rs::parser::{parse, StmtKind};
/// let source: Vec<_> = "let n = 1; n++;".encode_utf16().collect();
/// let program = parse(&source).unwrap();
/// assert!(matches!(program.stmt(program.body[0]).kind, StmtKind::Declaration(_)));
/// ```
pub fn parse(source: &[u16]) -> Result<Program, ParseError> {
    parse_script(source, false, Context::Script, HashSet::new())
}

/// Direct eval inherits strictness before the first token is lexed.
pub(crate) fn parse_script(
    source: &[u16],
    inherited_strict: bool,
    context: Context,
    private_names: HashSet<&str>,
) -> Result<Program, ParseError> {
    parse_script_body(
        script_parser(source, inherited_strict, context),
        private_names,
    )
}

fn parse_script_body(mut parser: Parser<'_>, private_names: HashSet<&str>) -> Parsed<Program> {
    if !private_names.is_empty() {
        // Collect references left unresolved by classes in the eval source.
        // This outer scope predates the caller's function boundary, so it
        // cannot itself make super legal inside an ordinary function.
        parser.private_scopes.push(class::PrivateScope::default());
        parser.scopes[0].enclosing_classes = 1;
    }
    parser.program.body = parser.statement_list()?;
    if parser.token.kind != TokenKind::Eof {
        return Err(parser.error("unexpected closing brace"));
    }
    parser.cover.finish()?;
    if let Some(scope) = parser.private_scopes.pop() {
        scope.check_inherited(&private_names)?;
    }
    parser.finish_hoists(None, &[]);
    Ok(parser.program)
}

fn script_parser(source: &[u16], inherited_strict: bool, context: Context) -> Parser<'_> {
    let mut lexer = Lexer::utf16(source);
    let strict = inherited_strict || strict_prologue(lexer.clone()).is_some();
    if strict {
        lexer.mode = Mode::StrictScript;
    }
    new_parser(lexer, context)
}

fn new_parser(mut lexer: Lexer<'_>, context: Context) -> Parser<'_> {
    let strict = lexer.mode != Mode::Script;
    let end = lexer.position();
    let before_token = lexer.clone();
    let token = lexer.next_token();
    Parser {
        lexer,
        before_token,
        shell_diagnostic: false,
        token,
        end,
        program: Program {
            strict,
            ..Program::default()
        },
        scopes: vec![Scope::default()],
        private_scopes: Vec::new(),
        context,
        await_mode: KeywordMode::Identifier,
        top_level_await: false,
        yield_mode: KeywordMode::Identifier,
        in_field_initializer: false,
        dynamic_parameters_end: None,
        function_scope: 0,
        loops: 0,
        labels: Vec::new(),
        depth: 0,
        cover: Box::default(),
        arrow_heads: HashMap::new(),
    }
}

/// Parse the whole generated source once, in the actual function kind's
/// parameter context. Verify the closing delimiter in function_body.
pub(crate) fn parse_dynamic_function(
    source: &[u16],
    parameters_end: usize,
) -> Parsed<(Program, FunctionId)> {
    let mut parser = script_parser(source, false, Context::Script);
    parser.dynamic_parameters_end = Some(parameters_end);
    let start = parser.token.span.start;
    let id = parser
        .function(false)
        .map_err(|error| parser.constructor_error(source, error))?;
    // The generated "anonymous" is part of the source and public name,
    // never a lexical binding inside a dynamically constructed function.
    parser.program.functions[id.0].name = None;
    if parser.token.kind != TokenKind::Eof || parser.end.offset != source.len() {
        return Err(parser.error("Parser error"));
    }
    parser.cover.finish()?;
    parser.program.expressions.push(Expr {
        divot: start.offset,
        kind: ExprKind::Function(id),
        span: parser.span_since(start),
    });
    Ok((parser.program, id))
}

// A rejected script may use a grammar production outside this parser's
// subset. Do not let a JavaScript catch turn such a refusal into success.
// Inspect the offending token only after parsing has failed.
pub(crate) fn unsupported_dynamic_syntax(source: &[u16], error: &ParseError) -> bool {
    if error.message == "nesting limit exceeded" || error.message.ends_with("are unsupported") {
        return true;
    }
    let Some(tail) = source.get(error.span.start.offset..) else {
        return false;
    };
    match Lexer::utf16(tail).next_token().kind {
        TokenKind::Keyword("import") => true,
        TokenKind::Punctuator("*") => error.message == "expected an identifier",
        TokenKind::Punctuator(":") => error.message == "expected ';' or a line break",
        TokenKind::Punctuator("[" | "{") => matches!(
            error.message.as_str(),
            "invalid assignment or update target" | "expected an identifier"
        ),
        _ => false,
    }
}

// Probe just the directive prologue, then lex it in the chosen mode. This
// catches legacy escapes even in directives preceding "use strict".
fn strict_prologue(mut lexer: Lexer<'_>) -> Option<Span> {
    let mut current = lexer.next_token();
    while let TokenKind::String(value) = &current.kind {
        let next = lexer.next_token();
        let explicit = next.kind == TokenKind::Punctuator(";");
        let ends = matches!(next.kind, TokenKind::Eof | TokenKind::Punctuator("}"));
        if !explicit && !ends && (!next.line_break_before || expression::continues_string(&next)) {
            return None;
        }
        if !current.escaped && value.iter().copied().eq("use strict".encode_utf16()) {
            return Some(if explicit {
                lexer.next_token().span
            } else {
                next.span
            });
        }
        current = if explicit { lexer.next_token() } else { next };
    }
    None
}

#[derive(Default)]
struct Scope {
    // A case block permits unlabeled breaks up to the next function boundary.
    is_switch: bool,
    // Class depth at the nearest ordinary function boundary. JSC allows
    // super properties in computed names inside a more deeply nested class.
    enclosing_classes: usize,
    lexical: HashSet<String>,
    // Only ordinary functions can redeclare each other in a sloppy block.
    block_functions: HashSet<String>,
    candidates: Vec<FunctionId>,
    // VarDeclaredNames also includes vars in nested blocks. The function's
    // outer scope includes its parameter names for collision checks.
    vars: HashSet<String>,
}

// Arrows capture the nearest non-arrow super and new.target bindings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Context {
    Script,
    Function,
    Method,
    DerivedConstructor,
    // Unlike the source initializer, eval permits arguments in the
    // parameter list of a nested ordinary function.
    FieldEval,
    StaticBlock,
}

// Await or yield is reserved throughout the respective parameter list, but only becomes
// an operator in the body. This boundary differs from lexical this/super.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum KeywordMode {
    Identifier,
    Reserved,
    Operator,
}

#[derive(Clone, Copy)]
enum LabelTarget {
    Loop(usize),
    Statement(usize),
}

struct Parser<'a> {
    lexer: Lexer<'a>,
    // Includes leading trivia, so changing lexical goals preserves ASI and spans.
    before_token: Lexer<'a>,
    // Shell syntax checks report the lookahead for delayed validations.
    // Public parser errors keep the original binding span.
    shell_diagnostic: bool,
    token: Token,
    end: Position,
    program: Program,
    cover: Box<assignment::Cover>,
    scopes: Vec<Scope>,
    private_scopes: Vec<class::PrivateScope>,
    context: Context,
    await_mode: KeywordMode,
    top_level_await: bool,
    yield_mode: KeywordMode,
    // Field restrictions cover nested parameter lists but end at an
    // ordinary function body. Arrows inherit them throughout.
    in_field_initializer: bool,
    // Index zero is the script. Each function starts a fresh var boundary.
    function_scope: usize,
    dynamic_parameters_end: Option<usize>,
    loops: usize,
    labels: Vec<(String, usize, LabelTarget)>,
    depth: usize,
    arrow_heads: HashMap<(usize, bool, KeywordMode, KeywordMode), bool>,
}

impl Parser<'_> {
    fn strict(&self) -> bool {
        self.lexer.mode != Mode::Script
    }

    fn error(&self, message: &str) -> ParseError {
        let message = match self.token.kind {
            TokenKind::Error(e) => format!("lexical error: {e:?}"),
            _ => message.to_owned(),
        };
        ParseError {
            span: self.token.span,
            message,
        }
    }

    fn enter(&mut self) -> Parsed<()> {
        if self.depth >= 64 {
            return Err(self.error("nesting limit exceeded"));
        }
        self.depth += 1;
        Ok(())
    }

    fn span_since(&self, start: Position) -> Span {
        Span {
            start,
            end: self.end,
        }
    }

    fn bump(&mut self) -> TokenKind {
        self.end = self.token.span.end;
        self.before_token = self.lexer.clone();
        std::mem::replace(&mut self.token, self.lexer.next_token()).kind
    }

    fn rescan(&mut self, goal: crate::lexer::Goal) {
        self.lexer = self.before_token.clone();
        self.token = self.lexer.next_with_goal(goal);
    }

    fn at(&self, punct: &str) -> bool {
        matches!(self.token.kind, TokenKind::Punctuator(p) if p == punct)
    }

    fn word(&self, word: &str) -> bool {
        !self.token.escaped && matches!(self.token.kind, TokenKind::Keyword(k) if k == word)
    }

    fn contextual(&self, name: &str) -> bool {
        !self.token.escaped && matches!(&self.token.kind, TokenKind::Identifier(s) if s == name)
    }

    fn async_function(&self) -> bool {
        if !self.contextual("async") {
            return false;
        }
        let next = self.lexer.clone().next_token();
        !next.line_break_before && !next.escaped && next.kind == TokenKind::Keyword("function")
    }

    fn eat(&mut self, punct: &str) -> bool {
        if !self.at(punct) {
            return false;
        }
        self.bump();
        true
    }

    fn expect(&mut self, punct: &str) -> Parsed<()> {
        if self.eat(punct) {
            Ok(())
        } else {
            Err(self.error(&format!("expected '{punct}'")))
        }
    }

    fn identifier(&mut self) -> Parsed<String> {
        match self.token.kind {
            TokenKind::Keyword("yield") if self.yield_mode != KeywordMode::Identifier => {
                Err(self.error("cannot use yield as an identifier in a generator"))
            }
            TokenKind::Keyword("await") if self.context == Context::StaticBlock => Err(self
                .error("Unexpected identifier 'await'. Cannot use 'await' within static block.")),
            TokenKind::Keyword("await") if self.lexer.mode == Mode::Module => {
                Err(self.error("Cannot use 'await' as an identifier in a module."))
            }
            TokenKind::Keyword("await") if self.await_mode != KeywordMode::Identifier => {
                Err(self.error("cannot use await as an identifier in an async function"))
            }
            TokenKind::Identifier(_) => {
                let TokenKind::Identifier(name) = self.bump() else {
                    unreachable!()
                };
                Ok(name)
            }
            TokenKind::Keyword(k)
                if k == "await" || (!self.strict() && matches!(k, "yield" | "let")) =>
            {
                self.bump();
                Ok(k.into())
            }
            _ => Err(self.error("expected an identifier")),
        }
    }

    fn property_name(&mut self) -> Parsed<String> {
        if let TokenKind::Keyword(k) = self.token.kind {
            self.bump();
            Ok(k.into())
        } else {
            self.identifier()
        }
    }
}
