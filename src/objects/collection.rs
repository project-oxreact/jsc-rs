// SPDX-License-Identifier: BSD-3-Clause
//! `Map` and `Set` storage for [`ObjectSpace`].
//!
//! A collection is an ordinary cell whose [`Object`] carries an ordered hash
//! table from [`CollectionKey`] to the key and value [`Value`]s it retains. The
//! table is [`crate::collections::OrderedHashMap`], so SameValueZero lookup,
//! insertion order, "update keeps its position" and "delete then re-add moves to
//! the end" are the behaviour that module already implements and tests.
//!
//! # Keys and identity
//!
//! The table is keyed by [`CollectionKey`], not by the retained value. The
//! space has no strings (they are cells created by the interpreter layer), so
//! the caller derives the key: strings by their UTF-16 content, numbers by
//! value with `NaN` canonical and `-0` folded into `+0`, BigInts by value,
//! objects by cell identity. The retained `Value` is what the collection
//! returns and what the tracer marks, so a string or BigInt key is kept alive
//! by the entry that holds its cell.
//!
//! # Tracing
//!
//! Entries hold [`Value`] handles only, never `Rc` pointers to cells. The
//! tracer visits every retained key and value, so a collection keeps exactly
//! what it contains alive, and a collection that contains itself, or two that
//! contain each other, is reclaimed like any other unreachable cycle. The
//! [`CollectionKey::Cell`] copy of an object key is an identity tag and is not
//! traced: the entry's retained key is.
//!
//! # Limits
//!
//! A collection holds at most [`MAX_COLLECTION_ENTRIES`] entries. Adding to a
//! full collection reports `false` so the caller can throw. No iterators or
//! callbacks are provided here: [`ObjectSpace::collection_entries`] takes a
//! snapshot for the constructors, and nothing runs user code.

use super::{ObjError, ObjectSpace, Value};
use crate::bigint::BigInt;
use crate::collections::{Entries, MapKey, OrderedHashMap};
use crate::heap::Handle;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The most entries one `Map` or `Set` may hold.
pub const MAX_COLLECTION_ENTRIES: usize = 1 << 20;

/// Which collection a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CollectionKind {
    Map,
    Set,
}

/// What an iterator yields for each entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IterationKind {
    Keys,
    Values,
    /// `[key, value]` pairs; a set yields `[key, key]`.
    Entries,
}

/// One step of a collection iterator. The values are unrooted, as everything
/// this module returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IterationStep {
    /// The iterator is exhausted, now and for good.
    Done,
    Item {
        mode: IterationKind,
        key: Value,
        value: Value,
    },
}

/// A key compared with SameValueZero. See the module documentation.
#[derive(Clone, Debug)]
pub enum CollectionKey {
    Undefined,
    Null,
    Boolean(bool),
    /// Never `-0`; any `NaN` is equal to any other.
    Number(f64),
    String(Arc<[u16]>),
    /// A primitive compared by value, not by its storage cell.
    BigInt(Arc<BigInt>),
    /// An object, by identity.
    Cell(Handle),
}

impl CollectionKey {
    /// The key for a number: `-0` becomes `+0`.
    #[must_use]
    pub fn number(value: f64) -> Self {
        Self::Number(if value == 0.0 { 0.0 } else { value })
    }
}

impl MapKey for CollectionKey {
    fn normalized(&self) -> Self {
        match self {
            Self::Number(value) => Self::number(*value),
            other => other.clone(),
        }
    }

    fn same_value_zero(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Undefined, Self::Undefined) | (Self::Null, Self::Null) => true,
            (Self::Boolean(a), Self::Boolean(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => (a.is_nan() && b.is_nan()) || a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::BigInt(a), Self::BigInt(b)) => a == b,
            (Self::Cell(a), Self::Cell(b)) => a == b,
            _ => false,
        }
    }

    fn hash_code(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        match self {
            Self::Undefined => 0_u8.hash(&mut hasher),
            Self::Null => 1_u8.hash(&mut hasher),
            Self::Boolean(value) => (2_u8, *value).hash(&mut hasher),
            Self::Number(value) => {
                let bits = if value.is_nan() {
                    f64::NAN.to_bits()
                } else if *value == 0.0 {
                    0
                } else {
                    value.to_bits()
                };
                (3_u8, bits).hash(&mut hasher);
            }
            Self::String(units) => {
                4_u8.hash(&mut hasher);
                crate::rope::hash_utf16_into(units, &mut hasher);
            }
            Self::BigInt(value) => (5_u8, value).hash(&mut hasher),
            Self::Cell(handle) => (6_u8, handle).hash(&mut hasher),
        }
        hasher.finish()
    }
}

/// What an entry retains: the key as the program supplied it (with `-0`
/// folded) and the mapped value. A set keeps the key in both places.
#[derive(Clone, Copy)]
struct Entry {
    key: Value,
    value: Value,
}

/// The internal slots of a `Map` or `Set`.
pub(super) struct Table {
    kind: CollectionKind,
    table: OrderedHashMap<CollectionKey, Entry>,
}

/// The internal slots of a `Map` or `Set` iterator: a live cursor over the
/// table of the collection it was made from.
///
/// The cursor holds the table's storage, which is plain memory, and the cell
/// of the collection stays reachable through [`Cursor::target`] until the
/// iterator reports the end, so every key and value the cursor can still
/// yield is traced. Once exhausted the iterator forgets the collection, as
/// `JSMapIterator` and `JSSetIterator` do, and stays exhausted.
pub(super) struct Cursor {
    flavor: CollectionKind,
    mode: IterationKind,
    target: Option<Value>,
    entries: Option<Entries<CollectionKey, Entry>>,
}

/// The internal slots of an `Array` iterator: a live cursor over the array's
/// changing length and indexed properties. The target is traced until the
/// iterator reports the end, after which it is released for good.
pub(super) struct ArrayCursor {
    mode: IterationKind,
    target: Option<Value>,
    index: u32,
}

/// The slots of a cell that is a collection or one of its iterators.
pub(super) enum Collection {
    Table(Table),
    Weak(super::weak::WeakTable),
    WeakRef(Option<Handle>),
    Registry(Box<super::finalization::Registry>),
    Iterator(Cursor),
    ArrayIterator(ArrayCursor),
}

impl Collection {
    pub(super) fn new(kind: CollectionKind) -> Self {
        Self::Table(Table {
            kind,
            table: OrderedHashMap::new(),
        })
    }

    /// A name for debugging output.
    pub(super) const fn kind(&self) -> &'static str {
        match self {
            Self::Table(Table {
                kind: CollectionKind::Map,
                ..
            }) => "Map",
            Self::Table(_) => "Set",
            Self::Registry(_) => "FinalizationRegistry",
            Self::WeakRef(_) => "WeakRef",
            Self::Weak(t) => match t.kind {
                CollectionKind::Map => "WeakMap",
                CollectionKind::Set => "WeakSet",
            },
            Self::Iterator(Cursor {
                flavor: CollectionKind::Map,
                ..
            }) => "Map Iterator",
            Self::Iterator(_) => "Set Iterator",
            Self::ArrayIterator(_) => "Array Iterator",
        }
    }

    pub(super) fn visit_values(&self, visit: &mut impl FnMut(Value)) {
        match self {
            Self::Registry(r) => r.visit_values(visit),
            Self::Weak(_) | Self::WeakRef(_) => {}
            Self::Table(table) => {
                for entry in table.table.values() {
                    visit(entry.key);
                    visit(entry.value);
                }
            }
            Self::Iterator(cursor) => {
                if let Some(target) = cursor.target {
                    visit(target);
                }
            }
            Self::ArrayIterator(cursor) => {
                if let Some(target) = cursor.target {
                    visit(target);
                }
            }
        }
    }

    /// An estimate of the table's heap use for the tracing heap's accounting.
    pub(super) fn estimated_size(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::Registry(r) => r.estimated_size(),
                Self::WeakRef(_) => 0,
                Self::Weak(t) => t.entries.capacity() * std::mem::size_of::<(Handle, Value)>(),
                Self::Table(table) => table.table.estimated_storage(),
                Self::Iterator(_) | Self::ArrayIterator(_) => 0,
            }
    }
}

impl ObjectSpace {
    /// Allocates an empty `Map` or `Set` whose prototype is `proto`. The
    /// result is unrooted.
    pub fn new_collection(
        &self,
        proto: Option<Value>,
        kind: CollectionKind,
    ) -> Result<Value, ObjError> {
        let cell = self.alloc(proto, None, None)?;
        self.vm.write(cell, |object| {
            object.collection = Some(Box::new(Collection::new(kind)));
        })?;
        Ok(cell)
    }

    fn with_collection<R>(
        &self,
        cell: Value,
        f: impl FnOnce(&mut Table) -> R,
    ) -> Result<R, ObjError> {
        if !cell.is_cell() {
            return Err(ObjError::NotAnObject);
        }
        self.vm
            .write(cell, |object| match object.collection.as_deref_mut() {
                Some(Collection::Table(table)) => Some(f(table)),
                _ => None,
            })?
            .ok_or(ObjError::NotAnObject)
    }

    /// Which collection `cell` is, or `None` for any other value, including
    /// scalars.
    pub fn collection_kind(&self, cell: Value) -> Result<Option<CollectionKind>, ObjError> {
        if !cell.is_cell() {
            return Ok(None);
        }
        Ok(self
            .vm
            .read(cell, |object| match object.collection.as_deref() {
                Some(Collection::Table(table)) => Some(table.kind),
                _ => None,
            })?)
    }

    // OrderedHashMap uses interior mutability for live cursors. All calls
    // to set/delete/clear MUST remain in with_collection (Vm::write).
    // Read-only operations must not dirty a tenured table.
    fn inspect_collection<R>(
        &self,
        cell: Value,
        f: impl FnOnce(&Table) -> R,
    ) -> Result<R, ObjError> {
        if !cell.is_cell() {
            return Err(ObjError::NotAnObject);
        }
        self.vm
            .read(cell, |object| match object.collection.as_deref() {
                Some(Collection::Table(table)) => Some(f(table)),
                _ => None,
            })?
            .ok_or(ObjError::NotAnObject)
    }

    /// The number of entries (`size`).
    pub fn collection_size(&self, cell: Value) -> Result<usize, ObjError> {
        self.inspect_collection(cell, |collection| collection.table.size())
    }

    /// `Map.prototype.get`: the mapped value, or `None` when the key is absent.
    pub fn collection_get(
        &self,
        cell: Value,
        key: &CollectionKey,
    ) -> Result<Option<Value>, ObjError> {
        self.inspect_collection(cell, |collection| {
            collection.table.get(key).map(|entry| entry.value)
        })
    }

    /// `has`.
    pub fn collection_has(&self, cell: Value, key: &CollectionKey) -> Result<bool, ObjError> {
        self.inspect_collection(cell, |collection| collection.table.has(key))
    }

    /// `Map.prototype.set` and `Set.prototype.add`: stores `value` under
    /// `key`, retaining `key_value` as the entry's key when the entry is new.
    /// An existing entry keeps its position and its original key. Returns
    /// `false` and changes nothing when the collection is full.
    pub fn collection_set(
        &self,
        cell: Value,
        key: CollectionKey,
        key_value: Value,
        value: Value,
    ) -> Result<bool, ObjError> {
        self.require_live(key_value)?;
        self.require_live(value)?;
        if let CollectionKey::Cell(handle) = &key {
            self.require_live(Value::Cell(*handle))?;
        }
        self.with_collection(cell, |collection| {
            if let Some(entry) = collection.table.get(&key) {
                collection.table.set(
                    key,
                    Entry {
                        key: entry.key,
                        value,
                    },
                );
                return true;
            }
            if collection.table.size() >= MAX_COLLECTION_ENTRIES {
                return false;
            }
            collection.table.set(
                key,
                Entry {
                    key: key_value,
                    value,
                },
            );
            true
        })
    }

    /// `delete`: whether the key was present.
    pub fn collection_delete(&self, cell: Value, key: &CollectionKey) -> Result<bool, ObjError> {
        self.with_collection(cell, |collection| collection.table.delete(key).is_some())
    }

    /// `clear`.
    pub fn collection_clear(&self, cell: Value) -> Result<(), ObjError> {
        self.with_collection(cell, |collection| collection.table.clear())
    }

    /// The entries as `(key, value)` pairs in insertion order. The values are
    /// unrooted, as everything this module returns.
    pub fn collection_entries(&self, cell: Value) -> Result<Vec<(Value, Value)>, ObjError> {
        self.inspect_collection(cell, |collection| {
            collection
                .table
                .values()
                .map(|entry| (entry.key, entry.value))
                .collect()
        })
    }

    /// Allocates the iterator `keys`, `values` or `entries` returns, over the
    /// `Map` or `Set` in `target`. It is live: it sees entries added after it
    /// was made, skips deleted ones, and carries on after a `clear` with the
    /// entries added since. The result is unrooted.
    pub fn new_collection_iterator(
        &self,
        proto: Option<Value>,
        target: Value,
        mode: IterationKind,
    ) -> Result<Value, ObjError> {
        let (flavor, entries) =
            self.inspect_collection(target, |table| (table.kind, table.table.entries()))?;
        let cell = self.alloc(proto, None, None)?;
        self.vm.write(cell, |object| {
            object.collection = Some(Box::new(Collection::Iterator(Cursor {
                flavor,
                mode,
                target: Some(target),
                entries: Some(entries),
            })));
        })?;
        Ok(cell)
    }

    /// Allocates a live array iterator over `target`. The cursor re-reads the
    /// array's length and elements on every step and keeps the array traced
    /// until it reports the end. The result is unrooted.
    pub fn new_array_iterator(
        &self,
        proto: Option<Value>,
        target: Value,
        mode: IterationKind,
    ) -> Result<Value, ObjError> {
        self.require_live(target)?;
        let cell = self.alloc(proto, None, None)?;
        self.vm.write(cell, |object| {
            object.collection = Some(Box::new(Collection::ArrayIterator(ArrayCursor {
                mode,
                target: Some(target),
                index: 0,
            })));
        })?;
        Ok(cell)
    }

    /// What an array iterator yields, or `None` for any other value.
    pub fn array_iterator(&self, cell: Value) -> Result<Option<IterationKind>, ObjError> {
        if !cell.is_cell() {
            return Ok(None);
        }
        Ok(self
            .vm
            .read(cell, |object| match object.collection.as_deref() {
                Some(Collection::ArrayIterator(cursor)) => Some(cursor.mode),
                _ => None,
            })?)
    }

    /// The live cursor state of an array iterator.
    pub fn array_iterator_state(
        &self,
        cell: Value,
    ) -> Result<Option<(IterationKind, Option<Value>, u32)>, ObjError> {
        if !cell.is_cell() {
            return Ok(None);
        }
        Ok(self
            .vm
            .read(cell, |object| match object.collection.as_deref() {
                Some(Collection::ArrayIterator(cursor)) => {
                    Some((cursor.mode, cursor.target, cursor.index))
                }
                _ => None,
            })?)
    }

    /// Move an array iterator to `index`, optionally releasing its target once
    /// exhausted.
    pub fn array_iterator_update(
        &self,
        cell: Value,
        index: u32,
        target: Option<Value>,
    ) -> Result<(), ObjError> {
        if !cell.is_cell() {
            return Err(ObjError::NotAnObject);
        }
        self.vm
            .write(cell, |object| match object.collection.as_deref_mut() {
                Some(Collection::ArrayIterator(cursor)) => {
                    cursor.index = index;
                    cursor.target = target;
                    Some(())
                }
                _ => None,
            })?
            .ok_or(ObjError::NotAnObject)
    }

    /// The collection an iterator walks and what it yields, or `None` for any
    /// other value.
    pub fn collection_iterator(
        &self,
        cell: Value,
    ) -> Result<Option<(CollectionKind, IterationKind)>, ObjError> {
        if !cell.is_cell() {
            return Ok(None);
        }
        Ok(self
            .vm
            .read(cell, |object| match object.collection.as_deref() {
                Some(Collection::Iterator(cursor)) => Some((cursor.flavor, cursor.mode)),
                _ => None,
            })?)
    }

    /// Advances an iterator. Reaching the end releases the collection.
    pub fn collection_iterator_next(&self, cell: Value) -> Result<IterationStep, ObjError> {
        if !cell.is_cell() {
            return Err(ObjError::NotAnObject);
        }
        self.vm
            .write(cell, |object| match object.collection.as_deref_mut() {
                Some(Collection::Iterator(cursor)) => {
                    Some(match cursor.entries.as_mut().and_then(Iterator::next) {
                        Some((_, entry)) => IterationStep::Item {
                            mode: cursor.mode,
                            key: entry.key,
                            value: entry.value,
                        },
                        None => {
                            cursor.target = None;
                            // Do not retain an uncharged table after the target
                            // is no longer reachable from the cursor.
                            cursor.entries = None;
                            IterationStep::Done
                        }
                    })
                }
                _ => None,
            })?
            .ok_or(ObjError::NotAnObject)
    }
}
