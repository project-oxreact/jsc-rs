// SPDX-License-Identifier: BSD-3-Clause
//! Bounded, iterative agent messages. The sender's object IDs are used only
//! to intern edges. A receiver builds all identity-bearing shells before it
//! restores views and edges, including cycles and repeated references.

use super::super::{PropertyKey, Value};
use super::*;
use crate::buffers::{DataView, ElementType, TypedArray};
use crate::objects::CollectionKind;
use std::collections::HashMap;

pub(super) struct Graph {
    nodes: Vec<Node>,
    pub(super) cost: usize,
}

enum Node {
    Leaf(Payload),
    BigInt(Arc<crate::bigint::BigInt>),
    Buffer(Vec<u8>, Option<usize>),
    View(usize, Option<ElementType>, usize, Option<usize>),
    Object(Option<u32>, Vec<(Vec<u16>, usize)>),
    Collection(CollectionKind, Vec<(usize, usize)>),
    Date(f64),
    Regex(Vec<u16>, crate::regexp::Flags),
    Error(usize, Option<Arc<[u16]>>),
}

#[derive(Default)]
struct Encoder {
    seen: HashMap<Value, usize>,
    pending: Vec<R>,
    cost: usize,
}
impl Encoder {
    fn charge(&mut self, bytes: usize) -> Result<(), Error> {
        if bytes > MAX_TRANSFERRED - self.cost {
            return Err(Error::StringLimit);
        }
        self.cost += bytes;
        Ok(())
    }

    fn add(&mut self, value: R) -> Result<usize, Error> {
        self.charge(std::mem::size_of::<usize>())?;
        let i = self.pending.len();
        if let R::Object(obj) = &value {
            if let Some(&index) = self.seen.get(&obj.identity()) {
                return Ok(index);
            }
            self.seen.insert(obj.identity(), i);
        }
        self.charge(std::mem::size_of::<Node>())?;
        self.pending.push(value);
        Ok(i)
    }

    fn node(&mut self, runtime: &Runtime<'_>, value: &R, site: Site<'_>) -> Result<Node, Error> {
        let rejected = || runtime.throw_type_error("Value could not be cloned.", site);
        let obj = match value {
            R::BigInt(n) => return Ok(Node::BigInt(Arc::clone(n))),
            R::Symbol(_) | R::RegExp { .. } => return Err(rejected()),
            R::Object(obj) => obj,
            R::Scalar(w) if w.is_number() || w.is_boolean() || w.is_undefined_or_null() => {
                return Ok(Node::Leaf(Payload::Scalar(*w)));
            }
            R::String(_) | R::Rope(_) => {
                let text = value.try_string_units(MAX_TEXT)?;
                self.charge(text.len() * 2)?;
                return Ok(Node::Leaf(Payload::Text(Arc::from(text.as_ref()))));
            }
            _ => return Err(rejected()),
        };
        if obj.is_proxy() || obj.is_callable()? {
            return Err(rejected());
        }
        if let Some(module) = runtime.wasm_module_clone(value) {
            return Ok(Node::Leaf(Payload::Module(module)));
        }
        if let Some((memory, cost)) = runtime.wasm_memory_clone(value) {
            self.charge(cost)?;
            return Ok(Node::Leaf(Payload::Memory(memory, cost)));
        }
        if obj.is_wasm() {
            return Err(rejected());
        }
        let root = &obj.0;
        if let Some(slot) = obj.typed_slot() {
            return match slot {
                Slot::Buffer { buffer, .. } if !buffer.is_detached() => {
                    let max = buffer.max_byte_length();
                    let cost = max.unwrap_or_else(|| buffer.byte_length());
                    self.charge(cost)?;
                    if let Some(shared) = buffer.shared_backing() {
                        return Ok(Node::Leaf(Payload::Buffer(shared, cost)));
                    }
                    let view = TypedArray::new(&buffer, ElementType::Uint8, 0, None)
                        .map_err(|_| rejected())?;
                    Ok(Node::Buffer(
                        view.raw_bytes(0, view.byte_length()).ok_or_else(rejected)?,
                        max,
                    ))
                }
                Slot::View(view) if !view.is_detached() && !view.is_out_of_bounds() => {
                    let index = self.add(root.realm.buffer_object_of(root.id)?)?;
                    Ok(Node::View(
                        index,
                        Some(view.element_type()),
                        view.byte_offset_raw(),
                        (!view.is_auto_length()).then(|| view.length_raw()),
                    ))
                }
                Slot::DataView(view) if view.byte_length().is_ok() => {
                    let index = self.add(root.realm.buffer_object_of(root.id)?)?;
                    Ok(Node::View(
                        index,
                        None,
                        view.byte_offset_raw(),
                        (!view.is_auto_length()).then(|| view.byte_length_raw()),
                    ))
                }
                _ => Err(rejected()),
            };
        }
        if let Some(time) = obj.date_value() {
            return Ok(Node::Date(time));
        }
        if let Some((pattern, flags)) = obj.regex_parts() {
            self.charge(pattern.len() * 2)?;
            return Ok(Node::Regex(pattern, flags));
        }
        if obj.is_error() {
            let name = obj
                .get(&"name".encode_utf16().collect::<Vec<_>>())?
                .try_display(MAX_TEXT)?;
            let kind = super::super::error_kinds()
                .position(|n| n == name)
                .unwrap_or(0);
            let message = obj
                .own_data(&"message".into())
                .ok()
                .filter(|m| m.string_len().is_some())
                .map(|m| m.try_string_units(MAX_TEXT).map(|s| Arc::from(s.as_ref())))
                .transpose()?;
            return Ok(Node::Error(kind, message));
        }
        if let Some(kind) = obj.collection_kind() {
            let mut entries = Vec::new();
            for (key, value) in root
                .realm
                .space
                .collection_entries(root.id)
                .map_err(|_| Error::Heap)?
            {
                let key = self.add(root.realm.load(key)?)?;
                let value = if kind == CollectionKind::Set {
                    key
                } else {
                    self.add(root.realm.load(value)?)?
                };
                entries.push((key, value));
            }
            return Ok(Node::Collection(kind, entries));
        }
        let length = if obj.has_array_storage() {
            Some(obj.array_length()?)
        } else {
            None
        };
        let mut fields = Vec::new();
        for key in obj.own_keys()? {
            let Some(name) = key.as_string() else {
                continue;
            };
            let property = obj.own_data_property(&key).map_err(|_| rejected())?;
            if property.enumerable {
                self.charge(name.len() * 2)?;
                fields.push((name.to_vec(), self.add(property.value)?));
            }
        }
        Ok(Node::Object(length, fields))
    }
}

impl Graph {
    pub(super) fn encode(
        runtime: &Runtime<'_>,
        value: &R,
        site: Site<'_>,
    ) -> Result<Payload, Error> {
        let mut encoder = Encoder::default();
        encoder.add(value.clone())?;
        let mut nodes = Vec::new();
        while let Some(value) = encoder.pending.get(nodes.len()).cloned() {
            nodes.push(encoder.node(runtime, &value, site)?);
        }
        // Single leaves keep their existing transfer charges and avoid
        // allocating a second graph in the receiver.
        if nodes.len() == 1
            && matches!(nodes[0], Node::Leaf(_))
            && let Node::Leaf(payload) = nodes.swap_remove(0)
        {
            return Ok(payload);
        }
        Ok(Payload::Graph(Arc::new(Self {
            nodes,
            cost: encoder.cost,
        })))
    }

    pub(super) fn decode(&self, runtime: &Runtime<'_>, offset: usize) -> Result<R, Error> {
        let realm = runtime.realm();
        let mut values = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            values.push(match node {
                Node::Leaf(payload) => payload.clone().decode(runtime, offset)?,
                Node::BigInt(value) => R::BigInt(Arc::clone(value)),
                Node::Object(length, _) => realm.create(*length)?,
                Node::View(..) => Word::UNDEFINED.into(),
                Node::Collection(kind, _) => realm.create_collection(*kind)?,
                Node::Regex(pattern, flags) => realm.create_regex(pattern, *flags, offset)?,
                Node::Date(time) => {
                    let date = realm.create_with_prototype(realm.prototypes()?.date)?;
                    date.object()?.set_date_value(*time);
                    date
                }
                Node::Error(kind, message) => {
                    realm.error_object(*kind, message.clone().map(R::String), None)?
                }
                Node::Buffer(bytes, max) => {
                    let cost = max.unwrap_or(bytes.len());
                    if !realm.reserve(cost)? {
                        return Err(Error::StringLimit);
                    }
                    let result = (|| {
                        let buffer = match max {
                            Some(max) => ArrayBuffer::new_resizable(bytes.len(), *max)
                                .map_err(|_| Error::Heap)?,
                            None => ArrayBuffer::new(bytes.len()),
                        };
                        TypedArray::new(&buffer, ElementType::Uint8, 0, None)
                            .map_err(|_| Error::Heap)?
                            .write_raw_bytes(0, bytes)
                            .map_err(|_| Error::Heap)?;
                        Ok::<_, Error>(buffer)
                    })()
                    .inspect_err(|_| realm.unreserve(cost))?;
                    R::Object(realm.new_buffer_object(result, cost)?)
                }
            });
        }
        for (i, node) in self.nodes.iter().enumerate() {
            if let Node::View(index, element, start, len) = node {
                let object = values[*index].object()?;
                let Some(Slot::Buffer { buffer, .. }) = object.typed_slot() else {
                    return Err(Error::Heap);
                };
                let slot = match element {
                    Some(kind) => Slot::View(
                        TypedArray::new(&buffer, *kind, *start, *len).map_err(|_| Error::Heap)?,
                    ),
                    None => Slot::DataView(
                        DataView::new(&buffer, *start, *len).map_err(|_| Error::Heap)?,
                    ),
                };
                values[i] = realm.new_view_cell(object, slot)?;
            }
        }
        for (i, node) in self.nodes.iter().enumerate() {
            match node {
                Node::Object(_, fields) => {
                    let id = values[i].object()?.identity();
                    for (name, index) in fields {
                        let value = realm.store(values[*index].clone())?;
                        if !realm
                            .space
                            .create_data_property(id, &PropertyKey::from(name.clone()), value)
                            .map_err(|_| Error::Heap)?
                        {
                            return Err(Error::Heap);
                        }
                    }
                }
                Node::Collection(kind, entries) => {
                    for &(key, value) in entries {
                        let value = (*kind == CollectionKind::Map).then(|| &values[value]);
                        realm.collection_put(
                            values[i].object()?,
                            &values[key],
                            value,
                            Site { offset, text: &[] },
                        )?;
                    }
                }
                _ => {}
            }
        }
        Ok(values.swap_remove(0))
    }
}
