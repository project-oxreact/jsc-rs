// SPDX-License-Identifier: BSD-3-Clause
//! Internal slots are strong heap edges, never properties or protected roots.
//! Object::visit_values follows them for GC and suspended lexical frames.

use super::{ObjError, ObjectSpace, Value};

#[derive(Clone, Copy)]
pub(crate) struct Slots {
    pub target: Value,
    pub handler: Value,
}

impl ObjectSpace {
    pub(crate) fn new_proxy(&self, target: Value, handler: Value) -> Result<Value, ObjError> {
        self.object(target)?;
        self.object(handler)?;
        let id = self.alloc(None, None, None)?;
        self.vm.write(id, |cell| {
            cell.proxy = Some(Box::new(Slots { target, handler }))
        })?;
        self.has_proxies.set(true);
        Ok(id)
    }

    pub(crate) fn proxy_slots(&self, id: Value) -> Result<Option<Slots>, ObjError> {
        if !self.has_proxies.get() || !id.is_cell() {
            return Ok(None);
        }
        Ok(self.vm.read(id, |cell| cell.proxy.as_deref().copied())?)
    }

    // OrdinarySetWithOwnDescriptor uses the original receiver for setters.
    // Only its data branch requests [[GetOwnProperty]] and [[DefineOwnProperty]]
    // on the receiver. Forward these two steps only in the absence of overrides.
    pub(super) fn data_receiver(&self, receiver: Value) -> Result<Value, ObjError> {
        let Some(slots) = self.proxy_slots(receiver)? else {
            return Ok(receiver);
        };
        for name in ["getOwnPropertyDescriptor", "defineProperty"] {
            if self.has_property(slots.handler, &name.into())? {
                return Err(ObjError::UnsupportedProxy);
            }
        }
        Ok(slots.target)
    }
}
