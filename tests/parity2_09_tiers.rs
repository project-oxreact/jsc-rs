// SPDX-License-Identifier: BSD-3-Clause
//! The shell's WebAssembly tiers: the same output as the pinned native shell
//! whether hot functions are compiled as the engine chooses, all compiled or
//! never compiled, and a report of what happened to each function.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The engine's choice, every hot function, and the interpreter alone.
const MODES: [&[&str]; 3] = [
    &[],
    &["--wasm-tier-all"],
    &["--useBBQJIT=false", "--useOMGJIT=false"],
];

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn read(name: &str) -> String {
    std::fs::read_to_string(directory().join(name)).expect(name)
}

/// Runs `program` and returns what it printed on each stream.
fn run(name: &str, program: &str, arguments: &[&str]) -> (String, String) {
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_tiers_{}_{name}_{}.js",
        std::process::id(),
        arguments.join("")
    ));
    std::fs::write(&file, program).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["--max-instructions", "4000000000"])
        .args(arguments)
        .arg(&file)
        .output()
        .expect("run the shell");
    std::fs::remove_file(&file).expect("remove the program");
    assert!(output.status.success(), "{name}: {output:?}");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Calls between JavaScript and WebAssembly and steady kernels, small.
#[test]
fn every_mode_prints_what_the_native_shell_printed() {
    let assembler = read("parity2_09_gc/asm.js");
    let source = read("parity2_09_tiers/bench.js");
    let mut parts = source.split("//== ");
    let header = parts.next().expect("a header");
    let golden = read("parity2_09_tiers/bench.golden");
    for (part, line) in parts.zip(golden.lines()) {
        let (name, body) = part.split_once('\n').expect("a name line");
        let (expected_name, expected) = line.split_once(' ').expect("a golden line");
        assert_eq!(name, expected_name);
        let program = format!("globalThis.SCALE = 0.01;\n{assembler}{header}{body}");
        for mode in MODES {
            let (printed, _) = run(&name.replace('/', "_"), &program, mode);
            assert_eq!(printed.trim_end(), expected, "{name} {mode:?}");
        }
    }
    assert_eq!(source.split("//== ").count() - 1, golden.lines().count());
}

/// `fn=N` and the status the report gives it in each of the [`MODES`].
const REPORT: [[&str; 3]; 5] = [
    ["status=compiled", "status=compiled", "status=cold"],
    [
        "status=fallback reason=slots",
        "status=fallback reason=slots",
        "status=cold",
    ],
    [
        "status=fallback reason=dispatcher-steps",
        "status=compiled",
        "status=cold",
    ],
    ["status=cold", "status=cold", "status=cold"],
    ["status=compiled", "status=compiled", "status=cold"],
];

#[test]
fn the_report_names_each_function_and_why_it_fell_back() {
    let program = format!(
        "{}{}",
        read("parity2_09_gc/asm.js"),
        read("parity2_09_tiers/report.js")
    );
    for (column, mode) in MODES.iter().enumerate() {
        let arguments = [mode, &["--wasm-tier-report"][..]].concat();
        let (printed, report) = run("report", &program, &arguments);
        assert_eq!(printed, read("parity2_09_tiers/report.golden"), "{mode:?}");
        let lines: Vec<_> = report
            .lines()
            .filter(|line| line.starts_with("wasm-tier "))
            .collect();
        assert_eq!(lines.len(), REPORT.len(), "{report}");
        for (index, (line, statuses)) in lines.iter().zip(REPORT).enumerate() {
            // Without the tier in the build every function stays cold.
            let status = if cfg!(feature = "wasm-b3") {
                statuses[column]
            } else {
                "status=cold"
            };
            assert!(
                line.starts_with(&format!("wasm-tier fn={index} ")),
                "{line}"
            );
            assert!(line.contains(status), "{mode:?}: {line} lacks {status}");
        }
        if cfg!(feature = "wasm-b3") && column < 2 {
            // Both traps are the trapping function's own.
            assert!(lines[4].contains("traps=2 "), "{}", lines[4]);
        }
    }
}

/// Either of the reference's two tier switches alone leaves the tier on.
#[test]
fn one_switch_alone_changes_nothing() {
    let program = format!(
        "{}{}",
        read("parity2_09_gc/asm.js"),
        read("parity2_09_tiers/report.js")
    );
    let report = |arguments: &[&str]| run("switch", &program, arguments).1;
    let both = report(&["--wasm-tier-report"]);
    for option in ["--useBBQJIT=false", "--useOMGJIT=false"] {
        assert_eq!(report(&[option, "--wasm-tier-report"]), both, "{option}");
    }
}
