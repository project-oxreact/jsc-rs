// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust is BSD-3-Clause. Template creation and caching follow
// WebKit runtime/JSTemplateObjectDescriptor.cpp and ScriptExecutable.cpp.
/*
 * Copyright (C) 2015 Yusuke Suzuki <utatane.tea@gmail.com>.
 * Copyright (C) 2016-2021 Apple Inc. All rights reserved.
 * Copyright (C) 2009-2022 Apple Inc. All rights reserved.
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

use super::*;
use std::hash::{Hash, Hasher};

struct Segment {
    cooked: Option<Arc<[u16]>>,
    raw: Arc<[u16]>,
}

// The descriptor is shared by copies of the same syntax, e.g. inlined
// finally paths. Equal text, source offsets or bytecode are not identities.
#[derive(Clone)]
pub(crate) struct TemplateSite(Rc<[Segment]>);

impl TemplateSite {
    pub(crate) fn new(chunks: &[crate::parser::TemplateChunk]) -> Self {
        Self(
            chunks
                .iter()
                .map(|chunk| Segment {
                    raw: chunk.raw.as_slice().into(),
                    cooked: chunk.cooked.as_deref().map(Into::into),
                })
                .collect(),
        )
    }
}

impl PartialEq for TemplateSite {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for TemplateSite {}
impl Hash for TemplateSite {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::ptr::hash(Rc::as_ptr(&self.0), state);
    }
}

// Local to one VM execution, including jobs, imports and suspended calls.
// Each entry owns its descriptor and a protected cooked array. The raw
// array is traced through .raw. No rooted value points back to this cache.
#[derive(Default)]
pub(in crate::interpreter) struct Cache {
    objects: HashMap<(usize, TemplateSite), R>,
    used: usize,
}

impl Cache {
    pub(in crate::interpreter) fn get(
        &mut self,
        realm: &Rc<Realm>,
        site: &TemplateSite,
        budget: &mut usize,
        offset: usize,
    ) -> Result<R, Error> {
        let key = (realm.current_global(), site.clone());
        if let Some(value) = self.objects.get(&key) {
            return Ok(value.clone());
        }
        // Charge before allocating, including empty segments and both
        // arrays. Dynamic code can create many small distinct sites.
        let count = site.0.len();
        let cost = 16
            + count * 8
            + site
                .0
                .iter()
                .map(|s| s.raw.len() + s.cooked.as_ref().map_or(0, |s| s.len()))
                .sum::<usize>();
        *budget = budget
            .checked_sub(cost)
            .ok_or(Error::BudgetExceeded(offset))?;
        if self.objects.len() >= 8192 || cost > HOST_STRING_LIMIT - self.used {
            return Err(Error::Unsupported {
                offset,
                opcode: "template object limit",
            });
        }
        let cooked = realm.create(Some(count as u32))?;
        let raw = realm.create(Some(count as u32))?;
        for (index, segment) in site.0.iter().enumerate() {
            let key: R = Word::from_u32(index as u32).into();
            let value = segment
                .cooked
                .clone()
                .map_or(Word::UNDEFINED.into(), R::String);
            // Define own elements even with indexed setters on Array.prototype.
            realm.define_data(
                &cooked,
                key.clone(),
                value,
                crate::interpreter::FIELD_ATTRIBUTES,
                offset,
            )?;
            realm.define_data(
                &raw,
                key,
                R::String(segment.raw.clone()),
                crate::interpreter::FIELD_ATTRIBUTES,
                offset,
            )?;
        }
        realm
            .space
            .freeze(raw.object()?.identity())
            .map_err(|_| Error::Heap)?;
        realm.define_data(
            &cooked,
            R::text("raw"),
            raw,
            crate::interpreter::PROTOTYPE_ATTRIBUTES,
            offset,
        )?;
        realm
            .space
            .freeze(cooked.object()?.identity())
            .map_err(|_| Error::Heap)?;
        self.used += cost;
        self.objects.insert(key, cooked.clone());
        Ok(cooked)
    }
}
