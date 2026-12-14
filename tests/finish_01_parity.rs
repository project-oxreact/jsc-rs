// SPDX-License-Identifier: BSD-3-Clause
//! Parity gate invariants.
//!
//! These tests exercise `tools/parity/gate.py` mechanics. They never claim
//! engine parity: the always-on tests run one binary as both reference and
//! candidate on synthetic input. The ignored test runs the pinned native
//! reference on the recorded eleven cases and requires the baseline-green
//! cases to stay green.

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
        "finish01-parity-{}-{unique}-{name}",
        std::process::id()
    ));
    fs::create_dir_all(&path).unwrap();
    path
}

fn gate(args: &[&str]) -> Output {
    Command::new(python())
        .arg(root().join("tools/parity/gate.py"))
        .args(args)
        .current_dir(root())
        .output()
        .expect("run gate.py")
}

fn shell() -> &'static str {
    env!("CARGO_BIN_EXE_jsc")
}

fn synthetic_cases(path: &Path) {
    let mut text = String::new();
    for index in 0..11 {
        text.push_str(&format!(
            "{{\"name\": \"synthetic_{index}\", \"args\": [\"-e\", \"print({index})\"], \
             \"source\": \"print({index})\", \"positive\": true}}\n"
        ));
    }
    fs::write(path, text).unwrap();
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn baseline_case_file_keeps_eleven_positive_cases() {
    let text = fs::read_to_string(root().join("tools/parity/cases.jsonl")).expect("cases.jsonl");
    let lines: Vec<_> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(lines.len(), 11, "the gate must keep eleven cases");
    for name in [
        "computed",
        "key_reads",
        "key_order",
        "caller",
        "let",
        "names",
        "zip",
        "wasm_empty",
        "wasm_simd",
        "hot",
        "proxy",
    ] {
        let row = lines
            .iter()
            .find(|line| line.contains(&format!("\"name\": \"{name}\"")))
            .unwrap_or_else(|| panic!("missing baseline case {name}"));
        assert!(
            row.contains("\"positive\": true"),
            "baseline case {name} must stay positive"
        );
    }
}

#[test]
fn zero_cases_cannot_pass() {
    let dir = scratch("zero");
    let cases = dir.join("empty.jsonl");
    fs::write(&cases, "").unwrap();
    let output = gate(&[
        "--cases",
        cases.to_str().unwrap(),
        "--native",
        shell(),
        "--candidate",
        shell(),
        "--no-pin",
    ]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("zero cases"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn corrupt_expected_output_fails() {
    let dir = scratch("corrupt");
    let cases = dir.join("cases.jsonl");
    synthetic_cases(&cases);
    let capture = gate(&[
        "--cases",
        cases.to_str().unwrap(),
        "--native",
        shell(),
        "--native-binary",
        shell(),
        "--candidate",
        shell(),
        "--no-pin",
    ]);
    assert!(capture.status.success(), "{}", stderr(&capture));
    let pairs = String::from_utf8(capture.stdout).unwrap();
    assert_eq!(pairs.lines().count(), 11);

    // Append one byte to the first expected stdout while leaving the
    // candidate output untouched. The gate must report that case red.
    let mut corrupted = String::new();
    for (index, line) in pairs.lines().enumerate() {
        if index == 0 {
            let marker = "\"ref\": [0, \"";
            let start = line.find(marker).expect("ref field") + marker.len();
            let end = start + line[start..].find('"').expect("ref hex end");
            corrupted.push_str(&line[..end]);
            corrupted.push_str("00");
            corrupted.push_str(&line[end..]);
        } else {
            corrupted.push_str(line);
        }
        corrupted.push('\n');
    }
    let expected = dir.join("expected.jsonl");
    fs::write(&expected, corrupted).unwrap();
    let replay = gate(&[
        "--cases",
        cases.to_str().unwrap(),
        "--native",
        shell(),
        "--native-binary",
        shell(),
        "--candidate",
        shell(),
        "--no-pin",
        "--expected",
        expected.to_str().unwrap(),
    ]);
    assert_eq!(replay.status.code(), Some(1), "{}", stderr(&replay));
    assert!(
        stderr(&replay).contains("RED synthetic_0"),
        "{}",
        stderr(&replay)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gate_self_test_passes() {
    let dir = scratch("selftest");
    let output = Command::new(python())
        .arg(root().join("tools/parity/selftest.py"))
        .arg("--shell")
        .arg(shell())
        .arg("--cases")
        .arg(root().join("tools/parity/cases.jsonl"))
        .arg("--work")
        .arg(&dir)
        .current_dir(root())
        .output()
        .expect("run selftest.py");
    assert!(output.status.success(), "{}", stderr(&output));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires NATIVE_JSC pointing at the bounded pinned reference shell"]
fn pinned_native_gate_keeps_baseline_green_cases() {
    let native = std::env::var_os("NATIVE_JSC").expect("set bounded NATIVE_JSC");
    let cases = root().join("tools/parity/cases.jsonl");
    let output = gate(&[
        "--cases",
        cases.to_str().unwrap(),
        "--native",
        native.to_str().unwrap(),
        "--candidate",
        shell(),
        "--no-pin",
    ]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let rows: Vec<_> = stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(rows.len(), 11, "the gate must run all eleven cases");
    for row in &rows {
        assert!(
            row.contains("\"ref\": [0, "),
            "positive reference case must exit 0: {row}"
        );
    }
    for name in [
        "key_reads",
        "wasm_empty",
        "hot",
        "proxy",
        "computed",
        "key_order",
        "let",
        "caller",
        "zip",
        "wasm_simd",
        "names",
    ] {
        if name == "names" && !cfg!(feature = "system-icu") {
            // The default feature set does not install Intl.Collator.
            continue;
        }
        let row = rows
            .iter()
            .find(|line| line.contains(&format!("\"case\": \"{name}\"")))
            .unwrap_or_else(|| panic!("missing {name}"));
        assert!(
            row.contains("\"ok\": true"),
            "baseline-green case regressed: {row}"
        );
    }
    assert_eq!(
        output.status.success(),
        rows.iter().all(|row| row.contains("\"ok\": true")),
        "the exit status must track every comparison"
    );
}
