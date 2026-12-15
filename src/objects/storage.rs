// SPDX-License-Identifier: BSD-3-Clause
//! Insertion-ordered own property storage.

use super::Value;
use crate::property::{Property, PropertyKey};
use std::collections::HashMap;

// Small records are common in JSON and literal construction. Searching a
// bounded set of slots avoids a second copy of each key and a hash table.
// Count holes towards the bound so delete/reinsert churn stays bounded too.
const LINEAR_SLOTS: usize = 8;

/// Own properties in insertion order with O(1) lookup by key or shape offset.
///
/// Deleting leaves a hole that is compacted away once holes outnumber live
/// entries, so positions (and therefore enumeration order) never depend on
/// when compaction happened. Shape offsets map into `slots` via `by_offset`,
/// which is updated alongside `index` on insertion, removal, and compaction.
#[derive(Default)]
pub(super) struct PropertyMap {
    slots: Vec<Option<(PropertyKey, Property<Value>, usize)>>,
    index: Option<HashMap<PropertyKey, usize>>,
    by_offset: Vec<Option<usize>>,
}

impl PropertyMap {
    fn position(&self, key: &PropertyKey) -> Option<usize> {
        if let Some(index) = &self.index {
            return index.get(key).copied();
        }
        self.slots.iter().position(|slot| {
            slot.as_ref()
                .is_some_and(|(existing, _, _)| existing == key)
        })
    }

    pub(super) fn get(&self, key: &PropertyKey) -> Option<&Property<Value>> {
        let slot = self.position(key)?;
        self.slots[slot].as_ref().map(|(_, property, _)| property)
    }

    pub(super) fn get_by_offset(&self, offset: usize) -> Option<&Property<Value>> {
        let slot = if self.by_offset.is_empty() {
            offset
        } else {
            (*self.by_offset.get(offset)?)?
        };
        self.slots
            .get(slot)?
            .as_ref()
            .map(|(_, property, _)| property)
    }

    /// Overwrites the value of an existing writable data property at `offset` in place.
    pub(super) fn write_data_by_offset(&mut self, offset: usize, new_value: Value) -> bool {
        let slot = if self.by_offset.is_empty() {
            offset
        } else {
            let Some(Some(slot)) = self.by_offset.get(offset).copied() else {
                return false;
            };
            slot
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

    fn materialize_by_offset(&mut self, prior_len: usize) {
        if self.by_offset.is_empty() && prior_len > 0 {
            self.by_offset = (0..prior_len).map(Some).collect();
        }
    }

    /// Replaces an existing property in place or appends a new one at shape `offset`.
    pub(super) fn insert_at(&mut self, key: PropertyKey, property: Property<Value>, offset: usize) {
        if let Some(slot) = self.position(&key) {
            if self.by_offset.is_empty() && offset == slot {
                self.slots[slot] = Some((key, property, offset));
                return;
            }
            let len = self.slots.len();
            self.materialize_by_offset(len);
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
            if slot == LINEAR_SLOTS && self.index.is_none() {
                let mut index = HashMap::with_capacity(slot + 1);
                for (position, entry) in self.slots.iter().enumerate() {
                    if let Some((name, _, _)) = entry {
                        index.insert(name.clone(), position);
                    }
                }
                self.index = Some(index);
            }
            if let Some(index) = &mut self.index {
                index.insert(key.clone(), slot);
            }
            self.slots.push(Some((key, property, offset)));
            if self.by_offset.is_empty() && offset == slot {
                return;
            }
            self.materialize_by_offset(slot);
            if self.by_offset.len() <= offset {
                self.by_offset.resize(offset + 1, None);
            }
            self.by_offset[offset] = Some(slot);
        }
    }

    /// Updates an existing property in place without changing its shape offset.
    pub(super) fn update_existing(&mut self, key: &PropertyKey, property: Property<Value>) {
        if let Some(slot) = self.position(key)
            && let Some((_, existing, _)) = &mut self.slots[slot]
        {
            *existing = property;
        }
    }

    /// A lazy property already owns a shape offset. Only the order of
    /// enumeration changes, even for a non-configurable accessor.
    pub(super) fn materialize(&mut self, key: &PropertyKey) {
        if let Some(position) = self.position(key) {
            let offset = self.slots[position].as_ref().unwrap().2;
            if let Some(property) = self.remove(key) {
                self.insert_at(key.clone(), property, offset);
            }
        }
    }

    pub(super) fn remove(&mut self, key: &PropertyKey) -> Option<Property<Value>> {
        let slot = match &mut self.index {
            Some(index) => index.remove(key)?,
            None => self.position(key)?,
        };
        let len = self.slots.len();
        self.materialize_by_offset(len);
        let (_, property, offset) = self.slots[slot].take()?;
        if let Some(entry) = self.by_offset.get_mut(offset) {
            *entry = None;
        }
        if self
            .index
            .as_ref()
            .is_some_and(|index| self.slots.len() > 2 * index.len() + LINEAR_SLOTS)
        {
            self.compact();
        }
        Some(property)
    }

    fn compact(&mut self) {
        self.slots.retain(Option::is_some);
        if self.slots.len() <= LINEAR_SLOTS {
            self.index = None;
        }
        self.by_offset.fill(None);
        for (position, slot) in self.slots.iter().enumerate() {
            if let Some((key, _, offset)) = slot {
                if let Some(index) = &mut self.index {
                    index.insert(key.clone(), position);
                }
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
        self.index
            .as_ref()
            .map_or_else(|| self.iter().count(), HashMap::len)
    }

    pub(super) fn estimated_size(&self) -> usize {
        const HASH_ENTRY_OVERHEAD: usize = 3 * std::mem::size_of::<usize>();
        self.slots.capacity() * std::mem::size_of::<Option<(PropertyKey, Property<Value>, usize)>>()
            + self.by_offset.capacity() * std::mem::size_of::<Option<usize>>()
            + self.index.as_ref().map_or(0, HashMap::capacity)
                * (std::mem::size_of::<PropertyKey>()
                    + std::mem::size_of::<usize>()
                    + HASH_ENTRY_OVERHEAD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(n: i32) -> Property<Value> {
        Property::Data {
            value: Value::int32(n),
            writable: true,
            enumerable: true,
            configurable: true,
        }
    }

    #[test]
    fn promotion_and_compaction_preserve_order_offsets_and_updates() {
        let key = |i| PropertyKey::from(format!("p{i}"));
        let mut map = PropertyMap::default();
        for i in 0..LINEAR_SLOTS {
            map.insert_at(key(i), data(i as i32), i * 2);
        }
        assert!(map.index.is_none());
        map.remove(&key(1)).unwrap();
        map.update_existing(&key(0), data(99));
        map.insert_at(key(1), data(11), 33);
        assert!(map.index.is_some());
        assert_eq!(map.get(&key(0)), Some(&data(99)));
        assert_eq!(map.get_by_offset(2), None);
        assert_eq!(map.get_by_offset(33), Some(&data(11)));
        assert_eq!(map.iter().last().unwrap().0, &key(1));
        for i in LINEAR_SLOTS..24 {
            map.insert_at(key(i), data(i as i32), i * 2 + 40);
        }
        for i in 2..24 {
            assert_eq!(map.remove(&key(i)), Some(data(i as i32)));
        }
        assert!(map.index.is_none());
        assert_eq!(map.len(), 2);
        assert!(map.write_data_by_offset(33, Value::int32(17)));
        assert_eq!(map.get(&key(1)), Some(&data(17)));
        map.insert_at(key(0), data(54), 5);
        assert_eq!(map.get_by_offset(0), None);
        assert_eq!(map.get_by_offset(5), Some(&data(54)));
        assert_eq!(
            map.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>(),
            [key(0), key(1)]
        );
    }
}
