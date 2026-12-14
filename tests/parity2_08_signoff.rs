// SPDX-License-Identifier: BSD-3-Clause
//! Task 08-4 sign-off suite:
//! 1. Zero stale handles or leaks after forced Eden & Full collections (with negative stale/foreign controls).
//! 2. Native job trace and exception state parity (caught & uncaught, microtasks, Proxy finally, waitAsync, finalizers).
//! 3. Bounded memory plateaus, untruncated pause percentiles, and the pinned `promise-resolve` load
//!    (positive & negative controls).

use jsc_rs::{
    compiler,
    handles::{Strong, Value, Vm, VmError, Weak},
    heap::{CollectionScope, Config, Handle, Trace, Tracer},
    interpreter::RuntimeValue,
};
use std::collections::HashMap;
use std::process::Command;

#[derive(Default)]
struct CellNode {
    id: u64,
    edges: Vec<Handle>,
    bytes: Vec<u8>,
}

impl Trace for CellNode {
    const TRACKED_COST: bool = true;

    fn can_skip_eden(&self) -> bool {
        true
    }

    fn trace(&self, tracer: &mut Tracer<'_, Self>) {
        for &e in &self.edges {
            tracer.visit(e);
        }
    }

    fn cost(&self) -> usize {
        size_of::<Self>() + self.edges.capacity() * size_of::<Handle>() + self.bytes.capacity()
    }
}

fn run_jsc(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(args)
        .output()
        .expect("run jsc binary")
}

fn parse_gc_stats(stderr: &str) -> HashMap<String, u64> {
    let mut lines = stderr.lines().filter(|l| l.starts_with("gc-stats: "));
    let line = lines
        .next()
        .unwrap_or_else(|| panic!("expected gc-stats line in stderr, got:\n{stderr}"));
    assert!(lines.next().is_none(), "expected single gc-stats line");
    line["gc-stats: ".len()..]
        .split_whitespace()
        .map(|tok| {
            let (k, v) = tok.split_once('=').expect("key=val");
            (k.to_owned(), v.parse::<u64>().expect("u64"))
        })
        .collect()
}

fn run_script(source: &str) -> Result<String, jsc_rs::interpreter::Error> {
    let units: Vec<u16> = source.encode_utf16().collect();
    let script = compiler::compile(&units).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut out = String::new();
    script.execute_value_with_output(2_000_000, |args: &[RuntimeValue]| {
        let line: Vec<_> = args.iter().map(|v| v.try_display(256).unwrap()).collect();
        out.push_str(&line.join(" "));
        out.push('\n');
    })?;
    Ok(out)
}

#[test]
fn forced_collections_leave_no_stale_handles_or_leaks_and_reject_stale_foreign_access() {
    let vm = Vm::<CellNode>::with_config(Config {
        min_bytes_per_cycle: 2048,
        growth_percent: 50,
    });
    let foreign_vm = Vm::<CellNode>::new();
    let foreign_cell = foreign_vm
        .alloc(CellNode {
            id: 99,
            ..Default::default()
        })
        .unwrap();
    let foreign_lease = foreign_vm.acquire_lease(foreign_cell).unwrap();

    // Retained root set pinned via Strong + protect + RootLease.
    let anchor = vm
        .alloc(CellNode {
            id: 1,
            bytes: vec![1; 64],
            ..Default::default()
        })
        .unwrap();
    let anchor_strong = Strong::new(&vm, Some(anchor)).unwrap();
    vm.collect().unwrap();
    let baseline = vm.telemetry().unwrap();
    assert_eq!((baseline.live_cells, baseline.root_count), (1, 1));

    // Churn + forced Eden/Full collections + stale handle & slot-reuse negative controls.
    for round in 0..25u64 {
        let victim = vm
            .alloc(CellNode {
                id: 100 + round,
                bytes: vec![2; 128],
                ..Default::default()
            })
            .unwrap();
        let victim_weak = Weak::new(&vm, victim).unwrap();
        let victim_lease = vm.acquire_lease(victim).unwrap();
        let mut frame = vm.begin_resume(round, &[victim, anchor]).unwrap();

        // Eden keeps victim live while leased & resumed.
        let e1 = vm.collect_scope(CollectionScope::Eden).unwrap();
        assert_eq!(e1.stale_edges, 0);
        assert!(vm.is_live(victim).unwrap());

        // Throw a young exception, verify double-throw rejection, unwind frame,
        // catch atomically into a Strong root across GC, then release.
        let exc = vm
            .alloc(CellNode {
                id: 900 + round,
                ..Default::default()
            })
            .unwrap();
        let thrown = vm.throw(exc).unwrap();
        assert_eq!(vm.throw(Value::UNDEFINED), Err(VmError::ExceptionPending));
        assert_eq!(vm.complete_resume(&mut frame, Err(thrown)), Ok(None));
        assert_eq!(vm.exception().unwrap(), Some(exc));
        let pending_token = vm.call(|_| Ok(())).unwrap_err();
        let caught = vm.catch(pending_token).unwrap();
        assert_eq!(caught.get(), Some(exc));
        assert!(!vm.has_exception().unwrap());
        let e2 = vm.collect_scope(CollectionScope::Eden).unwrap();
        assert_eq!(e2.stale_edges, 0);
        assert!(vm.is_live(exc).unwrap());
        drop(caught);

        assert_eq!(vm.release_lease(victim_lease).unwrap(), victim);
        // Negative control: double-release lease and foreign lease rejected.
        assert_eq!(vm.release_lease(victim_lease), Err(VmError::Stale));
        assert_eq!(vm.release_lease(foreign_lease), Err(VmError::WrongVm));
        assert_eq!(vm.protect(foreign_cell), Err(VmError::WrongVm));

        // Forced Full GC reclaims victim + exc cleanly.
        let full = vm.collect().unwrap();
        assert_eq!(full.stale_edges, 0);
        assert_eq!(full.live_cells, baseline.live_cells);
        assert_eq!(full.live_bytes, baseline.live_bytes);
        assert_eq!(victim_weak.get().unwrap(), None);
        assert!(!vm.is_live(victim).unwrap());

        // Negative controls: stale handle rejected both before AND after slot reuse.
        assert_eq!(vm.read(victim, |c| c.id), Err(VmError::Stale));
        assert_eq!(vm.protect(victim), Err(VmError::Stale));
        assert_eq!(vm.acquire_lease(victim), Err(VmError::Stale));

        let reused_a = vm
            .alloc(CellNode {
                id: 5000 + round,
                ..Default::default()
            })
            .unwrap();
        let reused_b = vm
            .alloc(CellNode {
                id: 6000 + round,
                ..Default::default()
            })
            .unwrap();
        let reused_indices = [
            reused_a.handle().unwrap().index(),
            reused_b.handle().unwrap().index(),
        ];
        assert!(
            reused_indices.contains(&victim.handle().unwrap().index())
                && reused_indices.contains(&exc.handle().unwrap().index()),
            "expected slot reuse for victim and exc: {reused_indices:?}"
        );
        assert_ne!(reused_a, victim);
        assert_ne!(reused_b, victim);
        assert_ne!(reused_a, exc);
        assert_ne!(reused_b, exc);
        assert_eq!(vm.read(victim, |c| c.id), Err(VmError::Stale));
        assert_eq!(vm.read(exc, |c| c.id), Err(VmError::Stale));
        assert_eq!(vm.read(reused_a, |c| c.id), Ok(5000 + round));
        assert_eq!(vm.read(reused_b, |c| c.id), Ok(6000 + round));

        drop(victim_weak);
        let settle = vm.collect().unwrap();
        assert_eq!(settle.live_cells, baseline.live_cells);
        assert_eq!(settle.stale_edges, 0);
        vm.verify().unwrap();
    }

    // Drop final anchor -> exact zero live cells, zero roots, zero leaks.
    drop(anchor_strong);
    let final_gc = vm.collect().unwrap();
    assert_eq!(
        (
            final_gc.live_cells,
            final_gc.live_bytes,
            final_gc.stale_edges
        ),
        (0, 0, 0)
    );
    let stats = vm.stats().unwrap();
    assert_eq!(
        (
            stats.heap_cells,
            stats.heap_roots,
            stats.protected_cells,
            stats.leased_cells,
            stats.active_resumes,
            stats.weaks,
            stats.exception_pending
        ),
        (0, 0, 0, 0, 0, 0, false)
    );
    vm.verify().unwrap();

    foreign_vm.release_lease(foreign_lease).unwrap();
    assert_eq!(foreign_vm.collect().unwrap().live_cells, 0);
    foreign_vm.verify().unwrap();
}

const NATIVE_JOB_AND_EXCEPTION_CASES: &[(&str, &str)] = &[
    (
        // Job trace across Promise.resolve, Promise.reject, Proxy finally, async/await, waitAsync, FinalizationRegistry, timers, and GC.
        r#"
        const log = [];
        const sab = new SharedArrayBuffer(4);
        const i32 = new Int32Array(sab);
        const fr = new FinalizationRegistry(tag => log.push("fin:" + tag));
        (function() { fr.register({}, "k1"); })();

        setTimeout(() => {
            log.push("timer");
            print(log.join("|"));
        }, 0);

        const wa = Atomics.waitAsync(i32, 0, 0, 1000);
        wa.value.then(r => log.push("wait:" + r));
        Atomics.notify(i32, 0, 1);

        const base = Promise.reject(new RangeError("bad-range"));
        const proxy = new Proxy(base, {
            get(target, prop, receiver) {
                if (prop === "then") log.push("proxy-then");
                const v = Reflect.get(target, prop, target);
                return typeof v === "function" ? v.bind(target) : v;
            }
        });
        Promise.prototype.finally.call(proxy, () => {
            edenGC();
            log.push("proxy-finally");
        }).catch(e => {
            log.push("caught:" + e.name + ":" + e.message);
            return "recovered";
        }).then(v => log.push("done:" + v));

        (async () => {
            try {
                await Promise.resolve();
                throw new TypeError("async-throw");
            } catch (e) {
                log.push("async-catch:" + e.name + ":" + e.message);
            }
        })();

        releaseWeakRefs();
        fullGC();
        log.push("sync");
        "#,
        "proxy-then|sync|proxy-finally|async-catch:TypeError:async-throw|caught:RangeError:bad-range|done:recovered|wait:ok|fin:k1|timer\n",
    ),
    (
        // Nested exception replacement in finally + Proxy thenable resolution order.
        r#"
        const log = [];
        function nested() {
            try {
                try {
                    throw new TypeError("inner");
                } finally {
                    log.push("inner-finally");
                }
            } catch (e) {
                log.push("caught:" + e.name + ":" + e.message);
                throw new RangeError("rethrow");
            } finally {
                log.push("outer-finally");
            }
        }
        try {
            nested();
        } catch (e) {
            log.push("top:" + e.name + ":" + e.message);
        }

        const thenable = new Proxy({}, {
            get(target, prop) {
                if (prop === "then") {
                    log.push("get-then");
                    return (resolve) => {
                        log.push("call-then");
                        resolve("ok");
                    };
                }
                return Reflect.get(target, prop);
            }
        });
        Promise.resolve({ a: 1 }).then(o => log.push("plain:" + o.a));
        Promise.resolve(thenable).then(v => {
            log.push("thenable:" + v);
            print(log.join("|"));
        });
        log.push("after-sync");
        "#,
        "inner-finally|caught:TypeError:inner|outer-finally|top:RangeError:rethrow|get-then|after-sync|plain:1|call-then|thenable:ok\n",
    ),
];

const UNCAUGHT_EXCEPTION_CASE: &str = r#"
Promise.resolve().then(() => print("micro-after-throw"));
function boom() { throw new RangeError("uncaught-signoff"); }
boom();
"#;

#[test]
fn job_traces_and_exception_state_pass_positive_and_negative_controls() {
    for &(source, expected) in NATIVE_JOB_AND_EXCEPTION_CASES {
        assert_eq!(run_script(source).expect("job trace passed"), expected);
    }

    // Negative control: uncaught exception exits non-zero, reports exact exception state,
    // and emits clean --gc-stats with stale_edges == 0.
    let plain = run_jsc(&["-e", UNCAUGHT_EXCEPTION_CASE]);
    assert!(!plain.status.success());
    let plain_err = String::from_utf8_lossy(&plain.stderr);
    assert!(
        plain_err.contains("RangeError: uncaught-signoff"),
        "expected exact exception state, got:\n{plain_err}"
    );
    assert!(!plain_err.contains("gc-stats:"));

    let with_stats = run_jsc(&["--gc-stats", "-e", UNCAUGHT_EXCEPTION_CASE]);
    assert!(!with_stats.status.success());
    assert_eq!(plain.stdout, with_stats.stdout);
    let stats_err = String::from_utf8_lossy(&with_stats.stderr);
    assert!(stats_err.contains("RangeError: uncaught-signoff"));
    let stats = parse_gc_stats(&stats_err);
    assert_eq!(stats["stale_edges"], 0);
    assert_eq!(stats["pause_samples"], stats["collections"]);
}

#[test]
fn promise_resolve_documented_load_shows_bounded_plateau_and_pause_percentiles() {
    let make_load = |iters: usize| {
        format!("for (var i = 0; i < {iters}; ++i) Promise.resolve(42); print('done=' + i);")
    };

    // Negative control 1: plain run without --gc-stats emits 0 stderr bytes.
    let plain = run_jsc(&["-e", &make_load(20_000)]);
    assert!(
        plain.status.success(),
        "plain promise-resolve failed: {plain:?}"
    );
    assert!(plain.stderr.is_empty());
    assert_eq!(String::from_utf8_lossy(&plain.stdout), "done=20000\n");

    // Negative control 2: tiny budget stops cleanly with BudgetExceeded while keeping gc-stats valid.
    let bounded = run_jsc(&[
        "--max-instructions",
        "2000",
        "--gc-stats",
        "-e",
        &make_load(20_000),
    ]);
    assert!(!bounded.status.success());
    let bounded_err = String::from_utf8_lossy(&bounded.stderr);
    assert!(
        bounded_err.contains("BudgetExceeded"),
        "got:\n{bounded_err}"
    );
    let bounded_stats = parse_gc_stats(&bounded_err);
    assert_eq!(bounded_stats["stale_edges"], 0);

    // Positive control: 20k vs 60k Promise.resolve(42) load demonstrates 3x allocation/freeing
    // with an identical bounded peak_live_bytes plateau and valid untruncated pause percentiles.
    let out_20k = run_jsc(&["--gc-stats", "-e", &make_load(20_000)]);
    assert!(out_20k.status.success(), "20k failed: {out_20k:?}");
    assert_eq!(String::from_utf8_lossy(&out_20k.stdout), "done=20000\n");
    let s20 = parse_gc_stats(&String::from_utf8_lossy(&out_20k.stderr));

    let out_60k = run_jsc(&["--gc-stats", "-e", &make_load(60_000)]);
    assert!(out_60k.status.success(), "60k failed: {out_60k:?}");
    assert_eq!(String::from_utf8_lossy(&out_60k.stdout), "done=60000\n");
    let s60 = parse_gc_stats(&String::from_utf8_lossy(&out_60k.stderr));

    for s in [&s20, &s60] {
        assert!(
            s["collections"] >= 5,
            "expected automatic collections: {s:?}"
        );
        assert_eq!(s["pause_samples"], s["collections"]);
        assert_eq!(s["stale_edges"], 0);
        assert!(s["pause_min_ns"] <= s["pause_mean_ns"]);
        assert!(s["pause_mean_ns"] <= s["pause_max_ns"]);
        assert!(s["pause_p50_ns"] <= s["pause_p95_ns"]);
        assert!(s["pause_p95_ns"] <= s["pause_p99_ns"]);
        assert!(s["pause_p99_ns"] <= s["pause_max_ns"]);
    }

    // 3x allocation volume must reclaim linearly while keeping peak_live_bytes strictly bounded.
    assert!(s60["allocated_cells"] > s20["allocated_cells"] * 2);
    assert!(s60["freed_cells"] > s20["freed_cells"] * 2);
    assert_eq!(s60["peak_live_cells"], s20["peak_live_cells"]);
    assert_eq!(s60["peak_live_bytes"], s20["peak_live_bytes"]);
    assert_eq!(s60["roots"], s20["roots"]);
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_parity_for_signoff_job_traces_and_exception_state() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");

    for &(source, expected) in NATIVE_JOB_AND_EXCEPTION_CASES {
        let out = Command::new(&native)
            .args(["-e", source])
            .output()
            .expect("run native jsc");
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
        assert_eq!(run_script(source).unwrap(), expected);
    }

    // Uncaught exception parity: both engines exit non-zero and report RangeError: uncaught-signoff.
    let nat_err = Command::new(&native)
        .args(["-e", UNCAUGHT_EXCEPTION_CASE])
        .output()
        .expect("run native uncaught");
    assert!(!nat_err.status.success());
    let nat_combined = format!(
        "{}{}",
        String::from_utf8_lossy(&nat_err.stdout),
        String::from_utf8_lossy(&nat_err.stderr)
    );
    assert!(
        nat_combined.contains("RangeError: uncaught-signoff"),
        "native output:\n{nat_combined}"
    );
    let rust_err = run_jsc(&["-e", UNCAUGHT_EXCEPTION_CASE]);
    assert!(!rust_err.status.success());
    assert!(String::from_utf8_lossy(&rust_err.stderr).contains("RangeError: uncaught-signoff"));
}
