// SPDX-License-Identifier: BSD-3-Clause

//! Synchronous `Iterator.prototype[Symbol.dispose]`.
//!
//! Disposal reads `return` once, skips undefined/null, and otherwise calls the
//! method with the original receiver. Its result is ignored, and getter or
//! call exceptions propagate unchanged. The method is a real VM function with
//! the native name, length and data descriptor.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test iterator_dispose -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function attempt(f) { try { return f(); } catch (e) { return e.name; } }
show("descriptor", () => { let d = Object.getOwnPropertyDescriptor(Iterator.prototype, Symbol.dispose); return [d.writable, d.enumerable, d.configurable, d.value.name, d.value.length]; });
show("getter", () => { let n = 0, o = {get return() { n++; return undefined; }}; let r1 = Iterator.prototype[Symbol.dispose].call(o); let r2 = Iterator.prototype[Symbol.dispose].call(o); return [r1, r2, n]; });
show("method", () => { let n = 0, o = {return() { n++; }}; let r1 = Iterator.prototype[Symbol.dispose].call(o); let r2 = Iterator.prototype[Symbol.dispose].call(o); return [r1, r2, n]; });
show("receiver", () => { let seen; let o = {return() { seen = this; }}; Iterator.prototype[Symbol.dispose].call(o); return seen === o; });
show("getter-throws", () => { let o = {get return() { throw new RangeError("getter"); }}; return attempt(() => Iterator.prototype[Symbol.dispose].call(o)); });
show("method-throws", () => { let o = {return() { throw new RangeError("method"); }}; return attempt(() => Iterator.prototype[Symbol.dispose].call(o)); });
show("noncallable", () => attempt(() => Iterator.prototype[Symbol.dispose].call({return: 1})));
show("nullish", () => [attempt(() => Iterator.prototype[Symbol.dispose].call(null)), attempt(() => Iterator.prototype[Symbol.dispose].call(undefined))]);
show("primitive", () => Iterator.prototype[Symbol.dispose].call(5));
show("cross-realm", () => { let g = createGlobalObject(); let d = g.Iterator.prototype[Symbol.dispose]; let n = 0, o = {return() { n++; }}; return [g.Symbol.dispose === Symbol.dispose, d.call(o), n]; });
"#;

const EXPECTED: &str = r#"descriptor:[true,false,true,"[Symbol.dispose]",0]
getter:[null,null,2]
method:[null,null,2]
receiver:true
getter-throws:"RangeError"
method-throws:"RangeError"
noncallable:"TypeError"
nullish:["TypeError","TypeError"]
primitive:undefined
cross-realm:[true,null,1]
"#;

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
fn iterator_dispose_prints_what_the_native_shell_printed() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("fixed iterator dispose", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn iterator_dispose_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_same_output("iterator dispose", &expected, &actual);
}
