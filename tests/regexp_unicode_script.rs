// SPDX-License-Identifier: BSD-3-Clause

//! Script and Script_Extensions property escapes in `u` mode through the shell.
//!
//! The corpus covers long and short aliases, Common and Inherited characters,
//! ScriptExtensions overrides, Unknown, complements, negated character classes,
//! case folding and astral code points. The pinned Script-unknown stress is run
//! unchanged. The ignore-case stress is bounded to its `u`-mode prefix because
//! the `v` matcher does not yet accept script property escapes.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   WEBKIT_SOURCE=/path/to/WebKit \
//!   cargo test --test regexp_unicode_script -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run JavaScript shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run JavaScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_same_output(label: &str, expected: &Output, actual: &Output) {
    assert_success(&format!("native {label}"), expected);
    assert_success(&format!("rust {label}"), actual);
    assert_eq!(
        String::from_utf8(actual.stdout.clone()).unwrap(),
        String::from_utf8(expected.stdout.clone()).unwrap(),
        "{label}"
    );
}

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn rust_shell() -> &'static OsStr {
    OsStr::new(env!("CARGO_BIN_EXE_jsc"))
}

fn webkit_stress(name: &str) -> PathBuf {
    PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress")
    .join(name)
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_script_and_extension_corpus_matches_native() {
    let script = r#"
function text(codePoint) {
    return codePoint <= 0xffff
        ? String.fromCharCode(codePoint)
        : String.fromCodePoint(codePoint);
}
const aliases = [
    "Latin", "Latn", "Greek", "Grek", "Common", "Zyyy", "Inherited", "Zinh",
    "Arabic", "Han", "Hani", "Unknown", "Zzzz", "Deseret", "Dsrt", "Syriac",
];
const codePoints = [
    0x41, 0x61, 0xe9, 0x17f, 0x212a, 0x3bc, 0xb5, 0x301, 0x200d,
    0x640, 0x3005, 0x0378, 0x1f600, 0x10400, 0x10428, 0x20000, 0xe0000, 0x10ffff,
];
for (const alias of aliases) {
    for (const codePoint of codePoints) {
        const input = text(codePoint);
        for (const flags of ["u", "iu"]) {
            for (const pattern of [
                "\\p{Script=" + alias + "}",
                "\\P{Script=" + alias + "}",
                "\\p{Script_Extensions=" + alias + "}",
                "\\P{Script_Extensions=" + alias + "}",
                "[^\\p{Script_Extensions=" + alias + "}]",
            ]) {
                print([alias, codePoint.toString(16), flags, pattern,
                       new RegExp("^(?:" + pattern + ")$", flags).test(input)].join(":"));
            }
        }
    }
}
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("script and Script_Extensions corpus", &expected, &actual);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_script_unknown_stress_matches_native() {
    let path = webkit_stress("regexp-property-escape-script-unknown.js");
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(rust_shell(), None, &path);
    assert_same_output(
        "regexp-property-escape-script-unknown.js",
        &expected,
        &actual,
    );
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_ignore_case_u_mode_property_subset_matches_native() {
    let path = webkit_stress("regexp-unicode-property-escape-ignore-case.js");
    let source = fs::read_to_string(&path).expect("read pinned ignore-case stress");

    let flags_pinned = r#"for (const flags of ["iu", "iv"])"#;
    let flags_u = r#"for (const flags of ["iu"])"#;
    assert!(
        source.contains(flags_pinned),
        "pinned stress no longer contains {flags_pinned}"
    );
    let source = source.replacen(flags_pinned, flags_u, 1);

    let v_mode = "// In v mode, \\P{...} and [^...] are complemented after case folding";
    assert!(
        source.contains(v_mode),
        "pinned stress no longer contains the v-mode marker"
    );
    let source = &source[..source.find(v_mode).expect("v-mode marker")];

    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), source);
    let actual = run_script(rust_shell(), None, source);
    assert_same_output(
        "regexp-unicode-property-escape-ignore-case.js u-mode subset",
        &expected,
        &actual,
    );
}
