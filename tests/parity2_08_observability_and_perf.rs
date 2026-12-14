// SPDX-License-Identifier: BSD-3-Clause
//! Task 08-3: debugger/inspector events, stack locations, profiler attribution,
//! offline JSONL observability, repeated-frame register pool root safety, and
//! pinned C++ JSC parity (positive and negative controls).

use jsc_rs::{
    compiler,
    observability::{DebugHook, Event, ObservabilityConfig, ObservabilityScope},
};
use std::process::Command;

fn run_script_with_url(source: &str, url: &str) -> Result<String, jsc_rs::interpreter::Error> {
    let units: Vec<u16> = source.encode_utf16().collect();
    let mut script = compiler::compile(&units).expect("compile script");
    script.set_source_url(url);
    let mut out = String::new();
    script.execute_value_with_output(2_000_000, |args| {
        let line: Vec<_> = args.iter().map(|v| v.try_display(256).unwrap()).collect();
        out.push_str(&line.join(" "));
        out.push('\n');
    })?;
    Ok(out)
}

#[test]
fn debugger_events_and_stack_locations_positive_and_negative_controls() {
    let source = "\
function inner(x) {
    debugger;
    try {
        throw new RangeError('boom:' + x);
    } catch (e) {
        return e.message;
    }
}
function outer(v) {
    return inner(v + 1);
}
debugger;
print(outer(41));
";

    // Negative control: without ObservabilityScope, debugger has no effect and output is clean.
    let plain = run_script_with_url(source, "app/debug_target.js").expect("plain run");
    assert_eq!(plain, "boom:42\n");

    // Positive control: ObservabilityScope captures exact Debugger + Exception locations & depths.
    let scope = ObservabilityScope::enter(ObservabilityConfig::default());
    let observed = run_script_with_url(source, "app/debug_target.js").expect("observed run");
    let report = scope.finish();
    assert_eq!(observed, plain);

    assert_eq!(report.debugger_hits, 2);
    assert_eq!(report.exception_events, 1);
    assert_eq!(report.dropped_events, 0);

    let debug_events: Vec<_> = report
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Debugger {
                hook,
                depth,
                location,
            } => Some((*hook, *depth, location.as_ref())),
            _ => None,
        })
        .collect();
    assert_eq!(debug_events.len(), 2);

    // First hit: top-level `debugger;` at line 12, depth 1.
    let (h0, d0, loc0) = debug_events[0];
    assert_eq!(h0, DebugHook::DidReachDebuggerStatement);
    assert_eq!(d0, 1);
    let loc0 = loc0.expect("top-level debugger location");
    assert_eq!(loc0.source_url, "app/debug_target.js");
    assert_eq!(loc0.line, 12);
    assert_eq!(loc0.column, 1);
    assert_eq!(loc0.function, "global code");

    // Second hit: inside `inner` (called from `outer` from global) at line 2, depth 3.
    let (h1, d1, loc1) = debug_events[1];
    assert_eq!(h1, DebugHook::DidReachDebuggerStatement);
    assert_eq!(d1, 3);
    let loc1 = loc1.expect("inner debugger location");
    assert_eq!(loc1.source_url, "app/debug_target.js");
    assert_eq!(loc1.line, 2);
    assert_eq!(loc1.column, 5);
    assert_eq!(loc1.function, "inner");

    // Caught exception event inside `inner` at line 4.
    let exc = report
        .events
        .iter()
        .find_map(|e| match e {
            Event::Exception {
                caught,
                depth,
                description,
                location,
            } => Some((*caught, *depth, description.as_str(), location.as_ref())),
            _ => None,
        })
        .expect("expected caught exception event");
    assert!(exc.0, "expected caught=true");
    assert_eq!(exc.1, 3);
    assert!(exc.2.contains("RangeError: boom:42"), "got {}", exc.2);
    let exc_loc = exc.3.expect("exception location");
    assert_eq!(exc_loc.source_url, "app/debug_target.js");
    assert_eq!(exc_loc.line, 4);
    assert_eq!(exc_loc.function, "inner");
}

#[test]
fn offline_observability_jsonl_and_repeated_frame_pool_root_safety() {
    let script = r#"
function touch(obj, n) {
    return obj.v + n;
}
function runRepeatedCalls() {
    let sum = 0;
    let wr;
    (function() {
        let temp = { v: 7 };
        wr = new WeakRef(temp);
        for (let i = 0; i < 500; i++) {
            sum += touch(temp, i & 3);
        }
    })();
    releaseWeakRefs();
    edenGC();
    fullGC();
    return sum + ":" + (wr.deref() === undefined);
}
debugger;
Promise.resolve(10)
    .then(x => {
        debugger;
        try { throw new TypeError("micro-err"); } catch (e) { return x + e.name.length; }
    })
    .then(v => print("result=" + runRepeatedCalls() + " job=" + v));
"#;

    // Negative control: plain shell run without --observe-out produces 0 stderr bytes.
    let plain = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .expect("run plain jsc");
    assert!(plain.status.success(), "plain failed: {plain:?}");
    assert!(plain.stderr.is_empty(), "plain stderr must be empty");
    let expected_stdout = "result=4250:true job=19\n";
    assert_eq!(String::from_utf8_lossy(&plain.stdout), expected_stdout);

    // Negative control: empty --observe-out path rejected with non-zero status.
    let bad_flag = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["--observe-out=", "-e", "1"])
        .output()
        .expect("run invalid --observe-out");
    assert!(!bad_flag.status.success());

    // Positive control: --observe-out=PATH writes valid offline JSONL without altering stdout.
    let out_path =
        std::env::temp_dir().join(format!("parity2_08_observe_{}.jsonl", std::process::id()));
    let _ = std::fs::remove_file(&out_path);
    let observed = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args([
            &format!("--observe-out={}", out_path.display()),
            "-e",
            script,
        ])
        .output()
        .expect("run --observe-out jsc");
    assert!(observed.status.success(), "observed failed: {observed:?}");
    assert_eq!(observed.stdout, plain.stdout);
    assert!(
        observed.stderr.is_empty(),
        "writing to file path must keep stderr empty, got: {}",
        String::from_utf8_lossy(&observed.stderr)
    );

    let jsonl = std::fs::read_to_string(&out_path).expect("read jsonl output");
    let _ = std::fs::remove_file(&out_path);
    let lines: Vec<&str> = jsonl.lines().collect();
    assert!(lines.len() >= 6, "expected multiple JSONL events:\n{jsonl}");
    assert!(lines.iter().any(|l| l.contains("\"kind\":\"debugger\"")));
    assert!(
        lines
            .iter()
            .any(|l| l.contains("\"kind\":\"exception\"") && l.contains("\"caught\":true"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("\"kind\":\"gc\"") && l.contains("\"scope\":\"eden\""))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("\"kind\":\"gc\"") && l.contains("\"scope\":\"full\""))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("\"kind\":\"gc\"") && l.contains("\"weak_refs_cleared\":1"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("\"kind\":\"job\"") && l.contains("\"job_kind\":\"reaction\""))
    );
    let summary = lines.last().expect("summary line");
    assert!(summary.contains("\"kind\":\"summary\""));
    assert!(summary.contains("\"debugger_hits\":2"));
    assert!(summary.contains("\"exception_events\":1"));
    assert!(summary.contains("\"dropped_events\":0"));
    assert!(summary.contains("\"stale_edges\":0"));
    assert!(summary.contains("\"weak_refs_cleared\":1"));
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn profiler_attribution_distinguishes_hot_and_cold_functions_with_controls() {
    let script = r#"
function hot(n) {
    let s = 0;
    for (let i = 0; i < n; i++) s = (s + i) | 0;
    return s;
}
function cold(x) {
    return x + 1;
}
print(hot(20000) + cold(41));
"#;

    // Negative control: --baseline-profile without --baseline-report is rejected.
    let bad = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["--baseline-jit", "--baseline-profile", "-e", script])
        .output()
        .expect("run invalid profile flag");
    assert!(!bad.status.success());

    // Negative control: --baseline-report without --baseline-profile keeps profiler off.
    let no_profile = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["--baseline-jit", "--baseline-report", "-e", script])
        .output()
        .expect("run baseline report without profile");
    assert!(no_profile.status.success());
    let no_profile_err = String::from_utf8_lossy(&no_profile.stderr);
    assert!(
        no_profile_err.contains("tier-report ") && !no_profile_err.contains("tier-profile "),
        "unexpected profile lines when disabled:\n{no_profile_err}"
    );

    // Positive control: --baseline-report --baseline-profile attributes hot vs cold functions.
    let profiled = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args([
            "--baseline-jit",
            "--baseline-report",
            "--baseline-profile",
            "-e",
            script,
        ])
        .output()
        .expect("run baseline report with profile");
    assert!(profiled.status.success(), "profiled failed: {profiled:?}");
    assert_eq!(profiled.stdout, no_profile.stdout);
    assert_eq!(String::from_utf8_lossy(&profiled.stdout), "199990042\n");
    let stderr = String::from_utf8_lossy(&profiled.stderr);
    assert!(
        stderr.contains("tier-report ")
            && stderr.contains("tier fn0 name=hot status=baseline compiles=1")
            && stderr.contains("tier-profile fn0 ")
            && stderr.contains("tier fn1 name=cold status=interpreter compiles=0")
            && stderr.contains("tier-profile fn1 "),
        "expected per-function baseline profiler attribution:\n{stderr}"
    );
    assert!(
        stderr.contains("osr=1")
            && stderr.contains("code_bytes=")
            && stderr.contains("compile_nanos="),
        "expected attribution counters in report:\n{stderr}"
    );
}

const STACK_LOCATION_CASES: &[(&str, &str)] = &[(
    // Nested named/anonymous stack locations + debugger no-op + negative stackTraceLimit=0 control.
    r#"
function leaf() {
    debugger;
    return new Error("loc-test").stack;
}
function middle() {
    return leaf();
}
const s1 = middle().split("\n").map(l => l.replace(/@.*/, "@LOC")).join("|");
const origLimit = Error.stackTraceLimit;
Error.stackTraceLimit = 0;
const s0 = middle();
Error.stackTraceLimit = origLimit;
print("frames=" + s1);
print("limit0=" + (s0 === undefined));
"#,
    "frames=leaf@LOC|middle@LOC|global code@LOC\nlimit0=true\n",
)];

#[test]
fn stack_locations_and_limit_negative_control_pass() {
    for &(source, expected) in STACK_LOCATION_CASES {
        let out = run_script_with_url(source, "stack_test.js").expect("run stack location case");
        assert_eq!(out, expected, "{source}");
    }
}

#[test]
#[ignore = "requires bounded NATIVE_JSC"]
fn native_parity_for_stack_locations_and_debugger_noop() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    for &(source, expected) in STACK_LOCATION_CASES {
        let out = Command::new(&native)
            .args(["-e", source])
            .output()
            .expect("run native jsc");
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
        assert_eq!(
            run_script_with_url(source, "stack_test.js").unwrap(),
            expected
        );
    }
}
