// SPDX-License-Identifier: BSD-3-Clause
//! Per-realm roots for shared prototype identities. The heap traces ordinary
//! prototype links and accessor functions. No callback owns a strong realm.
use super::regex_legacy::LegacyField;
use super::*;
use crate::interpreter::PrototypeKind;
use crate::objects::CollectionKind;
use crate::property::Descriptor;

#[derive(Clone, Copy)]
pub(super) struct Prototypes {
    pub(super) object: Value,
    global: Value,
    pub(super) array: Value,
    string: Value,
    number: Value,
    boolean: Value,
    bigint: Value,
    pub(super) map: Value,
    pub(super) set: Value,
    pub(super) regexp: Value,
    regexp_constructor: Value,
    pub(super) map_iterator: Value,
    pub(super) set_iterator: Value,
    pub(super) array_iterator: Value,
    pub(super) errors: [Value; super::ERROR_KIND_COUNT],
    pub(super) error_constructors: [Value; super::ERROR_KIND_COUNT],
}

impl Prototypes {
    pub(super) fn roots(self) -> impl Iterator<Item = Value> {
        [
            self.object,
            self.global,
            self.array,
            self.string,
            self.number,
            self.boolean,
            self.bigint,
            self.map,
            self.set,
            self.regexp,
            self.regexp_constructor,
            self.map_iterator,
            self.set_iterator,
            self.array_iterator,
        ]
        .into_iter()
        .chain(self.errors)
        .chain(self.error_constructors)
    }
}

impl Realm {
    pub(super) fn prototypes(self: &Rc<Self>) -> Result<Prototypes, Error> {
        if let Some(roots) = self.prototypes.get() {
            return Ok(roots);
        }
        let roots = self.init_prototypes().map_err(|_| Error::Heap)?;
        self.prototypes.set(Some(roots));
        Ok(roots)
    }

    /// The realm's real prototype identity for an unshadowed global.
    pub(super) fn prototype_value(self: &Rc<Self>, kind: PrototypeKind) -> Result<R, Error> {
        let roots = self.prototypes()?;
        let id = match kind {
            PrototypeKind::Array => roots.array,
            PrototypeKind::Object => roots.object,
            PrototypeKind::Number => roots.number,
            PrototypeKind::String => roots.string,
            PrototypeKind::Boolean => roots.boolean,
            PrototypeKind::BigInt => roots.bigint,
            PrototypeKind::Map => roots.map,
            PrototypeKind::Set => roots.set,
            PrototypeKind::RegExp => roots.regexp,
            PrototypeKind::Error(kind) => roots.errors[kind],
        };
        self.load(id)
    }

    /// The realm's first-class `RegExp` constructor function.
    pub(in crate::interpreter) fn regexp_constructor_value(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.regexp_constructor)
    }

    pub(in crate::interpreter) fn global_this(self: &Rc<Self>) -> Result<R, Error> {
        self.load(self.prototypes()?.global)
    }

    fn init_prototypes(self: &Rc<Self>) -> Result<Prototypes, ObjError> {
        let space = &self.space;
        let object = space.new_object(None)?;
        let global = space.new_object(Some(object))?;
        space.define_own_property(
            global,
            &"globalThis".into(),
            &Descriptor::data(Some(global), Some(true), Some(false), Some(true)),
        )?;
        let array = space.new_array(Some(object), 0)?;
        let string = space.new_object(Some(object))?;
        let number = space.new_object(Some(object))?;
        let boolean = space.new_object(Some(object))?;
        let bigint = space.new_object(Some(object))?;
        let mut errors = [Value::NULL; super::ERROR_KIND_COUNT];
        let mut error_constructors = [Value::NULL; super::ERROR_KIND_COUNT];
        for (kind, name) in super::error_kinds().enumerate() {
            let prototype = if kind == 0 {
                space.new_object(Some(object))?
            } else {
                space.new_object(Some(errors[0]))?
            };
            for (key, value) in [
                ("name", self.prototype_string(name)?),
                ("message", self.prototype_string("")?),
            ] {
                space.define_own_property(
                    prototype,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
                )?;
            }
            let constructor = space.new_object(Some(object))?;
            space.define_own_property(
                constructor,
                &"prototype".into(),
                &Descriptor::data(Some(prototype), Some(false), Some(false), Some(false)),
            )?;
            for (key, text) in [("name", name), ("length", "")] {
                let value = if key == "length" {
                    Value::Scalar(Word::from_u32(1))
                } else {
                    self.prototype_string(text)?
                };
                space.define_own_property(
                    constructor,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
                )?;
            }
            space.define_own_property(
                prototype,
                &"constructor".into(),
                &Descriptor::data(Some(constructor), Some(true), Some(false), Some(true)),
            )?;
            errors[kind] = prototype;
            error_constructors[kind] = constructor;
        }
        let getter = space.new_function(
            Rc::new(|space, call| Ok(space.get_prototype_of(call.this)?.unwrap_or(Value::NULL))),
            vec![],
        )?;
        let weak = Rc::downgrade(self);
        let setter = space.new_function(
            Rc::new(move |_space, call| {
                let Some(&value) = call.args.first() else {
                    return Ok(Value::UNDEFINED);
                };
                let realm = weak.upgrade().ok_or(ObjError::NotAnObject)?;
                let proto = if value == Value::NULL {
                    None
                } else if value.is_cell() && !realm.strings.borrow().contains_key(&value) {
                    Some(value)
                } else {
                    return Ok(Value::UNDEFINED);
                };
                if let Some(reason) = realm.change_prototype(call.this, proto)? {
                    return Err(ObjError::TypeError(reason));
                }
                Ok(Value::UNDEFINED)
            }),
            vec![],
        )?;
        space.define_own_property(
            object,
            &"__proto__".into(),
            &Descriptor::accessor(Some(getter), Some(setter), Some(false), Some(true)),
        )?;
        space.define_own_property(
            string,
            &"length".into(),
            &Descriptor::data(
                Some(Value::Scalar(Word::from_u32(0))),
                Some(false),
                Some(false),
                Some(false),
            ),
        )?;
        let map = space.new_object(Some(object))?;
        let set = space.new_object(Some(object))?;
        for (prototype, kind) in [(map, CollectionKind::Map), (set, CollectionKind::Set)] {
            let message = match kind {
                CollectionKind::Map => "Map operation called on non-Map object",
                CollectionKind::Set => "Set operation called on non-Set object",
            };
            let size = space.new_function(
                Rc::new(move |space, call| {
                    if space.collection_kind(call.this)? != Some(kind) {
                        return Err(ObjError::TypeError(message));
                    }
                    Ok(Value::number(space.collection_size(call.this)? as f64))
                }),
                vec![],
            )?;
            space.define_own_property(
                prototype,
                &"size".into(),
                &Descriptor::accessor(Some(size), None, Some(false), Some(true)),
            )?;
        }
        let map_iterator = space.new_object(Some(object))?;
        let set_iterator = space.new_object(Some(object))?;
        for (kind, collection, iterator) in [
            (CollectionKind::Map, map, map_iterator),
            (CollectionKind::Set, set, set_iterator),
        ] {
            for name in [
                "get",
                "set",
                "getOrInsert",
                "has",
                "delete",
                "clear",
                "add",
                "union",
                "intersection",
                "difference",
                "symmetricDifference",
                "isSubsetOf",
                "isSupersetOf",
                "isDisjointFrom",
            ] {
                let method = CollectionMethod::from_name(name).unwrap();
                if method.applies_to(kind) {
                    let id = space.new_object(Some(object))?;
                    self.collection_functions
                        .borrow_mut()
                        .insert(id, (kind, CollectionFunction::Method(method)));
                    space.define_own_property(
                        collection,
                        &name.into(),
                        &Descriptor::data(Some(id), Some(true), Some(false), Some(true)),
                    )?;
                }
            }
            // Set.keys and Set.values share a single function identity.
            let mut values = None;
            for (target, name, method) in [
                (collection, "values", IteratorMethod::Values),
                (collection, "keys", IteratorMethod::Keys),
                (collection, "entries", IteratorMethod::Entries),
                (iterator, "next", IteratorMethod::Next),
            ] {
                let function = if let (CollectionKind::Set, IteratorMethod::Keys, Some(id)) =
                    (kind, method, values)
                {
                    id
                } else {
                    let id = space.new_object(Some(object))?;
                    self.collection_functions
                        .borrow_mut()
                        .insert(id, (kind, CollectionFunction::Iterator(method)));
                    id
                };
                if method == IteratorMethod::Values {
                    values = Some(function);
                }
                space.define_own_property(
                    target,
                    &name.into(),
                    &Descriptor::data(Some(function), Some(true), Some(false), Some(true)),
                )?;
            }
        }
        let array_iterator = space.new_object(Some(object))?;
        let regexp = space.new_object(Some(object))?;
        let regexp_constructor =
            space.new_function(Rc::new(|_, _| Err(ObjError::NotCallable)), vec![])?;
        space.set_prototype_of(regexp_constructor, Some(object))?;
        let regexp_name = self
            .store(R::text("RegExp"))
            .map_err(|_| ObjError::NotAnObject)?;
        self.host_constructors
            .borrow_mut()
            .insert(regexp_constructor, HostConstructor::RegExp);
        for (owner, key, value, writable, enumerable, configurable) in [
            (regexp_constructor, "prototype", regexp, false, false, false),
            (regexp, "constructor", regexp_constructor, true, false, true),
            (
                regexp_constructor,
                "length",
                Value::number(2.0),
                false,
                false,
                true,
            ),
            (regexp_constructor, "name", regexp_name, false, false, true),
            (global, "RegExp", regexp_constructor, true, false, true),
        ] {
            space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(
                    Some(value),
                    Some(writable),
                    Some(enumerable),
                    Some(configurable),
                ),
            )?;
        }
        let weak = Rc::downgrade(self);
        for (name, field, writable) in [
            ("input", LegacyField::Input, true),
            ("$_", LegacyField::Input, true),
            ("leftContext", LegacyField::LeftContext, false),
            ("$`", LegacyField::LeftContext, false),
            ("rightContext", LegacyField::RightContext, false),
            ("$'", LegacyField::RightContext, false),
            ("lastMatch", LegacyField::LastMatch, false),
            ("$&", LegacyField::LastMatch, false),
            ("lastParen", LegacyField::LastParen, false),
            ("$+", LegacyField::LastParen, false),
            ("$1", LegacyField::Capture(0), false),
            ("$2", LegacyField::Capture(1), false),
            ("$3", LegacyField::Capture(2), false),
            ("$4", LegacyField::Capture(3), false),
            ("$5", LegacyField::Capture(4), false),
            ("$6", LegacyField::Capture(5), false),
            ("$7", LegacyField::Capture(6), false),
            ("$8", LegacyField::Capture(7), false),
            ("$9", LegacyField::Capture(8), false),
        ] {
            let getter_weak = weak.clone();
            let getter = space.new_function(
                Rc::new(move |_space, _call| {
                    let realm = getter_weak.upgrade().ok_or(ObjError::NotAnObject)?;
                    realm.legacy_string(realm.legacy_field(field))
                }),
                vec![],
            )?;
            let setter = if writable {
                let setter_weak = weak.clone();
                Some(space.new_function(
                    Rc::new(move |_space, call| {
                        let realm = setter_weak.upgrade().ok_or(ObjError::NotAnObject)?;
                        let value = call.args.first().copied().unwrap_or(Value::UNDEFINED);
                        let value = realm.load(value).map_err(|_| ObjError::NotAnObject)?;
                        let text = value.to_js_string();
                        let units = text
                            .try_string_units(HOST_STRING_LIMIT)
                            .map_err(|_| ObjError::NotAnObject)?;
                        realm.set_legacy_input(units.into_owned());
                        Ok(Value::UNDEFINED)
                    }),
                    vec![],
                )?)
            } else {
                None
            };
            space.define_own_property(
                regexp_constructor,
                &name.into(),
                &Descriptor::accessor(Some(getter), setter, Some(false), Some(true)),
            )?;
        }
        let roots = Prototypes {
            object,
            global,
            array,
            string,
            number,
            boolean,
            bigint,
            map,
            set,
            regexp,
            regexp_constructor,
            map_iterator,
            set_iterator,
            array_iterator,
            errors,
            error_constructors,
        };
        for id in roots.roots() {
            space.vm().protect(id)?;
        }
        Ok(roots)
    }

    pub(super) fn change_prototype(
        &self,
        id: Value,
        proto: Option<Value>,
    ) -> Result<Option<&'static str>, ObjError> {
        if proto.is_some() && self.prototypes.get().is_some_and(|p| p.object == id) {
            return Ok(Some("Cannot set prototype of immutable prototype object"));
        }
        if self.space.set_prototype_of(id, proto)? {
            Ok(None)
        } else if self.space.is_extensible(id)? {
            Ok(Some("cyclic __proto__ value"))
        } else {
            Ok(Some("Attempted to assign to readonly property."))
        }
    }

    pub(super) fn primitive_prototype(self: &Rc<Self>, value: &R) -> Result<Value, Error> {
        let roots = self.prototypes()?;
        match value {
            R::String(_) | R::Rope(_) => Ok(roots.string),
            R::Scalar(w) if w.is_boolean() => Ok(roots.boolean),
            R::Scalar(w) if w.is_number() => Ok(roots.number),
            R::BigInt(_) => Ok(roots.bigint),
            // Symbol.prototype has no members of its own here.
            R::Symbol(_) => Ok(roots.object),
            _ => Err(Error::Property),
        }
    }

    pub(in crate::interpreter) fn read_property(
        self: &Rc<Self>,
        base: &R,
        property: &R,
    ) -> Result<R, Error> {
        if matches!(base, R::Object(_)) {
            return base.get(property);
        }
        let own = base.get(property)?;
        if !own.as_scalar().is_some_and(Word::is_undefined) {
            return Ok(own);
        }
        let prototype = self.primitive_prototype(base)?;
        let key = property.key()?;
        // The legacy getter returns the prototype of the boxed receiver.
        if key == PropertyKey::from("__proto__")
            && let Some(roots) = self.prototypes.get()
            && !self
                .space
                .has_own_property(prototype, &key)
                .map_err(|_| Error::Heap)?
            && self
                .space
                .get_prototype_of(prototype)
                .map_err(|_| Error::Heap)?
                == Some(roots.object)
            && self
                .space
                .get_own_property(roots.object, &key)
                .map_err(|_| Error::Heap)?
                .is_some_and(|p| p.value().is_none())
        {
            return self.load(prototype);
        }
        self.load(
            self.space
                .get(prototype, &key, prototype)
                .map_err(|_| Error::Heap)?,
        )
    }
}
