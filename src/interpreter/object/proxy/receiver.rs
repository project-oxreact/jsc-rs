// SPDX-License-Identifier: BSD-3-Clause
//! OrdinarySetWithOwnDescriptor performs two distinct internal methods
//! on a proxy receiver. Neither step calls its set trap again.

use super::descriptor::{Define, Query, Snapshot};
use super::{Completion, Error, Kind, ObjectRef, PropertyKey, R, Trap, Word};
use crate::objects::Value;
use crate::property::Descriptor;

impl ObjectRef {
    /// The second half of a [[Set]] which began at `start` and reached a
    /// data property, with this proxy as the receiver.
    pub(in crate::interpreter::object) fn receiver_write(
        &self,
        start: Value,
        key: PropertyKey,
        value: R,
        strict: bool,
    ) -> Result<R, Error> {
        // Only the handler of a C class object can write to the object
        // behind a proxy, after the class has declined. Store it there.
        if let Some(object) = self.embedding_class_target()
            && self
                .0
                .realm
                .space
                .class_hook(start)
                .map_err(|_| Error::Heap)?
                .is_some()
        {
            return object.class_write(&key, value, strict);
        }
        let name = self.key_value(key.clone())?;
        let kind = Kind::Receiver {
            value: Box::new(value.clone()),
            strict,
        };
        let target = self.resolve(self, &kind, std::slice::from_ref(&name))?;
        let space = &self.0.realm.space;
        let mut writable = space
            .get_own_property(target.identity(), &key)
            .map_err(|error| super::forwarded(&self.0.realm, error))?
            .map(|p| p.writable() == Some(true));
        // A C class describes a static function as read-only.
        if space
            .class_function(target.identity(), &key)
            .map_err(|_| Error::Heap)?
            .is_some()
        {
            writable = Some(false);
        }
        self.define_write(name, value, writable, Define::Write(strict))
    }

    /// An ordinary data write to the object itself, past any prototype.
    fn class_write(&self, key: &PropertyKey, value: R, strict: bool) -> Result<R, Error> {
        let realm = &self.0.realm;
        let held = realm
            .space
            .get_own_property(self.identity(), key)
            .map_err(|_| Error::Heap)?;
        let unread = match held {
            Some(crate::property::Property::Accessor { get, .. }) => realm
                .space
                .unread_class_function(self.identity(), key, get)
                .map_err(|_| Error::Heap)?,
            _ => None,
        };
        let writable = match unread {
            // A C class refuses this without telling strict code: a number
            // is how the class handler's trap says so.
            Some(true) => return Ok(Word::from_i32(0).into()),
            // Any other write replaces a function no one has read.
            Some(false) => None,
            None => held.map(|p| p.writable() == Some(true)),
        };
        let stored = match writable {
            Some(false) => None,
            Some(true) => Some(Descriptor::data(
                Some(realm.store(value)?),
                None,
                None,
                None,
            )),
            None => {
                let all = Some(true);
                Some(Descriptor::data(Some(realm.store(value)?), all, all, all))
            }
        };
        if let Some(stored) = stored {
            match realm
                .space
                .write_own_property(self.identity(), key, &stored)
            {
                Ok(()) => return Ok(Word::TRUE.into()),
                Err(e) if e.is_rejection() => {}
                Err(_) => return Err(Error::Heap),
            }
        }
        if !strict {
            return Ok(Word::FALSE.into());
        }
        realm.refuse("TypeError", "Attempted to assign to readonly property.");
        Err(Error::Property)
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
