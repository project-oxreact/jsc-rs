// SPDX-License-Identifier: BSD-3-Clause
//! `Map` and `Set` construction and the `get`, `set`, `has`, `add`, `delete`,
//! `clear` and `size` primitives through the shell.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test collections_vm -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` is unset or wrong, and kills a shell that
//! outlives its timeout.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "basics",
        include_str!("collections_vm/basics.js"),
        include_str!("collections_vm/basics.txt"),
    ),
    (
        "keys",
        include_str!("collections_vm/keys.js"),
        include_str!("collections_vm/keys.txt"),
    ),
    (
        "errors",
        include_str!("collections_vm/errors.js"),
        include_str!("collections_vm/errors.txt"),
    ),
    (
        "pressure",
        include_str!("collections_vm/pressure.js"),
        include_str!("collections_vm/pressure.txt"),
    ),
];

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_ours(script), *expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let mut command = Command::new(native_jsc());
    command
        .args(["-e", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        command.env("LD_LIBRARY_PATH", PathBuf::from(release).join("lib"));
    }
    let mut child = command.spawn().expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_native(script);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_ours(script), native, "{name}");
    }
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

#[test]
fn exceptions_unwind_to_the_nearest_handler() {
    let source = r#"
        function inner(x){ return x.get(1) }
        function middle(x){ var r = inner(x); print('unreachable'); return r }
        var caught = 'none';
        try { middle(new Set()) } catch (e) { caught = e.name + ': ' + e.message }
        caught
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "TypeError: x.get is not a function. (In 'x.get(1)', 'x.get' is undefined)"
    );
}

#[test]
fn uncaught_constructor_error_is_reported_by_the_shell() {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", "Map()"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(
        text.contains("calling Map constructor without new is invalid"),
        "{text}"
    );
}

#[test]
fn shadowed_names_are_not_the_builtins() {
    let result = eval("var Map = {get: 1}; var Set = 4; typeof Map.get + typeof Set").unwrap();
    assert_eq!(result.to_string(), "numbernumber");
    assert!(eval("var Map = 3; new Map()").is_err());
}

#[test]
fn collections_larger_than_the_limit_are_rejected_not_truncated() {
    // The sources are read element by element, so one past the limit throws
    // before anything is stored. (Native has no limit; see the module notes.)
    let source = r#"
        var r = 'none';
        try { new Set(new Array(1048577)) } catch (e) { r = e.name + ': ' + e.message }
        r
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "RangeError: Out of memory"
    );
    assert_eq!(
        eval("var a = []; a.length = 1048576; new Set(a).size")
            .unwrap()
            .to_string(),
        "1"
    );
}

#[test]
fn collection_constructor_aliases_keep_their_identity() {
    let source = r#"
        var M = Map, S = Set;
        M === Map && S === Set && M !== S &&
            new M() instanceof Map && new S() instanceof Set &&
            new Map() instanceof M && new Set() instanceof S
    "#;
    assert_eq!(eval(source).unwrap().to_string(), "true");
}

#[test]
fn invalid_callback_throws_even_for_an_empty_map() {
    let source = "var name; try { new Map().forEach(1) } catch (e) { name = e.name } name";
    assert_eq!(eval(source).unwrap().to_string(), "TypeError");
}

#[test]
fn weak_constructors_have_distinct_brands() {
    assert_eq!(eval("let m=new WeakMap(),s=new WeakSet();m instanceof WeakMap && s instanceof WeakSet && !(m instanceof Map) && !(s instanceof Set)").unwrap().to_string(),"true");
}

#[test]
fn custom_adders_are_captured_once_and_receive_the_new_collection() {
    let script = r#"
        var seen = '', observed;
        var input = [1, 2];
        Set.prototype.add = function (value) {
            observed = this;
            seen += value;
            Set.prototype.add = 0;
            if (value === 1) input.push(3);
        };
        var result = new Set(input);
        try { new Set([]); } catch (e) { seen += e.name; }
        seen + ':' + (result === observed) + ':' + result.size + ':' + new Set(null).size
    "#;
    assert_eq!(eval(script).unwrap().to_string(), "123TypeError:true:0:0");
}
