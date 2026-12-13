// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
// Original Rust is BSD-3-Clause. Algorithm steps follow WebKit
// Source/JavaScriptCore/runtime/RegExpPrototype.cpp. See regex_replace.rs
// for upstream notices and COPYING.LIB.

//! Primitive operations only. The compiler keeps iteration state and all
//! observable property accesses in the calling VM frame.

use super::*;
use crate::regex_exec::advance_string_index;

#[derive(Clone, Copy)]
pub(crate) enum RegexStep {
    Unicode,
    Advance,
    Exec,
}

impl Runtime<'_> {
    pub(crate) fn regex_protocol_step(
        &self,
        step: RegexStep,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use RegexStep::*;
        match (step, args) {
            (Unicode, [flags]) => {
                let units = flags.try_string_units(HOST_STRING_LIMIT)?;
                Ok(Word::from_bool(units.contains(&117) || units.contains(&118)).into())
            }
            (Advance, [text, index, unicode]) => {
                let units = text.try_string_units(HOST_STRING_LIMIT)?;
                let next = advance_string_index(
                    &units,
                    regex::to_length(index.to_number()),
                    unicode.truthy(),
                );
                Ok(Word::from_number_purified(next as f64).into())
            }
            (Exec, [R::Object(rx), input, index]) => {
                // The input property of every result can share this immutable
                // allocation, even when a script retains earlier matches.
                let input = match input {
                    R::String(text) if text.len() <= HOST_STRING_LIMIT => text.clone(),
                    _ => input
                        .try_string_units(HOST_STRING_LIMIT)?
                        .into_owned()
                        .into(),
                };
                rx.regex_exec_at(&input, regex::to_length(index.to_number()), site.offset)
            }
            _ => Err(Error::Heap),
        }
    }
}
