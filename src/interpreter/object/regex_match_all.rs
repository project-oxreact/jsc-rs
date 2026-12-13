// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original Rust code is BSD-3-Clause. The lazy iterator state and prototype
// behavior adapt the pinned WebKit runtime files:
//
//   Source/JavaScriptCore/runtime/JSRegExpStringIterator.cpp
//   Source/JavaScriptCore/runtime/JSRegExpStringIterator.h
//   Source/JavaScriptCore/runtime/RegExpStringIteratorPrototype.cpp
//   Source/JavaScriptCore/runtime/StringPrototype.cpp
//   Source/JavaScriptCore/runtime/RegExpPrototype.cpp
//
// `JSRegExpStringIterator.cpp`, `JSRegExpStringIterator.h` and the iterator
// prototype use the BSD 2-Clause notice below. `StringPrototype.cpp` and
// `RegExpPrototype.cpp` are available under the GNU Lesser General Public
// License, version 2 or later; see COPYING.LIB in this repository.
//
// Copyright (C) 2024 Sosuke Suzuki <aosukeke@gmail.com>.
// Copyright (C) 2024-2026 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice, this list of conditions and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
// PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
// CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
// EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
// PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
// PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
// OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
// OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! The lazy `%RegExpStringIteratorPrototype%` state used by
//! `String.prototype.matchAll`.
//!
//! The compiled iterator owns a cloned `RegExp` and a bounded copy of the
//! input string. `next` asks `crate::regex_exec::MatchAll` for one result at a
//! time, so no matches are collected eagerly. Empty matches advance through
//! the existing Unicode-aware `advance_string_index` path.
//!
//! The iterator is an ordinary object with the realm's
//! `%RegExpStringIteratorPrototype%`; `next` is a host function and
//! `Symbol.iterator` is inherited from `%IteratorPrototype%`, so the intrinsic
//! `for-of`, spread and `Array.from` paths can recognize it without running
//! script code.

use super::*;
use crate::regex_exec;
use crate::yarr::NamedGroup;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

struct State {
    matches: regex_exec::MatchAll<'static>,
    input: Arc<[u16]>,
    named_groups: Arc<[NamedGroup]>,
}

/// Side table for iterator objects. The iterator owns no traced heap values,
/// so collection only needs to drop entries whose object is no longer live.
#[derive(Default)]
pub(super) struct Store {
    map: RefCell<HashMap<Value, State>>,
}

impl Store {
    pub(super) fn retain_live(&self, space: &crate::objects::ObjectSpace) {
        self.map
            .borrow_mut()
            .retain(|id, _| space.vm().is_live(*id).unwrap_or(true));
    }
}

fn unsupported(offset: usize) -> Error {
    Error::Unsupported {
        offset,
        opcode: "op_call",
    }
}

impl Realm {
    pub(super) fn create_regex_string_iterator(
        self: &Rc<Self>,
        regex: &regex_exec::RegExp,
        last_index: usize,
        input: &[u16],
        named_groups: &[NamedGroup],
        offset: usize,
    ) -> Result<ObjectRef, Error> {
        let mut clone = regex.clone();
        clone.last_index = last_index;
        let matches = clone
            .match_all(input.to_vec())
            .map_err(|_| unsupported(offset))?;
        let roots = self.prototypes()?;
        self.collect()?;
        let id = self
            .space
            .new_object(Some(roots.regexp_string_iterator))
            .map_err(|_| Error::Heap)?;
        let object = self.root(id)?;
        self.regex_match_all.map.borrow_mut().insert(
            object.identity(),
            State {
                matches,
                input: Arc::from(input),
                named_groups: Arc::from(named_groups),
            },
        );
        Ok(object)
    }

    pub(super) fn regexp_string_iterator_step(
        self: &Rc<Self>,
        id: Value,
        offset: usize,
    ) -> Result<Option<R>, Error> {
        let (next, input, named_groups) = {
            let mut map = self.regex_match_all.map.borrow_mut();
            let Some(state) = map.get_mut(&id) else {
                return Err(Error::Property);
            };
            (
                state.matches.next(),
                state.input.clone(),
                state.named_groups.clone(),
            )
        };
        match next {
            None => Ok(None),
            Some(Ok(matched)) => self
                .regex_exec_result(&matched, input.as_ref(), offset, named_groups.as_ref())
                .map(Some),
            Some(Err(_)) => Err(unsupported(offset)),
        }
    }
}

impl ObjectRef {
    pub(crate) fn is_regexp_string_iterator(&self) -> bool {
        self.0
            .realm
            .regex_match_all
            .map
            .borrow()
            .contains_key(&self.0.id)
    }

    pub(super) fn regexp_string_iterator_step_at(&self, offset: usize) -> Result<Option<R>, Error> {
        self.0.realm.regexp_string_iterator_step(self.0.id, offset)
    }
}
