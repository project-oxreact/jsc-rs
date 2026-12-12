// SPDX-License-Identifier: BSD-3-Clause
//! Insertion-ordered own property storage.

use super::Value;
use crate::property::{Property, PropertyKey};
use std::collections::HashMap;

/// Own properties in insertion order with O(1) lookup.
///
/// Deleting leaves a hole that is compacted away once holes outnumber live
/// entries, so positions (and therefore enumeration order) never depend on
/// when compaction happened.
#[derive(Default)]
pub(super) struct PropertyMap {
    slots: Vec<Option<(PropertyKey, Property<Value>)>>,
    index: HashMap<PropertyKey, usize>,
}

impl PropertyMap {
    pub(super) fn get(&self, key: &PropertyKey) -> Option<&Property<Value>> {
        let slot = *self.index.get(key)?;
        self.slots[slot].as_ref().map(|(_, property)| property)
    }

    /// Replaces an existing property in place or appends a new one.
    pub(super) fn insert(&mut self, key: PropertyKey, property: Property<Value>) {
        if let Some(&slot) = self.index.get(&key) {
            self.slots[slot] = Some((key, property));
        } else {
            self.index.insert(key.clone(), self.slots.len());
            self.slots.push(Some((key, property)));
        }
    }

    pub(super) fn remove(&mut self, key: &PropertyKey) -> Option<Property<Value>> {
        let slot = self.index.remove(key)?;
        let removed = self.slots[slot].take().map(|(_, property)| property);
        if self.slots.len() > 2 * self.index.len() + 8 {
            self.compact();
        }
        removed
    }

    fn compact(&mut self) {
        self.slots.retain(Option::is_some);
        for (position, slot) in self.slots.iter().enumerate() {
            if let Some((key, _)) = slot {
                self.index.insert(key.clone(), position);
            }
        }
    }

    /// Live entries in insertion order.
    pub(super) fn iter(&self) -> impl Iterator<Item = &(PropertyKey, Property<Value>)> {
        self.slots.iter().flatten()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.index.len()
    }

    pub(super) fn estimated_size(&self) -> usize {
        const HASH_ENTRY_OVERHEAD: usize = 3 * std::mem::size_of::<usize>();
        self.slots.capacity() * std::mem::size_of::<Option<(PropertyKey, Property<Value>)>>()
            + self.index.capacity()
                * (std::mem::size_of::<PropertyKey>()
                    + std::mem::size_of::<usize>()
                    + HASH_ENTRY_OVERHEAD)
    }
}
