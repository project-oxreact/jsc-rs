// SPDX-License-Identifier: BSD-3-Clause
//! GC types, atomics and `v128` across the module boundary: small programs,
//! each compared with what the pinned native shell printed for it.

use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAMS: &[&str] = &[
    "atomics",
    "casts",
    "dispatch",
    "exceptions",
    "initializers",
    "lifetime",
    "nested_exceptions",
    "null_casts",
    "objects",
    "pressure",
    "properties",
    "resizable",
    "typed_boundary",
    "vector_aggregates",
    "vector_globals",
    "vector_signatures",
    "waiting",
];

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/parity2_09_gc")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(directory().join(name)).expect(name)
}

/// Runs every program, after the assembler, with `shell`.
fn compare(shell: &Path, arguments: &[&str]) {
    let assembler = read("asm.js");
    for name in PROGRAMS {
        let file = std::env::temp_dir().join(format!(
            "jsc_rs_wasm_gc_{}_{name}_{}.js",
            std::process::id(),
            arguments.len()
        ));
        std::fs::write(&file, format!("{assembler}{}", read(&format!("{name}.js"))))
            .expect("write the program");
        let output = Command::new(shell)
            .args(arguments)
            .arg(&file)
            .output()
            .expect("run the shell");
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.status.success(), "{name}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            read(&format!("{name}.golden")),
            "{name}"
        );
    }
}

#[test]
fn programs_print_what_the_native_shell_printed() {
    compare(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        &["--max-instructions", "4000000000"],
    );
}

/// The order of the alignment and bounds traps of an atomic access follows the
/// shell's memory mode, and these outputs are the default one's (fast memory).
/// A shell run under a data limit too small for fast memory checks the bounds
/// first, so `NATIVE_JSC` must not be such a wrapper here.
#[test]
#[ignore = "requires an uncapped NATIVE_JSC"]
fn native_programs() {
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC");
    compare(native.as_ref(), &[]);
}
