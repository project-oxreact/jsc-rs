// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The String.prototype
// replace dispatch and lastIndex handling are adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//
// Those files are available under the GNU Lesser General Public License,
// version 2 or later. See COPYING.LIB in this repository.
//

// RegExpPrototype.cpp
/*
 *  Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
 *  Copyright (C) 2003-2021 Apple Inc. All rights reserved.
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

// StringPrototype.cpp
/*
 *  Copyright (C) 1999-2001 Harri Porten (porten@kde.org)
 *  Copyright (C) 2004-2024 Apple Inc. All rights reserved.
 *  Copyright (C) 2009 Torch Mobile, Inc.
 *  Copyright (C) 2015 Jordan Harband (ljharb@gmail.com)
 *
 *  This library is free software; you can redistribute it and/or
 *  modify it under the terms of the GNU Lesser General Public
 *  License as published by the Free Software Foundation; either
 *  version 2 of the License, or (at your option) any later version.
 *
 *  This library is distributed in the hope that it will be useful,
 *  but WITHOUT ANY WARRANTY; without even the implied warranty of
 *  MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 *  Lesser General Public License for more details.
 *
 *  You should have received a copy of the GNU Lesser General Public
 *  License along with this library; if not, write to the Free Software
 *  Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 *
 */

//! Direct `String.prototype.replace` and `replaceAll` over a branded regex.
//!
//! The pattern and replacement are already flattened by the builtin call
//! path. Replacement callbacks are not represented by interpreter values yet,
//! so only a substitution string reaches this bridge. Global patterns replace
//! every match and leave `lastIndex` at zero. Non-global patterns search from
//! zero and leave `lastIndex` unchanged, including sticky patterns, matching
//! JavaScriptCore's direct string-replace path.
//!
//! The output is bounded by the same host limit as the other direct string
//! methods. An oversized substitution is rejected before the output buffer is
//! built, which keeps the pinned `regress-191563.js` case from allocating a
//! giant string only to fail.

use super::*;
use crate::regex_replace::{self, RegexReplaceError};
use crate::string_replace::ReplaceError;

/// Match the compiler's `MAX_UNITS` host bound for direct string results.
const REPLACE_LIMIT: usize = 1 << 24;

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl Runtime<'_> {
    /// Run `replace` or `replaceAll` with a branded regular expression.
    pub(crate) fn string_replace_regex(
        &self,
        string: &[u16],
        pattern: &R,
        replacement: &[u16],
        all: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = pattern else {
            return Err(unsupported(site));
        };
        let Some(regex) = self.realm().regexes.get(object.identity()) else {
            return Err(unsupported(site));
        };
        let mut regex = regex.borrow_mut();
        let global = regex.global();
        if all && !global {
            return Err(self.throw_type_error(
                "String.prototype.replaceAll argument must not be a non-global regular expression",
                site,
            ));
        }

        // A global replacement resets lastIndex before matching. A non-global
        // replacement searches from zero even when it is sticky, and does not
        // update the property.
        if global {
            object.set_last_index(0)?;
        } else {
            regex.set_last_index(0);
        }

        let outcome =
            regex_replace::replace_with_limit_last(string, &mut regex, replacement, REPLACE_LIMIT);
        drop(regex);

        match outcome {
            Ok((units, last_match)) => {
                if let Some(matched) = last_match {
                    self.realm().record_legacy_match(string, &matched);
                }
                Ok(R::String(units.into()))
            }
            Err(RegexReplaceError::Replace(
                ReplaceError::OutputTooLarge | ReplaceError::AllocationFailed,
            )) => Err(self.throw_range_error("Out of memory", site)),
            Err(RegexReplaceError::Replace(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Match(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Compile(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Abrupt(never)) => match never {},
        }
    }
}
