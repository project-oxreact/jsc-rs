// SPDX-License-Identifier: BSD-3-Clause
//! OrdinarySetWithOwnDescriptor performs two distinct internal methods
//! on a proxy receiver. Neither step calls its set trap again.

use super::descriptor::{Define, Query, Snapshot};
use super::{Completion, Error, Kind, ObjectRef, PropertyKey, R, Trap, Word};
use crate::property::Descriptor;

impl ObjectRef {
    pub(in crate::interpreter::object) fn receiver_write(
        &self,
        key: PropertyKey,
        value: R,
        strict: bool,
    ) -> Result<R, Error> {
        let name = self.key_value(key.clone())?;
        let target = self.prepare(
            Kind::Receiver {
                value: Box::new(value.clone()),
                strict,
            },
            vec![name.clone()],
            true,
        )?;
        let writable = self
            .0
            .realm
            .space
            .get_own_property(target.identity(), &key)
            .map_err(|_| Error::Heap)?
            .map(|p| p.writable() == Some(true));
        self.define_write(name, value, writable, strict)
    }

    pub(super) fn define_write(
        &self,
        name: R,
        value: R,
        writable: Option<bool>,
        strict: bool,
    ) -> Result<R, Error> {
        let realm = &self.0.realm;
        let refused = || {
            if !strict {
                return Ok(Word::FALSE.into());
            }
            realm.refuse("TypeError", "Attempted to assign to readonly property.");
            Err(Error::Property)
        };
        if writable == Some(false) {
            return refused();
        }
        // Updates preserve attributes. A new assignment supplies all
        // three flags, even if the handler claimed an existing key absent.
        let flag = writable.is_none().then_some(true);
        let desc = Snapshot(Descriptor::data(Some(value.clone()), flag, flag, flag));
        let args = vec![name.clone(), desc.object(realm)?];
        let target = self.prepare(
            Kind::Define(Define::Write(strict), Box::new(desc)),
            args,
            true,
        )?;
        let stored = Descriptor::data(Some(realm.store(value)?), flag, flag, flag);
        match realm
            .space
            .define_own_property(target.identity(), &name.key()?, &stored)
        {
            Ok(()) => Ok(Word::TRUE.into()),
            Err(e) if e.is_rejection() => refused(),
            Err(super::ObjError::Array(e)) if e.js_name() == "RangeError" => {
                realm.refuse("RangeError", "Invalid array length");
                Err(Error::Property)
            }
            Err(super::ObjError::ObjectToNumber) => Err(super::unsupported()),
            Err(_) => Err(Error::Heap),
        }
    }
}

impl Trap {
    pub(super) fn finish_receiver(&self, result: R, value: &R, strict: bool) -> Completion {
        let writable = match self.finish_descriptor(result, Query::Writable)? {
            Err(exception) => return Ok(Err(exception)),
            Ok(value) => value.as_scalar().and_then(Word::as_bool),
        };
        Ok(Ok(self.proxy.define_write(
            self.args[0].clone(),
            value.clone(),
            writable,
            strict,
        )?))
    }
}
