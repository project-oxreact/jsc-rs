// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust under BSD-3-Clause. Adapted from JavaScriptCore/runtime/JSArrayBufferPrototype.cpp.
/*
 * Copyright (C) 2013-2021 Apple Inc. All rights reserved.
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum BufferMethod {
    Construct,
    ByteLength,
    MaxByteLength,
    Growable,
    Grow,
    Slice,
}

impl BufferMethod {
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Construct | Self::Grow => 1,
            Self::Slice => 2,
            _ => 0,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Construct => "SharedArrayBuffer",
            Self::ByteLength => "get byteLength",
            Self::MaxByteLength => "get maxByteLength",
            Self::Growable => "get growable",
            Self::Grow => "grow",
            Self::Slice => "slice",
        }
    }
}

impl Realm {
    pub(super) fn install_shared_buffer(
        self: &Rc<Self>,
        roots: &super::super::prototypes::Prototypes,
    ) -> Result<(Value, Value), ObjError> {
        use BufferMethod::*;
        let prototype = self.space.new_object(Some(roots.object))?;
        let function = roots.function_prototype;
        let ctor = self.dynamic_intrinsic(
            function,
            Construct.name(),
            HostConstructor::SharedArrayBuffer,
        )?;
        let data = |value, mutable| {
            Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable))
        };
        self.space
            .define_own_property(ctor, &"prototype".into(), &data(prototype, false))?;
        self.install_species(ctor, function)?;
        for method in [Slice, ByteLength, Grow, Growable, MaxByteLength] {
            let name = method.name();
            let value = self.dynamic_intrinsic(
                function,
                name,
                HostConstructor::Builtin(BuiltinFrame::Buffer(method)),
            )?;
            let (key, desc) = if let Some(key) = name.strip_prefix("get ") {
                (
                    key,
                    Descriptor::accessor(Some(value), None, Some(false), Some(true)),
                )
            } else {
                (name, data(value, true))
            };
            self.space
                .define_own_property(prototype, &key.into(), &desc)?;
        }
        self.space
            .define_own_property(prototype, &"constructor".into(), &data(ctor, true))?;
        self.define_tag(prototype, Construct.name())?;
        self.space.define_own_property(
            roots.global,
            &Construct.name().into(),
            &data(ctor, true),
        )?;
        Ok((prototype, ctor))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum BufferOp {
    Length,
    Maximum,
    Construct,
    Get(BufferMethod),
    CheckGrow,
    Grow,
    DefaultConstructor,
    CheckSpecies,
    Copy,
}

impl Runtime<'_> {
    pub(super) fn buffer_op(&self, op: BufferOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        use BufferOp::*;
        let buffer_at = |i: usize| match args[i].object().ok()?.typed_slot()? {
            Slot::Buffer { buffer, .. } => Some(buffer),
            _ => None,
        };
        let receiver = || {
            buffer_at(0)
                .filter(ArrayBuffer::is_shared)
                .ok_or_else(|| self.throw_type_error("Receiver must be SharedArrayBuffer", site))
        };
        match op {
            Length => Ok(Word::from_number_purified(
                to_index(self, "length", &args[0], site)? as f64
            )
            .into()),
            Maximum => {
                let max = to_index(self, "maxByteLength", &args[1], site)?;
                if max < args[0].try_to_number()? as u64 {
                    return Err(self.throw_range_error(
                        "ArrayBuffer length exceeds maxByteLength option",
                        site,
                    ));
                }
                Ok(Word::from_number_purified(max as f64).into())
            }
            Construct => {
                let [length, maximum, target, prototype] = args else {
                    return Err(Error::Heap);
                };
                let length = length.try_to_number()? as u64;
                let max = if maximum.as_scalar().is_some_and(Word::is_undefined) {
                    None
                } else {
                    Some(maximum.try_to_number()? as u64)
                };
                let parent = match prototype {
                    R::Object(o) if o.is_proxy() => return Err(self.unsupported(site)),
                    R::Object(o) => o.identity(),
                    _ => {
                        let mut target = target.clone();
                        while target.object()?.is_proxy() {
                            target = self.realm.load(target.object()?.live_slots()?.0)?;
                        }
                        self.realm
                            .constructor_roots(&target)?
                            .buffers
                            .ok_or(Error::Heap)?
                            .shared_buffer
                    }
                };
                let reserved = self.allocate(max.unwrap_or(length), site)?;
                let Some(buffer) = ArrayBuffer::new_shared(length as usize, max.map(|_| reserved))
                else {
                    self.realm.unreserve(reserved);
                    return Err(Error::Heap);
                };
                let object = self.realm.new_buffer_object(buffer, reserved)?;
                if !self
                    .realm
                    .space
                    .set_prototype_of(object.identity(), Some(parent))
                    .map_err(|_| Error::Heap)?
                {
                    return Err(Error::Heap);
                }
                Ok(R::Object(object))
            }
            Get(method) => {
                let b = receiver()?;
                Ok(match method {
                    BufferMethod::ByteLength => number(b.byte_length()),
                    BufferMethod::MaxByteLength => {
                        number(b.max_byte_length().unwrap_or(b.byte_length()))
                    }
                    BufferMethod::Growable => Word::from_bool(b.max_byte_length().is_some()).into(),
                    _ => return Err(Error::Heap),
                })
            }
            CheckGrow => {
                if receiver()?.max_byte_length().is_none() {
                    return Err(self.throw_type_error("SharedArrayBuffer is not growable", site));
                }
                Ok(UNDEFINED)
            }
            Grow => {
                let b = receiver()?;
                let n = to_index(self, "newLength", &args[1], site)?;
                if !usize::try_from(n).is_ok_and(|n| b.grow(n)) {
                    return Err(self.throw_range_error(
                        &format!("grow failed with new byte length {n}"),
                        site,
                    ));
                }
                Ok(UNDEFINED)
            }
            DefaultConstructor => self.realm.load(
                self.realm
                    .prototypes()?
                    .buffers
                    .ok_or(Error::Heap)?
                    .shared_constructor,
            ),
            CheckSpecies => {
                if !matches!(&args[0],R::Object(o) if o.is_array_constructor())
                    && !self.array_factory_constructor(&args[0])?
                {
                    return Err(self.throw_type_error(
                        "Species construction did not get a valid constructor",
                        site,
                    ));
                }
                Ok(UNDEFINED)
            }
            Copy => {
                let source = receiver()?;
                let Some(dest) = buffer_at(1) else {
                    return Err(self.throw_type_error(
                        "Species construction does not create ArrayBuffer",
                        site,
                    ));
                };
                if !dest.is_shared() {
                    return Err(self.throw_type_error(
                        "SharedArrayBuffer.prototype.slice creates non-shared ArrayBuffer",
                        site,
                    ));
                }
                if args[0].object()?.identity() == args[1].object()?.identity() {
                    return Err(self.throw_type_error(
                        "Species construction returns same ArrayBuffer to a receiver",
                        site,
                    ));
                }
                let start = args[2].try_to_number()? as usize;
                let count = args[3].try_to_number()? as usize;
                if dest.byte_length() < count {
                    return Err(self.throw_type_error("Species construction returns ArrayBuffer which byteLength is less than requested",site));
                }
                if !source.copy_range_to(start, count, &dest) {
                    return Err(Error::Heap);
                }
                Ok(args[1].clone())
            }
        }
    }
}
