// SPDX-License-Identifier: BSD-3-Clause
//! One shared `WebAssembly.Memory` across agents. The programs run the memory in
//! the main thread and in agents at once, through JavaScript views, through the
//! instructions of WebAssembly (loads, stores, atomics, wait and notify,
//! `memory.grow`, `memory.copy` between two shared memories) and through the
//! API (`buffer`, `grow`); each prints what it saw, and the golden is what the
//! pinned native shell printed for it.

use std::path::Path;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Tests run side by side in one process: no two runs share a file.
static RUNS: AtomicUsize = AtomicUsize::new(0);

const CASES: &[(&str, &str, &str)] = &[
    (
        "aliasing",
        include_str!("parity2_09_shared_memory/aliasing.js"),
        include_str!("parity2_09_shared_memory/aliasing.golden"),
    ),
    (
        "copy",
        include_str!("parity2_09_shared_memory/copy.js"),
        include_str!("parity2_09_shared_memory/copy.golden"),
    ),
    (
        "typed_copy",
        include_str!("parity2_09_shared_memory/typed_copy.js"),
        include_str!("parity2_09_shared_memory/typed_copy.golden"),
    ),
    (
        "module_memory",
        include_str!("parity2_09_shared_memory/module_memory.js"),
        include_str!("parity2_09_shared_memory/module_memory.golden"),
    ),
    (
        "broadcast",
        include_str!("parity2_09_shared_memory/broadcast.js"),
        include_str!("parity2_09_shared_memory/broadcast.golden"),
    ),
];

fn run(shell: &Path, arguments: &[&str], name: &str, program: &str) -> Output {
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_shared_memory_{}_{}_{}_{}.js",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed),
        arguments.join("_").replace('=', "_"),
        name,
    ));
    std::fs::write(&file, program).expect("write the program");
    let output = Command::new(shell)
        .args(arguments)
        .arg(&file)
        .output()
        .expect("run the shell");
    std::fs::remove_file(&file).expect("remove the program");
    output
}

fn matches_golden(shell: &Path, arguments: &[&str]) {
    for (name, program, golden) in CASES {
        let output = run(shell, arguments, name, program);
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success(), "{name} {arguments:?}: {output:?}");
        assert_eq!(&*printed, *golden, "{name} {arguments:?}");
    }
}

#[test]
fn the_default_tiers_print_what_native_printed() {
    matches_golden(env!("CARGO_BIN_EXE_jsc").as_ref(), &[]);
}

#[test]
fn compiling_everything_prints_what_native_printed() {
    matches_golden(env!("CARGO_BIN_EXE_jsc").as_ref(), &["--wasm-tier-all"]);
}

#[test]
fn the_interpreter_prints_what_native_printed() {
    matches_golden(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        &["--useBBQJIT=false", "--useOMGJIT=false"],
    );
}

/// The same program, run again and again, since the threads interleave
/// differently every time: nothing it prints may depend on it.
#[test]
fn repeated_runs_print_the_same() {
    for _ in 0..8 {
        matches_golden(env!("CARGO_BIN_EXE_jsc").as_ref(), &[]);
    }
}

/// A control that can fail: a memory that is not shared is refused by the
/// broadcast with the structured clone's error, and so differs from a shared one.
#[test]
fn a_memory_that_is_not_shared_is_not_sent() {
    let program = "\
        $262.agent.start(`$262.agent.receiveBroadcast(function (m) { $262.agent.report('got'); $262.agent.leaving(); });`);\n\
        try { $262.agent.broadcast(new WebAssembly.Memory({ initial: 1 })); print('sent'); }\n\
        catch (e) { print(e.name + ': ' + e.message); $262.agent.broadcast(0); }\n\
        while ($262.agent.getReport() === null) $262.agent.sleep(2);\n";
    let output = run(env!("CARGO_BIN_EXE_jsc").as_ref(), &[], "unshared", program);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "TypeError: Value could not be cloned.\n"
    );
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_prints_the_goldens() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    matches_golden(native.as_ref(), &[]);
}

/// A fifth live agent is refused with an error a script can catch, and a module
/// that ends by throwing it takes its agents with it, as a script does: the
/// shell does not wait out the deadline for agents that nobody will wake.
#[test]
fn a_module_that_throws_does_not_wait_for_its_agents() {
    let program = "\
const waiting = `$262.agent.receiveBroadcast(function () { $262.agent.leaving(); });`;\n\
for (let i = 0; i < 4; ++i) $262.agent.start(waiting);\n\
$262.agent.start(waiting);\n";
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_module_agents_{}_{}.mjs",
        std::process::id(),
        RUNS.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&file, program).expect("write the program");
    let started = std::time::Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .arg("-m")
        .arg(&file)
        .output()
        .expect("run the shell");
    std::fs::remove_file(&file).expect("remove the program");
    assert!(started.elapsed().as_secs() < 4, "{:?}", started.elapsed());
    assert!(!output.status.success(), "{output:?}");
    let message = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(message.contains("RangeError"), "{message}");
    assert!(!message.contains("Unsupported"), "{message}");
}
