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
use crate::regex_exec::RegExp;
use crate::regexp::{Flags, flags_string};
use crate::yarr::{CompileError, NamedGroup};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const LAST_INDEX: &str = "lastIndex";
const INDEX: &str = "index";
const INPUT: &str = "input";
const INDICES: &str = "indices";
const GROUPS: &str = "groups";

// Escape only the source exposed to script. Matching and cloning must
// continue to use the original pattern. Already escaped slashes and slashes
// inside character classes cannot terminate the literal.
fn literal_source(pattern: &[u16]) -> Arc<[u16]> {
    if pattern.is_empty() {
        return "(?:)".encode_utf16().collect();
    }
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
    /// The creating realm's `RegExp.prototype`, and whether the object has
    /// the legacy features that subclass construction turns off.
    origins: RefCell<HashMap<Value, (Value, bool)>>,
}

impl RegexStore {
    pub(super) fn retain_live(&self, space: &crate::objects::ObjectSpace) {
        self.map
            .borrow_mut()
            .retain(|id, _| space.vm().is_live(*id).unwrap_or(true));
        self.origins
            .borrow_mut()
            .retain(|id, _| space.vm().is_live(*id).unwrap_or(true));
    }

    pub(super) fn set_origin(&self, id: Value, home: Value, legacy: bool) {
        self.origins.borrow_mut().insert(id, (home, legacy));
    }

    fn origin(&self, id: Value) -> Option<(Value, bool)> {
        self.origins.borrow().get(&id).copied()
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

/// Convert matcher exhaustion into the interpreter's bounded failures.
///
/// A regex step budget is execution work, so exhausting it becomes
/// [`Error::BudgetExceeded`]. Exhausting the matcher's explicit recursion
/// depth maps to the interpreter stack limit instead of an unsupported opcode.
fn match_error(error: crate::yarr::MatchError, offset: usize) -> Error {
    match error {
        crate::yarr::MatchError::StepLimit => Error::BudgetExceeded(offset),
        crate::yarr::MatchError::StackLimit => Error::StackOverflow,
    }
}

pub(super) fn to_length(value: f64) -> usize {
    if value.is_nan() || value <= 0.0 {
        0
    } else {
        value.trunc().min(9_007_199_254_740_991.0) as usize
    }
}

fn property(key: &str) -> PropertyKey {
    PropertyKey::from(key)
}

/// The `RegExp.prototype` flag accessors in canonical flag order. The third
/// field is the native error message for a non-RegExp receiver.
pub(super) const REGEXP_FLAG_ACCESSORS: [(&str, Flags, &str); 8] = [
    (
        "hasIndices",
        Flags::HAS_INDICES,
        "The RegExp.prototype.hasIndices getter can only be called on a RegExp object",
    ),
    (
        "global",
        Flags::GLOBAL,
        "The RegExp.prototype.global getter can only be called on a RegExp object",
    ),
    (
        "ignoreCase",
        Flags::IGNORE_CASE,
        "The RegExp.prototype.ignoreCase getter can only be called on a RegExp object",
    ),
    (
        "multiline",
        Flags::MULTILINE,
        "The RegExp.prototype.multiline getter can only be called on a RegExp object",
    ),
    (
        "dotAll",
        Flags::DOT_ALL,
        "The RegExp.prototype.dotAll getter can only be called on a RegExp object",
    ),
    (
        "unicode",
        Flags::UNICODE,
        "The RegExp.prototype.unicode getter can only be called on a RegExp object",
    ),
    (
        "unicodeSets",
        Flags::UNICODE_SETS,
        "The RegExp.prototype.unicodeSets getter can only be called on a RegExp object",
    ),
    (
        "sticky",
        Flags::STICKY,
        "The RegExp.prototype.sticky getter can only be called on a RegExp object",
    ),
];

impl Realm {
    /// The `RegExp.prototype.<flag>` getter for a real regex or the prototype
    /// itself. Other receivers are a TypeError, as in `RegExpPrototype.cpp`.
    pub(super) fn regexp_proto_flag_getter(
        self: &Rc<Self>,
        this: Value,
        flag: Flags,
        message: &'static str,
    ) -> Result<Value, ObjError> {
        let value = self.load(this).map_err(|_| ObjError::NotAnObject)?;
        self.regexp_proto_flag_value(&value, flag, message)
    }

    pub(super) fn regexp_proto_flag_value(
        self: &Rc<Self>,
        value: &R,
        flag: Flags,
        message: &'static str,
    ) -> Result<Value, ObjError> {
        if let R::Object(object) = value
            && object.is_regexp()
        {
            let (_, flags) = object.regex_parts().ok_or(ObjError::NotAnObject)?;
            return Ok(if flags.contains(flag) {
                Value::TRUE
            } else {
                Value::FALSE
            });
        }
        if matches!(value, R::Object(object)
            if object.identity()
                == self.prototypes().map_err(|_| ObjError::NotAnObject)?.regexp)
        {
            return Ok(Value::UNDEFINED);
        }
        Err(ObjError::TypeError(message))
    }

    /// The `RegExp.prototype.source` getter. The prototype itself reports the
    /// empty pattern, while every other non-RegExp receiver is a TypeError.
    pub(super) fn regexp_proto_source_getter(
        self: &Rc<Self>,
        this: Value,
    ) -> Result<Value, ObjError> {
        let value = self.load(this).map_err(|_| ObjError::NotAnObject)?;
        self.regexp_proto_source_value(&value)
    }

    pub(super) fn regexp_proto_source_value(self: &Rc<Self>, value: &R) -> Result<Value, ObjError> {
        let text = if let R::Object(object) = value
            && object.is_regexp()
        {
            let (source, _) = object.regex_parts().ok_or(ObjError::NotAnObject)?;
            R::String(literal_source(&source))
        } else if matches!(value, R::Object(object)
            if object.identity()
                == self.prototypes().map_err(|_| ObjError::NotAnObject)?.regexp)
        {
            R::text("(?:)")
        } else {
            return Err(ObjError::TypeError(
                "The RegExp.prototype.source getter can only be called on a RegExp object",
            ));
        };
        self.store(text).map_err(|_| ObjError::NotAnObject)
    }

    /// The `RegExp.prototype.flags` getter. It accepts any object and reads the
    /// individual flag properties in canonical order, so overridden getters and
    /// plain objects are observed like the generic algorithm in the native
    /// implementation.
    pub(super) fn regexp_proto_flags_getter(
        self: &Rc<Self>,
        this: Value,
    ) -> Result<Value, ObjError> {
        let value = self.load(this).map_err(|_| ObjError::NotAnObject)?;
        self.regexp_proto_flags_value(&value)
    }

    pub(super) fn regexp_proto_flags_value(self: &Rc<Self>, value: &R) -> Result<Value, ObjError> {
        let R::Object(object) = value else {
            return Err(ObjError::TypeError(
                "The RegExp.prototype.flags getter can only be called on an object",
            ));
        };
        let mut flags = Flags::EMPTY;
        for (name, flag, _) in REGEXP_FLAG_ACCESSORS {
            let key = PropertyKey::from(name);
            let value = self.space.get(object.identity(), &key, object.identity())?;
            let value = self.load(value).map_err(|_| ObjError::NotAnObject)?;
            if value.truthy() {
                flags = flags.union(flag);
            }
        }
        let text = flags_string(flags);
        self.store(R::text(text.as_str()))
            .map_err(|_| ObjError::NotAnObject)
    }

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
            CompileError::InvalidClassSetCharacter
            | CompileError::InvalidClassSetOperation
            | CompileError::ClassStringDisjunctionUnmatched
            | CompileError::NegatedClassSetMayContainStrings => {
                format!("Invalid regular expression: {error}")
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
        self.create_compiled_regex(regex)
    }

    pub(super) fn create_compiled_regex(self: &Rc<Self>, regex: RegExp) -> Result<R, Error> {
        let roots = self.prototypes()?;
        self.collect()?;
        let id = self
            .space
            .new_object(Some(roots.regexp))
            .map_err(|_| Error::Heap)?;
        let object = self.root(id)?;
        self.set_regex_property(&object, LAST_INDEX, Word::from_i32(0).into(), true)?;
        self.regexes.insert(object.identity(), regex);
        self.regexes
            .set_origin(object.identity(), roots.regexp, true);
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

    /// Whether `RegExp.prototype` appears on this object's prototype chain.
    /// It is the home of the virtual `test` method for non-branded receivers.
    pub(crate) fn inherits_regexp_prototype(&self) -> Result<bool, Error> {
        let realm = &self.0.realm;
        let regexp = realm.prototypes()?.regexp;
        let mut current = Some(self.0.id);
        while let Some(id) = current {
            if id == regexp {
                return Ok(true);
            }
            current = realm.space.get_prototype_of(id).map_err(|_| Error::Heap)?;
        }
        Ok(false)
    }

    /// Whether reading `flags` would invoke the realm's primordial
    /// `RegExp.prototype.flags` accessor. Proxy receivers are excluded because
    /// probing their descriptors would run traps.
    pub(crate) fn has_primordial_flags_getter(&self) -> Result<bool, Error> {
        let realm = &self.0.realm;
        if self.is_proxy() {
            return Ok(false);
        }
        let regexp = realm.prototypes()?.regexp;
        let getter = realm.prototypes()?.regexp_flags_getter;
        let key = PropertyKey::from("flags");
        let mut current = Some(self.0.id);
        while let Some(id) = current {
            match realm.space.proxy_slots(id) {
                Ok(Some(_)) => return Ok(false),
                Ok(None) => {}
                Err(_) => return Ok(false),
            }
            let own = match realm.space.get_own_property(id, &key) {
                Ok(own) => own,
                Err(_) => return Ok(false),
            };
            if id == regexp {
                return Ok(matches!(
                    own,
                    Some(Property::Accessor { get, .. }) if get == getter
                ));
            }
            if own.is_some() {
                return Ok(false);
            }
            current = match realm.space.get_prototype_of(id) {
                Ok(step) => step,
                Err(_) => return Ok(false),
            };
        }
        Ok(false)
    }

    /// Whether this object is the realm's primordial `flags` getter.
    pub(crate) fn is_primordial_flags_getter(&self) -> Result<bool, Error> {
        Ok(self.identity() == self.0.realm.prototypes()?.regexp_flags_getter)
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

    pub(crate) fn is_own_from_char_code(&self) -> bool {
        self.host_constructor() == Some(HostConstructor::Builtin(BuiltinFrame::FromCharCode))
            && self.0.realm.intrinsic_global(self) == Some(self.0.realm.current_global())
    }

    /// Whether calling `exec` on this object could only be observed through its
    /// boolean result, so `test` can match without building the result array.
    pub(crate) fn exec_is_unobservable(&self, exec: &ObjectRef) -> Result<bool, Error> {
        Ok(self.is_regexp()
            && exec.host_constructor()
                == Some(HostConstructor::Builtin(BuiltinFrame::RegExpExec))
            && self.0.realm.intrinsic_global(exec) == Some(self.0.realm.current_global())
            // An object here converts through script.
            && !matches!(
                self.get(&LAST_INDEX.encode_utf16().collect::<Vec<_>>())?,
                R::Object(_)
            ))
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
        let matched = regex
            .exec(input)
            .map_err(|error| match_error(error, offset))?;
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
        let index = self.last_index(offset)?;
        self.regex_exec_at(&input.into(), index, offset)
    }

    pub(super) fn regex_exec_at(
        &self,
        input: &Arc<[u16]>,
        index: usize,
        offset: usize,
    ) -> Result<R, Error> {
        let Some(matched) = self.regex_exec_match(input, index, offset)? else {
            return Ok(R::Scalar(Word::NULL));
        };
        self.materialize_match(&matched, input, offset)
    }

    pub(super) fn materialize_match(
        &self,
        matched: &crate::regex_exec::ExecResult,
        input: &Arc<[u16]>,
        offset: usize,
    ) -> Result<R, Error> {
        let regex_cell = self
            .0
            .realm
            .regexes
            .get(self.0.id)
            .ok_or_else(|| unsupported(offset))?;
        self.0
            .realm
            .regex_exec_result(matched, input, offset, regex_cell.borrow().named_groups())
    }

    pub(super) fn regex_exec_match(
        &self,
        input: &Arc<[u16]>,
        index: usize,
        offset: usize,
    ) -> Result<Option<crate::regex_exec::ExecResult>, Error> {
        let Some(regex_cell) = self.0.realm.regexes.get(self.0.id) else {
            return Err(unsupported(offset));
        };
        let mut regex = regex_cell.borrow_mut();
        let uses_last_index = regex.uses_last_index();
        if uses_last_index {
            regex.last_index = index;
        }
        let matched = regex
            .exec_utf16(input)
            .map_err(|error| match_error(error, offset))?;
        let end = regex.last_index;
        drop(regex);
        if uses_last_index {
            self.set_last_index(end)?;
        }
        if let Some(result) = &matched {
            self.0
                .realm
                .record_shared_legacy_match(input.clone(), result);
        }
        Ok(matched)
    }

    /// Why `compile` rejects this receiver, in native order: it must be a
    /// RegExp of the running realm with its legacy features.
    pub(crate) fn regex_compile_refusal(&self) -> Result<Option<&'static str>, Error> {
        let realm = &self.0.realm;
        let Some((home, legacy)) = realm.regexes.origin(self.0.id) else {
            return Ok(Some("Type error"));
        };
        Ok(if home != realm.prototypes()?.regexp {
            Some(
                "RegExp.prototype.compile function's Realm must be the same to |this| RegExp object",
            )
        } else if !legacy {
            Some("|this| RegExp object's legacy features are not enabled")
        } else {
            None
        })
    }

    /// Replace this RegExp's matcher with the compiled pattern of `pattern`.
    /// A failed compile leaves the old matcher and `lastIndex` untouched.
    pub(crate) fn regex_compile_from(
        &self,
        pattern: &ObjectRef,
        offset: usize,
    ) -> Result<R, Error> {
        let Some(regex) = self.0.realm.regexes.get(pattern.0.id) else {
            return Err(unsupported(offset));
        };
        let regex = regex.borrow().clone();
        self.0.realm.regexes.insert(self.0.id, regex);
        self.set_last_index(0)?;
        Ok(R::Object(self.clone()))
    }

    /// Replace this RegExp's matcher with one compiled from `source` and
    /// `flags`. The old matcher and `lastIndex` survive a syntax error.
    pub(crate) fn regex_compile_new(
        &self,
        source: &[u16],
        flags: &[u16],
        offset: usize,
    ) -> Result<R, Error> {
        let mut source = source.to_vec();
        if source.is_empty() {
            source = "(?:)".encode_utf16().collect();
        }
        let regex = RegExp::new_utf16(&source, flags)
            .map_err(|error| self.0.realm.syntax_error(error, offset))?;
        self.0.realm.regexes.insert(self.0.id, regex);
        self.set_last_index(0)?;
        Ok(R::Object(self.clone()))
    }
}

impl Realm {
    pub(super) fn regex_exec_result(
        self: &Rc<Self>,
        matched: &crate::regex_exec::ExecResult,
        input: &Arc<[u16]>,
        offset: usize,
        named_groups: &[NamedGroup],
    ) -> Result<R, Error> {
        let count = u32::try_from(matched.captures.len()).map_err(|_| unsupported(offset))?;
        let R::Object(array) = self.create(Some(count))? else {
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
        array.put(property(INPUT), R::String(input.clone()), true, false)?;
        if let Some(indices) = &matched.indices {
            let count = u32::try_from(indices.len()).map_err(|_| unsupported(offset))?;
            let R::Object(indices_array) = self.create(Some(count))? else {
                return Err(unsupported(offset));
            };
            for (index, slot) in indices.iter().enumerate() {
                let value = match slot {
                    Some((start, end)) => {
                        let R::Object(pair) = self.create(Some(2))? else {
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
                let groups = self.regex_named_groups_object(matched, input, named_groups, true)?;
                indices_array.put(property(GROUPS), R::Object(groups), true, false)?;
            }
            array.put(property(INDICES), R::Object(indices_array), true, false)?;
        }
        if named_groups.is_empty() {
            array.put(property(GROUPS), Word::UNDEFINED.into(), true, false)?;
        } else {
            let groups = self.regex_named_groups_object(matched, input, named_groups, false)?;
            array.put(property(GROUPS), R::Object(groups), true, false)?;
        }
        Ok(R::Object(array))
    }

    pub(super) fn regex_named_groups_object(
        self: &Rc<Self>,
        matched: &crate::regex_exec::ExecResult,
        input: &[u16],
        named_groups: &[NamedGroup],
        indices: bool,
    ) -> Result<ObjectRef, Error> {
        let id = self.space.new_object(None).map_err(|_| Error::Heap)?;
        let groups = self.root(id)?;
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
                    let R::Object(pair) = self.create(Some(2))? else {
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
    fn exhausted_match_limits_surface_as_budget_errors() {
        let realm = Rc::<Realm>::default();
        let pattern = "a*".encode_utf16().collect::<Vec<_>>();
        let R::Object(regex) = realm.create_regex(&pattern, Flags::EMPTY, 0).unwrap() else {
            panic!("create returned an object")
        };
        let id = regex.identity();
        {
            let cell = realm.regexes.get(id).expect("cached regex");
            let mut stored = cell.borrow_mut();
            stored.set_limits(crate::yarr::Limits {
                max_steps: 2,
                max_stack_depth: 64,
            });
        }
        let input = "a".repeat(64).encode_utf16().collect::<Vec<_>>();
        assert!(matches!(
            regex.regex_test(&input, 0),
            Err(Error::BudgetExceeded(_))
        ));

        let nested = format!("{}a{}", "(?=".repeat(8), ")".repeat(8));
        let R::Object(regex) = realm
            .create_regex(&nested.encode_utf16().collect::<Vec<_>>(), Flags::EMPTY, 0)
            .unwrap()
        else {
            panic!("create returned an object")
        };
        let id = regex.identity();
        {
            let cell = realm.regexes.get(id).expect("cached regex");
            let mut stored = cell.borrow_mut();
            stored.set_limits(crate::yarr::Limits {
                max_steps: 10_000,
                max_stack_depth: 2,
            });
        }
        assert!(matches!(
            regex.regex_test(&"a".encode_utf16().collect::<Vec<_>>(), 0),
            Err(Error::StackOverflow)
        ));
    }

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
