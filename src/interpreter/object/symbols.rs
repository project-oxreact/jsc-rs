// SPDX-License-Identifier: BSD-3-Clause
//! Symbols: `Symbol(description)`, the registry behind `Symbol.for` and
//! `Symbol.keyFor`, and the symbol-valued parts of `Object` and `Reflect`.
//!
//! A symbol is a heap cell of its own. The cell is the symbol's identity, so
//! a symbol that is stored in an object, a collection or a closure is the
//! same canonical value that comes out again, and keeps its description alive
//! for as long as anything holds it. A property keyed by a symbol holds it
//! too: the key is a [`SymbolId`] built from the cell's slot, and the object's
//! trace follows it back to the cell (`objects.rs`). A cell is never reused
//! under the same generation, so an identity is never confused with a later
//! symbol.
//!
//! The description and the registry key are not heap data. The realm keeps
//! them beside the cell and drops them when a collection frees it.
//! `Symbol.for` registers weakly: a registered symbol that nothing holds is
//! collected like any other, which a script cannot observe because asking for
//! the key again makes an identical symbol.
//!
//! The well-known symbols (`Symbol.iterator` and the rest) are made with the
//! realm's prototypes and are protected for the realm's life. They have a
//! description and no registry key, like the engine's own.
//!
//! # Well-known symbols in scripts
//!
//! `Symbol.<name>` of the unshadowed global compiles to a read of the realm's
//! symbol, so a script, a property key and the engine's own prototypes
//! (`prototypes.rs`) share one identity. `Symbol` itself is a function value
//! with those symbols as read-only, non-configurable properties.
//!
//! Iterator prototypes use the shared iterator and disposal symbols.
//! The presence of a disposal method is independent of declaration syntax.
//!
//! # Symbol.prototype and wrappers
//!
//! `Symbol.prototype` is a real object (`symbol_objects.rs`): every symbol
//! reads its members from it, with the symbol as the receiver of a getter, and
//! `Object(symbol)` or a sloppy function's `this` makes a wrapper object that
//! holds the symbol. A conversion of a wrapper gives its symbol, so it is
//! rejected wherever the symbol is.
//!
//! # Limits
//!
//! A `Symbol.toPrimitive` method that a script wrote or left in place of the
//! built-in one is refused as unsupported, as a script call from inside a
//! conversion is not available. A string conversion that is not routed
//! through the intrinsic string form (`join`, `concat`) also ignores a script
//! `toString`. The `description` accessor and the functions of
//! `Symbol.prototype` have no script-visible descriptor, `name` or `length`,
//! and a symbol keeps the members of `Object.prototype` only through the
//! prototype chain: `Object.prototype.toString` has no function value.
//! Wrappers exist for symbols only. The iterator helper members of
//! `%IteratorPrototype%` and its `Symbol.toStringTag` accessor are absent. A
//! typed array's `Symbol.iterator` reads as `undefined`, like its other
//! methods.

use super::{Error, ObjectRef, Realm, Root, Runtime, Site};
use crate::handles::Value;
use crate::interpreter::{HOST_STRING_LIMIT, RuntimeValue as R, Word};
use crate::objects::{ObjError, ObjectSpace};
use crate::property::{PropertyKey, SymbolId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// What the realm knows about one symbol.
struct Info {
    cell: Value,
    /// A string value: a long description stays the rope it was given as.
    description: Option<R>,
    /// The key it is registered under, for `Symbol.keyFor`.
    registered: Option<Arc<[u16]>>,
}

/// The symbols that are properties of the `Symbol` constructor, in the order
/// the pinned engine lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum WellKnown {
    HasInstance,
    IsConcatSpreadable,
    AsyncIterator,
    Iterator,
    Match,
    MatchAll,
    Replace,
    Search,
    Species,
    Split,
    ToPrimitive,
    ToStringTag,
    Unscopables,
    Dispose,
    AsyncDispose,
}

impl WellKnown {
    pub(crate) const ALL: [Self; 15] = [
        Self::HasInstance,
        Self::IsConcatSpreadable,
        Self::AsyncIterator,
        Self::Iterator,
        Self::Match,
        Self::MatchAll,
        Self::Replace,
        Self::Search,
        Self::Species,
        Self::Split,
        Self::ToPrimitive,
        Self::ToStringTag,
        Self::Unscopables,
        Self::Dispose,
        Self::AsyncDispose,
    ];

    /// The property name on `Symbol`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::HasInstance => "hasInstance",
            Self::IsConcatSpreadable => "isConcatSpreadable",
            Self::AsyncIterator => "asyncIterator",
            Self::Iterator => "iterator",
            Self::Match => "match",
            Self::MatchAll => "matchAll",
            Self::Replace => "replace",
            Self::Search => "search",
            Self::Species => "species",
            Self::Split => "split",
            Self::ToPrimitive => "toPrimitive",
            Self::ToStringTag => "toStringTag",
            Self::Unscopables => "unscopables",
            Self::Dispose => "dispose",
            Self::AsyncDispose => "asyncDispose",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// The cells of the well-known symbols, indexed by [`WellKnown::index`].
pub(super) type WellKnownCells = [Value; WellKnown::ALL.len()];

/// The symbols of a realm and the `Symbol.for` registry.
#[derive(Default)]
pub(super) struct SymbolStore {
    entries: RefCell<HashMap<SymbolId, Info>>,
    registry: RefCell<HashMap<Arc<[u16]>, SymbolId>>,
}

impl SymbolStore {
    /// Forgets the symbols whose cells a collection freed.
    pub(super) fn retain_live(&self, space: &ObjectSpace) {
        let vm = space.vm();
        let mut entries = self.entries.borrow_mut();
        entries.retain(|_, info| vm.is_live(info.cell).unwrap_or(true));
        self.registry
            .borrow_mut()
            .retain(|_, id| entries.contains_key(id));
    }

    pub(super) fn cell(&self, id: SymbolId) -> Option<Value> {
        self.entries.borrow().get(&id).map(|info| info.cell)
    }

    /// The description of the symbol with identity `id`, or `None` for
    /// `Symbol()` and for a symbol the realm no longer knows.
    pub(super) fn description(&self, id: SymbolId) -> Option<R> {
        self.entries.borrow().get(&id)?.description.clone()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.borrow().len()
    }
}

/// The identity of the symbol whose cell is `cell`.
fn id_of(cell: Value) -> Option<SymbolId> {
    let handle = cell.handle()?;
    SymbolId::for_cell(handle.index(), handle.generation())
}

impl Realm {
    /// A new symbol. A description of `None` is `Symbol()`, which is not the
    /// same as an empty description.
    pub(super) fn new_symbol(
        self: &Rc<Self>,
        description: Option<Arc<[u16]>>,
        registered: Option<Arc<[u16]>>,
    ) -> Result<R, Error> {
        self.new_symbol_described(description.map(R::String), registered)
    }

    /// A new symbol whose description is the string `description`, which may
    /// be a rope of any length a string can have.
    pub(super) fn new_symbol_described(
        self: &Rc<Self>,
        description: Option<R>,
        registered: Option<Arc<[u16]>>,
    ) -> Result<R, Error> {
        debug_assert!(description.as_ref().is_none_or(R::is_string_like));
        self.collect()?;
        let cell = self.space.new_object(None).map_err(|_| Error::Heap)?;
        let id = id_of(cell).ok_or(Error::Heap)?;
        let value = R::Symbol(self.root(cell)?);
        if let Some(key) = &registered {
            self.symbols.registry.borrow_mut().insert(key.clone(), id);
        }
        self.symbols.entries.borrow_mut().insert(
            id,
            Info {
                cell,
                description,
                registered,
            },
        );
        Ok(value)
    }

    /// The cells of the well-known symbols, made on first use. They are
    /// protected, so no collection frees them while the realm lives.
    pub(super) fn well_known_cells(&self) -> Result<WellKnownCells, ObjError> {
        if let Some(cells) = self.well_known.get() {
            return Ok(cells);
        }
        let cells = self.init_well_known()?;
        self.well_known.set(Some(cells));
        Ok(cells)
    }

    fn init_well_known(&self) -> Result<WellKnownCells, ObjError> {
        let mut cells = [Value::UNDEFINED; WellKnown::ALL.len()];
        for kind in WellKnown::ALL {
            let cell = self.space.new_object(None)?;
            self.space.vm().protect(cell)?;
            let id = id_of(cell).ok_or(ObjError::NotAnObject)?;
            let description = R::text(&format!("Symbol.{}", kind.name()));
            self.symbols.entries.borrow_mut().insert(
                id,
                Info {
                    cell,
                    description: Some(description),
                    registered: None,
                },
            );
            cells[kind.index()] = cell;
        }
        Ok(cells)
    }

    /// `Symbol.<kind>`.
    pub(super) fn well_known(self: &Rc<Self>, kind: WellKnown) -> Result<R, Error> {
        let cell = self.well_known_cells().map_err(|_| Error::Heap)?[kind.index()];
        self.root(cell).map(R::Symbol)
    }

    /// The property key of `Symbol.<kind>`.
    pub(super) fn well_known_key(&self, kind: WellKnown) -> Result<PropertyKey, ObjError> {
        let cell = self.well_known_cells()?[kind.index()];
        id_of(cell)
            .map(PropertyKey::symbol)
            .ok_or(ObjError::NotAnObject)
    }

    /// `Symbol.for(key)`: the symbol registered under `key`, made on first use.
    pub(super) fn registered_symbol(self: &Rc<Self>, key: Arc<[u16]>) -> Result<R, Error> {
        let known = self.symbols.registry.borrow().get(&key).copied();
        if let Some(id) = known
            && let Some(value) = self.symbol_value(id)?
        {
            return Ok(value);
        }
        self.new_symbol(Some(key.clone()), Some(key))
    }

    /// The symbol with identity `id`, if the realm still has it.
    pub(super) fn symbol_value(self: &Rc<Self>, id: SymbolId) -> Result<Option<R>, Error> {
        let cell = self.symbols.cell(id);
        cell.map(|cell| self.root(cell).map(R::Symbol)).transpose()
    }

    /// `keys` without the symbols that are not script values: the private
    /// ones an engine feature keys its own hidden properties by.
    pub(super) fn script_keys(&self, keys: Vec<PropertyKey>) -> Vec<PropertyKey> {
        keys.into_iter()
            .filter(|key| match key {
                PropertyKey::String(_) => true,
                PropertyKey::Symbol(id) => self.symbols.entries.borrow().contains_key(id),
            })
            .collect()
    }

    /// The identity of the cell `value`, when that cell is a symbol.
    pub(super) fn symbol_id(&self, value: Value) -> Option<SymbolId> {
        if self.symbols.is_empty() {
            return None;
        }
        let id = id_of(value)?;
        self.symbols
            .entries
            .borrow()
            .contains_key(&id)
            .then_some(id)
    }
}

impl ObjectRef {
    /// The identity this symbol has as a property key.
    pub(crate) fn symbol_id(&self) -> Result<SymbolId, Error> {
        let Root { realm, id, .. } = &*self.0;
        realm.symbol_id(*id).ok_or(Error::Heap)
    }

    /// The description as a string value, or `None` for `Symbol()`. A long
    /// description comes back as the rope it is, never flattened.
    pub(crate) fn symbol_description_string(&self) -> Option<R> {
        let id = self.symbol_id().ok()?;
        let entries = self.0.realm.symbols.entries.borrow();
        entries.get(&id)?.description.clone()
    }

    /// The description as code units, or `None` for `Symbol()`. A
    /// description beyond the host string limit is an `Error::StringLimit`
    /// and not a flat copy of it.
    pub(crate) fn symbol_description(&self) -> Result<Option<Arc<[u16]>>, Error> {
        self.symbol_description_string()
            .map(|description| match description {
                R::String(units) => Ok(units),
                other => Ok(other
                    .try_string_units(HOST_STRING_LIMIT)?
                    .into_owned()
                    .into()),
            })
            .transpose()
    }

    /// The registry key, for a symbol made by `Symbol.for`.
    pub(crate) fn symbol_key(&self) -> Option<Arc<[u16]>> {
        let id = self.symbol_id().ok()?;
        let entries = self.0.realm.symbols.entries.borrow();
        entries.get(&id)?.registered.clone()
    }

    /// `Symbol(description)`, as `String(symbol)` and `toString` give it. A
    /// long description makes a rope that shares it. When the result would be
    /// longer than a string can be, this is `Error::StringOverflow`, which
    /// the caller throws as the RangeError `Out of memory`, as
    /// `Symbol::tryGetDescriptiveString` and `Symbol::toString` do in
    /// runtime/Symbol.cpp at the pinned revision.
    pub(crate) fn symbol_text(&self) -> Result<R, Error> {
        let text = R::text("Symbol(");
        let text = match self.symbol_description_string() {
            Some(description) => text.concat(&description)?,
            None => text,
        };
        text.concat(&R::text(")"))
    }

    /// The length of `Symbol(description)`, or `None` when that is longer
    /// than a string can be.
    pub(crate) fn symbol_text_length(&self) -> Option<usize> {
        let description = self.symbol_description_string();
        let length = description
            .as_ref()
            .map_or(0, |d| d.string_len().unwrap_or(0));
        length
            .checked_add("Symbol()".len())
            .filter(|length| *length <= crate::rope::MAX_STRING_LENGTH)
    }
}

/// The message of the TypeError for converting a symbol to a string.
pub(crate) const TO_STRING_ERROR: &str = "Cannot convert a symbol to a string";
/// The message of the TypeError for converting a symbol to a number.
pub(crate) const TO_NUMBER_ERROR: &str = "Cannot convert a symbol to a number";

pub(crate) fn to_string_error() -> Error {
    Error::SymbolType(TO_STRING_ERROR)
}

pub(crate) fn to_number_error() -> Error {
    Error::SymbolType(TO_NUMBER_ERROR)
}

/// A function of the `Symbol` constructor that a script can call directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SymbolMethod {
    /// `Symbol(description)`.
    Create,
    /// `Symbol.for(key)`.
    For,
    /// `Symbol.keyFor(symbol)`.
    KeyFor,
}

impl SymbolMethod {
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "for" => Self::For,
            "keyFor" => Self::KeyFor,
            _ => return None,
        })
    }
}

impl Runtime<'_> {
    /// `Symbol.<kind>`.
    pub(crate) fn well_known_symbol(&self, kind: WellKnown) -> Result<R, Error> {
        self.realm().well_known(kind)
    }

    /// The last step of `Symbol.for`'s `ToString`: the virtual
    /// `Object.prototype.toString` applies only while the object still
    /// inherits it and no closer `toString` shadows it. A null-prototype or
    /// shadowed object has no default conversion.
    pub(crate) fn symbol_for_default(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        let R::Object(object) = value else {
            return Ok(value.to_js_string());
        };
        if !self.inherits_object_prototype(object)? || object.has_custom_to_string()? {
            return Err(self.throw_type_error("No default value", site));
        }
        Ok(value
            .intrinsic_string()?
            .unwrap_or_else(|| value.to_js_string()))
    }

    /// The text of an argument, converted as `ToString`, which throws for a
    /// symbol.
    fn symbol_text_argument(&self, value: &R) -> Result<Arc<[u16]>, Error> {
        if let R::Symbol(_) = value {
            return Err(to_string_error());
        }
        let text = value.intrinsic_string()?.ok_or(Error::Unsupported {
            offset: 0,
            opcode: "op_call",
        })?;
        let units = text.try_string_units(super::HOST_STRING_LIMIT)?;
        Ok(Arc::from(&*units))
    }

    /// The string `Symbol(value)` describes the symbol with. A rope stays one
    /// and is never copied flat: the description is read back as that rope,
    /// and only the few units of an error message are ever taken from it.
    ///
    /// The pinned engine resolves a rope to a flat string here, which fails
    /// with `Out of memory` for a rope too long to be a flat string. A string
    /// that repeats one unit is made flat by `repeat`, so it is already one
    /// there and has nothing to resolve. A rope that cannot be resolved
    /// throws the same error here.
    fn symbol_description_argument(&self, value: &R, site: Site<'_>) -> Result<R, Error> {
        if let R::Symbol(_) = value {
            return Err(to_string_error());
        }
        let text = value.intrinsic_string()?.ok_or(Error::Unsupported {
            offset: 0,
            opcode: "op_call",
        })?;
        if let R::Rope(rope) = &text
            && rope.len() > crate::rope::MAX_UTF16_VIEW_LENGTH
            && !rope.repeated_unit().is_some_and(is_latin1)
        {
            return Err(self.throw_range_error("Out of memory", site));
        }
        Ok(text)
    }

    pub(crate) fn symbol_method(
        &self,
        method: SymbolMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = self.realm();
        let first = args.first();
        match method {
            SymbolMethod::Create => {
                let description = match first {
                    None => None,
                    Some(R::Scalar(word)) if word.is_undefined() => None,
                    Some(value) => Some(self.symbol_description_argument(value, site)?),
                };
                realm.new_symbol_described(description, None)
            }
            SymbolMethod::For => {
                let key = match first {
                    None => Arc::from(&"undefined".encode_utf16().collect::<Vec<_>>()[..]),
                    Some(value) => self.symbol_text_argument(value)?,
                };
                realm.registered_symbol(key)
            }
            SymbolMethod::KeyFor => match first {
                Some(R::Symbol(symbol)) => Ok(match symbol.symbol_key() {
                    Some(key) => R::String(key),
                    None => Word::UNDEFINED.into(),
                }),
                _ => Err(self.throw_type_error(
                    "Symbol.keyFor requires that the first argument be a symbol",
                    site,
                )),
            },
        }
    }
}

fn is_latin1(unit: u16) -> bool {
    unit <= 0xFF
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Arc<[u16]> {
        value.encode_utf16().collect()
    }

    fn symbol(value: &R) -> &ObjectRef {
        match value {
            R::Symbol(symbol) => symbol,
            other => panic!("not a symbol: {other:?}"),
        }
    }

    // A symbol is its own identity: two with one description differ, a
    // registered key gives the same symbol until it is dropped, and the
    // description and key come back from the symbol.
    #[test]
    fn symbols_are_identities_with_descriptions() {
        let realm = Rc::new(Realm::default());
        let a = realm.new_symbol(Some(text("d")), None).unwrap();
        let b = realm.new_symbol(Some(text("d")), None).unwrap();
        assert_ne!(a, b);
        assert_eq!(a, a.clone());
        assert_eq!(
            symbol(&a).symbol_text().unwrap(),
            R::String(text("Symbol(d)"))
        );
        let bare = realm.new_symbol(None, None).unwrap();
        assert!(symbol(&bare).symbol_description().unwrap().is_none());
        assert_eq!(
            symbol(&bare).symbol_text().unwrap(),
            R::String(text("Symbol()"))
        );
        let empty = realm.new_symbol(Some(text("")), None).unwrap();
        assert_eq!(
            symbol(&empty).symbol_description().unwrap().as_deref(),
            Some(&[][..])
        );

        let r1 = realm.registered_symbol(text("k")).unwrap();
        let r2 = realm.registered_symbol(text("k")).unwrap();
        assert_eq!(r1, r2);
        assert_ne!(r1, a);
        assert_eq!(symbol(&r1).symbol_key().as_deref(), Some(&*text("k")));
        assert!(symbol(&a).symbol_key().is_none());
    }

    // Each well-known symbol is one symbol for the realm's life: churn does not
    // free it, it is not in the registry, and its description names it.
    #[test]
    fn well_known_symbols_are_stable_protected_and_unregistered() {
        let realm = Rc::new(Realm::default());
        let first: Vec<R> = WellKnown::ALL
            .iter()
            .map(|kind| realm.well_known(*kind).unwrap())
            .collect();
        for _ in 0..40_000 {
            realm.new_symbol(Some(text("junk")), None).unwrap();
        }
        let mut keys = std::collections::HashSet::new();
        for (kind, before) in WellKnown::ALL.iter().zip(&first) {
            let again = realm.well_known(*kind).unwrap();
            assert_eq!(&again, before, "{}", kind.name());
            assert_eq!(
                symbol(&again).symbol_description().unwrap().as_deref(),
                Some(&*text(&format!("Symbol.{}", kind.name())))
            );
            assert!(symbol(&again).symbol_key().is_none());
            let key = realm.well_known_key(*kind).unwrap();
            assert_eq!(
                key,
                PropertyKey::symbol(symbol(&again).symbol_id().unwrap())
            );
            keys.insert(key);
            assert_eq!(WellKnown::from_name(kind.name()), Some(*kind));
        }
        assert_eq!(keys.len(), WellKnown::ALL.len());
        assert_eq!(WellKnown::from_name("Iterator"), None);
        assert_eq!(WellKnown::from_name("prototype"), None);
        let registered = realm.registered_symbol(text("Symbol.iterator")).unwrap();
        assert_ne!(registered, first[WellKnown::Iterator as usize]);
    }

    // Keys made by the engine for its own hidden properties are not symbols a
    // script can see, so key listings leave them out.
    #[test]
    fn engine_private_keys_are_not_script_symbols() {
        let realm = Rc::new(Realm::default());
        let object = realm.create(None).unwrap();
        let object = object.object().unwrap();
        let script = realm.new_symbol(Some(text("visible")), None).unwrap();
        let script_key = PropertyKey::symbol(symbol(&script).symbol_id().unwrap());
        let private_key = PropertyKey::symbol(realm.space.new_symbol());
        for key in [&script_key, &private_key, &PropertyKey::from("name")] {
            object
                .put(key.clone(), Word::from_i32(1).into(), true, false)
                .unwrap();
        }
        let keys = realm.script_keys(realm.space.own_keys(object.0.id).unwrap());
        assert_eq!(keys, vec![PropertyKey::from("name"), script_key]);
    }

    // A symbol that only a property key refers to stays alive with its
    // description until the property or the object is gone, and a symbol that
    // nothing refers to is dropped with its realm entry and registry key.
    #[test]
    fn a_symbol_key_keeps_its_symbol_until_the_object_is_gone() {
        let realm = Rc::new(Realm::default());
        let holder = realm.create(None).unwrap();
        let held = holder.object().unwrap().clone();
        let key = {
            let symbol = realm.registered_symbol(text("kept")).unwrap();
            let key = PropertyKey::symbol(self::symbol(&symbol).symbol_id().unwrap());
            held.put(key.clone(), Word::from_i32(7).into(), true, false)
                .unwrap();
            key
        };
        for _ in 0..40_000 {
            realm.new_symbol(Some(text("junk")), None).unwrap();
        }
        let live = realm.symbols.len();
        assert!(live < 40_000, "{live} symbols after the churn");
        let PropertyKey::Symbol(id) = key.clone() else {
            unreachable!()
        };
        let again = realm.symbol_value(id).unwrap().expect("kept by its key");
        assert_eq!(
            symbol(&again).symbol_description().unwrap().as_deref(),
            Some(&*text("kept"))
        );
        // The registry still answers with the same symbol.
        assert_eq!(realm.registered_symbol(text("kept")).unwrap(), again);
        drop(again);

        drop(holder);
        drop(held);
        for _ in 0..40_000 {
            realm.create(None).unwrap();
        }
        assert!(realm.symbol_value(id).unwrap().is_none());
        assert!(realm.symbols.registry.borrow().is_empty());
    }
}
