// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust code is BSD-3-Clause. Source context handling adapted
// from WebKit Source/JavaScriptCore/runtime/ErrorInstance.cpp. See
// ../WEBKIT-LICENSES and ../COPYING.LIB.
//! Private names are opaque heap identities held in class lexical slots.
//! Private operations never coerce keys or consult prototypes or accessors.

use super::*;
use crate::interpreter::{FieldSite, SourceText, in_error_message, trim_in_whitespace};
use crate::property::DefineError;

pub(in crate::interpreter) enum PrivateAccess {
    Has,
    Get,
    Set(R),
    Define(R),
}

impl Realm {
    pub(in crate::interpreter) fn private_access(
        self: &Rc<Self>,
        base: R,
        name: R,
        access: PrivateAccess,
        offset: usize,
        source: SourceText<'_>,
    ) -> Result<R, Error> {
        let throw = |message: Vec<u16>| {
            let value = self.exception("TypeError", R::String(message.into()))?;
            Err(Error::Thrown { offset, value })
        };
        let invalid = |message: &str| {
            let mut message: Vec<_> = message.encode_utf16().collect();
            append_location(&mut message, source, offset);
            throw(message)
        };
        let R::Object(object) = base else {
            if matches!(access, PrivateAccess::Has) {
                return throw(in_error_message(&base, &[], None)?);
            }
            let message = match base.as_scalar() {
                Some(w) if w.is_null() => "null is not an object",
                Some(w) if w.is_undefined() => "undefined is not an object",
                _ => "Cannot access invalid private field",
            };
            return invalid(message);
        };
        let owner = object.identity();
        let identity = name.object()?.identity();
        let define = matches!(access, PrivateAccess::Define(_));
        match access {
            PrivateAccess::Has | PrivateAccess::Get => {
                let value = self
                    .space
                    .private_field(owner, identity)
                    .map_err(|_| Error::Heap)?;
                if matches!(access, PrivateAccess::Has) {
                    return Ok(Word::from_bool(value.is_some()).into());
                }
                match value {
                    Some(value) => self.load(value),
                    None => invalid("Cannot access invalid private field"),
                }
            }
            PrivateAccess::Set(value) | PrivateAccess::Define(value) => {
                let value = self.store(value)?;
                match self.space.put_private_field(owner, identity, value, define) {
                    Ok(()) => Ok(Word::UNDEFINED.into()),
                    Err(ObjError::TypeError(message)) => invalid(message),
                    Err(ObjError::Define(DefineError::NotExtensible)) => throw(
                        "Attempting to define private field on object that is not extensible."
                            .encode_utf16()
                            .collect(),
                    ),
                    Err(_) => Err(Error::Heap),
                }
            }
        }
    }
}

// As in runtime/ErrorInstance.cpp, an approximate location shows up to
// twenty UTF-16 units on either side, bounded by the current source line.
fn append_location(message: &mut Vec<u16>, source: SourceText<'_>, offset: usize) {
    let span = match source.field_site {
        Some(FieldSite::Base(None)) => {
            message.extend(" (near '...(function () { })...')".encode_utf16());
            return;
        }
        Some(FieldSite::Base(Some(at)) | FieldSite::Static(at)) => {
            if at == 0 || at > source.text.len() {
                return;
            }
            let left = &source.text[at.saturating_sub(20)..at];
            let right = &source.text[at..source.text.len().min(at + 20)];
            let newline = |&c: &u16| c == u16::from(b'\n');
            let start = at - left.rsplit(newline).next().unwrap().len();
            let end = at + right.split(newline).next().unwrap().len();
            message.extend(" (near '...".encode_utf16());
            message.extend_from_slice(trim_in_whitespace(&source.text[start..end]));
            message.extend("...')".encode_utf16());
            return;
        }
        Some(FieldSite::Derived(0, 0)) => {
            message.extend(" (evaluating 'super(...args)')".encode_utf16());
            return;
        }
        Some(FieldSite::Derived(start, end)) => Some((start, end)),
        None => source
            .expression_spans
            .and_then(|spans| spans.get(&offset).copied()),
    };
    if let Some(text) = span.and_then(|(start, end)| source.text.get(start..end)) {
        message.extend(" (evaluating '".encode_utf16());
        message.extend_from_slice(text);
        message.extend("')".encode_utf16());
    }
}
