// SPDX-License-Identifier: BSD-3-Clause
//! Catchable host errors for numeric and string builtins.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&std::path::Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run host error shell")
}

fn first_line(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn first_stdout_line(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

const CAUGHT_SCRIPT: &str = r#"
try { let n=1; n.toFixed(101); } catch(e) { print(e.name+'|'+e.message); }
try { let n=1; n.toExponential(101); } catch(e) { print(e.name+'|'+e.message); }
try { let n=1; n.toPrecision(0); } catch(e) { print(e.name+'|'+e.message); }
try { let n=1; n.toString(1); } catch(e) { print(e.name+'|'+e.message); }
try { let n=1; n.toString(37); } catch(e) { print(e.name+'|'+e.message); }
try { let b=true; b.toFixed(2); } catch(e) { print(e.name+'|'+e.message); }
try { let s='x'; s.toPrecision(2); } catch(e) { print(e.name+'|'+e.message); }
try { let o={}; o.toExponential(2); } catch(e) { print(e.name+'|'+e.message); }
try { let n=null; n.toFixed(2); } catch(e) { print(e.name+'|'+e.message); }
try { let n; n.toFixed(2); } catch(e) { print(e.name+'|'+e.message); }
let calls=0;
try { let n=null; n.toPrecision(++calls); } catch(e) { print(e.name, calls); }
try { let n; n.toExponential(++calls); } catch(e) { print(e.name, calls); }
try { let s='x'; s.toFixed(101); } catch(e) { print(e.name+'|'+e.message); }
try { 'x'.repeat(-1); } catch(e) { print(e.name+'|'+e.message); }
try { 'x'.repeat(Infinity); } catch(e) { print(e.name+'|'+e.message); }
try { String.fromCodePoint(0x110000); } catch(e) { print(e.name+'|'+e.message); }
try { String.fromCodePoint(-1); } catch(e) { print(e.name+'|'+e.message); }
try { String.fromCodePoint(1.5); } catch(e) { print(e.name+'|'+e.message); }
print(Infinity.toExponential(101), NaN.toPrecision(101));
print('x'.toString(1), true.toString(1));
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn caught_host_errors_match_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CAUGHT_SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, CAUGHT_SCRIPT);
    assert!(
        expected.status.success() && expected.stderr.is_empty(),
        "native: {expected:?}"
    );
    assert!(
        actual.status.success() && actual.stderr.is_empty(),
        "rust: {actual:?}"
    );
    assert_eq!(actual.stdout, expected.stdout);
}

const UNCAUGHT_CASES: &[(&str, &str)] = &[
    (
        "let n=1; n.toFixed(101);",
        "Exception: RangeError: toFixed() argument must be between 0 and 100",
    ),
    (
        "let n=1; n.toExponential(101);",
        "Exception: RangeError: toExponential() argument must be between 0 and 100",
    ),
    (
        "let n=1; n.toPrecision(0);",
        "Exception: RangeError: toPrecision() argument must be between 1 and 100",
    ),
    (
        "let n=1; n.toString(1);",
        "Exception: RangeError: toString() radix argument must be between 2 and 36",
    ),
    (
        "'x'.repeat(-1);",
        "Exception: RangeError: String.prototype.repeat argument must be greater than or equal to 0 and not be Infinity",
    ),
    (
        "String.fromCodePoint(-1);",
        "Exception: RangeError: Arguments contain a value that is out of range of code points",
    ),
    (
        "let b=true; b.toFixed(2);",
        "Exception: TypeError: b.toFixed is not a function. (In 'b.toFixed(2)', 'b.toFixed' is undefined)",
    ),
];

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn uncaught_host_errors_match_native_first_line() {
    let (native, lib) = native_shell();
    for (source, first) in UNCAUGHT_CASES {
        let expected = run_script(&native, Some(&lib), source);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert!(!expected.status.success(), "native succeeded: {source}");
        assert!(!actual.status.success(), "rust succeeded: {source}");
        assert_eq!(first_line(&actual), *first, "{source}");
        assert_eq!(first_stdout_line(&expected), *first, "{source}");
    }
}
