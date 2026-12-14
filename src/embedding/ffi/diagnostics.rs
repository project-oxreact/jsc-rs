// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/API/JSBase.cpp and
// JSObjectRef.cpp. See src/embedding/NOTICE for the original terms.
//! The source URL and starting line that the C entry points accept.

use super::{Failure, JSStringRef, OpaqueJSContext, Value, ValueBits};
use crate::compiler::SourceOrigin;
use crate::embedding::script::Diagnostic;
use std::ffi::c_int;

/// An empty URL names no source. Lone surrogates become U+FFFD.
pub(super) fn origin_of(url: Option<&[u16]>, starting_line: c_int) -> SourceOrigin {
    SourceOrigin {
        url: url
            .filter(|units| !units.is_empty())
            .map(|units| String::from_utf16_lossy(units).into()),
        first_line: starting_line,
    }
}

/// # Safety
/// A non-null URL must be a live JSStringRef from this library for the call.
pub(super) unsafe fn origin(url: JSStringRef, starting_line: c_int) -> SourceOrigin {
    // SAFETY: The caller keeps the immutable string alive while we copy it.
    let url = unsafe { url.as_ref() }.map(|s| s.units());
    origin_of(url, starting_line)
}

/// Whether the C caller passed a URL string. The reference records an empty
/// one on a syntax error and leaves a null one out.
#[derive(Clone, Copy)]
pub(super) enum UrlArgument {
    Supplied,
    Null,
}

impl UrlArgument {
    pub(super) fn of(url: JSStringRef) -> Self {
        if url.is_null() {
            Self::Null
        } else {
            Self::Supplied
        }
    }
}

/// A SyntaxError with the enumerable `line` and `sourceURL` of a source which
/// did not parse. The diagnostic counts its line from one. `url` says whether
/// the caller supplied a URL: the reference then records even an empty one.
pub(super) fn syntax_error(
    ctx: &OpaqueJSContext,
    failure: &Diagnostic,
    origin: &SourceOrigin,
    url: UrlArgument,
) -> Result<usize, Failure> {
    let error = ctx.make_syntax_error(&failure.message)?;
    let line = origin
        .first_line
        .max(1)
        .wrapping_add(failure.line.wrapping_sub(1));
    let line = ctx
        .immediate(ValueBits::from_i32(line))
        .ok_or(Failure::Execution)?;
    ctx.set_property(error, &"line".encode_utf16().collect::<Vec<_>>(), line, 0)?;
    let empty = matches!(url, UrlArgument::Supplied).then_some("");
    if let Some(url) = origin.url.as_deref().or(empty) {
        let url = ctx
            .allocate(Value::String(url.encode_utf16().collect()))
            .ok_or(Failure::Execution)?;
        let key: Vec<_> = "sourceURL".encode_utf16().collect();
        ctx.set_property(error, &key, url, 0)?;
    }
    Ok(error)
}
