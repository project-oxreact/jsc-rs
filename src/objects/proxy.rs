// SPDX-License-Identifier: BSD-3-Clause
//! Internal slots are strong heap edges, never properties or protected roots.
//! Object::visit_values follows them for GC and suspended lexical frames.

use super::{ObjError, ObjectSpace, Value};
use crate::shapes::{DictionaryKind, LayoutToken, ShapeId};

// Dictionary shapes keep their ID when keys change. Immutable shapes can
// advance their watchpoint token when a different object transitions, so
// only guard the token for a dictionary.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    Shape(ShapeId),
    Dictionary(LayoutToken),
}

#[derive(Clone, Copy)]
pub(crate) struct Slots {
    pub target: Value,
    pub handler: Value,
    /// The key traps looked up on the handler and found missing, while it
    /// and its prototype had the shapes `seen`.
    pub absent: u8,
    pub seen: Option<(Layout, Option<Layout>)>,
}

/// Bits of [`Slots::absent`].
pub(crate) const OWN_KEYS: u8 = 1;
pub(crate) const GET_OWN_PROPERTY: u8 = 2;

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

    /// Record that `proxy`'s handler lacks the traps in `bits`. What was
    /// recorded of the handler before it changed no longer counts.
    pub(crate) fn note_absent_traps(&self, proxy: Value, bits: u8) -> Result<(), ObjError> {
        let Some(slots) = self.proxy_slots(proxy)? else {
            return Ok(());
        };
        let seen = Some(self.handler_shapes(slots.handler)?);
        if slots.seen == seen && slots.absent & bits == bits {
            return Ok(());
        }
        self.vm.write(proxy, |cell| {
            if let Some(State::Proxy(slots)) = cell.proxy.as_deref_mut() {
                if slots.seen != seen {
                    slots.absent = 0;
                    slots.seen = seen;
                }
                slots.absent |= bits;
            }
        })?;
        Ok(())
    }

    fn handler_shapes(&self, handler: Value) -> Result<(Layout, Option<Layout>), ObjError> {
        let shapes = self.shapes.borrow();
        let layout = |object| -> Result<Layout, ObjError> {
            let shape = self.vm.read(object, |o| o.shape)?;
            match shapes.dictionary_kind(shape) {
                Ok(DictionaryKind::None) => Ok(Layout::Shape(shape)),
                Ok(_) => shapes
                    .token(shape)
                    .map(Layout::Dictionary)
                    .map_err(|_| ObjError::TypeError("invalid dictionary shape")),
                Err(_) => Err(ObjError::TypeError("invalid handler shape")),
            }
        };
        let prototype = self.get_prototype_of(handler)?.map(layout).transpose()?;
        Ok((layout(handler)?, prototype))
    }

    /// Whether `proxy` has looked for both key traps and found neither on a
    /// plain handler, `prototype` being `Object.prototype`, and neither of
    /// the two has changed since. Only then does the reference remember that
    /// it has none.
    pub(crate) fn known_without_key_traps(
        &self,
        proxy: Value,
        prototype: Value,
    ) -> Result<bool, ObjError> {
        let Some(slots) = self.proxy_slots(proxy)? else {
            return Ok(false);
        };
        Ok(slots.absent == OWN_KEYS | GET_OWN_PROPERTY
            && slots.handler != Value::NULL
            && slots.seen == Some(self.handler_shapes(slots.handler)?)
            && self.get_prototype_of(slots.handler)? == Some(prototype))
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
            cell.proxy = Some(Box::new(State::Proxy(Slots {
                target,
                handler,
                absent: 0,
                seen: None,
            })))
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
