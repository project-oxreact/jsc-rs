// SPDX-License-Identifier: BSD-3-Clause
//! The C property operations on a script's `Proxy`. C holds no state for one:
//! each operation is the realm's `Reflect` method, so that the traps run.

use super::live::OwnedKey;
use super::{
    Failure, MAX_PROPERTIES, MAX_UNITS, OpaqueJSContext, PropertyNames, Slot, Value, mutation,
};
use crate::embedding::context::Evaluated;
use crate::interpreter::ReflectMethod;
use crate::values::ValueBits;
use std::sync::Arc;

impl OpaqueJSContext {
    pub(super) fn is_script_proxy(&self, id: usize) -> bool {
        self.values.lock().is_ok_and(|values| {
            mutation::data(values.get(&id)).is_some_and(|(_, p)| p.script_proxy)
        })
    }

    fn reflect(
        &self,
        id: usize,
        method: ReflectMethod,
        rest: Vec<usize>,
    ) -> Result<usize, Failure> {
        self.call_intrinsic(id, move |global| global.embedding_reflect(method), rest)
    }

    fn key_handle(&self, key: &OwnedKey) -> Result<usize, Failure> {
        match key {
            OwnedKey::Symbol(token) => Ok(*token),
            OwnedKey::Name(name) => self
                .allocate(Value::String(Arc::from(name.as_slice())))
                .ok_or(Failure::Execution),
        }
    }

    fn truth(&self, answer: usize) -> Result<bool, Failure> {
        self.decode(answer)
            .map(|value| matches!(value, Value::Boolean(true)))
            .ok_or(Failure::Execution)
    }

    pub(super) fn proxy_get(&self, id: usize, key: &OwnedKey) -> Result<usize, Failure> {
        let key = self.key_handle(key)?;
        self.reflect(id, ReflectMethod::Get, vec![key])
    }

    pub(super) fn proxy_has(&self, id: usize, key: &OwnedKey) -> Result<bool, Failure> {
        let key = self.key_handle(key)?;
        let found = self.reflect(id, ReflectMethod::Has, vec![key])?;
        self.truth(found)
    }

    /// A write with attributes defines a property the proxy does not have.
    pub(super) fn proxy_set(
        &self,
        id: usize,
        key: &OwnedKey,
        input: usize,
        flags: u32,
    ) -> Result<(), Failure> {
        let define = flags != 0 && !self.proxy_has(id, key)?;
        let key = self.key_handle(key)?;
        if !define {
            return self
                .reflect(id, ReflectMethod::Set, vec![key, input])
                .map(drop);
        }
        let (writable, enumerable, configurable) = Slot::from_flags(input, flags)?.attributes();
        let mut fields = vec![input];
        for field in [writable, enumerable, configurable] {
            fields.push(
                self.immediate(ValueBits::from_bool(field))
                    .ok_or(Failure::Execution)?,
            );
        }
        let operator =
            "(function(v,w,e,c){return {value:v,writable:w,enumerable:e,configurable:c}})";
        let descriptor = match self.apply(id, operator, fields)? {
            Evaluated::Normal(descriptor) => descriptor,
            Evaluated::Thrown(error) => return Err(Failure::Thrown(error)),
            Evaluated::Discarded => return Err(Failure::Execution),
        };
        self.reflect(id, ReflectMethod::DefineProperty, vec![key, descriptor])
            .map(drop)
    }

    pub(super) fn proxy_delete(&self, id: usize, key: &OwnedKey) -> Result<bool, Failure> {
        let key = self.key_handle(key)?;
        let removed = self.reflect(id, ReflectMethod::DeleteProperty, vec![key])?;
        self.truth(removed)
    }

    /// The names `for-in` visits.
    pub(super) fn proxy_names(&self, id: usize) -> Result<PropertyNames, Failure> {
        let operator = "(function(o){var r=[];for(var k in o)r[r.length]=k;return r})";
        let list = match self.apply(id, operator, vec![id])? {
            Evaluated::Normal(list) => list,
            Evaluated::Thrown(error) => return Err(Failure::Thrown(error)),
            Evaluated::Discarded => return Err(Failure::Execution),
        };
        let length: Vec<u16> = "length".encode_utf16().collect();
        let length = self.get_property(list, &length)?;
        let length = self.decode(length).ok_or(Failure::Execution)?.number()? as usize;
        let mut names = Vec::new();
        let mut units = 0;
        for index in 0..length.min(MAX_PROPERTIES) {
            let key: Vec<u16> = index.to_string().encode_utf16().collect();
            let name = self.get_property(list, &key)?;
            let name = self.decode(name).ok_or(Failure::Execution)?;
            let name = name.text()?;
            units += name.len();
            if units > MAX_UNITS {
                return Err(Failure::Execution);
            }
            names.push(Arc::from(name.as_ref()));
        }
        Ok(PropertyNames::Keys(names))
    }
}
