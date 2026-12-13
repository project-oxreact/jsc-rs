// SPDX-License-Identifier: BSD-3-Clause
//! Code-side prototype guards use the exact weak handles from IC lookup.
//! A handle contains heap identity and generation but grants no protection.
//! The realm can revoke a block at logical collection time, without owning
//! the tier, inspecting executable memory or calling into compiled code.

use super::capacity::Watchpoint;
use crate::heap::Handle;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

const MAX_BLOCKS: usize = 128;
pub(crate) const MAX_PROTOTYPES: usize = 32;
pub(crate) const MAX_DEPENDENCIES: usize = 128;
type BlockId = Option<usize>;

#[derive(Default)]
pub(crate) struct Registry(RefCell<Vec<Weak<Dependencies>>>);

pub(crate) struct Dependencies {
    target: Watchpoint,
    cells: RefCell<Vec<Handle>>,
}

impl Dependencies {
    pub(crate) fn record(&self, prototypes: &[Handle]) {
        let mut cells = self.cells.borrow_mut();
        for &handle in prototypes {
            if !cells.contains(&handle) {
                if cells.len() == MAX_DEPENDENCIES {
                    self.target.invalidate();
                    return;
                }
                cells.push(handle);
            }
        }
    }
}

impl Registry {
    /// No script execution, no heap allocation and no strong JS roots.
    pub(crate) fn process(&self, mut live: impl FnMut(Handle) -> bool) {
        self.0.borrow_mut().retain(|weak| {
            let Some(code) = weak.upgrade() else {
                return false;
            };
            if !code.target.is_valid() || code.cells.borrow().iter().any(|&h| !live(h)) {
                code.target.invalidate();
                return false;
            }
            true
        });
    }
}

#[derive(Default)]
pub(super) struct CodeRoots(HashMap<BlockId, Rc<Dependencies>>);

impl CodeRoots {
    /// Registration is bounded even if an old realm outlives its tier.
    /// On exhaustion decline caching and let the interpreter handle the site.
    pub(super) fn watch(
        &mut self,
        id: BlockId,
        registry: &Registry,
        target: Watchpoint,
    ) -> Option<&Rc<Dependencies>> {
        if !target.is_valid() {
            return None;
        }
        if self
            .0
            .get(&id)
            .is_some_and(|old| !old.target.same_publication(&target))
        {
            self.forget(id);
        }
        if !self.0.contains_key(&id) {
            if self.0.len() >= MAX_BLOCKS {
                return None;
            }
            let mut codes = registry.0.borrow_mut();
            if codes.len() >= MAX_BLOCKS {
                codes.retain(|weak| weak.strong_count() != 0);
                if codes.len() >= MAX_BLOCKS {
                    return None;
                }
            }
            let code = Rc::new(Dependencies {
                target,
                cells: Default::default(),
            });
            codes.push(Rc::downgrade(&code));
            self.0.insert(id, code);
        }
        self.0.get(&id)
    }

    pub(super) fn forget(&mut self, id: BlockId) {
        self.0.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::heap::{CollectionScope, Heap, Trace, Tracer};

    use crate::baseline::capacity::{Charge, Pool, Publication};
    fn publication() -> Publication<()> {
        Pool::new(Default::default())
            .publish((), Charge::default())
            .unwrap()
    }

    struct CellValue;
    impl Trace for CellValue {
        fn trace(&self, _: &mut Tracer<'_, Self>) {}
    }

    #[test]
    fn logical_death_revokes_before_physical_reuse_and_never_reroots() {
        let registry = Registry::default();
        let mut owners = CodeRoots::default();
        let mut heap = Heap::new();
        let key = heap.alloc(CellValue).unwrap();
        let keep = heap.add_root(key).unwrap();
        let code = publication();
        let pending = code.pin().unwrap();
        let target = pending.watchpoint();
        owners
            .watch(None, &registry, target.clone())
            .unwrap()
            .record(&[key, key]);
        heap.begin_collection(CollectionScope::Eden);
        registry.process(|h| heap.contains(h));
        assert!(target.is_valid());
        heap.remove_root(keep).unwrap();
        heap.begin_collection(CollectionScope::Full);
        registry.process(|h| heap.contains(h));
        assert!(!target.is_valid());
        assert_eq!(heap.sweep_stats().pending, 1);
        let next = heap.alloc(CellValue).unwrap();
        assert_eq!(next.index(), key.index());
        assert_ne!(next, key);
        assert!(pending.enter().is_none());
        let replacement = publication();
        let fresh = replacement.pin().unwrap().watchpoint();
        // Even two distinct pools with identical version numbers are isolated.
        assert_eq!(target.version(), fresh.version());
        owners
            .watch(None, &registry, fresh.clone())
            .unwrap()
            .record(&[next]);
        registry.process(|h| heap.contains(h));
        assert!(!target.is_valid());
        assert!(fresh.is_valid());
    }

    #[test]
    fn registration_is_bounded_and_does_not_own_a_code_session() {
        let registry = Registry::default();
        let mut owners = CodeRoots::default();
        let code = publication();
        let target = code.pin().unwrap().watchpoint();
        for i in 0..MAX_BLOCKS {
            assert!(owners.watch(Some(i), &registry, target.clone()).is_some());
        }
        assert!(owners.watch(None, &registry, target.clone()).is_none());
        drop(owners);
        let mut owners = CodeRoots::default();
        let token = owners.watch(None, &registry, target.clone()).unwrap();
        let mut heap = Heap::new();
        for _ in 0..=MAX_DEPENDENCIES {
            token.record(&[heap.alloc(CellValue).unwrap()]);
        }
        assert!(!target.is_valid());
        assert_eq!(registry.0.borrow().len(), 1);
    }
}
