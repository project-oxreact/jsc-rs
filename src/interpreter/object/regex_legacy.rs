// SPDX-License-Identifier: BSD-3-Clause
//! Per-realm legacy `RegExp` match state used by the static accessors.
//!
//! The observable state follows WebKit `runtime/RegExpConstructor.cpp` at the
//! pinned revision. See the notices in `regex.rs` and COPYING.LIB.
//!
//! The state is updated only after a completed successful match. The value
//! strings are shared with the regex input and capture slices; a new state
//! replaces the old one rather than accumulating history.

use super::*;
use crate::regex_exec::ExecResult;
use std::sync::Arc;

fn empty() -> Arc<[u16]> {
    Arc::from([])
}

/// The last successful match's legacy static state for one realm.
pub(super) struct LegacyRegExpState {
    input: Arc<[u16]>,
    left_context: Arc<[u16]>,
    right_context: Arc<[u16]>,
    last_match: Arc<[u16]>,
    last_paren: Arc<[u16]>,
    captures: [Arc<[u16]>; 9],
}

impl Default for LegacyRegExpState {
    fn default() -> Self {
        Self {
            input: empty(),
            left_context: empty(),
            right_context: empty(),
            last_match: empty(),
            last_paren: empty(),
            captures: std::array::from_fn(|_| empty()),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum LegacyField {
    Input,
    LeftContext,
    RightContext,
    LastMatch,
    LastParen,
    Capture(usize),
}

impl Realm {
    pub(super) fn record_legacy_match(&self, input: &[u16], matched: &ExecResult) {
        let mut state = self.legacy_regexp.borrow_mut();
        state.input = Arc::from(input);
        state.left_context = Arc::from(&input[..matched.index]);
        state.right_context = Arc::from(&input[matched.end..]);
        state.last_match = Arc::from(&input[matched.index..matched.end]);
        state.last_paren = if matched.captures.len() > 1 {
            matched
                .captures
                .last()
                .and_then(|slot| *slot)
                .map(|(start, end)| Arc::from(&input[start..end]))
                .unwrap_or_else(empty)
        } else {
            empty()
        };
        for index in 0..9 {
            state.captures[index] = matched
                .capture_text(input, index + 1)
                .map(Arc::from)
                .unwrap_or_else(empty);
        }
    }

    pub(super) fn legacy_field(&self, field: LegacyField) -> Arc<[u16]> {
        let state = self.legacy_regexp.borrow();
        match field {
            LegacyField::Input => state.input.clone(),
            LegacyField::LeftContext => state.left_context.clone(),
            LegacyField::RightContext => state.right_context.clone(),
            LegacyField::LastMatch => state.last_match.clone(),
            LegacyField::LastParen => state.last_paren.clone(),
            LegacyField::Capture(index) => state.captures.get(index).cloned().unwrap_or_else(empty),
        }
    }

    pub(super) fn set_legacy_input(&self, units: Vec<u16>) {
        self.legacy_regexp.borrow_mut().input = Arc::from(units);
    }

    pub(super) fn legacy_string(&self, units: Arc<[u16]>) -> Result<Value, ObjError> {
        let id = self.space.new_object(None)?;
        self.strings
            .borrow_mut()
            .insert(id, StoredString::Flat(units));
        Ok(id)
    }
}
