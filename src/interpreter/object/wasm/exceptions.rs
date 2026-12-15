// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. Checks and diagnostics adapted from
// WebKit 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b, Source/JavaScriptCore/wasm/js/
// WebAssemblyTagConstructor.cpp, WebAssemblyExceptionConstructor.cpp and
// WebAssemblyExceptionPrototype.cpp.
/*
 * Copyright (C) 2021 Apple Inc. All rights reserved.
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

//! Tag identity and exception payloads. A payload lives on a private heap
//! edge so it participates in the same trace as other JS properties.

use super::*;
use crate::wasm_module::ValType;

const MAX_PARAMS: usize = 1000;
pub(in crate::interpreter::object) struct TagData {
    pub(super) signature: Option<wasm_exec::Signature>,
    /// The slots of the payload: a `v128` takes two.
    pub(super) params: Vec<ValueType>,
    /// The declared parameter types.
    pub(super) declared: Vec<ValType>,
    pub(super) js: bool,
}

impl TagData {
    pub(super) fn same(a: &Rc<Self>, b: &Rc<Self>) -> bool {
        Rc::ptr_eq(a, b) || (a.js && b.js)
    }

    /// Whether the payload slot `slot` holds an exception reference.
    pub(super) fn holds_exception(&self, slot: usize) -> bool {
        self.declared
            .iter()
            .flat_map(|&ty| {
                std::iter::repeat_n(ty.is_exception(), if ty == ValType::V128 { 2 } else { 1 })
            })
            .nth(slot)
            == Some(true)
    }

    /// Where each declared parameter lies in the payload, or `None` for a
    /// `v128`, which script cannot read.
    fn arguments(&self) -> Vec<Option<usize>> {
        let mut next = 0;
        self.declared
            .iter()
            .map(|&ty| {
                let slot = next;
                next += if ty == ValType::V128 { 2 } else { 1 };
                (ty != ValType::V128).then_some(slot)
            })
            .collect()
    }
}

impl ObjectRef {
    pub(super) fn tag(&self) -> Option<Rc<TagData>> {
        if let Some(Slot::Tag(tag)) = self.wasm_slot() {
            Some(tag)
        } else {
            None
        }
    }
}

enum Operation {
    Tag,
    Parameters,
    Collect,
    Convert,
    Options,
    GetArg,
    Index,
}

pub(in crate::interpreter) struct ExceptionWork {
    realm: Rc<Realm>,
    pub(super) global: usize,
    pub(super) prototype: Option<ObjectRef>,
    op: Operation,
    input: R,
    options: R,
    tag: Option<Rc<TagData>>,
    items: Vec<R>,
    converted: usize,
}

impl Runtime<'_> {
    pub(super) fn wasm_exception_api(
        &self,
        method: WasmFunction,
        this: &R,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        use WasmFunction::*;
        let realm = self.realm();
        let first = args.first().unwrap_or(&UNDEFINED);
        let tag = || first.object().ok().and_then(ObjectRef::tag);
        let mut work = ExceptionWork {
            realm: Rc::clone(realm),
            global: realm.current_global(),
            prototype: None,
            op: Operation::Tag,
            input: first.clone(),
            options: UNDEFINED,
            tag: None,
            items: vec![],
            converted: 0,
        };
        match method {
            Tag => {
                self.requires_new_wasm("WebAssembly.Tag", construct, site)?;
                if !matches!(first, R::Object(_)) {
                    return Err(self.throw_type_error(
                        "WebAssembly.Tag constructor expects the tag type as the first argument.",
                        site,
                    ));
                }
            }
            Exception => {
                self.requires_new_wasm("WebAssembly.Exception", construct, site)?;
                let tag=tag().ok_or_else(||self.throw_type_error("WebAssembly.Exception constructor expects the first argument to be a WebAssembly.Tag",site))?;
                if tag.js {
                    return Err(self.throw_type_error(
                        "WebAssembly.Exception constructor does not accept WebAssembly.JSTag",
                        site,
                    ));
                }
                let Some(payload @ R::Object(_)) = args.get(1) else {
                    return Err(self.throw_type_error("WebAssembly.Exception constructor expects the payload argument to be an object",site));
                };
                work.tag = Some(tag);
                work.input = payload.clone();
                work.options = args.get(2).cloned().unwrap_or(UNDEFINED);
                work.op = Operation::Collect;
            }
            ExceptionIs | ExceptionGetArg | ExceptionStack => {
                let Some(Slot::Exception(actual)) =
                    this.object().ok().and_then(ObjectRef::wasm_slot)
                else {
                    return Err(self.throw_type_error(
                        "WebAssembly.Exception operation called on non-Exception object",
                        site,
                    ));
                };
                if method == ExceptionStack {
                    let Some(saved) = realm.held_at(this.object()?.identity(), 1)? else {
                        return Ok(UNDEFINED);
                    };
                    return Ok(saved.object()?.own_data_property(&"stack".into())?.value);
                }
                if args.len() < method.length() as usize {
                    return Err(self.throw_type_error("Not enough arguments", site));
                }
                let tag=tag().ok_or_else(||self.throw_type_error(if method==ExceptionIs{"WebAssembly.Exception.is(): First argument must be a WebAssembly.Tag"}else{"WebAssembly.Exception.getArg(): First argument must be a WebAssembly.Tag"},site))?;
                if method == ExceptionIs {
                    return Ok(Word::from_bool(TagData::same(&actual, &tag)).into());
                }
                work.op = Operation::GetArg;
                work.input = args[1].clone();
                work.options = this.clone();
                work.tag = Some(tag);
            }
            _ => return Err(Error::Heap),
        }
        realm
            .wasm
            .pending
            .replace(Some(WasmWork::Exception(Box::new(work))));
        Ok(UNDEFINED)
    }

    pub(super) fn is_wasm_exception(&self, value: &R) -> bool {
        matches!(
            value.object().ok().and_then(ObjectRef::wasm_slot),
            Some(Slot::Exception(_))
        )
    }

    /// An exception of the `JSTag` that holds `value`.
    pub(super) fn js_exception(&self, value: R) -> Result<R, Error> {
        let realm = self.realm();
        let js_tag = realm.prototypes()?.wasm.ok_or(Error::Heap)?.js_tag;
        let tag = realm.load(js_tag)?.object()?.tag().ok_or(Error::Heap)?;
        Ok(R::Object(self.exception_cell(tag, vec![value])?))
    }

    /// What `value` holds, if it is an exception of the `JSTag`.
    pub(super) fn js_exception_value(&self, value: &R) -> Result<Option<R>, Error> {
        let Some(object) = value.object().ok() else {
            return Ok(None);
        };
        if !matches!(object.wasm_slot(), Some(Slot::Exception(tag)) if tag.js) {
            return Ok(None);
        }
        let payload = self.realm().held(object.identity())?;
        Ok(Some(payload.object()?.array_get(0)?))
    }

    pub(super) fn exception_cell(
        &self,
        tag: Rc<TagData>,
        payload: Vec<R>,
    ) -> Result<ObjectRef, Error> {
        let realm = self.realm();
        let object = realm.new_wasm_cell(
            Some(Slot::Exception(tag)),
            Some(realm.prototypes()?.wasm_prototype(CellKind::Exception)),
        )?;
        let values = self.array(payload)?;
        realm.hold(&object, values.object()?)?;
        Ok(object)
    }

    pub(super) fn tag_cell(
        &self,
        declared: Vec<ValType>,
        signature: Option<wasm_exec::Signature>,
    ) -> Result<ObjectRef, Error> {
        let params = declared
            .iter()
            .flat_map(|&ty| match ty.coarse() {
                Some(ty) => vec![ty],
                None => vec![ValueType::I64; if ty == ValType::V128 { 2 } else { 1 }],
            })
            .collect();
        let realm = self.realm();
        realm.new_wasm_cell(
            Some(Slot::Tag(Rc::new(TagData {
                params,
                declared,
                signature,
                js: false,
            }))),
            Some(realm.prototypes()?.wasm_prototype(CellKind::Tag)),
        )
    }

    pub(super) fn tag_type(&self, value: &R, site: Site<'_>) -> Result<ValType, Error> {
        match self.wasm_type_text(value)?.as_deref(){
            Some("i32")=>Ok(ValType::I32),
            Some("i64")=>Ok(ValType::I64),
            Some("f32")=>Ok(ValType::F32),
            Some("f64")=>Ok(ValType::F64),
            Some("externref")=>Ok(ValType::ExternRef),
            Some("funcref"|"anyfunc")=>Ok(ValType::FuncRef),
            Some("v128")=>Ok(ValType::V128),
            _=>Err(self.throw_type_error("WebAssembly.Tag constructor expects the 'parameters' field of the first argument to be a sequence of WebAssembly value types.",site)),
        }
    }
}

impl ExceptionWork {
    pub(super) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        trace.register(&self.input);
        trace.register(&self.options);
        for item in &self.items {
            trace.register(item);
        }
        if let Some(proto) = &self.prototype {
            trace.register(&R::Object(proto.clone()));
        }
    }

    fn finish(&self, object: ObjectRef) -> Result<WasmStep, Error> {
        if let Some(proto) = &self.prototype {
            self.realm
                .space
                .set_prototype_of(object.identity(), Some(proto.identity()))
                .map_err(|_| Error::Heap)?;
        }
        Ok(WasmStep::Done(R::Object(object)))
    }

    pub(super) fn advance(&mut self, value: R, site: Site<'_>) -> Result<WasmStep, Error> {
        let runtime = Runtime::new(&self.realm);
        let run = |frame, args| Ok(WasmStep::Run(frame, UNDEFINED, args));
        let mut trace = false;
        match self.op {
            Operation::Tag => {
                self.op = Operation::Parameters;
                return run(
                    BuiltinFrame::WasmGet,
                    vec![self.input.clone(), R::text("parameters")],
                );
            }
            Operation::Parameters => {
                if !matches!(value, R::Object(_)) {
                    return Err(runtime.throw_type_error("WebAssembly.Tag constructor expects a tag type with the 'parameters' property.",site));
                }
                self.op = Operation::Collect;
                return run(
                    BuiltinFrame::WasmTagTypes,
                    vec![value, Word::from_u32(MAX_PARAMS as u32 + 1).into()],
                );
            }
            Operation::Collect if self.tag.is_none() => {
                let array = value.object()?;
                let len = array.array_length()?;
                if len as usize > MAX_PARAMS {
                    return Err(runtime.wasm_out_of_memory(site));
                }
                let declared = (0..len)
                    .map(|i| runtime.tag_type(&array.array_get(i)?, site))
                    .collect::<Result<Vec<_>, _>>()?;
                return self.finish(runtime.tag_cell(declared, None)?);
            }
            Operation::Collect => {
                let limit = self.tag.as_ref().ok_or(Error::Heap)?.params.len() + 1;
                self.op = Operation::Convert;
                return run(
                    BuiltinFrame::WasmResults,
                    vec![self.input.clone(), Word::from_u32(limit as u32).into()],
                );
            }
            Operation::GetArg => {
                self.op = Operation::Index;
                return run(BuiltinFrame::WasmPrimitive, vec![self.input.clone()]);
            }
            Operation::Index => {
                let index = typed_number(&value)?.trunc();
                if !(0.0..=f64::from(u32::MAX)).contains(&index) {
                    return Err(runtime.throw_range_error(
                        "Expect an integer argument in the range: [0, 2^32 - 1]",
                        site,
                    ));
                }
                let object = self.options.object()?;
                let Some(Slot::Exception(actual)) = object.wasm_slot() else {
                    return Err(Error::Heap);
                };
                if !TagData::same(&actual, self.tag.as_ref().ok_or(Error::Heap)?) {
                    return Err(runtime.throw_type_error("WebAssembly.Exception.getArg(): First argument does not match the exception tag",site));
                }
                let Some(&slot) = actual.arguments().get(index as usize) else {
                    return Err(runtime.throw_range_error(
                        "WebAssembly.Exception.getArg(): Index out of range",
                        site,
                    ));
                };
                let Some(slot) = slot else {
                    return Err(
                        runtime.throw_type_error("argument type cannot be a V128 or exnref", site)
                    );
                };
                let payload = self.realm.held(object.identity())?;
                return Ok(WasmStep::Done(payload.object()?.array_get(slot as u32)?));
            }
            Operation::Convert => {
                let tag = self.tag.as_ref().ok_or(Error::Heap)?;
                if self.items.is_empty() {
                    let list = value.object()?;
                    let count = list.array_length()?;
                    if count as usize != tag.declared.len() {
                        return Err(runtime.throw_type_error("WebAssembly.Exception constructor expects the number of paremeters in WebAssembly.Tag to match the tags parameter count.",site));
                    }
                    // Script reads an exception reference but cannot give one.
                    if tag
                        .declared
                        .iter()
                        .any(|&ty| ty == ValType::V128 || ty.is_exception())
                    {
                        return Err(runtime.throw_type_error(
                            "WebAssembly.Exception constructor expects payload includes neither v128 nor exnref.",
                            site,
                        ));
                    }
                    self.items = (0..count)
                        .map(|i| list.array_get(i))
                        .collect::<Result<_, _>>()?;
                } else {
                    self.items[self.converted] = value;
                }
                while let Some(&ty) = tag.params.get(self.converted) {
                    let item = &mut self.items[self.converted];
                    match ty {
                        ValueType::Ref(element) => {
                            if let Some(signature) = &tag.signature {
                                runtime.check_reference(
                                    signature,
                                    false,
                                    self.converted,
                                    item,
                                    site,
                                )?;
                            } else if element == RefType::FuncRef
                                && !item.as_scalar().is_some_and(Word::is_null)
                                && !item.object().is_ok_and(ObjectRef::is_wasm_function)
                            {
                                return Err(runtime.throw_type_error(MISMATCH, site));
                            }
                        }
                        _ if matches!(item, R::Object(_)) => {
                            return run(BuiltinFrame::WasmPrimitive, vec![item.clone()]);
                        }
                        _ => *item = js_value(global_argument(item, ty)?),
                    }
                    self.converted += 1;
                }
                if !self
                    .options
                    .as_scalar()
                    .is_some_and(Word::is_undefined_or_null)
                {
                    if !matches!(self.options, R::Object(_)) {
                        return Err(runtime.throw_type_error(
                            "WebAssembly.Exception expects its third argument to be an object",
                            site,
                        ));
                    }
                    self.op = Operation::Options;
                    return run(
                        BuiltinFrame::WasmGet,
                        vec![self.options.clone(), R::text("traceStack")],
                    );
                }
            }
            Operation::Options => {
                trace = value.truthy();
            }
        }
        let object = runtime.exception_cell(
            self.tag.take().ok_or(Error::Heap)?,
            std::mem::take(&mut self.items),
        )?;
        if trace {
            // The stack is exposed through the prototype accessor. Keep
            // the backing record private, even for a frozen exception.
            let holder = self.realm.new_wasm_cell(None, None)?;
            self.realm.hold_at(&object, &holder, 1)?;
            let WasmStep::Done(result) = self.finish(object)? else {
                return Err(Error::Heap);
            };
            return Ok(WasmStep::Trace(result, R::Object(holder)));
        }
        self.finish(object)
    }
}
