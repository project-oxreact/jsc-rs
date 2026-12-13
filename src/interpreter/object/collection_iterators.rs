// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. The Array.from error message for a
// non-function Symbol.iterator is adapted from WebKit
// Source/JavaScriptCore/builtins/ArrayConstructor.js. See ../WEBKIT-LICENSES.
//! `Map`, `Set`, `Array` and numeric typed-array iterators: `keys`, `values`,
//! `entries` and the iterator's `next`, plus what `for-of`, array destructuring,
//! `Array.from` and the `Map` and `Set` constructors do with a collection, an
//! array, a typed array or an iterator.
//!
//! An iterator is a cell of its own (see `objects/collection.rs`): a live
//! cursor over the collection's table or the array or typed array's changing
//! length and indexed elements, and a traced reference to its target. It
//! behaves as the native iterators do:
//!
//! - entries added to a collection after the iterator was made, or after it
//!   started, are seen; array and typed-array length growth and element
//!   changes are seen;
//! - deleted entries or array elements that have not been reached are skipped
//!   or read as `undefined` according to the target's semantics;
//! - a key deleted and added again is visited again, at the end;
//! - after `clear`, the entries added since are visited;
//! - once it reports `done` it stays done and no longer holds the target.
//!
//! A `Map` is iterated as `[key, value]` pairs, a `Set` as its values, an array
//! as its indexes, values or `[index, value]` pairs, and a typed array as its
//! view-relative indexes, values or pairs, as their intrinsic iterators do. A
//! typed array whose buffer has detached or shrunk below the view reports the
//! native `TypeError` on `next`, and a fixed-length view can resume after the
//! buffer grows back. Iterating a collection, an array iterator, or an
//! iterator, goes through the same intrinsic `op_iterator_open` and
//! `op_iterator_next` path as arrays, so nothing here looks up a method or runs
//! user code.
//!
//! # Limits
//!
//! A script `Symbol.iterator` function, `return` and iterator helpers remain
//! unsupported. The built-in `Symbol.iterator` members are real properties
//! (Map and Set prototypes, array and iterator prototypes) and a source is
//! iterated intrinsically only while it still resolves to them.
//! The non-mapping form of `Array.from` drains its input, at
//! most [`MAX_DRAIN_ITEMS`] items, so a collection (itself bounded) always fits.
//! BigInt typed-array constructors are not exposed.

use super::iteration::{ARRAY_VALUES, IDENTITY};
use super::typed::OUT_OF_BOUNDS_VIEW;
use super::*;
use crate::bigint::BigInt;
use crate::buffers;
use crate::objects::{CollectionKind, IterationKind, IterationStep};

/// The message of the `TypeError` when `Array.from` finds a `Symbol.iterator`
/// that is not a function.
pub(super) const ARRAY_FROM_ITERATOR: &str = "Array.from requires that the property of the first argument, items[Symbol.iterator], when exists, be a function";

/// The most items `Array.from` takes from a collection or an iterator.
pub(super) const MAX_DRAIN_ITEMS: usize = 1 << 20;

/// The calls that make or advance a collection iterator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IteratorMethod {
    Keys,
    Values,
    Entries,
    Next,
}

/// Whether a receiver has the method it is called on.
pub(crate) enum Receiver {
    Valid,
    /// It has no such method, so the call is a `TypeError`.
    Missing,
}

impl IteratorMethod {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "keys" => Self::Keys,
            "values" => Self::Values,
            "entries" => Self::Entries,
            "next" => Self::Next,
            _ => return None,
        })
    }

    pub(crate) fn receiver(self, value: &R) -> Receiver {
        let R::Object(object) = value else {
            return Receiver::Missing;
        };
        match self {
            Self::Next if object.is_collection_iterator() || object.is_array_iterator() => {
                Receiver::Valid
            }
            Self::Next => Receiver::Missing,
            _ if object.collection_kind().is_some() => Receiver::Valid,
            _ if object.is_array().unwrap_or(false) => Receiver::Valid,
            _ if object.is_typed_array() => Receiver::Valid,
            _ => Receiver::Missing,
        }
    }
}

impl ObjectRef {
    pub(crate) fn is_collection_iterator(&self) -> bool {
        let Root { realm, id, .. } = &*self.0;
        realm
            .space
            .collection_iterator(*id)
            .is_ok_and(|iterator| iterator.is_some())
    }

    pub(crate) fn is_array_iterator(&self) -> bool {
        let Root { realm, id, .. } = &*self.0;
        realm
            .space
            .array_iterator(*id)
            .is_ok_and(|mode| mode.is_some())
    }

    /// The next item an iterator yields, or `None` when it is exhausted.
    pub(super) fn iterator_step(&self) -> Result<Option<R>, Error> {
        if self.is_array_iterator() {
            return self.array_iterator_step(None);
        }
        if self.is_regexp_string_iterator() {
            return self.regexp_string_iterator_step_at(0);
        }
        self.collection_iterator_step()
    }

    /// Like [`Self::iterator_step`], but reports an out-of-bounds typed view as
    /// a catchable exception at the VM instruction `offset`.
    pub(super) fn iterator_step_at(&self, offset: usize) -> Result<Option<R>, Error> {
        if self.is_array_iterator() {
            return self.array_iterator_step(Some(offset));
        }
        if self.is_regexp_string_iterator() {
            return self.regexp_string_iterator_step_at(offset);
        }
        self.collection_iterator_step()
    }

    fn collection_iterator_step(&self) -> Result<Option<R>, Error> {
        let Root { realm, id, .. } = &*self.0;
        match realm
            .space
            .collection_iterator_next(*id)
            .map_err(|_| Error::Heap)?
        {
            IterationStep::Done => Ok(None),
            IterationStep::Item { mode, key, value } => Ok(Some(match mode {
                IterationKind::Keys => realm.load(key)?,
                IterationKind::Values => realm.load(value)?,
                IterationKind::Entries => realm.pair(key, value)?,
            })),
        }
    }

    /// One live array-iterator step. Each call re-reads the target's length and
    /// current indexed property. Reaching the end releases the target for good.
    /// A typed array that is detached or out of bounds reports the native
    /// `TypeError` instead of advancing.
    fn array_iterator_step(&self, offset: Option<usize>) -> Result<Option<R>, Error> {
        let realm = &self.0.realm;
        let Some((mode, target, index)) = realm
            .space
            .array_iterator_state(self.0.id)
            .map_err(|_| Error::Heap)?
        else {
            return Err(Error::Property);
        };
        let Some(target) = target else {
            return Ok(None);
        };
        let R::Object(object) = realm.load(target)? else {
            return Err(Error::Property);
        };

        let length;
        let value;
        if object.is_array()? {
            length = u64::from(object.array_length()?);
            if u64::from(index) >= length {
                realm
                    .space
                    .array_iterator_update(self.0.id, index, None)
                    .map_err(|_| Error::Heap)?;
                return Ok(None);
            }
            value = object.array_get(index)?;
        } else if let Some(view) = object.typed_array_view() {
            if view.is_detached() || view.is_out_of_bounds() {
                return Err(match offset {
                    Some(offset) => Error::Thrown {
                        offset,
                        value: realm.exception("TypeError", R::text(OUT_OF_BOUNDS_VIEW))?,
                    },
                    None => {
                        realm.refuse("TypeError", OUT_OF_BOUNDS_VIEW);
                        Error::Property
                    }
                });
            }
            length = view.length() as u64;
            if u64::from(index) >= length {
                realm
                    .space
                    .array_iterator_update(self.0.id, index, None)
                    .map_err(|_| Error::Heap)?;
                return Ok(None);
            }
            value = match view.get(u64::from(index)) {
                Some(buffers::Value::Number(number)) => Word::from_number_purified(number).into(),
                Some(buffers::Value::BigInt64(value)) => {
                    crate::interpreter::bigint::make(BigInt::from_i64(value))
                }
                Some(buffers::Value::BigUint64(value)) => {
                    crate::interpreter::bigint::make(BigInt::from_u64(value))
                }
                None => Word::UNDEFINED.into(),
            };
        } else {
            return Err(Error::Property);
        }

        let item = match mode {
            IterationKind::Keys => R::Scalar(Word::from_u32(index)),
            IterationKind::Values => value,
            IterationKind::Entries => {
                let stored = realm.store(value)?;
                realm.pair(Value::Scalar(Word::from_u32(index)), stored)?
            }
        };
        let next = index.checked_add(1).ok_or(Error::StringLimit)?;
        realm
            .space
            .array_iterator_update(self.0.id, next, Some(target))
            .map_err(|_| Error::Heap)?;
        Ok(Some(item))
    }
}

impl Realm {
    /// A fresh `[key, value]` array. The values are the table's own cells.
    fn pair(self: &Rc<Self>, key: Value, value: Value) -> Result<R, Error> {
        // Rooted for the allocation, which may collect.
        let (key_root, value_root) = (self.load(key)?, self.load(value)?);
        let array = self.create(Some(2))?;
        let id = array.object()?.0.id;
        for (index, cell) in [key, value].into_iter().enumerate() {
            let stored =
                self.space
                    .create_data_property(id, &PropertyKey::from(index.to_string()), cell);
            if !matches!(stored, Ok(true)) {
                return Err(Error::Heap);
            }
        }
        drop((key_root, value_root));
        Ok(array)
    }

    fn collection_iterator(
        self: &Rc<Self>,
        target: &ObjectRef,
        mode: IterationKind,
    ) -> Result<R, Error> {
        let flavor = target.collection_kind().ok_or(Error::Property)?;
        self.collect()?;
        let roots = self.prototypes()?;
        let proto = match flavor {
            CollectionKind::Map => roots.map_iterator,
            CollectionKind::Set => roots.set_iterator,
        };
        let id = self
            .space
            .new_collection_iterator(Some(proto), target.0.id, mode)
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    /// A fresh live iterator over the array or numeric typed array `target`.
    fn array_iterator(
        self: &Rc<Self>,
        target: &ObjectRef,
        mode: IterationKind,
    ) -> Result<R, Error> {
        if let Some(view) = target.typed_array_view()
            && (view.is_detached() || view.is_out_of_bounds())
        {
            self.refuse("TypeError", OUT_OF_BOUNDS_VIEW);
            return Err(Error::Property);
        }
        self.collect()?;
        let roots = self.prototypes()?;
        let id = self
            .space
            .new_array_iterator(Some(roots.array_iterator), target.0.id, mode)
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    /// The iterator `for-of` and destructuring use: a new one over a `Map`
    /// (entries), a `Set` (values) or a typed array (values), an array
    /// iterator itself, an iterator itself, and `None` for anything else.
    ///
    /// The source is iterated only while its `Symbol.iterator` is the built-in
    /// one. A function in its place is unsupported. A replacement that is not
    /// a function makes `not_callable` the message of a `TypeError`, or no
    /// iterator when that is `None`.
    pub(super) fn open_collection_iteration(
        self: &Rc<Self>,
        source: &R,
        not_callable: Option<&'static str>,
    ) -> Result<Option<R>, Error> {
        let R::Object(object) = source else {
            return Ok(None);
        };
        // The source is iterated intrinsically only while its
        // `Symbol.iterator` is still the built-in one.
        let gate = |expected, absent_ok| -> Result<bool, Error> {
            self.iterates_intrinsically(object.identity(), expected, absent_ok, not_callable)
        };
        if object.is_collection_iterator()
            || object.is_array_iterator()
            || object.is_regexp_string_iterator()
        {
            return Ok(gate(IDENTITY, false)?.then(|| source.clone()));
        }
        match object.collection_kind() {
            Some(CollectionKind::Map) => {
                if !gate(
                    (
                        CollectionKind::Map,
                        CollectionFunction::Iterator(IteratorMethod::Entries),
                    ),
                    false,
                )? {
                    return Ok(None);
                }
                self.collection_iterator(object, IterationKind::Entries)
                    .map(Some)
            }
            Some(CollectionKind::Set) => {
                if !gate(
                    (
                        CollectionKind::Set,
                        CollectionFunction::Iterator(IteratorMethod::Values),
                    ),
                    false,
                )? {
                    return Ok(None);
                }
                self.collection_iterator(object, IterationKind::Values)
                    .map(Some)
            }
            None if object.is_typed_array() => {
                if !gate(ARRAY_VALUES, true)? {
                    return Ok(None);
                }
                self.array_iterator(object, IterationKind::Values).map(Some)
            }
            None => Ok(None),
        }
    }

    /// Every item of a collection, collection iterator, array iterator or
    /// typed array, for `Array.from`. `None` when the object is none of those.
    /// Fails past [`MAX_DRAIN_ITEMS`].
    pub(super) fn drain_collection(
        self: &Rc<Self>,
        source: &ObjectRef,
    ) -> Result<Option<Vec<R>>, Error> {
        let Some(R::Object(iterator)) =
            self.open_collection_iteration(&R::Object(source.clone()), Some(ARRAY_FROM_ITERATOR))?
        else {
            return Ok(None);
        };
        let mut items = Vec::new();
        while let Some(item) = iterator.iterator_step()? {
            if items.len() == MAX_DRAIN_ITEMS {
                return Err(Error::StringLimit);
            }
            items.push(item);
        }
        Ok(Some(items))
    }
}

impl Runtime<'_> {
    /// Extracted methods keep their original receiver check even when
    /// borrowed from another prototype or invoked through call or apply.
    pub(in crate::interpreter) fn call_collection_function(
        &self,
        function: (CollectionKind, CollectionFunction),
        receiver: &R,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let offset = site.offset;
        if matches!(function.1, CollectionFunction::Array(_)) {
            self.check_object_receiver(receiver, site)?;
        }
        // A refused operation, such as stepping an out-of-bounds typed array
        // iterator, is the exception it recorded.
        match self.run_collection_function(function, receiver, args, offset) {
            Err(Error::Property) => Err(Error::Thrown {
                offset,
                value: self.realm().property_error()?,
            }),
            other => other,
        }
    }

    fn run_collection_function(
        &self,
        (kind, method): (CollectionKind, CollectionFunction),
        receiver: &R,
        args: &[R],
        offset: usize,
    ) -> Result<R, Error> {
        match method {
            CollectionFunction::Identity => return Ok(receiver.clone()),
            CollectionFunction::Symbol(method) => {
                return self.symbol_method(method, args, Site { offset, text: &[] });
            }
            CollectionFunction::RegExpEscape => {
                let value = args.first().unwrap_or(&R::Scalar(Word::UNDEFINED));
                return self.regexp_escape(value, Site { offset, text: &[] });
            }
            CollectionFunction::RegExpProtoFlag(flag, message) => {
                let value = self
                    .realm()
                    .regexp_proto_flag_value(receiver, flag, message)
                    .map_err(|error| self.fail(error, Site { offset, text: &[] }))?;
                return self.realm().load(value).map_err(|_| Error::Heap);
            }
            CollectionFunction::RegExpProtoSource => {
                let value = self
                    .realm()
                    .regexp_proto_source_value(receiver)
                    .map_err(|error| self.fail(error, Site { offset, text: &[] }))?;
                return self.realm().load(value).map_err(|_| Error::Heap);
            }
            CollectionFunction::RegExpProtoFlags => {
                let value = self
                    .realm()
                    .regexp_proto_flags_value(receiver)
                    .map_err(|error| self.fail(error, Site { offset, text: &[] }))?;
                return self.realm().load(value).map_err(|_| Error::Heap);
            }
            CollectionFunction::SymbolPrototype(method) => {
                return self.symbol_prototype_method(method, receiver, offset);
            }
            CollectionFunction::PrimitivePrototype(method) => {
                return self.primitive_method(method, receiver, args, Site { offset, text: &[] });
            }
            CollectionFunction::NumberStatic(method) => {
                return self.number_static(method, args);
            }
            CollectionFunction::BigIntStatic(method) => {
                return self.bigint_static(method, args, Site { offset, text: &[] });
            }
            CollectionFunction::StringIterator => {
                return Err(Error::Unsupported {
                    offset,
                    opcode: "string iterator object",
                });
            }
            CollectionFunction::ArrayNext => {
                return match receiver {
                    R::Object(object) if object.is_array_iterator() => {
                        self.iterator_method(IteratorMethod::Next, std::slice::from_ref(receiver))
                    }
                    _ => Err(self.throw_type_error(
                        "%ArrayIteratorPrototype%.next requires that |this| be an Array Iterator instance",
                        Site { offset, text: &[] },
                    )),
                };
            }
            CollectionFunction::RegExpStringNext => {
                return match receiver {
                    R::Object(object) if object.is_regexp_string_iterator() => {
                        self.iterator_result(object)
                    }
                    R::Object(_) => Err(self.throw_type_error(
                        "%RegExpStringIteratorPrototype%.next requires |this| to be a RegExp String Iterator instance",
                        Site { offset, text: &[] },
                    )),
                    _ => Err(self.throw_type_error(
                        "%RegExpStringIteratorPrototype%.next requires |this| to be an Object",
                        Site { offset, text: &[] },
                    )),
                };
            }
            // Array iterators over other array-likes would be generic reads.
            CollectionFunction::Array(op) => {
                let iterable = matches!(receiver, R::Object(object)
                    if object.is_array().unwrap_or(false) || object.is_typed_array());
                if !iterable {
                    return Err(Error::Unsupported {
                        offset,
                        opcode: "op_call",
                    });
                }
                return self.iterator_method(op, std::slice::from_ref(receiver));
            }
            CollectionFunction::Iterator(_) | CollectionFunction::Method(_) => {}
        }
        let next = method == CollectionFunction::Iterator(IteratorMethod::Next);
        let actual = match receiver {
            R::Object(obj) if next => {
                let root = &*obj.0;
                root.realm
                    .space
                    .collection_iterator(root.id)
                    .map_err(|_| Error::Heap)?
                    .map(|(flavor, _)| flavor)
            }
            _ => receiver.collection_kind(),
        };
        if actual != Some(kind) {
            let message = match (kind, next) {
                (CollectionKind::Map, true) => {
                    "%MapIteratorPrototype%.next requires that |this| be a Map Iterator instance"
                }
                (CollectionKind::Set, true) => {
                    "%SetIteratorPrototype%.next requires that |this| be a Set Iterator instance"
                }
                (CollectionKind::Map, false) => "Map operation called on non-Map object",
                (CollectionKind::Set, false) => "Set operation called on non-Set object",
            };
            return Err(self.throw_type_error(message, Site { offset, text: &[] }));
        }
        match method {
            CollectionFunction::Array(_)
            | CollectionFunction::Identity
            | CollectionFunction::ArrayNext
            | CollectionFunction::RegExpStringNext
            | CollectionFunction::Symbol(_)
            | CollectionFunction::RegExpEscape
            | CollectionFunction::RegExpProtoFlag(_, _)
            | CollectionFunction::RegExpProtoSource
            | CollectionFunction::RegExpProtoFlags
            | CollectionFunction::SymbolPrototype(_)
            | CollectionFunction::PrimitivePrototype(_)
            | CollectionFunction::NumberStatic(_)
            | CollectionFunction::BigIntStatic(_)
            | CollectionFunction::StringIterator => unreachable!(),
            CollectionFunction::Iterator(op) => {
                self.iterator_method(op, std::slice::from_ref(receiver))
            }
            CollectionFunction::Method(op) => {
                let mut inputs = vec![receiver.clone()];
                inputs.extend(args.iter().take(2).cloned());
                self.collection_method(op, &inputs, Site { offset, text: &[] })
            }
        }
    }

    /// `keys`, `values`, `entries` and `next`. `args[0]` is the receiver,
    /// which the caller has checked with [`IteratorMethod::receiver`].
    pub(crate) fn iterator_method(&self, method: IteratorMethod, args: &[R]) -> Result<R, Error> {
        let realm = self.realm();
        let R::Object(receiver) = &args[0] else {
            return Err(Error::Property);
        };
        let mode = match method {
            IteratorMethod::Keys => IterationKind::Keys,
            IteratorMethod::Values => IterationKind::Values,
            IteratorMethod::Entries => IterationKind::Entries,
            IteratorMethod::Next => return self.iterator_result(receiver),
        };
        if receiver.collection_kind().is_some() {
            return realm.collection_iterator(receiver, mode);
        }
        if receiver.is_array()? || receiver.is_typed_array() {
            return realm.array_iterator(receiver, mode);
        }
        Err(Error::Property)
    }

    /// The `{ value, done }` object `next` returns.
    fn iterator_result(&self, iterator: &ObjectRef) -> Result<R, Error> {
        let item = iterator.iterator_step()?;
        let result = self.realm().create(None)?;
        let object = result.object()?;
        let done = item.is_none();
        let value = item.unwrap_or(R::Scalar(Word::UNDEFINED));
        object.put(PropertyKey::from("value"), value, true, true)?;
        object.put(
            PropertyKey::from("done"),
            R::Scalar(Word::from_bool(done)),
            true,
            true,
        )?;
        Ok(result)
    }
}

// A collection never holds more than `Array.from` will drain, so the limit is
// a guard against a bug rather than a way for a script to fail.
const _: () = assert!(MAX_DRAIN_ITEMS >= crate::objects::MAX_COLLECTION_ENTRIES);

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(realm: &Rc<Realm>) -> usize {
        realm.space.vm().collect().unwrap();
        realm.space.vm().stats().unwrap().heap_cells
    }

    fn fill(realm: &Rc<Realm>, map: &R, count: usize) {
        let R::Object(target) = map else { panic!() };
        for n in 0..count {
            let key = R::text(&format!("k{n}"));
            let value = realm.create(None).unwrap();
            let site = Site {
                offset: 0,
                text: &[],
            };
            assert!(
                realm
                    .collection_put(target, &key, Some(&value), site)
                    .unwrap()
            );
        }
    }

    #[test]
    fn steps_yield_the_tables_own_cells_and_leak_nothing() {
        let realm = Rc::new(Realm::default());
        realm.prototypes().unwrap();
        let baseline = cells(&realm);
        {
            let map = realm.create_collection(CollectionKind::Map).unwrap();
            fill(&realm, &map, 3);
            let R::Object(target) = &map else { panic!() };
            let R::Object(iterator) = realm
                .collection_iterator(target, IterationKind::Entries)
                .unwrap()
            else {
                panic!()
            };
            assert!(iterator.is_collection_iterator() && !target.is_collection_iterator());
            let mut seen = Vec::new();
            while let Some(R::Object(pair)) = iterator.iterator_step().unwrap() {
                let key = pair.get(&[u16::from(b'0')]).unwrap();
                let value = pair.get(&[u16::from(b'1')]).unwrap();
                assert_eq!(pair.array_length().unwrap(), 2);
                assert!(matches!(value, R::Object(_)));
                seen.push(key.to_string());
            }
            assert_eq!(seen, ["k0", "k1", "k2"]);
            assert!(iterator.iterator_step().unwrap().is_none());
            // A map drains to one fresh pair per entry.
            let again = realm
                .drain_collection(target)
                .unwrap()
                .expect("a map drains");
            assert_eq!(again.len(), 3);
        }
        assert_eq!(cells(&realm), baseline);
    }

    #[test]
    fn only_collections_and_iterators_are_drained() {
        let realm = Rc::new(Realm::default());
        let plain = realm.create(None).unwrap();
        let R::Object(plain) = &plain else { panic!() };
        assert!(realm.drain_collection(plain).unwrap().is_none());
        assert!(
            realm
                .open_collection_iteration(&R::text("text"), None)
                .unwrap()
                .is_none()
        );
        let set = realm.create_collection(CollectionKind::Set).unwrap();
        let R::Object(target) = &set else { panic!() };
        // An iterator is its own iterable, so loops share its place.
        let iterator = realm
            .open_collection_iteration(&set, None)
            .unwrap()
            .expect("a set opens an iterator");
        assert_ne!(iterator, set);
        assert_eq!(
            realm.open_collection_iteration(&iterator, None).unwrap(),
            Some(iterator.clone())
        );
        assert_eq!(realm.drain_collection(target).unwrap(), Some(vec![]));
    }
}
