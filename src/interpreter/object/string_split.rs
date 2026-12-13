// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The String.prototype
// split dispatch, limit conversion and result-array construction are adapted
// from WebKit at revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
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

//! Direct `String.prototype.split` with string and regular expression
//! separators.
//!
//! `undefined` is the one separator that is not converted to a string: it
//! returns the whole input as a single element, or an empty array when the
//! limit is zero. Every other separator is converted with the interpreter's
//! bounded string conversion. A branded regex is split through
//! [`crate::regex_replace::split`], which makes a sticky clone and therefore
//! never reads or changes the original `lastIndex`.
//!
//! The limit is the builtin's `ToUint32` value. Captured groups become result
//! elements, with `undefined` for a group that did not participate. Both the
//! element count and the receiver length are bounded before a dense result
//! array is allocated.

use super::*;
use crate::numeric::to_uint32;
use crate::regex_replace::{self, RegexReplaceError};
use crate::string_replace::ReplaceError;
use crate::strings;

/// Match the bulk-array operations' dense-result bound.
const MAX_SPLIT_ELEMENTS: u32 = 1 << 20;
/// Reuse identical result strings and bound the distinct-string storage.
/// Repeated separators and capture text therefore cost one heap string each,
/// while a split with many distinct pieces fails before exhausting memory.
const MAX_SPLIT_STRINGS: usize = 1 << 18;

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl Runtime<'_> {
    /// Run `String.prototype.split` with an optional separator and limit.
    pub(crate) fn string_split(
        &self,
        string: &[u16],
        separator: Option<&R>,
        limit: Option<&R>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let limit = split_limit(limit)?;
        let separator = match separator {
            None => None,
            Some(value) if value.as_scalar().is_some_and(Word::is_undefined) => None,
            Some(value) => Some(value),
        };

        let Some(separator) = separator else {
            return self.literal_split(string, None, limit, site);
        };
        if separator.is_regexp() {
            return self.regex_split(string, separator, limit, site);
        }

        let units = separator.try_string_units(HOST_STRING_LIMIT)?;
        self.literal_split(string, Some(&units), limit, site)
    }

    fn literal_split(
        &self,
        string: &[u16],
        separator: Option<&[u16]>,
        limit: Option<u32>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let limit_value = limit.unwrap_or(u32::MAX);
        let Some(separator) = separator else {
            if limit_value == 0 {
                return self.split_array(Vec::new(), site);
            }
            return self.split_array(core::iter::once(Some(string.to_vec())), site);
        };

        let bound = if separator.is_empty() {
            string.len()
        } else {
            string.len() / separator.len() + 1
        };
        if bound.min(limit_value as usize) > MAX_SPLIT_ELEMENTS as usize {
            return Err(self.throw_range_error("Out of memory", site));
        }

        let parts = strings::split(string, separator, limit.map(f64::from));
        self.split_array(parts.into_iter().map(Some), site)
    }

    fn regex_split(
        &self,
        string: &[u16],
        separator: &R,
        limit: Option<u32>,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let R::Object(object) = separator else {
            return Err(unsupported(site));
        };
        let Some(regex) = self.realm().regexes.get(object.identity()) else {
            return Err(unsupported(site));
        };
        let regex = regex.borrow();
        let mut shared: Option<Arc<[u16]>> = None;
        let parts = regex_replace::split_observing(string, &regex, limit, |matched| {
            let input = shared.get_or_insert_with(|| string.into());
            self.realm()
                .record_shared_legacy_match(input.clone(), matched);
        });
        drop(regex);

        match parts {
            Ok(parts) => self.split_array(parts, site),
            Err(RegexReplaceError::Replace(
                ReplaceError::OutputTooLarge | ReplaceError::AllocationFailed,
            )) => Err(self.throw_range_error("Out of memory", site)),
            Err(RegexReplaceError::Replace(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Match(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Compile(_)) => Err(unsupported(site)),
            Err(RegexReplaceError::Abrupt(never)) => match never {},
        }
    }

    fn split_array<I>(&self, parts: I, site: Site<'_>) -> Result<R, Error>
    where
        I: IntoIterator<Item = Option<Vec<u16>>>,
        I::IntoIter: ExactSizeIterator,
    {
        let parts = parts.into_iter();
        let count = u32::try_from(parts.len())
            .map_err(|_| self.throw_range_error("Out of memory", site))?;
        if count > MAX_SPLIT_ELEMENTS {
            return Err(self.throw_range_error("Out of memory", site));
        }

        let R::Object(array) = self.realm().create_dense_array(count)? else {
            unreachable!("array creation returns an object")
        };
        let mut strings: HashMap<Arc<[u16]>, Value> = HashMap::new();
        for (index, part) in parts.enumerate() {
            let key = PropertyKey::from(index.to_string());
            let value = match part {
                None => Value::UNDEFINED,
                Some(units) => {
                    let units: Arc<[u16]> = units.into();
                    if let Some(value) = strings.get(&units) {
                        *value
                    } else {
                        if strings.len() >= MAX_SPLIT_STRINGS {
                            return Err(self.throw_range_error("Out of memory", site));
                        }
                        let value = self.realm().store(R::String(units.clone()))?;
                        strings.insert(units, value);
                        value
                    }
                }
            };
            self.realm()
                .space
                .set(array.identity(), &key, value, array.identity())
                .map_err(|_| Error::Property)?;
        }
        Ok(R::Object(array))
    }
}

fn split_limit(limit: Option<&R>) -> Result<Option<u32>, Error> {
    let Some(value) = limit else {
        return Ok(None);
    };
    if value.as_scalar().is_some_and(Word::is_undefined) {
        return Ok(None);
    }
    Ok(Some(to_uint32(value.try_to_number()?)))
}
