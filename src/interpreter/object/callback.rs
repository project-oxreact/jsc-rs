// SPDX-License-Identifier: BSD-3-Clause
//! A function value identifies a code block and a stable lexical parent
//! in the current execution's activation table.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::interpreter) struct Callback {
    pub index: usize,
    pub parent: usize,
}

impl Realm {
    pub(in crate::interpreter) fn callback(
        self: &Rc<Self>,
        index: usize,
        parent: usize,
    ) -> Result<R, Error> {
        let value = self.create(None)?;
        let id = value.object()?.identity();
        self.callbacks
            .borrow_mut()
            .insert(id, Callback { index, parent });
        Ok(value)
    }
}

impl ObjectRef {
    pub(crate) fn is_callback(&self) -> bool {
        self.0.realm.callbacks.borrow().contains_key(&self.0.id)
    }

    pub(in crate::interpreter) fn callback_info(&self) -> Option<Callback> {
        self.0.realm.callbacks.borrow().get(&self.0.id).copied()
    }
}
