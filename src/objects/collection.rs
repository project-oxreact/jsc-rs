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
//! value with `NaN` canonical and `-0` folded into `+0`, objects by cell
//! identity. The retained `Value` is what the collection returns and what the
//! tracer marks, so a string key is kept alive by the entry that holds its cell.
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

use super::{ObjError, Object, ObjectSpace, Value};
use crate::collections::{MapKey, OrderedHashMap};
use crate::heap::{Handle, Tracer};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// The most entries one `Map` or `Set` may hold.
pub const MAX_COLLECTION_ENTRIES: usize = 1 << 20;

/// Which collection a cell is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionKind {
    Map,
    Set,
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
            Self::String(units) => (4_u8, &**units).hash(&mut hasher),
            Self::Cell(handle) => (5_u8, handle).hash(&mut hasher),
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
pub(super) struct Collection {
    kind: CollectionKind,
    table: OrderedHashMap<CollectionKey, Entry>,
}

impl Collection {
    pub(super) fn new(kind: CollectionKind) -> Self {
        Self {
            kind,
            table: OrderedHashMap::new(),
        }
    }

    pub(super) const fn kind(&self) -> CollectionKind {
        self.kind
    }

    pub(super) fn trace(&self, tracer: &mut Tracer<'_, Object>) {
        for entry in self.table.values() {
            entry.key.trace(tracer);
            entry.value.trace(tracer);
        }
    }

    /// An estimate of the table's heap use for the tracing heap's accounting.
    pub(super) fn estimated_size(&self) -> usize {
        const PER_ENTRY: usize = 128;
        self.table.size() * PER_ENTRY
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
        f: impl FnOnce(&mut Collection) -> R,
    ) -> Result<R, ObjError> {
        if !cell.is_cell() {
            return Err(ObjError::NotAnObject);
        }
        self.vm
            .write(cell, |object| object.collection.as_deref_mut().map(f))?
            .ok_or(ObjError::NotAnObject)
    }

    /// Which collection `cell` is, or `None` for any other value, including
    /// scalars.
    pub fn collection_kind(&self, cell: Value) -> Result<Option<CollectionKind>, ObjError> {
        if !cell.is_cell() {
            return Ok(None);
        }
        Ok(self.vm.read(cell, |object| {
            object.collection.as_ref().map(|collection| collection.kind)
        })?)
    }

    /// The number of entries (`size`).
    pub fn collection_size(&self, cell: Value) -> Result<usize, ObjError> {
        self.with_collection(cell, |collection| collection.table.size())
    }

    /// `Map.prototype.get`: the mapped value, or `None` when the key is absent.
    pub fn collection_get(
        &self,
        cell: Value,
        key: &CollectionKey,
    ) -> Result<Option<Value>, ObjError> {
        self.with_collection(cell, |collection| {
            collection.table.get(key).map(|entry| entry.value)
        })
    }

    /// `has`.
    pub fn collection_has(&self, cell: Value, key: &CollectionKey) -> Result<bool, ObjError> {
        self.with_collection(cell, |collection| collection.table.has(key))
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
        self.with_collection(cell, |collection| {
            collection
                .table
                .values()
                .map(|entry| (entry.key, entry.value))
                .collect()
        })
    }
}
