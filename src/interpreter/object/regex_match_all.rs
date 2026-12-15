// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause AND LGPL-2.0-or-later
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

// JSRegExpStringIterator.cpp, JSRegExpStringIterator.h
/*
 * Copyright (C) 2024 Sosuke Suzuki <aosukeke@gmail.com>.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL APPLE INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */

// RegExpStringIteratorPrototype.cpp
/*
 * Copyright (C) 2019 Alexey Shvayka <shvaikalesh@gmail.com>.
 * Copyright (C) 2019 Apple Inc. All rights reserved.
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
 * AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
 * THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
 * BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
 * CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
 * SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
 * INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
 * CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
 * ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
 * THE POSSIBILITY OF SUCH DAMAGE.
 */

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

//! Lazy RegExp string iterators. Only the iterator traces its matcher:
//! keeping a rooted ObjectRef here would leak a cycle through custom exec.
//! No side-table borrow spans an allocation, a getter or a call to script.

use super::*;
use crate::regex_exec::advance_string_index;
use std::cell::Cell;

struct State {
    matcher: Value,
    input: Arc<[u16]>,
    global: bool,
    unicode: bool,
    done: Cell<bool>,
}

#[derive(Default)]
pub(super) struct Store {
    map: RefCell<HashMap<Value, Rc<State>>>,
}

impl Store {
    pub(super) fn retain_live(&self, space: &crate::objects::ObjectSpace) {
        self.map
            .borrow_mut()
            .retain(|id, _| space.vm().is_live(*id).unwrap_or(true));
    }
}

impl Realm {
    pub(super) fn create_regex_string_iterator(
        self: &Rc<Self>,
        matcher: &ObjectRef,
        input: Arc<[u16]>,
        global: bool,
        unicode: bool,
    ) -> Result<R, Error> {
        let roots = self.prototypes()?;
        self.collect()?;
        let id = self
            .space
            .new_object(Some(roots.regexp_string_iterator))
            .map_err(|_| Error::Heap)?;
        let matcher = matcher.identity();
        self.space
            .set_edge_source(id, Rc::new(move |visit| visit(matcher)))
            .map_err(|_| Error::Heap)?;
        self.regex_match_all.map.borrow_mut().insert(
            id,
            Rc::new(State {
                matcher,
                input,
                global,
                unicode,
                done: Cell::new(false),
            }),
        );
        self.load(id)
    }
}

impl State {
    // None requests the VM path. A null result means exhaustion. Recheck
    // exec and lastIndex at every step, even on an initially private clone:
    // a prototype hook may replace exec or expose that clone to script.
    fn try_native(&self, realm: &Rc<Realm>, offset: usize) -> Result<Option<R>, Error> {
        if self.done.get() {
            return Ok(Some(Word::NULL.into()));
        }
        let rx = realm.root(self.matcher)?;
        if !realm.native_regex_exec(&rx)? {
            return Ok(None);
        }
        let index = rx.own_data_property(&"lastIndex".into())?;
        let Some(number) = index.value.as_scalar().and_then(Word::as_number) else {
            return Ok(None);
        };
        let subject = Subject::Flat(self.input.clone());
        let Some(matched) = rx.regex_exec_match(&subject, regex::to_length(number), offset)? else {
            self.done.set(true);
            return Ok(Some(Word::NULL.into()));
        };
        let result = rx.materialize_match(&matched, &subject, offset)?;
        if !self.global {
            self.done.set(true);
        } else if matched.index == matched.end {
            let index = rx.last_index(offset)?;
            rx.set_last_index(advance_string_index(&self.input, index, self.unicode))?;
        }
        Ok(Some(result))
    }
}

impl ObjectRef {
    fn regex_iterator_state(&self) -> Option<Rc<State>> {
        self.0
            .realm
            .regex_match_all
            .map
            .borrow()
            .get(&self.0.id)
            .cloned()
    }

    pub(crate) fn is_regexp_string_iterator(&self) -> bool {
        self.regex_iterator_state().is_some()
    }

    pub(super) fn regexp_string_iterator_step_at(&self, offset: usize) -> Result<Option<R>, Error> {
        let state = self.regex_iterator_state().ok_or(Error::Property)?;
        let item = state
            .try_native(&self.0.realm, offset)?
            .ok_or(Error::Unsupported {
                offset,
                opcode: "script RegExp iterator step",
            })?;
        Ok((!item.as_scalar().is_some_and(Word::is_null)).then_some(item))
    }
}

impl Runtime<'_> {
    pub(super) fn regex_iterator_result(&self, item: R) -> Result<R, Error> {
        if item.as_scalar().is_some_and(Word::is_null) {
            self.realm().iterator_result(Word::UNDEFINED.into(), true)
        } else {
            self.realm().iterator_result(item, false)
        }
    }

    pub(super) fn regex_iterator_op(
        &self,
        step: RegexStep,
        iterator: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        use RegexStep::*;
        let R::Object(it) = iterator else {
            return Err(self.throw_type_error(
                "%RegExpStringIteratorPrototype%.next requires |this| to be an Object",
                site,
            ));
        };
        let Some(state) = it.regex_iterator_state() else {
            return Err(self.throw_type_error(
                "%RegExpStringIteratorPrototype%.next requires |this| to be a RegExp String Iterator instance",
                site,
            ));
        };
        match step {
            IteratorStart => match state.try_native(self.realm(), site.offset)? {
                Some(result) => self.regex_iterator_result(result),
                None => Ok(Word::UNDEFINED.into()),
            },
            IteratorMatcher => self.realm().load(state.matcher),
            IteratorInput => Ok(R::String(state.input.clone())),
            IteratorGlobal => Ok(Word::from_bool(state.global).into()),
            IteratorUnicode => Ok(Word::from_bool(state.unicode).into()),
            IteratorDone => {
                state.done.set(true);
                Ok(Word::UNDEFINED.into())
            }
            _ => Err(Error::Heap),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::CollectionScope;

    #[test]
    fn iterator_traces_its_matcher_without_rooting_a_cycle() {
        let realm = Rc::<Realm>::default();
        let runtime = Runtime::new(&realm);
        let matcher = realm.create(None).unwrap();
        let matcher_id = matcher.object().unwrap().identity();
        let iterator = realm
            .create_regex_string_iterator(
                matcher.object().unwrap(),
                Arc::from([97u16]),
                true,
                false,
            )
            .unwrap();
        let iterator_id = iterator.object().unwrap().identity();
        matcher
            .object()
            .unwrap()
            .put("back".into(), iterator.clone(), true, true)
            .unwrap();
        drop(matcher);
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        assert!(realm.space.vm().is_live(matcher_id).unwrap());
        assert!(iterator.object().unwrap().is_regexp_string_iterator());
        drop(iterator);
        runtime.collect_garbage(CollectionScope::Full).unwrap();
        assert!(!realm.space.vm().is_live(matcher_id).unwrap());
        assert!(!realm.space.vm().is_live(iterator_id).unwrap());
        assert!(
            !realm
                .regex_match_all
                .map
                .borrow()
                .contains_key(&iterator_id)
        );
    }
}
