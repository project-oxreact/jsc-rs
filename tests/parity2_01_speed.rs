// SPDX-License-Identifier: BSD-3-Clause
//! Negative controls for the paired speed gate. The synthetic samples prove
//! that a seeded slowdown makes the gate exit nonzero, that duplicate or
//! missing rounds are unusable input, and that a clean sample stays green.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn python() -> String {
    std::env::var("PYTHON").unwrap_or_else(|_| "python3".into())
}

fn scratch(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "parity2-01-speed-{}-{unique}-{name}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

const CASES: [&str; 11] = [
    "launch",
    "arithmetic",
    "calls",
    "field",
    "array",
    "typed",
    "allocate",
    "json",
    "regexp",
    "promise",
    "wasm",
];

fn manifest(path: &Path) {
    let mut cases = String::new();
    for (index, case) in CASES.iter().enumerate() {
        if index > 0 {
            cases.push(',');
        }
        cases.push_str(&format!("\"{case}\": \"print(42)\""));
    }
    fs::write(
        path.join("manifest.json"),
        format!(
            "{{\"cases\": {{{cases}}}, \"repetitions\": 7, \
             \"executables\": [{{\"sha256\": \"{}\"}}, {{\"sha256\": \"{}\"}}]}}\n",
            "a".repeat(64),
            "b".repeat(64)
        ),
    )
    .unwrap();
}

fn runs(path: &Path, slowdown: Option<(&str, f64)>) {
    let mut text = String::new();
    for case in CASES {
        for index in -1..7 {
            let candidate = match slowdown {
                Some((name, factor)) if name == case => 10.0 * factor,
                _ => 10.0,
            };
            text.push_str(&format!(
                "{{\"case\": \"{case}\", \"index\": {index}, \"runs\": {{\
                 \"cpp\": {{\"rc\": 0, \"err\": \"\", \"out\": \"42\\n\", \"ms\": 10.0}}, \
                 \"auto\": {{\"rc\": 0, \"err\": \"\", \"out\": \"42\\n\", \"ms\": {candidate}}}}}}}\n"
            ));
        }
    }
    fs::write(path.join("runs.jsonl"), text).unwrap();
}

fn speed_gate(path: &Path) -> Output {
    Command::new(python())
        .arg(root().join("tools/parity/speed_gate.py"))
        .arg(path)
        .arg("--mode")
        .arg("auto")
        .output()
        .expect("run speed_gate.py")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn clean_sample_is_within() {
    let dir = scratch("clean");
    manifest(&dir);
    runs(&dir, None);
    let output = speed_gate(&dir);
    assert!(output.status.success(), "{}", stderr(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 12, "header plus eleven kernels");
    assert!(!stdout.contains("\tslow\t"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn seeded_slowdown_fails_with_nonzero_status() {
    let dir = scratch("slowdown");
    manifest(&dir);
    runs(&dir, Some(("arithmetic", 2.0)));
    let output = speed_gate(&dir);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let row = stdout
        .lines()
        .find(|line| line.contains("\tarithmetic\t"))
        .expect("arithmetic row");
    assert!(row.ends_with("\tslow"), "{row}");
    assert!(
        stderr(&output).contains("SLOW arithmetic"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn duplicate_round_is_unusable_input() {
    let dir = scratch("duplicate");
    manifest(&dir);
    runs(&dir, None);
    let text = fs::read_to_string(dir.join("runs.jsonl")).unwrap();
    let first = text.lines().next().unwrap();
    fs::write(dir.join("runs.jsonl"), format!("{text}{first}\n")).unwrap();
    let output = speed_gate(&dir);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("duplicate"), "{}", stderr(&output));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_round_is_unusable_input() {
    let dir = scratch("missing");
    manifest(&dir);
    runs(&dir, None);
    let text = fs::read_to_string(dir.join("runs.jsonl")).unwrap();
    let kept: Vec<_> = text.lines().skip(1).collect();
    fs::write(dir.join("runs.jsonl"), kept.join("\n") + "\n").unwrap();
    let output = speed_gate(&dir);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("expected rounds"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}
