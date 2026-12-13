// SPDX-License-Identifier: BSD-3-Clause
//! `Map` and `Set` storage for compiled scripts. Constructors process
//! iterables in compiler/direct.rs, including user adders and entry getters.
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
//! `RangeError`. Weak tables have separate storage and prototype methods.

use super::*;
use crate::interpreter::{BuiltinFrame, HOST_STRING_LIMIT, WellKnown};
use crate::objects::{CollectionKey, CollectionKind};
use crate::property::Descriptor;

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

/// Strong and weak constructors share iterator consumption and new.target
/// handling, but their prototypes and internal table brands are distinct.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum CollectionConstructor {
    Strong(CollectionKind),
    Weak(CollectionKind),
}

impl CollectionConstructor {
    pub(crate) fn kind(self) -> CollectionKind {
        match self {
            Self::Strong(k) | Self::Weak(k) => k,
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Strong(k) => constructor_name(k),
            Self::Weak(CollectionKind::Map) => "WeakMap",
            Self::Weak(CollectionKind::Set) => "WeakSet",
        }
    }
}

const fn constructor_name(kind: CollectionKind) -> &'static str {
    match kind {
        CollectionKind::Map => "Map",
        CollectionKind::Set => "Set",
    }
}

fn collection_prototype(roots: prototypes::Prototypes, kind: CollectionKind) -> Value {
    match kind {
        CollectionKind::Map => roots.map,
        CollectionKind::Set => roots.set,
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
    pub(super) fn install_collection_methods(
        self: &Rc<Self>,
        prototype: Value,
        iterator: Value,
        function: Value,
        kind: CollectionKind,
    ) -> Result<(), ObjError> {
        use CollectionFunction as F;
        let map = kind == CollectionKind::Map;
        let method = |name, length, method| {
            self.register_builtin(
                self.space.new_object(Some(function))?,
                name,
                length,
                kind,
                method,
            )
        };
        let data = |value| Descriptor::data(Some(value), Some(true), Some(false), Some(true));
        let values = method("values", 0, F::Iterator(IteratorMethod::Values))?;
        let entries = method("entries", 0, F::Iterator(IteratorMethod::Entries))?;
        // Install in property enumeration order. Set.keys and Set.values
        // share an identity, as do @@iterator and the default iteration method.
        for name in [
            "add",
            "clear",
            "delete",
            "entries",
            "forEach",
            "get",
            "has",
            "keys",
            "set",
            "getOrInsert",
            "getOrInsertComputed",
            "size",
            "values",
            "union",
            "intersection",
            "difference",
            "symmetricDifference",
            "isSubsetOf",
            "isSupersetOf",
            "isDisjointFrom",
        ] {
            let descriptor = match name {
                "entries" => data(entries),
                "keys" if !map => data(values),
                "keys" => data(method(name, 0, F::Iterator(IteratorMethod::Keys))?),
                "values" => data(values),
                "forEach" => data(method(
                    name,
                    1,
                    F::BuiltinFrame(BuiltinFrame::CollectionForEach(kind)),
                )?),
                "getOrInsertComputed" if map => data(method(
                    name,
                    2,
                    F::BuiltinFrame(BuiltinFrame::MapGetOrInsertComputed),
                )?),
                "getOrInsertComputed" => continue,
                "union" if !map => data(method(name, 1, F::BuiltinFrame(BuiltinFrame::SetUnion))?),
                "intersection" if !map => data(method(
                    name,
                    1,
                    F::BuiltinFrame(BuiltinFrame::SetIntersection),
                )?),
                "difference" if !map => data(method(
                    name,
                    1,
                    F::BuiltinFrame(BuiltinFrame::SetDifference),
                )?),
                "symmetricDifference" if !map => data(method(
                    name,
                    1,
                    F::BuiltinFrame(BuiltinFrame::SetSymmetricDifference),
                )?),
                "isSubsetOf" if !map => data(method(
                    name,
                    1,
                    F::BuiltinFrame(BuiltinFrame::SetIsSubsetOf),
                )?),
                "isSupersetOf" if !map => data(method(
                    name,
                    1,
                    F::BuiltinFrame(BuiltinFrame::SetIsSupersetOf),
                )?),
                "isDisjointFrom" if !map => data(method(
                    name,
                    1,
                    F::BuiltinFrame(BuiltinFrame::SetIsDisjointFrom),
                )?),
                "size" => {
                    let size = self.space.new_function(
                        Rc::new(move |space, call| {
                            if space.collection_kind(call.this)? != Some(kind) {
                                return Err(ObjError::TypeError(if map {
                                    "Map operation called on non-Map object"
                                } else {
                                    "Set operation called on non-Set object"
                                }));
                            }
                            Ok(Value::number(space.collection_size(call.this)? as f64))
                        }),
                        vec![],
                    )?;
                    self.space.set_prototype_of(size, Some(function))?;
                    self.register_builtin(size, "get size", 0, kind, F::Size)?;
                    Descriptor::accessor(Some(size), None, Some(false), Some(true))
                }
                _ => {
                    let op = CollectionMethod::from_name(name).unwrap();
                    if !op.applies_to(kind) {
                        continue;
                    }
                    let length = match op {
                        CollectionMethod::Set | CollectionMethod::GetOrInsert => 2,
                        CollectionMethod::Clear => 0,
                        _ => 1,
                    };
                    data(method(name, length, F::Method(op))?)
                }
            };
            self.space
                .define_own_property(prototype, &name.into(), &descriptor)?;
        }
        self.space.define_own_property(
            prototype,
            &self.well_known_key(WellKnown::Iterator)?,
            &data(if map { entries } else { values }),
        )?;
        self.space.define_own_property(
            iterator,
            &"next".into(),
            &data(method("next", 0, F::Iterator(IteratorMethod::Next))?),
        )?;
        self.define_tag(prototype, constructor_name(kind))
    }

    pub(super) fn install_collection_constructor(
        self: &Rc<Self>,
        global: Value,
        prototype: Value,
        function: Value,
        kind: CollectionConstructor,
    ) -> Result<Value, ObjError> {
        let name = kind.name();
        let constructor =
            self.dynamic_intrinsic(function, name, HostConstructor::Collection(kind))?;
        for (owner, key, value, writable) in [
            (global, name, constructor, true),
            (constructor, "prototype", prototype, false),
            (prototype, "constructor", constructor, true),
        ] {
            self.space.define_own_property(
                owner,
                &key.into(),
                &crate::property::Descriptor::data(
                    Some(value),
                    Some(writable),
                    Some(false),
                    Some(writable),
                ),
            )?;
        }
        if matches!(kind, CollectionConstructor::Weak(_)) {
            return Ok(constructor);
        }
        if kind == CollectionConstructor::Strong(CollectionKind::Map) {
            let group_by = self.function_value(
                function,
                "groupBy",
                2,
                CollectionFunction::BuiltinFrame(BuiltinFrame::MapGroupBy),
            )?;
            self.space.define_own_property(
                constructor,
                &"groupBy".into(),
                &Descriptor::data(Some(group_by), Some(true), Some(false), Some(true)),
            )?;
        }
        self.install_species(constructor, function)?;
        Ok(constructor)
    }

    pub(super) fn create_collection(self: &Rc<Self>, kind: CollectionKind) -> Result<R, Error> {
        self.create_collection_with_prototype(kind, collection_prototype(self.prototypes()?, kind))
    }

    fn create_collection_with_prototype(
        self: &Rc<Self>,
        kind: CollectionKind,
        proto: Value,
    ) -> Result<R, Error> {
        self.collect()?;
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

    /// Called after the observable adder Get and before GetIterator.
    pub(crate) fn collection_adder(
        &self,
        kind: CollectionConstructor,
        method: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        if matches!(method,R::Object(f) if f.is_callable()?) {
            return Ok(method.clone());
        }
        let adder = match kind.kind() {
            CollectionKind::Map => "set",
            CollectionKind::Set => "add",
        };
        Err(self.throw_type_error(
            &format!(
                "'{adder}' property of a {} should be callable.",
                kind.name()
            ),
            site,
        ))
    }

    pub(crate) fn collection_source_limit(
        &self,
        iterator: &R,
        mode: &R,
        site: Site<'_>,
    ) -> Result<R, Error> {
        // Only a proven intrinsic cursor has an inspectable remaining size.
        if mode.as_scalar().is_some_and(Word::is_boolean)
            && let R::Object(it) = iterator
            && let Some((_, Some(id), index)) = self
                .realm()
                .space
                .array_iterator_state(it.identity())
                .map_err(|_| Error::Heap)?
            && let Some(length) = self
                .realm()
                .space
                .array_length(id)
                .map_err(|_| Error::Heap)?
            && length.saturating_sub(index) > MAX_SOURCE_ITEMS
        {
            return Err(self.full(site));
        }
        Ok(UNDEFINED)
    }

    pub(crate) fn collection_call_error(
        &self,
        kind: CollectionConstructor,
        site: Site<'_>,
    ) -> Error {
        self.throw_type_error(
            &format!("calling {} constructor without new is invalid", kind.name()),
            site,
        )
    }

    pub(crate) fn allocate_collection(
        &self,
        kind: CollectionConstructor,
        target: &R,
        prototype: &R,
    ) -> Result<R, Error> {
        let realm = self.realm();
        let proto = match prototype {
            R::Object(o) if o.is_proxy() => return Err(super::proxy::unsupported()),
            R::Object(o) => o.identity(),
            _ => {
                let roots = realm.constructor_roots(target)?;
                match kind {
                    CollectionConstructor::Strong(k) => collection_prototype(roots, k),
                    CollectionConstructor::Weak(CollectionKind::Map) => roots.weak_map,
                    CollectionConstructor::Weak(CollectionKind::Set) => roots.weak_set,
                }
            }
        };
        match kind {
            CollectionConstructor::Strong(k) => realm.create_collection_with_prototype(k, proto),
            CollectionConstructor::Weak(k) => {
                realm.collect()?;
                let id = realm
                    .space
                    .new_weak_collection(Some(proto), k)
                    .map_err(|_| Error::Heap)?;
                realm.load(id)
            }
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
