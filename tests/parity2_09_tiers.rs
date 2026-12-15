// SPDX-License-Identifier: BSD-3-Clause
//! The shell's WebAssembly tiers: the same output as the pinned native shell
//! whether hot functions are compiled as the engine chooses, all compiled or
//! never compiled, and a report of what happened to each function. Every run
//! has the shell's default limits.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

fn shell(name: &str, program: &str, arguments: &[&str]) -> Output {
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_tiers_{}_{name}_{}.js",
        std::process::id(),
        arguments.join("")
    ));
    std::fs::write(&file, program).expect("write the program");
    let output = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(arguments)
        .arg(&file)
        .output()
        .expect("run the shell");
    std::fs::remove_file(&file).expect("remove the program");
    output
}

/// Runs `program` and returns what it printed on each stream.
fn run(name: &str, program: &str, arguments: &[&str]) -> (String, String) {
    let output = shell(name, program, arguments);
    assert!(output.status.success(), "{name}: {output:?}");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The fields of one `wasm-tier` line, with what follows `status=` whole.
fn row(line: &str) -> BTreeMap<&str, &str> {
    let line = line.strip_prefix("wasm-tier ").expect("a row");
    let (counters, status) = line.split_once(" status=").expect("a status");
    let mut fields: BTreeMap<_, _> = counters
        .split(' ')
        .map(|field| field.split_once('=').expect("name=value"))
        .collect();
    fields.insert("status", status);
    fields
}

fn number(row: &BTreeMap<&str, &str>, field: &str) -> u64 {
    row[field].parse().expect("a number")
}

/// Whether this build compiles, and to machine code.
const TIER: bool = cfg!(feature = "wasm-b3");
const NATIVE: bool = cfg!(all(
    feature = "wasm-b3",
    feature = "baseline-jit",
    target_os = "linux",
    target_arch = "x86_64"
));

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
        // `add` ran compiled code where there is any; the fallback and the
        // function never called ran none, though `slots` was called.
        for (index, line) in lines.iter().enumerate() {
            let fields = row(line);
            let ran = number(&fields, "native-runs") + number(&fields, "evaluator-runs");
            let compiled = fields["status"].starts_with("compiled");
            assert_eq!(ran > 0, compiled, "{mode:?}: {line}");
            let uncalled = index == 3 || !(TIER && column < 2);
            assert_eq!(number(&fields, "calls") == 0, uncalled, "{line}");
        }
        for (index, (line, statuses)) in lines.iter().zip(REPORT).enumerate() {
            // Without the tier in the build every function stays cold.
            let status = if cfg!(feature = "wasm-b3") {
                statuses[column]
            } else {
                "status=cold"
            };
            assert!(
                line.starts_with(&format!("wasm-tier instance=1 fn={index} ")),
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
    assert_eq!(
        report(&["--no-jit", "--wasm-tier-report"]),
        report(&[
            "--useBBQJIT=false",
            "--useOMGJIT=false",
            "--wasm-tier-report"
        ])
    );
    for option in ["--useBBQJIT=false", "--useOMGJIT=false"] {
        assert_eq!(report(&[option, "--wasm-tier-report"]), both, "{option}");
    }
}

#[test]
fn a_hot_function_behind_thousands_of_cold_ones_is_still_reported() {
    let program = format!(
        "{}{}",
        read("parity2_09_gc/asm.js"),
        read("parity2_09_tiers/rows.js")
    );
    for (column, mode) in MODES.iter().enumerate() {
        let tier = TIER && column < 2;
        let (printed, _) = run("rows", &program, mode);
        let (reported, report) = run(
            "rows",
            &program,
            &[mode, &["--wasm-tier-report"][..]].concat(),
        );
        assert_eq!(printed, reported, "{mode:?}");
        let mut instances: BTreeMap<u64, Vec<_>> = BTreeMap::new();
        for line in report.lines() {
            let fields = row(line);
            instances
                .entry(number(&fields, "instance"))
                .or_default()
                .push(fields);
        }
        let sizes: Vec<_> = instances.iter().map(|(&n, rows)| (n, rows.len())).collect();
        assert_eq!(sizes, [(1, 4098), (2, 4098), (3, 1)], "{mode:?}");
        for rows in instances.values() {
            for (index, fields) in rows.iter().enumerate() {
                assert_eq!(number(fields, "fn"), index as u64);
            }
        }
        // The hot tier takes a function at its eighth call.
        let check = |fields: &BTreeMap<&str, &str>, native: u64, evaluator: u64, status: &str| {
            let calls = if tier { 200 } else { 0 };
            assert_eq!(number(fields, "calls"), calls, "{mode:?}: {fields:?}");
            assert_eq!(
                (
                    number(fields, "native-runs"),
                    number(fields, "evaluator-runs")
                ),
                (native, evaluator),
                "{mode:?}: {fields:?}"
            );
            let status = if tier { status } else { "cold" };
            assert!(fields["status"].starts_with(status), "{mode:?}: {fields:?}");
        };
        let (native, evaluator) = match (tier, NATIVE) {
            (true, true) => (193, 0),
            (true, false) => (0, 193),
            (false, _) => (0, 0),
        };
        for n in [1, 2] {
            let rows = &instances[&n];
            assert_eq!(rows[0]["status"], "cold");
            assert_eq!(number(&rows[0], "calls"), 0);
            check(&rows[4096], 0, 0, "fallback reason=slots");
            check(&rows[4097], native, evaluator, "compiled");
        }
        // Compiled, with no block of machine code: only the evaluator ran.
        let long = &instances[&3][0];
        check(
            long,
            0,
            if tier { 193 } else { 0 },
            "compiled blocks=1 native=0",
        );
    }
}

/// Without the option there are no rows; with it they are written even when
/// the script ends in an uncaught error.
#[test]
fn rows_are_written_only_when_asked_and_survive_an_uncaught_error() {
    let program = format!(
        "{}const x = inst({{ types: [FT([], [I32])], funcs: [\
         {{ type: 0, name: 'f', body: [0x41, 7] }}] }});\n\
         x.f();\nthrow x;\n",
        read("parity2_09_gc/asm.js")
    );
    for (arguments, rows) in [(&[][..], 0), (&["--wasm-tier-report"][..], 1)] {
        let output = shell("uncaught", &program, arguments);
        assert!(!output.status.success(), "{output:?}");
        let report = String::from_utf8_lossy(&output.stderr);
        let found = report
            .lines()
            .filter(|line| line.starts_with("wasm-tier "))
            .count();
        assert_eq!(found, rows, "{report}");
    }
}

/// An agent's instance goes away on the agent's thread, and is reported there.
#[test]
fn an_instance_of_an_agent_is_reported() {
    let program = "$262.agent.start(`
          const bytes = new Uint8Array([0,97,115,109,1,0,0,0, 1,5,1,0x60,0,1,0x7f, 3,2,1,0,
              7,5,1,1,102,0,0, 10,6,1,4,0,0x41,7,0x0b]);
          const x = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
          let total = 0;
          for (let i = 0; i < 100; ++i) total += x.f();
          $262.agent.report(String(total));
          $262.agent.leaving();
        `);
        let report = null;
        while (report === null) { report = $262.agent.getReport(); $262.agent.sleep(1); }
        print(report);";
    let (printed, report) = run("agent", program, &["--wasm-tier-report"]);
    assert_eq!(printed, "700\n");
    let rows: Vec<_> = report.lines().map(row).collect();
    assert_eq!(rows.len(), 1, "{report}");
    assert_eq!(number(&rows[0], "calls"), if TIER { 100 } else { 0 });
    let ran = number(&rows[0], "native-runs") + number(&rows[0], "evaluator-runs");
    assert_eq!(ran, if TIER { 93 } else { 0 }, "{report}");
}
