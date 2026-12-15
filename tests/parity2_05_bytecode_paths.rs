//! Shorter bytecode for updates, stores into local arrays, comparison chains,
//! a script's own globals and string construction from a list of numbers.

use std::process::Command;

macro_rules! fixture {
    ($name:literal) => {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/parity2_05_bytecode_paths/",
            $name
        )
    };
}

const SCRIPTS: [(&str, &str); 2] = [
    (
        fixture!("script.js"),
        include_str!("parity2_05_bytecode_paths/native.txt"),
    ),
    (
        fixture!("globals.js"),
        include_str!("parity2_05_bytecode_paths/globals.txt"),
    ),
];

fn check(command: impl Fn() -> Command) {
    for (script, expected) in SCRIPTS {
        let run = command().arg(script).output().unwrap();
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&run.stdout), expected, "{script}");
    }
}

#[test]
fn matches_recorded_native() {
    check(|| Command::new(env!("CARGO_BIN_EXE_jsc")));
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[test]
fn compiled_tiers_match_recorded_native() {
    for flag in ["--baseline-jit", "--auto-jit"] {
        check(|| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_jsc"));
            command.arg(flag);
            command
        });
    }
}

#[test]
#[ignore = "requires NATIVE_JSC"]
fn stored_output_matches_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC");
    check(|| Command::new(&native));
}
