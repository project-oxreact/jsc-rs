// SPDX-License-Identifier: BSD-3-Clause
use std::process::{Command, Output};

fn shell(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shell_modules"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn module_flags_use_the_same_registry_for_static_and_dynamic_imports() {
    for input in [vec!["-m", "entry.js"], vec!["--module-file=entry.js"]] {
        let mut args = vec!["--module-source", "answer.js=answer.js"];
        args.extend(input);
        let out = shell(&args);
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, b"dependency\n42 42 entry.js\n");
    }
}

#[test]
fn imports_do_not_open_adjacent_files() {
    for (args, reason) in [
        (vec!["-m", "entry.js"], "cannot resolve"),
        (
            vec!["--module-source", "entry.js=answer.js", "-m", "entry.js"],
            "duplicate entry",
        ),
        (
            vec![
                "--module-source",
                "../answer.js=answer.js",
                "-m",
                "entry.js",
            ],
            "invalid virtual",
        ),
        (
            vec!["--module-source", "x=answer.js", "-e", ""],
            "requires -m",
        ),
    ] {
        let out = shell(&args);
        assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(reason),
            "{out:?}"
        );
    }
}

#[test]
fn pending_rejected_and_fulfilled_modules() {
    let pending = shell(&[
        "-m",
        "--print-result",
        "-e",
        "print(1); await new Promise(()=>{}); print(2)",
    ]);
    assert!(pending.status.success(), "{pending:?}");
    assert_eq!(pending.stdout, b"1\n");
    let rejected = shell(&["-m", "-e", "await Promise.reject('reason')"]);
    assert!(!rejected.status.success());
    assert_eq!(rejected.stderr, b"Exception: reason\n");
    let out = shell(&[
        "-m",
        "-d",
        "--print-result",
        "-e",
        "print(await 42); export const tag=1",
    ]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\nundefined\n");
    assert!(String::from_utf8_lossy(&out.stderr).contains("op_enter"));
    let limited = shell(&["-m", "--max-instructions", "100", "-e", "while(true){}"]);
    assert!(!limited.status.success());
    assert!(String::from_utf8_lossy(&limited.stderr).contains("BudgetExceeded"));
}
