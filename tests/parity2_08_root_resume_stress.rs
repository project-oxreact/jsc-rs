// SPDX-License-Identifier: BSD-3-Clause
//! Root-and-resume contract, live view aliasing, old-to-young write barriers,
//! nested throws, suspended jobs, pause histograms and bounded memory plateaus
//! (Agent 08).

use jsc_rs::{
    application::{Context, Primitive},
    buffers::{ArrayBuffer, DataView, ElementType, TypedArray, Value as BufferValue},
    compiler,
    handles::{ResumeLease, RootLease, Value, Vm, VmError, Weak},
    heap::{CollectionScope, Config, Handle, Trace, Tracer},
    interpreter::RuntimeValue,
    modules::{self, Evaluation, HostValue, RejectionKind},
};
use std::collections::HashMap;
use std::process::Command;

#[derive(Default)]
struct ViewCell {
    tag: u64,
    buffer: Option<ArrayBuffer>,
    view: Option<TypedArray>,
    data_view: Option<DataView>,
    edges: Vec<Handle>,
    ephemerons: Vec<(Handle, Handle)>,
    extra: Vec<u8>,
}

impl Trace for ViewCell {
    const TRACKED_COST: bool = true;

    fn can_skip_eden(&self) -> bool {
        true
    }

    fn trace(&self, tracer: &mut Tracer<'_, Self>) {
        for &edge in &self.edges {
            tracer.visit(edge);
        }
        for &(k, v) in &self.ephemerons {
            tracer.ephemeron(k, v);
        }
    }

    fn prune(&mut self, live: &jsc_rs::heap::Liveness<'_>) {
        self.ephemerons.retain(|&(k, _)| live.is_live(k));
    }

    fn cost(&self) -> usize {
        size_of::<Self>()
            + self.edges.capacity() * size_of::<Handle>()
            + self.ephemerons.capacity() * size_of::<(Handle, Handle)>()
            + self.extra.capacity()
            + self.buffer.as_ref().map_or(0, ArrayBuffer::byte_length)
    }
}

fn units(source: &str) -> Vec<u16> {
    source.encode_utf16().collect()
}

fn format_line(output: &mut String, args: &[RuntimeValue]) {
    let values: Vec<_> = args.iter().map(|v| v.try_display(128).unwrap()).collect();
    output.push_str(&values.join(" "));
    output.push('\n');
}

fn run_script(source: &str) -> String {
    let script = compiler::compile(&units(source)).unwrap();
    let mut output = String::new();
    script
        .execute_value_with_output(800_000, |args| format_line(&mut output, args))
        .unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    output
}

#[test]
fn resume_lease_contract_enforces_lifo_atomicity_nested_throws_and_zero_leaks() {
    let vm = Vm::<ViewCell>::new();
    let other = Vm::<ViewCell>::new();

    // 1. Atomic batch acquire_leases / release_leases rollback on stale or foreign cell.
    let live_cell = vm
        .alloc(ViewCell {
            tag: 1,
            ..ViewCell::default()
        })
        .unwrap();
    let keep_live = vm.acquire_lease(live_cell).unwrap();
    let dead_cell = vm.alloc(ViewCell::default()).unwrap();
    vm.collect().unwrap();
    assert!(!vm.is_live(dead_cell).unwrap());

    let foreign_cell = other.alloc(ViewCell::default()).unwrap();
    assert_eq!(
        vm.acquire_leases(&[live_cell, Value::int32(9), dead_cell]),
        Err(VmError::Stale)
    );
    assert_eq!(
        vm.acquire_leases(&[live_cell, foreign_cell]),
        Err(VmError::WrongVm)
    );
    assert_eq!(vm.stats().unwrap().leased_cells, 1);

    let batch = vm
        .acquire_leases(&[live_cell, Value::TRUE, Value::number(3.5), live_cell])
        .unwrap();
    assert_eq!(batch.len(), 4);
    assert!(batch[0].is_some() && batch[1].is_none() && batch[2].is_none() && batch[3].is_some());
    assert_eq!(vm.stats().unwrap().leased_cells, 3);
    // Duplicate lease in release_leases fails atomically without half-releasing.
    assert_eq!(
        vm.release_leases(&[batch[0], batch[0]]),
        Err(VmError::Stale)
    );
    assert_eq!(vm.stats().unwrap().leased_cells, 3);
    assert_eq!(vm.release_leases(&batch).unwrap(), 2);
    assert_eq!(vm.stats().unwrap().leased_cells, 1);

    // 2. Nested LIFO ResumeLease frames across Eden + Full collections and nested throws.
    let outer_arg = vm
        .alloc(ViewCell {
            tag: 10,
            ..ViewCell::default()
        })
        .unwrap();
    let mut outer: ResumeLease = vm
        .begin_resume(0x100, &[outer_arg, Value::int32(42), live_cell])
        .unwrap();
    assert_eq!(outer.site(), 0x100);
    assert_eq!(outer.len(), 3);
    assert_eq!(outer.cell_count(), 2);
    assert!(!outer.had_exception());
    assert!(!outer.is_consumed());

    // Foreign VM rejects inspection, completion, and abort without mutating either VM.
    assert_eq!(other.inspect_resume(&outer), Err(VmError::WrongVm));
    assert_eq!(
        other.complete_resume(&mut outer, Ok(Value::UNDEFINED)),
        Err(VmError::WrongVm)
    );
    assert_eq!(other.abort_resume(&mut outer), Err(VmError::WrongVm));
    assert!(!outer.is_consumed());

    // Inner nested frame inside Vm::call.
    let (inner_ret_lease, inner_ret_val) = vm
        .call(|vm| {
            let inner_arg = vm
                .alloc(ViewCell {
                    tag: 20,
                    ..ViewCell::default()
                })
                .unwrap();
            let mut inner = vm.begin_resume(0x200, &[inner_arg, Value::FALSE]).unwrap();
            assert_eq!(inner.entry_depth(), 1);
            assert_eq!(vm.stats().unwrap().active_resumes, 2);

            // Out-of-order completion of outer fails and leaves outer intact.
            assert_eq!(
                vm.complete_resume(&mut outer, Ok(Value::UNDEFINED)),
                Err(VmError::OutOfOrder)
            );
            assert!(!outer.is_consumed());
            assert_eq!(vm.stats().unwrap().active_resumes, 2);

            // Collect Eden + Full while both frames are suspended.
            vm.collect_scope(CollectionScope::Eden).unwrap();
            vm.collect().unwrap();
            assert_eq!(
                vm.inspect_resume(&inner).unwrap(),
                vec![inner_arg, Value::FALSE]
            );
            assert_eq!(
                vm.inspect_resume(&outer).unwrap(),
                vec![outer_arg, Value::int32(42), live_cell]
            );

            // Nested frame #3 throws; unwind releases frame #3's inputs while keeping exception rooted.
            let exc_cell = vm
                .alloc(ViewCell {
                    tag: 999,
                    ..ViewCell::default()
                })
                .unwrap();
            let deep_input = vm
                .alloc(ViewCell {
                    tag: 30,
                    ..ViewCell::default()
                })
                .unwrap();
            let mut deep = vm.begin_resume(0x300, &[deep_input]).unwrap();
            let thrown = vm.throw(exc_cell).unwrap();
            assert_eq!(vm.complete_resume(&mut deep, Err(thrown)), Ok(None));
            assert!(deep.is_consumed());
            assert_eq!(vm.inspect_resume(&deep), Err(VmError::Stale));

            // Full GC reclaims deep_input while keeping pending exc_cell alive!
            vm.collect().unwrap();
            assert!(!vm.is_live(deep_input).unwrap());
            assert!(vm.is_live(exc_cell).unwrap());
            assert_eq!(vm.exception().unwrap(), Some(exc_cell));
            vm.clear_exception().unwrap();
            vm.collect().unwrap();
            assert!(!vm.is_live(exc_cell).unwrap());

            // Complete inner by returning inner_arg itself (atomic return-value rooting).
            let ret_lease = vm
                .complete_resume(&mut inner, Ok(inner_arg))
                .unwrap()
                .expect("cell return must yield a RootLease");
            assert!(inner.is_consumed());
            assert_eq!(
                vm.complete_resume(&mut inner, Ok(Value::UNDEFINED)),
                Err(VmError::Stale)
            );
            // inner_arg stays live across GC via ret_lease even though inner released its slot.
            vm.collect().unwrap();
            assert!(vm.is_live(inner_arg).unwrap());
            assert_eq!(vm.lease_value(ret_lease).unwrap(), inner_arg);
            Ok((ret_lease, inner_arg))
        })
        .unwrap();

    // Now outer is top of active_resumes and completes cleanly.
    assert_eq!(vm.stats().unwrap().active_resumes, 1);
    assert_eq!(
        vm.complete_resume(&mut outer, Ok(Value::int32(7))).unwrap(),
        None
    );
    assert!(outer.is_consumed());
    assert_eq!(vm.stats().unwrap().active_resumes, 0);

    // Abort out-of-order (simulating cancellation / fatal budget abort).
    let cancel_a = vm
        .alloc(ViewCell {
            tag: 41,
            ..ViewCell::default()
        })
        .unwrap();
    let cancel_b = vm
        .alloc(ViewCell {
            tag: 42,
            ..ViewCell::default()
        })
        .unwrap();
    let mut ra = vm.begin_resume(0x400, &[cancel_a]).unwrap();
    let mut rb = vm.begin_resume(0x401, &[cancel_b]).unwrap();
    assert_eq!(vm.abort_resume(&mut ra).unwrap(), 1);
    assert_eq!(vm.abort_resume(&mut ra), Err(VmError::Stale));
    assert_eq!(vm.abort_resume(&mut rb).unwrap(), 1);
    assert_eq!(vm.stats().unwrap().active_resumes, 0);

    // Release remaining leases and verify exact return to 0 live cells & 0 roots.
    assert_eq!(vm.release_lease(inner_ret_lease).unwrap(), inner_ret_val);
    assert_eq!(vm.release_lease(keep_live).unwrap(), live_cell);
    let final_gc = vm.collect().unwrap();
    assert_eq!(final_gc.live_cells, 0);
    assert_eq!(final_gc.live_bytes, 0);
    assert_eq!(final_gc.stale_edges, 0);
    assert_eq!(vm.stats().unwrap().leased_cells, 0);
    assert_eq!(vm.stats().unwrap().heap_roots, 0);
    vm.verify().unwrap();
}

#[test]
fn live_views_old_to_young_barriers_and_leases_survive_eden_full_and_nested_throws() {
    let vm = Vm::<ViewCell>::with_config(Config {
        min_bytes_per_cycle: 512,
        growth_percent: 50,
    });

    // Tenured container holding old-to-young edges to live view cells.
    let container = vm
        .alloc(ViewCell {
            tag: 0xAA,
            ..ViewCell::default()
        })
        .unwrap();
    let container_lease = vm.acquire_lease(container).unwrap();
    vm.collect().unwrap();
    let baseline = vm.telemetry().unwrap();
    assert_eq!(baseline.old_cells, 1);
    assert_eq!(baseline.young_cells, 0);

    for round in 0..24u64 {
        // One resizable backing ArrayBuffer + two overlapping views + one DataView.
        let backing = ArrayBuffer::new_resizable(16, 64).unwrap();
        let u8_view = TypedArray::new(&backing, ElementType::Uint8, 2, Some(8)).unwrap();
        let u16_view = TypedArray::new(&backing, ElementType::Uint16, 2, Some(4)).unwrap();
        let dv = DataView::new(&backing, 2, Some(8)).unwrap();

        let buf_cell = vm
            .alloc(ViewCell {
                tag: round * 10 + 1,
                buffer: Some(backing.clone()),
                ..ViewCell::default()
            })
            .unwrap();
        let v1_cell = vm
            .alloc(ViewCell {
                tag: round * 10 + 2,
                view: Some(u8_view.clone()),
                edges: vec![buf_cell.handle().unwrap()],
                ..ViewCell::default()
            })
            .unwrap();
        let v2_cell = vm
            .alloc(ViewCell {
                tag: round * 10 + 3,
                view: Some(u16_view.clone()),
                data_view: Some(dv.clone()),
                edges: vec![buf_cell.handle().unwrap()],
                ..ViewCell::default()
            })
            .unwrap();
        let ephemeral_garbage = vm
            .alloc(ViewCell {
                tag: 0xDEAD,
                extra: vec![5; 128],
                ..ViewCell::default()
            })
            .unwrap();
        let weak_garbage = Weak::new(&vm, ephemeral_garbage).unwrap();

        // Explicit old-to-young write barrier + edge publication from tenured container to v1_cell.
        vm.write_barrier(container).unwrap();
        vm.write(container, |c| c.edges.push(v1_cell.handle().unwrap()))
            .unwrap();

        // Suspend a resume frame holding v2_cell across Eden GC and nested throw.
        let mut frame = vm
            .begin_resume(round, &[v2_cell, Value::int32(round as i32)])
            .unwrap();

        // Write through v1, observe through v2 and DataView before GC.
        vm.read(v1_cell, |c| {
            let view = c.view.as_ref().unwrap();
            view.set_number(0, 0x34 as f64).unwrap();
            view.set_number(1, 0x12 as f64).unwrap();
        })
        .unwrap();

        // Eden GC (alternating eager and deferred sweep).
        let eden = if round % 2 == 0 {
            vm.collect_scope(CollectionScope::Eden).unwrap()
        } else {
            let c = vm.begin_collection(CollectionScope::Eden).unwrap();
            vm.sweep_step(1).unwrap();
            vm.finish_sweep().unwrap();
            c
        };
        assert_eq!(eden.freed_cells, 1);
        assert_eq!(eden.stale_edges, 0);
        assert_eq!(weak_garbage.get().unwrap(), None);
        assert!(vm.is_live(v1_cell).unwrap());
        assert!(vm.is_live(v2_cell).unwrap());
        assert!(vm.is_live(buf_cell).unwrap());

        // Verify alias identity and written bytes survived Eden GC.
        vm.read(v2_cell, |c| {
            let u16v = c.view.as_ref().unwrap();
            let dview = c.data_view.as_ref().unwrap();
            assert_eq!(u16v.byte_offset(), 2);
            assert_eq!(u16v.length(), 4);
            assert_eq!(
                dview.get(ElementType::Uint16, 0, true).unwrap(),
                BufferValue::Number(0x1234 as f64)
            );
            // Write from v2, observe from v1.
            u16v.set_number(1, 0x5678 as f64).unwrap();
        })
        .unwrap();
        vm.read(v1_cell, |c| {
            assert_eq!(c.tag, round * 10 + 2);
            let u8v = c.view.as_ref().unwrap();
            assert_eq!(u8v.get(2), Some(BufferValue::Number(0x78 as f64)));
            assert_eq!(u8v.get(3), Some(BufferValue::Number(0x56 as f64)));
        })
        .unwrap();

        // Resize shrink -> out of bounds, then grow -> valid again, through nested throw + Full GC.
        backing.resize(4).unwrap();
        assert!(u8_view.is_out_of_bounds());
        assert_eq!(u8_view.length(), 0);
        let thrown = vm.throw(v1_cell).unwrap();
        vm.collect().unwrap();
        assert!(vm.is_live(v1_cell).unwrap());
        assert!(vm.is_live(v2_cell).unwrap());

        backing.resize(24).unwrap();
        assert!(!u8_view.is_out_of_bounds());
        assert_eq!(u8_view.length(), 8);
        assert_eq!(u8_view.get(0), Some(BufferValue::Number(0x34 as f64)));

        // Unwind frame with pending exception, verify exception stays rooted, detach buffer, and reclaim to baseline.
        assert_eq!(vm.complete_resume(&mut frame, Err(thrown)), Ok(None));
        assert_eq!(vm.exception().unwrap(), Some(v1_cell));
        vm.clear_exception().unwrap();

        backing.detach();
        assert!(u8_view.is_detached());
        assert!(u16_view.is_detached());
        assert_eq!(u8_view.length(), 0);

        vm.write(container, |c| {
            c.edges.clear();
            c.edges.shrink_to_fit();
        })
        .unwrap();
        drop(weak_garbage);
        let full = vm.collect().unwrap();
        assert_eq!(full.live_cells, baseline.live_cells);
        assert_eq!(full.live_bytes, baseline.live_bytes);
        assert_eq!(full.stale_edges, 0);
        vm.verify().unwrap();
    }

    vm.release_lease(container_lease).unwrap();
    assert_eq!(vm.collect().unwrap().live_cells, 0);
    vm.verify().unwrap();
}

#[test]
fn pause_histograms_and_bounded_memory_plateau_over_1000_collections() {
    let vm = Vm::<ViewCell>::with_config(Config {
        min_bytes_per_cycle: 2048,
        growth_percent: 50,
    });

    // Steady retained working set: 16 tenured cells linked in a ring.
    let mut ring = Vec::with_capacity(16);
    for i in 0..16u64 {
        ring.push(
            vm.alloc(ViewCell {
                tag: i,
                extra: vec![i as u8; 64],
                ..ViewCell::default()
            })
            .unwrap(),
        );
    }
    for i in 0..16 {
        let next = ring[(i + 1) % 16].handle().unwrap();
        vm.write(ring[i], |c| c.edges.push(next)).unwrap();
    }
    let root_lease: RootLease = vm.acquire_lease(ring[0]).unwrap();
    vm.collect().unwrap();
    let plateau = vm.telemetry().unwrap();
    assert_eq!(plateau.live_cells, 16);
    assert_eq!(plateau.old_cells, 16);

    // Run 1,000 collections (800 Eden + 200 Full) with continuous temporary churn.
    let mut max_settled_live_cells = 0usize;
    let mut max_settled_live_bytes = 0usize;
    for cycle in 0..1000u64 {
        for j in 0..12u64 {
            let _temp = vm
                .alloc(ViewCell {
                    tag: cycle * 100 + j,
                    extra: vec![1; 96],
                    ..ViewCell::default()
                })
                .unwrap();
        }
        let scope = if cycle % 5 == 0 {
            CollectionScope::Full
        } else {
            CollectionScope::Eden
        };
        let report = vm.collect_scope(scope).unwrap();
        assert_eq!(report.freed_cells, 12);
        assert_eq!(report.stale_edges, 0);
        max_settled_live_cells = max_settled_live_cells.max(report.live_cells);
        max_settled_live_bytes = max_settled_live_bytes.max(report.live_bytes);
    }

    // Bounded memory plateau: zero drift across all 1,000 cycles.
    assert_eq!(max_settled_live_cells, plateau.live_cells);
    assert_eq!(max_settled_live_bytes, plateau.live_bytes);

    let telemetry = vm.telemetry().unwrap();
    assert_eq!(telemetry.eden_collections, 800);
    assert_eq!(telemetry.full_collections, 201);
    assert_eq!(telemetry.pauses.count, 1001);
    assert_eq!(telemetry.eden_pauses.count, 800);
    assert_eq!(telemetry.full_pauses.count, 201);
    assert_eq!(
        telemetry.pauses.buckets.iter().sum::<u64>(),
        telemetry.pauses.count
    );
    assert_eq!(
        telemetry.eden_pauses.buckets.iter().sum::<u64>(),
        telemetry.eden_pauses.count
    );
    assert_eq!(
        telemetry.full_pauses.buckets.iter().sum::<u64>(),
        telemetry.full_pauses.count
    );
    assert!(telemetry.pauses.min_ns <= telemetry.pauses.mean_ns());
    assert!(telemetry.pauses.mean_ns() <= telemetry.pauses.max_ns);
    let p50 = telemetry.pauses.percentile_upper_ns(50.0);
    let p95 = telemetry.pauses.percentile_upper_ns(95.0);
    let p99 = telemetry.pauses.percentile_upper_ns(99.0);
    assert!(p50 <= p95 && p95 <= p99 && p99 <= telemetry.pauses.max_ns);
    assert!(
        telemetry.total_allocated_bytes
            >= telemetry.total_freed_bytes + telemetry.live_bytes as u64
    );
    assert_eq!(telemetry.total_stale_edges, 0);

    vm.release_lease(root_lease).unwrap();
    assert_eq!(vm.collect().unwrap().live_cells, 0);
    vm.verify().unwrap();
}

#[test]
fn application_and_module_turns_stress_suspended_jobs_views_and_rejections() {
    // 1. Persistent Application host: nested callbacks + live TypedArray views + GC + manual checkpoints.
    let mut events = Vec::new();
    let mut app = Context::with_checkpoints(&[("probe", 2)], &[], |_, args| {
        events.push(format!("{}:{}", args[0], args[1]));
        Ok(Primitive::Number(events.len() as f64))
    })
    .unwrap();
    app.set_rejection_tracking(true).unwrap();
    let baseline = app.collect().unwrap();

    {
        let api = app
            .evaluate(
                &units(
                    r#"
                    (() => {
                        const ab = new ArrayBuffer(16);
                        const u8 = new Uint8Array(ab, 4, 8);
                        const dv = new DataView(ab, 4, 8);
                        u8[0] = 0x2A;
                        u8[1] = 0x01;
                        let out = [];
                        const p = Promise.reject(new Error("deferred-rej"));
                        Promise.resolve().then(() => {
                            out.push("t1:" + dv.getUint16(0, true));
                            dv.setUint16(2, 0x0203, true);
                            probe("u8", u8[2] + "," + u8[3]);
                        });
                        return (cmd) => {
                            if (cmd === 1) {
                                p.catch(e => out.push("caught:" + e.message));
                                return "attached";
                            }
                            return out.join("|");
                        };
                    })()
                    "#,
                ),
                100_000,
            )
            .unwrap();

        app.collect().unwrap();
        app.checkpoint(10, 50_000).unwrap();
        let rejs = app.take_rejection_events();
        assert!(rejs.iter().any(|e| e.kind == RejectionKind::Unhandled));

        app.call(&api, &[Primitive::Number(1.0)], 50_000).unwrap();
        app.checkpoint(10, 50_000).unwrap();
        let handled = app.take_rejection_events();
        assert!(handled.iter().any(|e| matches!(
            e.kind,
            RejectionKind::Tracker(jsc_rs::jobs::RejectionOperation::Handle)
        )));

        app.collect().unwrap();
        let summary = app.call(&api, &[Primitive::Number(2.0)], 50_000).unwrap();
        assert_eq!(summary.value().to_string(), "t1:298|caught:deferred-rej");
    }

    let after = app.collect().unwrap();
    assert!(
        after <= baseline + 4096,
        "expected reclaimed bytes ({after}) near baseline ({baseline})"
    );
    assert_eq!(events, ["u8:3,2"]);

    // 2. Module turns: suspended async graph with live TypedArray alias, forced GC between turns, and cancellation.
    let files = HashMap::from([
        (
            "main.js",
            r#"
            import { readAlias } from './buf.js';
            const gateVal = await globalThis.gate;
            print("turn", gateVal, readAlias());
            "#,
        ),
        (
            "buf.js",
            r#"
            const ab = new ArrayBuffer(8);
            const a = new Uint8Array(ab, 0, 8);
            const b = new DataView(ab, 0, 8);
            a[0] = 77;
            a[1] = 88;
            export function readAlias() {
                return a[0] + ":" + b.getUint8(1);
            }
            "#,
        ),
    ]);
    let session = modules::link("main.js", &files)
        .unwrap()
        .compile_async()
        .unwrap()
        .into_evaluation(200_000, 64)
        .unwrap();
    session.install_promise("gate").unwrap();
    let mut module_out = String::new();
    let tick1 = session
        .resume_with_output(4, |args| format_line(&mut module_out, args))
        .unwrap();
    assert!(matches!(tick1.evaluation, Evaluation::Pending));
    session.collect_garbage().unwrap();
    session.resolve("gate", HostValue::Number(123.0)).unwrap();
    session.collect_garbage().unwrap();
    let tick2 = session
        .resume_with_output(8, |args| format_line(&mut module_out, args))
        .unwrap();
    assert!(matches!(tick2.evaluation, Evaluation::Fulfilled(_)));
    assert_eq!(module_out, "turn 123 77:88\n");
}

const NATIVE_STRESS_CASES: &[(&str, &str)] = &[
    (
        // Live overlapping views + old-to-young closure + nested throws + suspended async jobs + GC
        r#"
        const holder = {};
        const ab = new ArrayBuffer(16);
        const u8 = new Uint8Array(ab, 2, 8);
        const dv = new DataView(ab, 2, 8);
        const wm = new WeakMap();
        const fr = new FinalizationRegistry(tag => print("fin", tag));
        fullGC();

        function makeSuspended() {
            const key = { k: 1 };
            const val = { v: 2, u8 };
            wm.set(key, val);
            fr.register(val, "val-dead");
            holder.fn = () => {
                u8[0] = 77;
                return dv.getUint8(0);
            };
            return new WeakRef(val);
        }

        const wr = makeSuspended();
        releaseWeakRefs();
        edenGC();
        fullGC();
        print("wr_dead", wr.deref() === undefined);

        async function nestedThrow() {
            try {
                await Promise.resolve();
                edenGC();
                throw new Error("inner:" + holder.fn());
            } catch (e) {
                fullGC();
                return e.message + ":" + u8[0];
            }
        }
        nestedThrow().then(r => print("async", r));
        "#,
        "wr_dead true\nasync inner:77:77\nfin val-dead\n",
    ),
    (
        // Microtask / Promise.finally / rejection ordering across GC
        r#"
        const log = [];
        const p = Promise.reject("err1");
        p.finally(() => {
            edenGC();
            log.push("finally1");
        }).catch(e => {
            fullGC();
            log.push("catch:" + e);
            return "recovered";
        }).finally(() => {
            log.push("finally2");
            return Promise.resolve().then(() => {
                edenGC();
                log.push("inner-then");
            });
        }).then(v => {
            log.push("end:" + v);
            print(log.join(","));
        });
        "#,
        "finally1,catch:err1,finally2,inner-then,end:recovered\n",
    ),
];

#[test]
fn vm_root_resume_and_view_stress_cases_pass() {
    for &(source, expected) in NATIVE_STRESS_CASES {
        assert_eq!(run_script(source), expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_vm_root_resume_and_view_stress_parity() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for &(source, expected) in NATIVE_STRESS_CASES {
        let out = Command::new(&native).args(["-e", source]).output().unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes(), "{source}");
        assert_eq!(out.stdout, run_script(source).as_bytes(), "{source}");
    }
}
