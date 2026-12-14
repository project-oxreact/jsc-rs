// SPDX-License-Identifier: BSD-3-Clause
//! End-to-end 08-2 verification: GC telemetry with cancellation, module identity,
//! fulfilling/rejecting async cycles, dynamic imports, worker synchronization,
//! weak cleanup/ephemerons, and microtask/rejection/finalization ordering
//! compared against the pinned C++ JSC reference.

use jsc_rs::{
    application::{Context, Primitive},
    compiler,
    heap::TelemetryScope,
    interpreter::RuntimeValue,
    jobs::RejectionOperation,
    modules::{self, Evaluation, RejectionKind, TurnError},
};
use std::collections::HashMap;
use std::process::Command;

fn line(output: &mut String, args: &[RuntimeValue]) {
    let values: Vec<_> = args.iter().map(|v| v.try_display(128).unwrap()).collect();
    output.push_str(&values.join(" "));
    output.push('\n');
}

fn run_script(source: &str) -> String {
    let units: Vec<u16> = source.encode_utf16().collect();
    let script = compiler::compile(&units).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let mut output = String::new();
    script
        .execute_value_with_output(2_000_000, |args| line(&mut output, args))
        .unwrap_or_else(|e| panic!("{source}\n{output}\n{e:?}"));
    output
}

fn run_module_graph(files: &[(&str, &str)]) -> String {
    let map: HashMap<&str, &str> = files.iter().copied().collect();
    let compiled = modules::link("main.js", &map)
        .unwrap()
        .compile_async()
        .unwrap();
    let mut output = String::new();
    let eval = compiled
        .execute_with_output(1_000_000, |args| line(&mut output, args))
        .unwrap_or_else(|e| panic!("module execute failed: {e:?}\n{output}"));
    assert!(
        matches!(eval, Evaluation::Fulfilled(_)),
        "expected fulfilled module, got {eval:?}\n{output}"
    );
    output
}

fn parse_gc_stats(stderr: &str) -> HashMap<String, u64> {
    let mut lines = stderr.lines().filter(|l| l.starts_with("gc-stats: "));
    let stats_line = lines
        .next()
        .unwrap_or_else(|| panic!("expected gc-stats line on stderr, got:\n{stderr}"));
    assert!(lines.next().is_none(), "duplicate gc-stats line:\n{stderr}");
    stats_line["gc-stats: ".len()..]
        .split_whitespace()
        .map(|tok| {
            let (k, v) = tok.split_once('=').expect("key=val");
            (k.to_owned(), v.parse::<u64>().expect("u64"))
        })
        .collect()
}

struct ModuleParityCase {
    name: &'static str,
    files: &'static [(&'static str, &'static str)],
    expected: &'static str,
}

const MODULE_PARITY_CASES: &[ModuleParityCase] = &[ModuleParityCase {
    name: "fulfilling_tla_cycle_identity_and_dynamic_import_under_gc",
    files: &[
        (
            "main.js",
            r#"
import * as sharedStatic from './shared.js';
import { cycleOrder, total } from './a.js';
const [d1, d2, d3] = await Promise.all([
    import('./sub/../shared.js'),
    import('./shared.js'),
    import('./tla.js'),
]);
const d4 = await import('./tla.js');
edenGC();
fullGC();
let rej1, rej2;
try { await import('./fail.js'); } catch (e) { rej1 = e; }
try { await import('./sub/../fail.js'); } catch (e) { rej2 = e; }
print('order:', cycleOrder.join(','));
print('total:', total);
print('identity:', sharedStatic === d1, d1 === d2, d3 === d4, d3.runs);
print('binding:', sharedStatic.bump(), d1.read());
print('cached_fail:', rej1 === rej2, rej1.message);
"#,
        ),
        (
            "shared.js",
            "let v = 10; export function bump() { return ++v; } export function read() { return v; }",
        ),
        (
            "a.js",
            r#"
import { bReady, log } from './b.js';
log.push('a-start');
await Promise.resolve();
edenGC();
log.push('a-after-await');
export const aVal = 19;
export const cycleOrder = log;
export const total = aVal + bReady();
"#,
        ),
        (
            "b.js",
            r#"
import './a.js';
export const log = [];
log.push('b-start');
await Promise.resolve();
fullGC();
log.push('b-after-await');
let bv = 23;
export function bReady() { return bv; }
"#,
        ),
        (
            "tla.js",
            "export let runs = 0; runs++; await Promise.resolve(); fullGC(); export const tag = 'ok';",
        ),
        (
            "fail.js",
            "await Promise.resolve(); throw new Error('dyn-fail');",
        ),
    ],
    expected: "order: b-start,b-after-await,a-start,a-after-await\ntotal: 42\nidentity: true true true 1\nbinding: 11 11\ncached_fail: true dyn-fail\n",
}];

const SCRIPT_PARITY_CASES: &[(&str, &str)] = &[
    (
        // Worker synchronization: multi-worker SharedArrayBuffer + Atomics.wait/waitAsync/notify + GC.
        r#"
        const sab = new SharedArrayBuffer(16, { maxByteLength: 32 });
        const i32 = new Int32Array(sab);
        const a = $.agent;

        for (let id = 0; id < 2; id++) {
            a.start(`
                const a = $262.agent;
                a.receiveBroadcast(b => {
                    const v = new Int32Array(b);
                    Atomics.add(v, 1, 1);
                    edenGC();
                    const res = Atomics.wait(v, 0, 0, 1500);
                    Atomics.add(v, 2, 10);
                    fullGC();
                    a.report("w" + ${id} + ":" + res + ":" + Atomics.load(v, 0));
                    a.leaving();
                });
            `);
            a.broadcast(sab);
        }

        for (let i = 0; i < 400 && waiterListSize(i32, 0) < 2; i++) {
            a.sleep(1);
        }
        sab.grow(32);
        fullGC();
        const asyncWait = Atomics.waitAsync(i32, 3, 0, 1500);
        Atomics.store(i32, 0, 7);
        const wokenWorkers = Atomics.notify(i32, 0, 2);
        const reports = [];
        for (let k = 0; k < 2; k++) {
            let r = null;
            for (let i = 0; i < 400 && r === null; i++) {
                r = a.getReport();
                if (r === null) a.sleep(1);
            }
            reports.push(r);
        }
        reports.sort();
        Atomics.store(i32, 3, 99);
        const wokenAsync = Atomics.notify(i32, 3, 1);
        asyncWait.value.then(status => {
            edenGC();
            print("async_wait:", status, i32[3], "woken:", wokenWorkers, wokenAsync, "sums:", i32[1], i32[2], "len:", sab.byteLength);
        });
        print("workers:", reports.join(","));
        "#,
        "workers: w0:ok:7,w1:ok:7\nasync_wait: ok 99 woken: 2 1 sums: 2 20 len: 32\n",
    ),
    (
        // Microtask, rejection, Promise.finally, Atomics.waitAsync, FinalizationRegistry, and timer ordering under GC.
        r#"
        const log = [];
        const i32 = new Int32Array(new SharedArrayBuffer(4));
        const fr = new FinalizationRegistry(tag => {
            log.push("finalizer:" + tag);
            Promise.resolve().then(() => log.push("finalizer-micro"));
        });
        const wm = new WeakMap();
        const liveKey = { k: 1 };
        wm.set(liveKey, { v: 11 });
        let wr;
        (function() {
            const target = { t: 1 };
            wm.set(target, { dead: true });
            fr.register(target, "t1");
            wr = new WeakRef(target);
        })();

        setTimeout(() => {
            log.push("timer");
            print(log.join("|"));
        }, 0);

        const wa = Atomics.waitAsync(i32, 0, 0, 1000);
        wa.value.then(s => log.push("waitAsync:" + s));
        Atomics.notify(i32, 0, 1);

        Promise.resolve()
            .then(() => {
                edenGC();
                log.push("micro1");
            })
            .then(() => log.push("micro2"));

        Promise.reject("err")
            .finally(() => {
                log.push("finally");
            })
            .catch(e => {
                log.push("catch:" + e);
                return "ok";
            })
            .then(v => log.push("after-catch:" + v));

        releaseWeakRefs();
        fullGC();
        fullGC();
        log.push("sync:wr_dead=" + (wr.deref() === undefined) + ":wm=" + wm.get(liveKey).v);
        "#,
        "sync:wr_dead=true:wm=11|micro1|finally|micro2|catch:err|after-catch:ok|waitAsync:ok|finalizer:t1|finalizer-micro|timer\n",
    ),
    (
        // Reverse host-task FIFO order: GC queues FinalizationRegistry before Atomics.notify wakes waitAsync.
        r#"
        const log = [];
        const i32 = new Int32Array(new SharedArrayBuffer(4));
        const fr = new FinalizationRegistry(tag => log.push("finalizer:" + tag));
        (function() { fr.register({}, "t1"); })();
        releaseWeakRefs();
        fullGC();
        fullGC();
        const wa = Atomics.waitAsync(i32, 0, 0, 1000);
        wa.value.then(s => log.push("waitAsync:" + s));
        Atomics.notify(i32, 0, 1);
        setTimeout(() => {
            log.push("timer");
            print(log.join("|"));
        }, 0);
        log.push("sync");
        "#,
        "sync|finalizer:t1|waitAsync:ok|timer\n",
    ),
    (
        // Pending (unnotified) waitAsync must not block a ready FinalizationRegistry turn.
        r#"
        const log = [];
        const i32 = new Int32Array(new SharedArrayBuffer(4));
        const fr = new FinalizationRegistry(tag => log.push("finalizer:" + tag));
        (function() { fr.register({}, "t1"); })();
        const wa = Atomics.waitAsync(i32, 0, 0, 25);
        wa.value.then(s => {
            log.push("waitAsync:" + s);
            print(log.join("|"));
        });
        releaseWeakRefs();
        fullGC();
        fullGC();
        log.push("sync");
        "#,
        "sync|finalizer:t1|waitAsync:timed-out\n",
    ),
];

#[test]
fn cancelled_async_module_and_application_sessions_report_clean_telemetry() {
    let scope = TelemetryScope::enter();
    {
        let files = HashMap::from([(
            "main.js",
            r#"
                const wm = new WeakMap();
                const live = { keep: 1 };
                wm.set(live, { payload: 10 });
                let wr;
                (function() {
                    const dead = { drop: 2 };
                    wm.set(dead, { payload: 20 });
                    wr = new WeakRef(dead);
                })();
                releaseWeakRefs();
                fullGC();
                const gate = await globalThis.gate;
                export const value = gate + wr.deref();
                "#,
        )]);
        let session = modules::link("main.js", &files)
            .unwrap()
            .compile_async()
            .unwrap()
            .into_evaluation(200_000, 64)
            .unwrap();
        session.install_promise("gate").unwrap();
        let turn = session.resume(4).unwrap();
        assert!(matches!(turn.evaluation, Evaluation::Pending));
        assert_eq!(turn.pending_host, 1);

        session.collect_garbage().unwrap();
        assert!(session.cancel().unwrap());
        assert!(!session.cancel().unwrap());
        assert!(matches!(session.resume(1), Err(TurnError::Closed)));
    }
    let captured = scope
        .finish()
        .expect("cancelled module session must emit heap telemetry on drop");
    assert!(captured.full_collections >= 2);
    assert_eq!(captured.total_stale_edges, 0);
    assert_eq!(captured.total_weak_refs_cleared, 1);
    assert_eq!(captured.total_weaks_cleared, 0);
    assert!(captured.total_ephemeron_marks >= 1);
    assert_eq!(captured.pauses.count, captured.total_collections());

    // Application host rejection tracking order across GC + clean teardown.
    let mut app = Context::with_checkpoints(&[], &[], |_, _| Ok(Primitive::Undefined)).unwrap();
    app.set_rejection_tracking(true).unwrap();
    let base = app.collect().unwrap();
    {
        let settle = app
            .evaluate(
                &r#"
                (() => {
                    const p = Promise.reject(new Error("tracked-rej"));
                    return () => p.catch(e => e.message);
                })()
                "#
                .encode_utf16()
                .collect::<Vec<_>>(),
                100_000,
            )
            .unwrap();
        app.checkpoint(8, 50_000).unwrap();
        let unhandled = app.take_rejection_events();
        assert!(
            unhandled.iter().any(|e| e.kind == RejectionKind::Unhandled),
            "expected Unhandled rejection event, got {unhandled:?}"
        );

        app.collect().unwrap();
        let _ = app.call(&settle, &[], 50_000).unwrap();
        app.checkpoint(8, 50_000).unwrap();
        let handled = app.take_rejection_events();
        assert!(
            handled
                .iter()
                .any(|e| matches!(e.kind, RejectionKind::Tracker(RejectionOperation::Handle)))
        );
    }
    let after = app.collect().unwrap();
    assert!(after <= base + 4096, "after={after} base={base}");
}

#[test]
fn module_identity_async_cycles_and_dynamic_imports_pass_with_telemetry() {
    for case in MODULE_PARITY_CASES {
        let scope = TelemetryScope::enter();
        let out = run_module_graph(case.files);
        let telemetry = scope
            .finish()
            .expect("module graph execution must record telemetry");
        assert_eq!(out, case.expected, "{}", case.name);
        assert!(telemetry.eden_collections >= 2);
        assert!(telemetry.full_collections >= 3);
        assert_eq!(telemetry.total_stale_edges, 0);
        assert_eq!(telemetry.pauses.count, telemetry.total_collections());
    }
}

#[test]
fn worker_synchronization_and_microtask_ordering_pass_with_shell_gc_stats() {
    for &(source, expected) in SCRIPT_PARITY_CASES {
        assert_eq!(run_script(source), expected, "{source}");

        // Verify opt-in --gc-stats stays silent when disabled and reports clean telemetry when enabled.
        let plain = Command::new(env!("CARGO_BIN_EXE_jsc"))
            .args(["-e", source])
            .output()
            .expect("run plain jsc");
        assert!(
            plain.status.success() && plain.stderr.is_empty(),
            "plain failed: {plain:?}"
        );
        assert_eq!(String::from_utf8_lossy(&plain.stdout), expected);

        let with_stats = Command::new(env!("CARGO_BIN_EXE_jsc"))
            .args(["--gc-stats", "-e", source])
            .output()
            .expect("run --gc-stats jsc");
        assert!(
            with_stats.status.success(),
            "--gc-stats failed: {with_stats:?}"
        );
        assert_eq!(String::from_utf8_lossy(&with_stats.stdout), expected);
        let stats = parse_gc_stats(&String::from_utf8_lossy(&with_stats.stderr));
        assert_eq!(stats["stale_edges"], 0);
        assert_eq!(stats["pause_samples"], stats["collections"]);
        assert!(stats["collections"] >= 2);
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_parity_for_async_cycles_workers_and_microtask_ordering() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");

    for &(source, expected) in SCRIPT_PARITY_CASES {
        let out = Command::new(&native)
            .args(["-e", source])
            .output()
            .expect("run native jsc");
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "native script failed: {out:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            expected,
            "native mismatch on script:\n{source}"
        );
        assert_eq!(run_script(source), expected);
    }

    let root = std::env::temp_dir().join(format!("parity2_08_async_mod_{}", std::process::id()));
    for case in MODULE_PARITY_CASES {
        let dir = root.join(case.name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for &(rel, body) in case.files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, body).unwrap();
        }
        let out = Command::new(&native)
            .args(["-m", dir.join("main.js").to_str().unwrap()])
            .output()
            .expect("run native jsc -m");
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "{}: native module failed: {out:?}",
            case.name
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            case.expected,
            "{}: native mismatch",
            case.name
        );
        assert_eq!(run_module_graph(case.files), case.expected, "{}", case.name);
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = std::fs::remove_dir_all(&root);
}
