// SPDX-License-Identifier: BSD-3-Clause
//! Numeric VM handoffs from a native table site. The VM always opens
//! the other activation. A cache entry contains no object, address,
//! backing allocation or borrow from either instance.
use super::{HostFunction, Linked, ValueType};

#[derive(Clone, Copy)]
pub(crate) struct Recipe {
    pub(super) slot: u32,
    params: [ValueType; 4],
    results: [ValueType; 2],
    arity: u8,
    count: u8,
}

impl Recipe {
    fn checked(host: &HostFunction, index: usize, foreign: bool) -> Option<Self> {
        let mut slot = host.vm_slot()?;
        // Imported JS callbacks use the embedding slot. Wasm wrappers
        // are dispatched via the importing instance's function space.
        if foreign || host.origin.is_some() {
            slot = index.try_into().ok()?;
        }
        if host
            .params
            .iter()
            .chain(&host.results)
            .any(|v| matches!(v, ValueType::Ref(_)))
        {
            return None;
        }
        let mut params = [ValueType::I32; 4];
        let mut results = [ValueType::I32; 2];
        params
            .get_mut(..host.params.len())?
            .copy_from_slice(&host.params);
        results
            .get_mut(..host.results.len())?
            .copy_from_slice(&host.results);
        Some(Self {
            slot,
            params,
            results,
            arity: host.params.len() as u8,
            count: host.results.len() as u8,
        })
    }
    pub(super) fn params(&self) -> &[ValueType] {
        &self.params[..self.arity as usize]
    }
    pub(super) fn results(&self) -> &[ValueType] {
        &self.results[..self.count as usize]
    }
}

// Imports are immutable for the lifetime of this instance. Foreign
// ordinals are append-only until release_functions changes their epoch.
#[derive(Clone, Copy)]
pub(crate) struct Space<'a>(
    pub(super) &'a Linked,
    pub(crate) &'a [std::rc::Rc<std::cell::Cell<u64>>],
);
impl Space<'_> {
    pub(crate) fn imported(self) -> usize {
        self.0.slots.len()
    }
    pub(crate) fn epoch(self, index: usize) -> Option<u64> {
        if index < self.imported() {
            return Some(0);
        }
        let epoch = self.0.foreign.try_borrow().ok()?.epoch;
        (epoch != u64::MAX).then_some(epoch)
    }
    pub(crate) fn resolve(self, index: usize, defined: usize, ty: u32) -> Option<Recipe> {
        if index < self.imported() {
            if *self.0.type_ids.get(index)? != ty {
                return None;
            }
            return Recipe::checked(self.0.hosts.get(*self.0.slots.get(index)?)?, index, false);
        }
        let offset = index.checked_sub(self.imported() + defined)?;
        let foreign = self.0.foreign.try_borrow().ok()?;
        let (host, actual) = foreign.entries.get(offset)?;
        if *actual != ty {
            return None;
        }
        Recipe::checked(host, index, true)
    }
}
