// SPDX-License-Identifier: BSD-3-Clause
//! The shell's `setTimeout(callback, delay)`: a function of each shell global
//! that queues a task of the event loop and returns `undefined`.
//!
//! The callback must be a function the native shell takes for a `JSFunction`,
//! or `setTimeout` throws a TypeError. Only a number is a delay, any other
//! value is none, and a negative one is none either. A task runs once the
//! script and the microtasks it queued have run, and the microtasks that it
//! queues drain before the next task. Timers that are due at the same time run
//! in the order they were queued. Time is virtual: no task waits, and a task
//! takes no time. `drainMicrotasks` never runs a timer.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test shell_timers -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! What the fixtures leave out stops with an explicit unsupported error, and
//! the tests below pin each of those.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it. A script is a
/// preamble of definitions and one `show(...)` call per line. Each call runs in
/// a process of its own after the preamble, since several of them replace a
/// prototype method that cannot be put back, and the outputs are joined.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "order",
        include_str!("shell_timers/order.js"),
        include_str!("shell_timers/order.txt"),
    ),
    (
        "validation",
        include_str!("shell_timers/validation.js"),
        include_str!("shell_timers/validation.txt"),
    ),
    (
        "realms",
        include_str!("shell_timers/realms.js"),
        include_str!("shell_timers/realms.txt"),
    ),
];

/// The program for each `show(...)` line of `script`, led by its preamble.
fn cases(script: &str) -> Vec<String> {
    let preamble: Vec<&str> = script
        .lines()
        .filter(|line| !line.starts_with("show("))
        .collect();
    script
        .lines()
        .filter(|line| line.starts_with("show("))
        .map(|line| format!("{}\n{line}\n", preamble.join("\n")))
        .collect()
}

fn run_cases(script: &str, run: fn(&str) -> String) -> String {
    cases(script).iter().map(|case| run(case)).collect()
}

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_cases(script, run_ours), *expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    assert!(
        release.is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    let mut child = Command::new(native_jsc())
        .args(["-e", script])
        .env("LD_LIBRARY_PATH", release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_cases(script, run_native);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_cases(script, run_ours), native, "{name}");
    }
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

fn text(source: &str) -> String {
    eval(source)
        .unwrap_or_else(|e| panic!("{source}\n{e}"))
        .to_string()
}

const MODULE_EXPECTED: &str = include_str!("shell_timers/module.txt");

fn module_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/shell_timers/module.js")
}

#[test]
fn a_module_sleeps_on_a_timer() {
    // A module awaits a promise that only a timer settles, which the event
    // loop runs once the microtasks have drained.
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .arg("-m")
        .arg(module_path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), MODULE_EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn a_module_matches_native_jsc() {
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    let out = Command::new(native_jsc())
        .arg("-m")
        .arg(module_path())
        .env("LD_LIBRARY_PATH", release)
        .output()
        .expect("native jsc starts");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(String::from_utf8(out.stdout).unwrap(), MODULE_EXPECTED);
}

/// What the shell printed and whether it succeeded, for a script run with `-e`.
fn shell(script: &str) -> (String, String, bool) {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.success(),
    )
}

fn run(source: &str, budget: usize) -> Result<RuntimeValue, jsc_rs::interpreter::Error> {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value(budget)
}

fn exhausts(source: &str, budget: usize) -> bool {
    matches!(
        run(source, budget),
        Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
    )
}

#[test]
fn a_timer_that_queues_itself_uses_up_the_budget() {
    // Each run of a timer costs budget, whatever the delay, so a callback that
    // queues itself again ends with the budget instead of running forever.
    for source in [
        "function f() { setTimeout(f, 0); } f()",
        "function f() { setTimeout(f); } setTimeout(f, 0)",
        "function f() { setTimeout(f, 1); } f()",
        "function f() { setTimeout(f, 0.001); } f()",
        "function f() { setTimeout(f, -1); } f()",
        "function f() { setTimeout(f, NaN); } f()",
        "function f() { setTimeout(f, 1e300); } f()",
        // Two callbacks, one of them queued by the other.
        "function a() { setTimeout(b, 0); } function b() { setTimeout(a, 1); } a()",
        // A bound function and a method.
        "var o = { f() { setTimeout(this.f.bind(this), 0); } }; o.f()",
        "var f = function () { setTimeout(f, 0); }; setTimeout(f.bind(null), 0)",
        // Each run queues one more timer than it ran.
        "function f() { setTimeout(f, 0); setTimeout(f, 0); } f()",
        // The promise it waits for is settled by the next timer.
        "function f() { return new Promise(function (r) { setTimeout(r, 0); }).then(f); } f()",
        "async function f() { for (;;) await new Promise(function (r) { setTimeout(r, 0); }); } f()",
        // The microtask queues the timer and the timer queues the microtask.
        "function f() { Promise.resolve().then(function () { setTimeout(f, 0); }); } f()",
    ] {
        assert!(exhausts(source, 200_000), "{source}");
    }
}

#[test]
fn a_callback_that_never_returns_uses_up_the_budget() {
    for source in [
        "setTimeout(function () { for (;;); }, 0)",
        "setTimeout(function () { while (true) {} }, 5)",
        "setTimeout(function () { setTimeout(function () { for (;;); }, 0); }, 0)",
        "Promise.resolve().then(function () { setTimeout(function () { for (;;); }, 0); })",
        "setTimeout(async function () { for (;;); }, 0)",
    ] {
        assert!(exhausts(source, 20_000), "{source}");
    }
}

#[test]
fn the_timers_share_the_budget_with_the_script() {
    // The same work fits a large budget, and no more than the budget is spent
    // when it is small: the script, its microtasks and its timers draw on one.
    let source = "var n = 0; function f() { if (++n < 200) setTimeout(f, 0); } f(); n";
    assert!(run(source, 2_000_000).is_ok());
    assert!(exhausts(source, 500));
    // Spend most of it in the script, and the timer cannot finish the rest.
    let source = "var n = 0; for (var i = 0; i < 400; i++) n += i; \
                  var m = 0; function f() { if (++m < 100) setTimeout(f, 0); } f(); m";
    assert!(run(source, 2_000_000).is_ok());
    assert!(exhausts(source, 3_000));
}

#[test]
fn a_timer_that_throws_ends_the_run() {
    let source = "setTimeout(function () { print('a'); throw new Error('boom'); }, 0); \
                  setTimeout(function () { print('b'); }, 1); \
                  setTimeout(function () { print('c'); }, 0);";
    let (stdout, stderr, success) = shell(source);
    assert!(!success);
    // The timer due next in the queue ran, and nothing after the throw did.
    assert_eq!(stdout, "a\n");
    assert!(stderr.contains("Exception: Error: boom"), "{stderr}");
    // The microtasks of the run that threw do not run either.
    let (stdout, _, success) = shell(
        "setTimeout(function () { Promise.resolve().then(function () { print('m'); }); \
         throw new Error('x'); }, 0); setTimeout(function () { print('later'); }, 1);",
    );
    assert!(!success);
    assert_eq!(stdout, "");
    // Any value that is thrown ends it, and the next timer does not run.
    for thrown in ["5", "'text'", "null", "undefined", "{}", "Symbol('s')"] {
        let (stdout, stderr, success) = shell(&format!(
            "setTimeout(function () {{ throw {thrown}; }}, 0); \
             setTimeout(function () {{ print('next'); }}, 1);"
        ));
        assert!(!success && stdout.is_empty(), "{thrown}: {stdout} {stderr}");
        assert!(stderr.contains("Exception: "), "{thrown}: {stderr}");
    }
}

#[test]
fn the_error_of_a_timer_comes_out_of_the_run() {
    match run(
        "setTimeout(function () { throw new RangeError('far'); }, 0); 1",
        100_000,
    ) {
        Err(jsc_rs::interpreter::Error::Thrown { value, .. }) => {
            assert!(value.to_string().contains("RangeError: far"), "{value}")
        }
        other => panic!("{other:?}"),
    }
    // A class constructor as the callback fails when it runs, not when it is
    // queued.
    let (stdout, stderr, success) = shell(
        "setTimeout(class A {}, 0); print('queued'); setTimeout(function () { print('never'); }, 1);",
    );
    assert!(!success);
    assert_eq!(stdout, "queued\n");
    assert!(
        stderr.contains("Cannot call a class constructor A without |new|"),
        "{stderr}"
    );
}

#[test]
fn a_script_that_threw_runs_no_timer() {
    // The microtasks still drain, and a timer that they queue does not run.
    let (stdout, stderr, success) = shell(
        "setTimeout(function () { print('timer'); }, 0); \
         Promise.resolve().then(function () { print('micro'); \
         setTimeout(function () { print('late'); }, 0); }); \
         throw new Error('main');",
    );
    assert!(!success);
    assert_eq!(stdout, "micro\n");
    assert!(stderr.contains("Exception: Error: main"), "{stderr}");
}

#[test]
fn a_rejection_in_a_timer_does_not_end_the_run() {
    let (stdout, _, success) = shell(
        "setTimeout(function () { Promise.reject(new Error('r')); print('a'); }, 0); \
         setTimeout(function () { print('b'); }, 0);",
    );
    assert!(success);
    assert_eq!(stdout, "a\nb\n");
}

#[test]
fn a_delay_that_is_too_long_to_wait_for_is_not_waited_for() {
    // The native shell waits for these as long as they say, or forever. Here
    // time is virtual: the delays that are numbers come due in order at once,
    // and a delay of Infinity never comes due.
    let (stdout, _, success) = shell(
        "function p(n) { return function () { print(n); }; } \
         setTimeout(p('1e12'), 1e12); setTimeout(p('1e9'), 1e9); setTimeout(p('1'), 1); \
         setTimeout(p('inf'), Infinity); setTimeout(p('1e300'), 1e300); \
         setTimeout(p('nan'), NaN); setTimeout(p('1e6'), 1e6); setTimeout(p('0'), 0);",
    );
    assert!(success);
    assert_eq!(stdout, "0\n1\n1e6\n1e9\n1e12\n1e300\nnan\n");
    // A timer queued after a long wait is due after it.
    let (stdout, _, _) = shell(
        "function p(n) { return function () { print(n); }; } \
         setTimeout(function () { print('long'); setTimeout(p('after'), 1); setTimeout(p('now'), 0); }, 1e9); \
         setTimeout(p('mid'), 5e8); setTimeout(p('late'), 2e9);",
    );
    assert_eq!(stdout, "mid\nlong\nnow\nafter\nlate\n");
    // Nothing remains to run, and the script's value is still its own.
    assert_eq!(
        text("setTimeout(function () {}, Infinity); setTimeout(function () {}, 1e300); 42"),
        "42"
    );
}

#[test]
fn a_callback_takes_no_time() {
    // Virtual time does not move while a callback runs, so a timer queued by
    // it with a shorter delay still runs after the ones that came due first.
    // The native shell can differ, since its callback really takes time.
    let (stdout, _, _) = shell(
        "setTimeout(function () { print('a'); var t = Date.now(); while (Date.now() - t < 20); \
         setTimeout(function () { print('a2'); }, 0); }, 0); \
         setTimeout(function () { print('b'); }, 5);",
    );
    assert_eq!(stdout, "a\na2\nb\n");
}

#[test]
fn too_many_pending_timers_are_refused() {
    // The limit is on timers that wait at once: a RangeError, which the
    // script can catch, instead of unbounded memory.
    let source = "var caught = ''; var n = 0; \
                  try { for (;;) { setTimeout(function () {}, 0); n++; } } \
                  catch (e) { caught = e.name + ': ' + e.message; } \
                  caught + ' ' + (n > 1000)";
    assert_eq!(text(source), "RangeError: Too many pending timers true");
    // The timers that were queued still run, and the loop ends. The one that
    // reports is queued first, since the queue is full afterwards.
    let (stdout, _, success) = shell(
        "var n = 0; var ran = 0; \
         setTimeout(function () { print(ran === n); }, 1); \
         try { for (;;) { setTimeout(function () { ran++; }, 0); n++; } } catch (e) {}",
    );
    assert!(success);
    assert_eq!(stdout, "true\n");
}

#[test]
fn a_timer_holds_its_callback_through_a_collection() {
    let (stdout, _, success) = shell(
        "var keep = []; \
         for (var i = 0; i < 40; i++) { \
           (function (i) { \
             var data = { index: i, list: [i, i + 1], text: 'v' + i }; \
             setTimeout(function () { \
               fullGC(); edenGC(); \
               for (var k = 0; k < 20; k++) keep.push({ k: k }); \
               if (i % 10 === 0) print(data.index + ':' + data.list.join('+') + ':' + data.text); \
             }, i % 5); \
           })(i); \
         } \
         fullGC(); \
         setTimeout(function () { print(keep.length); }, 10);",
    );
    assert!(success);
    assert_eq!(
        stdout,
        "0:0+1:v0\n10:10+11:v10\n20:20+21:v20\n30:30+31:v30\n800\n"
    );
}

#[test]
fn a_timer_is_a_shell_function_of_each_global() {
    let (stdout, _, success) = shell(
        "var other = createGlobalObject(); \
         print(other.setTimeout !== setTimeout, \
               Object.getPrototypeOf(other.setTimeout) === other.Function.prototype); \
         other.setTimeout(other.eval('(function () { print(this === globalThis); })'), 0); \
         other.setTimeout(function () { print(this === other); }, 0);",
    );
    assert!(success);
    // A callback runs in the realm it was made in, whoever queued it.
    assert_eq!(stdout, "true true\ntrue\nfalse\n");
}

#[test]
fn a_callback_that_cannot_be_called_here_is_refused_by_name() {
    // `eval` and `createGlobalObject` are accepted
    // as callbacks, as natively, but the event loop cannot call them yet.
    for source in ["setTimeout(eval, 0)", "setTimeout(createGlobalObject, 0)"] {
        let (_, stderr, success) = shell(source);
        assert!(!success, "{source}");
        assert!(
            stderr.contains("Unsupported") || stderr.contains("unsupported"),
            "{source}\n{stderr}"
        );
    }
}

#[test]
fn quit_is_not_available_to_stop_the_timers() {
    // The native shell's `quit` ends the run and every timer with it; a
    // script that loops on a timer until it quits, as the upstream stress test
    // ftl-uint32-array-out-of-bounds.js does, relies on it. Here `quit` is
    // not a function of the shell yet: a call is refused by name when the
    // script compiles, and the timer loop alone ends only with the budget.
    let (stdout, stderr, success) =
        shell("print('start'); setTimeout(function () { quit(0); }, 0);");
    assert!(!success);
    assert_eq!(stdout, "");
    assert!(stderr.contains("Unsupported call target"), "{stderr}");
    assert!(exhausts(
        "function iter() { setTimeout(iter, 16); } setTimeout(iter, 16);",
        50_000
    ));
}
