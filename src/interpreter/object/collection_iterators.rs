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
//! buffer grows back. The synchronous consumers cache the actual next
//! method and use these cursors when that method and receiver match.
//! Iterator helpers and BigInt typed-array constructors remain separate.

use super::iteration::IDENTITY;
use super::proxy::runs_script;
use super::typed::OUT_OF_BOUNDS_VIEW;
use super::*;
use crate::bigint::BigInt;
use crate::buffers;
use crate::compiler::ArrayNextStep;
use crate::objects::{CollectionKind, IterationKind, IterationStep};

/// The message of the `TypeError` when `Array.from` finds a `Symbol.iterator`
/// that is not a function.
pub(super) const ARRAY_FROM_ITERATOR: &str = "Array.from requires that the property of the first argument, items[Symbol.iterator], when exists, be a function";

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
            Self::Next
                if object.is_collection_iterator()
                    || object.is_array_iterator()
                    || object.is_string_iterator() =>
            {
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

    /// Whether this array iterator's next step reads through a proxy or a
    /// getter, which only a VM frame can do.
    pub(in crate::interpreter) fn array_next_runs_script(&self) -> bool {
        let realm = &self.0.realm;
        let Ok(Some((mode, Some(target), index))) = realm.space.array_iterator_state(self.0.id)
        else {
            return false;
        };
        let Ok(R::Object(target)) = realm.load(target) else {
            return false;
        };
        let length: Vec<u16> = "length".encode_utf16().collect();
        target.is_proxy()
            || runs_script(&target, "length")
            // An object length converts through its own hooks.
            || (!target.has_array_storage() && matches!(target.get(&length), Ok(R::Object(_))))
            || (mode != IterationKind::Keys && runs_script(&target, &index.to_string()))
    }

    /// The next item an iterator yields, or `None` when it is exhausted.
    pub(super) fn iterator_step(&self) -> Result<Option<R>, Error> {
        if self.is_array_iterator() {
            return self.array_iterator_step(None);
        }
        if self.is_string_iterator() {
            return self.string_iterator_step();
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
        if self.is_string_iterator() {
            return self.string_iterator_step();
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
        // A proxy of an array is observable, like any accessor target.
        if object.is_proxy() {
            return Err(Error::Unsupported {
                offset: offset.unwrap_or(0),
                opcode: "array iterator accessor in direct next",
            });
        }
        if object.is_array()? {
            length = u64::from(object.array_length()?);
            if u64::from(index) >= length {
                realm
                    .space
                    .array_iterator_update(self.0.id, index, None)
                    .map_err(|_| Error::Heap)?;
                return Ok(None);
            }
            value = if mode == IterationKind::Keys {
                Word::UNDEFINED.into()
            } else {
                object.array_get(index)?
            };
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
            // Direct host calls can read data properties. A consumer that
            // can suspend runs these Gets in bytecode instead.
            let data_only = |error| match error {
                Error::Accessor(_) => Error::Unsupported {
                    offset: offset.unwrap_or(0),
                    opcode: "array iterator accessor in direct next",
                },
                other => other,
            };
            if index >= object.iteration_length().map_err(data_only)? {
                realm
                    .space
                    .array_iterator_update(self.0.id, index, None)
                    .map_err(|_| Error::Heap)?;
                return Ok(None);
            }
            value = if mode == IterationKind::Keys {
                Word::UNDEFINED.into()
            } else {
                realm
                    .read_property(&R::Object(object), &Word::from_u32(index).into())
                    .map_err(data_only)?
            };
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
        // Root the cells themselves for the allocation, which may collect:
        // loading a string cell copies its text and keeps no hold on it.
        let root = |cell: Value| match cell {
            Value::Scalar(_) => Ok(None),
            Value::Cell(_) => self.root(cell).map(Some),
        };
        let roots = (root(key)?, root(value)?);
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
        drop(roots);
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

    /// The method was already read in bytecode. Only inline the genuine
    /// array values function on an array. In particular a proxy or a
    /// modified method must take the normal call path without another Get.
    pub(in crate::interpreter) fn open_resolved_iterator(
        self: &Rc<Self>,
        source: &R,
        method: &R,
    ) -> Result<R, Error> {
        if let (R::Object(target), R::Object(function)) = (source, method)
            && function.identity() == self.prototypes()?.array_values
            && target.is_array()?
        {
            return self.array_iterator(target, IterationKind::Values);
        }
        Ok(Word::UNDEFINED.into())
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
            || object.is_string_iterator()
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
                if !gate(
                    (CollectionKind::Map, CollectionFunction::TypedValues),
                    false,
                )? {
                    return Ok(None);
                }
                self.array_iterator(object, IterationKind::Values).map(Some)
            }
            None => Ok(None),
        }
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
        caller: impl FnOnce() -> Result<R, Error>,
    ) -> Result<R, Error> {
        let offset = site.offset;
        if let CollectionFunction::FunctionReflection { key, setter } = function.1 {
            return self.function_reflection(receiver, key, setter, site, caller);
        }
        if let CollectionFunction::TypedMethod(method) = function.1 {
            let R::Object(view) = receiver else {
                return Err(self.throw_type_error("Receiver should be a typed array view", site));
            };
            if !view.is_typed_array() {
                return Err(self.throw_type_error("Receiver should be a typed array view", site));
            }
            return self.typed_array_method(method, view, args, site);
        }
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
            CollectionFunction::TypedMethod(_) | CollectionFunction::FunctionReflection { .. } => {
                unreachable!()
            }
            CollectionFunction::Identity => return Ok(receiver.clone()),
            CollectionFunction::ThrowTypeError => {
                return Err(self.throw_restricted(Site { offset, text: &[] }));
            }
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
            CollectionFunction::RegExpLegacyAccessor { callee, setter } => {
                // Only the constructor itself can be the receiver. No primitive
                // has that identity, so avoid materializing primitive wrappers.
                let this = match receiver {
                    R::Object(object) => object.identity(),
                    _ => Value::UNDEFINED,
                };
                let argument = args
                    .first()
                    .filter(|_| setter)
                    .map(|value| self.realm().store(value.clone()))
                    .transpose()?;
                let result = self
                    .realm()
                    .space
                    .call(callee, this, argument.as_slice())
                    .map_err(|error| self.fail(error, Site { offset, text: &[] }))?;
                return self.realm().load(result);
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
            CollectionFunction::SymbolDescription => {
                let value = self
                    .realm()
                    .symbol_description_value(receiver)
                    .map_err(|error| self.fail(error, Site { offset, text: &[] }))?;
                return self.realm().load(value).map_err(|_| Error::Heap);
            }
            CollectionFunction::PrimitivePrototype(method) => {
                return self.primitive_method(method, receiver, args, Site { offset, text: &[] });
            }
            CollectionFunction::BuiltinFrame(_) => {
                return Err(Error::Unsupported {
                    offset,
                    opcode: "VM builtin outside bytecode",
                });
            }
            CollectionFunction::IsArray => {
                let is_array = match args.first() {
                    Some(R::Object(o)) if o.is_proxy() => o.proxy_is_array_with_revoked(
                        "Array.isArray cannot be called on a Proxy that has been revoked",
                    )?,
                    Some(value) => value.is_array(),
                    None => false,
                };
                return Ok(Word::from_bool(is_array).into());
            }
            CollectionFunction::NumberStatic(method) => {
                return self.number_static(method, args);
            }
            CollectionFunction::BigIntStatic(method) => {
                return self.bigint_static(method, args, Site { offset, text: &[] });
            }
            CollectionFunction::StringIterator => {
                return self.string_iterator(receiver, Site { offset, text: &[] });
            }
            CollectionFunction::StringNext => {
                return self.string_next(receiver, Site { offset, text: &[] });
            }
            CollectionFunction::TypedGetter(name) => {
                return self.realm.typed_getter(receiver, name).ok_or_else(|| {
                    self.throw_type_error(
                        self.realm.typed_getter_brand_error(receiver),
                        Site { offset, text: &[] },
                    )
                });
            }
            CollectionFunction::DataViewMethod(element, set) => {
                let site = Site { offset, text: &[] };
                let view = receiver
                    .object()
                    .ok()
                    .filter(|object| object.is_data_view());
                let Some(view) = view else {
                    return Err(self
                        .throw_type_error("Receiver of DataView method must be a DataView", site));
                };
                return self.data_view_access(element, set, view, args, site);
            }
            CollectionFunction::DataViewGetter(name) => {
                return self
                    .realm
                    .data_view_getter(receiver, name)
                    .map_err(|message| self.throw_type_error(message, Site { offset, text: &[] }));
            }
            CollectionFunction::TypedValues => {
                if !matches!(receiver,R::Object(view) if view.is_typed_array()) {
                    return Err(self.throw_type_error(
                        "Receiver should be a typed array view",
                        Site { offset, text: &[] },
                    ));
                }
                return self
                    .iterator_method(IteratorMethod::Values, std::slice::from_ref(receiver));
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
            // Array methods are generic. Even when borrowed by a Set they
            // construct an indexed iterator, never a collection cursor.
            CollectionFunction::Array(op) => {
                let R::Object(object) = receiver else {
                    return Err(Error::Unsupported {
                        offset,
                        opcode: "array iterator primitive receiver",
                    });
                };
                let mode = match op {
                    IteratorMethod::Keys => IterationKind::Keys,
                    IteratorMethod::Values => IterationKind::Values,
                    IteratorMethod::Entries => IterationKind::Entries,
                    IteratorMethod::Next => return Err(Error::Property),
                };
                return self.realm().array_iterator(object, mode);
            }
            CollectionFunction::Size
            | CollectionFunction::Iterator(_)
            | CollectionFunction::Method(_) => {}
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
            | CollectionFunction::BuiltinFrame(_)
            | CollectionFunction::IsArray
            | CollectionFunction::TypedMethod(_)
            | CollectionFunction::TypedGetter(_)
            | CollectionFunction::DataViewGetter(_)
            | CollectionFunction::DataViewMethod(..)
            | CollectionFunction::TypedValues
            | CollectionFunction::ArrayNext
            | CollectionFunction::RegExpStringNext
            | CollectionFunction::Symbol(_)
            | CollectionFunction::RegExpEscape
            | CollectionFunction::RegExpProtoFlag(_, _)
            | CollectionFunction::RegExpProtoSource
            | CollectionFunction::RegExpProtoFlags
            | CollectionFunction::RegExpLegacyAccessor { .. }
            | CollectionFunction::SymbolPrototype(_)
            | CollectionFunction::SymbolDescription
            | CollectionFunction::PrimitivePrototype(_)
            | CollectionFunction::NumberStatic(_)
            | CollectionFunction::BigIntStatic(_)
            | CollectionFunction::StringNext
            | CollectionFunction::StringIterator
            | CollectionFunction::FunctionReflection { .. }
            | CollectionFunction::ThrowTypeError => unreachable!(),
            CollectionFunction::Size => {
                let size = self
                    .realm()
                    .space
                    .collection_size(receiver.object()?.identity())
                    .map_err(|_| Error::Heap)?;
                Ok(Word::from_number_purified(size as f64).into())
            }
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
        // The array iterator protocol is generic: any object is a valid
        // array-like target, with arrays and typed views keeping their
        // intrinsic steps.
        realm.array_iterator(receiver, mode)
    }

    /// The `{ value, done }` object `next` returns.
    pub(super) fn iterator_result(&self, iterator: &ObjectRef) -> Result<R, Error> {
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

impl Runtime<'_> {
    /// The receiver is an array iterator: the frame runs only for one.
    pub(crate) fn array_next_step(&self, step: ArrayNextStep, args: &[R]) -> Result<R, Error> {
        let argument = |index: usize| {
            args.get(index)
                .cloned()
                .unwrap_or(R::Scalar(Word::UNDEFINED))
        };
        let realm = self.realm();
        match step {
            ArrayNextStep::Entry => {
                let stored = realm.store(argument(1))?;
                let index = argument(0).as_scalar().ok_or(Error::Heap)?;
                return realm.pair(Value::Scalar(index), stored);
            }
            ArrayNextStep::Result => {
                let result = realm.create(None)?;
                let object = result.object()?;
                object.put(PropertyKey::from("value"), argument(0), true, true)?;
                object.put(PropertyKey::from("done"), argument(1), true, true)?;
                return Ok(result);
            }
            ArrayNextStep::State | ArrayNextStep::Advance | ArrayNextStep::Close => {}
        }
        let R::Object(iterator) = argument(0) else {
            return Err(Error::Heap);
        };
        let id = iterator.identity();
        let (mode, target, index) = realm
            .space
            .array_iterator_state(id)
            .map_err(|_| Error::Heap)?
            .ok_or(Error::Heap)?;
        if step == ArrayNextStep::State {
            let Some(target) = target else {
                return Ok(R::Scalar(Word::UNDEFINED));
            };
            let kind = match mode {
                IterationKind::Keys => 0,
                IterationKind::Values => 1,
                IterationKind::Entries => 2,
            };
            return self.array(vec![
                realm.load(target)?,
                R::Scalar(Word::from_u32(index)),
                R::Scalar(Word::from_i32(kind)),
            ]);
        }
        let (index, target) = match step {
            ArrayNextStep::Advance => (index.checked_add(1).ok_or(Error::StringLimit)?, target),
            _ => (index, None),
        };
        realm
            .space
            .array_iterator_update(id, index, target)
            .map_err(|_| Error::Heap)?;
        Ok(R::Scalar(Word::UNDEFINED))
    }
}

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
            let again = realm
                .open_collection_iteration(&map, None)
                .unwrap()
                .unwrap();
            for _ in 0..3 {
                assert!(again.object().unwrap().iterator_step().unwrap().is_some());
            }
            assert!(again.object().unwrap().iterator_step().unwrap().is_none());
        }
        assert_eq!(cells(&realm), baseline);
    }

    #[test]
    fn only_collections_and_iterators_are_drained() {
        let realm = Rc::new(Realm::default());
        let plain = realm.create(None).unwrap();
        assert!(
            realm
                .open_collection_iteration(&plain, None)
                .unwrap()
                .is_none()
        );
        assert!(
            realm
                .open_collection_iteration(&R::text("text"), None)
                .unwrap()
                .is_none()
        );
        let set = realm.create_collection(CollectionKind::Set).unwrap();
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
        assert!(
            iterator
                .object()
                .unwrap()
                .iterator_step()
                .unwrap()
                .is_none()
        );
    }
}
