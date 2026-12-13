// SPDX-License-Identifier: BSD-3-Clause
//! Static module records. Request indices preserve source order, including
//! side-effect imports and empty re-export lists.

use super::*;
use statement::check_strict_binding;

const DEFAULT_BINDING: &str = "*default*";

#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    /// Executable declarations and statements, without linkage directives.
    pub program: Program,
    /// Includes statically unreachable awaits, but excludes nested functions.
    pub top_level_await: bool,
    pub requests: Vec<String>,
    /// Parallel to requests. Do not merge references with different phases or types.
    pub request_info: Vec<RequestInfo>,
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
    pub star_exports: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestInfo {
    /// The quoted module specifier, in UTF-16 source units.
    pub span: Span,
    pub deferred: bool,
    pub attributes: Vec<ImportAttribute>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportAttribute {
    pub key: String,
    pub value: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportName {
    Name(String),
    Namespace,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    pub request: usize,
    pub imported: ImportName,
    pub local: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    pub name: String,
    pub source: ExportSource,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportSource {
    Local(String),
    ReExport {
        request: usize,
        imported: ImportName,
    },
}

#[derive(Default)]
struct Record {
    requests: Vec<String>,
    request_info: Vec<RequestInfo>,
    imports: Vec<Import>,
    exports: Vec<Export>,
    stars: Vec<usize>,
    names: HashSet<String>,
}

impl Record {
    fn export(&mut self, name: String, source: ExportSource, span: Span) -> Parsed<()> {
        if !self.names.insert(name.clone()) {
            return Err(ParseError {
                span,
                message: format!("duplicate export '{name}'"),
            });
        }
        self.exports.push(Export { name, source, span });
        Ok(())
    }
}

/// Parse strict module code. Specifiers are decoded but never resolved or
/// fetched. A default expression has a private, unspellable local binding.
pub fn parse_module(source: &[u16]) -> Result<Module, ParseError> {
    parse(source, false)
}

pub(super) fn parse(source: &[u16], shell_diagnostic: bool) -> Parsed<Module> {
    let mut lexer = Lexer::utf16(source);
    lexer.mode = Mode::Module;
    let mut p = new_parser(lexer, Context::Script);
    p.await_mode = KeywordMode::Operator;
    let record = module_items(&mut p).map_err(|mut error| {
        // Keep the offending token in the public parser. The shell uses
        // the lookahead line for checks made after the whole production.
        if shell_diagnostic
            && (error.message.starts_with("undeclared export ")
                || error.message.starts_with("duplicate export ")
                || error.message.starts_with("Cannot export a duplicate ")
                || error.message.starts_with("Cannot use module export names ")
                || error
                    .message
                    .contains("function that shadows a let/const/class/function variable")
                || error.message == "invalid local export name")
        {
            error.span = p.token.span;
        }
        error
    })?;
    Ok(Module {
        program: p.program,
        top_level_await: p.top_level_await,
        requests: record.requests,
        request_info: record.request_info,
        imports: record.imports,
        exports: record.exports,
        star_exports: record.stars,
    })
}

fn module_items(p: &mut Parser<'_>) -> Parsed<Record> {
    let mut record = Record::default();
    while p.token.kind != TokenKind::Eof {
        if p.word("import")
            && !matches!(
                p.lexer.clone().next_token().kind,
                TokenKind::Punctuator("(" | ".")
            )
        {
            p.bump();
            p.import_clause(&mut record)?;
        } else if p.word("export") {
            p.bump();
            p.export_clause(&mut record)?;
        } else {
            let id = p.statement(true)?;
            p.program.body.push(id);
        }
    }
    p.cover.finish()?;
    let scope = &p.scopes[0];
    for export in &record.exports {
        if let ExportSource::Local(local) = &export.source
            && !scope.vars.contains(local)
            && !scope.lexical.contains(local)
        {
            return Err(ParseError {
                span: export.span,
                message: format!("undeclared export '{local}'"),
            });
        }
    }
    // Analysis follows parsing so an invalid attribute cannot mask a
    // syntax error later in the same source.
    for attribute in record.request_info.iter().flat_map(|r| &r.attributes) {
        if attribute.key != "type"
            || !matches!(
                attribute.value.as_str(),
                "json" | "text" | "css" | "webassembly"
            )
        {
            return Err(ParseError {
                span: attribute.span,
                message: "invalid import attribute".into(),
            });
        }
    }
    Ok(record)
}

enum RequestKind {
    SideEffect,
    Import,
    Deferred,
    Export,
}

impl Parser<'_> {
    fn module_string(&mut self) -> Parsed<String> {
        let TokenKind::String(units) = &self.token.kind else {
            return Err(self.error("expected a module string"));
        };
        let name = String::from_utf16(units).map_err(|_| {
            self.syntax_expected(
                "Expected a well-formed-unicode string for the module export name.",
            )
        })?;
        self.bump();
        Ok(name)
    }

    fn export_name(&mut self) -> Parsed<String> {
        if matches!(self.token.kind, TokenKind::String(_)) {
            self.module_string()
        } else {
            self.property_name()
        }
    }

    fn attributes(&mut self) -> Parsed<Vec<ImportAttribute>> {
        let mut attributes = Vec::new();
        if !self.word("with") {
            return Ok(attributes);
        }
        self.bump();
        if !self.eat("{") {
            return Err(
                self.syntax_expected("Expected opening '{' at the start of import attribute.")
            );
        }
        let mut keys = HashSet::new();
        while !self.at("}") {
            let start = self.token.span.start;
            let key = match &self.token.kind {
                TokenKind::Identifier(k) => k.clone(),
                TokenKind::Keyword(k) => k.to_string(),
                TokenKind::String(k) => String::from_utf16_lossy(k),
                _ => return Err(self.syntax_expected("Expected an attribute key.")),
            };
            if !keys.insert(key.clone()) {
                return Err(self
                    .syntax_expected(&format!("A duplicate key for import attributes '{key}'.")));
            }
            self.bump();
            if !self.eat(":") {
                return Err(self.syntax_expected("Expected ':' after attribute key."));
            }
            let TokenKind::String(value) = &self.token.kind else {
                return Err(self.syntax_expected("Expected an attribute value."));
            };
            let value = String::from_utf16_lossy(value);
            self.bump();
            attributes.push(ImportAttribute {
                key,
                value,
                span: self.span_since(start),
            });
            if !self.eat(",") {
                break;
            }
        }
        if !self.eat("}") {
            return Err(self.syntax_expected("Expected '}' at the end of import attribute."));
        }
        Ok(attributes)
    }

    fn request(&mut self, record: &mut Record, kind: RequestKind) -> Parsed<usize> {
        if !matches!(kind, RequestKind::SideEffect) {
            if !self.contextual("from") {
                return Err(
                    self.syntax_expected(if matches!(kind, RequestKind::Export) {
                        "Expected 'from' before exported module name."
                    } else {
                        "Expected 'from' before imported module name."
                    }),
                );
            }
            self.bump();
        }
        let index = record.requests.len();
        let span = self.token.span;
        if !matches!(self.token.kind, TokenKind::String(_)) {
            return Err(self.syntax_expected("Imported modules names must be string literals."));
        }
        record.requests.push(self.module_string()?);
        let attributes = self.attributes()?;
        record.request_info.push(RequestInfo {
            span,
            deferred: matches!(kind, RequestKind::Deferred),
            attributes,
        });
        self.semicolon().map_err(|_| {
            self.syntax_expected(if matches!(kind, RequestKind::Export) {
                "Expected a ';' following a targeted export declaration."
            } else {
                "Expected a ';' following a targeted import declaration."
            })
        })?;
        Ok(index)
    }

    fn import_identifier(&mut self) -> Parsed<String> {
        if matches!(self.token.kind, TokenKind::Keyword("await")) {
            return Err(self.error("Cannot use 'await' as an imported binding name."));
        }
        self.identifier().map_err(|_| {
            self.syntax_expected("Expected a variable name for the import declaration.")
        })
    }

    fn import_binding(
        &mut self,
        record: &mut Record,
        imported: ImportName,
        local: String,
        span: Span,
    ) -> Parsed<()> {
        check_strict_binding(&local, span).map_err(|_| ParseError {
            span,
            message: format!("Cannot declare an imported binding named {local} in strict mode."),
        })?;
        self.declare(DeclKind::Let, &local, span)
            .map_err(|_| ParseError {
                span,
                message: format!("Cannot declare an imported binding name twice: '{local}'."),
            })?;
        record.imports.push(Import {
            request: record.requests.len(),
            imported,
            local,
            span,
        });
        Ok(())
    }

    fn import_clause(&mut self, record: &mut Record) -> Parsed<()> {
        if matches!(self.token.kind, TokenKind::String(_)) {
            self.request(record, RequestKind::SideEffect)?;
            return Ok(());
        }
        let deferred = self.contextual("defer")
            && self.lexer.clone().next_token().kind == TokenKind::Punctuator("*");
        if deferred {
            self.bump();
        } else if !self.at("*") && !self.at("{") {
            if !matches!(
                self.token.kind,
                TokenKind::Identifier(_) | TokenKind::Keyword("await")
            ) {
                return Err(self.syntax_expected("Expected namespace import or import list."));
            }
            let span = self.token.span;
            let local = self.import_identifier()?;
            self.import_binding(record, ImportName::Name("default".into()), local, span)?;
            if !self.eat(",") {
                self.request(record, RequestKind::Import)?;
                return Ok(());
            }
        }
        if self.eat("*") {
            if !self.contextual("as") {
                return Err(self.syntax_expected("Expected 'as' before imported binding name."));
            }
            self.bump();
            let span = self.token.span;
            let local = self.import_identifier()?;
            self.import_binding(record, ImportName::Namespace, local, span)?;
        } else {
            if !self.eat("{") {
                return Err(self.syntax_expected("Expected namespace import or import list."));
            }
            while !self.at("}") {
                let span = self.token.span;
                let shorthand = matches!(self.token.kind, TokenKind::Identifier(_));
                let string = matches!(self.token.kind, TokenKind::String(_));
                if !(shorthand || string || matches!(self.token.kind, TokenKind::Keyword(_))) {
                    return Err(self.syntax_expected("Expected an imported name or a module export name string for the import declaration."));
                }
                let name = self.export_name()?;
                let (local, span) = if self.contextual("as") {
                    self.bump();
                    let span = self.token.span;
                    (self.import_identifier()?, span)
                } else if shorthand {
                    (name.clone(), span)
                } else {
                    return Err(if string {
                        self.syntax_expected("Expected 'as' after the module export name string.")
                    } else if name == "await" {
                        self.error("Cannot use 'await' as an imported binding name.")
                    } else {
                        self.error("Cannot use keyword as imported binding name.")
                    });
                };
                self.import_binding(record, ImportName::Name(name), local, span)?;
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
        }
        self.request(
            record,
            if deferred {
                RequestKind::Deferred
            } else {
                RequestKind::Import
            },
        )?;
        Ok(())
    }

    fn export_clause(&mut self, record: &mut Record) -> Parsed<()> {
        let span = self.token.span;
        if self.word("default") {
            self.bump();
            return self.export_default(record, span);
        }
        if self.eat("*") {
            let alias = if self.contextual("as") {
                self.bump();
                if !matches!(
                    self.token.kind,
                    TokenKind::String(_) | TokenKind::Identifier(_) | TokenKind::Keyword(_)
                ) {
                    return Err(self.syntax_expected("Expected an exported name or a module export name string for the export declaration."));
                }
                Some(self.export_name()?)
            } else {
                None
            };
            let request = self.request(record, RequestKind::Export)?;
            if let Some(name) = alias {
                record.export(
                    name,
                    ExportSource::ReExport {
                        request,
                        imported: ImportName::Namespace,
                    },
                    span,
                )?;
            } else {
                record.stars.push(request);
            }
            return Ok(());
        }
        if self.eat("{") {
            let mut list = Vec::new();
            while !self.at("}") {
                let span = self.token.span;
                let local = matches!(self.token.kind, TokenKind::Identifier(_));
                let string = matches!(self.token.kind, TokenKind::String(_));
                if !(string || local || matches!(self.token.kind, TokenKind::Keyword(_))) {
                    return Err(self.syntax_expected("Expected a variable name or a module export name string for the export declaration."));
                }
                let original = self.export_name()?;
                let local = local
                    && !matches!(
                        original.as_str(),
                        "implements"
                            | "interface"
                            | "package"
                            | "private"
                            | "protected"
                            | "public"
                            | "static"
                    );
                let (exported, alias) = if self.contextual("as") {
                    self.bump();
                    let alias = self.token.span;
                    (self.export_name()?, alias)
                } else {
                    (original.clone(), span)
                };
                list.push((original, exported, local, string, span, alias));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
            let request = if self.contextual("from") {
                Some(self.request(record, RequestKind::Export)?)
            } else {
                None
            };
            for (original, name, local, string, span, alias) in list {
                let source = if let Some(request) = request {
                    ExportSource::ReExport {
                        request,
                        imported: ImportName::Name(original),
                    }
                } else if local {
                    ExportSource::Local(original)
                } else {
                    return Err(ParseError {
                        span,
                        message: if string {
                            "Cannot use module export names if they reference variable names in the current module."
                        } else {
                            "invalid local export name"
                        }.into(),
                    });
                };
                record.export(name, source, span).map_err(|mut error| {
                    error.span = alias;
                    error
                })?;
            }
            if request.is_none() {
                self.semicolon()?;
            }
            return Ok(());
        }
        if self.declaration_kind().is_none()
            && !self.word("function")
            && !self.async_function()
            && !self.word("class")
        {
            return Err(
                self.syntax_expected("Expected either a declaration or a variable statement.")
            );
        }
        if self.word("function")
            && self.lexer.clone().next_token().kind == TokenKind::Punctuator("(")
        {
            return Err(self.error("Function statements must have a name."));
        }
        if self.word("class") {
            match self.lexer.clone().next_token().kind {
                TokenKind::Punctuator("{") => {
                    return Err(self.error("Class statements must have a name."));
                }
                TokenKind::Keyword("extends") => {
                    return Err(self.error("Cannot use the keyword 'extends' as a class name."));
                }
                _ => {}
            }
        }
        let id = self.statement(true)?;
        let mut names = Vec::new();
        match &self.program.stmt(id).kind {
            StmtKind::Declaration(d) => {
                names.extend(d.bindings.iter().map(|b| (b.name.as_str(), b.span)))
            }
            StmtKind::PatternDeclaration(d) => {
                for binding in &d.bindings {
                    binding.names(&mut names)
                }
            }
            StmtKind::Function(f) => {
                names.push((self.program.function(*f).name.as_deref().unwrap(), span))
            }
            StmtKind::Class(c) => names.push((c.name.as_deref().unwrap(), span)),
            _ => unreachable!(),
        }
        for (local, span) in names {
            record
                .export(local.into(), ExportSource::Local(local.into()), span)
                .map_err(|mut err| {
                    match &self.program.stmt(id).kind {
                        StmtKind::Function(_) => {
                            err.message =
                                format!("Cannot export a duplicate function name: '{local}'.")
                        }
                        StmtKind::Class(_) => {
                            err.message =
                                format!("Cannot export a duplicate class name: '{local}'.")
                        }
                        _ => {}
                    }
                    err
                })?;
        }
        self.program.body.push(id);
        Ok(())
    }

    fn export_default(&mut self, record: &mut Record, span: Span) -> Parsed<()> {
        let start = self.token.span.start;
        let (kind, local) = if self.word("function") || self.async_function() {
            let id = self.function(false)?;
            let name = self.program.functions[id.0]
                .name
                .get_or_insert_with(|| DEFAULT_BINDING.into())
                .clone();
            (StmtKind::Function(id), name)
        } else if self.word("class") {
            let mut class = self.class(false)?;
            let name = class
                .name
                .get_or_insert_with(|| DEFAULT_BINDING.into())
                .clone();
            (StmtKind::Class(class), name)
        } else {
            let value = self.expression(expression::ASSIGN, true)?;
            self.semicolon().map_err(|_| {
                self.syntax_expected("Expected a ';' following a targeted export declaration.")
            })?;
            let binding = Binding {
                name: DEFAULT_BINDING.into(),
                init: Some(value),
                span,
            };
            (
                StmtKind::Declaration(Declaration {
                    kind: DeclKind::Const,
                    bindings: vec![binding],
                }),
                DEFAULT_BINDING.into(),
            )
        };
        record.export("default".into(), ExportSource::Local(local.clone()), span)?;
        self.declare(DeclKind::Let, &local, span)?;
        let id = self.push_statement(start, kind);
        self.program.body.push(id);
        Ok(())
    }
}
