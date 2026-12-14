// SPDX-License-Identifier: BSD-3-Clause
//! Internal slots are strong heap edges, never properties or protected roots.
//! Object::visit_values follows them for GC and suspended lexical frames.

use super::{ObjError, ObjectSpace, Value};

#[derive(Clone, Copy)]
pub(crate) struct Slots {
    pub target: Value,
    pub handler: Value,
}

pub(super) enum State {
    Proxy(Slots),
    Revoker(Value),
}

impl State {
    pub(super) fn trace(&self, visit: &mut impl FnMut(Value)) {
        match self {
            Self::Proxy(slots) => {
                visit(slots.target);
                visit(slots.handler);
            }
            Self::Revoker(proxy) => visit(*proxy),
        }
    }
}

impl ObjectSpace {
    pub(crate) fn install_revoker(&self, function: Value, proxy: Value) -> Result<(), ObjError> {
        self.vm.write(function, |cell| {
            cell.proxy = Some(Box::new(State::Revoker(proxy)))
        })?;
        Ok(())
    }

    pub(crate) fn is_revoker(&self, id: Value) -> bool {
        self.has_proxies.get()
            && self
                .vm
                .read(id, |cell| {
                    matches!(cell.proxy.as_deref(), Some(State::Revoker(_)))
                })
                .unwrap_or(false)
    }

    pub(crate) fn revoke(&self, function: Value) -> Result<(), ObjError> {
        let proxy = self
            .vm
            .write(function, |cell| match cell.proxy.as_deref_mut() {
                Some(State::Revoker(value)) => Ok(std::mem::replace(value, Value::NULL)),
                _ => Err(ObjError::NotCallable),
            })??;
        if proxy != Value::NULL {
            self.vm
                .write(proxy, |cell| match cell.proxy.as_deref_mut() {
                    Some(State::Proxy(slots)) => {
                        slots.handler = Value::NULL;
                        Ok(())
                    }
                    _ => Err(ObjError::NotAnObject),
                })??;
        }
        Ok(())
    }

    /// Whether any proxy was ever allocated in this space.
    pub(crate) fn has_proxies(&self) -> bool {
        self.has_proxies.get()
    }

    pub(crate) fn live_proxy(&self, id: Value) -> Result<Slots, ObjError> {
        let slots = self.proxy_slots(id)?.ok_or(ObjError::NotAnObject)?;
        if slots.handler == Value::NULL {
            return Err(ObjError::TypeError(
                "Proxy has already been revoked. No more operations are allowed to be performed on it",
            ));
        }
        Ok(slots)
    }

    pub(crate) fn new_proxy(&self, target: Value, handler: Value) -> Result<Value, ObjError> {
        // A proxy target is an object too; ObjectSpace::object rejects it
        // because its internal methods need interpreter dispatch.
        if self.proxy_slots(target)?.is_none() {
            self.object(target)?;
        }
        if self.proxy_slots(handler)?.is_none() {
            self.object(handler)?;
        }
        let id = self.alloc(None, None, None)?;
        self.vm.write(id, |cell| {
            cell.proxy = Some(Box::new(State::Proxy(Slots { target, handler })))
        })?;
        self.has_proxies.set(true);
        Ok(id)
    }

    pub(crate) fn proxy_slots(&self, id: Value) -> Result<Option<Slots>, ObjError> {
        if !self.has_proxies.get() || !id.is_cell() {
            return Ok(None);
        }
        Ok(self.vm.read(id, |cell| match cell.proxy.as_deref() {
            Some(State::Proxy(slots)) => Some(*slots),
            _ => None,
        })?)
    }

    // OrdinarySetWithOwnDescriptor uses the original receiver for setters.
    // Only its data branch requests [[GetOwnProperty]] and [[DefineOwnProperty]]
    // on the receiver. Forward these two steps only in the absence of overrides.
    pub(super) fn data_receiver(&self, receiver: Value) -> Result<Value, ObjError> {
        let mut receiver = receiver;
        loop {
            if self.proxy_slots(receiver)?.is_none() {
                return Ok(receiver);
            }
            let slots = self.live_proxy(receiver)?;
            // A proxy handler can supply either trap when it is asked.
            if self.proxy_slots(slots.handler)?.is_some() {
                return Err(ObjError::ProxyReceiver);
            }
            for name in ["getOwnPropertyDescriptor", "defineProperty"] {
                if self.has_property(slots.handler, &name.into())? {
                    return Err(ObjError::ProxyReceiver);
                }
            }
            receiver = slots.target;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_severs_the_capture_and_handler_edges() {
        let space = ObjectSpace::new();
        let vm = space.vm();
        let target = space.new_object(None).unwrap();
        let handler = space.new_object(None).unwrap();
        let proxy = space.new_proxy(target, handler).unwrap();
        let revoke = space.new_object(None).unwrap();
        space.install_revoker(revoke, proxy).unwrap();
        vm.protect(revoke).unwrap();
        vm.collect().unwrap();
        assert!(vm.is_live(handler).unwrap());
        vm.protect(proxy).unwrap();
        space.revoke(revoke).unwrap();
        vm.collect().unwrap();
        assert!(!vm.is_live(handler).unwrap());
        assert!(vm.is_live(target).unwrap());
        vm.unprotect(proxy).unwrap();
        vm.collect().unwrap();
        assert!(!vm.is_live(proxy).unwrap());
        assert!(!vm.is_live(target).unwrap());
        space.revoke(revoke).unwrap();
        vm.unprotect(revoke).unwrap();
    }
}
