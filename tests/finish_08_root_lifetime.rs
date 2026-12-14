// SPDX-License-Identifier: BSD-3-Clause
//! Root lease contract, managed live-count telemetry, deterministic GC stress,
//! suspended callback lifetime checks and native JSC comparisons (Agent 08).

use jsc_rs::{
    application::{Context, Primitive},
    compiler,
    handles::{RootLease, Value, Vm, VmError, Weak},
    heap::{CollectionScope, Config, Handle, Trace, Tracer},
    interpreter::RuntimeValue,
    modules::RejectionKind,
    objects::{CollectionKind, ObjectSpace},
    property::Descriptor,
};
use std::process::Command;

#[derive(Default)]
struct Node {
    tag: u64,
    edges: Vec<Handle>,
    ephemerons: Vec<(Handle, Handle)>,
    payload: Vec<u8>,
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
        for &(key, value) in &self.ephemerons {
            tracer.ephemeron(key, value);
        }
    }

    fn prune(&mut self, live: &jsc_rs::heap::Liveness<'_>) {
        self.ephemerons.retain(|&(key, _)| live.is_live(key));
    }

    fn cost(&self) -> usize {
        size_of::<Self>()
            + self.edges.capacity() * size_of::<Handle>()
            + self.ephemerons.capacity() * size_of::<(Handle, Handle)>()
            + self.payload.capacity()
    }
}

fn next_u64(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state
}

fn units(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

fn line(output: &mut String, args: &[RuntimeValue]) {
    let values: Vec<_> = args.iter().map(|v| v.try_display(128).unwrap()).collect();
    output.push_str(&values.join(" "));
    output.push('\n');
}

fn run_script(source: &str) -> String {
    let script = compiler::compile(&units(source)).unwrap();
    let mut output = String::new();
    script
        .execute_value_with_output(400_000, |args| line(&mut output, args))
        .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    output
}

#[test]
fn root_lease_contract_enforces_identity_generations_nesting_and_baseline_return() {
    let vm = Vm::<Node>::new();
    let other = Vm::<Node>::new();

    // Scalars are rejected by acquire_lease; cells receive generation-checked tokens.
    assert_eq!(vm.acquire_lease(Value::UNDEFINED), Err(VmError::NotACell));
    assert_eq!(vm.acquire_lease(Value::int32(7)), Err(VmError::NotACell));

    let a = vm
        .alloc(Node {
            tag: 101,
            payload: vec![1; 64],
            ..Node::default()
        })
        .unwrap();
    let foreign_cell = other.alloc(Node::default()).unwrap();
    assert_eq!(vm.acquire_lease(foreign_cell), Err(VmError::WrongVm));

    // Acquire two independent leases plus nested protect count on the same cell.
    let lease1: RootLease = vm.acquire_lease(a).unwrap();
    let lease2: RootLease = vm.acquire_lease(a).unwrap();
    assert_ne!(lease1, lease2);
    vm.protect(a).unwrap();
    vm.protect(a).unwrap();
    assert_eq!(vm.protect_count(a).unwrap(), 2);
    assert_eq!(vm.lease_value(lease1).unwrap(), a);
    assert_eq!(vm.lease_value(lease2).unwrap(), a);
    assert_eq!(other.lease_value(lease1), Err(VmError::WrongVm));
    assert_eq!(other.release_lease(lease1), Err(VmError::WrongVm));

    let stats = vm.stats().unwrap();
    assert_eq!(stats.leased_cells, 2);
    assert_eq!(stats.protected_cells, 1);
    assert_eq!(stats.protected_refs, 2);
    assert_eq!(stats.heap_roots, 3);
    vm.verify().unwrap();

    // Survives Eden + Full collections while any lease or protect remains.
    assert_eq!(
        vm.collect_scope(CollectionScope::Eden).unwrap().freed_cells,
        0
    );
    assert_eq!(vm.collect().unwrap().freed_cells, 0);
    assert_eq!(vm.read(a, |n| n.tag).unwrap(), 101);

    // Releasing lease1 invalidates lease1 immediately; double release is Stale.
    assert_eq!(vm.release_lease(lease1).unwrap(), a);
    assert_eq!(vm.lease_value(lease1), Err(VmError::Stale));
    assert_eq!(vm.release_lease(lease1), Err(VmError::Stale));
    assert_eq!(vm.stats().unwrap().leased_cells, 1);

    // Acquiring a new lease reuses the freed root slot with a bumped generation,
    // so lease1 stays permanently Stale.
    let b = vm
        .alloc(Node {
            tag: 202,
            ..Node::default()
        })
        .unwrap();
    let lease3 = vm.acquire_lease(b).unwrap();
    assert_ne!(lease3, lease1);
    assert_eq!(vm.lease_value(lease1), Err(VmError::Stale));
    assert_eq!(vm.release_lease(lease1), Err(VmError::Stale));
    assert_eq!(vm.lease_value(lease3).unwrap(), b);

    // Unprotect once (count 2 -> 1), release lease2, cell `a` still survives via protect.
    assert!(!vm.unprotect(a).unwrap());
    assert_eq!(vm.release_lease(lease2).unwrap(), a);
    assert_eq!(vm.collect().unwrap().freed_cells, 0);
    assert!(vm.is_live(a).unwrap());

    // Final unprotect releases `a`; full GC frees `a` while `b` remains live under lease3.
    assert!(vm.unprotect(a).unwrap());
    assert!(!vm.unprotect(a).unwrap());
    let report = vm.collect().unwrap();
    assert_eq!(report.freed_cells, 1);
    assert!(!vm.is_live(a).unwrap());
    assert_eq!(vm.read(a, |n| n.tag), Err(VmError::Stale));
    assert_eq!(vm.acquire_lease(a), Err(VmError::Stale));
    assert!(vm.is_live(b).unwrap());

    // Release final lease and verify exact return to empty baseline.
    assert_eq!(vm.release_lease(lease3).unwrap(), b);
    let final_report = vm.collect().unwrap();
    assert_eq!(final_report.freed_cells, 1);
    assert_eq!(final_report.live_cells, 0);
    assert_eq!(final_report.live_bytes, 0);
    vm.verify().unwrap();

    let telemetry = vm.telemetry().unwrap();
    assert_eq!(telemetry.live_cells, 0);
    assert_eq!(telemetry.live_bytes, 0);
    assert_eq!(telemetry.total_allocated_cells, 2);
    assert_eq!(telemetry.total_freed_cells, 2);
    assert_eq!(telemetry.eden_collections, 1);
    assert_eq!(telemetry.full_collections, 4);
    assert_eq!(telemetry.total_stale_edges, 0);
    assert!(telemetry.peak_live_cells >= 2);
    assert!(telemetry.peak_live_bytes > 0);
}

#[test]
fn deterministic_stress_harness_returns_to_baseline_across_eden_full_ephemerons_and_deferred_sweep()
{
    let vm = Vm::<Node>::with_config(Config {
        min_bytes_per_cycle: 1024,
        growth_percent: 50,
    });

    // Establish a permanent tenured anchor so baseline is non-zero and exact.
    let anchor = vm
        .alloc(Node {
            tag: 0xABCD,
            payload: vec![7; 32],
            ..Node::default()
        })
        .unwrap();
    let anchor_lease = vm.acquire_lease(anchor).unwrap();
    vm.collect().unwrap();
    let baseline = vm.telemetry().unwrap();
    assert_eq!(baseline.live_cells, 1);
    assert_eq!(baseline.old_cells, 1);
    assert_eq!(baseline.young_cells, 0);

    let mut rng = 0x0808_2026_1214_u64;
    let mut stale_handles = Vec::new();
    let mut stale_leases = Vec::new();

    for round in 0..32u64 {
        // 1. Old-to-young write barrier edge from tenured anchor to a fresh young graph.
        let young_child = vm
            .alloc(Node {
                tag: round * 10 + 1,
                payload: vec![1; 48],
                ..Node::default()
            })
            .unwrap();
        let young_leaf = vm
            .alloc(Node {
                tag: round * 10 + 2,
                payload: vec![2; 48],
                ..Node::default()
            })
            .unwrap();
        vm.write(young_child, |n| n.edges.push(young_leaf.handle().unwrap()))
            .unwrap();
        vm.write(anchor, |n| n.edges.push(young_child.handle().unwrap()))
            .unwrap();

        // 2. Multi-hop ephemeron chain: map holds (k0 -> k1), (k1 -> k2), (k2 -> tail).
        let map = vm.alloc(Node::default()).unwrap();
        let map_lease = vm.acquire_lease(map).unwrap();
        let k0 = vm
            .alloc(Node {
                tag: round * 10 + 3,
                ..Node::default()
            })
            .unwrap();
        let k1 = vm
            .alloc(Node {
                tag: round * 10 + 4,
                ..Node::default()
            })
            .unwrap();
        let k2 = vm
            .alloc(Node {
                tag: round * 10 + 5,
                ..Node::default()
            })
            .unwrap();
        let tail = vm
            .alloc(Node {
                tag: round * 10 + 6,
                payload: vec![3; 64],
                ..Node::default()
            })
            .unwrap();
        // Cycle back from tail -> k0; must NOT keep the chain alive once k0 is unrooted.
        vm.write(tail, |n| n.edges.push(k0.handle().unwrap()))
            .unwrap();
        vm.write(map, |n| {
            n.ephemerons
                .push((k1.handle().unwrap(), k2.handle().unwrap()));
            n.ephemerons
                .push((k2.handle().unwrap(), tail.handle().unwrap()));
            n.ephemerons
                .push((k0.handle().unwrap(), k1.handle().unwrap()));
        })
        .unwrap();

        // 3. Pending exception roots a live cell across Eden + Full collections.
        let exc = vm
            .alloc(Node {
                tag: round * 10 + 7,
                payload: vec![9; 32],
                ..Node::default()
            })
            .unwrap();
        let thrown = vm.throw(exc).unwrap();

        // 4. Unreachable young garbage batch (seeded count).
        let garbage_count = 4 + (next_u64(&mut rng) % 8) as usize;
        let mut garbage = Vec::with_capacity(garbage_count);
        for g in 0..garbage_count {
            let cell = vm
                .alloc(Node {
                    tag: round * 100 + g as u64,
                    payload: vec![0; 16 + (g * 8)],
                    ..Node::default()
                })
                .unwrap();
            garbage.push(cell);
        }

        // Root k0 via nested protect while running Eden GC.
        vm.protect(k0).unwrap();
        vm.protect(k0).unwrap();

        let eden = if round % 2 == 0 {
            vm.collect_scope(CollectionScope::Eden).unwrap()
        } else {
            let c = vm.begin_collection(CollectionScope::Eden).unwrap();
            // Pending-sweep garbage is immediately stale even before stepping the sweeper.
            for &dead in &garbage {
                assert!(!vm.is_live(dead).unwrap());
                assert_eq!(vm.read(dead, |n| n.tag), Err(VmError::Stale));
            }
            vm.sweep_step(2).unwrap();
            vm.finish_sweep().unwrap();
            c
        };
        assert_eq!(eden.freed_cells, garbage_count);
        assert_eq!(eden.stale_edges, 0);
        assert!(vm.is_live(young_child).unwrap());
        assert!(vm.is_live(young_leaf).unwrap());
        assert!(vm.is_live(k0).unwrap());
        assert!(vm.is_live(k1).unwrap());
        assert!(vm.is_live(k2).unwrap());
        assert!(vm.is_live(tail).unwrap());
        assert!(vm.is_live(exc).unwrap());
        vm.verify().unwrap();

        // Catch pending exception into a Strong, drop it, release nested protect and anchor edge.
        {
            let caught = vm.catch(thrown).unwrap();
            assert_eq!(caught.get(), Some(exc));
            assert!(!vm.has_exception().unwrap());
            assert_eq!(vm.collect().unwrap().freed_cells, 0);
        }
        assert!(!vm.unprotect(k0).unwrap());
        assert!(vm.unprotect(k0).unwrap());
        vm.write(anchor, |n| {
            n.edges.clear();
            n.edges.shrink_to_fit();
        })
        .unwrap();

        // Full GC reclaims the ephemeron cycle (k0..tail), young_child/leaf and exc,
        // while keeping `map` (leased) and `anchor` (leased).
        let full1 = vm.collect().unwrap();
        assert_eq!(full1.stale_edges, 0);
        for dead in [young_child, young_leaf, k0, k1, k2, tail, exc] {
            assert!(!vm.is_live(dead).unwrap());
            stale_handles.push(dead);
        }
        assert!(vm.is_live(map).unwrap());
        assert!(vm.is_live(anchor).unwrap());
        assert_eq!(vm.read(map, |n| n.ephemerons.len()).unwrap(), 0);

        // Release map lease and verify exact return to baseline.
        assert_eq!(vm.release_lease(map_lease).unwrap(), map);
        stale_leases.push(map_lease);
        let full2 = vm.collect().unwrap();
        assert_eq!(full2.live_cells, baseline.live_cells);
        assert_eq!(full2.live_bytes, baseline.live_bytes);
        assert_eq!(full2.stale_edges, 0);
        vm.verify().unwrap();
    }

    // Every previously collected handle and released lease still fails cleanly.
    for handle in stale_handles {
        assert!(!vm.is_live(handle).unwrap());
        assert_eq!(vm.read(handle, |n| n.tag), Err(VmError::Stale));
    }
    for lease in stale_leases {
        assert_eq!(vm.lease_value(lease), Err(VmError::Stale));
        assert_eq!(vm.release_lease(lease), Err(VmError::Stale));
    }

    let end = vm.telemetry().unwrap();
    assert_eq!(end.live_cells, baseline.live_cells);
    assert_eq!(end.live_bytes, baseline.live_bytes);
    assert_eq!(end.total_stale_edges, 0);
    assert_eq!(end.eden_collections, 32);
    assert!(end.total_ephemeron_marks >= 32 * 3);
    assert_eq!(end.total_allocated_cells - end.total_freed_cells, 1);
    assert_eq!(vm.release_lease(anchor_lease).unwrap(), anchor);
    assert_eq!(vm.collect().unwrap().live_cells, 0);
    vm.verify().unwrap();
}

#[test]
fn object_space_ephemerons_weak_handles_and_leases_reclaim_to_baseline() {
    let space = ObjectSpace::new();
    let vm = space.vm();

    let anchor = space.new_object(None).unwrap();
    let anchor_lease = vm.acquire_lease(anchor).unwrap();
    let map = space
        .new_weak_collection(None, CollectionKind::Map)
        .unwrap();
    let map_lease = vm.acquire_lease(map).unwrap();

    vm.collect().unwrap();
    let baseline = vm.telemetry().unwrap();
    assert_eq!(baseline.live_cells, 2);

    // Install old-to-young property, multi-hop WeakMap chain, and VM Weak handle.
    let key = space.new_object(None).unwrap();
    let mid = space.new_object(None).unwrap();
    let leaf = space.new_object(None).unwrap();
    let unrooted_sibling = space.new_object(None).unwrap();
    let leaf_weak = Weak::new(vm, leaf).unwrap();
    let sibling_weak = Weak::new(vm, unrooted_sibling).unwrap();

    space
        .define_own_property(
            anchor,
            &"young".into(),
            &Descriptor::data(Some(key), Some(true), Some(true), Some(true)),
        )
        .unwrap();
    assert!(
        space
            .weak_collection_set(map, key.handle().unwrap(), mid)
            .unwrap()
    );
    assert!(
        space
            .weak_collection_set(map, mid.handle().unwrap(), leaf)
            .unwrap()
    );

    // Eden GC: key is kept by old-to-young edge on anchor -> unlocks mid -> leaf;
    // unrooted sibling dies and clears its weak handle.
    let eden = vm.collect_scope(CollectionScope::Eden).unwrap();
    assert_eq!(eden.stale_edges, 0);
    assert_eq!(eden.weaks_cleared, 1);
    assert!(vm.is_live(key).unwrap());
    assert!(vm.is_live(mid).unwrap());
    assert!(vm.is_live(leaf).unwrap());
    assert!(!vm.is_live(unrooted_sibling).unwrap());
    assert_eq!(leaf_weak.get().unwrap(), Some(leaf));
    assert_eq!(sibling_weak.get().unwrap(), None);
    assert!(sibling_weak.was(unrooted_sibling));
    assert_eq!(
        space
            .weak_collection_get(map, mid.handle().unwrap())
            .unwrap(),
        Some(leaf)
    );

    // Drop the old-to-young edge and run Full GC: entire ephemeron chain dies back to baseline.
    space.delete(anchor, &"young".into()).unwrap();
    let settled = vm.collect().unwrap();
    assert!(!vm.is_live(key).unwrap());
    assert!(!vm.is_live(mid).unwrap());
    assert!(!vm.is_live(leaf).unwrap());
    assert_eq!(leaf_weak.get().unwrap(), None);
    assert!(leaf_weak.was(leaf));
    assert_eq!(settled.live_cells, baseline.live_cells);
    assert_eq!(settled.stale_edges, 0);
    vm.verify().unwrap();

    // Teardown remaining leases returns live count to 0.
    drop(leaf_weak);
    drop(sibling_weak);
    vm.release_lease(map_lease).unwrap();
    vm.release_lease(anchor_lease).unwrap();
    assert_eq!(vm.collect().unwrap().live_cells, 0);
    vm.verify().unwrap();
}

#[test]
fn application_handles_rejections_and_callbacks_survive_gc_and_reclaim_after_drop() {
    let mut seen = Vec::new();
    let mut app = Context::with_checkpoints(&[("record", 1)], &[], |_, args| {
        seen.push(args[0].to_string());
        Ok(Primitive::Number(seen.len() as f64))
    })
    .unwrap();
    app.set_rejection_tracking(true).unwrap();

    let baseline_bytes = app.collect().unwrap();

    // Hold closures and an unhandled rejection across repeated collections.
    {
        let closure = app
            .evaluate(
                &units(
                    r#"
                    let secret = "kept";
                    let reason = { tag: "unhandled-reason" };
                    Promise.reject(reason);
                    (() => record(secret))
                "#,
                ),
                50_000,
            )
            .unwrap();
        let live_bytes = app.collect().unwrap();
        assert!(live_bytes >= baseline_bytes);
        app.checkpoint(10, 20_000).unwrap();
        let events = app.take_rejection_events();
        assert!(events.iter().any(|e| e.kind == RejectionKind::Unhandled));
        app.collect().unwrap();
        let res = app.call(&closure, &[], 20_000).unwrap();
        assert_eq!(res.value().to_string(), "1");
    }

    // After dropping Rust handles and draining rejections, temporary garbage is reclaimed.
    let after_bytes = app.collect().unwrap();
    assert!(after_bytes <= baseline_bytes + 4096);
    assert_eq!(seen, ["kept"]);
}

const NATIVE_GC_CASES: &[(&str, &str)] = &[
    (
        r#"
        // Ephemeron chain + WeakRef + FinalizationRegistry across eden and full GC.
        const wm = new WeakMap();
        const out = [];
        const fr = new FinalizationRegistry(h => print("finalized", h));
        let root = { id: "root" };
        fullGC();
        function build() {
            const k1 = { id: 1 }, k2 = { id: 2 }, payload = { value: 42 };
            payload.back = k1;
            wm.set(root, k1);
            wm.set(k1, k2);
            wm.set(k2, payload);
            fr.register(payload, "payload-done");
            return new WeakRef(payload);
        }
        const wr = build();
        releaseWeakRefs();
        edenGC();
        fullGC();
        print("alive", wm.get(wm.get(wm.get(root))).value, wr.deref() === wm.get(wm.get(wm.get(root))));
        root = null;
        releaseWeakRefs();
        edenGC();
        fullGC();
        print("cleared", wr.deref() === undefined);
        "#,
        "alive 42 true\ncleared true\nfinalized payload-done\n",
    ),
    (
        r#"
        // Old-to-young closure + generator + caught exception across eden and full GC.
        const holder = {};
        function makeCounter(start) {
            let n = start;
            return () => ++n;
        }
        function* gen(fn) {
            try {
                yield fn();
                throw new Error("saved-exc");
            } catch (e) {
                edenGC();
                fullGC();
                return e.message + ":" + fn();
            }
        }
        fullGC();
        holder.fn = makeCounter(10);
        const it = gen(holder.fn);
        edenGC();
        print("step1", it.next().value);
        edenGC();
        fullGC();
        print("step2", it.next().value);
        "#,
        "step1 11\nstep2 saved-exc:12\n",
    ),
];

#[test]
fn vm_gc_ephemerons_finalization_and_exceptions() {
    for &(source, expected) in NATIVE_GC_CASES {
        assert_eq!(run_script(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_vm_gc_ephemerons_finalization_and_exceptions() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for &(source, expected) in NATIVE_GC_CASES {
        let out = Command::new(&native).args(["-e", source]).output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes(), "{source}");
        assert_eq!(out.stdout, run_script(source).as_bytes(), "{source}");
    }
}
