//! Ordered `Map` and `Set` storage and iteration.
//!
//! This module adapts the pure storage and iteration core of WebKit's
//! `JSMap`, `JSSet`, and ordered hash table implementation. It keeps the
//! observable behavior of `JSOrderedHashTableHelper` without a JavaScript VM,
//! garbage collector, or cell storage: keys are normalized with SameValueZero,
//! entries retain insertion order, updates keep their original position, and
//! deleting then reinserting a key moves it to the end.
//!
//! Iterators are live. They hold a stable handle to the table rather than a
//! snapshot and resolve each step against the current entries. Entries added
//! after the cursor are observed, deleted entries are skipped, and a `clear`
//! followed by new insertions lets an iterator continue with the new entries.
//! Once an iterator reports the end it stays closed, matching `JSMapIterator`
//! and `JSSetIterator`.
//!
//! The original table compacts entries during rehash and keeps obsolete
//! storage alive so iterators can translate their entry index. This port uses
//! monotonically increasing entry sequence numbers instead. Sequence order is
//! insertion order, so the same transition rules fall out of a range query and
//! no obsolete storage or unsafe pointer arithmetic is needed.
//!
//! Adapted from:
//! - `Source/WTF/wtf/OrderedHashTable.h`
//! - `Source/JavaScriptCore/runtime/JSOrderedHashTableHelper.h`
//! - `Source/JavaScriptCore/runtime/JSMap.cpp`
//! - `Source/JavaScriptCore/runtime/JSMap.h`
//! - `Source/JavaScriptCore/runtime/JSMapIterator.cpp`
//! - `Source/JavaScriptCore/runtime/JSMapIterator.h`
//! - `Source/JavaScriptCore/runtime/JSSet.cpp`
//! - `Source/JavaScriptCore/runtime/JSSet.h`
//! - `Source/JavaScriptCore/runtime/JSSetIterator.cpp`
//! - `Source/JavaScriptCore/runtime/JSSetIterator.h`
//! - `Source/JavaScriptCore/runtime/MapPrototype.cpp`
//! - `Source/JavaScriptCore/runtime/SetPrototype.cpp`
//! - `Source/JavaScriptCore/runtime/HashMapHelper.h`
//!
//! at WebKit revision 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b.
//!
//! ```text
//! Copyright (C) 2013-2021 Apple Inc. All rights reserved.
//! Copyright (C) 2013-2022 Apple Inc. All rights reserved.
//! Copyright (C) 2013-2024 Apple Inc. All rights reserved.
//! Copyright (C) 2024 Apple Inc. All rights reserved.
//! Copyright (C) 2026 Apple Inc. All rights reserved.
//!
//! Redistribution and use in source and binary forms, with or without
//! modification, are permitted provided that the following conditions
//! are met:
//! 1. Redistributions of source code must retain the above copyright
//!    notice, this list of conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright
//!    notice, this list of conditions and the following disclaimer in the
//!    documentation and/or other materials provided with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS''
//! AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
//! THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
//! PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS
//! BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
//! CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
//! SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
//! INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
//! CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
//! ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
//! THE POSSIBILITY OF SUCH DAMAGE.
//! ```
//!
//! Original portions of this module are available under the repository's
//! BSD-3-Clause `LICENSE`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// The key operations required by the ordered hash table.
///
/// Implementations must make [`MapKey::same_value_zero`] and
/// [`MapKey::hash_code`] agree: equal keys must have equal hash codes.
/// [`MapKey::normalized`] returns the canonical form stored in the table.
pub trait MapKey: Clone {
    /// Return the canonical form of this key.
    fn normalized(&self) -> Self;

    /// Compare two normalized keys using SameValueZero.
    fn same_value_zero(&self, other: &Self) -> bool;

    /// Return a hash code consistent with [`MapKey::same_value_zero`].
    fn hash_code(&self) -> u64;
}

/// A JavaScript Map key without JavaScript values.
///
/// Numbers use SameValueZero: NaN is canonical, -0 is normalized to +0, and
/// all other numbers compare by value. Strings compare by content. Objects and
/// symbols compare by their supplied identity, so two distinct ids never match
/// even when the corresponding JavaScript objects look alike.
#[derive(Clone, Debug)]
pub enum Key {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Symbol(u64),
    Object(u64),
}

impl Key {
    /// Create a string key.
    pub fn string(value: impl Into<String>) -> Self {
        Self::String(value.into())
    }

    fn number_bits(value: f64) -> u64 {
        if value.is_nan() {
            f64::NAN.to_bits()
        } else if value == 0.0 {
            0
        } else {
            value.to_bits()
        }
    }
}

impl MapKey for Key {
    fn normalized(&self) -> Self {
        match self {
            Self::Number(value) => Self::Number(if value.is_nan() {
                f64::NAN
            } else if *value == 0.0 {
                0.0
            } else {
                *value
            }),
            _ => self.clone(),
        }
    }

    fn same_value_zero(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => {
                if a.is_nan() || b.is_nan() {
                    a.is_nan() && b.is_nan()
                } else {
                    a == b
                }
            }
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Symbol(a), Self::Symbol(b)) | (Self::Object(a), Self::Object(b)) => a == b,
            _ => false,
        }
    }

    fn hash_code(&self) -> u64 {
        fn finish(tag: u8, bytes: impl IntoIterator<Item = u8>) -> u64 {
            let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ u64::from(tag);
            for byte in bytes {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            hash
        }

        match self {
            Self::Undefined => finish(0, []),
            Self::Null => finish(1, []),
            Self::Boolean(value) => finish(2, [u8::from(*value)]),
            Self::Number(value) => finish(3, Self::number_bits(*value).to_le_bytes()),
            Self::String(value) => finish(4, value.bytes()),
            Self::Symbol(id) => finish(5, id.to_le_bytes()),
            Self::Object(id) => finish(6, id.to_le_bytes()),
        }
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.same_value_zero(other)
    }
}

impl Eq for Key {}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash_code());
    }
}

/// A hash-map key wrapper that delegates equality and hashing to [`MapKey`].
struct KeySlot<K>(K);

impl<K: MapKey> PartialEq for KeySlot<K> {
    fn eq(&self, other: &Self) -> bool {
        self.0.same_value_zero(&other.0)
    }
}

impl<K: MapKey> Eq for KeySlot<K> {}

impl<K: MapKey> Hash for KeySlot<K> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.0.hash_code());
    }
}

struct Table<K, V> {
    index: HashMap<KeySlot<K>, u64>,
    entries: BTreeMap<u64, (K, V)>,
    next_sequence: u64,
}

impl<K, V> Default for Table<K, V> {
    fn default() -> Self {
        Self {
            index: HashMap::new(),
            entries: BTreeMap::new(),
            next_sequence: 0,
        }
    }
}

/// A live ordered-map iterator.
///
/// The iterator owns a handle to the table, so the map can be mutated between
/// calls to [`Iterator::next`]. It yields owned entries because the table is
/// held behind shared interior mutability.
pub struct Entries<K, V> {
    table: Rc<RefCell<Table<K, V>>>,
    cursor: Option<u64>,
    closed: bool,
}

impl<K: MapKey, V: Clone> Iterator for Entries<K, V> {
    type Item = (K, V);

    fn next(&mut self) -> Option<Self::Item> {
        if self.closed {
            return None;
        }

        let table = self.table.borrow();
        let next = match self.cursor {
            Some(sequence) => table.entries.range(sequence.saturating_add(1)..).next(),
            None => table.entries.first_key_value(),
        };

        match next {
            Some((&sequence, (key, value))) => {
                self.cursor = Some(sequence);
                Some((key.clone(), value.clone()))
            }
            None => {
                self.closed = true;
                None
            }
        }
    }
}

/// A live iterator over an ordered map's keys.
pub struct Keys<K, V> {
    entries: Entries<K, V>,
}

impl<K: MapKey, V: Clone> Iterator for Keys<K, V> {
    type Item = K;

    fn next(&mut self) -> Option<Self::Item> {
        self.entries.next().map(|(key, _)| key)
    }
}

/// A live iterator over an ordered map's values.
pub struct Values<K, V> {
    entries: Entries<K, V>,
}

impl<K: MapKey, V: Clone> Iterator for Values<K, V> {
    type Item = V;

    fn next(&mut self) -> Option<Self::Item> {
        self.entries.next().map(|(_, value)| value)
    }
}

/// A `Map`-style ordered hash map.
///
/// Mutations take `&mut self`, but iterators hold their own handle, so a live
/// iterator remains usable across insertion, deletion, and clearing.
pub struct OrderedHashMap<K: MapKey, V> {
    table: Rc<RefCell<Table<K, V>>>,
}

impl<K: MapKey, V> Default for OrderedHashMap<K, V> {
    fn default() -> Self {
        Self {
            table: Rc::new(RefCell::new(Table::default())),
        }
    }
}

impl<K: MapKey, V> OrderedHashMap<K, V> {
    /// Create an empty map.
    pub fn new() -> Self {
        Self::default()
    }

    // Charge the table once to its collection owner. Live cursors share
    // this storage. Hash control bytes and B-tree nodes are estimates.
    pub(crate) fn estimated_storage(&self) -> usize {
        let table = self.table.borrow();
        size_of::<Table<K, V>>()
            + 2 * size_of::<usize>()
            + table.index.capacity() * (size_of::<(KeySlot<K>, u64)>() + 1)
            + table.entries.len() * (size_of::<(u64, K, V)>() + 3 * size_of::<usize>())
    }

    /// Return the number of entries.
    pub fn size(&self) -> usize {
        self.table.borrow().entries.len()
    }

    /// Return whether the map has no entries.
    pub fn is_empty(&self) -> bool {
        self.size() == 0
    }

    fn sequence(&self, key: &K) -> Option<u64> {
        let key = key.normalized();
        self.table.borrow().index.get(&KeySlot(key)).copied()
    }

    /// Return whether a key is present.
    pub fn has(&self, key: &K) -> bool {
        self.sequence(key).is_some()
    }

    /// Insert or replace a value. Returns the previous value, if any.
    ///
    /// Replacing an existing key keeps its insertion position. Inserting a
    /// previously deleted key appends it after the current entries.
    pub fn set(&mut self, key: K, value: V) -> Option<V> {
        let key = key.normalized();
        let slot = KeySlot(key.clone());
        let mut table = self.table.borrow_mut();

        if let Some(sequence) = table.index.get(&slot).copied() {
            let entry = table
                .entries
                .get_mut(&sequence)
                .expect("index and entries must agree");
            return Some(std::mem::replace(&mut entry.1, value));
        }

        let sequence = table.next_sequence;
        table.next_sequence = sequence
            .checked_add(1)
            .expect("ordered map sequence exhausted");
        table.index.insert(slot, sequence);
        table.entries.insert(sequence, (key, value));
        None
    }

    /// Remove a key. Returns its value, if it was present.
    pub fn delete(&mut self, key: &K) -> Option<V> {
        let key = key.normalized();
        let mut table = self.table.borrow_mut();
        let sequence = table.index.remove(&KeySlot(key))?;
        table.entries.remove(&sequence).map(|(_, value)| value)
    }

    /// Remove every entry while keeping live iterators alive.
    ///
    /// Entries inserted after the clear have later sequence numbers and are
    /// visible to an iterator that has not yet reported the end.
    pub fn clear(&mut self) {
        let mut table = self.table.borrow_mut();
        table.index.clear();
        table.entries.clear();
    }

    /// Return a live iterator over key-value pairs in insertion order.
    pub fn entries(&self) -> Entries<K, V> {
        Entries {
            table: Rc::clone(&self.table),
            cursor: None,
            closed: false,
        }
    }

    /// Return a live iterator over keys in insertion order.
    pub fn keys(&self) -> Keys<K, V> {
        Keys {
            entries: self.entries(),
        }
    }

    /// Return a live iterator over values in insertion order.
    pub fn values(&self) -> Values<K, V> {
        Values {
            entries: self.entries(),
        }
    }
}

impl<K: MapKey, V: Clone> OrderedHashMap<K, V> {
    /// Look up a key and clone its value.
    pub fn get(&self, key: &K) -> Option<V> {
        let sequence = self.sequence(key)?;
        let table = self.table.borrow();
        table.entries.get(&sequence).map(|(_, value)| value.clone())
    }
}

/// A live ordered-set iterator yielding the same key for both pair positions.
pub struct SetEntries<K> {
    entries: Entries<K, ()>,
}

impl<K: MapKey> Iterator for SetEntries<K> {
    type Item = (K, K);

    fn next(&mut self) -> Option<Self::Item> {
        self.entries.next().map(|(key, ())| (key.clone(), key))
    }
}

/// A `Set`-style ordered hash set.
pub struct OrderedHashSet<K: MapKey> {
    map: OrderedHashMap<K, ()>,
}

impl<K: MapKey> Default for OrderedHashSet<K> {
    fn default() -> Self {
        Self {
            map: OrderedHashMap::new(),
        }
    }
}

impl<K: MapKey> OrderedHashSet<K> {
    /// Create an empty set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the number of keys.
    pub fn size(&self) -> usize {
        self.map.size()
    }

    /// Return whether the set has no keys.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// Return whether a key is present.
    pub fn has(&self, key: &K) -> bool {
        self.map.has(key)
    }

    /// Insert a key. Returns `true` if it was not already present.
    pub fn add(&mut self, key: K) -> bool {
        self.map.set(key, ()).is_none()
    }

    /// Remove a key. Returns `true` if it was present.
    pub fn delete(&mut self, key: &K) -> bool {
        self.map.delete(key).is_some()
    }

    /// Remove every key while keeping live iterators alive.
    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// Return a live iterator over keys in insertion order.
    pub fn values(&self) -> Keys<K, ()> {
        self.map.keys()
    }

    /// Return a live iterator over keys in insertion order (the alias used by
    /// `Set.prototype.keys`).
    pub fn keys(&self) -> Keys<K, ()> {
        self.map.keys()
    }

    /// Return a live iterator over `(key, key)` pairs.
    pub fn entries(&self) -> SetEntries<K> {
        SetEntries {
            entries: self.map.entries(),
        }
    }
}

/// A `Map`-style ordered hash map.
pub type Map<K, V> = OrderedHashMap<K, V>;

/// A `Set`-style ordered hash set.
pub type Set<K> = OrderedHashSet<K>;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn entries<K: MapKey, V: Clone>(map: &OrderedHashMap<K, V>) -> Vec<(K, V)> {
        map.entries().collect()
    }

    fn key(text: &str) -> Key {
        Key::String(text.into())
    }

    #[test]
    fn same_value_zero_normalizes_numbers() {
        assert_eq!(Key::Number(-0.0), Key::Number(0.0));
        assert_eq!(Key::Number(f64::NAN), Key::Number(f64::NAN));
        assert_ne!(Key::Number(1.0), Key::String("1".into()));

        let mut map = OrderedHashMap::new();
        map.set(Key::Number(f64::NAN), "nan");
        map.set(Key::Number(0.0), "zero");
        assert_eq!(map.size(), 2);
        assert_eq!(map.get(&Key::Number(f64::NAN)), Some("nan"));
        assert_eq!(map.get(&Key::Number(-0.0)), Some("zero"));
        assert_eq!(
            entries(&map),
            vec![(Key::Number(f64::NAN), "nan"), (Key::Number(0.0), "zero")]
        );
    }

    #[test]
    fn object_identity_is_distinct_from_content() {
        let mut map = OrderedHashMap::new();
        map.set(Key::Object(1), "first");
        map.set(Key::Object(2), "second");
        map.set(Key::string("1"), "string");
        assert_eq!(map.size(), 3);
        assert_eq!(map.get(&Key::Object(1)), Some("first"));
        assert_eq!(map.get(&Key::Object(2)), Some("second"));
        assert_eq!(map.get(&Key::string("1")), Some("string"));
    }

    #[test]
    fn delete_then_reinsert_moves_to_end() {
        let mut map = OrderedHashMap::new();
        map.set(key("a"), 1);
        map.set(key("b"), 2);
        map.set(key("c"), 3);
        assert_eq!(map.delete(&key("b")), Some(2));
        map.set(key("b"), 4);
        assert_eq!(
            entries(&map),
            vec![(key("a"), 1), (key("c"), 3), (key("b"), 4)]
        );
    }

    #[test]
    fn iterator_is_live_across_insert_delete_and_clear() {
        let mut map = OrderedHashMap::new();
        map.set(key("a"), 1);
        map.set(key("b"), 2);
        map.set(key("c"), 3);

        let mut iterator = map.entries();
        assert_eq!(iterator.next(), Some((key("a"), 1)));

        map.delete(&key("b"));
        map.set(key("b"), 20);
        assert_eq!(iterator.next(), Some((key("c"), 3)));
        assert_eq!(iterator.next(), Some((key("b"), 20)));

        map.clear();
        map.set(key("d"), 4);
        assert_eq!(iterator.next(), Some((key("d"), 4)));
        assert_eq!(iterator.next(), None);

        map.set(key("e"), 5);
        assert_eq!(iterator.next(), None);
    }

    #[test]
    fn empty_iterator_closes_before_later_insert() {
        let mut map = OrderedHashMap::new();
        let mut iterator = map.entries();
        assert_eq!(iterator.next(), None);
        map.set(key("a"), 1);
        assert_eq!(iterator.next(), None);

        let mut second = map.entries();
        assert_eq!(second.next(), Some((key("a"), 1)));
        assert_eq!(second.next(), None);
    }

    #[test]
    fn set_shares_map_ordering() {
        let mut set = OrderedHashSet::new();
        assert!(set.add(key("a")));
        assert!(!set.add(key("a")));
        assert!(set.add(key("b")));
        assert!(set.delete(&key("a")));
        assert!(set.add(key("a")));
        assert_eq!(set.values().collect::<Vec<_>>(), vec![key("b"), key("a")]);
        assert_eq!(
            set.entries().collect::<Vec<_>>(),
            vec![(key("b"), key("b")), (key("a"), key("a"))]
        );
    }

    #[test]
    #[ignore = "requires the NATIVE_JSC shell"]
    fn differential_map_and_set_against_native_jsc() {
        let jsc = PathBuf::from(std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC"));
        let ops = differential_operations();
        let expected = run_rust(&ops);
        let actual = run_jsc(&jsc, &ops);
        if expected != actual {
            let expected: Vec<_> = expected.lines().collect();
            let actual: Vec<_> = actual.lines().collect();
            let mismatch = expected
                .iter()
                .zip(&actual)
                .position(|(left, right)| left != right);
            match mismatch {
                Some(index) => panic!(
                    "Rust and native JSC logs differ at line {}:\nRust: {:?}\nJSC:  {:?}",
                    index + 1,
                    expected[index],
                    actual[index]
                ),
                None => panic!(
                    "Rust and native JSC logs differ in length: {} vs {}",
                    expected.len(),
                    actual.len()
                ),
            }
        }
    }

    fn differential_operations() -> Vec<Op> {
        let mut ops = vec![
            Op::Set(Key::Number(-0.0), "zero".into()),
            Op::Set(Key::Number(0.0), "positive".into()),
            Op::Set(Key::Number(f64::NAN), "nan1".into()),
            Op::Set(Key::Number(f64::NAN), "nan2".into()),
            Op::Set(Key::string("a"), "string-a".into()),
            Op::Set(Key::string("a"), "string-a2".into()),
            Op::Set(Key::Object(1), "object-1".into()),
            Op::Set(Key::Object(2), "object-2".into()),
            Op::Set(Key::Symbol(1), "symbol-1".into()),
            Op::Set(Key::Boolean(true), "true".into()),
            Op::Set(Key::Boolean(false), "false".into()),
            Op::Set(Key::Null, "null".into()),
            Op::Set(Key::Undefined, "undefined".into()),
            Op::Size,
            Op::Get(Key::Number(-0.0)),
            Op::Get(Key::Number(f64::NAN)),
            Op::Get(Key::Object(1)),
            Op::Get(Key::string("a")),
            Op::Has(Key::string("missing")),
            Op::NewIterator,
            Op::Next,
            Op::Delete(Key::string("a")),
            Op::Set(Key::string("a"), "string-a3".into()),
            Op::Next,
            Op::Next,
            Op::Next,
            Op::Clear,
            Op::Size,
            Op::Next,
            Op::Set(Key::string("after-clear"), "yes".into()),
            Op::Next,
            Op::Next,
            Op::SetAdd(Key::Number(0.0)),
            Op::SetAdd(Key::Number(-0.0)),
            Op::SetAdd(Key::Number(f64::NAN)),
            Op::SetAdd(Key::Object(1)),
            Op::SetAdd(Key::string("a")),
            Op::SetHas(Key::Number(0.0)),
            Op::SetSize,
            Op::SetNewIterator,
            Op::SetNext,
            Op::SetDelete(Key::string("a")),
            Op::SetAdd(Key::string("a")),
            Op::SetNext,
            Op::SetNext,
            Op::SetClear,
            Op::SetAdd(Key::string("fresh")),
            Op::SetNext,
            Op::SetNext,
        ];

        ops.push(Op::NewIterator);
        ops.push(Op::Next);
        for index in 0..300 {
            ops.push(Op::Set(Key::Number(index as f64), format!("value-{index}")));
        }
        for index in (0..300).step_by(3) {
            ops.push(Op::Delete(Key::Number(index as f64)));
            ops.push(Op::Set(Key::Number(index as f64), format!("again-{index}")));
        }
        for _ in 0..330 {
            ops.push(Op::Next);
        }
        ops.push(Op::NewIterator);
        ops.push(Op::Next);
        ops.push(Op::Clear);
        ops.push(Op::Set(Key::string("revived"), "yes".into()));
        ops.push(Op::Next);
        ops.push(Op::Next);
        ops.push(Op::SetNewIterator);
        ops.push(Op::SetNext);
        for index in 0..200 {
            ops.push(Op::SetAdd(Key::Number(index as f64)));
        }
        for _ in 0..200 {
            ops.push(Op::SetNext);
        }
        ops.push(Op::SetNewIterator);
        ops.push(Op::SetNext);
        ops.push(Op::SetClear);
        ops.push(Op::SetAdd(Key::string("revived")));
        ops.push(Op::SetNext);
        ops.push(Op::SetNext);

        ops
    }

    enum Op {
        Set(Key, String),
        Get(Key),
        Has(Key),
        Delete(Key),
        Clear,
        Size,
        NewIterator,
        Next,
        SetAdd(Key),
        SetHas(Key),
        SetDelete(Key),
        SetClear,
        SetSize,
        SetNewIterator,
        SetNext,
    }

    fn run_rust(ops: &[Op]) -> String {
        let mut map = OrderedHashMap::new();
        let mut set = OrderedHashSet::new();
        let mut map_iterator = map.entries();
        let mut set_iterator = set.values();
        let mut log = Vec::new();

        for op in ops {
            match op {
                Op::Set(key, value) => {
                    map.set(key.clone(), value.clone());
                    log.push(format!("map:set:{}={value}", format_key(key)));
                }
                Op::Get(key) => log.push(format!(
                    "map:get:{}={}",
                    format_key(key),
                    map.get(key).unwrap_or_else(|| "<undefined>".into())
                )),
                Op::Has(key) => log.push(format!("map:has:{}={}", format_key(key), map.has(key))),
                Op::Delete(key) => log.push(format!(
                    "map:delete:{}={}",
                    format_key(key),
                    map.delete(key).is_some()
                )),
                Op::Clear => {
                    map.clear();
                    log.push("map:clear".into());
                }
                Op::Size => log.push(format!("map:size={}", map.size())),
                Op::NewIterator => {
                    map_iterator = map.entries();
                    log.push("map:new-iterator".into());
                }
                Op::Next => log.push(match map_iterator.next() {
                    Some((key, value)) => {
                        format!("map:next:{}={value}", format_key(&key))
                    }
                    None => "map:next:<done>".into(),
                }),
                Op::SetAdd(key) => log.push(format!(
                    "set:add:{}={}",
                    format_key(key),
                    set.add(key.clone())
                )),
                Op::SetHas(key) => {
                    log.push(format!("set:has:{}={}", format_key(key), set.has(key)))
                }
                Op::SetDelete(key) => log.push(format!(
                    "set:delete:{}={}",
                    format_key(key),
                    set.delete(key)
                )),
                Op::SetClear => {
                    set.clear();
                    log.push("set:clear".into());
                }
                Op::SetSize => log.push(format!("set:size={}", set.size())),
                Op::SetNewIterator => {
                    set_iterator = set.values();
                    log.push("set:new-iterator".into());
                }
                Op::SetNext => log.push(match set_iterator.next() {
                    Some(key) => format!("set:next:{}", format_key(&key)),
                    None => "set:next:<done>".into(),
                }),
            }
        }

        log.join("\n")
    }

    fn format_key(key: &Key) -> String {
        match key.clone().normalized() {
            Key::Undefined => "u:undefined".into(),
            Key::Null => "u:null".into(),
            Key::Boolean(value) => format!("b:{value}"),
            Key::Number(value) if value.is_nan() => "n:NaN".into(),
            Key::Number(value) => format!("n:{value}"),
            Key::String(value) => format!("s:{value}"),
            Key::Symbol(id) => format!("sym:{id}"),
            Key::Object(id) => format!("o:{id}"),
        }
    }

    fn run_jsc(jsc: &PathBuf, ops: &[Op]) -> String {
        let source = jsc_source(ops);
        let script = std::env::temp_dir().join(format!(
            "jsc-rs-collections-{}-{:?}.js",
            std::process::id(),
            std::thread::current().id()
        ));
        {
            use std::io::Write;
            let mut file = std::fs::File::create_new(&script).expect("create temporary script");
            file.write_all(source.as_bytes())
                .expect("write temporary script");
        }
        let output = Command::new(jsc)
            .arg(&script)
            .output()
            .expect("run native jsc");
        let _ = std::fs::remove_file(&script);
        assert!(
            output.status.success(),
            "jsc failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .expect("jsc output is UTF-8")
            .trim_end()
            .to_string()
    }

    fn jsc_source(ops: &[Op]) -> String {
        let mut source = String::from(
            "const objects = new Map();\n\
             const symbols = new Map();\n\
             function object(id) { let value = objects.get(id); if (!value) { value = { __id: id }; objects.set(id, value); } return value; }\n\
             function symbol(id) { let value = symbols.get(id); if (!value) { value = Symbol(String(id)); symbols.set(id, value); } return value; }\n\
             function key(kind, value) {\n\
               if (kind === 's') return value;\n\
               if (kind === 'n') return Number(value);\n\
               if (kind === 'b') return value === 'true';\n\
               if (kind === 'o') return object(Number(value));\n\
               if (kind === 'sym') return symbol(Number(value));\n\
               if (kind === 'u') return value === 'null' ? null : undefined;\n\
               throw new Error('bad key');\n\
             }\n\
             function format(k) {\n\
               if (k === undefined) return 'u:undefined';\n\
               if (k === null) return 'u:null';\n\
               if (typeof k === 'boolean') return 'b:' + k;\n\
               if (typeof k === 'number') return Number.isNaN(k) ? 'n:NaN' : 'n:' + String(k);\n\
               if (typeof k === 'string') return 's:' + k;\n\
               if (typeof k === 'symbol') return 'sym:' + k.description;\n\
               return 'o:' + k.__id;\n\
             }\n\
             const map = new Map();\n\
             const set = new Set();\n\
             let mapIterator = map.entries();\n\
             let setIterator = set.values();\n\
             const log = [];\n",
        );

        for op in ops {
            source.push_str(&match op {
                Op::Set(key, value) => format!(
                    "map.set({}, {:?}); log.push('map:set:{}=' + {:?});\n",
                    js_key(key),
                    value,
                    format_key(key),
                    value
                ),
                Op::Get(key) => format!(
                    "log.push('map:get:{}=' + (map.get({}) === undefined ? '<undefined>' : map.get({})));\n",
                    format_key(key),
                    js_key(key),
                    js_key(key)
                ),
                Op::Has(key) => format!(
                    "log.push('map:has:{}=' + map.has({}));\n",
                    format_key(key),
                    js_key(key)
                ),
                Op::Delete(key) => format!(
                    "log.push('map:delete:{}=' + map.delete({}));\n",
                    format_key(key),
                    js_key(key)
                ),
                Op::Clear => "map.clear(); log.push('map:clear');\n".into(),
                Op::Size => "log.push('map:size=' + map.size);\n".into(),
                Op::NewIterator => "mapIterator = map.entries(); log.push('map:new-iterator');\n".into(),
                Op::Next => "{\n  const step = mapIterator.next();\n  log.push(step.done ? 'map:next:<done>' : 'map:next:' + format(step.value[0]) + '=' + step.value[1]);\n}\n".into(),
                Op::SetAdd(key) => format!(
                    "{{\n  const had = set.has({});\n  set.add({});\n  log.push('set:add:{}=' + !had);\n}}\n",
                    js_key(key),
                    js_key(key),
                    format_key(key)
                ),
                Op::SetHas(key) => format!(
                    "log.push('set:has:{}=' + set.has({}));\n",
                    format_key(key),
                    js_key(key)
                ),
                Op::SetDelete(key) => format!(
                    "log.push('set:delete:{}=' + set.delete({}));\n",
                    format_key(key),
                    js_key(key)
                ),
                Op::SetClear => "set.clear(); log.push('set:clear');\n".into(),
                Op::SetSize => "log.push('set:size=' + set.size);\n".into(),
                Op::SetNewIterator => "setIterator = set.values(); log.push('set:new-iterator');\n".into(),
                Op::SetNext => "{\n  const step = setIterator.next();\n  log.push(step.done ? 'set:next:<done>' : 'set:next:' + format(step.value));\n}\n".into(),
            });
        }
        source.push_str("print(log.join('\\n'));\n");
        source
    }

    fn js_key(key: &Key) -> String {
        match key {
            Key::Undefined => "key('u', 'undefined')".into(),
            Key::Null => "key('u', 'null')".into(),
            Key::Boolean(value) => format!("key('b', \"{value}\")"),
            Key::Number(value) if value.is_nan() => "NaN".into(),
            Key::Number(value) => format!("key('n', {value:?})"),
            Key::String(value) => format!("key('s', {value:?})"),
            Key::Symbol(id) => format!("key('sym', '{id}')"),
            Key::Object(id) => format!("key('o', '{id}')"),
        }
    }
}
