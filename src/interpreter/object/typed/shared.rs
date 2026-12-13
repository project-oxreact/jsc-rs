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
    Construct { shared: bool },
    ByteLength { shared: bool },
    MaxByteLength { shared: bool },
    Resizable,
    Detached,
    Resize,
    Transfer { fixed: bool },
    Growable,
    Grow,
    Slice { shared: bool },
}

impl BufferMethod {
    pub(crate) fn length(self) -> u32 {
        match self {
            Self::Construct { .. } | Self::Grow | Self::Resize => 1,
            Self::Slice { .. } => 2,
            _ => 0,
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Construct { shared: true } => "SharedArrayBuffer",
            Self::Construct { shared: false } => "ArrayBuffer",
            Self::ByteLength { .. } => "get byteLength",
            Self::MaxByteLength { .. } => "get maxByteLength",
            Self::Growable => "get growable",
            Self::Grow => "grow",
            Self::Slice { .. } => "slice",
            Self::Resizable => "get resizable",
            Self::Detached => "get detached",
            Self::Resize => "resize",
            Self::Transfer { fixed: true } => "transferToFixedLength",
            Self::Transfer { fixed: false } => "transfer",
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
            Construct { shared: true }.name(),
            HostConstructor::SharedArrayBuffer,
        )?;
        let data = |value, mutable| {
            Descriptor::data(Some(value), Some(mutable), Some(false), Some(mutable))
        };
        self.space
            .define_own_property(ctor, &"prototype".into(), &data(prototype, false))?;
        self.install_species(ctor, function)?;
        self.install_buffer_methods(prototype, function, true)?;
        self.space
            .define_own_property(prototype, &"constructor".into(), &data(ctor, true))?;
        self.define_tag(prototype, Construct { shared: true }.name())?;
        self.space.define_own_property(
            roots.global,
            &Construct { shared: true }.name().into(),
            &data(ctor, true),
        )?;
        Ok((prototype, ctor))
    }

    pub(super) fn install_buffer_methods(
        self: &Rc<Self>,
        prototype: Value,
        function: Value,
        shared: bool,
    ) -> Result<(), ObjError> {
        use BufferMethod::*;
        let common = [Slice { shared }, ByteLength { shared }];
        let extra: &[BufferMethod] = if shared {
            &[Grow, Growable, MaxByteLength { shared }]
        } else {
            &[
                Resize,
                Resizable,
                MaxByteLength { shared },
                Transfer { fixed: false },
                Transfer { fixed: true },
                Detached,
            ]
        };
        for method in common.into_iter().chain(extra.iter().copied()) {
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
                (
                    name,
                    Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
                )
            };
            self.space
                .define_own_property(prototype, &key.into(), &desc)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum BufferOp {
    Length,
    Maximum,
    Construct(bool),
    Get(BufferMethod),
    CheckGrow,
    CheckOrdinary(BufferMethod),
    SliceLength(bool),
    Grow,
    DefaultConstructor(bool),
    CheckSpecies,
    Copy(bool),
}

impl Runtime<'_> {
    pub(super) fn buffer_op(&self, op: BufferOp, args: &[R], site: Site<'_>) -> Result<R, Error> {
        use BufferOp::*;
        let buffer_at = |i: usize| match args[i].object().ok()?.typed_slot()? {
            Slot::Buffer { buffer, .. } => Some(buffer),
            _ => None,
        };
        let receiver = |shared: bool| {
            buffer_at(0)
                .filter(|b| b.is_shared() == shared)
                .ok_or_else(|| {
                    self.throw_type_error(
                        if shared {
                            "Receiver must be SharedArrayBuffer"
                        } else {
                            "Receiver must be ArrayBuffer"
                        },
                        site,
                    )
                })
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
            Construct(shared) => {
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
                        let roots = self
                            .realm
                            .constructor_roots(&target)?
                            .buffers
                            .ok_or(Error::Heap)?;
                        if shared {
                            roots.shared_buffer
                        } else {
                            roots.buffer
                        }
                    }
                };
                let reserved = self.allocate(max.unwrap_or(length), site)?;
                let made = if shared {
                    ArrayBuffer::new_shared(length as usize, max.map(|_| reserved))
                } else if max.is_some() {
                    match ArrayBuffer::new_resizable(length as usize, reserved) {
                        Ok(buffer) => Some(buffer),
                        Err(error) => {
                            self.realm.unreserve(reserved);
                            return Err(self.buffer_error(error, site));
                        }
                    }
                } else {
                    Some(ArrayBuffer::new(reserved))
                };
                let Some(buffer) = made else {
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
            Get(method) => Ok(match method {
                BufferMethod::ByteLength { shared } => number(receiver(shared)?.byte_length()),
                BufferMethod::MaxByteLength { shared } => {
                    let b = receiver(shared)?;
                    number(b.max_byte_length().unwrap_or(b.byte_length()))
                }
                BufferMethod::Growable => {
                    Word::from_bool(receiver(true)?.max_byte_length().is_some()).into()
                }
                BufferMethod::Resizable => Word::from_bool(receiver(false)?.is_resizable()).into(),
                BufferMethod::Detached => Word::from_bool(receiver(false)?.is_detached()).into(),
                _ => return Err(Error::Heap),
            }),
            SliceLength(shared) => {
                let b = receiver(shared)?;
                if b.is_detached() {
                    return Err(self.throw_type_error("Receiver is detached", site));
                }
                Ok(number(b.byte_length()))
            }
            CheckOrdinary(method) => {
                let b = receiver(false)?;
                match method {
                    BufferMethod::Resize if !b.is_resizable() => {
                        Err(self.throw_type_error("ArrayBuffer is not resizable", site))
                    }
                    BufferMethod::Transfer { .. } if b.is_memory() => Err(self.throw_type_error(
                        "Receiver cannot be detached because it is WebAssembly.Memory",
                        site,
                    )),
                    _ => Ok(UNDEFINED),
                }
            }
            CheckGrow => {
                if receiver(true)?.max_byte_length().is_none() {
                    return Err(self.throw_type_error("SharedArrayBuffer is not growable", site));
                }
                Ok(UNDEFINED)
            }
            Grow => {
                let b = receiver(true)?;
                let n = to_index(self, "newLength", &args[1], site)?;
                if !usize::try_from(n).is_ok_and(|n| b.grow(n)) {
                    return Err(self.throw_range_error(
                        &format!("grow failed with new byte length {n}"),
                        site,
                    ));
                }
                Ok(UNDEFINED)
            }
            DefaultConstructor(shared) => {
                let p = self.realm.prototypes()?.buffers.ok_or(Error::Heap)?;
                self.realm.load(if shared {
                    p.shared_constructor
                } else {
                    p.buffer_constructor
                })
            }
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
            Copy(shared) => {
                let source = receiver(shared)?;
                let Some(dest) = buffer_at(1) else {
                    return Err(self.throw_type_error(
                        "Species construction does not create ArrayBuffer",
                        site,
                    ));
                };
                if !shared && dest.is_shared() {
                    return Err(self.throw_type_error(
                        "ArrayBuffer.prototype.slice creates SharedArrayBuffer",
                        site,
                    ));
                }
                if dest.is_detached() {
                    return Err(self.throw_type_error("Created ArrayBuffer is detached", site));
                }
                if shared && !dest.is_shared() {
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
                if source.is_detached() {
                    return Err(self.throw_type_error("Receiver is detached", site));
                }
                // A species hook can shrink an ordinary source. Leave the
                // unfilled tail of a custom destination unchanged.
                let available = count.min(source.byte_length().saturating_sub(start));
                if available != 0 && !source.copy_range_to(start, available, &dest) {
                    return Err(Error::Heap);
                }
                Ok(args[1].clone())
            }
        }
    }
}
