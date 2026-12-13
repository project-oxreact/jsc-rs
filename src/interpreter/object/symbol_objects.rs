// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Original Rust code is BSD-3-Clause. The error messages and the members of
// `Symbol.prototype` are adapted from WebKit Source/JavaScriptCore/runtime/
// SymbolPrototype.cpp. See ../WEBKIT-LICENSES.
//! `Symbol.prototype` and symbol wrapper objects.
//!
//! `Symbol.prototype` is a real object that every symbol primitive reads its
//! members from, with `description` (a getter), `toString`, `valueOf`,
//! `constructor`, `Symbol.toPrimitive` and `Symbol.toStringTag`, with the
//! standard's attributes. `Symbol.prototype` is also the `prototype` of the
//! `Symbol` function, so `Symbol() instanceof Symbol` is false and
//! `Object(symbol) instanceof Symbol` is true.
//!
//! `Object(symbol)`, `new Object(symbol)` and a sloppy function's `this` make a
//! wrapper: an ordinary extensible object whose prototype is
//! `Symbol.prototype` and that holds its symbol in one hidden property. The
//! property is keyed by an engine-private key, so scripts cannot name or list
//! it, and it is immutable. It is a real edge, so the heap keeps the symbol
//! alive for as long as the wrapper is. A wrapper is a new object each time,
//! and two wrappers of one symbol are not equal.
//!
//! The methods are function values. Each one takes its symbol from the
//! receiver, which is a symbol or a wrapper (`thisSymbolValue`) and is a
//! `TypeError` for anything else. A replacement of one of them by a script
//! function is called like any other script method on a symbol receiver; the
//! conversions that would need the call without a script frame (`+wrapper`,
//! `String(wrapper)`, a wrapper as a property key) read the intrinsic
//! `Symbol.toPrimitive` and refuse a replacement as unsupported.

use super::{CollectionFunction, Error, ObjectRef, PropertyKey, R, Realm, Root, Runtime, Site};
use crate::handles::Value;
use crate::interpreter::WellKnown;
use crate::objects::ObjError;
use crate::property::{Descriptor, Property};
use std::rc::Rc;

const DESCRIPTION_ERROR: &str =
    "Symbol.prototype.description requires that |this| be a symbol or a symbol object";
const TO_STRING_ERROR: &str =
    "Symbol.prototype.toString requires that |this| be a symbol or a symbol object";
const VALUE_OF_ERROR: &str =
    "Symbol.prototype.valueOf requires that |this| be a symbol or a symbol object";

/// The function members of `Symbol.prototype`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SymbolPrototypeMethod {
    ToString,
    ValueOf,
    /// `Symbol.prototype[Symbol.toPrimitive]`, which is `valueOf` under
    /// another name, error message included.
    ToPrimitive,
}

/// How a wrapper's ordinary `valueOf` or `toString` lookup resolves.
enum WrapperMethod {
    /// The intrinsic `Symbol.prototype` method of that name.
    Intrinsic,
    /// The virtual `Object.prototype` method of that name.
    ObjectDefault,
    /// Missing, nullish or not callable.
    Absent,
}

/// What an object's `Symbol.toPrimitive` is, for the conversions that cannot
/// run a script function.
#[derive(Debug)]
pub(crate) enum PrimitiveHook {
    /// There is none, so the ordinary conversion applies.
    Absent,
    /// The built-in method, and the symbol it gives for this receiver.
    Symbol(ObjectRef),
    /// A script function or another callable hook.
    Custom,
    /// A non-callable value other than undefined or null.
    Invalid,
}

impl Realm {
    /// The key of the hidden property that holds a wrapper's symbol.
    pub(super) fn wrapper_key(&self) -> PropertyKey {
        self.wrapper_key
            .get_or_init(|| PropertyKey::symbol(self.space.new_symbol()))
            .clone()
    }

    /// A new wrapper object for `symbol`.
    pub(super) fn symbol_wrapper(self: &Rc<Self>, symbol: &ObjectRef) -> Result<R, Error> {
        self.collect()?;
        let prototype = self.prototypes()?.symbol_prototype;
        let id = self
            .space
            .new_object(Some(prototype))
            .map_err(|_| Error::Heap)?;
        self.space
            .define_own_property(
                id,
                &self.wrapper_key(),
                &Descriptor::data(Some(symbol.0.id), Some(false), Some(false), Some(false)),
            )
            .map_err(|_| Error::Heap)?;
        Ok(R::Object(self.root(id)?))
    }

    /// The symbol cell inside the wrapper `id`, if `id` is one.
    pub(super) fn wrapped_cell(&self, id: Value) -> Option<Value> {
        let key = self.wrapper_key.get()?;
        match self.space.get_own_property(id, key).ok()?? {
            Property::Data { value, .. } if self.symbol_id(value).is_some() => Some(value),
            _ => None,
        }
    }

    /// The `Symbol.prototype.description` value for an already loaded
    /// receiver: a symbol primitive, a wrapper, or a `TypeError`.
    pub(super) fn symbol_description_value(&self, this: &R) -> Result<Value, ObjError> {
        let cell = match this {
            R::Symbol(symbol) => symbol.0.id,
            R::Object(object) => self
                .wrapped_cell(object.0.id)
                .ok_or(ObjError::TypeError(DESCRIPTION_ERROR))?,
            _ => return Err(ObjError::TypeError(DESCRIPTION_ERROR)),
        };
        let id = self.symbol_id(cell).ok_or(ObjError::NotAnObject)?;
        match self.symbol_description_of(id) {
            Some(units) => {
                // The cell keeps the units, unpaired surrogates included.
                let cell = self.space.new_object(None)?;
                self.strings
                    .borrow_mut()
                    .insert(cell, super::StoredString::Flat(units));
                Ok(cell)
            }
            None => Ok(Value::UNDEFINED),
        }
    }

    /// The members of `Symbol.prototype`, defined on `prototype`. `symbol` is
    /// the `Symbol` function, `object` is `Object.prototype`.
    pub(super) fn init_symbol_prototype(
        self: &Rc<Self>,
        prototype: Value,
        symbol: Value,
        object: Value,
        function_prototype: Value,
    ) -> Result<(), ObjError> {
        let space = &self.space;
        let weak = Rc::downgrade(self);
        let description = space.new_function(
            Rc::new(move |_space, call| {
                let realm = weak.upgrade().ok_or(ObjError::NotAnObject)?;
                let this = realm.load(call.this).map_err(|_| ObjError::NotAnObject)?;
                realm.symbol_description_value(&this)
            }),
            vec![],
        )?;
        space.set_prototype_of(description, Some(function_prototype))?;
        space.define_own_property(
            prototype,
            &"description".into(),
            &Descriptor::accessor(Some(description), None, Some(false), Some(true)),
        )?;
        self.collection_functions.borrow_mut().insert(
            description,
            (
                super::CollectionKind::Map,
                CollectionFunction::SymbolDescription,
            ),
        );
        let getter = self.load(description).map_err(|_| ObjError::NotAnObject)?;
        for (key, value) in [
            ("length", R::from(crate::interpreter::Word::from_u32(0))),
            ("name", R::text("get description")),
        ] {
            self.define_data(
                &getter,
                R::text(key),
                value,
                crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
                0,
            )
            .map_err(|_| ObjError::NotAnObject)?;
        }
        let mut functions = [Value::NULL; 3];
        for (slot, (name, method)) in [
            ("toString", SymbolPrototypeMethod::ToString),
            ("valueOf", SymbolPrototypeMethod::ValueOf),
        ]
        .into_iter()
        .enumerate()
        {
            let function = space.new_object(Some(object))?;
            self.collection_functions.borrow_mut().insert(
                function,
                (
                    super::CollectionKind::Map,
                    CollectionFunction::SymbolPrototype(method),
                ),
            );
            space.define_own_property(
                prototype,
                &name.into(),
                &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
            )?;
            functions[slot] = function;
        }
        space.define_own_property(
            prototype,
            &"constructor".into(),
            &Descriptor::data(Some(symbol), Some(true), Some(false), Some(true)),
        )?;
        let to_primitive = space.new_object(Some(object))?;
        self.collection_functions.borrow_mut().insert(
            to_primitive,
            (
                super::CollectionKind::Map,
                CollectionFunction::SymbolPrototype(SymbolPrototypeMethod::ToPrimitive),
            ),
        );
        space.set_prototype_of(to_primitive, Some(function_prototype))?;
        let primitive_function = self.load(to_primitive).map_err(|_| ObjError::NotAnObject)?;
        for (key, value) in [
            ("length", R::from(crate::interpreter::Word::from_u32(1))),
            ("name", R::text("[Symbol.toPrimitive]")),
        ] {
            self.define_data(
                &primitive_function,
                R::text(key),
                value,
                crate::interpreter::FUNCTION_INFO_ATTRIBUTES,
                0,
            )
            .map_err(|_| ObjError::NotAnObject)?;
        }
        space.define_own_property(
            prototype,
            &self.well_known_key(WellKnown::ToPrimitive)?,
            &Descriptor::data(Some(to_primitive), Some(false), Some(false), Some(true)),
        )?;
        self.define_tag(prototype, "Symbol")?;
        space.define_own_property(
            symbol,
            &"prototype".into(),
            &Descriptor::data(Some(prototype), Some(false), Some(false), Some(false)),
        )?;
        Ok(())
    }

    /// The text of the description of the symbol with identity `id`.
    fn symbol_description_of(
        &self,
        id: crate::property::SymbolId,
    ) -> Option<std::sync::Arc<[u16]>> {
        self.symbols.description(id)
    }

    /// Reads `key` of a symbol primitive from `Symbol.prototype`, with the
    /// symbol as the receiver of a getter.
    pub(super) fn symbol_property(
        self: &Rc<Self>,
        symbol: &ObjectRef,
        key: &PropertyKey,
    ) -> Result<R, Error> {
        let prototype = self.prototypes()?.symbol_prototype;
        if self.is_legacy_proto_read(prototype, key)? {
            return self.load(prototype);
        }
        let value = self
            .space
            .get(prototype, key, symbol.0.id)
            .map_err(|error| match error {
                // A script getter on Symbol.prototype runs in the interpreter
                // with the symbol primitive as its receiver.
                ObjError::ScriptAccessor { .. } => self.accessor_call(error, false),
                error => self.object_failure(error),
            })?;
        self.load(value)
    }

    /// Assigns `key` of a symbol primitive. A setter on `Symbol.prototype`
    /// runs with the symbol as its receiver. Nothing else can be stored on a
    /// primitive, which strict code reports. Returns whether the assignment
    /// took effect.
    pub(super) fn symbol_assign(
        self: &Rc<Self>,
        symbol: &ObjectRef,
        key: &PropertyKey,
        value: R,
    ) -> Result<bool, Error> {
        let mut cursor = Some(self.prototypes()?.symbol_prototype);
        while let Some(id) = cursor {
            match self
                .space
                .get_own_property(id, key)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Accessor { set, .. }) => {
                    if set == Value::UNDEFINED {
                        return Ok(false);
                    }
                    let argument = self.store(value)?;
                    self.space
                        .call(set, symbol.0.id, &[argument])
                        .map_err(|error| self.object_failure(error))?;
                    return Ok(true);
                }
                Some(Property::Data { .. }) => return Ok(false),
                None => cursor = self.space.get_prototype_of(id).map_err(|_| Error::Heap)?,
            }
        }
        Ok(false)
    }

    /// An object-space failure as the error the interpreter reports: a
    /// getter's `TypeError` is a recorded refusal, a script function the
    /// space cannot call is unsupported.
    pub(super) fn object_failure(&self, error: ObjError) -> Error {
        match error {
            ObjError::TypeError(message) => {
                self.refuse("TypeError", message);
                Error::Property
            }
            ObjError::NotCallable => Error::Unsupported {
                offset: 0,
                opcode: "accessor",
            },
            _ => Error::Heap,
        }
    }
}

impl R {
    /// `thisSymbolValue`: the symbol of a symbol primitive or of a wrapper.
    pub(crate) fn this_symbol(&self) -> Option<ObjectRef> {
        match self {
            R::Symbol(symbol) => Some(symbol.clone()),
            R::Object(object) => object.wrapped_symbol(),
            _ => None,
        }
    }
}

impl ObjectRef {
    /// `ToObject` of this symbol: a new wrapper.
    pub(crate) fn to_wrapper(&self) -> Result<R, Error> {
        self.0.realm.symbol_wrapper(self)
    }

    /// Assigns `key` of this symbol primitive; whether it took effect.
    pub(crate) fn assign_property(&self, key: &PropertyKey, value: R) -> Result<bool, Error> {
        self.0.realm.symbol_assign(self, key, value)
    }

    /// The symbol this wrapper object holds.
    pub(crate) fn wrapped_symbol(&self) -> Option<ObjectRef> {
        let Root { realm, id, .. } = &*self.0;
        let cell = realm.wrapped_cell(*id)?;
        realm.root(cell).ok()
    }

    /// Whether this object is a symbol wrapper.
    pub(crate) fn is_symbol_wrapper(&self) -> bool {
        let Root { realm, id, .. } = &*self.0;
        realm.wrapped_cell(*id).is_some()
    }

    /// For a symbol wrapper, the symbol `ToPrimitive` of it gives, which is the
    /// built-in `Symbol.prototype[Symbol.toPrimitive]`. `None` for any other
    /// object or when the hook is absent. A script hook is unsupported here,
    /// as calling it needs a script frame.
    pub(crate) fn wrapper_primitive(&self) -> Result<Option<ObjectRef>, Error> {
        if !self.is_symbol_wrapper() {
            return Ok(None);
        }
        match self.primitive_hook()? {
            PrimitiveHook::Symbol(symbol) => Ok(Some(symbol)),
            PrimitiveHook::Custom => Err(Error::Unsupported {
                offset: 0,
                opcode: "Symbol.toPrimitive",
            }),
            PrimitiveHook::Invalid => Err(Error::SymbolType(
                "Symbol.toPrimitive is not a function, undefined, or null",
            )),
            PrimitiveHook::Absent => Ok(None),
        }
    }

    /// Ordinary `ToPrimitive` for a symbol wrapper whose
    /// `Symbol.toPrimitive` is absent. Only the intrinsic `valueOf` and
    /// `toString` can run here; a script method or accessor is unsupported.
    pub(crate) fn symbol_wrapper_ordinary(&self, string_hint: bool) -> Result<Option<R>, Error> {
        let Some(cell) = self.0.realm.wrapped_cell(self.0.id) else {
            return Ok(None);
        };
        let R::Symbol(symbol) = self.0.realm.load(cell).map_err(|_| Error::Heap)? else {
            return Ok(None);
        };
        let text = R::String(symbol.symbol_text());
        let number = R::Symbol(symbol);
        let (first, first_method, second, second_method) = if string_hint {
            (
                text,
                ("toString", SymbolPrototypeMethod::ToString),
                number,
                ("valueOf", SymbolPrototypeMethod::ValueOf),
            )
        } else {
            (
                number,
                ("valueOf", SymbolPrototypeMethod::ValueOf),
                text,
                ("toString", SymbolPrototypeMethod::ToString),
            )
        };
        for (value, (name, wanted)) in [(first, first_method), (second, second_method)] {
            match self.wrapper_method((name, wanted))? {
                WrapperMethod::Intrinsic => return Ok(Some(value)),
                // Object.prototype.toString is virtual, so it is not an own
                // property on its prototype. A wrapper whose chain reaches it
                // gets the ordinary object tag; valueOf returns the wrapper
                // itself and conversion moves on to toString.
                WrapperMethod::ObjectDefault if name == "toString" => {
                    return Ok(Some(
                        self.tagged_object_string()?
                            .unwrap_or_else(|| R::text("[object Object]")),
                    ));
                }
                WrapperMethod::ObjectDefault | WrapperMethod::Absent => {}
            }
        }
        Err(Error::Unsupported {
            offset: 0,
            opcode: "Symbol.toPrimitive",
        })
    }

    /// How the first conversion member named `name` resolves.
    fn wrapper_method(
        &self,
        (name, wanted): (&str, SymbolPrototypeMethod),
    ) -> Result<WrapperMethod, Error> {
        let realm = &self.0.realm;
        let object_prototype = realm.prototypes().map_err(|_| Error::Heap)?.object;
        let key = PropertyKey::from(name);
        let mut cursor = Some(self.0.id);
        while let Some(step) = cursor {
            match realm
                .space
                .get_own_property(step, &key)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { value, .. }) => {
                    if value == Value::UNDEFINED || value == Value::NULL {
                        return Ok(WrapperMethod::Absent);
                    }
                    if let Some((_, CollectionFunction::SymbolPrototype(method))) =
                        realm.collection_functions.borrow().get(&value).copied()
                    {
                        return Ok(if method == wanted {
                            WrapperMethod::Intrinsic
                        } else {
                            WrapperMethod::Absent
                        });
                    }
                    let callable = match realm.load(value) {
                        Ok(R::Object(object)) => object.is_callable()?,
                        _ => false,
                    };
                    if callable {
                        return Err(Error::Unsupported {
                            offset: 0,
                            opcode: "Symbol.toPrimitive",
                        });
                    }
                    return Ok(WrapperMethod::Absent);
                }
                Some(Property::Accessor { get, .. }) => {
                    return if get == Value::UNDEFINED {
                        Ok(WrapperMethod::Absent)
                    } else {
                        Err(Error::Unsupported {
                            offset: 0,
                            opcode: "Symbol.toPrimitive",
                        })
                    };
                }
                None => {
                    if step == object_prototype && matches!(name, "toString" | "valueOf") {
                        return Ok(WrapperMethod::ObjectDefault);
                    }
                    cursor = realm
                        .space
                        .get_prototype_of(step)
                        .map_err(|_| Error::Heap)?
                }
            }
        }
        Ok(WrapperMethod::Absent)
    }

    /// Like [`Self::wrapper_primitive`], for a conversion that must also see
    /// the built-in `Symbol.toPrimitive` on an object that is not a wrapper:
    /// that method throws for any receiver but a symbol. An object with a
    /// script `Symbol.toPrimitive`, or a wrapper without the built-in one, is
    /// unsupported; any other object has no hook and gives `None`.
    pub(crate) fn conversion_primitive(&self) -> Result<Option<ObjectRef>, Error> {
        let unsupported = Error::Unsupported {
            offset: 0,
            opcode: "Symbol.toPrimitive",
        };
        match self.primitive_hook()? {
            PrimitiveHook::Symbol(symbol) => Ok(Some(symbol)),
            PrimitiveHook::Custom => Err(unsupported),
            PrimitiveHook::Invalid => Err(Error::SymbolType(
                "Symbol.toPrimitive is not a function, undefined, or null",
            )),
            PrimitiveHook::Absent => Ok(None),
        }
    }

    /// What this object's `Symbol.toPrimitive` is. The built-in method of a
    /// wrapper gives its symbol, and the same method on any other receiver
    /// throws, as it does natively. A script function is not run here.
    pub(crate) fn primitive_hook(&self) -> Result<PrimitiveHook, Error> {
        let Root { realm, id, .. } = &*self.0;
        let key = realm
            .well_known_key(WellKnown::ToPrimitive)
            .map_err(|_| Error::Heap)?;
        let mut cursor = Some(*id);
        while let Some(step) = cursor {
            match realm
                .space
                .get_own_property(step, &key)
                .map_err(|_| Error::Heap)?
            {
                Some(Property::Data { value, .. }) => {
                    if value == Value::UNDEFINED || value == Value::NULL {
                        return Ok(PrimitiveHook::Absent);
                    }
                    let intrinsic = realm.collection_functions.borrow().get(&value).copied();
                    if let Some((
                        _,
                        CollectionFunction::SymbolPrototype(SymbolPrototypeMethod::ToPrimitive),
                    )) = intrinsic
                    {
                        return match self.wrapped_symbol() {
                            Some(symbol) => Ok(PrimitiveHook::Symbol(symbol)),
                            None => Err(Error::SymbolType(VALUE_OF_ERROR)),
                        };
                    }
                    if intrinsic.is_some() {
                        return Ok(PrimitiveHook::Custom);
                    }
                    let callable = match realm.load(value) {
                        Ok(R::Object(object)) => object.is_callable()?,
                        _ => false,
                    };
                    return Ok(if callable {
                        PrimitiveHook::Custom
                    } else {
                        PrimitiveHook::Invalid
                    });
                }
                Some(Property::Accessor { .. }) => return Ok(PrimitiveHook::Custom),
                None => {
                    cursor = realm
                        .space
                        .get_prototype_of(step)
                        .map_err(|_| Error::Heap)?
                }
            }
        }
        Ok(PrimitiveHook::Absent)
    }
}

impl Runtime<'_> {
    /// `Symbol.prototype.toString`, `valueOf` and `[Symbol.toPrimitive]`.
    pub(crate) fn symbol_prototype_method(
        &self,
        method: SymbolPrototypeMethod,
        receiver: &R,
        offset: usize,
    ) -> Result<R, Error> {
        let Some(symbol) = receiver.this_symbol() else {
            let message = match method {
                SymbolPrototypeMethod::ToString => TO_STRING_ERROR,
                SymbolPrototypeMethod::ValueOf | SymbolPrototypeMethod::ToPrimitive => {
                    VALUE_OF_ERROR
                }
            };
            return Err(self.throw_type_error(message, Site { offset, text: &[] }));
        };
        Ok(match method {
            SymbolPrototypeMethod::ToString => R::String(symbol.symbol_text()),
            SymbolPrototypeMethod::ValueOf | SymbolPrototypeMethod::ToPrimitive => {
                R::Symbol(symbol)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interpreter::RuntimeValue;

    fn text(value: &str) -> std::sync::Arc<[u16]> {
        value.encode_utf16().collect()
    }

    fn symbol_of(value: &R) -> ObjectRef {
        match value {
            R::Symbol(symbol) => symbol.clone(),
            other => panic!("not a symbol: {other:?}"),
        }
    }

    // A wrapper is a new object each time, holds its symbol across
    // collections, and gives it back through `thisSymbolValue`.
    #[test]
    fn a_wrapper_holds_its_symbol_and_is_a_new_object_each_time() {
        let realm = Rc::new(Realm::default());
        let value = realm.new_symbol(Some(text("held")), None).unwrap();
        let symbol = symbol_of(&value);
        let first = symbol.to_wrapper().unwrap();
        let second = symbol.to_wrapper().unwrap();
        assert_ne!(first, second);
        let (R::Object(a), R::Object(b)) = (&first, &second) else {
            panic!("wrappers are objects");
        };
        assert!(a.is_symbol_wrapper() && b.is_symbol_wrapper());
        drop(value);
        drop(symbol);
        for _ in 0..40_000 {
            realm.new_symbol(Some(text("junk")), None).unwrap();
        }
        let held = a.wrapped_symbol().expect("the wrapper keeps its symbol");
        assert_eq!(held.symbol_description().as_deref(), Some(&*text("held")));
        assert_eq!(
            first.this_symbol().unwrap().symbol_text(),
            text("Symbol(held)")
        );
        // The private key is a property of the wrapper that no script sees.
        let keys = a.own_keys().unwrap();
        assert_eq!(keys.len(), 1);
        assert!(realm.script_keys(keys).is_empty());
    }

    // Only a symbol or a wrapper has a symbol value.
    #[test]
    fn only_symbols_and_wrappers_have_a_symbol_value() {
        let realm = Rc::new(Realm::default());
        let plain = realm.create(None).unwrap();
        assert!(plain.this_symbol().is_none());
        assert!(RuntimeValue::text("x").this_symbol().is_none());
        let value = realm.new_symbol(None, None).unwrap();
        assert!(value.this_symbol().is_some());
    }
}
