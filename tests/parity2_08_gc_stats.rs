// SPDX-License-Identifier: BSD-3-Clause
//! Opt-in `--gc-stats` shell telemetry and JSON churn/reclamation coverage
//! (Owner 08, Round 4).

use std::collections::HashMap;
use std::process::Command;

fn run_jsc(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(args)
        .output()
        .expect("run jsc binary")
}

fn parse_gc_stats(stderr: &str) -> HashMap<String, u64> {
    let mut lines = stderr.lines().filter(|line| line.starts_with("gc-stats: "));
    let line = lines
        .next()
        .unwrap_or_else(|| panic!("expected gc-stats line in stderr, got:\n{stderr}"));
    assert!(
        lines.next().is_none(),
        "expected a single gc-stats line in stderr, got:\n{stderr}"
    );
    let mut map = HashMap::new();
    for token in line["gc-stats: ".len()..].split_whitespace() {
        let (key, val) = token
            .split_once('=')
            .unwrap_or_else(|| panic!("malformed gc-stats token {token:?}"));
        let parsed = val
            .parse::<u64>()
            .unwrap_or_else(|e| panic!("non-integer gc-stats field {key}={val}: {e}"));
        assert!(
            map.insert(key.to_owned(), parsed).is_none(),
            "duplicate gc-stats field {key}"
        );
    }
    map
}

fn assert_gc_stats_invariants(stats: &HashMap<String, u64>) {
    let collections = stats["collections"];
    let eden = stats["eden"];
    let full = stats["full"];
    assert_eq!(collections, eden + full);
    assert_eq!(stats["pause_samples"], collections);
    assert_eq!(stats["eden_pause_samples"], eden);
    assert_eq!(stats["full_pause_samples"], full);

    let live_cells = stats["live_cells"];
    let young_cells = stats["young_cells"];
    let old_cells = stats["old_cells"];
    let _roots = stats["roots"];
    assert_eq!(live_cells, young_cells + old_cells);
    let live_bytes = stats["live_bytes"];
    let peak_live_cells = stats["peak_live_cells"];
    let peak_live_bytes = stats["peak_live_bytes"];
    let allocated_cells = stats["allocated_cells"];
    let allocated_bytes = stats["allocated_bytes"];
    let freed_cells = stats["freed_cells"];
    let freed_bytes = stats["freed_bytes"];
    let _weaks_cleared = stats["weaks_cleared"];
    let _weak_refs_cleared = stats["weak_refs_cleared"];
    assert!(peak_live_cells >= live_cells);
    assert!(peak_live_bytes >= live_bytes);
    assert!(allocated_cells >= freed_cells);
    assert!(allocated_bytes >= freed_bytes);
    assert_eq!(stats["stale_edges"], 0);

    let pause_total = stats["pause_total_ns"];
    let pause_min = stats["pause_min_ns"];
    let pause_mean = stats["pause_mean_ns"];
    let pause_p50 = stats["pause_p50_ns"];
    let pause_p95 = stats["pause_p95_ns"];
    let pause_p99 = stats["pause_p99_ns"];
    let pause_max = stats["pause_max_ns"];
    let eden_total = stats["eden_pause_total_ns"];
    let eden_p50 = stats["eden_pause_p50_ns"];
    let eden_p95 = stats["eden_pause_p95_ns"];
    let eden_p99 = stats["eden_pause_p99_ns"];
    let eden_max = stats["eden_pause_max_ns"];
    let full_total = stats["full_pause_total_ns"];
    let full_p50 = stats["full_pause_p50_ns"];
    let full_p95 = stats["full_pause_p95_ns"];
    let full_p99 = stats["full_pause_p99_ns"];
    let full_max = stats["full_pause_max_ns"];

    assert_eq!(eden_total + full_total, pause_total);
    assert!(pause_min <= pause_mean);
    assert!(pause_mean <= pause_max);
    assert!(pause_p50 <= pause_p95);
    assert!(pause_p95 <= pause_p99);
    assert!(pause_p99 <= pause_max);
    assert!(pause_max <= pause_total);
    assert!(eden_p50 <= eden_p95 && eden_p95 <= eden_p99 && eden_p99 <= eden_max);
    assert!(full_p50 <= full_p95 && full_p95 <= full_p99 && full_p99 <= full_max);
    assert!(eden_max <= eden_total);
    assert!(full_max <= full_total);
    if collections == 0 {
        assert_eq!(pause_total, 0);
        assert_eq!(pause_max, 0);
    }
}

#[test]
fn gc_stats_disabled_emits_no_stderr_and_preserves_stdout() {
    let script = r#"
        let s = 0;
        for (let i = 0; i < 60; i++) {
            let o = JSON.parse('{"a":1,"b":"hello","c":[1,2,3]}');
            s += o.a + o.c.length;
        }
        edenGC();
        fullGC();
        print("sum=" + s);
    "#;
    let plain = run_jsc(&["-e", script]);
    assert!(
        plain.status.success(),
        "plain run failed: {}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert!(
        plain.stderr.is_empty(),
        "disabled path must not write to stderr, got: {}",
        String::from_utf8_lossy(&plain.stderr)
    );

    let with_stats = run_jsc(&["--gc-stats", "-e", script]);
    assert!(
        with_stats.status.success(),
        "gc-stats run failed: {}",
        String::from_utf8_lossy(&with_stats.stderr)
    );
    assert_eq!(
        plain.stdout, with_stats.stdout,
        "--gc-stats must not change regular stdout"
    );
    assert_eq!(String::from_utf8_lossy(&with_stats.stdout), "sum=240\n");

    let stderr = String::from_utf8_lossy(&with_stats.stderr);
    let stats = parse_gc_stats(&stderr);
    assert_gc_stats_invariants(&stats);
    assert!(stats["eden"] >= 1, "expected eden collection: {stats:?}");
    assert!(stats["full"] >= 1, "expected full collection: {stats:?}");
    assert!(stats["freed_cells"] > 0, "expected freed cells: {stats:?}");
    assert!(
        stats["live_bytes"] > 0,
        "expected live realm bytes: {stats:?}"
    );
    assert!(
        stats["peak_live_bytes"] > stats["live_bytes"],
        "expected peak > final live bytes after churn: {stats:?}"
    );
}

#[test]
fn gc_stats_covers_json_repeated_and_unique_key_churn_plateau() {
    let script = r#"
        function runPhase(unique) {
            let acc = 0;
            for (let i = 0; i < 80; i++) {
                let raw = unique
                    ? '{"k_' + i + '":' + i + ',"v_' + i + '":"p_' + i + '"}'
                    : '{"id":' + i + ',"name":"item","tags":["a","b"]}';
                let parsed = JSON.parse(raw);
                acc += unique ? parsed['k_' + i] : parsed.id;
            }
            return acc;
        }
        let sizes = [];
        for (let p = 0; p < 4; p++) {
            let r1 = runPhase(false);
            let r2 = runPhase(true);
            fullGC();
            sizes.push(gcHeapSize());
            if (r1 !== 3160 || r2 !== 3160) throw new Error("bad checksum");
        }
        print("plateau=" + sizes.join(","));
        let drift = Math.abs(sizes[3] - sizes[1]);
        print("drift_ok=" + (drift <= 16384));
    "#;
    let out = run_jsc(&["--gc-stats", "-e", script]);
    assert!(
        out.status.success(),
        "churn script failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("drift_ok=true\n"),
        "expected bounded plateau across phases, stdout:\n{stdout}"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stats = parse_gc_stats(&stderr);
    assert_gc_stats_invariants(&stats);
    assert!(stats["full"] >= 4, "expected >=4 full GCs: {stats:?}");
    assert!(
        stats["freed_cells"] >= 300,
        "expected heavy reclamation: {stats:?}"
    );
    assert!(stats["freed_bytes"] > 0);
}

#[test]
fn gc_stats_covers_json_reviver_replacer_and_scoped_reclamation() {
    let script = r#"
        let base = (function() {
            let init = {};
            fullGC();
            return gcHeapSize();
        })();

        // JSON reviver + replacer with mid-traversal collections.
        let revived = JSON.parse('{"a":1,"b":{"c":2,"d":[3,4]}}', function(k, v) {
            if (k === "c") edenGC();
            return typeof v === "number" ? v * 2 : v;
        });
        let encoded = JSON.stringify(revived, function(k, v) {
            if (k === "b") fullGC();
            return v;
        });
        if (encoded !== '{"a":2,"b":{"c":4,"d":[6,8]}}') {
            throw new Error("unexpected json: " + encoded);
        }

        // Function-scoped retain-then-reclaim verifies WeakRef clearing, WeakMap ephemerons, and peak drop.
        let wr;
        let wm = new WeakMap();
        let liveKey = { live: true };
        wm.set(liveKey, { value: 42 });
        let peak = (function() {
            let keep = [];
            for (let i = 0; i < 400; i++) {
                keep.push(JSON.parse('{"idx":' + i + ',"payload":"' + 'x'.repeat(64) + '"}'));
            }
            wr = new WeakRef(keep[200]);
            wm.set(keep[100], { deadVal: 99 });
            fullGC();
            return gcHeapSize();
        })();
        releaseWeakRefs();
        fullGC();
        let after = gcHeapSize();
        let reclaimed = peak - after;
        let grown = peak - base;
        print("weak_cleared=" + (wr.deref() === undefined));
        print("wm_live=" + wm.get(liveKey).value);
        print("reclaimed_90pct=" + (grown > 0 && reclaimed * 10 >= grown * 9));
    "#;
    let out = run_jsc(&["--gc-stats", "-e", script]);
    assert!(
        out.status.success(),
        "reclamation script failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        stdout,
        "weak_cleared=true\nwm_live=42\nreclaimed_90pct=true\n"
    );

    let stderr = String::from_utf8_lossy(&out.stderr);
    let stats = parse_gc_stats(&stderr);
    assert_gc_stats_invariants(&stats);
    assert!(
        stats["eden"] >= 1,
        "expected eden GC from reviver: {stats:?}"
    );
    assert!(stats["full"] >= 4, "expected full GCs: {stats:?}");
    assert!(
        stats["ephemeron_marks"] >= 1,
        "expected WeakMap ephemeron marks: {stats:?}"
    );
    assert_eq!(
        stats["weak_refs_cleared"], 1,
        "expected exact JS WeakRef clearing count: {stats:?}"
    );
    assert_eq!(
        stats["weaks_cleared"], 0,
        "JS WeakRef clearing must stay separate from Heap weak handles: {stats:?}"
    );
    assert!(
        stats["freed_cells"] >= 400,
        "expected >=400 freed cells after scoped drop: {stats:?}"
    );
    assert!(
        stats["peak_live_bytes"] > stats["live_bytes"],
        "expected peak > after reclamation: {stats:?}"
    );
}

#[test]
fn gc_stats_handles_scalar_module_quit_and_thrown_paths() {
    // Pure scalar script without object allocations still emits a valid zeroed line.
    let scalar = run_jsc(&["--gc-stats", "--print-result", "-e", "1 + 2 * 3"]);
    assert!(scalar.status.success());
    assert_eq!(String::from_utf8_lossy(&scalar.stdout), "7\n");
    let scalar_stats = parse_gc_stats(&String::from_utf8_lossy(&scalar.stderr));
    assert_gc_stats_invariants(&scalar_stats);
    assert_eq!(scalar_stats["collections"], 0);

    // Module mode (-m) emits gc-stats.
    let module = run_jsc(&[
        "-m",
        "--gc-stats",
        "-e",
        "const x = JSON.parse('{\"m\":1}'); fullGC(); print(x.m);",
    ]);
    assert!(
        module.status.success(),
        "module failed: {}",
        String::from_utf8_lossy(&module.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&module.stdout), "1\n");
    let module_stats = parse_gc_stats(&String::from_utf8_lossy(&module.stderr));
    assert_gc_stats_invariants(&module_stats);
    assert!(module_stats["full"] >= 1);

    // quit() still emits gc-stats and exits 0.
    let quit = run_jsc(&[
        "--gc-stats",
        "-e",
        "let o = {}; fullGC(); print('bye'); quit();",
    ]);
    assert!(quit.status.success());
    assert_eq!(String::from_utf8_lossy(&quit.stdout), "bye\n");
    let quit_stats = parse_gc_stats(&String::from_utf8_lossy(&quit.stderr));
    assert_gc_stats_invariants(&quit_stats);
    assert!(quit_stats["full"] >= 1);

    // Uncaught exception still exits non-zero AND emits gc-stats.
    let thrown = run_jsc(&[
        "--gc-stats",
        "-e",
        "let o = {}; fullGC(); throw new Error('boom');",
    ]);
    assert!(!thrown.status.success());
    let thrown_stderr = String::from_utf8_lossy(&thrown.stderr);
    assert!(thrown_stderr.contains("Exception:"));
    let thrown_stats = parse_gc_stats(&thrown_stderr);
    assert_gc_stats_invariants(&thrown_stats);
    assert!(thrown_stats["full"] >= 1);
}

#[test]
fn gc_stats_measures_repeated_collection_and_retained_live_set_stability_under_churn() {
    let make_script = |waves: usize| {
        format!(
            r#"
        const retained = [];
        for (let i = 0; i < 32; i++) {{
            retained.push(JSON.parse('{{"slot":' + i + ',"tag":"keep_' + i + '"}}'));
        }}
        function churnWave(w) {{
            let acc = 0;
            let grow = [];
            for (let i = 0; i < 120; i++) {{
                let k = 'k_' + ((w * 7 + i) % 32);
                let obj = JSON.parse('{{"' + k + '":' + i + ',"arr":[1,2,3]}}');
                grow.push(i, i + 1, i + 2, i + 3);
                acc += obj[k] + obj.arr.length;
            }}
            if (w % 2 === 0) edenGC();
            return acc + grow.length;
        }}
        let checksum = 0;
        let first = 0;
        let last = 0;
        for (let w = 0; w < {waves}; w++) {{
            checksum += churnWave(w);
            fullGC();
            let sz = gcHeapSize();
            if (w === 0) first = sz;
            last = sz;
        }}
        print("waves={waves} retained=" + retained.length + " checksum=" + checksum);
        print("stable=" + (first > 0 && last === first));
        "#
        )
    };

    let run1 = run_jsc(&["--gc-stats", "-e", &make_script(4)]);
    assert!(
        run1.status.success(),
        "4-wave churn failed: {}",
        String::from_utf8_lossy(&run1.stderr)
    );
    let run3 = run_jsc(&["--gc-stats", "-e", &make_script(12)]);
    assert!(
        run3.status.success(),
        "12-wave churn failed: {}",
        String::from_utf8_lossy(&run3.stderr)
    );

    let out1 = String::from_utf8_lossy(&run1.stdout);
    let out3 = String::from_utf8_lossy(&run3.stdout);
    assert!(out1.contains("stable=true\n"), "4-wave unstable:\n{out1}");
    assert!(out3.contains("stable=true\n"), "12-wave unstable:\n{out3}");

    let stats1 = parse_gc_stats(&String::from_utf8_lossy(&run1.stderr));
    let stats3 = parse_gc_stats(&String::from_utf8_lossy(&run3.stderr));
    assert_gc_stats_invariants(&stats1);
    assert_gc_stats_invariants(&stats3);

    // Repeated collections and freed totals scale across 3x churn waves,
    // while retained live_cells, live_bytes, peak bounds, and roots stay strictly stable.
    assert!(stats3["collections"] > stats1["collections"]);
    assert!(stats3["full"] > stats1["full"]);
    assert!(stats3["eden"] > stats1["eden"]);
    assert!(stats3["freed_cells"] > stats1["freed_cells"]);
    assert!(stats3["freed_bytes"] > stats1["freed_bytes"]);
    assert_eq!(stats3["live_cells"], stats1["live_cells"]);
    assert_eq!(stats3["live_bytes"], stats1["live_bytes"]);
    assert_eq!(stats3["peak_live_cells"], stats1["peak_live_cells"]);
    assert_eq!(stats3["peak_live_bytes"], stats1["peak_live_bytes"]);
    assert_eq!(stats3["roots"], stats1["roots"]);
    assert!(stats3["peak_live_bytes"] > stats3["live_bytes"]);
}

#[test]
fn gc_stats_tracks_js_weak_ref_clearing_controls_weakmap_and_survivors() {
    // Control 1: surviving WeakRef across forced edenGC/releaseWeakRefs/fullGC -> 0 cleared.
    let surviving_script = r#"
        const liveTarget = { keep: 123 };
        const wr = new WeakRef(liveTarget);
        edenGC();
        releaseWeakRefs();
        fullGC();
        fullGC();
        print("survived=" + (wr.deref() === liveTarget));
    "#;
    let surviving = run_jsc(&["--gc-stats", "-e", surviving_script]);
    assert!(
        surviving.status.success(),
        "surviving WeakRef control failed: {}",
        String::from_utf8_lossy(&surviving.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&surviving.stdout),
        "survived=true\n"
    );
    let surviving_stats = parse_gc_stats(&String::from_utf8_lossy(&surviving.stderr));
    assert_gc_stats_invariants(&surviving_stats);
    assert_eq!(surviving_stats["weak_refs_cleared"], 0);
    assert_eq!(surviving_stats["weaks_cleared"], 0);

    // Control 2: forced fullGC *before* releaseWeakRefs keeps WeakRef alive; after releaseWeakRefs,
    // repeated fullGCs clear it exactly once with zero duplication.
    let turn_pinned_script = r#"
        let wr = (function() {
            let tmp = { tag: "turn-pinned" };
            return new WeakRef(tmp);
        })();
        fullGC();
        let beforeRelease = wr.deref() !== undefined;
        releaseWeakRefs();
        fullGC();
        let afterFirst = wr.deref() === undefined;
        fullGC();
        let afterSecond = wr.deref() === undefined;
        print("before=" + beforeRelease + " first=" + afterFirst + " second=" + afterSecond);
    "#;
    let pinned_plain = run_jsc(&["-e", turn_pinned_script]);
    assert!(pinned_plain.status.success());
    assert!(pinned_plain.stderr.is_empty());
    let pinned_stats_out = run_jsc(&["--gc-stats", "-e", turn_pinned_script]);
    assert!(pinned_stats_out.status.success());
    assert_eq!(pinned_plain.stdout, pinned_stats_out.stdout);
    assert_eq!(
        String::from_utf8_lossy(&pinned_stats_out.stdout),
        "before=true first=true second=true\n"
    );
    let pinned_stats = parse_gc_stats(&String::from_utf8_lossy(&pinned_stats_out.stderr));
    assert_gc_stats_invariants(&pinned_stats);
    assert_eq!(pinned_stats["weak_refs_cleared"], 1);
    assert_eq!(pinned_stats["weaks_cleared"], 0);

    // Control 3: WeakMap ephemerons keep live-key value WeakRef alive while clearing
    // dead-key WeakRef + two WeakRefs on dead-key value (total 3), with no double-counting.
    let weakmap_script = r#"
        const wm = new WeakMap();
        const liveKey = { id: "live-key" };
        const wrLiveVal = (function() {
            const liveVal = { payload: 77 };
            wm.set(liveKey, liveVal);
            return new WeakRef(liveVal);
        })();
        const deadRefs = (function() {
            const deadKey = { id: "dead-key" };
            const deadVal = { payload: 99 };
            wm.set(deadKey, deadVal);
            return [new WeakRef(deadKey), new WeakRef(deadVal), new WeakRef(deadVal)];
        })();
        edenGC();
        releaseWeakRefs();
        fullGC();
        fullGC();
        print(
            "live_kept=" + (wrLiveVal.deref() === wm.get(liveKey)) +
            " live_payload=" + wrLiveVal.deref().payload +
            " dead_cleared=" + (
                deadRefs[0].deref() === undefined &&
                deadRefs[1].deref() === undefined &&
                deadRefs[2].deref() === undefined
            )
        );
    "#;
    let wm_plain = run_jsc(&["-e", weakmap_script]);
    assert!(wm_plain.status.success());
    assert!(wm_plain.stderr.is_empty());
    let wm_out = run_jsc(&["--gc-stats", "-e", weakmap_script]);
    assert!(
        wm_out.status.success(),
        "WeakMap WeakRef control failed: {}",
        String::from_utf8_lossy(&wm_out.stderr)
    );
    assert_eq!(wm_plain.stdout, wm_out.stdout);
    assert_eq!(
        String::from_utf8_lossy(&wm_out.stdout),
        "live_kept=true live_payload=77 dead_cleared=true\n"
    );
    let wm_stats = parse_gc_stats(&String::from_utf8_lossy(&wm_out.stderr));
    assert_gc_stats_invariants(&wm_stats);
    assert_eq!(wm_stats["weak_refs_cleared"], 3);
    assert_eq!(wm_stats["weaks_cleared"], 0);
    assert!(wm_stats["ephemeron_marks"] >= 1);
}
