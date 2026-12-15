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
        let kind = Kind::Receiver {
            value: Box::new(value.clone()),
            strict,
        };
        let target = self.resolve(self, &kind, std::slice::from_ref(&name))?;
        let writable = self
            .0
            .realm
            .space
            .get_own_property(target.identity(), &key)
            .map_err(|error| super::forwarded(&self.0.realm, error))?
            .map(|p| p.writable() == Some(true));
        self.define_write(name, value, writable, Define::Write(strict))
    }

    /// Run the trap on `from`, or on the first proxy target under it that
    /// has one, and return the ordinary object to operate on when none does.
    pub(super) fn resolve(&self, from: &Self, kind: &Kind, args: &[R]) -> Result<Self, Error> {
        let mut current = from.clone();
        for _ in 0..super::MAX_PROXY_CHAIN {
            let target = current.prepare_for(self, kind.clone(), args.to_vec(), true)?;
            if !target.is_proxy() {
                return Ok(target);
            }
            current = target;
        }
        Err(Error::StackOverflow)
    }

    pub(super) fn define_write(
        &self,
        name: R,
        value: R,
        writable: Option<bool>,
        mode: Define,
    ) -> Result<R, Error> {
        let realm = &self.0.realm;
        let refused = || {
            if mode == Define::Write(false) {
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
        let target = self.resolve(self, &Kind::Define(mode, Box::new(desc)), &args)?;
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
            Define::Write(strict),
        )?))
    }
}
