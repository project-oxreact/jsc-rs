// SPDX-License-Identifier: BSD-3-Clause
//! Negative controls for the parity capture profile audit and the behaviour
//! gate. These tests never claim engine parity: every synthetic case runs one
//! binary as both reference and candidate. They prove that a split profile, a
//! foreign library, a source/argv disagreement, a duplicate case, a timeout
//! and a truncated replay fail closed instead of producing a green report.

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
    let path =
        std::env::temp_dir().join(format!("parity2-01-{}-{unique}-{name}", std::process::id()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn shell() -> &'static str {
    env!("CARGO_BIN_EXE_jsc")
}

fn library() -> PathBuf {
    Path::new(shell())
        .parent()
        .unwrap()
        .join("deps/libjsc_rs.so")
}

fn stage_profile(dir: &Path) -> (PathBuf, PathBuf) {
    let exe = dir.join("jsc");
    let lib = dir.join("libjsc_rs.so");
    for (source, dest) in [(PathBuf::from(shell()), &exe), (library(), &lib)] {
        if fs::hard_link(&source, dest).is_err() {
            fs::copy(source, dest).unwrap();
        }
    }
    (exe, lib)
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn run_tool(tool: &str, args: &[&str]) -> Output {
    Command::new(python())
        .arg(root().join("tools/parity").join(tool))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap_or_else(|error| panic!("run {tool}: {error}"))
}

fn write_cases(path: &Path, count: usize, slow: Option<usize>) {
    let mut text = String::new();
    for index in 0..count {
        let source = if slow == Some(index) {
            "while(true){}".to_owned()
        } else {
            format!("print({index})")
        };
        text.push_str(&format!(
            "{{\"name\": \"synthetic_{index}\", \"args\": [\"-e\", {source:?}], \
             \"source\": {source:?}, \"positive\": true, \"timeout\": 1}}\n"
        ));
    }
    fs::write(path, text).unwrap();
}

#[test]
fn profile_audit_accepts_one_profile() {
    let dir = scratch("profile-ok");
    // Cargo test emits the cdylib in deps. Stage the two artifacts
    // from this test build together, even on a fresh target directory.
    let exe = dir.join("jsc");
    let lib = dir.join("libjsc_rs.so");
    for (source, dest) in [(PathBuf::from(shell()), &exe), (library(), &lib)] {
        if fs::hard_link(&source, dest).is_err() {
            fs::copy(source, dest).unwrap();
        }
    }
    let profile = Path::new(shell())
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    let audit = dir.join("profile.json");
    let output = run_tool(
        "profile.py",
        &[
            "--profile",
            profile,
            "--shell",
            exe.to_str().unwrap(),
            "--library",
            lib.to_str().unwrap(),
            "--json",
            audit.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let record = fs::read_to_string(&audit).unwrap();
    assert!(record.contains("\"candidate_shell\""));
    assert!(record.contains("\"candidate_library\""));
    assert!(record.contains("\"sha256\""));
    assert!(record.contains("\"profile_dir\""));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_audit_rejects_split_profiles() {
    let dir = scratch("profile-split");
    let foreign = dir.join("libjsc_rs.so");
    fs::write(&foreign, b"not the engine").unwrap();
    let output = run_tool(
        "profile.py",
        &["--shell", shell(), "--library", foreign.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("different profiles"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_audit_rejects_missing_library() {
    let dir = scratch("profile-missing");
    let missing = dir.join("libjsc_rs.so");
    let output = run_tool(
        "profile.py",
        &["--shell", shell(), "--library", missing.to_str().unwrap()],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("missing"), "{}", stderr(&output));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_audit_rejects_wrong_source() {
    let dir = scratch("profile-source");
    let (exe, lib) = stage_profile(&dir);
    let source = dir.join("source");
    fs::create_dir_all(&source).unwrap();
    Command::new("git")
        .args(["init", "-q"])
        .arg(&source)
        .status()
        .unwrap();
    Command::new("git")
        .args([
            "-C",
            source.to_str().unwrap(),
            "config",
            "user.email",
            "a@b.c",
        ])
        .status()
        .unwrap();
    fs::write(source.join("f"), "x").unwrap();
    Command::new("git")
        .args(["add", "."])
        .current_dir(&source)
        .status()
        .unwrap();
    Command::new("git")
        .args(["commit", "-qm", "one"])
        .current_dir(&source)
        .status()
        .unwrap();
    let pin = dir.join("pin.json");
    fs::write(
        &pin,
        "{\"webkit_revision\":\"0000000000000000000000000000000000000000\"}\n",
    )
    .unwrap();
    let output = run_tool(
        "profile.py",
        &[
            "--shell",
            exe.to_str().unwrap(),
            "--library",
            lib.to_str().unwrap(),
            "--source",
            source.to_str().unwrap(),
            "--pin",
            pin.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("WebKit source is at"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_audit_rejects_wrong_native_binary() {
    let dir = scratch("profile-native");
    let (exe, lib) = stage_profile(&dir);
    let pin = dir.join("pin.json");
    fs::write(
        &pin,
        format!("{{\"native_binary_sha256\":\"{}\"}}\n", "0".repeat(64)),
    )
    .unwrap();
    let output = run_tool(
        "profile.py",
        &[
            "--shell",
            exe.to_str().unwrap(),
            "--library",
            lib.to_str().unwrap(),
            "--native",
            shell(),
            "--pin",
            pin.to_str().unwrap(),
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("native shell does not match"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_audit_records_source_compiler_cpu_libraries() {
    let dir = scratch("profile-meta");
    let (exe, lib) = stage_profile(&dir);
    let pin = dir.join("pin.json");
    fs::write(&pin, "{}\n").unwrap();
    let audit = dir.join("profile.json");
    let output = run_tool(
        "profile.py",
        &[
            "--shell",
            exe.to_str().unwrap(),
            "--library",
            lib.to_str().unwrap(),
            "--native",
            shell(),
            "--pin",
            pin.to_str().unwrap(),
            "--root",
            root().to_str().unwrap(),
            "--json",
            audit.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let record = fs::read_to_string(&audit).unwrap();
    for key in [
        "\"source\"",
        "\"compiler\"",
        "\"cpu\"",
        "\"linked_libraries\"",
        "\"rustc\"",
    ] {
        assert!(record.contains(key), "missing {key}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gate_rejects_source_argv_disagreement() {
    let dir = scratch("source-mismatch");
    let cases = dir.join("cases.jsonl");
    write_cases(&cases, 11, None);
    let text = fs::read_to_string(&cases)
        .unwrap()
        .replacen("print(0)", "print(999)", 1);
    fs::write(&cases, text).unwrap();
    let output = run_tool(
        "gate.py",
        &[
            "--cases",
            cases.to_str().unwrap(),
            "--native",
            shell(),
            "--candidate",
            shell(),
            "--no-pin",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("source does not match"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gate_rejects_duplicate_cases() {
    let dir = scratch("duplicate");
    let cases = dir.join("cases.jsonl");
    write_cases(&cases, 11, None);
    let first = fs::read_to_string(&cases).unwrap();
    let first_line = first.lines().next().unwrap();
    fs::write(&cases, format!("{first}{first_line}\n")).unwrap();
    let output = run_tool(
        "gate.py",
        &[
            "--cases",
            cases.to_str().unwrap(),
            "--native",
            shell(),
            "--candidate",
            shell(),
            "--no-pin",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("duplicate"), "{}", stderr(&output));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gate_rejects_foreign_candidate_library() {
    let dir = scratch("foreign-library");
    let foreign = dir.join("libjsc_rs.so");
    fs::write(&foreign, b"not the engine").unwrap();
    let cases = dir.join("cases.jsonl");
    write_cases(&cases, 11, None);
    let output = run_tool(
        "gate.py",
        &[
            "--cases",
            cases.to_str().unwrap(),
            "--native",
            shell(),
            "--candidate",
            shell(),
            "--candidate-binary",
            shell(),
            "--candidate-library",
            foreign.to_str().unwrap(),
            "--no-pin",
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("different profiles"),
        "{}",
        stderr(&output)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gate_records_timeout_as_red() {
    let dir = scratch("timeout");
    // The wrapper sleeps only for the synthetic_0 source, so the remaining
    // cases finish. A timeout must be red, never a skip or a latency value.
    let wrapper = dir.join("slow-shell.sh");
    let shell_path = shell();
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\ncase \"$2\" in *while\\(true\\)*) sleep 5;; esac\nexec {shell_path:?} \"$@\"\n"
        ),
    )
    .unwrap();
    Command::new("chmod")
        .arg("+x")
        .arg(&wrapper)
        .output()
        .unwrap();
    let cases = dir.join("cases.jsonl");
    write_cases(&cases, 11, Some(0));
    let output = run_tool(
        "gate.py",
        &[
            "--cases",
            cases.to_str().unwrap(),
            "--native",
            wrapper.to_str().unwrap(),
            "--candidate",
            wrapper.to_str().unwrap(),
            "--no-pin",
        ],
    );
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("RED synthetic_0"),
        "{}",
        stderr(&output)
    );
    let rows: Vec<_> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect();
    assert_eq!(rows.len(), 11);
    assert!(rows[0].contains("\"timeout\""));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn gate_replay_requires_every_mode_row() {
    let (mode, total) = if cfg!(all(feature = "baseline-jit", feature = "dfg-tier")) {
        ("matrix", 55)
    } else {
        ("single", 11)
    };
    let dir = scratch("truncated-replay");
    let cases = dir.join("cases.jsonl");
    write_cases(&cases, 11, None);
    let capture = run_tool(
        "gate.py",
        &[
            "--cases",
            cases.to_str().unwrap(),
            "--native",
            shell(),
            "--candidate",
            shell(),
            "--no-pin",
            "--modes",
            mode,
        ],
    );
    assert!(capture.status.success(), "{}", stderr(&capture));
    let lines: Vec<_> = String::from_utf8(capture.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect();
    assert_eq!(lines.len(), total);
    let expected = dir.join("expected.jsonl");
    fs::write(&expected, lines[..total - 1].join("\n") + "\n").unwrap();
    let replay = run_tool(
        "gate.py",
        &[
            "--cases",
            cases.to_str().unwrap(),
            "--native",
            shell(),
            "--candidate",
            shell(),
            "--no-pin",
            "--modes",
            mode,
            "--expected",
            expected.to_str().unwrap(),
        ],
    );
    assert_eq!(replay.status.code(), Some(2), "{}", stderr(&replay));
    assert!(
        stderr(&replay).contains("missing cases"),
        "{}",
        stderr(&replay)
    );
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(all(feature = "baseline-jit", feature = "dfg-tier"))]
#[test]
fn gate_matrix_runs_fifty_five_pairs() {
    let dir = scratch("matrix");
    let cases = dir.join("cases.jsonl");
    write_cases(&cases, 11, None);
    let summary = dir.join("summary.json");
    let output = run_tool(
        "gate.py",
        &[
            "--cases",
            cases.to_str().unwrap(),
            "--native",
            shell(),
            "--candidate",
            shell(),
            "--no-pin",
            "--modes",
            "matrix",
            "--summary",
            summary.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let rows: Vec<_> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect();
    assert_eq!(rows.len(), 55);
    for mode in ["interpreter", "baseline", "dfg", "ftl", "auto"] {
        assert!(
            rows.iter()
                .any(|row| row.contains(&format!("\"mode\": \"{mode}\""))),
            "missing mode {mode}"
        );
    }
    let record = fs::read_to_string(&summary).unwrap();
    assert!(record.contains("\"total\": 55"), "{record}");
    assert!(record.contains("\"green\": 55"), "{record}");
    assert!(record.contains("\"cases\": 11"), "{record}");
    assert!(record.contains("\"pairs_per_case\": 5"), "{record}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn harness_partition_names_every_prerequisite() {
    let dir = scratch("partition");
    let report = dir.join("ignored.json");
    // Use a controlled tree. Adding a live differential test must not
    // invalidate a hard-coded count of every ignored test in the project.
    fs::create_dir(dir.join("nested")).unwrap();
    fs::write(
        dir.join("one.rs"),
        "#[ignore = \"WEBKIT_RELEASE and NATIVE_JSC\"]\n#[ignore]\n",
    )
    .unwrap();
    fs::write(
        dir.join("nested/two.rs"),
        "#[ignore]\n#[ignore = \"needs NATIVE_JSC\"]\n",
    )
    .unwrap();
    let output = run_tool(
        "harness.py",
        &[
            "--partition",
            dir.to_str().unwrap(),
            "--json",
            report.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let text = fs::read_to_string(&report).unwrap();
    assert!(text.contains("\"ignored\": 4"), "{text}");
    for (reason, count) in [
        ("KIT", 0),
        ("WEBKIT_RELEASE", 1),
        ("unstated", 2),
        ("NATIVE_JSC", 2),
    ] {
        assert!(
            text.contains(&format!("\"{reason}\": {{\n      \"count\": {count},")),
            "{text}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn harness_reports_unavailable_suite_with_reason() {
    let output = Command::new(python())
        .arg(root().join("tools/parity/harness.py"))
        .args(["--run", "speed-gate"])
        .env_remove("PARITY_PERF_DIR")
        .current_dir(root())
        .output()
        .expect("run harness.py");
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("unavailable") && stderr(&output).contains("PARITY_PERF_DIR"),
        "{}",
        stderr(&output)
    );
}
