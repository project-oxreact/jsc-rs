// SPDX-License-Identifier: BSD-3-Clause
//! Exercise the real shell only through the caller's bounded Rust wrapper.
fn shell(args: &[&str]) -> (bool, String, String) {
    let output = std::process::Command::new(
        std::env::var_os("RUST_SHELL").expect("set RUST_SHELL to the bounded wrapper"),
    )
    .arg(env!("CARGO_BIN_EXE_jsc"))
    .args(args)
    .output()
    .unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
#[ignore = "requires bounded RUST_SHELL"]
fn refuse_conflicting_tiers_and_orphan_stats() {
    for (flags, expected) in [
        (
            &["--ftl-jit-stats"][..],
            "--ftl-jit-stats requires --ftl-jit",
        ),
        (&["--ftl-jit", "--baseline-jit"][..], "cannot be combined"),
        (
            &["--ftl-jit", "--baseline-request=entry"][..],
            "cannot be combined",
        ),
        (
            &["--ftl-jit", "--baseline-profile"][..],
            "cannot be combined",
        ),
        (
            &["--ftl-jit", "--baseline-report"][..],
            "cannot be combined",
        ),
        (
            &["--baseline-jit-stats", "--ftl-jit"][..],
            "cannot be combined",
        ),
    ] {
        let mut args = flags.to_vec();
        args.extend(["-e", "print(42)"]);
        let (ok, out, err) = shell(&args);
        assert!(!ok && out.is_empty() && err.contains(expected), "{err}");
    }
}

#[cfg(not(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64")))]
#[test]
#[ignore = "requires bounded RUST_SHELL"]
fn refuse_unavailable_ftl() {
    let (ok, out, err) = shell(&["--ftl-jit", "-e", "print(42)"]);
    let reason = if cfg!(feature = "baseline-jit") {
        "Linux x86-64"
    } else {
        "--features baseline-jit"
    };
    assert!(!ok && out.is_empty() && err.contains(reason), "{err}");
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
mod native {
    use super::*;
    const LOOP: &str =
        "function f(n){let i=0;let s=0;while(i<n){s=s+i;i=i+1}return s}print(f(560))";
    #[test]
    #[ignore = "requires bounded RUST_SHELL"]
    fn actual_machine_entries_and_opt_in_stats() {
        for flags in [&[][..], &["--ftl-jit"][..]] {
            let mut args = flags.to_vec();
            args.extend(["-e", LOOP]);
            assert_eq!(shell(&args), (true, "156520\n".into(), String::new()));
        }
        for mode in [&[][..], &["-m"][..]] {
            let mut args = mode.to_vec();
            args.extend(["--ftl-jit", "--ftl-jit-stats", "-e", LOOP]);
            let (ok, out, err) = shell(&args);
            assert!(ok, "{err}");
            assert_eq!(out, "156520\n");
            assert!(err.starts_with("ftl-jit: "), "{err}");
            for expected in [
                "compiled=1",
                "calls=1",
                "entries=2",
                "osr=1",
                "returns=1",
                "errors=0",
            ] {
                assert!(err.split_whitespace().any(|s| s == expected), "{err}");
            }
        }
    }

    #[test]
    #[ignore = "requires bounded RUST_SHELL"]
    fn shell_reports_native_budget_exit_without_output() {
        // Seven instructions per iteration after local copy elimination.
        // Stop after OSR and before the 560th iteration completes.
        let args = ["--max-instructions", "3700", "-e", LOOP];
        let (ok, out, expected) = shell(&args);
        assert!(!ok && out.is_empty());
        let mut flags = vec!["--ftl-jit", "--ftl-jit-stats"];
        flags.extend(args);
        let (ok, out, err) = shell(&flags);
        assert!(!ok && out.is_empty());
        assert!(
            err.contains("budget_exits=1") && err.ends_with(&expected),
            "{err} {expected}"
        );
    }
}

#[cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]
#[path = "ftl/double_cli.rs"]
mod doubles;
