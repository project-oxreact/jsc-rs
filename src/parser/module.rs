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
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
    pub star_exports: Vec<usize>,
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
    std::mem::take(&mut p.cover).finish()?;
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
    Ok(record)
}

impl Parser<'_> {
    fn module_string(&mut self) -> Parsed<String> {
        let TokenKind::String(units) = &self.token.kind else {
            return Err(self.error("expected a module string"));
        };
        let name =
            String::from_utf16(units).map_err(|_| self.error("invalid Unicode module name"))?;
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

    fn module_word(&mut self, name: &str) -> Parsed<()> {
        if !self.contextual(name) {
            return Err(self.error(&format!("expected '{name}'")));
        }
        self.bump();
        Ok(())
    }

    fn request(&mut self, record: &mut Record, from: bool) -> Parsed<usize> {
        if from {
            self.module_word("from")?;
        }
        let index = record.requests.len();
        record.requests.push(self.module_string()?);
        if self.word("with") {
            return Err(self.error("import attributes are unsupported"));
        }
        self.semicolon()?;
        Ok(index)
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
            self.request(record, false)?;
            return Ok(());
        }
        if !self.at("*") && !self.at("{") {
            let span = self.token.span;
            let local = self.identifier()?;
            self.import_binding(record, ImportName::Name("default".into()), local, span)?;
            if !self.eat(",") {
                self.request(record, true)?;
                return Ok(());
            }
        }
        if self.eat("*") {
            self.module_word("as")?;
            let span = self.token.span;
            let local = self.identifier()?;
            self.import_binding(record, ImportName::Namespace, local, span)?;
        } else {
            self.expect("{")?;
            while !self.at("}") {
                let span = self.token.span;
                let shorthand = matches!(self.token.kind, TokenKind::Identifier(_));
                let name = self.export_name()?;
                let (local, span) = if self.contextual("as") {
                    self.bump();
                    let span = self.token.span;
                    (self.identifier()?, span)
                } else if shorthand {
                    (name.clone(), span)
                } else {
                    return Err(self.error("import requires a local alias"));
                };
                self.import_binding(record, ImportName::Name(name), local, span)?;
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
        }
        self.request(record, true)?;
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
                Some(self.export_name()?)
            } else {
                None
            };
            let request = self.request(record, true)?;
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
                let original = self.export_name()?;
                let exported = if self.contextual("as") {
                    self.bump();
                    self.export_name()?
                } else {
                    original.clone()
                };
                list.push((original, exported, local, span));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
            let request = if self.contextual("from") {
                Some(self.request(record, true)?)
            } else {
                self.semicolon()?;
                None
            };
            for (original, name, local, span) in list {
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
                        message: "invalid local export name".into(),
                    });
                };
                record.export(name, source, span)?;
            }
            return Ok(());
        }
        if self.declaration_kind().is_none()
            && !self.word("function")
            && !self.async_function()
            && !self.word("class")
        {
            return Err(self.error("expected an export declaration"));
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
            record.export(local.into(), ExportSource::Local(local.into()), span)?;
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
            self.semicolon()?;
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
