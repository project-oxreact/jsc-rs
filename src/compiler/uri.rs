// SPDX-License-Identifier: BSD-3-Clause
//! Global URI builtins over the pure helpers in [`crate::uri`].
//!
//! This module only adapts host dispatch, primitive `ToString` coercion and
//! catchable `URIError` construction. The encoding and decoding algorithms,
//! including their WebKit notices, live in `src/uri.rs`.

use super::{RuntimeValue, Word};
use crate::interpreter::{Error, Runtime, Site};

/// Which global URI function is being called.
#[derive(Clone, Copy)]
pub(super) enum UriBuiltin {
    Encode,
    EncodeComponent,
    Decode,
    DecodeComponent,
    Escape,
    Unescape,
}

fn string_units(value: &RuntimeValue) -> Result<Vec<u16>, Error> {
    let text = if value.is_array() {
        value.array_join(&[])?
    } else {
        value.to_js_string()
    };
    let units = text.try_string_units(crate::interpreter::HOST_STRING_LIMIT)?;
    Ok(units.into_owned())
}

/// Calls one of the global URI functions with `ToString` coercion.
pub(super) fn call(
    builtin: UriBuiltin,
    args: &[RuntimeValue],
    runtime: &Runtime<'_>,
    site: Site<'_>,
) -> Result<RuntimeValue, Error> {
    let undefined = RuntimeValue::Scalar(Word::UNDEFINED);
    let value = args.first().unwrap_or(&undefined);
    let input = string_units(value)?;
    let result = match builtin {
        UriBuiltin::Encode => crate::uri::encode_uri(&input),
        UriBuiltin::EncodeComponent => crate::uri::encode_uri_component(&input),
        UriBuiltin::Decode => crate::uri::decode_uri(&input),
        UriBuiltin::DecodeComponent => crate::uri::decode_uri_component(&input),
        UriBuiltin::Escape => return Ok(RuntimeValue::String(crate::uri::escape(&input).into())),
        UriBuiltin::Unescape => {
            return Ok(RuntimeValue::String(crate::uri::unescape(&input).into()));
        }
    };
    match result {
        Ok(units) => Ok(RuntimeValue::String(units.into())),
        Err(error) => Err(runtime.throw_error("URIError", error.message(), site)),
    }
}
