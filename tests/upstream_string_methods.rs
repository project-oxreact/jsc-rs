// SPDX-License-Identifier: BSD-3-Clause

//! Live comparisons for the repeat/pad/case/fromCharCode builtins.
//!
//! The stress cases are read from `WEBKIT_SOURCE`, so no checkout path is
//! committed. Only the supported files are run: their only harness dependency
//! is `testLoopCount`, which the test supplies.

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
        .expect("run string shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&std::path::Path>, path: &std::path::Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run string shell")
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
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn native_repeat_pad_case_and_constructor_builtins() {
    let (native, lib) = native_shell();

    let source = r#"
        function units(s) {
            let result = '';
            for (let i = 0; i < s.length; i++) {
                if (i) result += ',';
                result += s.charCodeAt(i);
            }
            return result;
        }
        print('ab'.repeat(3), units(''.repeat(10)), units('x'.repeat(0)));
        print('x'.padStart(5, 'ab'), 'x'.padEnd(5, 'ab'), 'x'.padStart(5), 'x'.padEnd(5, ''));
        print('x'.padStart(5.9, '12'), 'x'.padEnd('5', 123), 'x'.padStart(NaN));
        print(units('ABC'.toLowerCase()), units('abc'.toUpperCase()), units('\u00DF'.toUpperCase()));
        print(units('\u0130'.toLowerCase()), units('\u03A3'.toLowerCase()));
        print(units('A\u03A3'.toLowerCase()), units('A\u03A3A'.toLowerCase()));
        print(units(String.fromCharCode(65, 66, 0x1F600, -1, 65.9, NaN)));
        print(units(String.fromCharCode()), units(String.fromCodePoint()));
        print(units(String.fromCodePoint(0x41, 0x1F600, 0x10FFFF, 0xD800)));
    "#;

    let expected = run_script(&native, Some(&lib), source);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(
        String::from_utf8(actual.stdout).unwrap(),
        String::from_utf8(expected.stdout).unwrap()
    );
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn current_stress_lower_and_upper_case_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();

    for name in ["to-lower-case.js", "to-upper-case.js"] {
        let path = source_root.join("JSTests/stress").join(name);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        let script = format!("var testLoopCount = 8;\n{text}");
        let temporary =
            std::env::temp_dir().join(format!("jsc-rs-stress-{}-{name}", std::process::id()));
        std::fs::write(&temporary, script).expect("write stress script");

        let expected = run_file(&native, Some(&lib), &temporary);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &temporary);
        let _ = std::fs::remove_file(&temporary);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
    }
}
