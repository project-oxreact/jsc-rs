// SPDX-License-Identifier: BSD-3-Clause
//! Module types are part of instance identity, never of path resolution.
use super::*;
use crate::json::events::{Failure, Leaf, Sink, parse_with};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum ModuleType {
    JavaScript,
    Json,
    Text,
}

impl ModuleType {
    // The existing request channel transports opaque string keys. Tag every
    // key, including JS, so no user-supplied name can alias another type.
    pub(crate) fn key(self, id: &str) -> String {
        let tag = match self {
            Self::JavaScript => 's',
            Self::Json => 'j',
            Self::Text => 't',
        };
        format!("{tag}{id}")
    }
    pub(crate) fn decode(key: &str) -> Option<(Self, &str)> {
        let kind = match key.as_bytes().first()? {
            b's' => Self::JavaScript,
            b'j' => Self::Json,
            b't' => Self::Text,
            _ => return None,
        };
        Some((kind, &key[1..]))
    }
    pub(super) fn request(info: &parser::RequestInfo) -> Option<Self> {
        match info.attributes.first().map(|attr| attr.value.as_str()) {
            None => Some(Self::JavaScript),
            Some("json") => Some(Self::Json),
            Some("text") => Some(Self::Text),
            _ => None,
        }
    }
    pub(super) fn parse(self, id: &str, source: &[u16]) -> Result<parser::Module, Error> {
        match self {
            Self::JavaScript => {
                return parser::parse_module(source).map_err(|error| Error::Parse {
                    module: id.into(),
                    error,
                });
            }
            Self::Json => match parse_with(source, &mut Validate) {
                Ok(()) => {}
                Err(Failure::Syntax(message)) => {
                    return Err(Error::Json {
                        module: id.into(),
                        message,
                    });
                }
                Err(Failure::Sink(never)) => match never {},
            },
            Self::Text => {}
        }
        // No synthetic JS source. The compiler populates the one export
        // cell during instantiation, in the executing realm.
        let at = crate::lexer::Position {
            line: 1,
            column: 0,
            offset: 0,
        };
        Ok(parser::Module {
            program: parser::Program {
                strict: true,
                ..Default::default()
            },
            requests: vec![],
            request_info: vec![],
            imports: vec![],
            star_exports: vec![],
            top_level_await: false,
            exports: vec![parser::Export {
                name: "default".into(),
                source: ExportSource::Local(DEFAULT.into()),
                span: parser::Span { start: at, end: at },
            }],
        })
    }
}

pub(crate) const DEFAULT: &str = "*default*";

// Use precisely the VM's iterative grammar, without allocating JS objects
// during linking or recursively constructing and dropping an intermediate tree.
struct Validate;
impl Sink for Validate {
    type Error = std::convert::Infallible;
    fn leaf(&mut self, _: Leaf<'_>) -> Result<(), Self::Error> {
        Ok(())
    }
    fn key(&mut self, _: &[u16]) -> Result<(), Self::Error> {
        Ok(())
    }
    fn begin_object(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn end_object(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn begin_array(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn end_array(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}
