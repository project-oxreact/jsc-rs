// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs code is distributed under the BSD 3-Clause license in
// LICENSE.
//
// The constructor argument order, ToIndex coercions, DataView accessor order
// of operations and error messages below are adapted from WebKit at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b:
//
//   Source/JavaScriptCore/runtime/JSArrayBufferConstructor.cpp
//   Source/JavaScriptCore/runtime/JSGenericTypedArrayViewConstructorInlines.h
//   Source/JavaScriptCore/runtime/JSDataView.cpp
//   Source/JavaScriptCore/runtime/JSDataViewPrototype.cpp
//   Source/JavaScriptCore/runtime/ExceptionHelpers.h (JSValue::toIndex)
//
// The first four files are covered by:
//
// Copyright (C) 2013, 2016 Apple Inc. All rights reserved.
// Copyright (C) 2013-2021 Apple Inc. All rights reserved.
// Copyright (C) 2013-2023 Apple Inc. All rights reserved.
// Copyright (C) 2020 Sony Interactive Entertainment Inc.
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
//
// ExceptionHelpers.h is covered by:
//
// Copyright (C) 2008-2021 Apple Inc. All rights reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
//
// 1.  Redistributions of source code must retain the above copyright
//     notice, this list of conditions and the following disclaimer.
// 2.  Redistributions in binary form must reproduce the above copyright
//     notice, this list of conditions and the following disclaimer in the
//     documentation and/or other materials provided with the distribution.
// 3.  Neither the name of Apple Inc. ("Apple") nor the names of
//     its contributors may be used to endorse or promote products derived
//     from this software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY APPLE AND ITS CONTRIBUTORS "AS IS" AND ANY
// EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
// WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
// DISCLAIMED. IN NO EVENT SHALL APPLE OR ITS CONTRIBUTORS BE LIABLE FOR ANY
// DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
// LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
// ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
// (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
// THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! `ArrayBuffer`, the numeric typed arrays and `DataView` as traced heap objects.
//!
//! Like a Date, each is an ordinary object cell with its internal slots in a
//! side table keyed by the cell's handle, pruned when a collection finds the
//! cell dead. An `ArrayBuffer` slot holds the shared [`crate::buffers`]
//! storage; a view slot holds a [`crate::buffers::TypedArray`] over the same
//! storage, so every view of a buffer sees every write. A view also owns a
//! hidden, non-enumerable property keyed by a private symbol that holds its
//! buffer object. That edge keeps the buffer cell alive for as long as a view
//! needs it and gives `view.buffer` a stable identity. A `DataView` is the same
//! kind of cell over a [`crate::buffers::DataView`], with the same edge, and
//! shares the buffer's bytes and its resizes; it has no elements, only the
//! `buffer`, `byteLength` and `byteOffset` accessors and the numeric
//! `get`/`set` accessors.
//!
//! Integer indices use the view's internal slots. Shell instances inherit
//! accessors and methods through the actual prototype chain. The embedding
//! subset keeps its virtual properties and refuses unsupported reads.
//!
//! Storage is bounded: one buffer reserves at most [`MAX_BUFFER_BYTES`], all
//! live buffers at most [`MAX_LIVE_BYTES`], and a request that fits neither is
//! `Unsupported`. A request beyond what JavaScriptCore can address throws the
//! RangeError it throws.

use super::*;
use crate::buffers::{self, ArrayBuffer, ElementType, TypedArray};

mod atomics;
#[cfg(feature = "baseline-jit")]
pub(crate) mod baseline;
#[cfg(feature = "baseline-jit")]
pub(crate) mod window;
pub(crate) use atomics::{AtomicMethod, AtomicOp};
mod base64;
mod callbacks;
mod construction;
pub(crate) use construction::{Creator, DataViewStep, TypedOp};
mod hex;
mod methods;
mod shared;
mod sorting;
use crate::property::{Descriptor, SymbolId};
pub(crate) use callbacks::{SortMode, TypedStep};
pub(crate) use hex::HexMethod;
pub(crate) use methods::TypedMethod;
pub(crate) use shared::{BufferMethod, BufferOp};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

/// The most bytes one buffer may reserve, its `maxByteLength` if resizable.
pub(crate) const MAX_BUFFER_BYTES: usize = 1 << 24;
/// The most bytes all live buffers of a realm may reserve together.
pub(crate) const MAX_LIVE_BYTES: usize = 1 << 27;
/// Above this much reserved storage, a call first drops the retired closure
/// scopes that nothing can reach, so that what only they hold can be collected
/// when a reservation runs out. `gc()` does the same for any amount.
const RECLAIM_FLOOR: usize = MAX_LIVE_BYTES / 2;
/// How much must be reserved anew before the scopes are looked through again.
const RECLAIM_STEP: usize = 1 << 20;
/// Largest typed array whose elements are joined into a string.
pub(crate) const MAX_STRING_ELEMENTS: usize = 1 << 16;
/// JavaScriptCore's `MAX_ARRAY_BUFFER_SIZE` on 64-bit targets.
const ADDRESSABLE_BYTES: u64 = 1 << 34;

/// What the typed array prototypes and `Object.prototype` define. Reading one
/// of these needs a function value, which this engine does not have.
pub(super) const SHARED_NAMES: [&str; 12] = [
    "constructor",
    "toString",
    "toLocaleString",
    "valueOf",
    "hasOwnProperty",
    "propertyIsEnumerable",
    "isPrototypeOf",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__",
    "__proto__",
];
const VIEW_METHODS: [&str; 30] = [
    "toString",
    "toLocaleString",
    "copyWithin",
    "sort",
    "every",
    "filter",
    "entries",
    "includes",
    "fill",
    "find",
    "findLast",
    "findIndex",
    "findLastIndex",
    "forEach",
    "indexOf",
    "join",
    "keys",
    "lastIndexOf",
    "map",
    "reduce",
    "reduceRight",
    "reverse",
    "set",
    "slice",
    "some",
    "subarray",
    "toReversed",
    "toSorted",
    "with",
    "at",
];
const BUFFER_METHODS: [&str; 4] = ["slice", "resize", "transfer", "transferToFixedLength"];
/// Virtual read-only properties for views without the shell prototypes.
const VIEW_READ_ONLY: [&str; 5] = [
    "length",
    "byteLength",
    "byteOffset",
    "buffer",
    "BYTES_PER_ELEMENT",
];
const BUFFER_READ_ONLY: [&str; 4] = ["byteLength", "maxByteLength", "resizable", "detached"];
/// The accessors of `DataView.prototype` that no assignment can change.
const DATA_VIEW_READ_ONLY: [&str; 3] = ["byteLength", "byteOffset", "buffer"];
/// Whether `name` is a `get` or `set` method of `DataView.prototype`.
fn is_data_view_method(name: &str) -> bool {
    name.strip_prefix("get")
        .or_else(|| name.strip_prefix("set"))
        .is_some_and(|rest| {
            ElementType::ALL
                .into_iter()
                .any(|element| element != ElementType::Uint8Clamped && element.name() == rest)
        })
}

/// The message of a `DataView` or typed array whose buffer has shrunk below it.
pub(super) const OUT_OF_BOUNDS_VIEW: &str =
    "Underlying ArrayBuffer has been detached from the view or out-of-bounds";

#[derive(Clone)]
pub(super) enum Slot {
    Buffer {
        buffer: ArrayBuffer,
        reserved: usize,
    },
    View(TypedArray),
    DataView(buffers::DataView),
    /// A sort with a comparator in progress. It holds the elements being sorted and the
    /// storage that was reserved for them, which goes back when the object is collected or
    /// the sort is committed. Scripts never see this object.
    Sort {
        job: Rc<RefCell<sorting::SortJob>>,
        reserved: usize,
    },
}

#[derive(Default)]
pub(super) struct TypedStore {
    slots: RefCell<HashMap<Value, Slot>>,
    pub(super) reserved: Rc<Cell<usize>>,
    /// What was reserved when the closure scopes were last looked through.
    scanned: Cell<usize>,
    edge: Cell<Option<SymbolId>>,
}

impl TypedStore {
    pub(super) fn view(&self, id: Value) -> Option<TypedArray> {
        match self.slots.borrow().get(&id) {
            Some(Slot::View(view)) => Some(view.clone()),
            _ => None,
        }
    }

    fn get(&self, id: Value) -> Option<Slot> {
        self.slots.borrow().get(&id).cloned()
    }

    fn is_empty(&self) -> bool {
        self.slots.borrow().is_empty()
    }

    pub(super) fn contains(&self, id: Value) -> bool {
        let slots = self.slots.borrow();
        !slots.is_empty() && slots.contains_key(&id)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.slots.borrow().len()
    }

    fn insert(&self, id: Value, slot: Slot) {
        self.slots.borrow_mut().insert(id, slot);
    }

    pub(super) fn retain_live(&self, space: &crate::objects::ObjectSpace) {
        let mut freed = 0usize;
        self.slots.borrow_mut().retain(|id, slot| {
            let live = space.vm().is_live(*id).unwrap_or(true);
            if let (false, Slot::Buffer { reserved, .. } | Slot::Sort { reserved, .. }) =
                (live, &*slot)
            {
                freed += *reserved;
            }
            live
        });
        self.reserved.set(self.reserved.get().saturating_sub(freed));
    }
}

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn unsupported() -> Error {
    Error::Unsupported {
        offset: 0,
        opcode: "op_get_by_val",
    }
}

fn number(value: usize) -> R {
    Word::from_number_purified(value as f64).into()
}

fn name_of(key: &[u16]) -> Option<String> {
    String::from_utf16(key).ok()
}

/// `CanonicalNumericIndexString`: the number a property name spells exactly as
/// `ToString` would print it, or `None` for any other name.
pub(super) fn canonical_numeric(key: &[u16]) -> Option<f64> {
    if key == [u16::from(b'-'), u16::from(b'0')] {
        return Some(-0.0);
    }
    let first = u8::try_from(*key.first()?).ok()?;
    if !(first.is_ascii_digit() || matches!(first, b'-' | b'I' | b'N')) {
        return None;
    }
    let value = crate::number::to_number(key);
    let spelled = crate::number_format::to_string(value);
    spelled
        .encode_utf16()
        .eq(key.iter().copied())
        .then_some(value)
}

/// `IsValidIntegerIndex` for a canonical numeric name.
pub(super) fn valid_index(value: f64, length: usize) -> Option<u64> {
    let integral = value == value.trunc() && !(value == 0.0 && value.is_sign_negative());
    (integral && value >= 0.0 && value < length as f64).then_some(value as u64)
}

/// `ToNumber` for a value stored into an element or used as a length. Only
/// conversions that run no user code are available.
pub(crate) fn element_number(value: &R) -> Result<f64, Error> {
    let R::Object(object) = value else {
        return value.try_to_number();
    };
    if object.is_wasm_global() {
        return value.try_to_number();
    }
    if let Some(time) = object.date_value() {
        return Ok(time);
    }
    if let Some(text) = object.typed_text()? {
        return Ok(crate::number::to_number(
            &text.encode_utf16().collect::<Vec<_>>(),
        ));
    }
    if object.has_array_storage() || object.is_error() {
        let text = value.intrinsic_string()?.ok_or_else(unsupported)?;
        return text.try_to_number();
    }
    if object.has_conversion_hook()? {
        return Err(unsupported());
    }
    Ok(f64::NAN)
}

/// The element of `view` at the valid `index`, a Number or a BigInt.
pub(super) fn element_value(view: &TypedArray, index: u64) -> R {
    element_result(view.get(index))
}

fn element_result(result: Option<buffers::Value>) -> R {
    match result {
        Some(buffers::Value::Number(number)) => Word::from_number_purified(number).into(),
        Some(buffers::Value::BigInt64(value)) => {
            crate::interpreter::bigint::make(crate::bigint::BigInt::from_i64(value))
        }
        Some(buffers::Value::BigUint64(value)) => {
            crate::interpreter::bigint::make(crate::bigint::BigInt::from_u64(value))
        }
        None => Word::UNDEFINED.into(),
    }
}

/// `ToBigInt` of a value stored into an element of the BigInt type `element`, wrapped to 64
/// bits as `ToBigInt64` or `ToBigUint64` does. A Number is a TypeError. An object would
/// convert through its own methods, which run user code, so only a WebAssembly.Global (which
/// converts as its value) is accepted.
pub(crate) fn element_bigint(element: ElementType, value: &R) -> Result<buffers::Value, Error> {
    if matches!(value, R::Object(object) if !object.is_wasm_global()) {
        return Err(unsupported());
    }
    let big = crate::interpreter::bigint::to_bigint(value)?;
    let signed = element == ElementType::BigInt64;
    let wrapped = crate::interpreter::bigint::as_int_n(64, &big, signed)?;
    Ok(if signed {
        buffers::Value::BigInt64(wrapped.to_i64().ok_or_else(unsupported)?)
    } else {
        buffers::Value::BigUint64(wrapped.to_u64().ok_or_else(unsupported)?)
    })
}

fn check_alignment(
    rt: &Runtime<'_>,
    element: ElementType,
    offset: u64,
    site: Site<'_>,
) -> Result<(), Error> {
    if !offset.is_multiple_of(element.size() as u64) {
        return Err(rt.throw_range_error(
            "byteOffset modulo TypedArray.BYTES_PER_ELEMENT must be 0",
            site,
        ));
    }
    Ok(())
}

/// `ToIndex`, naming the argument in its RangeErrors.
fn to_index(rt: &Runtime<'_>, name: &str, value: &R, site: Site<'_>) -> Result<u64, Error> {
    let number = element_number(value)?;
    let integer = if number.is_nan() { 0.0 } else { number.trunc() };
    if integer < 0.0 {
        return Err(rt.throw_range_error(&format!("{name} cannot be negative"), site));
    }
    if integer > buffers::MAX_SAFE_INTEGER as f64 {
        return Err(rt.throw_range_error(&format!("{name} larger than (2 ** 53) - 1"), site));
    }
    Ok(integer as u64)
}

/// Copies the first `count` bytes of `from`, or all of it if it is shorter, to the start of `to`.
fn copy_bytes(from: &ArrayBuffer, to: &ArrayBuffer, count: usize) -> Result<(), buffers::Error> {
    let count = count.min(from.byte_length());
    if count == 0 {
        return Ok(());
    }
    let source = TypedArray::new(from, ElementType::Uint8, 0, Some(count))?;
    let target = TypedArray::new(to, ElementType::Uint8, 0, Some(count))?;
    let bytes = source
        .raw_bytes(0, count)
        .ok_or(buffers::TypeError::Detached)?;
    target.write_raw_bytes(0, &bytes)
}

// Shell constructors are mutable globals. Keep the intrinsic prototypes
// alive independently so a captured constructor still allocates correctly.
#[derive(Clone, Copy)]
pub(super) struct BufferPrototypes {
    buffer: Value,
    buffer_constructor: Value,
    shared_buffer: Value,
    shared_constructor: Value,
    data_view: Value,
    views: [Value; ElementType::ALL.len()],
    constructors: [Value; ElementType::ALL.len()],
}

impl BufferPrototypes {
    pub(super) fn roots(self) -> impl Iterator<Item = Value> {
        [
            self.buffer,
            self.buffer_constructor,
            self.shared_buffer,
            self.shared_constructor,
            self.data_view,
        ]
        .into_iter()
        .chain(self.views)
        .chain(self.constructors)
    }
}

impl Realm {
    pub(super) fn install_buffers(
        self: &Rc<Self>,
        roots: &super::prototypes::Prototypes,
    ) -> Result<BufferPrototypes, ObjError> {
        let define = |holder, name: &str, value, mutable| {
            self.space.define_own_property(
                holder,
                &name.into(),
                &Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable)),
            )
        };
        let install = |parent, name: &str, kind, prototype| {
            let constructor = self.dynamic_intrinsic(parent, name, kind)?;
            define(constructor, "prototype", prototype, false)?;
            define(prototype, "constructor", constructor, true)?;
            if kind != HostConstructor::TypedArray(None) {
                define(roots.global, name, constructor, true)?;
            }
            Ok::<_, ObjError>(constructor)
        };
        let function = roots.function_prototype;
        let buffer = self.space.new_object(Some(roots.object))?;
        let data_view = self.space.new_object(Some(roots.object))?;
        let constructor = install(
            function,
            "ArrayBuffer",
            HostConstructor::ArrayBuffer,
            buffer,
        )?;
        let buffer_constructor = constructor;
        self.install_species(constructor, function)?;
        self.install_buffer_methods(buffer, function, false)?;
        let is_view = self.dynamic_intrinsic(function, "isView", HostConstructor::IsView)?;
        define(constructor, "isView", is_view, true)?;
        // The members come before the constructor, as the engine lists them.
        self.install_data_view_members(data_view, function)?;
        let constructor = install(function, "DataView", HostConstructor::DataView, data_view)?;
        // JSC exposes the element size on this constructor, but not on
        // DataView.prototype or its instances.
        define(constructor, "BYTES_PER_ELEMENT", Value::int32(1), false)?;
        self.define_tag(buffer, "ArrayBuffer")?;
        self.define_tag(data_view, "DataView")?;
        let (shared_buffer, shared_constructor) = self.install_shared_buffer(roots)?;
        let shared = roots.typed_iterator_prototype;
        let base = install(
            function,
            "TypedArray",
            HostConstructor::TypedArray(None),
            shared,
        )?;
        self.install_species(base, function)?;
        self.install_view_getters(shared, function)?;
        for (name, method) in [
            ("from", BuiltinFrame::TypedFrom),
            ("of", BuiltinFrame::TypedOf),
        ] {
            let value = self.dynamic_intrinsic(function, name, HostConstructor::Builtin(method))?;
            define(base, name, value, true)?;
        }
        // Native methods run at the original call site, retaining the
        // expression text for diagnostics. Methods invoking user code
        // enter a resumable builtin frame instead.
        for name in VIEW_METHODS {
            use TypedMethod::*;
            let frame = BuiltinFrame::TypedPrototype(name, 0);
            let native = [
                Set,
                Fill,
                CopyWithin,
                At,
                Includes,
                IndexOf,
                LastIndexOf,
                Reverse,
                ToReversed,
                With,
            ]
            .into_iter()
            .find(|m| m.name() == name);
            let value = if let Some(method) = native {
                let id = self.space.new_object(Some(function))?;
                self.register_builtin(
                    id,
                    name,
                    frame.length(),
                    CollectionKind::Map,
                    CollectionFunction::TypedMethod(method),
                )?
            } else {
                self.dynamic_intrinsic(function, name, HostConstructor::Builtin(frame))?
            };
            // %TypedArray%.prototype.toString is %Array.prototype.toString%.
            let value = if name == "toString" {
                roots.array_to_string
            } else {
                value
            };
            define(shared, name, value, true)?;
        }
        let mut constructors = [Value::NULL; ElementType::ALL.len()];
        let mut views = [Value::NULL; ElementType::ALL.len()];
        for element in ElementType::ALL {
            let prototype = self.space.new_object(Some(shared))?;
            let name = format!("{}Array", element.name());
            let constructor = install(
                base,
                &name,
                HostConstructor::TypedArray(Some(element)),
                prototype,
            )?;
            for holder in [prototype, constructor] {
                define(
                    holder,
                    "BYTES_PER_ELEMENT",
                    Value::int32(element.size() as i32),
                    false,
                )?;
            }
            if element == ElementType::Uint8 {
                use super::Uint8Function as F;
                for (holder, functions) in [
                    (constructor, &[F::FromBase64, F::FromHex][..]),
                    (
                        prototype,
                        &[F::SetFromBase64, F::SetFromHex, F::ToBase64, F::ToHex][..],
                    ),
                ] {
                    for &kind in functions {
                        let value = self.dynamic_intrinsic(
                            function,
                            kind.name(),
                            HostConstructor::Builtin(BuiltinFrame::Uint8(kind)),
                        )?;
                        define(holder, kind.name(), value, true)?;
                    }
                }
            }
            constructors[element as usize] = constructor;
            views[element as usize] = prototype;
        }
        Ok(BufferPrototypes {
            buffer,
            buffer_constructor,
            shared_buffer,
            shared_constructor,
            data_view,
            views,
            constructors,
        })
    }

    fn install_view_getters(
        self: &Rc<Self>,
        prototype: Value,
        function: Value,
    ) -> Result<(), ObjError> {
        for name in [
            "length",
            "byteLength",
            "byteOffset",
            "buffer",
            "[Symbol.toStringTag]",
        ] {
            let key = if name == "[Symbol.toStringTag]" {
                self.well_known_key(WellKnown::ToStringTag)?
            } else {
                name.into()
            };
            let weak = Rc::downgrade(self);
            let getter = self.space.new_function(
                Rc::new(move |_, call| {
                    let realm = weak.upgrade().ok_or(ObjError::NotAnObject)?;
                    let this = realm.load(call.this).map_err(|_| ObjError::NotAnObject)?;
                    let value = realm
                        .typed_getter(&this, name)
                        .ok_or(ObjError::TypeError(realm.typed_getter_brand_error(&this)))?;
                    realm.store(value).map_err(|_| ObjError::NotAnObject)
                }),
                vec![],
            )?;
            self.space.set_prototype_of(getter, Some(function))?;
            self.register_builtin(
                getter,
                &format!("get {name}"),
                0,
                CollectionKind::Map,
                CollectionFunction::TypedGetter(name),
            )?;
            self.space.define_own_property(
                prototype,
                &key,
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }
        Ok(())
    }

    /// The `get` and `set` methods and the `buffer`, `byteOffset` and
    /// `byteLength` accessors of `DataView.prototype`, in the order the engine
    /// lists them. A subclass can override them and a receiver of another
    /// kind is refused by them.
    fn install_data_view_members(
        self: &Rc<Self>,
        prototype: Value,
        function: Value,
    ) -> Result<(), ObjError> {
        for set in [false, true] {
            for element in ElementType::ALL {
                if element == ElementType::Uint8Clamped {
                    continue;
                }
                let name = format!("{}{}", if set { "set" } else { "get" }, element.name());
                let id = self.space.new_object(Some(function))?;
                let value = self.register_builtin(
                    id,
                    &name,
                    1 + u32::from(set),
                    CollectionKind::Map,
                    CollectionFunction::DataViewMethod(element, set),
                )?;
                self.space.define_own_property(
                    prototype,
                    &name.as_str().into(),
                    &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
                )?;
            }
        }
        for name in ["buffer", "byteOffset", "byteLength"] {
            let weak = Rc::downgrade(self);
            let getter = self.space.new_function(
                Rc::new(move |_, call| {
                    let realm = weak.upgrade().ok_or(ObjError::NotAnObject)?;
                    let this = realm.load(call.this).map_err(|_| ObjError::NotAnObject)?;
                    let value = realm
                        .data_view_getter(&this, name)
                        .map_err(ObjError::TypeError)?;
                    realm.store(value).map_err(|_| ObjError::NotAnObject)
                }),
                vec![],
            )?;
            self.space.set_prototype_of(getter, Some(function))?;
            self.register_builtin(
                getter,
                &format!("get {name}"),
                0,
                CollectionKind::Map,
                CollectionFunction::DataViewGetter(name),
            )?;
            self.space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
            )?;
        }
        Ok(())
    }

    /// What a `DataView.prototype` getter answers for `receiver`, or the
    /// message of the `TypeError` it throws.
    pub(super) fn data_view_getter(
        self: &Rc<Self>,
        receiver: &R,
        name: &str,
    ) -> Result<R, &'static str> {
        let object = receiver
            .object()
            .ok()
            .filter(|object| object.is_data_view())
            .ok_or(match name {
                "buffer" => "DataView.prototype.buffer expects |this| to be a DataView object",
                "byteLength" => {
                    "DataView.prototype.byteLength expects |this| to be a DataView object"
                }
                _ => "DataView.prototype.byteOffset expects |this| to be a DataView object",
            })?;
        let Some(Slot::DataView(view)) = object.typed_slot() else {
            return Err(OUT_OF_BOUNDS_VIEW);
        };
        Ok(match name {
            "buffer" => self
                .buffer_object_of(object.identity())
                .map_err(|_| OUT_OF_BOUNDS_VIEW)?,
            "byteLength" => number(view.byte_length().map_err(|_| OUT_OF_BOUNDS_VIEW)?),
            _ => number(view.byte_offset().map_err(|_| OUT_OF_BOUNDS_VIEW)?),
        })
    }

    /// JSC distinguishes a primitive receiver from an object that is simply
    /// not a view in the brand check of the shared typed getters.
    pub(super) fn typed_getter_brand_error(&self, receiver: &R) -> &'static str {
        if matches!(receiver, R::Object(_)) {
            "Receiver should be a typed array view"
        } else {
            "Receiver should be a typed array view but was not an object"
        }
    }

    pub(super) fn typed_getter(self: &Rc<Self>, receiver: &R, name: &str) -> Option<R> {
        let view = receiver.object().ok().and_then(ObjectRef::typed_array_view);
        if name == "[Symbol.toStringTag]" {
            return Some(match view {
                Some(v) => R::text(&format!("{}Array", v.element_type().name())),
                None => UNDEFINED,
            });
        }
        let view = view?;
        Some(match name {
            "length" => number(view.length()),
            "byteLength" => number(view.byte_length()),
            "byteOffset" => number(view.byte_offset()),
            "buffer" => self
                .buffer_object_of(receiver.object().ok()?.identity())
                .ok()?,
            _ => return None,
        })
    }

    fn edge_key(&self) -> PropertyKey {
        let symbol = self.typed.edge.get().unwrap_or_else(|| {
            let symbol = self.space.new_symbol();
            self.typed.edge.set(Some(symbol));
            symbol
        });
        PropertyKey::Symbol(symbol)
    }

    /// Reserves `bytes` of buffer storage, collecting first if the realm is
    /// at its limit. Returns false when the request cannot be met.
    pub(super) fn reserve(&self, bytes: usize) -> Result<bool, Error> {
        if bytes > MAX_BUFFER_BYTES {
            return Ok(false);
        }
        if self.typed.reserved.get() + bytes > MAX_LIVE_BYTES {
            self.space.vm().collect().map_err(|_| Error::Heap)?;
            self.prune();
        }
        let used = self.typed.reserved.get();
        if used + bytes > MAX_LIVE_BYTES {
            // A script that catches this and tries again gets a fresh look.
            self.typed.scanned.set(0);
            return Ok(false);
        }
        self.typed.reserved.set(used + bytes);
        Ok(true)
    }

    /// Gives back the storage a detached buffer held, which its slot no longer reserves.
    fn release_buffer(&self, id: Value) {
        let freed = match self.typed.slots.borrow_mut().get_mut(&id) {
            Some(Slot::Buffer { reserved, .. } | Slot::Sort { reserved, .. }) => {
                std::mem::take(reserved)
            }
            _ => 0,
        };
        self.unreserve(freed);
    }

    /// Adds `bytes`, which were reserved, to what the sort in the cell `id` gives back when it
    /// ends. Without such a sort they are given back at once.
    fn add_sort_reservation(&self, id: Value, bytes: usize) {
        match self.typed.slots.borrow_mut().get_mut(&id) {
            Some(Slot::Sort { reserved, .. }) => *reserved += bytes,
            _ => self.unreserve(bytes),
        }
    }

    pub(super) fn unreserve(&self, bytes: usize) {
        let used = self.typed.reserved.get().saturating_sub(bytes);
        self.typed.reserved.set(used);
        self.typed.scanned.set(self.typed.scanned.get().min(used));
    }

    /// Whether the interpreter should drop unreachable closure scopes before
    /// its next call. True once for each [`RECLAIM_STEP`] reserved above
    /// [`RECLAIM_FLOOR`].
    pub(crate) fn scopes_due(&self) -> bool {
        let used = self.typed.reserved.get();
        let due = used >= RECLAIM_FLOOR && used >= self.typed.scanned.get() + RECLAIM_STEP;
        if due {
            self.typed.scanned.set(used);
        }
        due
    }

    fn new_cell(self: &Rc<Self>, slot: Slot) -> Result<ObjectRef, Error> {
        self.collect()?;
        let roots = self.prototypes()?;
        let prototype = match (&slot, roots.buffers) {
            (Slot::View(view), Some(p)) => p.views[view.element_type() as usize],
            (Slot::View(_), None) => roots.typed_iterator_prototype,
            (Slot::Buffer { buffer, .. }, Some(p)) if buffer.is_shared() => p.shared_buffer,
            (Slot::Buffer { .. }, Some(p)) => p.buffer,
            (Slot::DataView(_), Some(p)) => p.data_view,
            _ => roots.object,
        };
        let id = self
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        let indexed = matches!(slot, Slot::View(_));
        self.typed.insert(id, slot);
        if indexed {
            // The elements are answered for in prototype chain walks of the object space.
            if !self.space.has_indexed_elements() {
                self.space
                    .install_indexed_elements(Rc::new(TypedElements(Rc::downgrade(self))));
            }
            self.space.mark_indexed(id).map_err(|_| Error::Heap)?;
        }
        self.root(id)
    }

    /// A buffer object over `buffer`, which has reserved `reserved` bytes.
    pub(super) fn new_buffer_object(
        self: &Rc<Self>,
        buffer: ArrayBuffer,
        reserved: usize,
    ) -> Result<ObjectRef, Error> {
        self.new_cell(Slot::Buffer { buffer, reserved })
            .inspect_err(|_| self.unreserve(reserved))
    }

    /// A view object over `buffer_object`.
    fn new_view_object(
        self: &Rc<Self>,
        buffer_object: &ObjectRef,
        view: TypedArray,
    ) -> Result<R, Error> {
        self.new_view_cell(buffer_object, Slot::View(view))
    }

    /// A view cell holding `slot`, with the hidden edge to `buffer_object`.
    pub(super) fn new_view_cell(
        self: &Rc<Self>,
        buffer_object: &ObjectRef,
        slot: Slot,
    ) -> Result<R, Error> {
        let object = self.new_cell(slot)?;
        let hidden = Descriptor::data(
            Some(buffer_object.0.id),
            Some(false),
            Some(false),
            Some(false),
        );
        self.space
            .define_own_property(object.0.id, &self.edge_key(), &hidden)
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(object))
    }

    pub(super) fn buffer_object_of(self: &Rc<Self>, view: Value) -> Result<R, Error> {
        let property = self
            .space
            .get_own_property(view, &self.edge_key())
            .map_err(|_| Error::Heap)?;
        let id = property
            .as_ref()
            .and_then(|p| p.value())
            .ok_or(Error::Heap)?;
        self.load(*id)
    }
}

/// The elements of the typed arrays of a realm, for the walks of its object space.
struct TypedElements(std::rc::Weak<Realm>);

impl crate::objects::IndexedElements for TypedElements {
    fn element(&self, object: Value, key: &PropertyKey) -> Result<Option<Option<Value>>, ObjError> {
        let Some(realm) = self.0.upgrade() else {
            return Err(ObjError::IndexedLimit);
        };
        let Some(Slot::View(view)) = realm.typed.get(object) else {
            return Ok(None);
        };
        let Some(number) = key.as_string().and_then(canonical_numeric) else {
            return Ok(None);
        };
        let Some(index) = valid_index(number, view.length()) else {
            return Ok(Some(None));
        };
        let value = realm
            .store(element_value(&view, index))
            .map_err(|_| ObjError::IndexedLimit)?;
        Ok(Some(Some(value)))
    }

    fn store(&self, object: Value, key: &PropertyKey, value: Value) -> Result<(), ObjError> {
        let Some(realm) = self.0.upgrade() else {
            return Err(ObjError::IndexedLimit);
        };
        let Some(index) = key
            .as_string()
            .and_then(canonical_numeric)
            .filter(|number| *number >= 0.0 && *number == number.trunc())
        else {
            return Ok(());
        };
        let value = realm.load(value).map_err(|_| ObjError::IndexedLimit)?;
        realm
            .typed_store_element(object, index as u64, &value)
            .map_err(|error| match error {
                Error::Unsupported { .. } => ObjError::ObjectToNumber,
                _ => ObjError::IndexedLimit,
            })
    }

    fn indices(&self, object: Value, limit: usize) -> Result<Vec<PropertyKey>, ObjError> {
        let Some(realm) = self.0.upgrade() else {
            return Err(ObjError::IndexedLimit);
        };
        let Some(Slot::View(view)) = realm.typed.get(object) else {
            return Ok(Vec::new());
        };
        let length = view.length();
        if length > limit {
            return Err(ObjError::IndexedLimit);
        }
        Ok((0..length)
            .map(|index| PropertyKey::from(index.to_string()))
            .collect())
    }
}

impl Realm {
    /// `[[Set]]` of a typed array for a canonical numeric key when the receiver is another
    /// object: an index that is not valid sets nothing and succeeds, and a valid one is defined
    /// on the receiver, as an element if the receiver is a typed array too. `None` leaves the
    /// ordinary path to answer.
    pub(super) fn typed_set_with_receiver(
        self: &Rc<Self>,
        id: Value,
        key: &PropertyKey,
        value: Value,
        receiver: Value,
    ) -> Result<Option<bool>, Error> {
        let Some(Slot::View(view)) = self.typed.get(id) else {
            return Ok(None);
        };
        let Some(number) = key.as_string().and_then(canonical_numeric) else {
            return Ok(None);
        };
        if valid_index(number, view.length()).is_none() {
            return Ok(Some(true));
        }
        if !matches!(self.typed.get(receiver), Some(Slot::View(_))) {
            return Ok(None);
        }
        let descriptor = crate::property::Descriptor::data(Some(value), None, None, None);
        Ok(self
            .typed_define(receiver, key, &descriptor)?
            .map(|outcome| outcome.is_ok()))
    }

    /// The checks of `[[DefineOwnProperty]]` of a typed array for a canonical numeric key,
    /// which no ordinary property of the object can hold, up to the value. `None` for any
    /// other object or key; else a rejection message or the view and the index to store at.
    fn typed_define_gate(
        &self,
        id: Value,
        key: &PropertyKey,
        descriptor: &crate::property::Descriptor<Value>,
    ) -> Option<Result<(TypedArray, u64), String>> {
        let Some(Slot::View(view)) = self.typed.get(id) else {
            return None;
        };
        let number = key.as_string().and_then(canonical_numeric)?;
        // An integer index of the 64-bit range, as the pinned engine reads one from a key.
        let integer = (number == number.trunc()
            && !(number == 0.0 && number.is_sign_negative())
            && (0.0..18446744073709551615.0).contains(&number))
        .then_some(number as u64);
        let Some(index) = integer else {
            return Some(Err(
                "Attempting to store canonical numeric string property on a typed array".into(),
            ));
        };
        let reject = |what: &str| {
            Some(Err(format!(
                "Attempting to store {what} property on a typed array at index: {index}"
            )))
        };
        if view.is_detached() {
            return Some(Err(OUT_OF_BOUNDS_VIEW.into()));
        }
        if view.is_out_of_bounds() || index >= view.length() as u64 {
            return reject("out-of-bounds");
        }
        if descriptor.is_accessor() {
            return reject("accessor");
        }
        if descriptor.configurable_state() == Some(false) {
            return reject("non-configurable");
        }
        if descriptor.enumerable_state() == Some(false) {
            return reject("non-enumerable");
        }
        if descriptor.writable_state() == Some(false) {
            return reject("non-writable");
        }
        Some(Ok((view, index)))
    }

    /// Store an already converted element, unless the conversion changed the view so that the
    /// index no longer names one.
    pub(super) fn typed_store_element(
        &self,
        id: Value,
        index: u64,
        value: &R,
    ) -> Result<(), Error> {
        let Some(Slot::View(view)) = self.typed.get(id) else {
            return Ok(());
        };
        // The conversion can run script, so the index is checked again when it is stored.
        if view.element_type().is_bigint() {
            let element = element_bigint(view.element_type(), value)?;
            if index < view.length() as u64 {
                view.set(index, element).map_err(|_| unsupported())?;
            }
        } else {
            let converted = element_number(value)?;
            if index < view.length() as u64 {
                view.set_number(index, converted)
                    .map_err(|_| unsupported())?;
            }
        }
        Ok(())
    }

    /// `[[DefineOwnProperty]]` of a typed array for a canonical numeric key. `None` for any
    /// other object or key. The answer is a rejection message or success, after the value of a
    /// data descriptor was stored.
    pub(super) fn typed_define(
        self: &Rc<Self>,
        id: Value,
        key: &PropertyKey,
        descriptor: &crate::property::Descriptor<Value>,
    ) -> Result<Option<Result<(), String>>, Error> {
        let Some(gate) = self.typed_define_gate(id, key, descriptor) else {
            return Ok(None);
        };
        let (_, index) = match gate {
            Ok(found) => found,
            Err(message) => return Ok(Some(Err(message))),
        };
        if let Some(&value) = descriptor.value() {
            let value = self.load(value)?;
            self.typed_store_element(id, index, &value)?;
        }
        Ok(Some(Ok(())))
    }

    /// Whether a define of `key` with `descriptor` would convert an object value in a typed
    /// array element, past every check that runs before the conversion.
    pub(super) fn typed_define_converts(
        self: &Rc<Self>,
        id: Value,
        key: &PropertyKey,
        descriptor: &crate::property::Descriptor<Value>,
    ) -> Result<bool, Error> {
        let Some(Ok(_)) = self.typed_define_gate(id, key, descriptor) else {
            return Ok(false);
        };
        Ok(match descriptor.value() {
            Some(&value) => matches!(self.load(value)?, R::Object(_)),
            None => false,
        })
    }
}

impl ObjectRef {
    pub(super) fn typed_slot(&self) -> Option<Slot> {
        let store = &self.0.realm.typed;
        if store.is_empty() {
            None
        } else {
            store.get(self.0.id)
        }
    }

    fn fixed_buffer(&self) -> Option<ArrayBuffer> {
        match self.typed_slot()? {
            Slot::Buffer { buffer, .. } => Some(buffer),
            _ => None,
        }
    }

    pub(crate) fn fixed_buffer_byte_length(&self) -> Option<usize> {
        self.fixed_buffer()?.fixed_byte_length()
    }

    pub(crate) fn copy_fixed_buffer_into(&self, offset: usize, dest: &mut [u8]) -> bool {
        self.fixed_buffer()
            .is_some_and(|b| b.copy_fixed_into(offset, dest))
    }

    /// Copy one fixed buffer for export, without exposing the realm's storage.
    pub(crate) fn fixed_buffer_bytes(&self) -> Option<Vec<u8>> {
        let Slot::Buffer { buffer, .. } = self.typed_slot()? else {
            return None;
        };
        // A memory's bytes are shared, which a copy cannot say.
        if buffer.is_shared() || buffer.is_resizable() || buffer.is_detached() || buffer.is_memory()
        {
            return None;
        }
        let bytes = TypedArray::new(&buffer, ElementType::Uint8, 0, None).ok()?;
        bytes.raw_bytes(0, bytes.byte_length())
    }

    /// A view's element layout and the private key of its buffer edge.
    /// Exporters follow that edge through own_data to preserve aliases.
    pub(crate) fn fixed_view_layout(&self) -> Option<(ElementType, usize, usize, PropertyKey)> {
        let Slot::View(view) = self.typed_slot()? else {
            return None;
        };
        if view.buffer().is_shared()
            || view.buffer().is_resizable()
            || view.buffer().is_memory()
            || view.is_detached()
        {
            return None;
        }
        Some((
            view.element_type(),
            view.byte_offset(),
            view.length(),
            self.0.realm.edge_key(),
        ))
    }

    /// Whether `[[PreventExtensions]]` of this typed array fails: a length-tracking view and any
    /// view of a resizable buffer that is not shared can change length, so it cannot be fixed.
    pub(crate) fn typed_cannot_prevent_extensions(&self) -> bool {
        matches!(
            self.typed_slot(),
            Some(Slot::View(view))
                if view.is_auto_length()
                    || (view.buffer().is_resizable() && !view.buffer().is_shared())
        )
    }

    /// Whether this typed array has an element, each of which is a configurable and writable
    /// own property that a freeze or seal has to turn non-configurable and so cannot.
    pub(crate) fn typed_has_elements(&self) -> bool {
        matches!(
            self.typed_slot(),
            Some(Slot::View(view)) if !view.is_detached() && !view.is_out_of_bounds() && view.length() > 0
        )
    }

    /// Whether this is an `ArrayBuffer` or a typed array.
    pub(crate) fn is_typed(&self) -> bool {
        self.typed_slot().is_some()
    }

    /// Whether `Reflect.set` of an object value under `key` will convert it for a typed
    /// array element, on the path from `self` with `receiver`.
    pub(super) fn reflect_set_converts(
        &self,
        key: &PropertyKey,
        receiver: &ObjectRef,
    ) -> Result<bool, Error> {
        let Some(number) = key.as_string().and_then(canonical_numeric) else {
            return Ok(false);
        };
        let mut current = self.clone();
        loop {
            if let Some(view) = current.typed_array_view() {
                if current.identity() == receiver.identity() {
                    return Ok(true);
                }
                return Ok(valid_index(number, view.length()).is_some()
                    && receiver
                        .typed_array_view()
                        .is_some_and(|view| valid_index(number, view.length()).is_some()));
            }
            // An own property answers before the chain; a proxy runs its trap.
            let realm = &self.0.realm;
            if current.is_proxy()
                || realm
                    .space
                    .get_own_property(current.identity(), key)
                    .map_err(|_| Error::Heap)?
                    .is_some()
            {
                return Ok(false);
            }
            let Some(prototype) = realm
                .space
                .get_prototype_of(current.identity())
                .map_err(|_| Error::Heap)?
            else {
                return Ok(false);
            };
            current = realm.root(prototype)?;
        }
    }

    /// Whether this is an `ArrayBuffer`.
    pub(crate) fn is_array_buffer(&self) -> bool {
        matches!(self.typed_slot(), Some(Slot::Buffer { .. }))
    }

    pub(crate) fn is_shared_buffer(&self) -> bool {
        matches!(self.typed_slot(), Some(Slot::Buffer { buffer,.. }) if buffer.is_shared())
    }

    /// Whether this is a numeric typed array view (not a buffer or `DataView`).
    pub(crate) fn is_typed_array(&self) -> bool {
        matches!(self.typed_slot(), Some(Slot::View(_)))
    }

    /// Whether this is exactly a `Uint8Array` view, as `dynamicDowncast<JSUint8Array>`
    /// asks of the hex methods' receiver.
    pub(crate) fn is_uint8_array(&self) -> bool {
        matches!(
            self.typed_slot(),
            Some(Slot::View(view)) if view.element_type() == ElementType::Uint8
        )
    }

    /// A copy of this numeric typed array's view slots, or `None` for any other
    /// object.
    pub(super) fn typed_array_view(&self) -> Option<TypedArray> {
        match self.typed_slot() {
            Some(Slot::View(view)) => Some(view),
            _ => None,
        }
    }

    /// Whether a script assignment to `self[key]` must first convert an
    /// object `value` through ToNumber or ToBigInt. Named keys are ordinary
    /// properties and keep the object unchanged.
    pub(crate) fn typed_element_needs_conversion(&self, key: &PropertyKey, value: &R) -> bool {
        self.is_typed_array()
            && matches!(value, R::Object(_))
            && key
                .as_string()
                .is_some_and(|units| canonical_numeric(units).is_some())
    }

    /// Whether a canonical numeric key names a live element of this typed
    /// array. `None` for a non-typed object or a non-numeric key.
    pub(super) fn typed_index_enumerable(&self, key: &[u16]) -> Option<bool> {
        let view = self.typed_array_view()?;
        let number = canonical_numeric(key)?;
        Some(valid_index(number, view.length()).is_some())
    }

    /// Whether this is a numeric typed array whose buffer is attached and in
    /// bounds, so its prototype methods can run without a validation throw.
    pub(crate) fn typed_array_is_valid(&self) -> bool {
        matches!(
            self.typed_slot(),
            Some(Slot::View(view)) if !view.is_detached() && !view.is_out_of_bounds()
        )
    }

    /// The live element count of a numeric typed array, or `None` for any other
    /// object. A detached or out-of-bounds view has no enumerable indices.
    pub(crate) fn typed_array_length(&self) -> Option<u64> {
        let view = self.typed_array_view()?;
        if view.is_detached() || view.is_out_of_bounds() {
            Some(0)
        } else {
            Some(view.length() as u64)
        }
    }

    /// One element of a typed array. The caller has checked the index.
    pub(super) fn typed_array_element(&self, index: u64) -> Result<R, Error> {
        let view = self.typed_array_view().ok_or(Error::Property)?;
        Ok(element_value(&view, index))
    }

    /// Whether this is a typed array or a `DataView`, as `ArrayBuffer.isView` asks.
    pub(crate) fn is_typed_view(&self) -> bool {
        matches!(self.typed_slot(), Some(Slot::View(_) | Slot::DataView(_)))
    }

    /// Whether this is a `DataView`.
    pub(crate) fn is_data_view(&self) -> bool {
        matches!(self.typed_slot(), Some(Slot::DataView(_)))
    }

    /// The string conversion of the object, `ToString`, without a size limit: the
    /// joined elements of a view, or `[object ArrayBuffer]`.
    pub(super) fn typed_join(&self) -> Option<String> {
        Some(match self.typed_slot()? {
            Slot::Buffer { buffer, .. } if buffer.is_shared() => {
                "[object SharedArrayBuffer]".to_owned()
            }
            Slot::Buffer { .. } => "[object ArrayBuffer]".to_owned(),
            Slot::DataView(_) => "[object DataView]".to_owned(),
            // A sort in progress is no object a script has.
            Slot::Sort { .. } => return None,
            Slot::View(view) => (0..view.length() as u64)
                .map(|index| match view.get(index) {
                    Some(buffers::Value::Number(n)) => crate::number_format::to_string(n),
                    Some(buffers::Value::BigInt64(value)) => value.to_string(),
                    Some(buffers::Value::BigUint64(value)) => value.to_string(),
                    None => String::new(),
                })
                .collect::<Vec<_>>()
                .join(","),
        })
    }

    /// Whether this is a typed array whose string form is the engine's own: no own
    /// `toString`, `join`, `valueOf` or `Symbol.toPrimitive`, and the intrinsic
    /// prototype of its element type, so no hook can run when it converts.
    pub(crate) fn has_intrinsic_string_form(&self) -> Result<bool, Error> {
        let Some(Slot::View(view)) = self.typed_slot() else {
            return Ok(false);
        };
        let realm = &self.0.realm;
        let Some(buffers) = &realm.prototypes()?.buffers else {
            return Ok(true);
        };
        let prototype = realm
            .space
            .get_prototype_of(self.0.id)
            .map_err(|_| Error::Heap)?;
        if prototype != Some(buffers.views[view.element_type() as usize]) {
            return Ok(false);
        }
        // The view, the prototype of its element type and the shared typed array prototype
        // are the places a conversion hook can be written; an `@@toPrimitive` anywhere on the
        // chain counts, since it takes precedence over the string methods.
        let shared = realm
            .space
            .get_prototype_of(prototype.ok_or(Error::Heap)?)
            .map_err(|_| Error::Heap)?;
        for holder in [Some(self.0.id), prototype, shared].into_iter().flatten() {
            for name in ["toString", "join", "valueOf"] {
                let key = PropertyKey::string(name.encode_utf16().collect::<Vec<_>>());
                match realm
                    .space
                    .get_own_property(holder, &key)
                    .map_err(|_| Error::Heap)?
                {
                    None => {}
                    // The shared prototype keeps the engine's own methods. Any other value
                    // there, or any property of the view or its element prototype, is a hook.
                    Some(crate::property::Property::Data { value, .. })
                        if Some(holder) == shared && name != "valueOf" =>
                    {
                        let native = (name == "toString"
                            && value == realm.prototypes()?.array_to_string)
                            || matches!(
                                realm.load(value)?,
                                R::Object(function) if matches!(
                                    function.host_constructor(),
                                    Some(HostConstructor::Builtin(BuiltinFrame::TypedPrototype(n, _)))
                                        if n == name
                                )
                            );
                        if !native {
                            return Ok(false);
                        }
                    }
                    Some(_) => return Ok(false),
                }
            }
        }
        Ok(!self.has_to_primitive()?)
    }

    /// The error of converting a view to a string or a number when its buffer was detached or
    /// shrunk below it: `join` validates the view first, so such a view has no string form. It
    /// is a conversion error like a symbol's, which every operator and builtin already reports
    /// as a TypeError.
    pub(crate) fn out_of_bounds_view_error(&self) -> Option<Error> {
        matches!(self.typed_slot(), Some(Slot::View(view)) if view.is_out_of_bounds())
            .then_some(Error::SymbolType(OUT_OF_BOUNDS_VIEW))
    }

    /// [`Self::typed_join`], failing where the result would be too long to be a string.
    pub(in crate::interpreter) fn typed_text(&self) -> Result<Option<String>, Error> {
        if let Some(error) = self.out_of_bounds_view_error() {
            return Err(error);
        }
        if self.typed_text_too_long() {
            return Err(Error::StringLimit);
        }
        Ok(self.typed_join())
    }

    /// Whether converting this object to a string would exceed the limit.
    pub(crate) fn typed_text_too_long(&self) -> bool {
        matches!(self.typed_slot(), Some(Slot::View(v)) if v.length() > MAX_STRING_ELEMENTS)
    }

    fn is_own(&self, key: &[u16]) -> Result<bool, Error> {
        self.0
            .realm
            .space
            .has_own_property(self.0.id, &PropertyKey::string(key))
            .map_err(|_| Error::Heap)
    }

    // Exposing the prototypes must not turn an unimplemented method into
    // an absent property. Ordinary expandos still use the property space.
    pub(super) fn check_buffer_prototype(&self, key: &[u16]) -> Result<(), Error> {
        let realm = &self.0.realm;
        let id = self.identity();
        for roots in realm.globals.roots.borrow().iter() {
            let Some(p) = &roots.buffers else { continue };
            if id != roots.typed_iterator_prototype
                && id != p.buffer
                && id != p.data_view
                && !p.views.contains(&id)
            {
                continue;
            }
            let Some(name) = name_of(key) else {
                return Ok(());
            };
            let name = name.as_str();
            let reserved = if id == p.buffer {
                BUFFER_METHODS.contains(&name) || BUFFER_READ_ONLY.contains(&name)
            } else {
                false
            };
            if reserved
                && id != p.buffer
                && !realm
                    .space
                    .has_property(id, &PropertyKey::string(key))
                    .map_err(|_| Error::Heap)?
            {
                return Err(unsupported());
            }
            break;
        }
        Ok(())
    }

    /// A read the typed object answers itself, or `None` for an ordinary lookup.
    pub(super) fn typed_get(&self, key: &[u16]) -> Result<Option<R>, Error> {
        let Some(slot) = self.typed_slot() else {
            return Ok(None);
        };
        let name = name_of(key);
        let name = name.as_deref();
        let value = match &slot {
            Slot::Sort { .. } => return Ok(None),
            Slot::View(view) => {
                if let Some(index) = canonical_numeric(key) {
                    return Ok(Some(match valid_index(index, view.length()) {
                        Some(index) => element_value(view, index),
                        None => Word::UNDEFINED.into(),
                    }));
                }
                // Shell views inherit real accessors, including when a
                // subclass overrides them or new.target supplies a new chain.
                if self.0.realm.prototypes()?.buffers.is_some() {
                    return self.typed_reserved(key, name, &VIEW_METHODS);
                }
                match name {
                    Some("length") => number(view.length()),
                    Some("byteLength") => number(view.byte_length()),
                    Some("byteOffset") => number(view.byte_offset()),
                    Some("BYTES_PER_ELEMENT") => number(view.element_type().size()),
                    Some("buffer") => self.0.realm.buffer_object_of(self.0.id)?,
                    _ => return self.typed_reserved(key, name, &VIEW_METHODS),
                }
            }
            Slot::DataView(view) => {
                // An own script property shadows the prototype accessor, as
                // Object.defineProperty just installed.
                if name.is_some_and(|n| DATA_VIEW_READ_ONLY.contains(&n))
                    && (self.0.realm.prototypes()?.buffers.is_some() || self.is_own(key)?)
                {
                    return Ok(None);
                }
                match name {
                    Some("byteLength") => number(self.data_view_bounds(view.byte_length())?),
                    Some("byteOffset") => number(self.data_view_bounds(view.byte_offset())?),
                    Some("buffer") => self.0.realm.buffer_object_of(self.0.id)?,
                    _ => return self.typed_reserved(key, name, &[]),
                }
            }
            Slot::Buffer { .. } if self.0.realm.prototypes()?.buffers.is_some() => return Ok(None),
            Slot::Buffer { buffer, .. } => match name {
                Some("byteLength") => number(buffer.byte_length()),
                Some("maxByteLength") => {
                    number(buffer.max_byte_length().unwrap_or(buffer.byte_length()))
                }
                Some("resizable") => Word::from_bool(buffer.is_resizable()).into(),
                Some("detached") => Word::from_bool(buffer.is_detached()).into(),
                _ => return self.typed_reserved(key, name, &BUFFER_METHODS),
            },
        };
        Ok(Some(value))
    }

    pub(crate) fn is_module_namespace(&self) -> bool {
        matches!(
            self.0.realm.space.is_module_namespace(self.identity()),
            Ok(true)
        )
    }

    pub(crate) fn has_typed_intrinsics(&self) -> bool {
        self.is_typed() && self.has_real_prototypes()
    }

    /// Whether this object's realm has real prototypes, so that a name it does
    /// not have is simply missing.
    pub(crate) fn has_real_prototypes(&self) -> bool {
        self.0.realm.prototypes().is_ok_and(|p| p.buffers.is_some())
    }

    pub(crate) fn has_view_intrinsics(&self) -> bool {
        self.is_typed_array() && self.0.realm.prototypes().is_ok_and(|p| p.buffers.is_some())
    }

    /// Whether this is a `DataView` of a realm whose prototype holds the real
    /// methods, so that a name it does not have is simply missing.
    pub(crate) fn has_real_data_view_members(&self) -> bool {
        self.is_data_view() && self.0.realm.prototypes().is_ok_and(|p| p.buffers.is_some())
    }

    // When the prototype chain has been replaced or a method deleted,
    // a missing real method must not fall through to a virtual builtin.
    pub(crate) fn concrete_view_method(&self, key: &R) -> bool {
        if self.is_array_buffer() && self.0.realm.prototypes().is_ok_and(|p| p.buffers.is_some()) {
            return key
                .as_utf16()
                .and_then(name_of)
                .is_some_and(|name| BUFFER_METHODS.contains(&name.as_str()));
        }
        if self.has_real_data_view_members() {
            return key
                .as_utf16()
                .and_then(name_of)
                .is_some_and(|name| is_data_view_method(&name));
        }
        // Every realm has the base64 and hex methods as functions.
        if self.is_uint8_array()
            && let Some(name) = key.as_utf16().and_then(name_of)
            && matches!(
                name.as_str(),
                "setFromHex" | "toHex" | "setFromBase64" | "toBase64"
            )
        {
            return true;
        }
        self.has_view_intrinsics()
            && key.as_utf16().is_some_and(|units| {
                units.len() <= 16
                    && VIEW_METHODS.contains(&String::from_utf16_lossy(units).as_str())
            })
    }

    /// Whether the script gave this object a property named like a method that
    /// this engine runs by name, which a call must then reach instead of the method.
    /// The virtual properties of a typed object do not count.
    pub(crate) fn defines_method(&self, name: &str) -> Result<bool, Error> {
        if self.is_typed() {
            self.is_own(&name.encode_utf16().collect::<Vec<_>>())
        } else {
            self.has(name.into())
        }
    }

    /// The result of a `DataView` accessor, which throws once the view's
    /// buffer has shrunk below it.
    fn data_view_bounds(&self, result: Result<usize, buffers::Error>) -> Result<usize, Error> {
        result.map_err(|_| {
            self.0.realm.refuse("TypeError", OUT_OF_BOUNDS_VIEW);
            Error::Property
        })
    }

    /// A name the prototypes define and the engine cannot run is refused,
    /// unless the script supplied a concrete property. Shell views can
    /// inherit overrides from the subclass prototype.
    fn typed_reserved(
        &self,
        key: &[u16],
        name: Option<&str>,
        methods: &[&str],
    ) -> Result<Option<R>, Error> {
        let reserved = name.is_some_and(|n| {
            SHARED_NAMES.contains(&n) || methods.contains(&n)
            // The DataView accessor names are prototype accessors, not own
            // properties: defining or reading one falls through to the
            // ordinary property space, as natively.
        }) && !(self.is_data_view()
            && name.is_some_and(|n| DATA_VIEW_READ_ONLY.contains(&n)));
        if (matches!(name, Some("constructor" | "toString"))
            || self.is_typed_array() && name.is_some_and(|n| VIEW_METHODS.contains(&n)))
            && self.0.realm.prototypes()?.buffers.is_some()
        {
            return Ok(None);
        }
        if reserved && !self.is_own(key)? {
            if (self.has_view_intrinsics()
                || self.is_data_view() && self.0.realm.prototypes()?.buffers.is_some())
                && self
                    .0
                    .realm
                    .space
                    .has_property(self.0.id, &PropertyKey::string(key))
                    .map_err(|_| Error::Heap)?
            {
                return Ok(None);
            }
            return Err(unsupported());
        }
        Ok(None)
    }

    /// The exception of a failed BigInt conversion, thrown from the write that made it, as an
    /// element write has no host call to report it. Other errors pass through.
    fn thrown(&self, error: Error) -> Error {
        let (kind, message) = match error {
            Error::BigIntType(message) => ("TypeError", message),
            Error::BigIntSyntax(message) => ("SyntaxError", message),
            Error::BigIntRange(message) => ("RangeError", message),
            other => return other,
        };
        self.0.realm.refuse(kind, message);
        Error::Property
    }

    /// A write the typed object answers itself. True when it was handled.
    pub(super) fn typed_put(
        &self,
        key: &PropertyKey,
        value: &R,
        strict: bool,
    ) -> Result<bool, Error> {
        let (Some(slot), Some(units)) = (self.typed_slot(), key.as_string()) else {
            return Ok(false);
        };
        if let Slot::View(view) = &slot
            && let Some(index) = canonical_numeric(units)
        {
            // The value converts first, even when the index turns out invalid.
            if view.element_type().is_bigint() {
                let element =
                    element_bigint(view.element_type(), value).map_err(|e| self.thrown(e))?;
                if let Some(index) = valid_index(index, view.length()) {
                    view.set(index, element).map_err(|_| unsupported())?;
                }
                return Ok(true);
            }
            let number = element_number(value).map_err(|e| self.thrown(e))?;
            if let Some(index) = valid_index(index, view.length()) {
                view.set_number(index, number).map_err(|_| unsupported())?;
            }
            return Ok(true);
        }
        let read_only: &[&str] = match slot {
            Slot::View(_) if self.0.realm.prototypes()?.buffers.is_some() => return Ok(false),
            Slot::View(_) => &VIEW_READ_ONLY,
            Slot::DataView(_) => &DATA_VIEW_READ_ONLY,
            Slot::Buffer { .. } if self.0.realm.prototypes()?.buffers.is_some() => {
                return Ok(false);
            }
            Slot::Buffer { .. } => &BUFFER_READ_ONLY,
            Slot::Sort { .. } => &[],
        };
        if name_of(units).is_some_and(|name| read_only.contains(&name.as_str())) {
            if strict {
                self.0
                    .realm
                    .refuse("TypeError", "Attempted to assign to readonly property.");
                return Err(Error::Property);
            }
            return Ok(true);
        }
        Ok(false)
    }

    /// `[[HasProperty]]` for the names a typed object answers itself.
    pub(super) fn typed_has(&self, key: &PropertyKey) -> Option<bool> {
        let (slot, units) = (self.typed_slot()?, key.as_string()?);
        let name = name_of(units);
        let name = name.as_deref();
        match slot {
            Slot::View(view) => {
                if let Some(index) = canonical_numeric(units) {
                    return Some(valid_index(index, view.length()).is_some());
                }
                if self.0.realm.prototypes().ok()?.buffers.is_some()
                    && name.is_some_and(|n| {
                        VIEW_READ_ONLY.contains(&n)
                            || n == "constructor"
                            || VIEW_METHODS.contains(&n)
                    })
                {
                    return None;
                }
                name.filter(|n| {
                    VIEW_READ_ONLY.contains(n)
                        || VIEW_METHODS.contains(n)
                        || SHARED_NAMES.contains(n)
                })
                .map(|_| true)
            }
            // The members of a shell DataView are real properties of its chain.
            Slot::DataView(_) if self.0.realm.prototypes().is_ok_and(|p| p.buffers.is_some()) => {
                name.filter(|n| SHARED_NAMES.contains(n)).map(|_| true)
            }
            Slot::DataView(_) => name
                .filter(|n| DATA_VIEW_READ_ONLY.contains(n) || SHARED_NAMES.contains(n))
                .map(|_| true),
            Slot::Buffer { .. } if self.0.realm.prototypes().is_ok_and(|p| p.buffers.is_some()) => {
                None
            }
            Slot::Buffer { .. } => name
                .filter(|n| {
                    BUFFER_READ_ONLY.contains(n)
                        || BUFFER_METHODS.contains(n)
                        || SHARED_NAMES.contains(n)
                })
                .map(|_| true),
            Slot::Sort { .. } => None,
        }
    }

    /// Whether `key` names an element of this typed array, which is an own, enumerable
    /// property that the property space does not hold. `None` for anything else.
    pub(crate) fn typed_own_element(&self, key: &PropertyKey) -> Option<bool> {
        let Some(Slot::View(view)) = self.typed_slot() else {
            return None;
        };
        let index = canonical_numeric(key.as_string()?)?;
        Some(valid_index(index, view.length()).is_some())
    }

    /// `[[Delete]]` of an element: a valid one cannot be deleted. The
    /// DataView accessors are prototype accessors, not own properties, so
    /// deleting their names reports true, as the pinned shell does.
    pub(super) fn typed_delete(&self, key: &PropertyKey) -> Option<bool> {
        // An own script property of a DataView (e.g. one Object.defineProperty
        // installed over "byteLength") is deleted by the ordinary path, which
        // honors its configurable flag; the bare accessor names are not own
        // properties and report true.
        if matches!(self.typed_slot(), Some(Slot::DataView(_)))
            && key
                .as_string()
                .and_then(name_of)
                .is_some_and(|name| DATA_VIEW_READ_ONLY.contains(&name.as_str()))
            && !self.is_own(key.as_string()?).unwrap_or(false)
        {
            return Some(true);
        }
        let Some(Slot::View(view)) = self.typed_slot() else {
            return None;
        };
        let index = canonical_numeric(key.as_string()?)?;
        Some(valid_index(index, view.length()).is_none())
    }
}

impl Runtime<'_> {
    fn buffer_error(&self, error: buffers::Error, site: Site<'_>) -> Error {
        match error {
            buffers::Error::Type(error) => self.throw_type_error(&error.to_string(), site),
            buffers::Error::Range(error) => self.throw_range_error(&error.to_string(), site),
        }
    }

    /// Checks a request for `bytes` of storage and reserves it.
    fn allocate(&self, bytes: u64, site: Site<'_>) -> Result<usize, Error> {
        if bytes > ADDRESSABLE_BYTES {
            return Err(self.throw_range_error("Out of memory", site));
        }
        let bytes = usize::try_from(bytes).map_err(|_| self.unsupported(site))?;
        if self.realm().reserve(bytes)? {
            Ok(bytes)
        } else {
            Err(self.unsupported(site))
        }
    }

    fn requires_new(&self, name: &str, construct: bool, site: Site<'_>) -> Result<(), Error> {
        if construct {
            return Ok(());
        }
        Err(self.throw_type_error(
            &format!("calling {name} constructor without new is invalid"),
            site,
        ))
    }

    /// `ArrayBuffer.prototype.resize(newLength)`.
    pub(crate) fn resize_array_buffer(
        &self,
        object: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(Slot::Buffer { buffer, .. }) = object.typed_slot() else {
            return Err(self.unsupported(site));
        };
        if buffer.is_shared() {
            return Err(self.throw_type_error("Receiver must be ArrayBuffer", site));
        }
        if !buffer.is_resizable() {
            let error = buffers::TypeError::NotResizable;
            return Err(self.throw_type_error(&error.to_string(), site));
        }
        let wanted = args.first().unwrap_or(&UNDEFINED);
        let length = to_index(self, "newLength", wanted, site)?;
        if buffer.is_detached() {
            let error = buffers::TypeError::ReceiverDetached;
            return Err(self.throw_type_error(&error.to_string(), site));
        }
        // The shared message omits the length that this one reports.
        let limit = buffer.max_byte_length().unwrap_or(0);
        let length = usize::try_from(length).unwrap_or(usize::MAX);
        if buffer.is_memory() {
            if length < buffer.byte_length() {
                return Err(self.throw_range_error("Cannot shrink WebAssembly memory", site));
            }
            if !length.is_multiple_of(65536) {
                return Err(self.throw_range_error(
                    &format!(
                        "WebAssembly memory cannot be resized to new byte length {length} because it is not a multiple of 65536"
                    ),
                    site,
                ));
            }
        }
        if length > limit {
            return Err(self.throw_range_error(
                &format!("ArrayBuffer resize failed with new byte length {length}"),
                site,
            ));
        }
        buffer.resize(length).map_err(|error| {
            // Every other refusal was checked above: the engine could grow
            // this memory and this one cannot hold it.
            if buffer.is_memory() {
                self.unsupported(site)
            } else {
                self.buffer_error(error, site)
            }
        })?;
        Ok(UNDEFINED)
    }

    /// `ArrayBuffer.prototype.transfer(newLength)` and `transferToFixedLength(newLength)`:
    /// a new buffer with the first bytes of this one, zeros after them, and this one detached.
    /// `newLength` is converted before the buffer is checked, and nothing is detached unless
    /// the new buffer was made, so a failed call leaves the buffer as it was.
    pub(crate) fn transfer_array_buffer(
        &self,
        object: &ObjectRef,
        args: &[R],
        fixed: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(Slot::Buffer { buffer, .. }) = object.typed_slot() else {
            return Err(self.unsupported(site));
        };
        if buffer.is_shared() {
            return Err(self.throw_type_error("Receiver must be ArrayBuffer", site));
        }
        // A WebAssembly.Memory buffer is refused before the length is looked at.
        if buffer.is_memory() {
            return Err(self.throw_type_error(
                "Receiver cannot be detached because it is WebAssembly.Memory",
                site,
            ));
        }
        let new_length = match args.first() {
            Some(wanted) if !wanted.as_scalar().is_some_and(Word::is_undefined) => {
                to_index(self, "newLength", wanted, site)?
            }
            _ => buffer.byte_length() as u64,
        };
        if buffer.is_detached() {
            let error = buffers::TypeError::ReceiverDetached;
            return Err(self.throw_type_error(&error.to_string(), site));
        }
        // A resizable buffer stays resizable with its maximum, unless the caller asks for a
        // fixed one.
        let max = buffer.max_byte_length().filter(|_| !fixed);
        if max.is_some_and(|max| new_length > max as u64) {
            return Err(self.throw_range_error(
                &format!("ArrayBuffer transfer failed with new byte length {new_length}"),
                site,
            ));
        }
        // A pinned buffer hands on a copy of fixed length, which then cannot
        // take the resizable shape this call keeps.
        if max.is_some() && buffer.is_pinned() {
            return Err(self.throw_range_error(
                &format!("ArrayBuffer resize failed with new byte length {new_length}"),
                site,
            ));
        }
        let reserved = self.allocate(max.map_or(new_length, |max| max as u64), site)?;
        let made = match max {
            None => Ok(ArrayBuffer::new(reserved)),
            Some(_) => ArrayBuffer::new_resizable(new_length as usize, reserved),
        };
        let moved = made
            .and_then(|made| copy_bytes(&buffer, &made, new_length as usize).map(|()| made))
            .map_err(|error| {
                self.realm().unreserve(reserved);
                self.buffer_error(error, site)
            })?;
        let fresh = self.realm().new_buffer_object(moved, reserved)?;
        buffer.detach();
        if buffer.is_detached() {
            self.realm().release_buffer(object.0.id);
        }
        Ok(R::Object(fresh))
    }

    /// The shell-only `transferArrayBuffer(buffer)` hook. It detaches the
    /// buffer and discards its contents, returning `undefined`. A SharedArrayBuffer,
    /// a WebAssembly.Memory buffer or an already detached buffer is a no-op.
    pub(crate) fn shell_transfer_array_buffer(
        &self,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(first) = args.first() else {
            return Err(self.throw_error("Error", "Not enough arguments", site));
        };
        let R::Object(object) = first else {
            return Err(self.throw_error("Error", "Expected an array buffer", site));
        };
        let Some(Slot::Buffer { buffer, .. }) = object.typed_slot() else {
            return Err(self.throw_error("Error", "Expected an array buffer", site));
        };
        if buffer.is_shared() || buffer.is_memory() || buffer.is_detached() {
            return Ok(UNDEFINED);
        }
        buffer.detach();
        object.0.realm.release_buffer(object.0.id);
        Ok(UNDEFINED)
    }

    /// `new ArrayBuffer(length, { maxByteLength })`.
    pub(crate) fn construct_array_buffer(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.requires_new("ArrayBuffer", construct, site)?;
        let mut length = 0;
        let mut max = None;
        if let Some(first) = args.first() {
            length = to_index(self, "length", first, site)?;
            if let Some(R::Object(options)) = args.get(1) {
                let wanted = options.get(&"maxByteLength".encode_utf16().collect::<Vec<_>>())?;
                if !wanted.as_scalar().is_some_and(Word::is_undefined) {
                    max = Some(to_index(self, "maxByteLength", &wanted, site)?);
                }
            }
        }
        if max.is_some_and(|max| max < length) {
            return Err(
                self.throw_range_error("ArrayBuffer length exceeds maxByteLength option", site)
            );
        }
        let reserved = self.allocate(max.unwrap_or(length), site)?;
        let buffer = match max {
            None => ArrayBuffer::new(reserved),
            Some(_) => ArrayBuffer::new_resizable(length as usize, reserved).map_err(|error| {
                self.realm().unreserve(reserved);
                self.buffer_error(error, site)
            })?,
        };
        self.realm()
            .new_buffer_object(buffer, reserved)
            .map(R::Object)
    }

    /// `new Int8Array(...)` and the other typed array constructors, the BigInt ones included.
    pub(crate) fn construct_typed_array(
        &self,
        element: ElementType,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let name = format!("{}Array", element.name());
        self.requires_new(&name, construct, site)?;
        let Some(first) = args.first() else {
            return self.fresh_view(element, 0, site);
        };
        let R::Object(source) = first else {
            let length = to_index(self, "length", first, site)?;
            return self.fresh_view(element, length, site);
        };
        match source.typed_slot() {
            Some(Slot::Buffer { buffer, .. }) => {
                self.view_over(element, source, &buffer, &args[1..], site)
            }
            Some(Slot::View(view)) => self.copy_of_view(element, &view, site),
            // A DataView is an object without a length, so it makes no elements.
            Some(Slot::DataView(_) | Slot::Sort { .. }) | None => {
                self.copy_of_list(element, source, site)
            }
        }
    }

    /// `new DataView(buffer, byteOffset, byteLength)`, checking its arguments in
    /// the order `constructDataViewImpl` does.
    /// The buffer a `DataView` constructor was given, or the engine's
    /// `TypeError` for anything that is not one.
    pub(super) fn data_view_source(
        &self,
        value: &R,
        site: Site<'_>,
    ) -> Result<(ObjectRef, ArrayBuffer), Error> {
        let not_a_buffer =
            || self.throw_type_error("Expected ArrayBuffer for the first argument.", site);
        let R::Object(object) = value else {
            return Err(not_a_buffer());
        };
        let Some(Slot::Buffer { buffer, .. }) = object.typed_slot() else {
            return Err(not_a_buffer());
        };
        Ok((object.clone(), buffer))
    }

    pub(crate) fn construct_data_view(
        &self,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.requires_new("DataView", construct, site)?;
        let Some(first) = args.first() else {
            return Err(
                self.throw_type_error("DataView constructor requires at least one argument.", site)
            );
        };
        let (object, buffer) = self.data_view_source(first, site)?;
        let object = &object;
        let mut offset = 0;
        if let Some(argument) = args.get(1) {
            offset = to_index(self, "byteOffset", argument, site)?;
        }
        if buffer.is_detached() {
            let error = buffers::TypeError::BufferAlreadyDetached;
            return Err(self.throw_type_error(&error.to_string(), site));
        }
        let buffer_length = buffer.byte_length() as u64;
        if offset > buffer_length {
            let error = buffers::RangeError::ByteOffsetExceedsBuffer;
            return Err(self.throw_range_error(&error.to_string(), site));
        }
        let mut length = None;
        if let Some(argument) = args.get(2)
            && !argument.as_scalar().is_some_and(Word::is_undefined)
        {
            let wanted = to_index(self, "byteLength", argument, site)?;
            if offset + wanted > buffer_length {
                let error = buffers::RangeError::LengthOutOfRangeOfBuffer;
                return Err(self.throw_range_error(&error.to_string(), site));
            }
            length = Some(wanted as usize);
        }
        let view = buffers::DataView::new(&buffer, offset as usize, length)
            .map_err(|error| self.buffer_error(error, site))?;
        self.realm().new_view_cell(object, Slot::DataView(view))
    }

    /// The steps of the `DataView` constructor a derived class or
    /// `Reflect.construct` runs in a frame, so that the conversions of the
    /// offset and the length and the read of `new.target.prototype` happen
    /// where the engine does them. The primitives arrive converted.
    pub(super) fn data_view_step(
        &self,
        step: DataViewStep,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        match step {
            DataViewStep::Buffer(count) => {
                if count == 0 {
                    return Err(self.throw_type_error(
                        "DataView constructor requires at least one argument.",
                        site,
                    ));
                }
                self.data_view_source(&args[0], site)?;
                Ok(UNDEFINED)
            }
            DataViewStep::Offset => {
                let (_, buffer) = self.data_view_source(&args[0], site)?;
                let offset = to_index(self, "byteOffset", &args[1], site)?;
                if buffer.is_detached() {
                    let error = buffers::TypeError::BufferAlreadyDetached;
                    return Err(self.throw_type_error(&error.to_string(), site));
                }
                // The length the later check compares with is the one the
                // offset was checked against, not what the hooks leave.
                let capacity = buffer.byte_length() as u64;
                if offset > capacity {
                    let error = buffers::RangeError::ByteOffsetExceedsBuffer;
                    return Err(self.throw_range_error(&error.to_string(), site));
                }
                Ok(Word::from_number_purified(capacity as f64).into())
            }
            DataViewStep::Length => {
                let [offset, length, capacity] = args else {
                    return Err(Error::Heap);
                };
                if length.as_scalar().is_some_and(Word::is_undefined) {
                    return Ok(UNDEFINED);
                }
                let offset = to_index(self, "byteOffset", offset, site)?;
                let wanted = to_index(self, "byteLength", length, site)?;
                let capacity = capacity.try_to_number()? as u64;
                if offset + wanted > capacity {
                    let error = buffers::RangeError::LengthOutOfRangeOfBuffer;
                    return Err(self.throw_range_error(&error.to_string(), site));
                }
                Ok(Word::from_number_purified(wanted as f64).into())
            }
            DataViewStep::Construct => {
                let [target, prototype, first, offset, length] = args else {
                    return Err(Error::Heap);
                };
                let parent = match prototype {
                    R::Object(object) => object.identity(),
                    _ => {
                        // Not an object: the prototype of the realm of
                        // `new.target`, as for the typed arrays.
                        let mut target = target.clone();
                        while target.object()?.is_proxy() {
                            target = self.realm.load(target.object()?.live_slots()?.0)?;
                        }
                        self.realm
                            .constructor_roots(&target)?
                            .buffers
                            .ok_or(Error::Heap)?
                            .data_view
                    }
                };
                let (object, buffer) = self.data_view_source(first, site)?;
                let offset = to_index(self, "byteOffset", offset, site)?;
                let length = if length.as_scalar().is_some_and(Word::is_undefined) {
                    None
                } else {
                    Some(to_index(self, "byteLength", length, site)?)
                };
                // What the prototype's getter did to the buffer is checked
                // last, as the engine does when it makes the view.
                if buffer.is_detached() {
                    let error = buffers::TypeError::BufferAlreadyDetached;
                    return Err(self.throw_type_error(&error.to_string(), site));
                }
                if length.is_some_and(|length| offset + length > buffer.byte_length() as u64) {
                    let error = buffers::RangeError::LengthOutOfRangeOfBuffer;
                    return Err(self.throw_range_error(&error.to_string(), site));
                }
                let view =
                    buffers::DataView::new(&buffer, offset as usize, length.map(|n| n as usize))
                        .map_err(|error| self.buffer_error(error, site))?;
                let result = self.realm().new_view_cell(&object, Slot::DataView(view))?;
                if !self
                    .realm
                    .space
                    .set_prototype_of(result.object()?.identity(), Some(parent))
                    .map_err(|_| Error::Heap)?
                {
                    return Err(Error::Heap);
                }
                Ok(result)
            }
        }
    }

    /// `DataView.prototype.get<Type>(byteOffset, littleEndian)` and
    /// `set<Type>(byteOffset, value, littleEndian)`: `args` follows the receiver.
    pub(crate) fn data_view_access(
        &self,
        element: ElementType,
        set: bool,
        receiver: &ObjectRef,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let Some(Slot::DataView(view)) = receiver.typed_slot() else {
            return Err(self.unsupported(site));
        };
        let arg = |index: usize| args.get(index).unwrap_or(&UNDEFINED);
        let offset = to_index(self, "byteOffset", arg(0), site)?;
        if !set {
            let little = element.size() > 1 && arg(1).truthy();
            return match view.get(element, offset, little) {
                Ok(value) => Ok(element_result(Some(value))),
                Err(error) => Err(self.buffer_error(error, site)),
            };
        }
        // The value converts before the endianness and before any bounds check.
        let value = if element.is_bigint() {
            element_bigint(element, arg(1))?
        } else {
            buffers::Value::Number(element_number(arg(1))?)
        };
        let little = element.size() > 1 && arg(2).truthy();
        view.set(element, offset, value, little)
            .map_err(|error| self.buffer_error(error, site))?;
        Ok(UNDEFINED)
    }

    /// A zeroed view of `length` elements over a buffer of its own.
    fn fresh_view(&self, element: ElementType, length: u64, site: Site<'_>) -> Result<R, Error> {
        let bytes = length.saturating_mul(element.size() as u64);
        let reserved = self.allocate(bytes, site)?;
        let buffer = ArrayBuffer::new(reserved);
        let view =
            TypedArray::new(&buffer, element, 0, Some(length as usize)).map_err(|error| {
                self.realm().unreserve(reserved);
                self.buffer_error(error, site)
            })?;
        let object = self.realm().new_buffer_object(buffer, reserved)?;
        self.realm().new_view_object(&object, view)
    }

    /// The `(buffer, byteOffset, length)` form.
    fn view_over(
        &self,
        element: ElementType,
        object: &ObjectRef,
        buffer: &ArrayBuffer,
        rest: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let mut offset = 0;
        if let Some(argument) = rest.first() {
            offset = to_index(self, "byteOffset", argument, site)?;
            check_alignment(self, element, offset, site)?;
        }
        let mut length = None;
        if let Some(argument) = rest.get(1)
            && !argument.as_scalar().is_some_and(Word::is_undefined)
        {
            length = Some(to_index(self, "length", argument, site)?);
        }
        let fits = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
        let view = TypedArray::new(buffer, element, fits(offset), length.map(fits))
            .map_err(|error| self.buffer_error(error, site))?;
        self.realm().new_view_object(object, view)
    }

    /// The typed array form: a copy over a fresh buffer.
    fn copy_of_view(
        &self,
        element: ElementType,
        source: &TypedArray,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let length = source.length() as u64;
        if source.is_out_of_bounds() {
            let error = buffers::TypeError::Detached;
            return Err(self.throw_type_error(&error.to_string(), site));
        }
        if source.element_type().is_bigint() != element.is_bigint() {
            return Err(self.throw_type_error(
                "Content types of source and new typed array are different",
                site,
            ));
        }
        let made = self.fresh_view(element, length, site)?;
        let R::Object(object) = &made else {
            return Err(Error::Heap);
        };
        if let Some(Slot::View(target)) = object.typed_slot() {
            target
                .set_from_typed_array(source, 0)
                .map_err(|error| self.buffer_error(error, site))?;
        }
        Ok(made)
    }

    /// The array and array-like forms: a copy of the elements.
    fn copy_of_list(
        &self,
        element: ElementType,
        source: &ObjectRef,
        site: Site<'_>,
    ) -> Result<R, Error> {
        // A collection or an iterator is read through its iterator, not its length, which
        // would make an empty array.
        if source.collection_kind().is_some()
            || source.is_collection_iterator()
            || source.is_array_iterator()
            || source.is_regexp_string_iterator()
        {
            return Err(self.unsupported(site));
        }
        // An iterable cannot be treated as array-like just because the
        // property lookup would otherwise produce a length of zero.
        use super::iteration::{ARRAY_VALUES, IteratorMethodState};
        match self
            .realm()
            .resolve_iterator(source.identity(), ARRAY_VALUES)?
        {
            IteratorMethodState::Absent | IteratorMethodState::Nullish => {}
            IteratorMethodState::Intrinsic if source.has_array_storage() => {}
            _ => return Err(self.unsupported(site)),
        }
        let length = list_length(source)?;
        let made = self.fresh_view(element, length, site)?;
        let R::Object(object) = &made else {
            return Err(Error::Heap);
        };
        let Some(Slot::View(target)) = object.typed_slot() else {
            return Err(Error::Heap);
        };
        for index in 0..length {
            let item = list_item(source, index)?;
            if element.is_bigint() {
                target
                    .set(index, element_bigint(element, &item)?)
                    .map_err(|error| self.buffer_error(error, site))?;
                continue;
            }
            let number = element_number(&item)?;
            target
                .set_number(index, number)
                .map_err(|error| self.buffer_error(error, site))?;
        }
        Ok(made)
    }
}

/// The length of an array or array-like object, as `ToLength` of its `length`.
fn list_length(source: &ObjectRef) -> Result<u64, Error> {
    if source.has_array_storage() {
        return Ok(u64::from(source.array_length()?));
    }
    let value = source.get(&"length".encode_utf16().collect::<Vec<_>>())?;
    let number = element_number(&value)?;
    Ok(if number.is_nan() || number <= 0.0 {
        0
    } else {
        number.trunc().min(buffers::MAX_SAFE_INTEGER as f64) as u64
    })
}

/// Element `index` of an array or array-like object.
fn list_item(source: &ObjectRef, index: u64) -> Result<R, Error> {
    if source.has_array_storage() {
        source.array_get(index as u32)
    } else {
        source.get(&index.to_string().encode_utf16().collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: Site<'static> = Site {
        offset: 0,
        text: &[],
    };

    fn count(value: f64) -> R {
        Word::from_number_purified(value).into()
    }

    // A view keeps its buffer cell alive through the hidden edge, and a dead buffer returns its
    // reservation and its slot after a collection, however many are made in between.
    #[test]
    fn dead_buffers_release_their_slots_and_reservations() {
        let realm = Rc::new(Realm::default());
        let runtime = Runtime::new(&realm);
        let view = runtime
            .construct_typed_array(ElementType::Uint8, &[count(16.0)], true, SITE)
            .unwrap();
        for _ in 0..4_000 {
            runtime
                .construct_array_buffer(&[count(1024.0 * 1024.0)], true, SITE)
                .unwrap();
        }
        assert!(realm.typed.reserved.get() <= MAX_LIVE_BYTES);
        realm.space.vm().collect().unwrap();
        realm.prune();
        // The view and the buffer only it refers to are all that is left.
        assert_eq!(realm.typed.len(), 2);
        assert_eq!(realm.typed.reserved.get(), 16);
        let R::Object(view) = view else { panic!() };
        view.put("0".into(), count(7.0), false, true).unwrap();
        let buffer = view
            .get(&"buffer".encode_utf16().collect::<Vec<_>>())
            .unwrap();
        assert!(buffer.object().unwrap().is_array_buffer());
        assert_eq!(
            view.typed_join().as_deref(),
            Some("7,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0")
        );
    }

    // A DataView reserves no storage of its own: its cell and slot go with the view, and the
    // buffer it holds stays reserved for exactly as long as a view of it is alive.
    #[test]
    fn dead_data_views_release_their_slots_and_keep_only_their_buffer() {
        let realm = Rc::new(Realm::default());
        let runtime = Runtime::new(&realm);
        let buffer = runtime
            .construct_array_buffer(&[count(64.0)], true, SITE)
            .unwrap();
        let reserved = realm.typed.reserved.get();
        assert_eq!(reserved, 64);
        let mut last = None;
        for offset in 0..2_000 {
            let view = runtime
                .construct_data_view(&[buffer.clone(), count(f64::from(offset % 32))], true, SITE)
                .unwrap();
            last = Some(view);
        }
        assert_eq!(realm.typed.reserved.get(), reserved);
        drop(buffer);
        realm.space.vm().collect().unwrap();
        realm.prune();
        // Only the last view and the buffer it alone keeps alive remain.
        assert_eq!(realm.typed.len(), 2);
        assert_eq!(realm.typed.reserved.get(), reserved);
        let R::Object(view) = last.unwrap() else {
            panic!()
        };
        assert!(view.is_data_view() && view.is_typed_view() && !view.is_array_buffer());
        assert_eq!(view.typed_join().as_deref(), Some("[object DataView]"));
        let buffer = view
            .get(&"buffer".encode_utf16().collect::<Vec<_>>())
            .unwrap();
        assert!(buffer.object().unwrap().is_array_buffer());
    }

    // A transfer reserves the new storage and returns the old at once, not at the next
    // collection, and a resizable buffer reserves its maximum, before and after.
    #[test]
    fn transfer_and_detach_return_storage_at_once() {
        let realm = Rc::new(Realm::default());
        let runtime = Runtime::new(&realm);
        let options = |max: f64| -> R {
            let object = realm.create(None).unwrap();
            let R::Object(handle) = &object else { panic!() };
            handle
                .put("maxByteLength".into(), count(max), false, true)
                .unwrap();
            object
        };
        let buffer = runtime
            .construct_array_buffer(&[count(1024.0)], true, SITE)
            .unwrap();
        let R::Object(handle) = &buffer else { panic!() };
        assert_eq!(realm.typed.reserved.get(), 1024);
        let moved = runtime
            .transfer_array_buffer(handle, &[count(4096.0)], false, SITE)
            .unwrap();
        // The old buffer is detached and holds nothing; only the new one is reserved.
        assert_eq!(realm.typed.reserved.get(), 4096);
        let R::Object(moved) = &moved else { panic!() };
        assert!(
            runtime
                .shell_transfer_array_buffer(&[R::Object(moved.clone())], SITE)
                .is_ok()
        );
        assert_eq!(realm.typed.reserved.get(), 0);
        // Detaching again is a no-op that gives nothing back twice.
        runtime
            .shell_transfer_array_buffer(&[R::Object(moved.clone())], SITE)
            .unwrap();
        assert_eq!(realm.typed.reserved.get(), 0);

        let growable = runtime
            .construct_array_buffer(&[count(8.0), options(65536.0)], true, SITE)
            .unwrap();
        let R::Object(growable) = &growable else {
            panic!()
        };
        assert_eq!(realm.typed.reserved.get(), 65536);
        let fixed = runtime
            .transfer_array_buffer(growable, &[count(16.0)], true, SITE)
            .unwrap();
        assert_eq!(realm.typed.reserved.get(), 16);
        let R::Object(fixed) = &fixed else { panic!() };
        let kept = runtime
            .transfer_array_buffer(fixed, &[], false, SITE)
            .unwrap();
        assert_eq!(realm.typed.reserved.get(), 16);
        drop(kept);
        realm.space.vm().collect().unwrap();
        realm.prune();
        // Cells that died hold nothing, however often the storage moved.
        assert_eq!(realm.typed.reserved.get(), 0);
    }

    // A failed construction leaves nothing reserved.
    #[test]
    fn failed_constructions_reserve_nothing() {
        let realm = Rc::new(Realm::default());
        let runtime = Runtime::new(&realm);
        let options = realm.create(None).unwrap();
        let R::Object(handle) = &options else {
            panic!()
        };
        handle
            .put("maxByteLength".into(), count(4.0), false, true)
            .unwrap();
        let result = runtime.construct_array_buffer(&[count(8.0), options], true, SITE);
        assert!(result.is_err());
        assert_eq!(realm.typed.reserved.get(), 0);
        let result = runtime.construct_typed_array(ElementType::Uint32, &[count(-1.0)], true, SITE);
        assert!(result.is_err());
        assert_eq!(realm.typed.reserved.get(), 0);
        assert_eq!(realm.typed.len(), 0);
    }

    // A request over either limit is refused without leaving a reservation behind.
    #[test]
    fn refused_requests_reserve_nothing() {
        let realm = Rc::new(Realm::default());
        let runtime = Runtime::new(&realm);
        for bytes in [MAX_BUFFER_BYTES as f64 + 1.0, 4e9] {
            let result = runtime.construct_array_buffer(&[count(bytes)], true, SITE);
            assert!(matches!(result, Err(Error::Unsupported { .. })), "{bytes}");
        }
        assert_eq!(realm.typed.reserved.get(), 0);
        assert_eq!(realm.typed.len(), 0);
        let held: Vec<R> = (0..MAX_LIVE_BYTES / MAX_BUFFER_BYTES)
            .map(|_| {
                runtime
                    .construct_array_buffer(&[count(MAX_BUFFER_BYTES as f64)], true, SITE)
                    .unwrap()
            })
            .collect();
        let result = runtime.construct_array_buffer(&[count(1.0)], true, SITE);
        assert!(matches!(result, Err(Error::Unsupported { .. })));
        assert_eq!(realm.typed.reserved.get(), MAX_LIVE_BYTES);
        drop(held);
        runtime
            .construct_array_buffer(&[count(1.0)], true, SITE)
            .unwrap();
    }
}
