// SPDX-License-Identifier: BSD-3-Clause
//! Catchable array mutation errors on frozen, sealed and non-extensible arrays.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? array[index] : 'H';
        result += ',';
    }
    return result + ']';
}
var a = []; Object.freeze(a);
try { a.pop(); } catch (e) { print('pop-empty-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = []; Object.freeze(a);
try { a.push(1); } catch (e) { print('push-empty-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = []; Object.freeze(a);
try { a.push(); } catch (e) { print('push0-empty-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = []; Object.freeze(a);
try { a.shift(); } catch (e) { print('shift-empty-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = []; Object.freeze(a);
try { a.unshift(1); } catch (e) { print('unshift-empty-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2]; Object.freeze(a);
try { a.pop(); } catch (e) { print('pop-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2]; Object.freeze(a);
try { a.shift(); } catch (e) { print('shift-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2, 3]; Object.freeze(a);
try { a.shift(); } catch (e) { print('shift-frozen3:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2]; Object.freeze(a);
try { a.unshift(0); } catch (e) { print('unshift-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2]; Object.freeze(a);
try { a.reverse(); } catch (e) { print('reverse-frozen:' + e.name + '|' + e.message + '|' + state(a)); }
a = []; Object.seal(a);
try { a.push(1); } catch (e) { print('push-sealed-empty:' + e.name + '|' + e.message + '|' + state(a)); }
a = []; Object.preventExtensions(a);
try { a.push(1); } catch (e) { print('push-nonext-empty:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1]; Object.seal(a);
try { a.pop(); } catch (e) { print('pop-sealed:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2]; Object.seal(a);
try { a.shift(); } catch (e) { print('shift-sealed:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2]; Object.seal(a);
try { a.reverse(); print('reverse-sealed:ok|' + state(a)); } catch (e) { print('reverse-sealed:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, 2]; Object.preventExtensions(a);
try { a.reverse(); print('reverse-nonext:ok|' + state(a)); } catch (e) { print('reverse-nonext:' + e.name + '|' + e.message + '|' + state(a)); }
a = [1, , 3]; Object.freeze(a);
try { print('join-frozen:' + a.join('-')); } catch (e) { print('join-frozen:' + e.name + '|' + e.message); }
var ok = true;
for (let i = 0; i < 15; i++) {
    a = []; Object.freeze(a);
    try { a.pop(); ok = false; } catch (e) {}
}
print('pop-empty-frozen-regression:' + ok);
"#;

const EXPECTED: &[&str] = &[
    "pop-empty-frozen:TypeError|Attempted to assign to readonly property.|len=0[]",
    "push-empty-frozen:TypeError|Attempted to assign to readonly property.|len=0[]",
    "push0-empty-frozen:TypeError|Attempted to assign to readonly property.|len=0[]",
    "shift-empty-frozen:TypeError|Attempted to assign to readonly property.|len=0[]",
    "unshift-empty-frozen:TypeError|Attempted to assign to readonly property.|len=0[]",
    "pop-frozen:TypeError|Unable to delete property.|len=2[1,2,]",
    "shift-frozen:TypeError|Attempted to assign to readonly property.|len=2[1,2,]",
    "shift-frozen3:TypeError|Attempted to assign to readonly property.|len=3[1,2,3,]",
    "unshift-frozen:TypeError|Attempted to assign to readonly property.|len=2[1,2,]",
    "reverse-frozen:TypeError|Attempted to assign to readonly property.|len=2[1,2,]",
    "push-sealed-empty:TypeError|Attempted to assign to readonly property.|len=0[]",
    "push-nonext-empty:TypeError|Attempted to assign to readonly property.|len=0[]",
    "pop-sealed:TypeError|Unable to delete property.|len=1[1,]",
    "shift-sealed:TypeError|Unable to delete property.|len=2[2,2,]",
    "reverse-sealed:ok|len=2[2,1,]",
    "reverse-nonext:ok|len=2[2,1,]",
    "join-frozen:1--3",
    "pop-empty-frozen-regression:true",
];

fn run(source: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", source])
        .output()
        .expect("run rust shell")
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_native(shell: &OsStr, lib: &std::path::Path, source: &str) -> Output {
    Command::new("timeout")
        .arg(TIMEOUT)
        .arg(shell)
        .env("LD_LIBRARY_PATH", lib)
        .args(["-e", source])
        .output()
        .expect("run native shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn frozen_and_sealed_array_methods_report_catchable_errors() {
    let output = run(SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    let actual = actual.lines().collect::<Vec<_>>();
    assert_eq!(actual, EXPECTED);
}

#[test]
fn array_pop_empty_frozen_stress_regression() {
    let output = run(r#"
        function shouldBe(actual, expected) {
            if (actual !== expected) throw new Error('bad value: ' + actual);
        }
        function escape(e) {}
        function opt() {
            for (let i = 0; i < 15; i++) {
                const v54 = [];
                Object.freeze(v54);
                try {
                    v54.pop();
                    escape(1);
                    return false;
                } catch (e) {
                    escape(e);
                }
            }
            return true;
        }
        shouldBe(opt(), true);
        print('ok');
        "#);
    assert_success("rust stress", &output);
    assert_eq!(output.stdout, b"ok\n");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn frozen_and_sealed_array_methods_match_native() {
    let (native, lib) = native_shell();
    let expected = run_native(&native, &lib, SCRIPT);
    let actual = run(SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn uncaught_array_error_matches_native_first_line() {
    let (native, lib) = native_shell();
    let source = "var a=[]; Object.freeze(a); a.pop();";
    let expected = run_native(&native, &lib, source);
    let actual = run(source);
    assert!(!expected.status.success());
    assert!(!actual.status.success());
    let line = |output: &Output, stderr: bool| {
        let bytes = if stderr {
            &output.stderr
        } else {
            &output.stdout
        };
        String::from_utf8_lossy(bytes)
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(
        line(&actual, true),
        "Exception: TypeError: Attempted to assign to readonly property."
    );
    assert_eq!(line(&expected, false), line(&actual, true));
}
