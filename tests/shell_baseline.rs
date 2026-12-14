// SPDX-License-Identifier: BSD-3-Clause
//! End-to-end CLI tests for opt-in `--baseline-jit` and `--baseline-jit-stats`
//! in the standalone Rust `jsc` shell.

use std::process::{Command, Output, Stdio};

const CLI: &str = env!("CARGO_BIN_EXE_jsc");

fn run_cli(args: &[&str]) -> Output {
    Command::new(CLI)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("launch jsc binary")
}

#[test]
fn option_validation_rejects_unsupported_and_misused_flags() {
    let help = run_cli(&["--help"]);
    assert!(help.status.success(), "{help:?}");
    let help_text = String::from_utf8(help.stdout).unwrap();
    assert!(help_text.contains("--baseline-jit"));
    assert!(help_text.contains("--baseline-jit-stats"));
    assert!(help.stderr.is_empty());

    // Default interpreter path remains unchanged and silent on stderr.
    let interp = run_cli(&[
        "-e",
        "let s = 0; for (let i = 0; i < 40; i++) s += i; print(s);",
    ]);
    assert!(interp.status.success(), "{interp:?}");
    assert_eq!(interp.stdout, b"780\n");
    assert!(interp.stderr.is_empty());

    // --baseline-jit-stats without --baseline-jit always fails loudly.
    let stats_only = run_cli(&["--baseline-jit-stats", "-e", "print(1)"]);
    assert!(!stats_only.status.success(), "{stats_only:?}");
    assert!(stats_only.stdout.is_empty());
    let err = String::from_utf8(stats_only.stderr).unwrap();
    assert!(
        err.contains("--baseline-jit-stats requires --baseline-jit"),
        "unexpected stderr: {err:?}"
    );

    #[cfg(not(feature = "baseline-jit"))]
    {
        for args in [
            &["--baseline-jit", "-e", "print(1)"][..],
            &["--baseline-jit", "--baseline-jit-stats", "-e", "print(1)"][..],
            &["--baseline-jit", "-"][..],
        ] {
            let out = run_cli(args);
            assert!(!out.status.success(), "args={args:?} out={out:?}");
            assert!(out.stdout.is_empty(), "args={args:?} out={out:?}");
            let stderr = String::from_utf8(out.stderr).unwrap();
            assert!(
                stderr.contains("--features baseline-jit"),
                "expected explicit feature error for {args:?}, got: {stderr:?}"
            );
        }
    }

    #[cfg(all(
        feature = "baseline-jit",
        not(all(target_os = "linux", target_arch = "x86_64"))
    ))]
    {
        let out = run_cli(&["--baseline-jit", "-e", "print(1)"]);
        assert!(!out.status.success(), "{out:?}");
        assert!(out.stdout.is_empty());
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.contains("Linux x86-64"),
            "expected explicit platform error, got: {stderr:?}"
        );
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
mod linux_x86_64 {
    use super::*;
    use std::collections::HashMap;
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let id = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "jsc-shell-baseline-{}-{tag}-{id}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, rel: &str, contents: &str) -> PathBuf {
            let full = self.0.join(rel);
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&full, contents).unwrap();
            full
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn parse_baseline_stats(stderr: &[u8]) -> HashMap<String, usize> {
        let text = String::from_utf8(stderr.to_vec()).expect("utf-8 stderr");
        let line = text
            .lines()
            .find(|line| line.starts_with("baseline-jit: "))
            .unwrap_or_else(|| panic!("missing baseline-jit stats line in stderr: {text:?}"));
        let mut map = HashMap::new();
        for token in line["baseline-jit: ".len()..].split_whitespace() {
            let (k, v) = token
                .split_once('=')
                .unwrap_or_else(|| panic!("malformed stats token {token:?}"));
            let parsed: usize = v
                .parse()
                .unwrap_or_else(|e| panic!("non-integer stat {token:?}: {e}"));
            map.insert(k.to_owned(), parsed);
        }
        map
    }

    fn stat(stats: &HashMap<String, usize>, key: &str) -> usize {
        *stats
            .get(key)
            .unwrap_or_else(|| panic!("missing stat key {key:?} in {stats:?}"))
    }

    fn assert_property_paths(stats: &HashMap<String, usize>, minimum_hits: usize) {
        // Fast IC hits bypass the VM. Only handed-off accesses need to resume.
        let handoffs = stat(stats, "property_handoffs");
        assert!(handoffs > 0, "{stats:?}");
        assert_eq!(stat(stats, "property_resumes"), handoffs, "{stats:?}");
        assert!(stat(stats, "ic_fast") >= minimum_hits, "{stats:?}");
        assert!(stat(stats, "ic_hits") >= minimum_hits, "{stats:?}");
    }

    #[test]
    fn cli_baseline_jit_silent_by_default_and_stats_opt_in() {
        let script = "
            function step(a, b) {
                return a * 3 + b;
            }
            function hotLoop(obj, n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    var v = obj.val;
                    obj.val = v + 1;
                    acc = acc + step(v, obj.bias);
                }
                return acc;
            }
            var box = { val: 0, bias: 2 };
            var sum = hotLoop(box, 620);
            print('sum', sum, box.val);
            sum;
        ";

        let interp = run_cli(&["--print-result", "-e", script]);
        assert!(interp.status.success(), "{interp:?}");
        assert!(interp.stderr.is_empty(), "{interp:?}");

        let jit = run_cli(&["--baseline-jit", "--print-result", "-e", script]);
        assert!(jit.status.success(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);
        assert!(
            jit.stderr.is_empty(),
            "no stderr noise by default under --baseline-jit: {:?}",
            String::from_utf8_lossy(&jit.stderr)
        );

        let jit_stats = run_cli(&[
            "--baseline-jit",
            "--baseline-jit-stats",
            "--print-result",
            "-e",
            script,
        ]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "compiled") >= 2, "{stats:?}");
        assert!(stat(&stats, "entries") >= 20, "{stats:?}");
        assert!(stat(&stats, "osr") >= 1, "{stats:?}");
        assert!(stat(&stats, "returns") >= 20, "{stats:?}");
        assert!(stat(&stats, "inlined_calls") >= 20, "{stats:?}");
        assert!(
            stat(&stats, "call_handoffs") + stat(&stats, "inlined_calls") >= 20,
            "{stats:?}"
        );
        assert_eq!(
            stat(&stats, "call_resumes"),
            stat(&stats, "call_handoffs"),
            "{stats:?}"
        );
        assert_property_paths(&stats, 100);
        assert_eq!(stat(&stats, "budget_exits"), 0, "{stats:?}");

        // Stdin (`-`) execution parity.
        let mut child = Command::new(CLI)
            .args(["--baseline-jit", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();
        let stdin_out = child.wait_with_output().unwrap();
        assert!(stdin_out.status.success(), "{stdin_out:?}");
        assert!(stdin_out.stderr.is_empty());
        let expected_no_result = run_cli(&["-e", script]);
        assert_eq!(stdin_out.stdout, expected_no_result.stdout);

        // Module execution (`-m` + `--module-source`) parity and native promotion.
        let dir = TempDir::new("module");
        let math_path = dir.write(
            "math.js",
            "export function sumLoop(n) { var s = 0; for (var i = 0; i < n; i++) s = s + i; return s; }\n",
        );
        let entry_path = dir.write(
            "entry.js",
            "import { sumLoop } from './math.js'; print('mod', sumLoop(620));\n",
        );
        let mod_source = format!("math.js={}", math_path.display());
        let mod_file = format!("--module-file={}", entry_path.display());
        let mod_interp = run_cli(&["--module-source", &mod_source, &mod_file]);
        assert!(mod_interp.status.success(), "{mod_interp:?}");
        assert!(mod_interp.stderr.is_empty());

        let mod_jit = run_cli(&["--baseline-jit", "--module-source", &mod_source, &mod_file]);
        assert!(mod_jit.status.success(), "{mod_jit:?}");
        assert_eq!(mod_jit.stdout, mod_interp.stdout);
        assert!(mod_jit.stderr.is_empty());

        let mod_jit_stats = run_cli(&[
            "--baseline-jit",
            "--baseline-jit-stats",
            "--module-source",
            &mod_source,
            &mod_file,
        ]);
        assert!(mod_jit_stats.status.success(), "{mod_jit_stats:?}");
        assert_eq!(mod_jit_stats.stdout, mod_interp.stdout);
        let mstats = parse_baseline_stats(&mod_jit_stats.stderr);
        assert!(stat(&mstats, "compiled") >= 1, "{mstats:?}");
        assert!(stat(&mstats, "osr") >= 1, "{mstats:?}");
    }

    #[test]
    fn cli_loaded_scripts_callbacks_handoffs_and_resumption() {
        let dir = TempDir::new("load_callbacks");
        dir.write(
            "helper.js",
            "var loadedSum = 0;
            for (var k = 0; k < 30; k++) {
                loadedSum = loadedSum + hotAdd(k, 4);
            }
            loadedSum;
            ",
        );
        dir.write("sub/step.js", "17;");
        let main_path = dir.write(
            "main.js",
            "function hotAdd(a, b) {
                return a + b;
            }
            function hotLoadDriver(loadFn, rel) {
                var prefix = 100;
                var loaded = loadFn(rel, 'caller relative');
                return prefix + loaded;
            }
            function hotPropBump(o, delta) {
                o.v = o.v + delta;
                return o.v;
            }
            function hotMapCb(x) {
                return x * 3 + 1;
            }
            function hotSortCmp(a, b) {
                return b - a;
            }
            function hotReviver(k, v) {
                if (k === '') return v;
                return v + 10;
            }
            function hotPromiseJob(v) {
                var acc = v;
                for (var i = 0; i < 610; i++) acc = acc + 1;
                return acc;
            }
            function hotTimerJob() {
                var acc = 0;
                for (var i = 0; i < 610; i++) acc = acc + i;
                return acc;
            }

            var box = { v: 0 };
            for (var i = 0; i < 55; i++) {
                hotAdd(i, 1);
                hotLoadDriver(function(s) { return s.length; }, 'sub/step.js');
                hotPropBump(box, 2);
                hotMapCb(i);
                hotSortCmp(i, i + 1);
                hotReviver('x', i);
            }

            // Loaded scripts in both directions + GC.
            var fromHelper = load('helper.js', 'caller relative');
            fullGC();
            var fromDriver = hotLoadDriver(load, 'sub/step.js');
            print('loaded', fromHelper, fromDriver, box.v);

            // Builtin callbacks: map, sort, JSON.parse reviver, getter/setter, Proxy.
            var mapped = [1, 2, 3, 4].map(hotMapCb);
            var sorted = [3, 1, 4, 2].sort(hotSortCmp);
            var parsed = JSON.parse('{\"a\":5,\"b\":7}', hotReviver);
            var backing = 9;
            var acc = {
                get v() { return backing; },
                set v(x) { backing = x * 2; }
            };
            var accRes = hotPropBump(acc, 3);
            var px = new Proxy({ v: 10 }, {
                get(t, k) { return t[k] + 1; },
                set(t, k, val) { t[k] = val + 2; return true; }
            });
            var pxRes = hotPropBump(px, 4);
            print('callbacks', mapped.join(','), sorted.join(','), parsed.a + parsed.b, accRes, pxRes);

            // Synchronous job callbacks via Promise.then and setTimeout.
            Promise.resolve(50).then(hotPromiseJob).then(function(r) {
                print('promise', r);
            });
            setTimeout(hotTimerJob, 0);
            setTimeout(function() {
                print('timer', hotTimerJob());
            }, 1);
            ",
        );

        let main_arg = main_path.to_str().unwrap();
        let run_in_dir = |args: &[&str]| {
            Command::new(CLI)
                .args(args)
                .current_dir(dir.path())
                .stdin(Stdio::null())
                .output()
                .unwrap()
        };

        let interp = run_in_dir(&[main_arg]);
        assert!(interp.status.success(), "{interp:?}");
        assert!(interp.stderr.is_empty());

        let jit = run_in_dir(&["--baseline-jit", main_arg]);
        assert!(jit.status.success(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);
        assert!(jit.stderr.is_empty());

        let jit_stats = run_in_dir(&["--baseline-jit", "--baseline-jit-stats", main_arg]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "compiled") >= 7, "{stats:?}");
        assert!(stat(&stats, "entries") >= 40, "{stats:?}");
        assert!(stat(&stats, "osr") >= 2, "{stats:?}");
        assert!(stat(&stats, "call_handoffs") >= 10, "{stats:?}");
        assert!(stat(&stats, "call_resumes") >= 10, "{stats:?}");
        assert_property_paths(&stats, 20);
        assert!(stat(&stats, "ic_misses") >= 4, "{stats:?}");
    }

    #[test]
    fn cli_exact_max_instructions_budget_parity_and_budget_exit_stats() {
        let script = "
            function bump(o, n) {
                var acc = 0;
                for (var i = 0; i < n; i++) {
                    o.v = o.v + 1;
                    acc = acc + o.v;
                }
                return acc;
            }
            var box = { v: 0 };
            print(bump(box, 900));
        ";

        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&["--baseline-jit", "--max-instructions", &b, "-e", script])
            } else {
                run_cli(&["--max-instructions", &b, "-e", script])
            }
        };

        let mut low = 1usize;
        let mut high = 200_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        assert!(min_budget > 500 && min_budget < 200_000);

        let mut checkpoints = vec![1, 5, 20, 100, min_budget / 4, min_budget / 2];
        checkpoints.extend((min_budget * 3 / 4).saturating_sub(3)..=(min_budget * 3 / 4) + 3);
        checkpoints.extend(min_budget.saturating_sub(6)..=min_budget + 2);
        checkpoints.sort_unstable();
        checkpoints.dedup();

        for budget in checkpoints {
            let interp = run_budget(false, budget);
            let jit = run_budget(true, budget);
            assert_eq!(
                jit.status.success(),
                interp.status.success(),
                "exit status mismatch at budget={budget} (min={min_budget})"
            );
            assert_eq!(
                jit.stdout, interp.stdout,
                "stdout mismatch at budget={budget} (min={min_budget})"
            );
            assert_eq!(
                jit.stderr, interp.stderr,
                "stderr mismatch (BudgetExceeded pc) at budget={budget} (min={min_budget})"
            );
        }

        // Verify --baseline-jit-stats reports budget_exits >= 1 when native OSR exhausts budget.
        let mid_budget = (min_budget * 3) / 4;
        let mid_arg = mid_budget.to_string();
        let exhausted = run_cli(&[
            "--baseline-jit",
            "--baseline-jit-stats",
            "--max-instructions",
            &mid_arg,
            "-e",
            script,
        ]);
        assert!(!exhausted.status.success(), "{exhausted:?}");
        assert!(exhausted.stdout.is_empty());
        let stderr_text = String::from_utf8_lossy(&exhausted.stderr);
        assert!(
            stderr_text.contains("BudgetExceeded"),
            "expected BudgetExceeded error: {stderr_text:?}"
        );
        let stats = parse_baseline_stats(&exhausted.stderr);
        assert!(stat(&stats, "osr") >= 1, "{stats:?}");
        assert!(stat(&stats, "budget_exits") >= 1, "{stats:?}");
    }

    #[test]
    #[ignore = "requires NATIVE_JSC pointing at a JavaScriptCore shell"]
    fn cli_baseline_jit_matches_interpreter_and_pinned_native_jsc() {
        let native_jsc = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");

        let cases: &[(&str, &str)] = &[
            (
                "native_numeric_array_reads",
                "
                function loop4(arr) { let x = 0; for (let i = 0; i < 560; i++) { x = (x + arr[i & 3] + i) & 65535; } return x; }
                function total(a) { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i]; } return s; }
                function pick(a, n) { let s = 0; for (let i = 0; i < n; i++) { const v = a[i % 6]; s += v === void 0 ? 1000 : v; } return s; }
                let arr = [7, 9, 11, 13], big = [];
                for (let i = 0; i < 100; i++) { big[i] = i * 3 - 100; }
                let t = 0;
                for (let k = 0; k < 2; k++) { t += loop4(arr) + total(big) + total(arr); }
                let mixed = [1.5, -0, 2, NaN, 0.1, 3, -4.25, 1e300, Infinity];
                let a = [1, 2, 3, 4];
                let rows = [];
                for (let k = 0; k < 3; k++) { rows.push(pick(a, 100)); a.push(k); a[1] = a[1] + 100; a.length = a.length - 1; }
                let holes = [1, , 3, 4];
                rows.push(pick(holes, 30));
                Array.prototype[1] = 50; rows.push(pick(holes, 30)); delete Array.prototype[1];
                let accessor = [1, 2, 3, 4];
                Object.defineProperty(accessor, 2, { get() { return 30; }, configurable: true });
                rows.push(pick(accessor, 30), pick([1, '2', 3, 4], 30), pick(new Uint8Array([5, 6, 7, 8]), 30));
                rows.push(pick(Object.freeze([4, 5, 6]), 30), total(Object.seal([1, 2, 3])), total(mixed), 1 / mixed[1]);
                rows.push(pick(new Proxy([1, 2, 3, 4], {}), 30), (2 in a), (9 in a));
                print('native_reads', t, rows.join());
                ",
            ),
            (
                "native_numeric_array_stores",
                "
                function bump(a, n) { for (let i = 0; i < n; i++) { a[i & 3] = a[i & 3] + i; } return a[1]; }
                function grow(a, n) { for (let i = 0; i < n; i++) { a[a.length] = i * 2; } return a.length; }
                function shrink(a, n) { for (let i = 0; i < n; i++) { a.length = a.length - 1; } return a.length; }
                function alias(a, b, n) { let s = 0; for (let i = 0; i < n; i++) { a[i & 1] = i; s += b[i & 1]; } return s; }
                let a = [1, 2, 3, 4], g = [], t = 0, rows = [];
                for (let k = 0; k < 3; k++) { t += bump(a, 120) + grow(g, 250) + shrink(g, 150) + alias(a, a, 60); }
                rows.push(a.join(), g.length, g[24], g[240], t);
                let frozen = Object.freeze([1, 2, 3, 4]), sealed = Object.seal([1, 2, 3, 4]), fixed = Object.preventExtensions([1, 2]);
                for (let k = 0; k < 1; k++) { bump(frozen, 40); bump(sealed, 40); grow(fixed, 40); shrink(sealed, 40); }
                rows.push(frozen.join(), sealed.join(), fixed.join());
                let s2 = [0.5, -0, NaN, 1e300], odd = [1, 2, 3, 4]; odd[1] = 'x'; odd[2] = {};
                for (let k = 0; k < 1; k++) { bump(s2, 40); bump(odd, 40); }
                rows.push(s2.join(), String(odd), 1 / s2[1]);
                print('native_stores', rows.join('|'));
                ",
            ),
            (
                "native_push_pop_calls",
                "
                function churn(a, n) { let s = 0; for (let i = 0; i < n; i++) { a.push(i); a.push(i + 0.5); s += a.pop(); if (a.length > 30) { a.length = 4; } } return s + a.length; }
                function drain(a) { let s = 0; while (a.length > 0) { s += a.pop(); } return s + (a.pop() === undefined ? 1 : 0); }
                function guarded(a, n) { let c = 0; for (let i = 0; i < n; i++) { try { c += a.push(i); a.pop(); } catch (e) { c += 1000; } } return c; }
                const push = Array.prototype.push, wrapped = function (v) { return push.call(this, v + 1); };
                let a = [1, 2, 3], rows = [];
                rows.push(churn(a, 600), a.length, drain(a), a.length, churn(a, 300));
                rows.push(guarded(Object.freeze([1, 2]), 20), guarded(Object.seal([1, 2]), 20), guarded(Object.preventExtensions([1, 2]), 20), guarded([1, 2], 300));
                Array.prototype.push = wrapped; rows.push(churn(a, 200), a.join()); Array.prototype.push = push;
                const own = [5, 6]; own.pop = function () { return 'own'; }; let k = 0; for (let i = 0; i < 5; i++) { k += own.pop() === 'own' ? 1 : 0; } rows.push(k, own.join(), drain(own.slice()));
                const sparse = []; sparse[30] = 1.5; rows.push(churn(sparse, 100), sparse.length);
                const mixed = [1, 'x', 3]; rows.push(churn(mixed, 100), mixed.join());
                print('native_push_pop', rows.join('|'));
                ",
            ),
            (
                "hot_arith_double_osr_and_calls",
                "
                function leaf(a, b) { return a * 3 + b - 0.5; }
                function sumLoop(n) {
                    var acc = 0;
                    for (var i = 0; i < n; i++) {
                        acc = acc + leaf(i, i + 1);
                    }
                    return acc;
                }
                function fib(n) {
                    if (n <= 1) return n;
                    return fib(n - 1) + fib(n - 2);
                }
                print('loop', sumLoop(610));
                print('fib', fib(12));
                ",
            ),
            (
                "property_ic_transitions_getters_setters_and_proxies",
                "
                function bump(o, d) { 'use strict'; o.v = o.v + d; return o.v; }
                function readChain(o) { return o.a + o.b; }
                var proto = { b: 40 };
                var obj = Object.create(proto);
                obj.a = 7;
                obj.v = 0;
                for (var i = 0; i < 65; i++) {
                    bump(obj, 2);
                    readChain(obj);
                }
                var log = '';
                var backing = 10;
                var acc = {
                    get v() { log = log + 'G' + backing + ','; return backing; },
                    set v(x) {
                        log = log + 'S' + x + ',';
                        if (x > 30) throw new RangeError('high');
                        backing = x;
                    }
                };
                var a1 = bump(acc, 5);
                var err = 'none';
                try { bump(acc, 20); } catch (e) { err = e.name + ':' + e.message; }
                var px = new Proxy({ v: 3 }, {
                    get(t, k) { return t[k] + 1; },
                    set(t, k, val) { t[k] = val + 2; return true; }
                });
                var p1 = bump(px, 4);
                var ro = { v: 1 };
                Object.freeze(ro);
                var roErr = 'none';
                try { bump(ro, 1); } catch (e) { roErr = e.name; }
                print('props', obj.v, readChain(obj), a1, err, log, p1, roErr);
                ",
            ),
            (
                "callbacks_timers_promises_and_reviver",
                "
                function dbl(x) { return x * 2 + 1; }
                function rev(k, v) { if (k === '') return v; return v + 3; }
                function job(x) {
                    var s = x;
                    for (var i = 0; i < 610; i++) s = s + 1;
                    return s;
                }
                for (var i = 0; i < 55; i++) {
                    dbl(i);
                    rev('k', i);
                }
                var mapped = [1, 2, 3, 4].map(dbl);
                var obj = JSON.parse('{\"x\":4,\"y\":9}', rev);
                print('sync', mapped.join(','), obj.x + obj.y);
                Promise.resolve(10).then(job).then(function(r) { print('micro', r); });
                setTimeout(function() { print('timer', job(20)); }, 0);
                ",
            ),
            (
                "captured_closures_mixed_property_and_outer_helpers",
                "
                function makeEngine(seed, cfg) {
                    let acc = seed;
                    const factor = 3;
                    function helper(x) { return x * factor + 1; }
                    function step(n) {
                        acc = acc + helper(n) + cfg.bias;
                        cfg.hits = cfg.hits + 1;
                        return acc + cfg.hits;
                    }
                    function loopOsr(limit) {
                        let s = 0;
                        for (let i = 0; i < limit; i++) {
                            acc = acc + 1;
                            s = s + acc + cfg.bias;
                        }
                        return s;
                    }
                    return { step: step, loopOsr: loopOsr };
                }
                function aliasedTest(a) {
                    function inc(d) { a = a + d; return a; }
                    let r = 0;
                    for (let i = 0; i < 55; i++) r = inc(2);
                    arguments[0] = 200;
                    return r + ':' + inc(5) + ':' + arguments[0];
                }
                let cfg = { bias: 4, hits: 0 };
                let eng = makeEngine(10, cfg);
                let last = 0;
                for (let i = 0; i < 55; i++) last = eng.step(2);
                let osr = eng.loopOsr(610);
                var dynG = 5;
                function readG(k) { return dynG + k; }
                for (let i = 0; i < 55; i++) readG(i);
                let g1 = readG(3);
                (0, eval)('var dynG = 42;');
                let g2 = readG(3);
                print('closures', last, osr, cfg.hits, aliasedTest(7), g1, g2);
                ",
            ),
            (
                "array_loops_holes_and_prototypes",
                "
                'use strict';
                let hooks = 0;
                function fillAndSum(arr, n) {
                    for (let i = 0; i < n; i++) arr[i] = i * 2 + 1;
                    let s = 0;
                    for (let j = 0; j < arr.length; j++) s += arr[j];
                    return s;
                }
                function readArr(arr, n) {
                    let s = 0;
                    for (let i = 0; i < n; i++) {
                        let v = arr[i];
                        if (v !== undefined) s += v;
                    }
                    return s;
                }
                let a = [];
                let r1 = fillAndSum(a, 540);
                let dense = [1, 2, 3, 4, 5, 6];
                let r2 = 0;
                for (let k = 0; k < 60; k++) r2 += readArr(dense, 6);
                let holey = [10, , 30];
                Object.defineProperty(Array.prototype, 1, {
                    configurable: true,
                    get() { hooks += 5; return 500; }
                });
                let r3 = readArr(holey, 3);
                delete Array.prototype[1];
                let caught = 0;
                try { fillAndSum(Object.freeze([1, 2]), 2); } catch (e) { caught = 1; }
                print('arrays', r1, r2, r3, hooks, caught);
                ",
            ),
            (
                "try_catch_finally_and_slow_resume",
                "
                'use strict';
                let fin = 0;
                let vof = 0;
                function slowLoop(x, n) {
                    let head = x + 3;
                    let s = 0;
                    for (let i = 0; i < n; i++) s += i;
                    return typeof head === 'string' ? head + ':' + s : head + s;
                }
                function boom(x) {
                    if (x < 0) throw x * -10;
                    return x + 1;
                }
                function guarded(o, x) {
                    let r = 0;
                    try {
                        r = boom(x) + o.k;
                    } catch (e) {
                        r = e;
                    } finally {
                        fin++;
                    }
                    return r;
                }
                let acc = 0;
                for (let i = 0; i < 60; i++) {
                    acc += slowLoop(i, 4);
                    acc += guarded({ k: 2 }, i % 4);
                }
                let rObj = slowLoop({ valueOf() { vof++; return 20; } }, 10);
                let rStr = slowLoop('z', 6);
                let rThrow = guarded({ k: 2 }, -5);
                let rGet = guarded({ get k() { throw 77; } }, 1);
                print('try_slow', acc, rObj, rStr, vof, rThrow, rGet, fin);
                ",
            ),
            (
                "call_ic_monomorphic_polymorphic_and_excluded",
                "
                'use strict';
                let calls = 0;
                let fin = 0;
                function f1(x, y) { calls++; return x + (y === undefined ? 1 : y); }
                function f2(x) { calls++; return x * 2 + 2; }
                function f3(x, y) { calls++; return this.bias + x + y; }
                function makeF4(k) {
                    let cap = k * 3;
                    return function f4(x) { calls++; return cap + x; };
                }
                function f5(x) { calls++; return x + 50; }
                function f6(x) { calls++; return x + 60; }
                function* excludedGen(x) { yield x + 100; }
                function poly4(obj, x) { return obj.invoke(x, 2); }
                function mega5(fn, x) { return fn(x); }
                function guarded(fn, x) {
                    let res = 0;
                    try {
                        let v = fn(x);
                        res = (v >= 0 || v < 0) ? v : 7;
                    } catch (e) {
                        res = 900;
                    } finally {
                        fin++;
                    }
                    return res;
                }
                let f4a = makeF4(4);
                let objs = [
                    { bias: 10, invoke: f1 },
                    { bias: 20, invoke: f2 },
                    { bias: 30, invoke: f3 },
                    { bias: 40, invoke: f4a }
                ];
                let fns5 = [f1, f2, f4a, f5, f6];
                let total = 0;
                for (let i = 0; i < 120; i++) {
                    total += poly4(objs[i % 4], i % 7);
                    total += mega5(fns5[i % 5], i % 6);
                    total += guarded((i % 2 === 0) ? f2 : f5, i % 8);
                }
                let proxyFn = new Proxy(f2, {
                    apply(target, thisArg, args) { return target.apply(thisArg, args) + 3; }
                });
                let boundFn = f2.bind(null, 9);
                total += guarded(excludedGen, 5);
                total += guarded(proxyFn, 6);
                total += guarded(boundFn, 7);
                total += guarded(123, 8);
                for (let i = 0; i < 12; i++) total += guarded((i % 2 === 0) ? f2 : f5, i);
                print('call_ic', total, calls, fin);
                ",
            ),
            (
                "construct_ic_new_target_prototype_watch_and_returns",
                "
                'use strict';
                let gets = 0;
                function Point(x, y, mode) {
                    this.x = x;
                    this.y = y;
                    this.nt = new.target;
                    if (mode === 1) return { x: x * 10, y: y * 10, tag: 0 };
                    if (mode === 2) return 42;
                }
                Point.prototype.tag = 100;
                function Sub() {}
                Sub.prototype.tag = 500;
                function make(C, x, y, mode) {
                    let o = new C(x, y, mode);
                    return o.x + o.y + (o.tag | 0);
                }
                let s = 0;
                for (let i = 0; i < 70; i++) s += make(Point, i % 5, 2, 0);
                let rObj = make(Point, 3, 4, 1);
                let rPrim = make(Point, 3, 4, 2);
                let rc = Reflect.construct(Point, [3, 4, 0], Sub);
                let rNT = rc.x + rc.y + rc.tag + (rc.nt === Sub ? 1 : 0);
                Point.prototype = { tag: 800 };
                let rMut = make(Point, 2, 3, 0) + make(Point, 4, 5, 0);
                let getterNT = Point.bind();
                Object.defineProperty(getterNT, 'prototype', {
                    configurable: true,
                    get() { gets++; return { tag: 900 }; }
                });
                let rg = Reflect.construct(Point, [1, 2, 0], getterNT);
                print('ctor_cli', s, rObj, rPrim, rNT, rMut, rg.x + rg.y + rg.tag, gets);
                ",
            ),
            (
                "varargs_spread_and_bound_call_construct_chains",
                "
                'use strict';
                let evals = 0;
                let iterCalls = 0;
                function f(a, b, c) { return this.bias + (a | 0) + (b | 0) + (c | 0); }
                function C(a, b) { this.s = (a | 0) + (b | 0); }
                C.prototype.tag = 30;
                function arg1(x) { evals++; return x + 1; }
                let fb = f.bind({ bias: 10 }, 1).bind({ bias: 99 }, 2);
                let cb = C.bind(null, 5);
                function run(fn, ctor, arr) {
                    return fn(...arr) + (new ctor(...arr)).s;
                }
                function spreadHead(fn, x, arr) {
                    return fn(arg1(x), ...arr);
                }
                let sum = 0;
                for (let i = 0; i < 70; i++) {
                    sum += run(fb, cb, [i % 5]);
                    sum += spreadHead(fb, i % 4, []);
                }
                let custom = {
                    [Symbol.iterator]() {
                        iterCalls++;
                        let done = false;
                        return { next() { if (!done) { done = true; return { value: 9, done: false }; } return { value: undefined, done: true }; } };
                    }
                };
                let rIter = spreadHead(fb, 2, custom);
                print('vb_cli', sum, rIter, evals, iterCalls);
                ",
            ),
            (
                "mixed_numeric_arg_shapes_and_two_level_inlining",
                "
                function dblLeaf(a, b = 0.5) {
                    let q = (a + b) * 0.5;
                    if (q !== q) return -0;
                    return q > 50 ? q - 2.5 : q + 1.25;
                }
                function dupLeaf(a, a) { return a === undefined ? -7 : a * 3 + 0.5; }
                function midTwo(x, y, flag) {
                    if (!flag) return dblLeaf(x);
                    return dblLeaf(x, y) + dblLeaf(y, 1.5);
                }
                function hotRun(n) {
                    let s = 0;
                    for (let i = 0; i < n; i++) {
                        let x = i + 0.25;
                        s = s + midTwo(x, i & 7, (i & 1) === 0) + dupLeaf(x) + dupLeaf(x, i, 99);
                    }
                    return s;
                }
                let sum = 0;
                for (let w = 0; w < 6; w++) sum = sum + hotRun(80);
                let nz = dblLeaf(0 / 0, 1);
                let hits = 0;
                let obj = { valueOf() { hits = hits + 1; return 2.5; } };
                let bail1 = midTwo(4, obj, true);
                let bail2 = midTwo('x', 2, true);
                print('cli_mixed2', sum, Object.is(nz, -0), bail1, bail2, hits);
                ",
            ),
            (
                "cli_diamond_monomorphic_composition_and_direct_return",
                "
                function diamond(a, b, f) {
                    let t;
                    if (f) { t = (a + b) * 0.5; } else { t = (a - b) * 0.25 + 1.5; }
                    return t + 1;
                }
                function alt(a, b) { return a - b + 7; }
                function id(a) { return a; }
                function sec(a, b) { return b; }
                function comp(f, g, n) {
                    let s = 1.5;
                    for (let i = 0; i < n; i++) s = f(g(s, i & 7, (i & 1) === 0), i & 3, true);
                    return s;
                }
                let c1 = 0;
                for (let r = 0; r < 12; r++) c1 = c1 + comp(diamond, diamond, 64);
                let c2 = comp(alt, diamond, 8);
                let ovf = diamond(2147483647, 1, true);
                print('cli_m4', c1, c2, ovf, id(9, 8, 7), sec(1));
                ",
            ),
        ];

        for (name, source) in cases {
            let native = Command::new(&native_jsc)
                .args(["-e", source])
                .stdin(Stdio::null())
                .output()
                .expect("launch native JSC");
            assert!(
                native.status.success() && native.stderr.is_empty(),
                "native JSC failed on {name}: {native:?}"
            );

            let interp = run_cli(&["-e", source]);
            assert!(
                interp.status.success() && interp.stderr.is_empty(),
                "{name}: {interp:?}"
            );

            let jit = run_cli(&["--baseline-jit", "-e", source]);
            assert!(
                jit.status.success() && jit.stderr.is_empty(),
                "{name}: {jit:?}"
            );

            let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", source]);
            assert!(jit_stats.status.success(), "{name}: {jit_stats:?}");

            assert_eq!(
                interp.stdout, native.stdout,
                "interpreter vs native on {name}"
            );
            assert_eq!(
                jit.stdout, native.stdout,
                "baseline-jit vs native on {name}"
            );
            assert_eq!(
                jit_stats.stdout, native.stdout,
                "baseline-jit-stats vs native on {name}"
            );

            let stats = parse_baseline_stats(&jit_stats.stderr);
            assert!(stat(&stats, "compiled") >= 1, "{name}: {stats:?}");
            assert!(
                stat(&stats, "entries") >= 1 || stat(&stats, "osr") >= 1,
                "{name}: {stats:?}"
            );
        }

        // Multi-file `load(..., 'caller relative')` live differential against native JSC.
        let dir = TempDir::new("native_load");
        dir.write(
            "lib.js",
            "var libOut = 0; for (var j = 0; j < 20; j++) libOut = libOut + addPair(j, 3); libOut;\n",
        );
        let main_path = dir.write(
            "main.js",
            "function addPair(a, b) { return a + b; }
            function callLoad(fn, p) { var base = 5; return base + fn(p, 'caller relative'); }
            for (var i = 0; i < 55; i++) {
                addPair(i, 1);
                callLoad(function(s) { return s.length; }, 'lib.js');
            }
            print('load', callLoad(load, 'lib.js'));
            ",
        );
        let main_arg = main_path.to_str().unwrap();

        let native = Command::new(&native_jsc)
            .arg(main_arg)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .output()
            .expect("launch native JSC on loaded script");
        assert!(
            native.status.success() && native.stderr.is_empty(),
            "{native:?}"
        );

        let interp = Command::new(CLI)
            .arg(main_arg)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let jit = Command::new(CLI)
            .args(["--baseline-jit", main_arg])
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let jit_stats = Command::new(CLI)
            .args(["--baseline-jit", "--baseline-jit-stats", main_arg])
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .output()
            .unwrap();

        assert!(interp.status.success() && interp.stderr.is_empty());
        assert!(jit.status.success() && jit.stderr.is_empty());
        assert!(jit_stats.status.success());
        assert_eq!(interp.stdout, native.stdout);
        assert_eq!(jit.stdout, native.stdout);
        assert_eq!(jit_stats.stdout, native.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "compiled") >= 2, "{stats:?}");
        assert!(stat(&stats, "call_handoffs") >= 10, "{stats:?}");
        assert!(stat(&stats, "call_resumes") >= 10, "{stats:?}");
    }

    #[test]
    fn cli_captured_closures_scope_stats_and_exact_budget_parity() {
        let script = "
            function makeAcc(seed, cfg) {
                let acc = seed;
                const mul = 2;
                function helper(x) { return x * mul + 1; }
                function step(v) {
                    acc = acc + helper(v) + cfg.bias;
                    cfg.count = cfg.count + 1;
                    return acc + cfg.count;
                }
                return step;
            }
            let cfg = { bias: 3, count: 0 };
            let fns = [];
            for (let k = 0; k < 6; k++) fns.push(makeAcc(k * 5, cfg));
            let sum = 0;
            for (let i = 0; i < 80; i++) sum = sum + fns[i % 6](2);

            let other = createGlobalObject();
            let cross = other.Function('fn', 'return fn(3) + fn(4);')(fns[0]);
            print('cli_scope', sum, cfg.count, cross);
        ";

        let interp = run_cli(&["-e", script]);
        assert!(
            interp.status.success() && interp.stderr.is_empty(),
            "{interp:?}"
        );

        let jit = run_cli(&["--baseline-jit", "-e", script]);
        assert!(jit.status.success() && jit.stderr.is_empty(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);

        let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", script]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "compiled") >= 2, "{stats:?}");
        assert!(stat(&stats, "scope_handoffs") >= 100, "{stats:?}");
        assert!(stat(&stats, "scope_resumes") >= 100, "{stats:?}");
        assert!(stat(&stats, "scope_hits") >= 50, "{stats:?}");
        assert!(stat(&stats, "scope_misses") >= 10, "{stats:?}");
        assert!(stat(&stats, "scope_invalidations") >= 1, "{stats:?}");
        assert!(stat(&stats, "ic_hits") >= 50, "{stats:?}");
        assert!(stat(&stats, "call_handoffs") >= 20, "{stats:?}");

        // Exact CLI `--max-instructions` sweep on a hot OSR closure with outer helper + property IC.
        let budget_script = "
            function makeLoop(seed, cfg) {
                let acc = seed;
                function helper(x) { return x + 2; }
                return function run(n) {
                    let s = 0;
                    for (let i = 0; i < n; i++) {
                        acc = acc + helper(1) + cfg.step;
                        s = s + acc;
                    }
                    return s;
                };
            }
            let r = makeLoop(1, { step: 3 });
            print(r(600));
        ";
        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&[
                    "--baseline-jit",
                    "--max-instructions",
                    &b,
                    "-e",
                    budget_script,
                ])
            } else {
                run_cli(&["--max-instructions", &b, "-e", budget_script])
            }
        };
        let mut low = 1usize;
        let mut high = 300_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        let mut checkpoints = vec![1, 10, 50, min_budget / 2, (min_budget * 3) / 4];
        checkpoints.extend(min_budget.saturating_sub(5)..=min_budget + 1);
        checkpoints.sort_unstable();
        checkpoints.dedup();
        for budget in checkpoints {
            let i_out = run_budget(false, budget);
            let j_out = run_budget(true, budget);
            assert_eq!(
                j_out.status.success(),
                i_out.status.success(),
                "budget={budget}"
            );
            assert_eq!(j_out.stdout, i_out.stdout, "budget={budget}");
            assert_eq!(j_out.stderr, i_out.stderr, "budget={budget}");
        }
    }

    #[test]
    fn cli_array_loops_try_catch_jettison_stats_and_exact_budget_parity() {
        let script = "
            'use strict';
            let fin = 0;
            function fillAndRead(arr, n) {
                for (let i = 0; i < n; i++) arr[i] = i + 2;
                let s = 0;
                for (let j = 0; j < arr.length; j++) s += arr[j];
                return s;
            }
            function polyAdd(a, b) {
                let r = a + b;
                return r;
            }
            function guarded(o, x) {
                let out = 0;
                try {
                    if (x < 0) throw 42;
                    out = o.k + x;
                } catch (e) {
                    out = e;
                } finally {
                    fin++;
                }
                return out;
            }
            let a = [];
            let r1 = fillAndRead(a, 540);
            let r2 = 0;
            for (let i = 0; i < 60; i++) {
                r2 += polyAdd(i, 3);
                r2 += guarded({ k: 5 }, i % 4);
            }
            let s3 = 0;
            for (let i = 0; i < 150; i++) s3 += polyAdd('p', i).length;
            let caught = guarded({ k: 5 }, -1) + guarded({ get k() { throw 99; } }, 1);
            let freezeCaught = 0;
            try { fillAndRead(Object.freeze([1, 2]), 2); } catch (e) { freezeCaught = 1; }
            print('cli_loop_trans', r1, r2, s3, caught, freezeCaught, fin);
        ";

        let interp = run_cli(&["-e", script]);
        assert!(
            interp.status.success() && interp.stderr.is_empty(),
            "{interp:?}"
        );

        let jit = run_cli(&["--baseline-jit", "-e", script]);
        assert!(jit.status.success() && jit.stderr.is_empty(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);

        let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", script]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "compiled") >= 3, "{stats:?}");
        assert!(stat(&stats, "osr") >= 1, "{stats:?}");
        assert!(
            stat(&stats, "array_hits")
                + stat(&stats, "array_native_gets")
                + stat(&stats, "array_native_lengths")
                >= 100,
            "{stats:?}"
        );
        assert!(stat(&stats, "array_invalidations") >= 1, "{stats:?}");
        assert!(stat(&stats, "slow_resumes") >= 10, "{stats:?}");
        assert!(stat(&stats, "abrupt") >= 2, "{stats:?}");
        assert!(stat(&stats, "jettisons") >= 3, "{stats:?}");
        assert!(stat(&stats, "recompilations") >= 2, "{stats:?}");

        // Exact CLI `--max-instructions` sweep on dense array loop + try/catch/finally.
        let budget_script = "
            function work(arr) {
                let s = 0;
                for (let i = 0; i < arr.length; i++) {
                    try {
                        arr[i] = arr[i] + 1;
                        s += arr[i];
                    } catch (e) {
                        s += 100;
                    }
                }
                return s;
            }
            let arr = [];
            for (let i = 0; i < 20; i++) arr[i] = i;
            let acc = 0;
            for (let r = 0; r < 14; r++) acc += work(arr);
            print(acc);
        ";
        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&[
                    "--baseline-jit",
                    "--max-instructions",
                    &b,
                    "-e",
                    budget_script,
                ])
            } else {
                run_cli(&["--max-instructions", &b, "-e", budget_script])
            }
        };
        let mut low = 1usize;
        let mut high = 300_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        let mut checkpoints = vec![1, 10, 50, min_budget / 2, (min_budget * 3) / 4];
        checkpoints.extend(min_budget.saturating_sub(5)..=min_budget + 1);
        checkpoints.sort_unstable();
        checkpoints.dedup();
        for budget in checkpoints {
            let i_out = run_budget(false, budget);
            let j_out = run_budget(true, budget);
            assert_eq!(
                j_out.status.success(),
                i_out.status.success(),
                "budget={budget}"
            );
            assert_eq!(j_out.stdout, i_out.stdout, "budget={budget}");
            assert_eq!(j_out.stderr, i_out.stderr, "budget={budget}");
        }
    }

    #[test]
    fn cli_call_ic_monomorphic_polymorphic_stats_and_exact_budget_parity() {
        let script = "
            'use strict';
            let calls = 0;
            function f1(x, y) { calls++; return x + (y === undefined ? 1 : y); }
            function f2(x) { calls++; return x * 2 + 2; }
            function f3(x, y) { calls++; return this.bias + x + y; }
            function makeF4(k) {
                let cap = k * 3;
                return function f4(x) { calls++; return cap + x; };
            }
            function f5(x) { calls++; return x + 50; }
            function f6(x) { calls++; return x + 60; }
            function* excludedGen(x) { yield x + 100; }
            function mono(x) { return f2(x) + f1(x); }
            function poly4(obj, x) { return obj.invoke(x, 2); }
            function mega5(fn, x) { return fn(x); }
            function guarded(fn, x) {
                let res = 0;
                try {
                    let v = fn(x);
                    res = (v >= 0 || v < 0) ? v : 7;
                } catch (e) {
                    res = 900;
                } finally {
                    res += 1;
                }
                return res;
            }
            let f4a = makeF4(4);
            let objs = [
                { bias: 10, invoke: f1 },
                { bias: 20, invoke: f2 },
                { bias: 30, invoke: f3 },
                { bias: 40, invoke: f4a }
            ];
            let fns5 = [f1, f2, f4a, f5, f6];
            let total = 0;
            for (let i = 0; i < 120; i++) {
                total += mono(i % 7);
                total += poly4(objs[i % 4], i % 7);
                total += mega5(fns5[i % 5], i % 6);
                total += guarded((i % 2 === 0) ? f2 : f5, i % 8);
            }
            let proxyFn = new Proxy(f2, {
                apply(target, thisArg, args) { return target.apply(thisArg, args) + 3; }
            });
            total += guarded(excludedGen, 5);
            total += guarded(proxyFn, 6);
            total += guarded(f2.bind(null, 9), 7);
            total += guarded(123, 8);
            print('cli_call_ic', total, calls);
        ";

        let interp = run_cli(&["-e", script]);
        assert!(
            interp.status.success() && interp.stderr.is_empty(),
            "{interp:?}"
        );

        let jit = run_cli(&["--baseline-jit", "-e", script]);
        assert!(jit.status.success() && jit.stderr.is_empty(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);

        let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", script]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "call_ic_hits") >= 200, "{stats:?}");
        assert!(stat(&stats, "call_ic_poly_hits") >= 100, "{stats:?}");
        assert!(stat(&stats, "call_ic_misses") >= 10, "{stats:?}");
        assert!(stat(&stats, "call_ic_invalidations") >= 2, "{stats:?}");

        // Exact CLI `--max-instructions` sweep on polymorphic + recursive + try/catch calls.
        let budget_script = "
            function a(x) { return x + 1; }
            function b(x) { return x * 2; }
            function c(x) { if (x === 3) throw 19; return x + 5; }
            function d(x) { return x + 7; }
            function fib(n) { return n <= 1 ? n : fib(n - 1) + fib(n - 2); }
            function run(fns, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    try { s += fns[i % 4](i % 5); } catch (e) { s += e; }
                }
                return s;
            }
            let fns = [a, b, c, d];
            let acc = 0;
            for (let r = 0; r < 30; r++) acc += run(fns, 10);
            print(acc + fib(8));
        ";
        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&[
                    "--baseline-jit",
                    "--max-instructions",
                    &b,
                    "-e",
                    budget_script,
                ])
            } else {
                run_cli(&["--max-instructions", &b, "-e", budget_script])
            }
        };
        let mut low = 1usize;
        let mut high = 300_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        let mut checkpoints = vec![1, 10, 50, min_budget / 2, (min_budget * 3) / 4];
        checkpoints.extend(min_budget.saturating_sub(5)..=min_budget + 1);
        checkpoints.sort_unstable();
        checkpoints.dedup();
        for budget in checkpoints {
            let i_out = run_budget(false, budget);
            let j_out = run_budget(true, budget);
            assert_eq!(
                j_out.status.success(),
                i_out.status.success(),
                "budget={budget}"
            );
            assert_eq!(j_out.stdout, i_out.stdout, "budget={budget}");
            assert_eq!(j_out.stderr, i_out.stderr, "budget={budget}");
        }
    }

    #[test]
    fn cli_construct_varargs_bound_stats_and_exact_budget_parity() {
        let script = "
            'use strict';
            function compute(a, b, c) { return this.bias + (a | 0) + (b | 0) + (c | 0); }
            function Point(a, b) {
                this.s = (a | 0) + (b | 0);
                if (b === -1) return { s: 777, tag: 0 };
            }
            Point.prototype.tag = 40;
            let fb = compute.bind({ bias: 10 }, 1).bind({ bias: 99 }, 2);
            let cb = Point.bind(null, 5);
            function drive(fn, ctor, arr) {
                let r = fn(...arr);
                let o = new ctor(...arr);
                return r + o.s + o.tag;
            }
            let total = 0;
            for (let i = 0; i < 80; i++) {
                total += drive(fb, cb, [i % 6]);
            }
            Point.prototype = { tag: 800 };
            total += drive(fb, cb, [3]);
            total += drive(fb, cb, [4]);
            total += drive(fb, cb, [-1]);
            total += compute.apply({ bias: 10 }, [1, , 3]);
            print('cli_cvb', total);
        ";

        let interp = run_cli(&["-e", script]);
        assert!(
            interp.status.success() && interp.stderr.is_empty(),
            "{interp:?}"
        );

        let jit = run_cli(&["--baseline-jit", "-e", script]);
        assert!(jit.status.success() && jit.stderr.is_empty(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);

        let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", script]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "construct_ic_hits") >= 40, "{stats:?}");
        assert!(stat(&stats, "construct_ic_invalidations") >= 1, "{stats:?}");
        assert!(stat(&stats, "varargs_hits") >= 80, "{stats:?}");
        assert!(stat(&stats, "bound_hits") >= 80, "{stats:?}");

        // Exact CLI `--max-instructions` sweep on construct + spread + chained bound calls.
        let budget_script = "
            function f(a, b, c) { return this.k + (a | 0) + (b | 0) + (c | 0); }
            function C(a, b) { this.v = (a | 0) + (b | 0); if (b === 3) throw 17; }
            let fb = f.bind({ k: 5 }, 1).bind({ k: 99 }, 2);
            let cb = C.bind(null, 10);
            function step(arr, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    try {
                        s += fb(...arr);
                        s += (new cb(i % 4)).v;
                    } catch (e) {
                        s += e;
                    }
                }
                return s;
            }
            let arr = [3];
            let acc = 0;
            for (let r = 0; r < 14; r++) acc += step(arr, 10);
            print(acc);
        ";
        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&[
                    "--baseline-jit",
                    "--max-instructions",
                    &b,
                    "-e",
                    budget_script,
                ])
            } else {
                run_cli(&["--max-instructions", &b, "-e", budget_script])
            }
        };
        let mut low = 1usize;
        let mut high = 300_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        let mut checkpoints = vec![1, 10, 50, min_budget / 2, (min_budget * 3) / 4];
        checkpoints.extend(min_budget.saturating_sub(5)..=min_budget + 1);
        checkpoints.sort_unstable();
        checkpoints.dedup();
        for budget in checkpoints {
            let i_out = run_budget(false, budget);
            let j_out = run_budget(true, budget);
            assert_eq!(
                j_out.status.success(),
                i_out.status.success(),
                "budget={budget}"
            );
            assert_eq!(j_out.stdout, i_out.stdout, "budget={budget}");
            assert_eq!(j_out.stderr, i_out.stderr, "budget={budget}");
        }
    }

    #[test]
    fn cli_call_chaining_and_scalar_inlining_stats_and_exact_budget_parity() {
        let script = "
            function g(a, b) { return (a + b) & 65535; }
            function f(x) {
                for (var i = 0; i < 128; i++) x = g(x, i);
                return x;
            }
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            function leaf(v, bad) {
                if (bad) throw new RangeError('deopt:' + v);
                return v + 3;
            }
            function mid(v, bad) { return leaf(v, bad) + 1; }

            var x = 0;
            for (var w = 0; w < 8; w++) x = f(x);
            x = 0;
            for (var r = 0; r < 32; r++) x = f(x);
            var rFib = fib(13);
            var warm = 0;
            for (var j = 0; j < 60; j++) warm = warm + mid(j, false);
            var slow = mid('s:', false);
            var msg = '';
            try { mid(5, true); } catch (e) { msg = e.name + ':' + e.message; }
            print('chain_inline', x, rFib, warm, slow, msg);
        ";

        let interp = run_cli(&["-e", script]);
        assert!(
            interp.status.success() && interp.stderr.is_empty(),
            "{interp:?}"
        );
        let jit = run_cli(&["--baseline-jit", "-e", script]);
        assert!(jit.status.success() && jit.stderr.is_empty(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);

        let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", script]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(stat(&stats, "inlined_calls") >= 4096, "{stats:?}");
        assert!(stat(&stats, "chain_entries") >= 500, "{stats:?}");
        assert!(stat(&stats, "chain_returns") >= 500, "{stats:?}");
        assert!(stat(&stats, "chain_deopts") >= 2, "{stats:?}");

        // Exact CLI `--max-instructions` sweep over inlined leaf + direct-chained recursion.
        let budget_script = "
            function g(a, b) { return (a + b) & 255; }
            function f(x) {
                for (var i = 0; i < 64; i++) x = g(x, i);
                return x;
            }
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            var acc = 0;
            for (var r = 0; r < 10; r++) acc = f(acc);
            print(acc + fib(10));
        ";
        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&[
                    "--baseline-jit",
                    "--max-instructions",
                    &b,
                    "-e",
                    budget_script,
                ])
            } else {
                run_cli(&["--max-instructions", &b, "-e", budget_script])
            }
        };
        let mut low = 1usize;
        let mut high = 200_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        let mut checkpoints = vec![1, 10, 50, min_budget / 2, (min_budget * 3) / 4];
        checkpoints.extend(min_budget.saturating_sub(6)..=min_budget + 1);
        checkpoints.sort_unstable();
        checkpoints.dedup();
        for budget in checkpoints {
            let i_out = run_budget(false, budget);
            let j_out = run_budget(true, budget);
            assert_eq!(
                j_out.status.success(),
                i_out.status.success(),
                "budget={budget}"
            );
            assert_eq!(j_out.stdout, i_out.stdout, "budget={budget}");
            assert_eq!(j_out.stderr, i_out.stderr, "budget={budget}");
        }
    }

    #[test]
    fn cli_mixed_numeric_arg_shapes_and_two_level_inlining_parity() {
        let script = "
            function leaf(a, b) { return ((a + b) & 65535) + 1; }
            function mid(x, y) { return leaf(x, y) + leaf(y, 3); }
            function outerTwo(x) {
                for (let i = 0; i < 128; i++) x = mid(x, i);
                return x;
            }
            function dblLeaf(a, b = 0.5) {
                let q = (a + b) * 0.5;
                if (q !== q) return -0;
                return q > 50 ? q - 2.5 : q + 1.25;
            }
            function dupLeaf(a, a) { return a === undefined ? -7 : a * 3 + 0.5; }
            function hotMixed(n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    s = s + dblLeaf(i + 0.25, i & 3) + dupLeaf(i) + dupLeaf(i, i + 1, 99);
                }
                return s;
            }
            let x = 0;
            for (let w = 0; w < 6; w++) x = outerTwo(x);
            x = 0;
            for (let r = 0; r < 32; r++) x = outerTwo(x);
            let m = 0;
            for (let w = 0; w < 6; w++) m = m + hotMixed(80);
            let hits = 0;
            let obj = { valueOf() { hits = hits + 1; return 2.5; } };
            let b1 = dblLeaf(obj, 1.5);
            let b2 = dblLeaf('7', 1.5);
            let nz = Object.is(dblLeaf(0 / 0, 1), -0);
            print('cli_inliner', x, m, b1, b2, nz, hits);
        ";

        let interp = run_cli(&["-e", script]);
        assert!(
            interp.status.success() && interp.stderr.is_empty(),
            "{interp:?}"
        );
        let jit = run_cli(&["--baseline-jit", "-e", script]);
        assert!(jit.status.success() && jit.stderr.is_empty(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);

        let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", script]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(
            stat(&stats, "inlined_calls") >= 12_288,
            "expected >=12288 two-level + mixed inlined calls: {stats:?}"
        );

        // Forced low-fuel CLI `--max-instructions` sweep over mixed double + two-level inlining.
        let low_fuel_script = "
            function lf(a, b = 0.5) { return (a + b) * 0.5; }
            function md(x, y, flag) { return flag ? lf(x, y) + lf(y, 1.5) : lf(x); }
            function run(n) {
                let s = 0;
                for (let i = 0; i < n; i++) s = s + md(i, i & 3, (i & 1) === 0);
                return s;
            }
            let total = 0;
            for (let r = 0; r < 8; r++) total = total + run(45);
            print(total);
        ";
        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&[
                    "--baseline-jit",
                    "--max-instructions",
                    &b,
                    "-e",
                    low_fuel_script,
                ])
            } else {
                run_cli(&["--max-instructions", &b, "-e", low_fuel_script])
            }
        };
        let mut low = 1usize;
        let mut high = 200_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        let mut checkpoints = vec![1, 10, 50, min_budget / 2, (min_budget * 3) / 4];
        checkpoints.extend(min_budget.saturating_sub(6)..=min_budget + 1);
        checkpoints.sort_unstable();
        checkpoints.dedup();
        for budget in checkpoints {
            let i_out = run_budget(false, budget);
            let j_out = run_budget(true, budget);
            assert_eq!(
                j_out.status.success(),
                i_out.status.success(),
                "budget={budget}"
            );
            assert_eq!(j_out.stdout, i_out.stdout, "budget={budget}");
            assert_eq!(j_out.stderr, i_out.stderr, "budget={budget}");
        }
    }

    #[test]
    fn cli_diamond_monomorphic_composition_and_direct_return_parity() {
        let script = "
            function diamond(a, b, flag) {
                let t;
                if (flag) { t = (a + b) * 0.5; } else { t = (a - b) * 0.25 + 1.5; }
                return t + 1;
            }
            function alt(a, b) { return a - b + 7; }
            function id(a) { return a; }
            function sec(a, b) { return b; }
            function comp(f, g, n) {
                let s = 1.5;
                for (let i = 0; i < n; i++) s = f(g(s, i & 7, (i & 1) === 0), i & 3, true);
                return s;
            }
            let c1 = 0;
            for (let r = 0; r < 14; r++) c1 = c1 + comp(diamond, diamond, 64);
            let c2 = comp(alt, diamond, 8);
            let ovf = diamond(2147483647, 1, true);
            let nanFlag = diamond(NaN, 1, true);
            print('cli_m4_comp', c1, c2, ovf, nanFlag !== nanFlag, id(42, 1, 2), sec(1));
        ";

        let interp = run_cli(&["-e", script]);
        assert!(
            interp.status.success() && interp.stderr.is_empty(),
            "{interp:?}"
        );
        let jit = run_cli(&["--baseline-jit", "-e", script]);
        assert!(jit.status.success() && jit.stderr.is_empty(), "{jit:?}");
        assert_eq!(jit.stdout, interp.stdout);

        let jit_stats = run_cli(&["--baseline-jit", "--baseline-jit-stats", "-e", script]);
        assert!(jit_stats.status.success(), "{jit_stats:?}");
        assert_eq!(jit_stats.stdout, interp.stdout);
        let stats = parse_baseline_stats(&jit_stats.stderr);
        assert!(
            stat(&stats, "inlined_calls") >= 600,
            "expected guarded monomorphic composition inlined calls: {stats:?}"
        );

        let low_fuel_script = "
            function d(a, b, f) { let t; if (f) { t = a + b; } else { t = a - b + 1.5; } return t * 0.5; }
            function comp(f, g, n) { let s = 0; for (let i = 0; i < n; i++) s = f(g(s, i & 3, (i & 1) === 0), 1, true); return s; }
            let acc = 0;
            for (let r = 0; r < 8; r++) acc = acc + comp(d, d, 32);
            print(acc);
        ";
        let run_budget = |jit: bool, budget: usize| -> Output {
            let b = budget.to_string();
            if jit {
                run_cli(&[
                    "--baseline-jit",
                    "--max-instructions",
                    &b,
                    "-e",
                    low_fuel_script,
                ])
            } else {
                run_cli(&["--max-instructions", &b, "-e", low_fuel_script])
            }
        };
        let mut low = 1usize;
        let mut high = 200_000usize;
        assert!(run_budget(false, high).status.success());
        while high - low > 1 {
            let mid = (low + high) / 2;
            if run_budget(false, mid).status.success() {
                high = mid;
            } else {
                low = mid;
            }
        }
        let min_budget = high;
        let mut checkpoints = vec![1, 10, 50, min_budget / 2, (min_budget * 3) / 4];
        checkpoints.extend(min_budget.saturating_sub(6)..=min_budget + 1);
        checkpoints.sort_unstable();
        checkpoints.dedup();
        for budget in checkpoints {
            let i_out = run_budget(false, budget);
            let j_out = run_budget(true, budget);
            assert_eq!(
                j_out.status.success(),
                i_out.status.success(),
                "budget={budget}"
            );
            assert_eq!(j_out.stdout, i_out.stdout, "budget={budget}");
            assert_eq!(j_out.stderr, i_out.stderr, "budget={budget}");
        }
    }
}
