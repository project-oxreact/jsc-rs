// SPDX-License-Identifier: BSD-3-Clause
//! Insertion-ordered own property storage.

use super::Value;
use crate::property::{Property, PropertyKey};
use std::collections::HashMap;

/// Own properties in insertion order with O(1) lookup by key or shape offset.
///
/// Deleting leaves a hole that is compacted away once holes outnumber live
/// entries, so positions (and therefore enumeration order) never depend on
/// when compaction happened. Shape offsets map into `slots` via `by_offset`,
/// which is updated alongside `index` on insertion, removal, and compaction.
#[derive(Default)]
pub(super) struct PropertyMap {
    slots: Vec<Option<(PropertyKey, Property<Value>, usize)>>,
    index: HashMap<PropertyKey, usize>,
    by_offset: Vec<Option<usize>>,
}

impl PropertyMap {
    pub(super) fn get(&self, key: &PropertyKey) -> Option<&Property<Value>> {
        let slot = *self.index.get(key)?;
        self.slots[slot].as_ref().map(|(_, property, _)| property)
    }

    #[cfg(feature = "baseline-jit")]
    pub(super) fn get_by_offset(&self, offset: usize) -> Option<&Property<Value>> {
        let slot = (*self.by_offset.get(offset)?)?;
        self.slots
            .get(slot)?
            .as_ref()
            .map(|(_, property, _)| property)
    }

    /// Overwrites the value of an existing writable data property at `offset` in place.
    #[cfg(feature = "baseline-jit")]
    pub(super) fn write_data_by_offset(&mut self, offset: usize, new_value: Value) -> bool {
        let Some(Some(slot)) = self.by_offset.get(offset).copied() else {
            return false;
        };
        let Some(Some((
            _,
            Property::Data {
                value,
                writable: true,
                ..
            },
            _,
        ))) = self.slots.get_mut(slot)
        else {
            return false;
        };
        *value = new_value;
        true
    }

    /// Replaces an existing property in place or appends a new one at shape `offset`.
    pub(super) fn insert_at(&mut self, key: PropertyKey, property: Property<Value>, offset: usize) {
        if let Some(&slot) = self.index.get(&key) {
            if let Some((_, _, old_offset)) = self.slots[slot]
                && old_offset != offset
                && let Some(entry) = self.by_offset.get_mut(old_offset)
            {
                *entry = None;
            }
            self.slots[slot] = Some((key, property, offset));
            if self.by_offset.len() <= offset {
                self.by_offset.resize(offset + 1, None);
            }
            self.by_offset[offset] = Some(slot);
        } else {
            let slot = self.slots.len();
            self.index.insert(key.clone(), slot);
            self.slots.push(Some((key, property, offset)));
            if self.by_offset.len() <= offset {
                self.by_offset.resize(offset + 1, None);
            }
            self.by_offset[offset] = Some(slot);
        }
    }

    /// Updates an existing property in place without changing its shape offset.
    pub(super) fn update_existing(&mut self, key: &PropertyKey, property: Property<Value>) {
        if let Some(&slot) = self.index.get(key)
            && let Some((_, existing, _)) = &mut self.slots[slot]
        {
            *existing = property;
        }
    }

    pub(super) fn remove(&mut self, key: &PropertyKey) -> Option<Property<Value>> {
        let slot = self.index.remove(key)?;
        let (_, property, offset) = self.slots[slot].take()?;
        if let Some(entry) = self.by_offset.get_mut(offset) {
            *entry = None;
        }
        if self.slots.len() > 2 * self.index.len() + 8 {
            self.compact();
        }
        Some(property)
    }

    fn compact(&mut self) {
        self.slots.retain(Option::is_some);
        self.by_offset.fill(None);
        for (position, slot) in self.slots.iter().enumerate() {
            if let Some((key, _, offset)) = slot {
                self.index.insert(key.clone(), position);
                if self.by_offset.len() <= *offset {
                    self.by_offset.resize(*offset + 1, None);
                }
                self.by_offset[*offset] = Some(position);
            }
        }
    }

    /// Live entries in insertion order.
    pub(super) fn iter(&self) -> impl Iterator<Item = (&PropertyKey, &Property<Value>)> {
        self.slots
            .iter()
            .flatten()
            .map(|(key, property, _)| (key, property))
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.index.len()
    }

    pub(super) fn estimated_size(&self) -> usize {
        const HASH_ENTRY_OVERHEAD: usize = 3 * std::mem::size_of::<usize>();
        self.slots.capacity() * std::mem::size_of::<Option<(PropertyKey, Property<Value>, usize)>>()
            + self.by_offset.capacity() * std::mem::size_of::<Option<usize>>()
            + self.index.capacity()
                * (std::mem::size_of::<PropertyKey>()
                    + std::mem::size_of::<usize>()
                    + HASH_ENTRY_OVERHEAD)
    }
}
