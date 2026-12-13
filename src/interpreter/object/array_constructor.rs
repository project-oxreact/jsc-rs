// SPDX-License-Identifier: BSD-3-Clause
//! The constructor is a realm root, independent of the global binding and
//! the writable constructor property on Array.prototype.

use super::*;
use crate::property::Descriptor;

impl Realm {
    pub(super) fn install_array_constructor(
        self: &Rc<Self>,
        global: Value,
        prototype: Value,
        function: Value,
    ) -> Result<Value, ObjError> {
        let constructor = self.space.new_object(Some(function))?;
        self.host_constructors
            .borrow_mut()
            .insert(constructor, HostConstructor::Array);
        let define = |owner, key: &str, value, writable, configurable| {
            self.space.define_own_property(
                owner,
                &key.into(),
                &Descriptor::data(Some(value), Some(writable), Some(false), Some(configurable)),
            )
        };
        let is_array = self.function_value(function, "isArray", 1, CollectionFunction::IsArray)?;
        define(constructor, "isArray", is_array, true, true)?;
        define(constructor, "length", Value::int32(1), false, true)?;
        define(
            constructor,
            "name",
            self.prototype_string("Array")?,
            false,
            true,
        )?;
        define(constructor, "prototype", prototype, false, false)?;
        define(prototype, "constructor", constructor, true, true)?;
        define(global, "Array", constructor, true, true)?;

        let getter = self
            .space
            .new_function(Rc::new(|_, call| Ok(call.this)), vec![])?;
        self.space.set_prototype_of(getter, Some(function))?;
        self.collection_functions
            .borrow_mut()
            .insert(getter, iteration::IDENTITY);
        define(getter, "length", Value::int32(0), false, true)?;
        define(
            getter,
            "name",
            self.prototype_string("get [Symbol.species]")?,
            false,
            true,
        )?;
        self.space.define_own_property(
            constructor,
            &self.well_known_key(WellKnown::Species)?,
            &Descriptor::accessor(Some(getter), None, Some(false), Some(true)),
        )?;
        Ok(constructor)
    }
}

impl Runtime<'_> {
    pub(in crate::interpreter) fn array_construct(
        &self,
        args: &[R],
        offset: usize,
        new_target: Option<&R>,
    ) -> Result<R, Error> {
        // GetPrototypeFromConstructor is observable even when validation of
        // the single numeric length will fail.
        let derived = self.realm.derived_prototype(new_target)?;
        let result = self.construct_array(args, false, offset)?;
        if let Some(prototype) = derived {
            if prototype.is_proxy() {
                return Err(super::proxy::unsupported());
            }
            if prototype.identity() != self.realm.prototypes()?.array {
                let id = result.object()?.identity();
                if !self
                    .realm
                    .space
                    .set_prototype_of(id, Some(prototype.identity()))
                    .map_err(|_| Error::Heap)?
                {
                    return Err(Error::Heap);
                }
            }
        }
        Ok(result)
    }
}
