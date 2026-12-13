// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use std::cell::RefCell;

struct Logged {
    id: usize,
    drops: Rc<RefCell<Vec<usize>>>,
}

impl Trace for Logged {
    fn trace(&self, _: &mut Tracer<'_, Self>) {}
    fn cost(&self) -> usize {
        self.id + 1
    }
}

impl Drop for Logged {
    fn drop(&mut self) {
        self.drops.borrow_mut().push(self.id);
    }
}

#[test]
fn logical_death_precedes_fifo_destruction_and_survives_another_trace() {
    let log = Rc::new(RefCell::new(Vec::new()));
    let make = |id| Logged {
        id,
        drops: log.clone(),
    };
    let mut heap = Heap::new();
    let handles: Vec<_> = (0..5).map(|i| heap.alloc(make(i)).unwrap()).collect();
    let root = heap.add_root(handles[1]).unwrap();
    let weak = heap.new_weak(handles[4]).unwrap();
    let first = heap.begin_collection(CollectionScope::Eden);
    assert_eq!(
        (first.live_cells, first.freed_cells, first.freed_bytes),
        (1, 4, 13)
    );
    assert_eq!(heap.weak_get(weak), Ok(None));
    assert_eq!(heap.live_bytes(), 2);
    assert_eq!(heap.sweep_stats().pending_bytes, 13);
    assert_eq!(heap.sweep_step(0).remaining, 4);
    assert_eq!(heap.sweep_stats().slices, 0);
    assert!(log.borrow().is_empty());
    for i in [0, 2, 3, 4] {
        let dead = handles[i];
        assert!(!heap.contains(dead));
        assert!(matches!(heap.get_mut(dead), Err(HeapError::StaleHandle)));
        assert_eq!(heap.add_root(dead), Err(HeapError::StaleHandle));
        assert_eq!(heap.new_weak(dead), Err(HeapError::StaleHandle));
    }
    assert_eq!(
        heap.sweep_step(2),
        SweepReport {
            cells: 2,
            bytes: 4,
            reusable: 2,
            remaining: 2
        }
    );
    assert_eq!(*log.borrow(), [0, 2]);
    let fresh = heap.alloc(make(5)).unwrap();
    assert_eq!(fresh.index(), handles[2].index());
    assert_ne!(fresh, handles[2]);
    heap.remove_root(root).unwrap();
    let second = heap.begin_collection(CollectionScope::Full);
    assert_eq!(
        (second.freed_cells, second.freed_bytes, second.live_bytes),
        (2, 8, 0)
    );
    assert_eq!(heap.sweep_stats().pending_bytes, 17);
    assert!(heap.is_empty());
    heap.verify().unwrap();
    assert_eq!(heap.sweep_step(1).remaining, 3);
    drop(heap);
    assert_eq!(*log.borrow(), [0, 2, 3, 4, 1, 5]);
}

#[test]
fn pending_slots_are_never_traceable_and_explicit_collection_drains() {
    let mut heap = TestHeap::new();
    let owner = node(&mut heap, 0);
    let dead = node(&mut heap, 1);
    heap.add_root(owner).unwrap();
    heap.begin_collection(CollectionScope::Full);
    link(&mut heap, owner, dead);
    let r = heap.begin_collection(CollectionScope::Eden);
    assert_eq!((r.stale_edges, r.live_cells, r.freed_cells), (1, 1, 0));
    assert_eq!(heap.sweep_stats().pending, 1);
    assert_eq!(heap.collect().stale_edges, 1);
    assert_eq!(heap.sweep_stats().pending, 0);
    let next = node(&mut heap, 2);
    assert_eq!(next.index(), dead.index());
    assert!(!heap.contains(dead));
    assert_eq!(heap.collect_eden().freed_cells, 1);
    heap.verify().unwrap();
}

#[test]
fn weak_pruning_and_ephemerons_finish_before_any_step() {
    let mut heap = TestHeap::new();
    let [map, key, middle, last, dead, orphan] = std::array::from_fn(|_| node(&mut heap, 0));
    heap.get_mut(map)
        .unwrap()
        .entries
        .extend([(middle, last), (dead, orphan), (key, middle)]);
    heap.add_root(map).unwrap();
    let keep = heap.add_root(key).unwrap();
    let weak = heap.new_weak(last).unwrap();
    let r = heap.begin_collection(CollectionScope::Full);
    assert_eq!((r.ephemeron_marks, r.freed_cells), (2, 2));
    assert_eq!(
        heap.get(map).unwrap().entries,
        [(middle, last), (key, middle)]
    );
    assert_eq!(heap.weak_get(weak), Ok(Some(last)));
    heap.remove_root(keep).unwrap();
    let r = heap.begin_collection(CollectionScope::Full);
    assert_eq!((r.weaks_cleared, r.freed_cells), (1, 3));
    assert!(heap.get(map).unwrap().entries.is_empty());
    assert_eq!(heap.sweep_stats().pending, 5);
    for left in (0..5).rev() {
        assert_eq!(heap.sweep_step(1).remaining, left);
        heap.verify().unwrap();
    }
}
