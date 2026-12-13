// SPDX-License-Identifier: BSD-3-Clause

//! `Symbol.prototype.description`: the accessor descriptor, getter metadata,
//! primitive and wrapper receivers, invalid receivers, assignment refusals and
//! the borrowed `.call` form. The pinned `symbol-description.js` stress runs
//! unmodified; the identity stress is bounded to 100 iterations.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(label, fn) {
    try { print(label + ":" + JSON.stringify(fn())); }
    catch (e) { print(label + ":" + e.name + ":" + JSON.stringify(e.message)); }
}
const s0 = Symbol("Cocoa");
const s1 = Symbol("");
const s2 = Symbol();
const getter = Object.getOwnPropertyDescriptor(Symbol.prototype, "description").get;
show("primitive", () => [s0.description, s1.description, s2.description]);
show("wrapper", () => [Object(s0).description, Object(s1).description, Object(s2).description]);
show("descriptor", () => {
    let d = Object.getOwnPropertyDescriptor(Symbol.prototype, "description");
    return [typeof d.get, d.set === undefined, d.enumerable, d.configurable];
});
show("metadata", () => [
    getter.name,
    getter.length,
    Object.getPrototypeOf(getter) === Function.prototype,
    Object.getOwnPropertyNames(getter).join(",")
]);
show("nameDescriptor", () => Object.getOwnPropertyDescriptor(getter, "name"));
show("lengthDescriptor", () => Object.getOwnPropertyDescriptor(getter, "length"));
show("getterIdentity", () => getter === Object.getOwnPropertyDescriptor(Symbol.prototype, "description").get);
show("descriptorsObject", () => {
    let all = Object.getOwnPropertyDescriptors(Symbol.prototype);
    return [typeof all.description.get, all.description.set === undefined];
});
show("callPrimitive", () => getter.call(s0));
show("callEmptyWrapper", () => getter.call(Object(s1)));
show("callNoDescription", () => getter.call(s2));
show("callSymbolPrototype", () => getter.call(Symbol.prototype));
show("callObject", () => getter.call({}));
show("callNull", () => getter.call(null));
show("callUndefined", () => getter.call(undefined));
show("callNumber", () => getter.call(42));
show("callFraction", () => getter.call(42.195));
show("callString", () => getter.call("Hello"));
show("callBoolean", () => getter.call(false));
show("callArray", () => getter.call([]));
show("callFunction", () => getter.call(function () {}));
show("changedPrototype", () => {
    let wrapper = Object(s0);
    wrapper.__proto__ = {};
    return getter.call(wrapper);
});
show("strictPrimitiveAssign", () => {
    "use strict";
    s0.description = "Matcha";
});
show("strictWrapperAssign", () => {
    "use strict";
    let wrapper = Object(s0);
    wrapper.description = "Matcha";
});
"#;

const EXPECTED: &[&str] = &[
    r#"primitive:["Cocoa","",null]"#,
    r#"wrapper:["Cocoa","",null]"#,
    r#"descriptor:["function",true,false,true]"#,
    r#"metadata:["get description",0,true,"length,name"]"#,
    r#"nameDescriptor:{"value":"get description","writable":false,"enumerable":false,"configurable":true}"#,
    r#"lengthDescriptor:{"value":0,"writable":false,"enumerable":false,"configurable":true}"#,
    "getterIdentity:true",
    r#"descriptorsObject:["function",true]"#,
    r#"callPrimitive:"Cocoa""#,
    r#"callEmptyWrapper:"""#,
    "callNoDescription:undefined",
    r#"callSymbolPrototype:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callObject:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callNull:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callUndefined:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callNumber:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callFraction:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callString:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callBoolean:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callArray:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"callFunction:TypeError:"Symbol.prototype.description requires that |this| be a symbol or a symbol object""#,
    r#"changedPrototype:"Cocoa""#,
    r#"strictPrimitiveAssign:TypeError:"Attempted to assign to readonly property.""#,
    r#"strictWrapperAssign:TypeError:"Attempted to assign to readonly property.""#,
];

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native =
        std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the bounded jsc wrapper");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Symbol description shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .arg(path)
        .output()
        .expect("run Symbol description file")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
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
fn description_getter_matches_the_expected_transcript() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("rust Symbol description", &output);
    let actual = String::from_utf8(output.stdout).expect("rust stdout is UTF-8");
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn description_getter_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(rust_shell(), None, SCRIPT);
    assert_success("native Symbol description", &expected);
    assert_success("rust Symbol description", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_symbol_description_matches_native() {
    let path = webkit_stress("symbol-description.js");
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(rust_shell(), None, &path);
    assert_success("native symbol-description.js", &expected);
    assert_success("rust symbol-description.js", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_symbol_description_identity_matches_native() {
    let path = webkit_stress("symbol-description-identity.js");
    let source = fs::read_to_string(&path).expect("read symbol description identity stress");
    let bounded = source.replacen("i < 1e4", "i < 100", 1);
    assert_ne!(source, bounded, "pinned stress loop marker is missing");
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), &bounded);
    let actual = run_script(rust_shell(), None, &bounded);
    assert_success("native symbol-description-identity.js", &expected);
    assert_success("rust symbol-description-identity.js", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}
