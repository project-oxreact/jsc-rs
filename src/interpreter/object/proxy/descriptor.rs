// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
// Adapted from WebKit Source/JavaScriptCore/runtime/ProxyObject.cpp.
// See ../../WEBKIT-LICENSES.

use super::{
    ClosureTrace, Completion, Error, Kind, ObjError, ObjectRef, Property, R, Runtime, Site, Trap,
    Word, builtins, unsupported,
};
use crate::interpreter::object::{Realm, define_property};
use crate::objects::Value;
use crate::property::{Descriptor, PropertyKey, validate_and_apply};
use std::rc::Rc;

const UNDEFINED: R = R::Scalar(Word::UNDEFINED);

fn descriptor_absent(query: Query) -> R {
    if matches!(query, Query::Has | Query::Enumerable) {
        Word::FALSE.into()
    } else {
        UNDEFINED
    }
}

// Hold rooted values separately from the mutable trap argument. In particular,
// a trap can remove a function from that argument and then trigger collection.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Snapshot(pub(super) Descriptor<R>);
impl Eq for Snapshot {}

impl Snapshot {
    pub(super) fn trace(&self, trace: &mut ClosureTrace<'_>) {
        for value in [self.0.value(), self.0.getter(), self.0.setter()]
            .into_iter()
            .flatten()
        {
            trace.register(value);
        }
    }

    pub(super) fn read(
        realm: &Rc<Realm>,
        value: &R,
        site: Site<'_>,
        complete: bool,
    ) -> Result<Self, Error> {
        if matches!(value,R::Object(o) if o.is_proxy()) {
            return Err(unsupported());
        }
        let desc = define_property::to_descriptor(&Runtime::new(realm), value, site)?;
        Self::from_descriptor(realm, &desc, complete)
    }

    fn from_descriptor(
        realm: &Rc<Realm>,
        desc: &Descriptor<Value>,
        complete: bool,
    ) -> Result<Self, Error> {
        let load = |v: Option<&_>| {
            v.map(|v| realm.load(*v))
                .transpose()
                .map(|v| v.or_else(|| complete.then_some(UNDEFINED)))
        };
        let flag = |v: Option<bool>| v.or_else(|| complete.then_some(false));
        let enumerable = flag(desc.enumerable_state());
        let configurable = flag(desc.configurable_state());
        Ok(Self(if desc.is_accessor() {
            Descriptor::accessor(
                load(desc.getter())?,
                load(desc.setter())?,
                enumerable,
                configurable,
            )
        } else {
            Descriptor::data(
                load(desc.value())?,
                flag(desc.writable_state()),
                enumerable,
                configurable,
            )
        }))
    }

    pub(super) fn object(&self, realm: &Rc<Realm>) -> Result<R, Error> {
        let result = realm.create(None)?;
        let d = &self.0;
        let boolean = |v: bool| R::from(Word::from_bool(v));
        for (name, value) in [
            ("value", d.value().cloned()),
            ("writable", d.writable_state().map(boolean)),
            ("get", d.getter().cloned()),
            ("set", d.setter().cloned()),
            ("enumerable", d.enumerable_state().map(boolean)),
            ("configurable", d.configurable_state().map(boolean)),
        ] {
            if let Some(value) = value {
                result.object()?.put(name.into(), value, true, true)?;
            }
        }
        Ok(result)
    }

    pub(super) fn property(&self) -> Property<R> {
        let d = &self.0;
        if d.is_accessor() {
            Property::accessor(
                d.getter().cloned().unwrap_or(UNDEFINED),
                d.setter().cloned().unwrap_or(UNDEFINED),
                d.enumerable(),
                d.configurable(),
            )
        } else {
            Property::data(
                d.value().cloned().unwrap_or(UNDEFINED),
                d.writable(),
                d.enumerable(),
                d.configurable(),
            )
        }
    }

    fn compatible(&self, current: Option<&Property<R>>, extensible: bool) -> bool {
        validate_and_apply(
            current,
            extensible,
            &self.0,
            &UNDEFINED,
            |a, b| builtins::same_value(a, b) || (a.is_string_like() && a == b),
            PartialEq::eq,
        )
        .is_ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Query {
    Descriptor,
    Has,
    Enumerable,
    Writable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Define {
    Object,
    Reflect,
    Write(bool),
}

impl ObjectRef {
    pub(crate) fn proxy_enumerable(&self, args: &[R], site: Site<'_>) -> Result<R, Error> {
        self.proxy_descriptor(args, Query::Enumerable, site)
    }

    pub(in crate::interpreter::object) fn proxy_has_own(
        &self,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        self.proxy_descriptor(args, Query::Has, site)
    }

    pub(super) fn proxy_descriptor(
        &self,
        args: &[R],
        query: Query,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let key = args.get(1).unwrap_or(&UNDEFINED).key()?;
        let name = self.key_value(key.clone())?;
        let mut current = self.clone();
        for _ in 0..super::MAX_PROXY_CHAIN {
            let kind = if query != Query::Descriptor && current.embedding_class_target().is_some() {
                Kind::ClassQuery(query)
            } else {
                Kind::Descriptor(query)
            };
            let target = current.prepare(kind, vec![name.clone()], true)?;
            if !target.is_proxy() {
                if query != Query::Descriptor {
                    let found = self
                        .0
                        .realm
                        .space
                        .get_own_property(target.identity(), &key)
                        .map_err(|_| Error::Heap)?
                        .is_some_and(|p| query == Query::Has || p.enumerable());
                    return Ok(Word::from_bool(found).into());
                }
                return define_property::get_own(
                    &Runtime::new(&self.0.realm),
                    &[R::Object(target), name],
                    site,
                );
            }
            current = target;
        }
        Err(Error::StackOverflow)
    }

    /// Descriptor field getters have already run in script frames. Keep the
    /// result for invariant checks even if the trap mutates its argument.
    pub(in crate::interpreter::object) fn proxy_definition_target(
        &self,
        key: PropertyKey,
        descriptor: &Descriptor<Value>,
        reflect: bool,
    ) -> Result<ObjectRef, Error> {
        let desc = Snapshot::from_descriptor(&self.0.realm, descriptor, false)?;
        let key = self.key_value(key)?;
        let outer = (!reflect).then(|| R::Object(self.clone()));
        let mut current = self.clone();
        for index in 0..super::MAX_PROXY_CHAIN {
            let target = if index == 0 {
                current.prepare_definition(key.clone(), desc.clone(), !reflect)?
            } else if let Some(outer) = &outer {
                current.prepare_definition_nested(
                    key.clone(),
                    desc.clone(),
                    !reflect,
                    outer.clone(),
                )?
            } else {
                current.prepare_definition(key.clone(), desc.clone(), !reflect)?
            };
            if !target.is_proxy() {
                return Ok(target);
            }
            current = target;
        }
        Err(Error::StackOverflow)
    }

    fn prepare_definition(&self, key: R, desc: Snapshot, object: bool) -> Result<ObjectRef, Error> {
        let params = vec![key, desc.object(&self.0.realm)?];
        let mode = if object {
            Define::Object
        } else {
            Define::Reflect
        };
        self.prepare(Kind::Define(mode, Box::new(desc)), params, true)
    }

    fn prepare_definition_nested(
        &self,
        key: R,
        desc: Snapshot,
        object: bool,
        outer: R,
    ) -> Result<ObjectRef, Error> {
        let params = vec![key, desc.object(&self.0.realm)?];
        let mode = if object {
            Define::Object
        } else {
            Define::Reflect
        };
        self.prepare(
            Kind::DefineNested {
                mode,
                desc: Box::new(desc),
                result: Box::new(outer),
            },
            params,
            true,
        )
    }

    pub(super) fn proxy_define(
        &self,
        args: &[R],
        object: bool,
        site: Site<'_>,
    ) -> Result<R, Error> {
        let realm = &self.0.realm;
        let key = self.key_value(args.get(1).unwrap_or(&UNDEFINED).key()?)?;
        let input = args.get(2).unwrap_or(&UNDEFINED);
        let desc = Snapshot::read(realm, input, site, false)?;
        let outer = object.then(|| R::Object(self.clone()));
        let mut current = self.clone();
        for index in 0..super::MAX_PROXY_CHAIN {
            let target = if index == 0 {
                current.prepare_definition(key.clone(), desc.clone(), object)?
            } else if let Some(outer) = &outer {
                current.prepare_definition_nested(
                    key.clone(),
                    desc.clone(),
                    object,
                    outer.clone(),
                )?
            } else {
                current.prepare_definition(key.clone(), desc.clone(), object)?
            };
            if !target.is_proxy() {
                let forwarded = [R::Object(target), key, input.clone()];
                let runtime = Runtime::new(realm);
                return if object {
                    define_property::define(&runtime, &forwarded, site)?;
                    Ok(outer.unwrap_or_else(|| R::Object(self.clone())))
                } else {
                    define_property::define_reflect(&runtime, &forwarded, site)
                };
            }
            current = target;
        }
        Err(Error::StackOverflow)
    }
}

impl ObjectRef {
    /// `[[DefineOwnProperty]]` for a class field whose receiver is this proxy.
    /// Class field definition uses the ordinary define semantics, so a trap
    /// runs and a refused definition throws as `Object.defineProperty` does.
    pub(in crate::interpreter::object) fn proxy_define_field(
        &self,
        key: R,
        value: Value,
        writable: bool,
        enumerable: Option<bool>,
        configurable: Option<bool>,
        site: Site<'_>,
    ) -> Result<(), Error> {
        let realm = &self.0.realm;
        let descriptor = Descriptor::data(Some(value), Some(writable), enumerable, configurable);
        let snapshot = Snapshot::from_descriptor(realm, &descriptor, true)?;
        let descriptor_object = snapshot.object(realm)?;
        self.proxy_define(
            &[R::Object(self.clone()), key, descriptor_object],
            true,
            site,
        )?;
        Ok(())
    }
}

impl Trap {
    /// The target's own property, through its `getOwnPropertyDescriptor`
    /// trap when the target is a proxy.
    pub(super) fn current(&self) -> Result<Option<Property<R>>, Error> {
        let realm = &self.target.0.realm;
        if self.target.is_proxy() {
            return self.target_property(self.args[0].clone());
        }
        let key = self.args[0].key()?;
        let own = realm
            .space
            .get_own_property(self.target.identity(), &key)
            .map_err(|error| match error {
                ObjError::UnsupportedProxy => unsupported(),
                _ => Error::Heap,
            })?;
        // A C class describes its static function as configurable, so no
        // invariant compares its value. Describing it still runs a script's
        // getter there.
        if own.is_some()
            && realm
                .space
                .class_function(self.target.identity(), &key)
                .map_err(|_| Error::Heap)?
                .is_some()
        {
            realm.class_current(self.target.identity(), &key)?;
            return Ok(Some(Property::data(
                Word::UNDEFINED.into(),
                false,
                false,
                true,
            )));
        }
        Ok(match own {
            Some(Property::Data {
                value,
                writable,
                enumerable,
                configurable,
            }) => Some(Property::data(
                realm.load(value)?,
                writable,
                enumerable,
                configurable,
            )),
            Some(Property::Accessor {
                get,
                set,
                enumerable,
                configurable,
            }) => Some(Property::accessor(
                realm.load(get)?,
                realm.load(set)?,
                enumerable,
                configurable,
            )),
            None => None,
        })
    }

    pub(super) fn finish_class_query(&self, result: &R, query: Query) -> Completion {
        let found = if result.truthy() {
            // A class property is neither writable nor enumerable.
            query == Query::Has
        } else {
            let key = self.args[0].key()?;
            let own = self
                .target
                .0
                .realm
                .space
                .get_own_property(self.target.identity(), &key)
                .map_err(|_| Error::Heap)?;
            own.is_some_and(|p| match query {
                Query::Writable => p.writable() == Some(true),
                Query::Enumerable => p.enumerable(),
                Query::Has | Query::Descriptor => true,
            })
        };
        Ok(Ok(Word::from_bool(found).into()))
    }

    pub(super) fn finish_descriptor(&self, result: R, query: Query) -> Completion {
        let class = self.is_class();
        let current = if class { None } else { self.current()? };
        if result.as_scalar().is_some_and(Word::is_undefined) {
            if let Some(p) = current {
                if !p.configurable() {
                    return self.fail("When the result of 'getOwnPropertyDescriptor' is undefined the target must be configurable");
                }
                if !self.extensible()? {
                    return self.fail("When 'getOwnPropertyDescriptor' returns undefined, the 'target' of a Proxy should be extensible");
                }
            }
            return Ok(Ok(descriptor_absent(query)));
        }
        if !matches!(result, R::Object(_)) {
            return self.fail(
                "result of 'getOwnPropertyDescriptor' call should either be an Object or undefined",
            );
        }
        let extensible = self.extensible()?;
        let result = self.plain_descriptor(result)?;
        let realm = &self.target.0.realm;
        let desc = match Snapshot::read(
            realm,
            &result,
            Site {
                offset: 0,
                text: &[],
            },
            true,
        ) {
            Err(Error::Thrown { value, .. }) => return Ok(Err(value)),
            other => other?,
        };
        if !class && !desc.compatible(current.as_ref(), extensible) {
            return self.fail("Result from 'getOwnPropertyDescriptor' fails the IsCompatiblePropertyDescriptor test");
        }
        if !class && !desc.0.configurable() {
            let Some(p) = current.filter(|p| !p.configurable()) else {
                return self.fail("Result from 'getOwnPropertyDescriptor' can't be non-configurable when the 'target' doesn't have it as an own property or if it is a configurable own property on 'target'");
            };
            if desc.0.writable_state() == Some(false) && p.writable() == Some(true) {
                return self.fail("Result from 'getOwnPropertyDescriptor' can't be non-configurable and non-writable when the target's property is writable");
            }
        }
        Ok(Ok(match query {
            Query::Writable => Word::from_bool(desc.0.writable()).into(),
            Query::Has => Word::TRUE.into(),
            Query::Enumerable => Word::from_bool(desc.0.enumerable()).into(),
            Query::Descriptor => desc.object(realm)?,
        }))
    }

    pub(super) fn finish_define(
        &self,
        result: R,
        mode: Define,
        desc: &Snapshot,
        outer: Option<&R>,
    ) -> Completion {
        let object = mode == Define::Object;
        if !result.truthy() && mode == Define::Write(true) {
            return self.fail("Attempted to assign to readonly property.");
        }
        if !result.truthy() {
            if object {
                return self.fail(&format!(
                    "Proxy's 'defineProperty' trap returned falsy value for property '{}'",
                    self.args[0]
                ));
            }
            return Ok(Ok(Word::FALSE.into()));
        }
        if self.is_class() {
            return Ok(Ok(if object {
                outer
                    .cloned()
                    .unwrap_or_else(|| R::Object(self.proxy.clone()))
            } else {
                Word::TRUE.into()
            }));
        }
        let locked = desc.0.configurable_state() == Some(false);
        let current = self.current()?;
        let extensible = self.extensible()?;
        if let Some(current) = current {
            if !desc.compatible(Some(&current), extensible) {
                return self.fail("Proxy's 'defineProperty' trap did not define a property on its target that is compatible with the trap's input descriptor");
            }
            if locked && current.configurable() {
                return self.fail("Proxy's 'defineProperty' trap did not define a non-configurable property on its target even though the input descriptor to the trap said it must do so");
            }
            if !current.configurable()
                && current.writable() == Some(true)
                && desc.0.writable_state() == Some(false)
            {
                return self.fail("Proxy's 'defineProperty' trap returned true for a non-writable input descriptor when the target's property is non-configurable and writable");
            }
        } else if !extensible {
            return self.fail("Proxy's 'defineProperty' trap returned true even though getOwnPropertyDescriptor of the Proxy's target returned undefined and the target is non-extensible");
        } else if locked {
            return self.fail("Proxy's 'defineProperty' trap returned true for a non-configurable field even though getOwnPropertyDescriptor of the Proxy's target returned undefined");
        }
        Ok(Ok(if object {
            outer
                .cloned()
                .unwrap_or_else(|| R::Object(self.proxy.clone()))
        } else {
            Word::TRUE.into()
        }))
    }
}

impl Runtime<'_> {
    /// Inspect only own fields on the fresh descriptor. Inherited fields
    /// must not leak into an internal integrity-level update.
    pub(crate) fn proxy_integrity(
        &self,
        method: crate::interpreter::ObjectMethod,
        args: &[R],
        site: Site<'_>,
    ) -> Result<R, Error> {
        use crate::interpreter::ObjectMethod::{IsFrozen, IsSealed, Seal};
        let [R::Object(proxy), key, current] = args else {
            return Err(Error::Heap);
        };
        let space = &self.realm().space;
        let writable = if method == Seal {
            None
        } else {
            let object = current.object()?;
            if space
                .has_own_property(object.identity(), &"writable".into())
                .map_err(|_| Error::Heap)?
            {
                Some(object.own_data(&"writable".into())?.truthy())
            } else {
                None
            }
        };
        if matches!(method, IsFrozen | IsSealed) {
            let configurable = current.object()?.own_data(&"configurable".into())?.truthy();
            return Ok(Word::from_bool(
                !configurable && (method == IsSealed || writable != Some(true)),
            )
            .into());
        }
        let lock = |writable| Descriptor::data(None, writable, None, Some(false));
        let writable = writable.map(|_| false);
        let desc = Snapshot(lock(writable));
        let params = vec![key.clone(), desc.object(self.realm())?];
        let kind = Kind::Define(Define::Object, Box::new(desc));
        let target = proxy.resolve(proxy, &kind, &params)?;
        let update = Descriptor::data(None, writable, None, Some(false));
        define_property::define_one(self, target.identity(), &key.key()?, &update, site, false)?;
        Ok(UNDEFINED)
    }
}
