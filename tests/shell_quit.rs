// SPDX-License-Identifier: BSD-3-Clause
//! The shell's `quit`: a function of each shell global that ends the run where
//! it is called. The pinned native shell ignores its arguments, converts none
//! of them and always exits with status 0. Nothing after the call runs: not
//! the rest of the script, a `finally` block, a job, a timer or the microtasks
//! of the task that called it, and the work that was queued is cancelled.
//!
//! In the library the run ends with `Error::Quit` and the process goes on: the
//! library never exits it, and the `jsc` binary turns the error into a clean
//! exit after it has written what the script printed.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test shell_quit -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!

use jsc_rs::compiler::{RuntimeValue, compile};
use jsc_rs::interpreter::Error;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it. A script is a
/// preamble of definitions and one `show(...)` call per line. Each call runs in
/// a process of its own after the preamble, since several of them replace a
/// prototype method that cannot be put back, and the outputs are joined.
const SCRIPTS: &[(&str, &str, &str)] = &[(
    "cases",
    include_str!("shell_quit/cases.js"),
    include_str!("shell_quit/cases.txt"),
)];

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

const MODULE_EXPECTED: &str = include_str!("shell_quit/module.txt");

fn module_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/shell_quit/module.js")
}

#[test]
fn a_module_quits_after_an_await() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .arg("-m")
        .arg(module_path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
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

fn run(source: &str, budget: usize) -> Result<RuntimeValue, Error> {
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
        .execute_value(budget)
}

/// What the shell printed and whether it succeeded, for a script run with `-e`.
fn shell(args: &[&str]) -> (String, String, Option<i32>) {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(args)
        .output()
        .unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.code(),
    )
}

#[test]
fn quit_ends_the_run_with_an_error_and_not_the_process() {
    // These calls return to the test: the library never exits the process.
    for source in [
        "quit()",
        "quit(1)",
        "quit('x', Symbol(), 1n)",
        "try { quit() } finally { throw new Error('finally ran') }",
        "function f() { quit() } f(); throw new Error('after')",
        "Promise.resolve().then(quit)",
        "setTimeout(quit, 0)",
        "(async function () { await null; quit() })()",
        "createGlobalObject().quit()",
        "setTimeout(createGlobalObject().quit, 5)",
        "eval('quit()')",
    ] {
        assert_eq!(run(source, 100_000), Err(Error::Quit), "{source}");
    }
    // The script's own completion value is not a result of a run that quit.
    assert_eq!(run("1 + 1", 100_000).unwrap().to_string(), "2");
}

#[test]
fn quit_cancels_the_work_that_was_queued() {
    // A timer or job that would run forever does not keep the run alive, and
    // does not run, and nothing that was queued after it does either.
    for source in [
        "function f() { setTimeout(f, 0) } f(); quit()",
        "function f() { setTimeout(f, 0) } setTimeout(f, 0); Promise.resolve().then(quit)",
        "function f() { Promise.resolve().then(f) } Promise.resolve().then(quit); f()",
        "setTimeout(function () { for (;;); }, 5); setTimeout(quit, 1)",
        "Promise.resolve().then(function () { for (;;); }); quit()",
        "Promise.resolve().then(function () { quit(); for (;;); })",
        "setTimeout(function () { quit(); for (;;); }, 0)",
        "setTimeout(function () { throw new Error('later') }, 9); quit()",
        "setTimeout(function () { throw new Error('later') }, 0); Promise.resolve().then(quit)",
    ] {
        assert_eq!(run(source, 20_000), Err(Error::Quit), "{source}");
    }
}

#[test]
fn quit_spends_only_what_ran_before_it() {
    // The budget is the one of the whole run, and quit leaves it alone: a
    // script that quits early fits a budget that its full run would exceed,
    // while the same script without the call uses it up.
    let looping = "var n = 0; function f() { setTimeout(f, 0); if (++n == %) quit(); } f()";
    assert_eq!(run(&looping.replace('%', "30"), 100_000), Err(Error::Quit));
    assert!(matches!(
        run(&looping.replace('%', "-1"), 100_000),
        Err(Error::BudgetExceeded(_))
    ));
    // The call is not free, but a budget that covers the run up to it is enough.
    assert_eq!(run("quit()", 200), Err(Error::Quit));
    assert!(matches!(
        run("for (var i = 0; i < 100000; i++); quit()", 1_000),
        Err(Error::BudgetExceeded(_))
    ));
    assert_eq!(
        run("for (var i = 0; i < 10; i++); quit()", 1_000),
        Err(Error::Quit)
    );
}

#[test]
fn the_shell_exits_with_success_and_what_was_printed() {
    for (args, stdout) in [
        (vec!["-e", "print('a'); quit(1); print('b')"], "a\n"),
        (vec!["-e", "print('a'); quit(7)"], "a\n"),
        (
            vec![
                "-e",
                "setTimeout(function () { print('t'); quit(); }, 0); setTimeout(function () { print('u'); }, 1); print('m');",
            ],
            "m\nt\n",
        ),
        (
            vec![
                "-e",
                "Promise.resolve().then(function () { print('j'); quit(); }); Promise.resolve().then(function () { print('k'); }); print('m');",
            ],
            "m\nj\n",
        ),
        (
            vec!["-e", "try { quit() } finally { print('finally') }"],
            "",
        ),
        // No result is printed for a run that quit.
        (vec!["--print-result", "-e", "print('a'); quit(); 5"], "a\n"),
    ] {
        let (out, err, code) = shell(&args);
        assert_eq!(code, Some(0), "{args:?}: {err}");
        assert_eq!(out, stdout, "{args:?}");
        assert!(err.is_empty(), "{args:?}: {err}");
    }
    // A run that ended any other way still fails.
    let (out, err, code) = shell(&["-e", "print('a'); throw new Error('x')"]);
    assert_eq!((out.as_str(), code), ("a\n", Some(1)));
    assert!(err.contains("Exception: Error: x"), "{err}");
    let (_, err, code) = shell(&["--max-instructions", "50", "-e", "for (;;);"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("BudgetExceeded"), "{err}");
}

#[test]
fn the_shell_flushes_a_long_output_before_it_quits() {
    let (out, _, code) = shell(&[
        "-e",
        "for (var i = 0; i < 2000; i++) print('line ' + i); quit(); print('never')",
    ]);
    assert_eq!(code, Some(0));
    assert_eq!(out.lines().count(), 2000);
    assert_eq!(out.lines().last(), Some("line 1999"));
}

#[test]
fn quit_is_a_function_of_the_global_it_was_made_for() {
    let (out, _, code) = shell(&[
        "-e",
        "var other = createGlobalObject(); \
         print(other.quit !== quit, \
               Object.getPrototypeOf(other.quit) === other.Function.prototype); \
         other.quit(); print('never')",
    ]);
    assert_eq!(code, Some(0));
    assert_eq!(out, "true true\n");
}

#[test]
fn a_script_that_threw_before_quit_keeps_its_exception_unless_quit_comes_first() {
    // The exception ends the run with the exception, and quit in a job that
    // the exception left queued ends it with success.
    let (_, err, code) = shell(&[
        "-e",
        "Promise.resolve().then(function () { quit(); }); throw new Error('main');",
    ]);
    assert_eq!(code, Some(0), "{err}");
    let (_, err, code) = shell(&[
        "-e",
        "Promise.resolve().then(function () { print('job'); }); throw new Error('main');",
    ]);
    assert_eq!(code, Some(1));
    assert!(err.contains("Exception: Error: main"), "{err}");
}
