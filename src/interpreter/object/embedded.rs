// SPDX-License-Identifier: BSD-3-Clause
//! Function objects whose behavior belongs to the embedder. The realm only
//! records which embedder function a cell stands for; the interpreter stops
//! at a call and the embedder supplies the answer. Nothing here runs host
//! code, so no borrow of the realm is held while the embedder works.

use super::*;
use crate::property::Descriptor;

impl Realm {
    /// A callable with `Function.prototype`, an own `length` and `name`, and
    /// no other property. `constructor` allows `new` and
    /// `Reflect.construct`; the embedder then makes the instance.
    #[allow(dead_code)] // Called by the persistent session.
    pub(crate) fn embedded_function(
        self: &Rc<Self>,
        id: u32,
        name: &[u16],
        length: f64,
        constructor: bool,
    ) -> Result<R, Error> {
        self.collect()?;
        let parent = self.prototypes()?.function_prototype;
        let function = self.vm_function(parent).map_err(|_| Error::Heap)?;
        // Root the cell before anything else can allocate or collect.
        let rooted = self.load(function)?;
        let label = self.store_with(R::String(name.into()), false)?;
        for (key, value) in [("length", Value::number(length)), ("name", label)] {
            self.space
                .define_own_property(
                    function,
                    &key.into(),
                    &Descriptor::data(Some(value), Some(false), Some(false), Some(true)),
                )
                .map_err(|_| Error::Heap)?;
        }
        self.host_constructors
            .borrow_mut()
            .insert(function, HostConstructor::Embedded { id, constructor });
        Ok(rooted)
    }
}

impl Realm {
    /// Define a writable, configurable, non-enumerable data property of the
    /// global object, as the builtins are defined.
    pub(crate) fn define_global_builtin(
        self: &Rc<Self>,
        name: &[u16],
        value: &R,
    ) -> Result<(), Error> {
        self.collect()?;
        let global = self.prototypes()?.global;
        let value = self.store_with(value.clone(), true)?;
        let key = crate::property::PropertyKey::string(name);
        self.space
            .define_own_property(
                global,
                &key,
                &Descriptor::data(Some(value), Some(true), Some(false), Some(true)),
            )
            .map_err(|_| Error::Heap)
    }

    /// Define an enumerable, writable and configurable data property of the
    /// global object, as an embedder does with a plain property write.
    pub(crate) fn define_global_property(
        self: &Rc<Self>,
        name: &[u16],
        value: &R,
    ) -> Result<(), Error> {
        self.collect()?;
        let global = self.prototypes()?.global;
        let value = self.store_with(value.clone(), true)?;
        let key = crate::property::PropertyKey::string(name);
        self.space
            .define_own_property(
                global,
                &key,
                &Descriptor::data(Some(value), Some(true), Some(true), Some(true)),
            )
            .map_err(|_| Error::Heap)
    }
}

impl ObjectRef {
    /// The embedder function this object stands for.
    #[allow(dead_code)] // Used by the embedding layer.
    pub(crate) fn embedded_id(&self) -> Option<u32> {
        match self.host_constructor() {
            Some(HostConstructor::Embedded { id, .. }) => Some(id),
            _ => None,
        }
    }
}

impl ObjectRef {
    /// `new Proxy(self, handler)` without reading the global constructor.
    pub(crate) fn embedding_proxy(&self, handler: &ObjectRef) -> Result<R, Error> {
        let realm = &self.0.realm;
        realm.collect()?;
        let proxy = realm
            .space
            .new_proxy(self.identity(), handler.identity())
            .map_err(|_| Error::Heap)?;
        realm.load(proxy)
    }

    /// The key of `Symbol.hasInstance`, `Symbol.toPrimitive` or
    /// `Symbol.toStringTag` in this object's realm.
    pub(crate) fn embedding_well_known(
        &self,
        kind: super::symbols::WellKnown,
    ) -> Result<PropertyKey, Error> {
        self.0.realm.well_known_key(kind).map_err(|_| Error::Heap)
    }
}

impl ObjectRef {
    /// A callback's lexical links index a particular VM's frame table.
    pub(in crate::interpreter) fn belongs_to(&self, realm: &Rc<Realm>) -> bool {
        Rc::ptr_eq(&self.0.realm, realm)
    }
}

impl ObjectRef {
    /// Restore a weak embedding identity only if the original generation
    /// survived collection in this realm.
    pub(crate) fn live_cell(&self, id: Value) -> Result<Option<R>, Error> {
        let realm = &self.0.realm;
        if realm.space.vm().is_live(id).map_err(|_| Error::Heap)? {
            realm.load(id).map(Some)
        } else {
            Ok(None)
        }
    }

    pub(crate) fn embedding_object(&self, array: bool) -> Result<R, Error> {
        self.0.realm.create(array.then_some(0))
    }

    pub(crate) fn embedding_symbol(&self, text: Option<Arc<[u16]>>) -> Result<R, Error> {
        self.0.realm.new_symbol(text, None)
    }

    pub(crate) fn embedding_put(
        &self,
        key: PropertyKey,
        value: R,
        attributes: Option<(bool, bool, bool)>,
    ) -> Result<(), Error> {
        if let Some(attrs) = attributes
            && !self.has(key.clone())?
        {
            self.embedding_define(key, value, attrs)
        } else {
            self.put(key, value, false, false)
        }
    }

    pub(crate) fn embedding_delete(&self, key: PropertyKey) -> Result<bool, Error> {
        self.delete(key)
    }

    pub(crate) fn embedding_prototype(&self, parent: Option<&ObjectRef>) -> Result<bool, Error> {
        self.0
            .realm
            .space
            .set_prototype_of(self.0.id, parent.map(Self::identity))
            .map_err(|_| Error::Property)
    }
}

impl ObjectRef {
    pub(crate) fn embedding_get(&self, key: PropertyKey) -> Result<R, Error> {
        match key {
            PropertyKey::String(name) => self.get(&name),
            PropertyKey::Symbol(_) => self.get_symbol(&key),
        }
    }

    pub(crate) fn embedding_keys(&self) -> Result<Vec<PropertyKey>, Error> {
        self.0
            .realm
            .space
            .keys(self.0.id)
            .map_err(|_| Error::Property)
    }

    pub(crate) fn embedding_parent(&self) -> Result<Option<Self>, Error> {
        let realm = &self.0.realm;
        realm
            .space
            .get_prototype_of(self.0.id)
            .map_err(|_| Error::Property)?
            .map(|id| realm.root(id))
            .transpose()
    }

    pub(crate) fn embedding_defaults(&self) -> Result<[Self; 3], Error> {
        let realm = &self.0.realm;
        let p = realm.prototypes()?;
        Ok([
            realm.root(p.object)?,
            realm.root(p.array)?,
            realm.root(p.function_prototype)?,
        ])
    }

    pub(crate) fn embedding_define(
        &self,
        key: PropertyKey,
        value: R,
        (writable, enumerable, configurable): (bool, bool, bool),
    ) -> Result<(), Error> {
        let realm = &self.0.realm;
        let value = realm.store(value)?;
        let descriptor = Descriptor::data(
            Some(value),
            Some(writable),
            Some(enumerable),
            Some(configurable),
        );
        realm
            .space
            .define_own_property(self.0.id, &key, &descriptor)
            .map_err(|_| Error::Property)
    }
}

impl ObjectRef {
    /// Persistent realms install per-element prototypes and shared accessors,
    /// unlike the minimal interpreter used for standalone snapshots.
    pub(crate) fn embedding_buffer_intrinsic(&self) -> bool {
        self.0.realm.prototypes.get().is_some_and(|p| {
            p.buffers.is_some_and(|buffers| {
                self.0.id == p.typed_iterator_prototype || buffers.roots().any(|id| id == self.0.id)
            })
        })
    }
}

impl crate::interpreter::AccessorCall {
    /// Object-space lookup has finished. Only ordinary accessor calls can
    /// run as independent requests. Proxy traps require a continuation.
    pub(crate) fn embedding_call(self) -> Result<(R, R, Option<R>), Error> {
        if self.proxy.is_some() || self.reflect {
            return Err(Error::Property);
        }
        Ok((R::Object(self.function), self.receiver, self.argument))
    }
}

impl ObjectRef {
    /// The API calls the intrinsic even if script replaced globalThis.JSON.
    /// The private callee never becomes a property visible to script.
    pub(crate) fn embedding_stringify(&self) -> Result<R, Error> {
        let realm = &self.0.realm;
        realm.collect()?;
        let function = realm
            .vm_function(realm.prototypes()?.function_prototype)
            .map_err(|_| Error::Heap)?;
        realm.host_constructors.borrow_mut().insert(
            function,
            HostConstructor::Builtin(BuiltinFrame::JsonStringify),
        );
        realm.load(function)
    }
}
