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

use super::{Error, ObjectRef, Realm, Root, Runtime, Site};
use crate::handles::Value;
use crate::interpreter::{RuntimeValue as R, Word};
use crate::objects::ObjectSpace;
use crate::property::{PropertyKey, SymbolId};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// What the realm knows about one symbol.
struct Info {
    cell: Value,
    description: Option<Arc<[u16]>>,
    /// The key it is registered under, for `Symbol.keyFor`.
    registered: Option<Arc<[u16]>>,
}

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
        let cell = self.symbols.entries.borrow().get(&id).map(|info| info.cell);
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

    /// The description, or `None` for `Symbol()`.
    pub(crate) fn symbol_description(&self) -> Option<Arc<[u16]>> {
        let id = self.symbol_id().ok()?;
        let entries = self.0.realm.symbols.entries.borrow();
        entries.get(&id)?.description.clone()
    }

    /// The registry key, for a symbol made by `Symbol.for`.
    pub(crate) fn symbol_key(&self) -> Option<Arc<[u16]>> {
        let id = self.symbol_id().ok()?;
        let entries = self.0.realm.symbols.entries.borrow();
        entries.get(&id)?.registered.clone()
    }

    /// `Symbol(description)`, as `String(symbol)` and `toString` give it.
    pub(crate) fn symbol_text(&self) -> Arc<[u16]> {
        let mut text: Vec<u16> = "Symbol(".encode_utf16().collect();
        if let Some(description) = self.symbol_description() {
            text.extend_from_slice(&description);
        }
        text.push(u16::from(b')'));
        text.into()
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
                    Some(value) => Some(self.symbol_text_argument(value)?),
                };
                realm.new_symbol(description, None)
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
        assert_eq!(&*symbol(&a).symbol_text(), &*text("Symbol(d)"));
        let bare = realm.new_symbol(None, None).unwrap();
        assert!(symbol(&bare).symbol_description().is_none());
        assert_eq!(&*symbol(&bare).symbol_text(), &*text("Symbol()"));
        let empty = realm.new_symbol(Some(text("")), None).unwrap();
        assert_eq!(
            symbol(&empty).symbol_description().as_deref(),
            Some(&[][..])
        );

        let r1 = realm.registered_symbol(text("k")).unwrap();
        let r2 = realm.registered_symbol(text("k")).unwrap();
        assert_eq!(r1, r2);
        assert_ne!(r1, a);
        assert_eq!(symbol(&r1).symbol_key().as_deref(), Some(&*text("k")));
        assert!(symbol(&a).symbol_key().is_none());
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
            symbol(&again).symbol_description().as_deref(),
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
