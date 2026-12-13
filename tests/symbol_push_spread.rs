// SPDX-License-Identifier: BSD-3-Clause

//! `Array.prototype.push` with spread arguments, including symbol properties
//! collected by `Object.getOwnPropertySymbols`.
//!
//! The virtual array method has no function value for the generic varargs
//! call. A concrete shadow keeps the normal call path, while the intrinsic
//! path consumes the already-materialized spread list through array storage.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test symbol_push_spread -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
let s = Symbol("a"), t = Symbol("b");
let o = {plain: 3};
o[s] = 1;
o[t] = 2;
let names = Object.getOwnPropertyNames(o);
names.push(...Object.getOwnPropertySymbols(o));
print(names.length, names[0], typeof names[1], typeof names[2], names[1] === s, o.hasOwnProperty(names[1]));
let a = [];
print(a.push(...[1, 2]), a.length, a.join());
let empty = [];
print(empty.push(...[]), empty.length);
let shadowed = [1];
shadowed.push = function (x) { return this[0] + x; };
print(shadowed.push(...[8]));
let mixed = [];
print(mixed.push(0, ...[1, 2], 3), mixed.join());
"#;

const EXPECTED: &str = "3 plain symbol symbol true true\n2 2 1,2\n0 0\n9\n4 0,1,2,3\n";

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

#[test]
fn push_spread_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed push spread", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn push_spread_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("push spread", &expected, &actual);
}
