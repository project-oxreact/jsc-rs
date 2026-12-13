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
    /// A callback's lexical links index a particular VM's frame table.
    pub(in crate::interpreter) fn belongs_to(&self, realm: &Rc<Realm>) -> bool {
        Rc::ptr_eq(&self.0.realm, realm)
    }
}
