// SPDX-License-Identifier: BSD-3-Clause
//! The internal time value of `Date` objects. A Date is an ordinary traced
//! object cell with one extra f64 slot, as `DateInstance::m_internalNumber`
//! is one slot of a JSObject. The slot lives beside the cell in a side table
//! keyed by the cell's handle, like the engine's error and string marks, and
//! is dropped when a collection finds the cell dead.

use crate::handles::Value;
use std::{cell::RefCell, collections::HashMap};

#[derive(Default)]
pub(super) struct DateSlots(RefCell<HashMap<Value, f64>>);

impl DateSlots {
    pub(super) fn get(&self, id: Value) -> Option<f64> {
        self.0.borrow().get(&id).copied()
    }

    pub(super) fn set(&self, id: Value, time: f64) {
        self.0.borrow_mut().insert(id, time);
    }

    pub(super) fn retain(&self, mut live: impl FnMut(Value) -> bool) {
        self.0.borrow_mut().retain(|id, _| live(*id));
    }
}

#[cfg(test)]
impl DateSlots {
    pub(super) fn len(&self) -> usize {
        self.0.borrow().len()
    }
}
