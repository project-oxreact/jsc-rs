// SPDX-License-Identifier: BSD-3-Clause
//! `drainMicrotasks()` from a module body, in a graph that awaits, with
//! dynamic imports still pending, from a job inside the drain: the order of
//! what the pinned native shell prints for each program.

use std::path::{Path, PathBuf};
use std::process::Command;

const SUPPORT: &[(&str, &str)] = &[
    ("dep.mjs", include_str!("parity2_09_checkpoint/dep.mjs")),
    ("dyn.mjs", include_str!("parity2_09_checkpoint/dyn.mjs")),
    ("sa.mjs", include_str!("parity2_09_checkpoint/sa.mjs")),
    ("sb.mjs", include_str!("parity2_09_checkpoint/sb.mjs")),
    ("sc.mjs", include_str!("parity2_09_checkpoint/sc.mjs")),
];

macro_rules! case {
    ($name:literal) => {
        (
            concat!($name, ".mjs"),
            include_str!(concat!("parity2_09_checkpoint/", $name, ".mjs")),
            include_str!(concat!("parity2_09_checkpoint/", $name, ".golden")),
        )
    };
}

/// A module program and what native prints for it.
const MODULES: &[(&str, &str, &str)] = &[
    case!("m1"),
    case!("m2"),
    case!("m3"),
    case!("m4"),
    case!("m5"),
    case!("m6"),
    case!("m7"),
    case!("m8"),
    case!("m9"),
    case!("m11"),
    case!("m12"),
    case!("m13"),
];

const SCRIPT: (&str, &str, &str) = (
    "s10.js",
    include_str!("parity2_09_checkpoint/s10.js"),
    include_str!("parity2_09_checkpoint/s10.golden"),
);

fn directory(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("jsc_rs_checkpoint_{}_{label}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("make a directory");
    for (name, source) in files() {
        std::fs::write(directory.join(name), source).expect("write a file");
    }
    directory
}

/// Every file of a directory.
fn files() -> Vec<(&'static str, &'static str)> {
    let mut files = SUPPORT.to_vec();
    files.extend(MODULES.iter().map(|(name, source, _)| (*name, *source)));
    files.push((SCRIPT.0, SCRIPT.1));
    files
}

fn remove(directory: &Path) {
    for (name, _) in files() {
        std::fs::remove_file(directory.join(name)).expect("remove a file");
    }
    std::fs::remove_dir(directory).expect("remove the directory");
}

fn run(shell: &Path, directory: &Path, port: bool, file: &str, module: bool) -> String {
    let mut command = Command::new(shell);
    command.current_dir(directory);
    if port {
        for (name, _) in SUPPORT {
            command.arg("--module-source").arg(format!("{name}={name}"));
        }
    }
    if module {
        command.arg("-m");
    }
    let output = command.arg(file).output().expect("run the shell");
    assert!(output.status.success(), "{file}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn check(shell: &Path, port: bool, label: &str) {
    let directory = directory(label);
    for (file, _, golden) in MODULES {
        assert_eq!(run(shell, &directory, port, file, true), *golden, "{file}");
    }
    assert_eq!(
        run(shell, &directory, port, SCRIPT.0, false),
        SCRIPT.2,
        "{}",
        SCRIPT.0
    );
    remove(&directory);
}

#[test]
fn a_nested_checkpoint_orders_work_as_native_does() {
    check(env!("CARGO_BIN_EXE_jsc").as_ref(), true, "port");
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn native_orders_work_as_the_goldens_say() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    check(native.as_ref(), false, "native");
}
