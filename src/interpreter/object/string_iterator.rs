// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. String iterator prototype behavior
// and diagnostics adapted from WebKit Source/JavaScriptCore/runtime/
// StringIteratorPrototype.cpp under these terms.
/*
 * Copyright (C) 2013-2019 Apple, Inc. All rights reserved.
 * Copyright (C) 2015 Yusuke Suzuki <utatane.tea@gmail.com>.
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

use super::{Error, ObjectRef, R};

// A live iterator holds immutable UTF-16 storage, never a rooted object.
// Removing its weak table entry on collection releases the backing string.
pub(super) struct StringCursor {
    text: Option<super::StoredString>,
    index: u32,
}

impl super::Runtime<'_> {
    pub(super) fn string_next(&self, receiver: &R, site: super::Site<'_>) -> Result<R, Error> {
        if let R::Object(iterator) = receiver
            && iterator.is_string_iterator()
        {
            return self.iterator_result(iterator);
        }
        Err(self.throw_type_error(
            "%StringIteratorPrototype%.next requires that |this| be a String Iterator instance",
            site,
        ))
    }
}

impl ObjectRef {
    pub(crate) fn is_string_iterator(&self) -> bool {
        self.0
            .realm
            .string_cursors
            .borrow()
            .contains_key(&self.identity())
    }

    pub(super) fn string_iterator_step(&self) -> Result<Option<R>, Error> {
        use super::StoredString;
        let mut cursors = self.0.realm.string_cursors.borrow_mut();
        let cursor = cursors.get_mut(&self.identity()).ok_or(Error::Heap)?;
        let text = match &cursor.text {
            Some(StoredString::Flat(s)) => R::String(s.clone()),
            Some(StoredString::Rope(s)) => R::Rope(s.clone()),
            None => return Ok(None),
        };
        let Some((index, item)) = text.next_value(cursor.index, 0)? else {
            cursor.text = None;
            return Ok(None);
        };
        cursor.index = index;
        Ok(Some(item))
    }
}

impl super::Runtime<'_> {
    pub(crate) fn string_iterator(&self, receiver: &R, site: super::Site<'_>) -> Result<R, Error> {
        use super::StoredString;
        if receiver
            .as_scalar()
            .is_some_and(super::Word::is_undefined_or_null)
        {
            return Err(self.throw_type_error("Type error", site));
        }
        let text = match receiver.intrinsic_string()? {
            Some(R::String(s)) => StoredString::Flat(s),
            Some(R::Rope(s)) => StoredString::Rope(s),
            _ => {
                return Err(Error::Unsupported {
                    offset: site.offset,
                    opcode: "string iterator conversion",
                });
            }
        };
        let realm = self.realm();
        realm.collect()?;
        let proto = realm.prototypes()?.string_iterator;
        let id = realm
            .space
            .new_object(Some(proto))
            .map_err(|_| Error::Heap)?;
        let iterator = realm.root(id)?;
        realm.string_cursors.borrow_mut().insert(
            id,
            StringCursor {
                text: Some(text),
                index: 0,
            },
        );
        Ok(R::Object(iterator))
    }
}
