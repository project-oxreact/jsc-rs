// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Bound function behavior adapted
// from WebKit Source/JavaScriptCore/runtime/JSBoundFunction.cpp.
/*
 * Copyright (C) 2011-2024 Apple Inc. All rights reserved.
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
use super::*;
use crate::property::Descriptor;

// Function objects already trace their captures through ObjectSpace. The
// lookup table is weak and holds only the same handles, never rooted values.
#[derive(Clone, Copy)]
pub(super) struct Bound {
    target: Value,
    receiver: Value,
    tail: Value,
    count: u32,
}
pub(super) struct Defaults {
    name: Option<String>,
    length: u32,
}

impl Realm {
    pub(super) fn install_bind(self: &Rc<Self>, function: Value) -> Result<(), ObjError> {
        let bind = self.dynamic_intrinsic(
            function,
            "bind",
            HostConstructor::Builtin(BuiltinFrame::Bind),
        )?;
        self.space.define_own_property(
            function,
            &"bind".into(),
            &Descriptor::data(Some(bind), Some(true), Some(false), Some(true)),
        )
    }

    // Ordinary script declarations do not yet expose all their initial
    // descriptors. These defaults are private to bind; real descriptors
    // and proxy operations take precedence.
    pub(in crate::interpreter) fn remember_bind_defaults(
        &self,
        f: &R,
        name: Option<&str>,
        length: u32,
    ) -> Result<(), Error> {
        self.bind_defaults.borrow_mut().insert(
            f.object()?.identity(),
            Defaults {
                name: name.map(str::to_owned),
                length,
            },
        );
        Ok(())
    }
}
impl Runtime<'_> {
    pub(crate) fn bind_default(&self, target: &R, name: bool) -> Result<R, Error> {
        let realm = self.realm();
        let id = target.object()?.identity();
        let defaults = realm.bind_defaults.borrow();
        let Some(defaults) = defaults.get(&id) else {
            return Ok(Word::UNDEFINED.into());
        };
        if !name {
            return Ok(Word::from_u32(defaults.length).into());
        }
        if !realm
            .space
            .has_own_property(id, &"name".into())
            .map_err(|_| Error::Heap)?
            && let Some(name) = &defaults.name
        {
            return Ok(R::text(name));
        }
        Ok(Word::UNDEFINED.into())
    }

    pub(crate) fn bind_function(&self, args: &[R]) -> Result<R, Error> {
        let realm = self.realm();
        let [target, receiver, tail, length, name, proto] = args else {
            return Err(Error::Heap);
        };
        let count = tail.object()?.array_length()?;
        let length = length.as_scalar().and_then(Word::as_number).unwrap_or(0.);
        let length = (length.trunc() - f64::from(count)).max(0.);
        let prefix = R::text("bound ");
        let name = if name.is_string_like() {
            prefix.concat(name)?
        } else {
            prefix
        };
        realm.collect()?;
        let record = Bound {
            target: target.object()?.identity(),
            receiver: realm.store_with(receiver.clone(), false)?,
            tail: tail.object()?.identity(),
            count,
        };
        let id = realm
            .space
            .new_function(
                Rc::new(|_, call| {
                    Err(ObjError::ScriptAccessor {
                        callee: call.callee,
                        receiver: call.this,
                        argument: call.args.first().copied(),
                    })
                }),
                vec![record.target, record.receiver, record.tail],
            )
            .map_err(|_| Error::Heap)?;
        let value = realm.load(id)?;
        realm
            .space
            .set_prototype_of(id, proto.object().ok().map(ObjectRef::identity))
            .map_err(|_| Error::Heap)?;
        realm.bound_functions.borrow_mut().insert(id, record);
        for (key, v) in [
            ("length", Word::from_number_purified(length).into()),
            ("name", name),
        ] {
            realm.define_data(
                &value,
                R::text(key),
                v,
                crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
                0,
            )?;
        }
        Ok(value)
    }
}

impl ObjectRef {
    pub(in crate::interpreter) fn is_bound(&self) -> bool {
        self.0
            .realm
            .bound_functions
            .borrow()
            .contains_key(&self.identity())
    }
}

impl Realm {
    // Walk from the outermost binding to the original target. Prefixes
    // are appended in reverse group order, never by recursive calls or
    // repeated insertions at the front of the actual argument list.
    pub(in crate::interpreter) fn expand_bound(
        self: &Rc<Self>,
        function: &mut R,
        receiver: &mut R,
        args: &mut Vec<R>,
        budget: &mut usize,
        offset: usize,
    ) -> Result<(), Error> {
        let mut prefixes = Vec::new();
        let mut total = args.len();
        while let R::Object(f) = function {
            let record = self.bound_functions.borrow().get(&f.identity()).copied();
            let Some(bound) = record else { break };
            *budget = budget
                .checked_sub(1 + bound.count as usize)
                .ok_or(Error::BudgetExceeded(offset))?;
            total = total
                .checked_add(bound.count as usize)
                .filter(|&n| n <= crate::interpreter::MAX_ARGUMENTS)
                .ok_or(Error::StackOverflow)?;
            if bound.count != 0 {
                prefixes.push((self.root(bound.tail)?, bound.count));
            }
            *receiver = self.load(bound.receiver)?;
            *function = self.load(bound.target)?;
        }
        if !prefixes.is_empty() {
            let mut joined = Vec::with_capacity(total);
            for (tail, count) in prefixes.into_iter().rev() {
                for index in 0..count {
                    joined.push(tail.array_get(index)?);
                }
            }
            joined.append(args);
            *args = joined;
        }
        Ok(())
    }
}
