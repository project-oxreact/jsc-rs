// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// JSObjectRef.h and JSObjectRef.cpp in WebKit Source/JavaScriptCore/API.
// See src/embedding/NOTICE for the original terms and paths.

use super::prototypes::{Field, Setter, legacy_name};
use super::{
    Chain, Entry, Failure, MAX_OBJECTS, MAX_PROPERTIES, MAX_UNITS, Object, OpaqueJSContext,
    Properties, Value, ValueBits, Values, fresh_id, register_immediate,
};
use crate::property::parse_array_index;
use std::{collections::HashSet, sync::Arc};

const READ_ONLY: u32 = 1 << 1;
const DONT_ENUM: u32 = 1 << 2;
const DONT_DELETE: u32 = 1 << 3;
// Private descriptor bit. Never accepted from JSPropertyAttributes.
const REGEXP_GETTER: u32 = 1 << 4;
pub(super) const LENGTH: &[u16] = &[108, 101, 110, 103, 116, 104]; // "length"

#[derive(Clone, Copy, Debug)]
pub(super) struct Slot {
    pub(super) id: usize,
    flags: u32,
}

impl Slot {
    pub(super) fn plain(id: usize) -> Self {
        Self { id, flags: 0 }
    }

    pub(super) fn frozen(id: usize) -> Self {
        Self {
            id,
            flags: READ_ONLY | DONT_DELETE,
        }
    }

    pub(super) fn last_index(id: usize, frozen: bool) -> Self {
        Self {
            id,
            flags: DONT_ENUM | DONT_DELETE | if frozen { READ_ONLY } else { 0 },
        }
    }

    pub(super) fn regexp_getter(id: usize) -> Self {
        Self {
            id,
            flags: READ_ONLY | DONT_ENUM | REGEXP_GETTER,
        }
    }

    pub(super) fn is_regexp_getter(self) -> bool {
        self.flags & REGEXP_GETTER != 0
    }

    pub(super) fn enumerable(self) -> bool {
        self.flags & DONT_ENUM == 0
    }
}

pub(super) fn data(entry: Option<&Entry>) -> Option<(bool, &Properties)> {
    let Value::Object(object) = &entry?.value else {
        return None;
    };
    match object.as_ref() {
        Object::Data {
            array, properties, ..
        } => Some((*array, properties)),
        Object::Boxed(_) => None,
    }
}

// The group's values lock serializes all edits. Readers that have already
// decoded a handle may briefly retain an older version of the same object.
pub(super) fn edit(values: &mut Values, id: usize) -> Option<&mut Properties> {
    let Value::Object(object) = &mut values.get_mut(&id)?.value else {
        return None;
    };
    match Arc::make_mut(object) {
        Object::Data { properties, .. } => Some(properties),
        Object::Boxed(_) => None,
    }
}

pub(super) fn payload_units(entry: Option<&Value>) -> usize {
    match entry {
        Some(Value::String(text)) => text.len(),
        Some(value) => value
            .as_bigint()
            .map_or(0, |n| n.bit_length().div_ceil(64) * 4),
        _ => 0,
    }
}

// A C null value means JS null. Stage the canonical token without registering
// it until every non-null input and the graph budget have been checked.
fn validated(values: &Values, id: usize) -> Result<usize, Failure> {
    if id == 0 {
        return Ok(ValueBits::NULL.raw() as usize);
    }
    values
        .contains_key(&id)
        .then_some(id)
        .ok_or(Failure::Unsupported)
}

// Edges are counted in both directions so a write through a child handle
// cannot bypass the parent graph's limits. Only IDs are retained.
pub(super) fn link(values: &mut Values, owner: usize, target: usize, add: bool) {
    if owner == target || data(values.get(&target)).is_none() {
        return;
    }
    for (a, b) in [(owner, target), (target, owner)] {
        if let Some(properties) = edit(values, a) {
            if add {
                *properties.links.entry(b).or_default() += 1;
            } else if let Some(count) = properties.links.get_mut(&b) {
                *count -= 1;
                if *count == 0 {
                    properties.links.remove(&b);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Cost {
    pub(super) objects: usize,
    pub(super) properties: usize,
    pub(super) units: usize,
}

impl Cost {
    // Check the proposed component before changing any visible property.
    // A replacement may disconnect the old target, unless another edge
    // still joins the same pair of nodes.
    pub(super) fn check(
        mut self,
        values: &Values,
        mut pending: Vec<usize>,
        removed: Option<(usize, usize)>,
    ) -> Result<(), Failure> {
        if self.properties > MAX_PROPERTIES || self.units > MAX_UNITS {
            return Err(Failure::Execution);
        }
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            let Some((_, props)) = data(values.get(&id)) else {
                continue;
            };
            if !seen.insert(id) {
                continue;
            }
            self.objects += 1;
            self.properties += props.lookup.len();
            self.units += props.units;
            if let Some((owner, target)) = removed
                && owner == id
            {
                self.units -= payload_units(values.get(&target).map(|e| &e.value));
            }
            if self.objects > MAX_OBJECTS
                || self.properties > MAX_PROPERTIES
                || self.units > MAX_UNITS
            {
                return Err(Failure::Execution);
            }
            for (&other, &count) in &props.links {
                if count == 1 && (removed == Some((id, other)) || removed == Some((other, id))) {
                    continue;
                }
                pending.push(other);
            }
        }
        Ok(())
    }
}

impl Properties {
    pub(super) fn add(&mut self, key: &[u16], slot: Slot) {
        let at = match parse_array_index(key) {
            Some(index) => self
                .ordered
                .partition_point(|k| parse_array_index(k).is_some_and(|i| i < index)),
            None => self.ordered.len(),
        };
        let key: Arc<[u16]> = key.into();
        self.units += key.len();
        self.ordered.insert(at, key.clone());
        self.lookup.insert(key, slot);
    }
}

pub(super) fn length(values: &Values, props: &Properties) -> Result<u32, Failure> {
    let slot = props.lookup.get(LENGTH).ok_or(Failure::Execution)?;
    match values.get(&slot.id).map(|e| &e.value) {
        Some(Value::Number(n)) => Ok(*n as u32),
        _ => Err(Failure::Execution),
    }
}

fn update_length(values: &mut Values, owner: usize, length: u32) -> Result<(), Failure> {
    let id = register_immediate(values, ValueBits::from_u32(length))?;
    let props = edit(values, owner).ok_or(Failure::Unsupported)?;
    props.lookup.get_mut(LENGTH).ok_or(Failure::Execution)?.id = id;
    Ok(())
}

fn resize(values: &mut Values, owner: usize, n: f64) -> Result<(), Failure> {
    let mut end = n as u32;
    if n != f64::from(end) {
        return Err(Failure::Execution);
    }
    let (_, props) = data(values.get(&owner)).ok_or(Failure::Unsupported)?;
    if end < length(values, props)? {
        // Delete highest indices first. The first non-configurable element
        // stops truncation and keeps the length one above that index.
        let mut removed = Vec::new();
        for key in props.ordered.iter().rev() {
            let Some(index) = parse_array_index(key) else {
                continue;
            };
            if index < end {
                break;
            }
            let slot = props.lookup.get(key).ok_or(Failure::Execution)?;
            if slot.flags & DONT_DELETE != 0 {
                end = index + 1;
                break;
            }
            removed.push((key.clone(), slot.id));
        }
        for (key, id) in removed {
            remove_slot(values, owner, &key, id)?;
        }
        let props = edit(values, owner).ok_or(Failure::Unsupported)?;
        props.ordered.retain(|key| props.lookup.contains_key(key));
    }
    update_length(values, owner, end)
}

fn remove_slot(
    values: &mut Values,
    owner: usize,
    key: &[u16],
    target: usize,
) -> Result<(), Failure> {
    let units = payload_units(values.get(&target).map(|e| &e.value));
    let props = edit(values, owner).ok_or(Failure::Unsupported)?;
    props.lookup.remove(key);
    props.units -= key.len() + units;
    link(values, owner, target, false);
    Ok(())
}

impl OpaqueJSContext {
    pub(in crate::embedding) fn make_object(
        &self,
        args: Option<&[usize]>,
    ) -> Result<usize, Failure> {
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let mut properties = self.prototypes.properties(args.is_some());
        let mut targets = Vec::new();
        if let Some(args) = args {
            if args.len() >= MAX_PROPERTIES {
                return Err(Failure::Execution);
            }
            for (i, &arg) in args.iter().enumerate() {
                let token = validated(&values, arg)?;
                properties.units += payload_units(values.get(&token).map(|e| &e.value));
                if properties.units > MAX_UNITS {
                    return Err(Failure::Execution);
                }
                properties.add(
                    &i.to_string().encode_utf16().collect::<Vec<_>>(),
                    Slot::plain(token),
                );
                targets.push(token);
            }
            Cost {
                objects: 1,
                properties: properties.lookup.len() + 1,
                units: properties.units + LENGTH.len(),
            }
            .check(&values, targets.clone(), None)?;
            if args.contains(&0) {
                register_immediate(&mut values, ValueBits::NULL)?;
            }
            let len = register_immediate(&mut values, ValueBits::from_u32(args.len() as u32))?;
            properties.add(LENGTH, Slot::plain(len));
        }
        let id = fresh_id().ok_or(Failure::Execution)?;
        let object = Object::Data {
            id,
            array: args.is_some(),
            properties,
        };
        values.insert(
            id,
            Entry {
                value: Value::Object(Arc::new(object)),
                protections: 0,
            },
        );
        for target in targets {
            link(&mut values, id, target, true);
        }
        Ok(id)
    }

    pub(in crate::embedding) fn set_property(
        &self,
        owner: usize,
        key: &[u16],
        input: usize,
        flags: u32,
    ) -> Result<(), Failure> {
        if flags & !(READ_ONLY | DONT_ENUM | DONT_DELETE) != 0 || key.len() > MAX_UNITS {
            return Err(Failure::Unsupported);
        }
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let null_input = input == 0;
        let value = validated(&values, input)?;
        let (array, props) = data(values.get(&owner)).ok_or(Failure::Unsupported)?;
        if let Some(field) = props.typed.as_ref().and_then(|t| t.key(key)) {
            return match field {
                super::typed::Key::Metadata(_) => Ok(()),
                super::typed::Key::Index(view, index) => view.write(&values, index, input),
            };
        }
        let old = props.lookup.get(key).copied();
        let flags = if old.is_none() {
            // Assignment to an inherited writable property creates a plain
            // own slot. Attributes only apply if HasProperty was false.
            match Chain::new(&values, Some(owner)).lookup(key)? {
                Some(Field::LegacyPrototype) => {
                    return self.change_prototype(&mut values, owner, input, Setter::Legacy);
                }
                Some(Field::Data(slot)) if slot.flags & READ_ONLY != 0 => return Ok(()),
                Some(Field::Data(_)) => 0,
                None => flags,
            }
        } else {
            flags
        };
        if props.frozen {
            return Ok(());
        }
        if array && key == LENGTH {
            let n = if null_input {
                0.0
            } else {
                super::date::number(&values, value)?
            };
            return resize(&mut values, owner, n);
        }
        if old.is_some_and(|s| s.flags & READ_ONLY != 0 || s.id == value) {
            return Ok(());
        }
        let old_units = payload_units(old.and_then(|s| values.get(&s.id)).map(|e| &e.value));
        let units = payload_units(values.get(&value).map(|e| &e.value));
        let growth = if array {
            let len = length(&values, props)?;
            parse_array_index(key).filter(|&i| i >= len)
        } else {
            None
        };
        let extra = Cost {
            properties: usize::from(old.is_none()),
            units: units + if old.is_none() { key.len() } else { 0 },
            ..Cost::default()
        };
        extra.check(&values, vec![value, owner], old.map(|s| (owner, s.id)))?;

        if null_input {
            register_immediate(&mut values, ValueBits::NULL)?;
        }
        let props = edit(&mut values, owner).ok_or(Failure::Unsupported)?;
        props.units = props.units - old_units + units;
        if let Some(slot) = props.lookup.get_mut(key) {
            // JSObjectSetProperty uses non-strict assignment for existing properties.
            slot.id = value;
        } else {
            props.add(key, Slot { id: value, flags });
        }
        if let Some(old) = old {
            link(&mut values, owner, old.id, false);
        }
        link(&mut values, owner, value, true);
        if let Some(index) = growth {
            update_length(&mut values, owner, index + 1)?;
        }
        Ok(())
    }

    pub(in crate::embedding) fn delete_property(
        &self,
        owner: usize,
        key: &[u16],
    ) -> Result<bool, Failure> {
        let mut values = self.values.lock().map_err(|_| Failure::Execution)?;
        let (array, props) = data(values.get(&owner)).ok_or(Failure::Unsupported)?;
        if let Some(field) = props.typed.as_ref().and_then(|t| t.key(key)) {
            return Ok(!matches!(field, super::typed::Key::Index(_, Some(_))));
        }
        let Some(slot) = props.lookup.get(key).copied() else {
            if props.legacy_proto && legacy_name(key) {
                edit(&mut values, owner)
                    .ok_or(Failure::Unsupported)?
                    .legacy_proto = false;
            }
            return Ok(true);
        };
        if (array && key == LENGTH) || slot.flags & DONT_DELETE != 0 {
            return Ok(false);
        }
        remove_slot(&mut values, owner, key, slot.id)?;
        edit(&mut values, owner)
            .ok_or(Failure::Unsupported)?
            .ordered
            .retain(|k| k.as_ref() != key);
        Ok(true)
    }
}
