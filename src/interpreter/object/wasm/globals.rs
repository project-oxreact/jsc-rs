// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The conversions of the values of globals of reference types, their order
// and their messages below are adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/wasm/js/WebAssemblyGlobalConstructor.cpp
//   Source/JavaScriptCore/wasm/js/WebAssemblyGlobalPrototype.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyGlobal.cpp
//   Source/JavaScriptCore/wasm/js/JSWebAssemblyHelpers.h
//   Source/JavaScriptCore/wasm/WasmGlobal.cpp
//
// They are covered by:
//
// Copyright (C) 2019-2021 Apple Inc. All rights reserved.
// Copyright (C) 2019-2023 Apple Inc. All rights reserved.
// Copyright (C) 2016-2022 Apple Inc. All rights reserved.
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

//! The values of `WebAssembly.Global` objects of `externref` and `funcref`.
//!
//! A global of a reference type holds one reference in the executor's cell,
//! which is a handle of the realm's pool for an `externref` (any script
//! value, `undefined` included, so identity and the exact bits of a primitive
//! survive) and for a `funcref` global the script made, and an index into the
//! functions of the instance for the `funcref` global an instance made. The
//! pool is the one the tables use (see [`super::table`]): a handle names a
//! value for as long as a live global, table or instance holds it.
//!
//! * Reading gives the stored value itself. A `funcref` is `null` or the
//!   exported function object, the very object the instance exports (or the
//!   object that was written), however it is reached.
//! * Writing `null`, any value for an `externref`, and for a `funcref` `null`
//!   or an exported function, as the engine's `ToWebAssemblyValue` does. Any
//!   other value of a `funcref` is the engine's `TypeError`. A function of
//!   another instance written into the `funcref` global of an instance is
//!   given the next index past the instance's own functions, as a table does
//!   (see `foreign_index`).

use super::*;

impl Realm {
    /// The script value of the global the object `cell` holds.
    pub(super) fn global_js(
        self: &Rc<Self>,
        cell: &ObjectRef,
        data: &GlobalData,
    ) -> Result<R, Error> {
        use wasm_exec::Value as W;
        match data.global.get() {
            W::ExternRef(Some(handle)) => self.extern_value(handle),
            W::FuncRef(Some(handle)) if data.owner.is_none() => self.extern_value(handle),
            W::FuncRef(Some(index)) => {
                let Some(owner) = &data.owner else {
                    return Err(Error::Heap);
                };
                let R::Object(instance_cell) = self.held(cell.0.id)? else {
                    return Err(Error::Heap);
                };
                self.wasm_function_cell(owner, &instance_cell, index)
                    .map(R::Object)
            }
            W::ExternRef(None) | W::FuncRef(None) => Ok(R::Scalar(Word::NULL)),
            number => Ok(js_value(number)),
        }
    }

    /// The executor's value for `value` written into a reference global of
    /// type `element`, which has the instance `owner` and its own object when
    /// an instance made it: `None` for a value that is not of the global's
    /// type (the engine's `TypeError`). A handle is made for an
    /// `externref` that is not null and for a function of a `funcref` global
    /// the script made, which the running call keeps until it settles
    /// ([`Realm::extern_settle`]).
    pub(super) fn global_reference(
        self: &Rc<Self>,
        owner: Option<(&Rc<InstanceData>, &ObjectRef)>,
        element: RefType,
        value: &R,
    ) -> Result<Option<wasm_exec::Value>, Error> {
        use wasm_exec::Value as W;
        let null = value.as_scalar().is_some_and(Word::is_null);
        let handle = |value: &R| -> Result<u32, Error> {
            self.extern_alloc(value.clone())?.ok_or(Error::Unsupported {
                offset: 0,
                opcode: "wasm_global",
            })
        };
        match element {
            RefType::ExternRef if null => Ok(Some(W::ExternRef(None))),
            RefType::ExternRef => Ok(Some(W::ExternRef(Some(handle(value)?)))),
            RefType::FuncRef if null => Ok(Some(W::FuncRef(None))),
            RefType::FuncRef => {
                let R::Object(object) = value else {
                    return Ok(None);
                };
                let Some(function) = object.wasm_function() else {
                    return Ok(None);
                };
                match owner {
                    None => Ok(Some(W::FuncRef(Some(handle(value)?)))),
                    Some((owner, _)) if Rc::ptr_eq(&function.instance, owner) => {
                        Ok(Some(W::FuncRef(Some(function.index))))
                    }
                    Some((owner, cell)) => {
                        match self.foreign_index(owner, cell, &function, object)? {
                            Some(index) => Ok(Some(W::FuncRef(Some(index)))),
                            None => Err(Error::Unsupported {
                                offset: 0,
                                opcode: "wasm_global",
                            }),
                        }
                    }
                }
            }
        }
    }

    /// The exported function a `funcref` global holds, with its object, if
    /// it holds one.
    pub(super) fn global_function(
        self: &Rc<Self>,
        cell: &ObjectRef,
        data: &GlobalData,
    ) -> Result<Option<(Rc<FunctionData>, ObjectRef)>, Error> {
        match self.global_js(cell, data)? {
            R::Object(object) => Ok(object.wasm_function().map(|function| (function, object))),
            _ => Ok(None),
        }
    }
}
