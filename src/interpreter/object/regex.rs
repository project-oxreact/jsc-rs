// SPDX-License-Identifier: BSD-3-Clause AND LGPL-2.0-or-later
//
// Original jsc-rs code is BSD 3-Clause (see LICENSE). The regular expression
// object storage and exec-result construction are adapted from WebKit at
// revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/RegExpConstructor.cpp
//   Source/JavaScriptCore/runtime/RegExpObject.cpp
//   Source/JavaScriptCore/runtime/RegExpObjectInlines.h
//   Source/JavaScriptCore/runtime/RegExpMatchesArray.cpp
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//
// Those files are available under the GNU Lesser General Public License,
// version 2 or later. See COPYING.LIB in this repository.
//
// Copyright (C) 1999-2000 Harri Porten (porten@kde.org)
// Copyright (C) 2003-2019 Apple Inc. All rights reserved.
// Copyright (C) 2009 Torch Mobile, Inc.
// Copyright (C) 2003-2018 Apple Inc. All rights reserved.
// Copyright (C) 2003-2021 Apple Inc. All rights reserved.
// Copyright (C) 2003-2023 Apple Inc. All rights reserved.
// Copyright (C) 2012-2026 Apple Inc. All rights reserved.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library; if not, write to the Free Software
// Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! Per-realm compiled `RegExp` storage and the `test`/`exec` object behavior.
//!
//! Regex literals are ordinary traced objects with `source`, `flags` and
//! `lastIndex` properties. Their compiled matcher is cached in the owning
//! realm under the object's handle; it neither keeps the object alive nor
//! escapes into a global table. A collection prunes entries whose regex object
//! is no longer live.

use super::*;
use crate::regex_exec::{RegExp, advance_string_index};
use crate::regexp::{Flags, flags_string};
use crate::yarr::{CompileError, NamedGroup};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const LAST_INDEX: &str = "lastIndex";
const SOURCE: &str = "source";
const FLAGS: &str = "flags";
const INDEX: &str = "index";
const INPUT: &str = "input";
const INDICES: &str = "indices";
const GROUPS: &str = "groups";

// Escape only the source exposed to script. Matching and cloning must
// continue to use the original pattern. Already escaped slashes and slashes
// inside character classes cannot terminate the literal.
fn literal_source(pattern: &[u16]) -> Arc<[u16]> {
    let mut units = Vec::with_capacity(pattern.len());
    let mut in_class = false;
    let mut escaped = false;
    for &unit in pattern {
        let escape = match unit {
            10 => Some("n"),
            13 => Some("r"),
            0x2028 => Some("u2028"),
            0x2029 => Some("u2029"),
            47 if !escaped && !in_class => Some("/"),
            _ => None,
        };
        if let Some(suffix) = escape {
            if !escaped {
                units.push(u16::from(b'\\'));
            }
            units.extend(suffix.encode_utf16());
        } else {
            if !escaped {
                match unit {
                    91 => in_class = true,
                    93 => in_class = false,
                    _ => {}
                }
            }
            units.push(unit);
        }
        escaped = !escaped && unit == u16::from(b'\\');
    }
    units.into()
}

#[derive(Default)]
pub(super) struct RegexStore {
    map: RefCell<HashMap<Value, Rc<RefCell<RegExp>>>>,
}

impl RegexStore {
    pub(super) fn retain_live(&self, space: &crate::objects::ObjectSpace) {
        self.map
            .borrow_mut()
            .retain(|id, _| space.vm().is_live(*id).unwrap_or(true));
    }

    pub(super) fn get(&self, id: Value) -> Option<Rc<RefCell<RegExp>>> {
        self.map.borrow().get(&id).cloned()
    }

    fn insert(&self, id: Value, regex: RegExp) -> Rc<RefCell<RegExp>> {
        let regex = Rc::new(RefCell::new(regex));
        self.map.borrow_mut().insert(id, regex.clone());
        regex
    }
}

fn unsupported(offset: usize) -> Error {
    Error::Unsupported {
        offset,
        opcode: "op_call",
    }
}

fn to_length(value: f64) -> usize {
    if value.is_nan() || value <= 0.0 {
        0
    } else {
        value.trunc().min(9_007_199_254_740_991.0) as usize
    }
}

fn property(key: &str) -> PropertyKey {
    PropertyKey::from(key)
}

impl Realm {
    fn syntax_error(self: &Rc<Self>, error: CompileError, offset: usize) -> Error {
        let message = match error {
            CompileError::PatternTooLarge => {
                "Invalid regular expression: regular expression too large".to_owned()
            }
            CompileError::QuantifierOutOfOrder => {
                "Invalid regular expression: numbers out of order in {} quantifier".to_owned()
            }
            CompileError::QuantifierWithoutAtom => {
                "Invalid regular expression: nothing to repeat".to_owned()
            }
            CompileError::QuantifierTooLarge => {
                "Invalid regular expression: number too large in {} quantifier".to_owned()
            }
            CompileError::MissingParentheses => "Invalid regular expression: missing )".to_owned(),
            CompileError::ParenthesesUnmatched => {
                "Invalid regular expression: unmatched parentheses".to_owned()
            }
            CompileError::ParenthesesTypeInvalid => {
                "Invalid regular expression: invalid group specifier name".to_owned()
            }
            CompileError::CharacterClassUnmatched => {
                "Invalid regular expression: missing terminating ] for character class".to_owned()
            }
            CompileError::CharacterClassRangeOutOfOrder => {
                "Invalid regular expression: range out of order in character class".to_owned()
            }
            CompileError::EscapeUnterminated => {
                "Invalid regular expression: \\ at end of pattern".to_owned()
            }
            CompileError::InvalidRegularExpressionFlags => {
                "Invalid flags supplied to RegExp constructor.".to_owned()
            }
            CompileError::InvalidUnicodeEscape => {
                "Invalid regular expression: invalid escaped character for Unicode pattern"
                    .to_owned()
            }
            CompileError::InvalidUnicodeEscapeSequence => {
                "Invalid regular expression: invalid Unicode \\u escape".to_owned()
            }
            CompileError::InvalidUnicodeCodePointEscape => {
                "Invalid regular expression: invalid Unicode code point \\u{} escape".to_owned()
            }
            CompileError::InvalidUnicodePropertyExpression => {
                "Invalid regular expression: invalid property expression".to_owned()
            }
            CompileError::InvalidControlEscape => {
                "Invalid regular expression: invalid \\c escape for Unicode pattern".to_owned()
            }
            CompileError::InvalidBackreference => {
                "Invalid regular expression: invalid backreference for Unicode pattern".to_owned()
            }
            CompileError::InvalidOctalEscape => {
                "Invalid regular expression: invalid octal escape for Unicode pattern".to_owned()
            }
            CompileError::InvalidRange => {
                "Invalid regular expression: invalid range in character class for Unicode pattern"
                    .to_owned()
            }
            CompileError::InvalidQuantifier => {
                "Invalid regular expression: invalid quantifier".to_owned()
            }
            CompileError::InvalidModifier => {
                "Invalid regular expression: invalid regular expression modifier".to_owned()
            }
            CompileError::UnrecognizedGroup => {
                "Invalid regular expression: unrecognized character after (?".to_owned()
            }
            CompileError::DuplicateGroupName => {
                "Invalid regular expression: duplicate group specifier name".to_owned()
            }
            CompileError::InvalidNamedBackreference => {
                "Invalid regular expression: invalid \\k<> named backreference".to_owned()
            }
            CompileError::IncompleteQuantifier => {
                "Invalid regular expression: incomplete {} quantifier for Unicode pattern"
                    .to_owned()
            }
            CompileError::UnmatchedBracket => {
                "Invalid regular expression: unmatched ] or } bracket for Unicode pattern"
                    .to_owned()
            }
            CompileError::Unsupported(feature) => {
                format!("Unsupported regular expression feature: {feature}")
            }
        };
        match self.exception("SyntaxError", R::text(&message)) {
            Ok(value) => Error::Thrown { offset, value },
            Err(error) => error,
        }
    }

    pub(crate) fn create_regex(
        self: &Rc<Self>,
        source: &[u16],
        flags: Flags,
        offset: usize,
    ) -> Result<R, Error> {
        let regex = match RegExp::new_with_flags(source, flags) {
            Ok(regex) => regex,
            Err(error) => return Err(self.syntax_error(error, offset)),
        };
        let roots = self.prototypes()?;
        self.collect()?;
        let id = self
            .space
            .new_object(Some(roots.regexp))
            .map_err(|_| Error::Heap)?;
        let object = self.root(id)?;
        self.set_regex_property(&object, SOURCE, R::String(literal_source(source)), false)?;
        self.set_regex_property(
            &object,
            FLAGS,
            R::String(flags_string(flags).as_str().encode_utf16().collect()),
            false,
        )?;
        self.set_regex_property(&object, LAST_INDEX, Word::from_i32(0).into(), true)?;
        for (name, flag) in [
            ("global", Flags::GLOBAL),
            ("ignoreCase", Flags::IGNORE_CASE),
            ("multiline", Flags::MULTILINE),
            ("dotAll", Flags::DOT_ALL),
            ("sticky", Flags::STICKY),
            ("hasIndices", Flags::HAS_INDICES),
        ] {
            self.set_regex_property(
                &object,
                name,
                Word::from_bool(flags.contains(flag)).into(),
                false,
            )?;
        }
        self.set_regex_property(
            &object,
            "unicode",
            Word::from_bool(flags.contains(Flags::UNICODE)).into(),
            false,
        )?;
        self.set_regex_property(&object, "unicodeSets", Word::from_bool(false).into(), false)?;
        self.regexes.insert(object.identity(), regex);
        Ok(R::Object(object))
    }

    fn set_regex_property(
        self: &Rc<Self>,
        object: &ObjectRef,
        key: &str,
        value: R,
        writable: bool,
    ) -> Result<(), Error> {
        let value = self.store(value)?;
        let descriptor = crate::property::Descriptor::data(
            Some(value),
            Some(writable),
            Some(false),
            Some(false),
        );
        self.space
            .define_own_property(object.identity(), &PropertyKey::from(key), &descriptor)
            .map_err(|_| Error::Property)
    }
}

impl ObjectRef {
    pub(crate) fn is_regexp(&self) -> bool {
        self.0.realm.regexes.get(self.0.id).is_some()
    }

    pub(crate) fn regex_search(&self, input: &[u16], offset: usize) -> Result<R, Error> {
        let Some(regex) = self.0.realm.regexes.get(self.0.id) else {
            return Err(unsupported(offset));
        };
        let previous = self.get(&LAST_INDEX.encode_utf16().collect::<Vec<_>>())?;
        let mut regex = regex.borrow_mut();
        regex.last_index = 0;
        let matched = regex.exec(input);
        drop(regex);
        self.put(property(LAST_INDEX), previous, false, true)?;
        match matched.map_err(|_| unsupported(offset))? {
            Some(matched) => {
                self.0.realm.record_legacy_match(input, &matched);
                Ok(Word::from_number_purified(matched.index as f64).into())
            }
            None => Ok(Word::from_i32(-1).into()),
        }
    }

    pub(crate) fn regex_match(&self, input: &[u16], offset: usize) -> Result<R, Error> {
        let Some(regex) = self.0.realm.regexes.get(self.0.id) else {
            return Err(unsupported(offset));
        };
        if !regex.borrow().global() {
            return self.regex_exec(input, offset);
        }
        let mut regex = regex.borrow_mut();
        regex.last_index = 0;
        let full_unicode = {
            let flags = regex.flags();
            flags.contains(Flags::UNICODE) || flags.contains(Flags::UNICODE_SETS)
        };
        let mut matches = Vec::new();
        let mut last_match = None;
        while let Some(matched) = regex.exec(input).map_err(|_| unsupported(offset))? {
            let empty = matched.index == matched.end;
            matches.push(input[matched.index..matched.end].to_vec());
            last_match = Some(matched);
            if matches.len() > input.len().saturating_add(1) {
                return Err(Error::StringLimit);
            }
            if empty {
                let next = advance_string_index(input, regex.last_index, full_unicode);
                regex.last_index = next;
            }
        }
        let end = regex.last_index;
        drop(regex);
        self.set_last_index(end)?;
        if let Some(matched) = &last_match {
            self.0.realm.record_legacy_match(input, matched);
        }
        if matches.is_empty() {
            return Ok(Word::NULL.into());
        }
        let count = u32::try_from(matches.len()).map_err(|_| Error::StringLimit)?;
        let R::Object(array) = self.0.realm.create(Some(count))? else {
            return Err(unsupported(offset));
        };
        for (index, units) in matches.into_iter().enumerate() {
            array.put(
                PropertyKey::from(index.to_string()),
                R::String(units.into()),
                true,
                false,
            )?;
        }
        Ok(R::Object(array))
    }

    pub(crate) fn regex_parts(&self) -> Option<(Vec<u16>, Flags)> {
        let regex = self.0.realm.regexes.get(self.0.id)?;
        let regex = regex.borrow();
        Some((regex.source().to_vec(), regex.flags()))
    }

    pub(super) fn last_index(&self, offset: usize) -> Result<usize, Error> {
        match self.get(&LAST_INDEX.encode_utf16().collect::<Vec<_>>())? {
            R::Object(_) => Err(unsupported(offset)),
            value => Ok(to_length(value.to_number())),
        }
    }

    pub(super) fn set_last_index(&self, value: usize) -> Result<(), Error> {
        self.put(
            property(LAST_INDEX),
            Word::from_number_purified(value as f64).into(),
            false,
            true,
        )
    }

    fn regex_test(&self, input: &[u16], offset: usize) -> Result<bool, Error> {
        let Some(regex) = self.0.realm.regexes.get(self.0.id) else {
            return Err(unsupported(offset));
        };
        let mut regex = regex.borrow_mut();
        let uses_last_index = regex.uses_last_index();
        if uses_last_index {
            regex.last_index = self.last_index(offset)?;
        }
        let matched = regex.exec(input).map_err(|_| unsupported(offset))?;
        let end = regex.last_index;
        drop(regex);
        if uses_last_index {
            self.set_last_index(end)?;
        }
        if let Some(matched) = &matched {
            self.0.realm.record_legacy_match(input, matched);
        }
        Ok(matched.is_some())
    }

    fn regex_exec(&self, input: &[u16], offset: usize) -> Result<R, Error> {
        let Some(regex_cell) = self.0.realm.regexes.get(self.0.id) else {
            return Err(unsupported(offset));
        };
        let mut regex = regex_cell.borrow_mut();
        let uses_last_index = regex.uses_last_index();
        if uses_last_index {
            regex.last_index = self.last_index(offset)?;
        }
        let matched = regex.exec(input).map_err(|_| unsupported(offset))?;
        let end = regex.last_index;
        drop(regex);
        if uses_last_index {
            self.set_last_index(end)?;
        }
        match matched {
            None => Ok(R::Scalar(Word::NULL)),
            Some(matched) => {
                self.0.realm.record_legacy_match(input, &matched);
                let regex = regex_cell.borrow();
                self.exec_result(&matched, input, offset, regex.named_groups())
            }
        }
    }

    fn exec_result(
        &self,
        matched: &crate::regex_exec::ExecResult,
        input: &[u16],
        offset: usize,
        named_groups: &[NamedGroup],
    ) -> Result<R, Error> {
        let count = u32::try_from(matched.captures.len()).map_err(|_| unsupported(offset))?;
        let R::Object(array) = self.0.realm.create(Some(count))? else {
            return Err(unsupported(offset));
        };

        for (index, slot) in matched.captures.iter().enumerate() {
            let value = match slot {
                Some((start, end)) => R::String(input[*start..*end].into()),
                None => R::Scalar(Word::UNDEFINED),
            };
            array.put(PropertyKey::from(index.to_string()), value, true, false)?;
        }
        array.put(
            property(INDEX),
            Word::from_number_purified(matched.index as f64).into(),
            true,
            false,
        )?;
        array.put(property(INPUT), R::String(input.into()), true, false)?;
        if let Some(indices) = &matched.indices {
            let count = u32::try_from(indices.len()).map_err(|_| unsupported(offset))?;
            let R::Object(indices_array) = self.0.realm.create(Some(count))? else {
                return Err(unsupported(offset));
            };
            for (index, slot) in indices.iter().enumerate() {
                let value = match slot {
                    Some((start, end)) => {
                        let R::Object(pair) = self.0.realm.create(Some(2))? else {
                            return Err(unsupported(offset));
                        };
                        pair.put(
                            PropertyKey::from("0"),
                            Word::from_number_purified(*start as f64).into(),
                            true,
                            false,
                        )?;
                        pair.put(
                            PropertyKey::from("1"),
                            Word::from_number_purified(*end as f64).into(),
                            true,
                            false,
                        )?;
                        R::Object(pair)
                    }
                    None => R::Scalar(Word::UNDEFINED),
                };
                indices_array.put(PropertyKey::from(index.to_string()), value, true, false)?;
            }
            if !named_groups.is_empty() {
                let groups = self.named_groups_object(matched, input, named_groups, true)?;
                indices_array.put(property(GROUPS), R::Object(groups), true, false)?;
            }
            array.put(property(INDICES), R::Object(indices_array), true, false)?;
        }
        if named_groups.is_empty() {
            array.put(property(GROUPS), Word::UNDEFINED.into(), true, false)?;
        } else {
            let groups = self.named_groups_object(matched, input, named_groups, false)?;
            array.put(property(GROUPS), R::Object(groups), true, false)?;
        }
        Ok(R::Object(array))
    }

    fn named_groups_object(
        &self,
        matched: &crate::regex_exec::ExecResult,
        input: &[u16],
        named_groups: &[NamedGroup],
        indices: bool,
    ) -> Result<ObjectRef, Error> {
        let id = self
            .0
            .realm
            .space
            .new_object(None)
            .map_err(|_| Error::Heap)?;
        let groups = self.0.realm.root(id)?;
        for group in named_groups {
            let span = group.indices.iter().find_map(|&index| {
                if indices {
                    matched.indices.as_ref()?.get(index).copied().flatten()
                } else {
                    matched.captures.get(index).copied().flatten()
                }
            });
            let value = match span {
                Some((start, end)) if indices => {
                    let R::Object(pair) = self.0.realm.create(Some(2))? else {
                        return Err(Error::Property);
                    };
                    pair.put(
                        PropertyKey::from("0"),
                        Word::from_number_purified(start as f64).into(),
                        true,
                        false,
                    )?;
                    pair.put(
                        PropertyKey::from("1"),
                        Word::from_number_purified(end as f64).into(),
                        true,
                        false,
                    )?;
                    R::Object(pair)
                }
                Some((start, end)) => R::String(input[start..end].into()),
                None => R::Scalar(Word::UNDEFINED),
            };
            groups.put(PropertyKey::from(group.name.clone()), value, true, false)?;
        }
        Ok(groups)
    }
}

impl R {
    pub(crate) fn is_regexp(&self) -> bool {
        matches!(self, R::Object(object) if object.is_regexp())
    }

    pub(crate) fn regex_test(&self, input: &[u16], offset: usize) -> Result<R, Error> {
        match self {
            R::Object(object) => Ok(Word::from_bool(object.regex_test(input, offset)?).into()),
            _ => Err(unsupported(offset)),
        }
    }

    pub(crate) fn regex_exec(&self, input: &[u16], offset: usize) -> Result<R, Error> {
        match self {
            R::Object(object) => object.regex_exec(input, offset),
            _ => Err(unsupported(offset)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn cache_is_per_realm_and_pruned_with_the_object() {
        let first = Rc::<Realm>::default();
        let second = Rc::<Realm>::default();
        let R::Object(regex) = first
            .create_regex(&"a".encode_utf16().collect::<Vec<_>>(), Flags::GLOBAL, 0)
            .unwrap()
        else {
            panic!("create returned an object")
        };
        let id = regex.identity();

        assert!(
            regex
                .regex_test(&"ba".encode_utf16().collect::<Vec<_>>(), 0)
                .unwrap()
        );
        assert!(first.regexes.get(id).is_some());
        assert!(second.regexes.get(id).is_none());

        drop(regex);
        first.space.vm().collect().unwrap();
        first.regexes.retain_live(&first.space);
        assert!(first.regexes.get(id).is_none());
    }
}
