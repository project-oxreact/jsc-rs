// SPDX-License-Identifier: BSD-3-Clause
//! Tests for the tracing heap: handle safety, forced collections of cycles, weak
//! handles, roots, ephemerons, the allocation budget and the invariants, plus a
//! model check against a naive reachability oracle.

use super::*;
mod sweeping;
use std::cell::Cell as StdCell;
use std::rc::Rc;

#[derive(Debug, Default)]
struct Node {
    tag: usize,
    edges: Vec<Handle>,
    entries: Vec<(Handle, Handle)>,
    cost: usize,
    keep_stale: bool,
    _drops: Option<DropCounter>,
}

/// Counts how many times a payload holding it is dropped.
#[derive(Debug)]
struct DropCounter(Rc<StdCell<usize>>);

impl Drop for DropCounter {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

impl Trace for Node {
    const TRACKED_COST: bool = true;

    fn can_skip_eden(&self) -> bool {
        true
    }

    fn trace(&self, tracer: &mut Tracer<'_, Self>) {
        for &edge in &self.edges {
            tracer.visit(edge);
        }
        for &(key, value) in &self.entries {
            tracer.ephemeron(key, value);
        }
    }

    fn prune(&mut self, live: &Liveness<'_>) {
        if !self.keep_stale {
            self.entries
                .retain(|&(key, value)| live.is_live(key) && live.is_live(value));
        }
    }

    fn cost(&self) -> usize {
        self.cost
    }
}

type TestHeap = Heap<Node>;

fn config(min: usize, growth: usize) -> Config {
    Config {
        min_bytes_per_cycle: min,
        growth_percent: growth,
    }
}

fn node(heap: &mut TestHeap, tag: usize) -> Handle {
    heap.alloc(Node {
        tag,
        cost: 100,
        ..Node::default()
    })
    .unwrap()
}

fn link(heap: &mut TestHeap, from: Handle, to: Handle) {
    heap.get_mut(from).unwrap().edges.push(to);
}

fn full_collect(heap: &mut TestHeap) -> Collection {
    let report = heap.collect();
    heap.verify().unwrap();
    assert_eq!(report.stale_edges, 0);
    report
}

#[test]
fn handles_are_generational_and_checked() {
    let mut heap = TestHeap::new();
    let a = node(&mut heap, 1);
    assert_eq!(heap.get(a).unwrap().tag, 1);
    assert!(heap.contains(a) && a.generation() >= 1);

    let report = full_collect(&mut heap);
    assert_eq!((report.freed_cells, report.live_cells), (1, 0));
    assert_eq!(heap.get(a).unwrap_err(), HeapError::StaleHandle);
    assert_eq!(heap.get_mut(a).unwrap_err(), HeapError::StaleHandle);
    assert!(!heap.contains(a));

    // The slot is reused with a new generation, and the old handle stays stale.
    let b = node(&mut heap, 2);
    assert_eq!(b.index(), a.index());
    assert_eq!(b.generation(), a.generation() + 1);
    assert_ne!(a, b);
    assert!(heap.get(a).is_err());
    assert_eq!(heap.get(b).unwrap().tag, 2);

    // Handles from another heap are refused outright.
    let mut other = TestHeap::new();
    let foreign = node(&mut other, 9);
    assert_eq!(heap.get(foreign).unwrap_err(), HeapError::WrongHeap);
    assert_eq!(heap.add_root(foreign).unwrap_err(), HeapError::WrongHeap);
    assert_eq!(heap.new_weak(foreign).unwrap_err(), HeapError::WrongHeap);
    assert!(!heap.contains(foreign));
}

#[test]
fn a_slot_at_its_last_generation_is_retired() {
    let mut heap = TestHeap::new();
    let a = node(&mut heap, 1);
    heap.cells.entries[a.index() as usize].generation = u32::MAX;
    let last = Handle(Key {
        generation: u32::MAX,
        ..a.0
    });
    assert!(heap.contains(last));
    let report = full_collect(&mut heap);
    assert_eq!(report.freed_cells, 1);
    assert_eq!(heap.retired_slots(), 1);
    // The retired slot is never handed out again, so `last` can never become valid.
    for tag in 0..4 {
        let fresh = node(&mut heap, tag);
        assert_ne!(fresh.index(), last.index());
    }
    assert!(!heap.contains(last));
    full_collect(&mut heap);
    assert_eq!(heap.retired_slots(), 1);
}

#[test]
fn unrooted_cycles_are_collected_and_rooted_ones_survive() {
    let drops = Rc::new(StdCell::new(0));
    let mut heap = TestHeap::new();
    let mut ring = Vec::new();
    for tag in 0..5 {
        let h = heap
            .alloc(Node {
                tag,
                cost: 100,
                _drops: Some(DropCounter(Rc::clone(&drops))),
                ..Node::default()
            })
            .unwrap();
        ring.push(h);
    }
    for i in 0..ring.len() {
        link(&mut heap, ring[i], ring[(i + 1) % ring.len()]);
    }
    link(&mut heap, ring[0], ring[0]); // plus a self edge

    let root = heap.add_root(ring[2]).unwrap();
    for _ in 0..3 {
        let report = full_collect(&mut heap);
        assert_eq!((report.freed_cells, report.live_cells), (0, 5));
    }
    assert_eq!(drops.get(), 0);

    heap.remove_root(root).unwrap();
    let report = full_collect(&mut heap);
    assert_eq!((report.freed_cells, report.live_cells), (5, 0));
    assert_eq!(drops.get(), 5, "each payload is dropped exactly once");
    assert!(ring.iter().all(|&h| !heap.contains(h)));
    full_collect(&mut heap);
    assert_eq!(drops.get(), 5);
}

#[test]
fn collection_is_iterative_not_recursive() {
    let mut heap = TestHeap::new();
    let head = node(&mut heap, 0);
    let mut tail = head;
    for tag in 1..200_000 {
        let next = node(&mut heap, tag);
        link(&mut heap, tail, next);
        tail = next;
    }
    let root = heap.add_root(head).unwrap();
    assert_eq!(full_collect(&mut heap).live_cells, 200_000);
    heap.remove_root(root).unwrap();
    assert_eq!(full_collect(&mut heap).freed_cells, 200_000);
    assert!(heap.is_empty());
}

#[test]
fn roots_are_explicit_counted_and_stale_ids_rejected() {
    let mut heap = TestHeap::new();
    let a = node(&mut heap, 1);
    let first = heap.add_root(a).unwrap();
    let second = heap.add_root(a).unwrap();
    assert_ne!(first, second);
    assert_eq!(heap.root_count(), 2);
    assert_eq!(heap.root_target(first).unwrap(), a);

    heap.remove_root(first).unwrap();
    assert_eq!(
        full_collect(&mut heap).live_cells,
        1,
        "the second root still protects it"
    );
    assert_eq!(heap.remove_root(first).unwrap_err(), HeapError::StaleRoot);
    assert_eq!(heap.root_target(first).unwrap_err(), HeapError::StaleRoot);

    heap.remove_root(second).unwrap();
    assert_eq!(heap.remove_root(second).unwrap_err(), HeapError::StaleRoot);
    assert_eq!(full_collect(&mut heap).freed_cells, 1);

    // A reused root slot has a new generation, so the old id stays dead.
    let b = node(&mut heap, 2);
    let third = heap.add_root(b).unwrap();
    assert!(third.0.index == first.0.index || third.0.index == second.0.index);
    assert_eq!(heap.remove_root(first).unwrap_err(), HeapError::StaleRoot);
    assert_eq!(heap.remove_root(second).unwrap_err(), HeapError::StaleRoot);
    assert_eq!(heap.add_root(a).unwrap_err(), HeapError::StaleHandle);

    let mut other = TestHeap::new();
    assert_eq!(other.remove_root(third).unwrap_err(), HeapError::WrongHeap);
    assert_eq!(other.root_target(third).unwrap_err(), HeapError::WrongHeap);
    heap.remove_root(third).unwrap();
    assert_eq!(heap.root_count(), 0);
}

#[test]
fn weak_handles_clear_and_do_not_keep_cells_alive() {
    let mut heap = TestHeap::new();
    let a = node(&mut heap, 1);
    let b = node(&mut heap, 2);
    link(&mut heap, a, b);
    let weak_a = heap.new_weak(a).unwrap();
    let weak_b = heap.new_weak(b).unwrap();
    let root = heap.add_root(a).unwrap();

    let report = full_collect(&mut heap);
    assert_eq!(report.weaks_cleared, 0);
    assert_eq!(heap.weak_get(weak_a).unwrap(), Some(a));
    assert_eq!(heap.weak_get(weak_b).unwrap(), Some(b));

    heap.remove_root(root).unwrap();
    let report = full_collect(&mut heap);
    assert_eq!((report.weaks_cleared, report.freed_cells), (2, 2));
    assert_eq!(heap.weak_get(weak_a).unwrap(), None);
    assert_eq!(heap.weak_get(weak_b).unwrap(), None);
    assert_eq!(
        heap.weak_count(),
        2,
        "a dead weak handle is still registered until released"
    );

    // The target's slot is reused; the dead weak handle must not see the new cell.
    let c = node(&mut heap, 3);
    assert!(c.index() == a.index() || c.index() == b.index());
    assert_eq!(heap.weak_get(weak_a).unwrap(), None);
    full_collect(&mut heap);
    assert_eq!(heap.weak_get(weak_a).unwrap(), None);

    heap.release_weak(weak_a).unwrap();
    assert_eq!(heap.weak_get(weak_a).unwrap_err(), HeapError::StaleWeak);
    assert_eq!(heap.release_weak(weak_a).unwrap_err(), HeapError::StaleWeak);
    heap.release_weak(weak_b).unwrap();
    assert_eq!(heap.weak_count(), 0);
    assert_eq!(heap.new_weak(a).unwrap_err(), HeapError::StaleHandle);

    let other = TestHeap::new();
    assert_eq!(other.weak_get(weak_a).unwrap_err(), HeapError::WrongHeap);
}

#[test]
fn a_weak_handle_is_cleared_only_after_marking_reaches_its_fixpoint() {
    // `w` is reachable only through an ephemeron whose key is reachable through a long chain,
    // so a weak pass that ran too early would clear it.
    let mut heap = TestHeap::new();
    let map = node(&mut heap, 0);
    let value = node(&mut heap, 1);
    let mut key = node(&mut heap, 2);
    let first = key;
    for tag in 3..50 {
        let next = node(&mut heap, tag);
        link(&mut heap, next, key); // chain runs from `next` down to `first`
        key = next;
    }
    heap.get_mut(map).unwrap().entries.push((first, value));
    let weak = heap.new_weak(value).unwrap();
    let roots = [heap.add_root(map).unwrap(), heap.add_root(key).unwrap()];
    let report = full_collect(&mut heap);
    assert_eq!(report.weaks_cleared, 0);
    assert_eq!(report.ephemeron_marks, 1);
    assert_eq!(heap.weak_get(weak).unwrap(), Some(value));
    heap.remove_root(roots[1]).unwrap();
    assert_eq!(full_collect(&mut heap).weaks_cleared, 1);
}

#[test]
fn ephemeron_chains_resolve_in_any_order() {
    for n in [1_usize, 2, 50, 20_000] {
        let mut heap = TestHeap::new();
        let map = node(&mut heap, 0);
        let keys: Vec<Handle> = (0..=n).map(|tag| node(&mut heap, tag + 1)).collect();
        // Entry i keeps key i+1 alive when key i is. Insert in the order that is worst for a
        // single forward pass.
        for i in (0..n).rev() {
            heap.get_mut(map)
                .unwrap()
                .entries
                .push((keys[i], keys[i + 1]));
        }
        let weak_last = heap.new_weak(keys[n]).unwrap();
        let map_root = heap.add_root(map).unwrap();
        let head_root = heap.add_root(keys[0]).unwrap();

        let report = full_collect(&mut heap);
        assert_eq!(report.live_cells, n + 2);
        assert_eq!(report.ephemeron_marks, n);
        assert_eq!(heap.weak_get(weak_last).unwrap(), Some(keys[n]));
        assert_eq!(heap.get(map).unwrap().entries.len(), n);

        heap.remove_root(head_root).unwrap();
        let report = full_collect(&mut heap);
        assert_eq!((report.live_cells, report.freed_cells), (1, n + 1));
        assert_eq!(heap.weak_get(weak_last).unwrap(), None);
        assert!(
            heap.get(map).unwrap().entries.is_empty(),
            "prune removed every dead entry"
        );
        heap.remove_root(map_root).unwrap();
        full_collect(&mut heap);
        assert!(heap.is_empty());
    }
}

#[test]
fn an_ephemeron_does_not_keep_its_key_alive() {
    let mut heap = TestHeap::new();
    let map = node(&mut heap, 0);
    let key = node(&mut heap, 1);
    let value = node(&mut heap, 2);
    link(&mut heap, value, key); // the value points back at the key
    heap.get_mut(map).unwrap().entries.push((key, value));
    let root = heap.add_root(map).unwrap();
    let report = full_collect(&mut heap);
    assert_eq!((report.live_cells, report.freed_cells), (1, 2));
    assert!(heap.get(map).unwrap().entries.is_empty());
    heap.remove_root(root).unwrap();
    full_collect(&mut heap);
}

#[test]
fn stale_edges_are_ignored_and_reported() {
    let mut heap = TestHeap::new();
    let map = node(&mut heap, 0);
    let key = node(&mut heap, 1);
    let value = node(&mut heap, 2);
    heap.get_mut(map).unwrap().entries.push((key, value));
    heap.get_mut(map).unwrap().keep_stale = true; // a payload that forgets to prune
    let _root = heap.add_root(map).unwrap();
    let first = heap.collect();
    assert_eq!((first.freed_cells, first.stale_edges), (2, 0));
    let second = heap.collect();
    assert_eq!(second.stale_edges, 2);
    assert_eq!(second.live_cells, 1);
    heap.verify().unwrap();
}

#[test]
fn budget_requests_a_collection_only_past_the_allowance() {
    let mut heap = TestHeap::with_config(config(1000, 100));
    assert_eq!(heap.allowance(), 1000);
    for tag in 0..10 {
        node(&mut heap, tag);
    }
    assert_eq!(heap.allocated_since_collect(), 1000);
    assert!(!heap.should_collect());
    assert!(heap.collect_if_needed().is_none());
    node(&mut heap, 10);
    assert!(heap.should_collect());
    let report = heap.collect_if_needed().unwrap();
    assert_eq!(report.freed_cells, 11);
    assert_eq!(
        (heap.allocated_since_collect(), heap.allowance()),
        (0, 1000)
    );
    assert_eq!(heap.collections(), 1);

    // Survivors raise the allowance in proportion to the growth setting.
    let kept: Vec<Handle> = (0..30).map(|tag| node(&mut heap, tag)).collect();
    for &h in &kept {
        heap.add_root(h).unwrap();
    }
    heap.collect();
    assert_eq!((heap.live_bytes(), heap.allowance()), (3000, 3000));
    for tag in 0..30 {
        node(&mut heap, tag);
    }
    assert!(!heap.should_collect());
    node(&mut heap, 99);
    assert!(heap.should_collect());

    let mut half = TestHeap::with_config(config(10, 50));
    let kept = node(&mut half, 0);
    half.add_root(kept).unwrap();
    half.collect();
    assert_eq!(half.allowance(), 50);
    half.verify().unwrap();
}

#[test]
fn byte_accounting_saturates_instead_of_overflowing() {
    let mut heap = TestHeap::with_config(config(0, 1000));
    for _ in 0..2 {
        heap.alloc(Node {
            cost: usize::MAX,
            ..Node::default()
        })
        .unwrap();
    }
    assert_eq!(heap.live_bytes(), usize::MAX);
    heap.verify().unwrap();
    heap.collect();
    assert_eq!((heap.live_bytes(), heap.allowance()), (0, 0));
    heap.verify().unwrap();
}

#[test]
fn verify_detects_corruption() {
    let mut heap = TestHeap::new();
    let a = node(&mut heap, 1);
    let root = heap.add_root(a).unwrap();
    let weak = heap.new_weak(a).unwrap();
    heap.verify().unwrap();

    heap.live_bytes += 1;
    assert!(heap.verify().is_err());
    heap.live_bytes -= 1;

    heap.marks[0] = 1;
    assert!(heap.verify().is_err());
    heap.marks[0] = 0;

    heap.cells.remove(a.index(), a.generation()); // a root and a weak now name a dead cell
    assert!(heap.verify().is_err());
    heap.live_bytes = 0;
    heap.young.clear(); // repair generation membership after manual slot removal
    heap.roots.remove(root.0.index, root.0.generation);
    assert!(
        heap.verify().is_err(),
        "the weak handle still points at the dead cell"
    );
    heap.weaks.remove(weak.0.index, weak.0.generation);
    heap.young_weaks.clear();
    heap.verify().unwrap();
}

/// Scenario outcomes recorded from the native shell
/// (`release/bin/jsc diff.js`, WeakRef + WeakMap + `fullGC()` in later tasks) for the
/// same graphs. See `jsc_scenarios` below for the Rust twin of each scenario.
const JSC_GOLDEN: &str = "cycle_unrooted held: a=cleared b=cleared\n\
cycle_rooted held: a=alive b=alive\n\
ephemeron_key_dead held: k=cleared v=cleared\n\
ephemeron_key_live held: k=alive v=alive\n\
ephemeron_chain held: k1=alive k2=alive k3=alive v3=alive\n\
ephemeron_map_dead held: k=alive v=cleared\n\
ephemeron_self_cycle held: k=cleared\n\
cycle_unrooted released: a=cleared b=cleared\n\
cycle_rooted released: a=cleared b=cleared\n\
ephemeron_key_dead released: k=cleared v=cleared\n\
ephemeron_key_live released: k=cleared v=cleared\n\
ephemeron_chain released: k1=cleared k2=cleared k3=cleared v3=cleared\n\
ephemeron_map_dead released: k=cleared v=cleared\n\
ephemeron_self_cycle released: k=cleared";

struct Scenario {
    name: &'static str,
    roots: Vec<RootId>,
    weaks: Vec<(&'static str, WeakId)>,
}

fn describe(heap: &TestHeap, scenario: &Scenario, stage: &str) -> String {
    let states: Vec<String> = scenario
        .weaks
        .iter()
        .map(|&(name, weak)| {
            let state = if heap.weak_get(weak).unwrap().is_some() {
                "alive"
            } else {
                "cleared"
            };
            format!("{name}={state}")
        })
        .collect();
    format!("{} {stage}: {}", scenario.name, states.join(" "))
}

fn jsc_scenarios(heap: &mut TestHeap) -> Vec<Scenario> {
    let mut scenarios = Vec::new();
    let mut tag = 0;
    let mut fresh = |heap: &mut TestHeap| {
        tag += 1;
        node(heap, tag)
    };
    let mut add = |heap: &mut TestHeap, name, held: &[Handle], weak: &[(&'static str, Handle)]| {
        let roots = held.iter().map(|&h| heap.add_root(h).unwrap()).collect();
        let weaks = weak
            .iter()
            .map(|&(n, h)| (n, heap.new_weak(h).unwrap()))
            .collect();
        scenarios.push(Scenario { name, roots, weaks });
    };
    let entry = |heap: &mut TestHeap, map: Handle, k: Handle, v: Handle| {
        heap.get_mut(map).unwrap().entries.push((k, v));
    };

    // const a = {}, b = {a}; a.b = b;
    let (a, b) = (fresh(heap), fresh(heap));
    link(heap, a, b);
    link(heap, b, a);
    add(heap, "cycle_unrooted", &[], &[("a", a), ("b", b)]);

    let (a, b) = (fresh(heap), fresh(heap));
    link(heap, a, b);
    link(heap, b, a);
    add(heap, "cycle_rooted", &[a], &[("a", a), ("b", b)]);

    // wm.set(k, v) where v = {k}
    let (map, k, v) = (fresh(heap), fresh(heap), fresh(heap));
    link(heap, v, k);
    entry(heap, map, k, v);
    add(heap, "ephemeron_key_dead", &[map], &[("k", k), ("v", v)]);

    let (map, k, v) = (fresh(heap), fresh(heap), fresh(heap));
    link(heap, v, k);
    entry(heap, map, k, v);
    add(heap, "ephemeron_key_live", &[map, k], &[("k", k), ("v", v)]);

    // wm.set(k3, v3); wm.set(k2, k3); wm.set(k1, k2); only k1 held.
    let (map, k1, k2, k3, v3) = (
        fresh(heap),
        fresh(heap),
        fresh(heap),
        fresh(heap),
        fresh(heap),
    );
    entry(heap, map, k3, v3);
    entry(heap, map, k2, k3);
    entry(heap, map, k1, k2);
    add(
        heap,
        "ephemeron_chain",
        &[map, k1],
        &[("k1", k1), ("k2", k2), ("k3", k3), ("v3", v3)],
    );

    // The map itself is unreachable, so its entries keep nothing alive.
    let (map, k, v) = (fresh(heap), fresh(heap), fresh(heap));
    entry(heap, map, k, v);
    add(heap, "ephemeron_map_dead", &[k], &[("k", k), ("v", v)]);

    // wm.set(k, k)
    let (map, k) = (fresh(heap), fresh(heap));
    entry(heap, map, k, k);
    add(heap, "ephemeron_self_cycle", &[map], &[("k", k)]);
    scenarios
}

#[test]
fn matches_native_shell_outcomes() {
    let mut heap = TestHeap::new();
    let mut scenarios = jsc_scenarios(&mut heap);
    let mut lines = Vec::new();

    for _ in 0..2 {
        full_collect(&mut heap);
    }
    lines.extend(scenarios.iter().map(|s| describe(&heap, s, "held")));

    for scenario in &mut scenarios {
        for root in scenario.roots.drain(..) {
            heap.remove_root(root).unwrap();
        }
    }
    for _ in 0..2 {
        full_collect(&mut heap);
    }
    lines.extend(scenarios.iter().map(|s| describe(&heap, s, "released")));
    assert_eq!(lines.join("\n"), JSC_GOLDEN);
    assert!(heap.is_empty());
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Naive oracle: closure over strong edges from the roots, re-run after every ephemeron whose
/// key became reachable, until nothing changes.
fn reference_reachable(
    edges: &[Vec<usize>],
    entries: &[Vec<(usize, usize)>],
    roots: &[usize],
) -> Vec<bool> {
    let mut marked = vec![false; edges.len()];
    let mut stack: Vec<usize> = roots.to_vec();
    loop {
        while let Some(n) = stack.pop() {
            if !marked[n] {
                marked[n] = true;
                stack.extend(&edges[n]);
            }
        }
        for map in 0..edges.len() {
            if marked[map] {
                for &(k, v) in &entries[map] {
                    if marked[k] && !marked[v] {
                        stack.push(v);
                    }
                }
            }
        }
        if stack.is_empty() {
            return marked;
        }
    }
}

#[test]
fn random_graphs_match_the_reference_oracle() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for trial in 0..400 {
        let n = 2 + rng.below(40);
        let mut heap = TestHeap::new();
        let handles: Vec<Handle> = (0..n).map(|tag| node(&mut heap, tag)).collect();
        let mut edges = vec![Vec::new(); n];
        let mut entries = vec![Vec::new(); n];
        for _ in 0..rng.below(2 * n) {
            let (from, to) = (rng.below(n), rng.below(n));
            edges[from].push(to);
            link(&mut heap, handles[from], handles[to]);
        }
        for _ in 0..rng.below(2 * n) {
            let (map, k, v) = (rng.below(n), rng.below(n), rng.below(n));
            entries[map].push((k, v));
            heap.get_mut(handles[map])
                .unwrap()
                .entries
                .push((handles[k], handles[v]));
        }
        let mut roots: Vec<(usize, RootId)> = (0..rng.below(4))
            .map(|_| {
                let i = rng.below(n);
                (i, heap.add_root(handles[i]).unwrap())
            })
            .collect();
        let weaks: Vec<WeakId> = handles.iter().map(|&h| heap.new_weak(h).unwrap()).collect();

        for round in 0..3 {
            let root_nodes: Vec<usize> = roots.iter().map(|&(i, _)| i).collect();
            let expected = reference_reachable(&edges, &entries, &root_nodes);
            let report = full_collect(&mut heap);
            for i in 0..n {
                assert_eq!(
                    heap.contains(handles[i]),
                    expected[i],
                    "trial {trial} round {round} node {i}"
                );
                assert_eq!(heap.weak_get(weaks[i]).unwrap().is_some(), expected[i]);
            }
            assert_eq!(report.live_cells, expected.iter().filter(|&&m| m).count());
            assert_eq!(heap.len(), report.live_cells);
            if let Some((_, root)) = roots.pop() {
                heap.remove_root(root).unwrap();
            }
        }
    }
}

#[test]
fn eden_scans_promoted_owners_and_respects_the_full_collection_budget() {
    let mut heap = TestHeap::with_config(config(250, 0));
    let owner = node(&mut heap, 0);
    let root = heap.add_root(owner).unwrap();
    heap.collect();
    heap.remove_root(root).unwrap();
    let young = node(&mut heap, 1);
    link(&mut heap, owner, young);
    let dead = node(&mut heap, 2);
    link(&mut heap, dead, dead);
    let weak = heap.new_weak(dead).unwrap();
    let report = heap.collect_eden();
    assert_eq!(
        (report.live_bytes, report.freed_bytes, report.weaks_cleared),
        (200, 100, 1)
    );
    assert_eq!(heap.weak_get(weak), Ok(None));
    assert!(heap.contains(young));
    heap.get_mut(owner).unwrap().edges.clear();
    let fresh = node(&mut heap, 3);
    assert_eq!(fresh.0.index, dead.0.index);
    assert_ne!(fresh, dead);
    assert_eq!(heap.collect_eden().freed_cells, 1);
    assert!(!heap.contains(fresh));
    assert!(heap.contains(young));
    assert_eq!(heap.allocated_since_collect(), 300);
    assert_eq!(heap.collect_if_needed().unwrap().freed_cells, 2);
    assert!(heap.is_empty());
    heap.verify().unwrap();
}

#[test]
fn eden_marks_ephemerons_with_promoted_keys_and_prunes_dead_young_keys() {
    let mut heap = TestHeap::new();
    let map = node(&mut heap, 0);
    let key = node(&mut heap, 1);
    let map_root = heap.add_root(map).unwrap();
    let key_root = heap.add_root(key).unwrap();
    heap.collect_eden();
    heap.remove_root(key_root).unwrap();
    let value = node(&mut heap, 2);
    let dead = node(&mut heap, 3);
    let other = node(&mut heap, 4);
    heap.get_mut(map)
        .unwrap()
        .entries
        .extend([(key, value), (dead, other)]);
    let report = heap.collect_eden();
    assert_eq!((report.ephemeron_marks, report.freed_cells), (1, 2));
    assert_eq!(heap.get(map).unwrap().entries, [(key, value)]);
    assert_eq!(heap.collect().freed_cells, 2);
    assert!(heap.get(map).unwrap().entries.is_empty());
    heap.remove_root(map_root).unwrap();
    heap.verify().unwrap();
}

#[test]
fn charge_growth_without_refunding_full_budget_on_shrink() {
    let mut heap = TestHeap::with_config(config(150, 0));
    let a = node(&mut heap, 0);
    heap.add_root(a).unwrap();
    assert_eq!(heap.collect().allocated_bytes, 100);
    heap.get_mut(a).unwrap().cost = 300;
    assert_eq!(heap.live_bytes(), 300);
    assert!(heap.should_collect());
    heap.get_mut(a).unwrap().cost = 50;
    let report = heap.collect_eden();
    assert_eq!(
        (
            report.allocated_bytes,
            report.released_bytes,
            report.live_bytes
        ),
        (200, 250, 50)
    );
    assert_eq!(heap.allocated_since_collect(), 200);
    assert_eq!(heap.collect_if_needed().unwrap().allocated_bytes, 0);
    assert_eq!(heap.allocated_since_collect(), 0);
    heap.verify().unwrap();
}

#[test]
fn interior_cost_and_pruning_are_remeasured_and_saturation_is_reversible() {
    struct Variable(Rc<StdCell<usize>>);
    impl Trace for Variable {
        fn trace(&self, _: &mut Tracer<'_, Self>) {}
        fn prune(&mut self, _: &Liveness<'_>) {
            self.0.set(self.0.get() / 2);
        }
        fn cost(&self) -> usize {
            self.0.get()
        }
    }
    let mut heap = Heap::new();
    let cost = Rc::new(StdCell::new(5));
    let a = heap.alloc(Variable(cost.clone())).unwrap();
    heap.add_root(a).unwrap();
    cost.set(20);
    assert_eq!(heap.live_bytes(), 20);
    assert_eq!(heap.allocated_since_collect(), 20);
    let report = heap.collect();
    assert_eq!((report.live_bytes, report.released_bytes), (10, 10));
    heap.alloc(Variable(Rc::new(StdCell::new(usize::MAX))))
        .unwrap();
    assert_eq!(heap.live_bytes(), usize::MAX);
    let report = heap.collect_eden();
    assert_eq!((report.freed_bytes, report.live_bytes), (usize::MAX, 5));
    heap.verify().unwrap();
}

#[test]
fn only_dirty_owners_retrace_and_full_ignores_remembered_owners() {
    let mut heap = TestHeap::new();
    let old: Vec<_> = (0..32).map(|i| node(&mut heap, i)).collect();
    let roots: Vec<_> = old.iter().map(|&v| heap.add_root(v).unwrap()).collect();
    assert_eq!(heap.collect().promoted_cells, 32);
    assert_eq!(heap.collect_eden().traced_cells, 0);
    let a = node(&mut heap, 32);
    let b = node(&mut heap, 33);
    link(&mut heap, old[0], a);
    link(&mut heap, old[0], b);
    link(&mut heap, b, b);
    heap.remove_root(roots[0]).unwrap();
    let r = heap.collect_eden();
    assert_eq!(
        (
            r.traced_cells,
            r.remembered_scans,
            r.conservative_scans,
            r.promoted_cells
        ),
        (3, 1, 0, 2)
    );
    assert_eq!(heap.collect_eden().traced_cells, 0);
    heap.write_barrier(old[0]).unwrap();
    let other = node(&mut TestHeap::new(), 1);
    assert_eq!(heap.write_barrier(other), Err(HeapError::WrongHeap));
    assert_eq!(heap.collect().freed_cells, 3);
    assert_eq!(heap.write_barrier(old[0]), Err(HeapError::StaleHandle));
    let reused = node(&mut heap, 34);
    assert_eq!(heap.write_barrier(b), Err(HeapError::StaleHandle));
    assert_eq!(heap.collect_eden().remembered_scans, 0);
    assert!(!heap.contains(reused));
    heap.verify().unwrap();
}

#[test]
fn shared_payloads_default_to_conservative_and_explicit_barriers_work() {
    struct Shared(Rc<StdCell<Option<Handle>>>, bool);
    impl Trace for Shared {
        const TRACKED_COST: bool = true;
        fn trace(&self, t: &mut Tracer<'_, Self>) {
            if let Some(edge) = self.0.get() {
                t.visit(edge)
            }
        }
        fn can_skip_eden(&self) -> bool {
            self.1
        }
    }
    for tracked in [false, true] {
        let mut heap = Heap::new();
        let edges = Rc::new(StdCell::new(None));
        let owner = heap.alloc(Shared(edges.clone(), tracked)).unwrap();
        heap.add_root(owner).unwrap();
        heap.collect();
        let child = heap.alloc(Shared(Default::default(), true)).unwrap();
        if tracked {
            heap.write_barrier(owner).unwrap();
        }
        edges.set(Some(child));
        let r = heap.collect_eden();
        assert_eq!(r.traced_cells, 2);
        assert_eq!(r.conservative_scans, usize::from(!tracked));
        assert_eq!(r.remembered_scans, usize::from(tracked));
        heap.verify().unwrap();
    }
}

#[test]
fn generated_mutations_match_full_trace_with_old_roots() {
    // Identical operations on two independent heaps. Model minor-GC
    // retention with temporary roots for every previously promoted cell.
    let mut rng = Rng(0x759e_159b_6e1c_83a1);
    for _ in 0..12 {
        let mut heaps = [TestHeap::new(), TestHeap::new()];
        let mut live: Vec<[Handle; 2]> = vec![];
        for turn in 0..9 {
            let eden = turn % 3 != 2;
            let old = live.len();
            for tag in 0..5 {
                live.push([node(&mut heaps[0], tag), node(&mut heaps[1], tag)]);
            }
            for _ in 0..10 {
                let owner = live[rng.below(live.len())];
                let key = live[rng.below(live.len())];
                let value = live[rng.below(live.len())];
                let action = rng.below(5);
                for (side, heap) in heaps.iter_mut().enumerate() {
                    let n = heap.get_mut(owner[side]).unwrap();
                    match action {
                        0 => n.edges.clear(),
                        1 => n.entries.clear(),
                        2 => n.entries.push((key[side], value[side])),
                        3 => n.cost = 17 + turn,
                        _ => n.edges.push(value[side]),
                    }
                }
            }
            let root = live[rng.below(live.len())];
            let mut outcome = vec![];
            for (side, heap) in heaps.iter_mut().enumerate() {
                let mut roots = vec![heap.add_root(root[side]).unwrap()];
                if eden && side == 1 {
                    roots.extend(live[..old].iter().map(|h| heap.add_root(h[side]).unwrap()));
                }
                let weaks: Vec<_> = live
                    .iter()
                    .map(|h| heap.new_weak(h[side]).unwrap())
                    .collect();
                let r = if eden && side == 0 {
                    heap.collect_eden()
                } else {
                    heap.collect()
                };
                let reachable: Vec<_> = weaks
                    .iter()
                    .map(|&w| heap.weak_get(w).unwrap().is_some())
                    .collect();
                outcome.push((
                    r.live_bytes,
                    r.freed_bytes,
                    r.weaks_cleared,
                    r.allocated_bytes,
                    r.released_bytes,
                    reachable,
                ));
                for root in roots {
                    heap.remove_root(root).unwrap();
                }
                for weak in weaks {
                    heap.release_weak(weak).unwrap();
                }
                heap.verify().unwrap();
            }
            assert_eq!(outcome[0], outcome[1]);
            live.retain(|h| heaps[0].contains(h[0]));
        }
    }
}

#[test]
fn eden_visits_only_young_roots_and_weak_tickets_even_after_reuse() {
    let mut heap = TestHeap::new();
    let old = node(&mut heap, 1);
    let pinned = heap.add_root(old).unwrap();
    let old_weak = heap.new_weak(old).unwrap();
    heap.collect();
    let young = node(&mut heap, 2);
    let dead = node(&mut heap, 3);
    let released = heap.new_weak(dead).unwrap();
    heap.release_weak(released).unwrap();
    let reused = heap.new_weak(old).unwrap();
    assert_eq!(heap.release_weak(released), Err(HeapError::StaleWeak));
    let w = heap.new_weak(dead).unwrap();
    let kept = heap.new_weak(young).unwrap();
    let first = heap.add_root(young).unwrap();
    let second = heap.add_root(young).unwrap();
    heap.remove_root(first).unwrap();
    let third = heap.add_root(young).unwrap();
    assert_eq!(heap.remove_root(first), Err(HeapError::StaleRoot));
    heap.verify().unwrap();
    let r = heap.collect_eden();
    assert_eq!((r.root_seeds, r.weak_checks, r.weaks_cleared), (1, 2, 1));
    assert_eq!(heap.weak_get(w), Ok(None));
    assert_eq!(heap.weak_get(kept), Ok(Some(young)));
    assert_eq!(heap.weak_get(reused), Ok(Some(old)));
    let r = heap.collect_eden();
    assert_eq!((r.root_seeds, r.weak_checks, r.traced_cells), (0, 0, 0));
    for id in [second, third, pinned] {
        heap.remove_root(id).unwrap();
    }
    let full = heap.collect();
    assert_eq!((full.weak_checks, full.weaks_cleared), (3, 3));
    assert_eq!(heap.weak_get(old_weak), Ok(None));
    heap.verify().unwrap();
}

#[test]
fn eden_death_batches_are_exact_or_explicitly_unavailable() {
    let mut heap = TestHeap::new();
    let a = node(&mut heap, 1);
    let (_, deaths) = heap.eden_deaths();
    assert_eq!(deaths.unwrap(), [a]);
    let b = node(&mut heap, 2);
    assert_eq!(a.index(), b.index());
    assert_ne!(a, b);
    heap.add_root(b).unwrap();
    let (_, deaths) = heap.eden_deaths();
    assert!(deaths.unwrap().is_empty());
    for tag in 0..129 {
        node(&mut heap, tag);
    }
    let (r, deaths) = heap.eden_deaths();
    assert_eq!(r.freed_cells, 129);
    assert!(deaths.is_none());
    heap.verify().unwrap();
}

#[test]
fn telemetry_scope_captures_dropped_heaps_nests_and_recovers_on_unwind() {
    // Disabled path captures nothing and leaves no stale sink state.
    {
        let mut heap = TestHeap::new();
        let _ = node(&mut heap, 1);
        full_collect(&mut heap);
    }
    let empty_scope = TelemetryScope::enter();
    assert!(empty_scope.finish().is_none());

    // Active scope merges multiple dropped heaps and preserves pause histogram invariants.
    let outer = TelemetryScope::enter();
    {
        let mut h1 = TestHeap::new();
        let kept = node(&mut h1, 1);
        h1.add_root(kept).unwrap();
        let _ = node(&mut h1, 2);
        h1.collect_eden();
        h1.collect();
    }
    // Nested scope isolates its own capture and restores the outer scope on finish.
    let inner = TelemetryScope::enter();
    {
        let mut h_inner = TestHeap::new();
        let _ = node(&mut h_inner, 9);
        h_inner.collect();
    }
    let inner_stats = inner.finish().expect("inner scope captured heap");
    assert_eq!(inner_stats.total_collections(), 1);
    assert_eq!(inner_stats.full_collections, 1);
    assert_eq!(inner_stats.eden_collections, 0);
    assert_eq!(inner_stats.total_freed_cells, 1);

    // Unwinding inside a nested scope restores the outer scope cleanly.
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _nested = TelemetryScope::enter();
        let mut h_panic = TestHeap::new();
        let _ = node(&mut h_panic, 77);
        h_panic.collect();
        panic!("expected unwind");
    }));
    assert!(unwound.is_err());

    {
        let mut h2 = TestHeap::new();
        let _ = node(&mut h2, 3);
        let _ = node(&mut h2, 4);
        h2.collect_eden();
    }

    let merged = outer.finish().expect("outer scope captured both heaps");
    assert_eq!(merged.eden_collections, 2);
    assert_eq!(merged.full_collections, 1);
    assert_eq!(merged.total_collections(), 3);
    assert_eq!(merged.live_cells, 1);
    assert_eq!(merged.total_freed_cells, 3);
    assert_eq!(merged.pauses.count, 3);
    assert_eq!(merged.eden_pauses.count, 2);
    assert_eq!(merged.full_pauses.count, 1);
    assert_eq!(
        merged.pauses.buckets.iter().sum::<u64>(),
        merged.pauses.count
    );
    assert_eq!(
        merged.eden_pauses.total_ns + merged.full_pauses.total_ns,
        merged.pauses.total_ns
    );
    assert!(merged.pauses.min_ns <= merged.pauses.mean_ns());
    assert!(merged.pauses.mean_ns() <= merged.pauses.max_ns);
}

#[test]
fn pause_histogram_merge_handles_empty_and_disjoint_ranges() {
    let mut empty = PauseHistogram::default();
    let mut a = PauseHistogram::default();
    a.record(50);
    a.record(500);
    empty.merge(&a);
    assert_eq!(empty, a);

    let mut b = PauseHistogram::default();
    b.record(10_000);
    b.record(20);
    a.merge(&b);
    assert_eq!(a.count, 4);
    assert_eq!(a.min_ns, 20);
    assert_eq!(a.max_ns, 10_000);
    assert_eq!(a.total_ns, 10_570);
    assert_eq!(a.buckets.iter().sum::<u64>(), 4);
    assert!(a.percentile_upper_ns(50.0) <= a.percentile_upper_ns(95.0));
    assert!(a.percentile_upper_ns(95.0) <= a.max_ns);
}

#[test]
fn peak_live_bytes_captures_untracked_interior_growth_before_reclamation() {
    struct SharedGrowth(StdCell<usize>);
    impl Trace for SharedGrowth {
        fn trace(&self, _tracer: &mut Tracer<'_, Self>) {}
        fn cost(&self) -> usize {
            self.0.get()
        }
    }

    let mut heap = Heap::<SharedGrowth>::new();
    let h = heap.alloc(SharedGrowth(StdCell::new(64))).unwrap();
    heap.get(h).unwrap().0.set(16_384);
    let report = heap.collect();
    assert_eq!(report.freed_cells, 1);
    assert_eq!(report.freed_bytes, 16_384);
    assert_eq!(report.live_bytes, 0);
    let telemetry = heap.telemetry();
    assert_eq!(telemetry.live_bytes, 0);
    assert_eq!(telemetry.peak_live_bytes, 16_384);
    assert_eq!(telemetry.total_freed_bytes, 16_384);
}

#[test]
fn pause_histogram_is_fixed_size_and_deterministic_across_bucket_edges() {
    assert_eq!(
        size_of::<PauseHistogram>(),
        4 * size_of::<u64>() + PauseHistogram::BUCKETS * size_of::<u64>()
    );
    let mut hist = PauseHistogram::default();
    assert_eq!(hist.mean_ns(), 0);
    assert_eq!(hist.percentile_upper_ns(50.0), 0);

    // Deterministic synthetic samples spanning bucket edges and overflow.
    let edges = [
        0u64,
        1,
        127,
        128,
        255,
        256,
        1_024,
        65_536,
        1u64 << 37,
        u64::MAX,
    ];
    for i in 0..10_000u64 {
        let sample = edges[(i as usize) % edges.len()];
        hist.record(sample);
    }
    assert_eq!(hist.count, 10_000);
    assert_eq!(hist.min_ns, 0);
    assert_eq!(hist.max_ns, u64::MAX);
    assert_eq!(hist.buckets.iter().sum::<u64>(), 10_000);
    // Bucket 0 receives 0, 1, 127 (3 of 10 samples -> 3000).
    assert_eq!(hist.buckets[0], 3_000);
    // Bucket 1 ([128, 256)) receives 128, 255 (2 of 10 -> 2000).
    assert_eq!(hist.buckets[1], 2_000);
    // Overflow bucket receives 2^37 and u64::MAX (2 of 10 -> 2000).
    assert_eq!(hist.buckets[PauseHistogram::BUCKETS - 1], 2_000);
    assert_eq!(hist.percentile_upper_ns(30.0), 128);
    assert_eq!(hist.percentile_upper_ns(50.0), 256);
    assert_eq!(hist.percentile_upper_ns(100.0), u64::MAX);
}

#[test]
fn liveness_records_payload_weak_refs_separately_from_heap_weaks() {
    #[derive(Default)]
    struct WeakRefCell {
        target: Option<Handle>,
    }
    impl Trace for WeakRefCell {
        fn trace(&self, _tracer: &mut Tracer<'_, Self>) {}
        fn prune(&mut self, live: &Liveness<'_>) {
            if self.target.is_some_and(|h| !live.is_live(h)) {
                self.target = None;
                live.record_weak_ref_cleared();
            }
        }
    }

    let mut heap = Heap::<WeakRefCell>::new();
    let live_target = heap.alloc(WeakRefCell::default()).unwrap();
    let live_target_root = heap.add_root(live_target).unwrap();
    let dead_target = heap.alloc(WeakRefCell::default()).unwrap();
    let heap_weak = heap.new_weak(dead_target).unwrap();

    let surviving_ref = heap
        .alloc(WeakRefCell {
            target: Some(live_target),
        })
        .unwrap();
    let cleared_ref_a = heap
        .alloc(WeakRefCell {
            target: Some(dead_target),
        })
        .unwrap();
    let cleared_ref_b = heap
        .alloc(WeakRefCell {
            target: Some(dead_target),
        })
        .unwrap();
    let r1 = heap.add_root(surviving_ref).unwrap();
    let r2 = heap.add_root(cleared_ref_a).unwrap();
    let r3 = heap.add_root(cleared_ref_b).unwrap();

    // First collection clears 1 Heap weak handle and 2 payload weak refs separately.
    let first = heap.collect();
    assert_eq!(first.weaks_cleared, 1);
    assert_eq!(first.weak_refs_cleared, 2);
    assert_eq!(heap.weak_get(heap_weak), Ok(None));
    assert_eq!(heap.get(surviving_ref).unwrap().target, Some(live_target));
    assert_eq!(heap.get(cleared_ref_a).unwrap().target, None);
    assert_eq!(heap.get(cleared_ref_b).unwrap().target, None);

    // Second collection must not duplicate counts or clear the surviving ref.
    let second = heap.collect();
    assert_eq!(second.weaks_cleared, 0);
    assert_eq!(second.weak_refs_cleared, 0);
    assert_eq!(heap.get(surviving_ref).unwrap().target, Some(live_target));

    // Releasing the surviving target's root clears exactly 1 more payload weak ref.
    heap.remove_root(live_target_root).unwrap();
    let third = heap.collect();
    assert_eq!(third.weaks_cleared, 0);
    assert_eq!(third.weak_refs_cleared, 1);
    assert_eq!(heap.get(surviving_ref).unwrap().target, None);

    let telemetry = heap.telemetry();
    assert_eq!(telemetry.total_weaks_cleared, 1);
    assert_eq!(telemetry.total_weak_refs_cleared, 3);

    // Telemetry::merge sums both counters independently.
    let mut merged = Telemetry::default();
    merged.merge(&telemetry);
    merged.merge(&telemetry);
    assert_eq!(merged.total_weaks_cleared, 2);
    assert_eq!(merged.total_weak_refs_cleared, 6);

    for root in [r1, r2, r3] {
        heap.remove_root(root).unwrap();
    }
    heap.release_weak(heap_weak).unwrap();
    assert_eq!(heap.collect().live_cells, 0);
    heap.verify().unwrap();
}
