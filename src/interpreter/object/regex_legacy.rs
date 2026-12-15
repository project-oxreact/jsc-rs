// SPDX-License-Identifier: BSD-3-Clause
//! Per-realm legacy `RegExp` match state used by the static accessors.
//!
//! The observable state follows WebKit `runtime/RegExpConstructor.cpp` at the
//! pinned revision. See the notices in `regex.rs` and COPYING.LIB.
//!
//! The state is updated only after a completed successful match. It owns one
//! UTF-16 input buffer and keeps code-unit ranges for the whole match, its
//! left/right context, the last declared capture and the first nine capture
//! groups. Strings are materialized only when a static accessor is read.
//! `RegExp.input` keeps a separate optional override, because assigning it
//! changes the input value without disturbing the previous match ranges.

use super::*;
use crate::regex_exec::ExecResult;

/// A code-unit range in the owned match input.
type Span = (usize, usize);

#[derive(Clone, Copy)]
pub(super) enum LegacyField {
    Input,
    LeftContext,
    RightContext,
    LastMatch,
    LastParen,
    Capture(usize),
}

/// The last successful match's legacy static state for one realm.
#[derive(Default)]
pub(super) struct LegacyRegExpState {
    input: Subject,
    /// The value assigned through `RegExp.input` / `$_`, independent of the
    /// previous match's ranges until the next successful match replaces it.
    input_override: Option<Vec<u16>>,
    last_match: Option<Span>,
    last_paren: Option<Span>,
    captures: [Option<Span>; 9],
    multiline: bool,
}

impl Realm {
    pub(super) fn record_legacy_match(&self, input: &[u16], matched: &ExecResult) {
        self.record_shared_legacy_match(Arc::<[u16]>::from(input), matched)
    }

    pub(super) fn record_shared_legacy_match(
        &self,
        input: impl Into<Subject>,
        matched: &ExecResult,
    ) {
        let mut state = self.legacy_regexp.borrow_mut();
        state.input = input.into();
        state.input_override = None;
        state.last_match = Some((matched.index, matched.end));
        state.last_paren = if matched.captures.len() > 1 {
            matched.captures.last().copied().flatten()
        } else {
            None
        };
        for index in 0..9 {
            state.captures[index] = matched.capture(index + 1);
        }
    }

    pub(super) fn set_legacy_input(&self, units: Vec<u16>) {
        self.legacy_regexp.borrow_mut().input_override = Some(units);
    }

    pub(super) fn legacy_multiline(&self) -> bool {
        self.legacy_regexp.borrow().multiline
    }

    pub(super) fn set_legacy_multiline(&self, flag: bool) {
        self.legacy_regexp.borrow_mut().multiline = flag;
    }

    /// Materializes one legacy static string from the stored input and ranges.
    pub(super) fn legacy_value(&self, field: LegacyField) -> Result<Value, ObjError> {
        let state = self.legacy_regexp.borrow();
        let input = &state.input;
        let span = match field {
            LegacyField::Input => state.input_override.is_none().then_some((0, input.len())),
            LegacyField::LeftContext => state.last_match.map(|(start, _)| (0, start)),
            LegacyField::RightContext => state.last_match.map(|(_, end)| (end, input.len())),
            LegacyField::LastMatch => state.last_match,
            LegacyField::LastParen => state.last_paren,
            LegacyField::Capture(index) => state.captures.get(index).copied().flatten(),
        };
        let stored = match (field, &state.input_override, span) {
            (LegacyField::Input, Some(units), _) => StoredString::Flat(Arc::from(&units[..])),
            (_, _, Some((start, end))) => input
                .stored(start, end)
                // A recorded span lies within its own input.
                .map_err(|_| ObjError::NotAnObject)?,
            _ => StoredString::Flat(Arc::default()),
        };
        let id = self.space.new_object(None)?;
        self.strings.borrow_mut().insert(id, stored);
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regex_exec::RegExp;

    fn legacy_realm() -> Rc<Realm> {
        Rc::new(Realm::default())
    }

    fn string(value: Value, realm: &Rc<Realm>) -> String {
        let R::String(units) = realm.load(value).unwrap() else {
            panic!("legacy getter returns a string")
        };
        String::from_utf16(&units).unwrap()
    }

    fn value(realm: &Rc<Realm>, field: LegacyField) -> String {
        string(realm.legacy_value(field).unwrap(), realm)
    }

    #[test]
    fn state_keeps_one_input_and_materializes_ranges_on_read() {
        let realm = legacy_realm();
        let mut regex = RegExp::new("(a)(b)?", "").unwrap();
        let matched = regex.exec_utf16(&"xaby".encode_utf16().collect::<Vec<_>>());
        let matched = matched.unwrap().unwrap();
        realm.record_legacy_match(&"xaby".encode_utf16().collect::<Vec<_>>(), &matched);
        assert_eq!(value(&realm, LegacyField::Input), "xaby");
        assert_eq!(value(&realm, LegacyField::LeftContext), "x");
        assert_eq!(value(&realm, LegacyField::RightContext), "y");
        assert_eq!(value(&realm, LegacyField::LastMatch), "ab");
        assert_eq!(value(&realm, LegacyField::LastParen), "b");
        assert_eq!(value(&realm, LegacyField::Capture(0)), "a");
        assert_eq!(value(&realm, LegacyField::Capture(1)), "b");
        assert_eq!(value(&realm, LegacyField::Capture(2)), "");
        {
            let state = realm.legacy_regexp.borrow();
            assert_eq!(state.input.len(), 4);
            assert!(state.input_override.is_none());
            for span in state
                .last_match
                .into_iter()
                .chain(state.last_paren)
                .chain(state.captures.into_iter().flatten())
            {
                assert!(span.0 <= span.1 && span.1 <= state.input.len());
            }
        }

        // The setter changes only the exposed input, not the match ranges.
        realm.set_legacy_input("NEW".encode_utf16().collect());
        assert_eq!(value(&realm, LegacyField::Input), "NEW");
        assert_eq!(
            realm.legacy_regexp.borrow().input_override.as_deref(),
            Some(&[78, 69, 87][..])
        );
        assert_eq!(value(&realm, LegacyField::LeftContext), "x");
        assert_eq!(value(&realm, LegacyField::LastMatch), "ab");
        assert_eq!(value(&realm, LegacyField::Capture(0)), "a");

        // A new match replaces the single owned input and clears the override.
        let input = "qabz".encode_utf16().collect::<Vec<_>>();
        let matched = regex.exec_utf16(&input).unwrap().unwrap();
        realm.record_legacy_match(&input, &matched);
        assert_eq!(value(&realm, LegacyField::Input), "qabz");
        assert_eq!(value(&realm, LegacyField::LeftContext), "q");
        assert_eq!(value(&realm, LegacyField::RightContext), "z");
        assert_eq!(value(&realm, LegacyField::LastMatch), "ab");
        assert_eq!(value(&realm, LegacyField::LastParen), "b");
        assert_eq!(value(&realm, LegacyField::Capture(0)), "a");
        assert_eq!(value(&realm, LegacyField::Capture(1)), "b");
        assert!(realm.legacy_regexp.borrow().input_override.is_none());
    }

    #[test]
    fn unicode_ranges_are_code_units_not_scalar_values() {
        let realm = legacy_realm();
        let input: Vec<u16> = "a😀b".encode_utf16().collect();
        let mut regex = RegExp::new("(😀)", "u").unwrap();
        let matched = regex.exec_utf16(&input).unwrap().unwrap();
        realm.record_legacy_match(&input, &matched);
        assert_eq!(value(&realm, LegacyField::LastMatch), "😀");
        assert_eq!(value(&realm, LegacyField::LeftContext), "a");
        assert_eq!(value(&realm, LegacyField::RightContext), "b");
        assert_eq!(value(&realm, LegacyField::Capture(0)), "😀");
        assert_eq!(value(&realm, LegacyField::LastParen), "😀");
    }
}
