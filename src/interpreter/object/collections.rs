// SPDX-License-Identifier: BSD-3-Clause
//! `Map` and `Set` for compiled scripts: construction from an array, string,
//! `Map`, `Set` or one of their iterators, and the `get`, `set`, `getOrInsert`,
//! `has`, `add`, `delete` and `clear` methods. `getOrInsertComputed` is lowered
//! by the compiler because its callback runs before the insertion.
//! The size accessor lives on the realm's Map and Set prototypes.
//! Iterator methods live in `collection_iterators.rs`, grouping in `group_by.rs`.
//!
//! The storage is [`crate::objects::ObjectSpace`]'s traced collection cell, so
//! keys and values the program stores are kept alive by the collection and by
//! nothing else, and a collection that reaches itself is collected when no
//! register or root reaches it. This module only turns interpreter values into
//! [`CollectionKey`]s and cells:
//!
//! - strings compare by content, so every `"a"` is the same key;
//! - numbers compare by value with `NaN` equal to itself and `-0` stored as `+0`;
//! - BigInts compare by value, distinct from numbers and strings;
//! - objects and symbols compare by identity.
//!
//! # Limits
//!
//! A collection holds at most [`MAX_COLLECTION_ENTRIES`] entries and a source
//! array at most [`MAX_SOURCE_ITEMS`] elements; going over throws a
//! `RangeError`. Custom iterator protocols, extracting `getOrInsertComputed`,
//! WeakMap and species are unsupported.

use super::iteration::{ARRAY_VALUES, STRING_ITERATOR, at_site};
use super::*;
use crate::interpreter::HOST_STRING_LIMIT;
use crate::objects::{CollectionKey, CollectionKind};

/// The longest source array a constructor will read.
const MAX_SOURCE_ITEMS: u32 = 1 << 20;

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

/// A `Map.prototype` or `Set.prototype` method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CollectionMethod {
    Get,
    Set,
    GetOrInsert,
    Has,
    Add,
    Delete,
    Clear,
    Union,
    Intersection,
    Difference,
    SymmetricDifference,
    IsSubsetOf,
    IsSupersetOf,
    IsDisjointFrom,
}

impl CollectionMethod {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "get" => Self::Get,
            "set" => Self::Set,
            "getOrInsert" => Self::GetOrInsert,
            "has" => Self::Has,
            "add" => Self::Add,
            "delete" => Self::Delete,
            "clear" => Self::Clear,
            "union" => Self::Union,
            "intersection" => Self::Intersection,
            "difference" => Self::Difference,
            "symmetricDifference" => Self::SymmetricDifference,
            "isSubsetOf" => Self::IsSubsetOf,
            "isSupersetOf" => Self::IsSupersetOf,
            "isDisjointFrom" => Self::IsDisjointFrom,
            _ => return None,
        })
    }

    /// Whether `kind` has this method: `get` and `set` are `Map`'s, `add` is
    /// `Set`'s, and the rest are shared.
    pub(crate) const fn applies_to(self, kind: CollectionKind) -> bool {
        match self {
            Self::Get | Self::Set | Self::GetOrInsert => matches!(kind, CollectionKind::Map),
            Self::Add
            | Self::Union
            | Self::Intersection
            | Self::Difference
            | Self::SymmetricDifference
            | Self::IsSubsetOf
            | Self::IsSupersetOf
            | Self::IsDisjointFrom => matches!(kind, CollectionKind::Set),
            Self::Has | Self::Delete | Self::Clear => true,
        }
    }
}

const fn constructor_name(kind: CollectionKind) -> &'static str {
    match kind {
        CollectionKind::Map => "Map",
        CollectionKind::Set => "Set",
    }
}

fn unsupported(site: Site<'_>) -> Error {
    Error::Unsupported {
        offset: site.offset,
        opcode: "op_call",
    }
}

impl ObjectRef {
    pub(crate) fn collection_kind(&self) -> Option<CollectionKind> {
        let Root { realm, id, .. } = &*self.0;
        realm.space.collection_kind(*id).ok().flatten()
    }
}

impl R {
    /// Which collection this is, or `None` for any other value.
    pub(crate) fn collection_kind(&self) -> Option<CollectionKind> {
        match self {
            R::Object(object) => object.collection_kind(),
            _ => None,
        }
    }
}

impl Realm {
    pub(super) fn create_collection(self: &Rc<Self>, kind: CollectionKind) -> Result<R, Error> {
        self.collect()?;
        let roots = self.prototypes()?;
        let proto = match kind {
            CollectionKind::Map => roots.map,
            CollectionKind::Set => roots.set,
        };
        let id = self
            .space
            .new_collection(Some(proto), kind)
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    pub(super) fn collection_key(
        self: &Rc<Self>,
        value: &R,
        site: Site<'_>,
    ) -> Result<CollectionKey, Error> {
        Ok(match value {
            R::Scalar(word) => {
                if word.is_undefined() {
                    CollectionKey::Undefined
                } else if word.is_null() {
                    CollectionKey::Null
                } else if let Some(boolean) = word.as_bool() {
                    CollectionKey::Boolean(boolean)
                } else if let Some(number) = word.as_number() {
                    CollectionKey::number(number)
                } else {
                    return Err(unsupported(site));
                }
            }
            R::String(text) => CollectionKey::String(text.clone()),
            R::Rope(_) => {
                let units = value.try_string_units(HOST_STRING_LIMIT)?;
                CollectionKey::String(units.into_owned().into())
            }
            R::Object(object) => {
                if !Rc::ptr_eq(self, &object.0.realm) {
                    return Err(Error::Heap);
                }
                CollectionKey::Cell(object.0.id.handle().ok_or(Error::Heap)?)
            }
            // A symbol is its own cell, which is its identity.
            R::Symbol(symbol) => {
                if !Rc::ptr_eq(self, &symbol.0.realm) {
                    return Err(Error::Heap);
                }
                CollectionKey::Cell(symbol.0.id.handle().ok_or(Error::Heap)?)
            }
            // BigInts are primitives compared by value; two equal literals are
            // one key even when they were created separately.
            R::BigInt(value) => CollectionKey::BigInt(value.clone()),
            // Compiler metadata needs storage this collection does not provide.
            R::RegExp { .. } => return Err(unsupported(site)),
        })
    }

    /// Stores `key` and `value` in `target`. Returns `false`, changing
    /// nothing, when the collection is full.
    ///
    /// Both values are stored after a single collection, so the first string
    /// cell is not freed by the second store; the entry roots them both.
    pub(super) fn collection_put(
        self: &Rc<Self>,
        target: &ObjectRef,
        key: &R,
        value: Option<&R>,
        site: Site<'_>,
    ) -> Result<bool, Error> {
        let collection_key = self.collection_key(key, site)?;
        if matches!(value, Some(R::RegExp { .. })) {
            return Err(unsupported(site));
        }
        self.collect()?;
        let key_value = match &collection_key {
            // `-0` is stored as `+0`.
            CollectionKey::Number(number) => Value::number(*number),
            _ => self.store_with(key.clone(), false)?,
        };
        let value = match value {
            Some(value) => self.store_with(value.clone(), false)?,
            None => key_value,
        };
        self.space
            .collection_set(target.0.id, collection_key, key_value, value)
            .map_err(|_| Error::Heap)
    }
}

impl Runtime<'_> {
    fn full(&self, site: Site<'_>) -> Error {
        self.throw_range_error("Out of memory", site)
    }

    fn not_iterable(&self, site: Site<'_>) -> Error {
        self.throw_type_error("Type error", site)
    }

    /// Undefined selects the intrinsic constructor. An explicit override
    /// must be callable, even when the iterable is empty.
    pub(crate) fn collection_adder(
        &self,
        kind: CollectionKind,
        source: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if is_nullish(source) {
            return Ok(UNDEFINED);
        }
        let roots = self.realm().prototypes()?;
        let (id, name, error) = match kind {
            CollectionKind::Map => (
                roots.map,
                "set",
                "'set' property of a Map should be callable.",
            ),
            CollectionKind::Set => (
                roots.set,
                "add",
                "'add' property of a Set should be callable.",
            ),
        };
        let key = PropertyKey::from(name);
        let space = &self.realm().space;
        let method = self
            .realm()
            .load(space.get(id, &key, id).map_err(|_| Error::Heap)?)?;
        let intrinsic = CollectionMethod::from_name(name).unwrap();
        if matches!(&method, R::Object(obj) if obj.collection_function() == Some((kind, CollectionFunction::Method(intrinsic))))
            && !matches!(source,R::Object(o) if o.generator_iterable()?)
        {
            return Ok(UNDEFINED);
        }
        if !matches!(&method, R::Object(obj) if obj.is_callback()) {
            return Err(self.throw_type_error(error, site));
        }
        Ok(method)
    }

    /// `new Map(iterable)` and `new Set(iterable)`.
    pub(crate) fn construct_collection(
        &self,
        kind: CollectionKind,
        args: &[R],
        construct: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if !construct {
            return Err(self.throw_type_error(
                &format!(
                    "calling {} constructor without new is invalid",
                    constructor_name(kind)
                ),
                site,
            ));
        }
        let result = self.realm().create_collection(kind)?;
        let R::Object(target) = &result else {
            return Err(Error::Heap);
        };
        match args.first() {
            None => {}
            Some(source) if is_nullish(source) => {}
            Some(source) => self.add_items(target, kind, source, site)?,
        }
        Ok(result)
    }

    /// The adder the constructor calls for each element of the source.
    fn add_item(
        &self,
        target: &ObjectRef,
        kind: CollectionKind,
        item: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let added = match kind {
            CollectionKind::Set => self.realm().collection_put(target, item, None, site)?,
            CollectionKind::Map => {
                // Each entry must be an object; its "0" and "1" are the pair.
                let R::Object(entry) = item else {
                    return Err(self.not_iterable(site));
                };
                let key = entry.get(&[u16::from(b'0')])?;
                let value = entry.get(&[u16::from(b'1')])?;
                self.realm()
                    .collection_put(target, &key, Some(&value), site)?
            }
        };
        if added { Ok(()) } else { Err(self.full(site)) }
    }

    fn add_items(
        &self,
        target: &ObjectRef,
        kind: CollectionKind,
        source: &R,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let realm = self.realm();
        match source {
            R::String(_) | R::Rope(_) => {
                let units = source.try_string_units(HOST_STRING_LIMIT)?;
                let mut index = 0;
                while index < units.len() {
                    let end = index + code_point_len(&units, index);
                    let item = R::String(units[index..end].to_vec().into());
                    self.add_item(target, kind, &item, site)?;
                    index = end;
                }
                Ok(())
            }
            R::BigInt(_) | R::Symbol(_) => Err(unsupported(site)),
            // A String object iterates the string it holds.
            R::Object(object) if object.is_string_wrapper() => {
                if realm
                    .iterates_intrinsically(object.0.id, STRING_ITERATOR, false, Some("Type error"))
                    .map_err(|error| at_site(error, site))?
                    && let Some(text) = object.wrapped_text()
                {
                    return self.add_items(target, kind, &text, site);
                }
                Err(self.not_iterable(site))
            }
            R::Object(object) => {
                let id = object.0.id;
                if let Some(length) = realm.space.array_length(id).map_err(|_| Error::Heap)? {
                    if !realm
                        .iterates_intrinsically(id, ARRAY_VALUES, false, Some("Type error"))
                        .map_err(|error| at_site(error, site))?
                    {
                        return Err(self.not_iterable(site));
                    }
                    if length > MAX_SOURCE_ITEMS {
                        return Err(self.full(site));
                    }
                    for index in 0..length {
                        let key = index.to_string().encode_utf16().collect::<Vec<_>>();
                        let item = object.get(&key)?;
                        self.add_item(target, kind, &item, site)?;
                    }
                    return Ok(());
                }
                // A `Map`, a `Set` or one of their iterators, read as `for-of`
                // reads it. The iterator is the source's own or a fresh one.
                let Some(R::Object(iterator)) = realm
                    .open_collection_iteration(source, Some("Type error"))
                    .map_err(|error| at_site(error, site))?
                else {
                    return Err(self.not_iterable(site));
                };
                while let Some(item) = iterator.iterator_step()? {
                    self.add_item(target, kind, &item, site)?;
                }
                Ok(())
            }
            R::Scalar(_) => Err(self.not_iterable(site)),
            R::RegExp { .. } => Err(unsupported(site)),
        }
    }

    /// A `Map` or `Set` method. `args[0]` is the receiver, which the caller
    /// has checked is a collection that has `method`.
    pub(crate) fn collection_method(
        &self,
        method: CollectionMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = self.realm();
        let R::Object(target) = &args[0] else {
            return Err(Error::Property);
        };
        let id = target.0.id;
        let key = args.get(1).unwrap_or(&UNDEFINED);
        let heap = |_| Error::Heap;
        match method {
            CollectionMethod::Get => {
                let key = realm.collection_key(key, site)?;
                match realm.space.collection_get(id, &key).map_err(heap)? {
                    Some(value) => realm.load(value),
                    None => Ok(UNDEFINED),
                }
            }
            CollectionMethod::Has => {
                let key = realm.collection_key(key, site)?;
                let has = realm.space.collection_has(id, &key).map_err(heap)?;
                Ok(R::Scalar(Word::from_bool(has)))
            }
            CollectionMethod::Delete => {
                let key = realm.collection_key(key, site)?;
                let deleted = realm.space.collection_delete(id, &key).map_err(heap)?;
                Ok(R::Scalar(Word::from_bool(deleted)))
            }
            CollectionMethod::Clear => {
                realm.space.collection_clear(id).map_err(heap)?;
                Ok(UNDEFINED)
            }
            CollectionMethod::Set | CollectionMethod::Add => {
                let value =
                    (method == CollectionMethod::Set).then(|| args.get(2).unwrap_or(&UNDEFINED));
                if realm.collection_put(target, key, value, site)? {
                    Ok(args[0].clone())
                } else {
                    Err(self.full(site))
                }
            }
            CollectionMethod::GetOrInsert => {
                let collection_key = realm.collection_key(key, site)?;
                if let Some(value) = realm
                    .space
                    .collection_get(id, &collection_key)
                    .map_err(heap)?
                {
                    return realm.load(value);
                }
                let value = args.get(2).unwrap_or(&UNDEFINED);
                if !realm.collection_put(target, key, Some(value), site)? {
                    return Err(self.full(site));
                }
                Ok(value.clone())
            }
            CollectionMethod::Union
            | CollectionMethod::Intersection
            | CollectionMethod::Difference
            | CollectionMethod::SymmetricDifference
            | CollectionMethod::IsSubsetOf
            | CollectionMethod::IsSupersetOf
            | CollectionMethod::IsDisjointFrom => self.set_algebra(method, args, site),
        }
    }
}

fn is_nullish(value: &R) -> bool {
    value.as_scalar().is_some_and(Word::is_undefined_or_null)
}

/// The length in code units of the code point that starts at `index`.
fn code_point_len(units: &[u16], index: usize) -> usize {
    let is_pair = (0xd800..=0xdbff).contains(&units[index])
        && units
            .get(index + 1)
            .is_some_and(|low| (0xdc00..=0xdfff).contains(low));
    if is_pair { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objects::MAX_COLLECTION_ENTRIES;

    fn site() -> Site<'static> {
        Site {
            offset: 0,
            text: &[],
        }
    }

    fn cells(realm: &Rc<Realm>) -> usize {
        realm.space.vm().collect().unwrap();
        realm.space.vm().stats().unwrap().heap_cells
    }

    fn put(realm: &Rc<Realm>, map: &R, key: &R, value: &R) {
        let R::Object(target) = map else { panic!() };
        assert!(
            realm
                .collection_put(target, key, Some(value), site())
                .unwrap()
        );
    }

    // Keys and values the program stores are held by the collection alone,
    // and a collection that reaches itself goes away with its last register.
    #[test]
    fn collections_hold_their_contents_and_release_cycles() {
        let realm = Rc::new(Realm::default());
        // The prototypes are permanent and made on first use.
        realm.prototypes().unwrap();
        let baseline = cells(&realm);
        let map = realm.create_collection(CollectionKind::Map).unwrap();
        let set = realm.create_collection(CollectionKind::Set).unwrap();
        {
            let key = realm.create(None).unwrap();
            let value = realm.create(None).unwrap();
            put(&realm, &map, &key, &value);
            put(
                &realm,
                &map,
                &R::text("string key"),
                &R::text("string value"),
            );
            put(&realm, &map, &map, &set);
            put(&realm, &set, &set, &map);
        }
        // Churn until the realm collects on its own.
        for n in 0..20_000 {
            let junk = realm.create(None).unwrap();
            if n % 5_000 == 0 {
                put(&realm, &map, &R::text(&format!("k{n}")), &junk);
            }
        }
        let R::Object(target) = &map else { panic!() };
        assert_eq!(realm.space.collection_size(target.0.id), Ok(7));
        let held = realm
            .collection_key(&R::text("string key"), site())
            .unwrap();
        let value = realm
            .space
            .collection_get(target.0.id, &held)
            .unwrap()
            .unwrap();
        assert_eq!(realm.load(value).unwrap().to_string(), "string value");
        let live = cells(&realm);
        assert!(live > baseline + 7, "{live} cells with the contents held");
        drop((map, set, held));
        assert_eq!(cells(&realm), baseline);
    }

    // The key an entry retains is what iteration will later return, and
    // `Map.prototype.set` stores `-0` as `+0`.
    #[test]
    fn a_negative_zero_key_is_stored_as_positive_zero() {
        let realm = Rc::new(Realm::default());
        let map = realm.create_collection(CollectionKind::Map).unwrap();
        let negative = R::Scalar(Word::from_number_purified(-0.0));
        put(&realm, &map, &negative, &R::text("v"));
        put(
            &realm,
            &map,
            &R::Scalar(Word::from_number_purified(f64::NAN)),
            &negative,
        );
        let R::Object(target) = &map else { panic!() };
        let entries = realm.space.collection_entries(target.0.id).unwrap();
        let key = realm.load(entries[0].0).unwrap();
        let number = key.as_scalar().and_then(Word::as_number).unwrap();
        assert!(number == 0.0 && number.is_sign_positive(), "{number:?}");
        // A stored `-0` value is not normalized: only keys are.
        let value = realm.load(entries[1].1).unwrap();
        let number = value.as_scalar().and_then(Word::as_number).unwrap();
        assert!(number == 0.0 && number.is_sign_negative(), "{number:?}");
        assert!(
            realm
                .load(entries[1].0)
                .unwrap()
                .as_scalar()
                .unwrap()
                .as_number()
                .unwrap()
                .is_nan()
        );
    }

    #[test]
    fn bigint_keys_compare_by_value_and_survive_collection() {
        let realm = Rc::new(Realm::default());
        realm.prototypes().unwrap();
        let map = realm.create_collection(CollectionKind::Map).unwrap();
        let one = crate::interpreter::bigint::make(crate::bigint::BigInt::from_i64(1));
        let equal = crate::interpreter::bigint::make(crate::bigint::BigInt::from_i64(1));
        let number = R::Scalar(Word::from_i32(1));
        let string = R::text("1");
        put(&realm, &map, &one, &R::text("first"));
        put(&realm, &map, &equal, &R::text("second"));
        put(&realm, &map, &number, &R::text("number"));
        put(&realm, &map, &string, &R::text("string"));
        let R::Object(target) = &map else { panic!() };
        assert_eq!(realm.space.collection_size(target.0.id), Ok(3));

        // Drop every key and prune the realm's side tables. The entry's
        // retained BigInt cell must keep the value alive for iteration.
        drop((one, equal, number, string));
        realm.collect().unwrap();
        realm.prune();
        let fresh = crate::interpreter::bigint::make(crate::bigint::BigInt::from_i64(1));
        let key = realm.collection_key(&fresh, site()).unwrap();
        let value = realm
            .space
            .collection_get(target.0.id, &key)
            .unwrap()
            .unwrap();
        assert_eq!(realm.load(value).unwrap().to_string(), "second");
        let entries = realm.space.collection_entries(target.0.id).unwrap();
        let R::BigInt(key) = realm.load(entries[0].0).unwrap() else {
            panic!("the first entry is the BigInt key")
        };
        assert_eq!(key.to_string(), "1");
    }

    #[test]
    fn full_collections_are_reported_not_grown() {
        let realm = Rc::new(Realm::default());
        let set = realm.create_collection(CollectionKind::Set).unwrap();
        let R::Object(target) = &set else { panic!() };
        for n in 0..MAX_COLLECTION_ENTRIES {
            let key = Value::number(n as f64);
            assert!(
                realm
                    .space
                    .collection_set(target.0.id, CollectionKey::number(n as f64), key, key)
                    .unwrap()
            );
        }
        assert_eq!(
            realm.collection_put(target, &R::text("one too many"), None, site()),
            Ok(false)
        );
        assert_eq!(
            realm.space.collection_size(target.0.id),
            Ok(MAX_COLLECTION_ENTRIES)
        );
    }
}
