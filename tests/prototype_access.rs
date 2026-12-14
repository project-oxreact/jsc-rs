// SPDX-License-Identifier: BSD-3-Clause
//! First-class access to the realm's constructor prototypes.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
print('array-type:' + typeof Array.prototype);
print('array-same:' + (Array.prototype === Array.prototype));
print('array-computed:' + (Array['prototype'] === Array.prototype));
print('array-array:' + Array.isArray(Array.prototype));
print('array-length:' + Array.prototype.length);
print('object-type:' + typeof Object.prototype);
print('object-same:' + (Object.prototype === Object.prototype));
print('number-type:' + typeof Number.prototype);
print('string-type:' + typeof String.prototype);
print('boolean-type:' + typeof Boolean.prototype);
print('proto-array-object:' + (Object.getPrototypeOf(Array.prototype) === Object.prototype));
print('proto-object-null:' + (Object.getPrototypeOf(Object.prototype) === null));
print('proto-string-object:' + (Object.getPrototypeOf(String.prototype) === Object.prototype));
print('proto-number-object:' + (Object.getPrototypeOf(Number.prototype) === Object.prototype));
print('proto-boolean-object:' + (Object.getPrototypeOf(Boolean.prototype) === Object.prototype));
print('instance-array:' + ([].__proto__ === Array.prototype));
print('instance-object:' + (({}).__proto__ === Object.prototype));
var numberValue = 1.5;
var stringValue = 'text';
var booleanValue = true;
print('instance-number:' + (numberValue.__proto__ === Number.prototype));
print('instance-string:' + (stringValue.__proto__ === String.prototype));
print('instance-boolean:' + (booleanValue.__proto__ === Boolean.prototype));
print('string-length:' + String.prototype.length);
Array.prototype.marker = 1;
var arrayValue = [];
print('array-inherit:' + arrayValue.marker);
Array.prototype.marker = 2;
print('array-mutate:' + arrayValue.marker);
delete Array.prototype.marker;
print('array-delete:' + arrayValue.marker);
Object.prototype.marker = 5;
print('object-inherit:' + ({}).marker);
print('array-object-inherit:' + ([]).marker);
print('number-object-inherit:' + numberValue.marker);
Number.prototype.marker = 7;
print('number-inherit:' + numberValue.marker);
String.prototype.marker = 8;
print('string-inherit:' + stringValue.marker);
Boolean.prototype.marker = 9;
print('boolean-inherit:' + booleanValue.marker);
Array.prototype[0] = 'z';
print('array-prototype-index:' + Array.prototype[0] + ':' + Array.prototype.length);
print('array-instance-inherit:' + ([])[0]);
delete Array.prototype[0];
print('array-prototype-delete:' + ([])[0] + ':' + Array.prototype.length);
Object.defineProperty(Boolean.prototype, 'defined', {value: 10});
print('boolean-defined:' + booleanValue.defined);
Array.prototype.length = 3;
print('array-prototype-length-set:' + Array.prototype.length);
Array.prototype.length = 0;
var realArray = Array.prototype;
function realFromNested() { return Array.prototype; }
print('nested-real:' + (realFromNested() === realArray));
function shadowParam(Array) { return Array.prototype.marker; }
print('param-shadow:' + shadowParam({prototype:{marker:22}}));
function shadowVar() { var Array = {prototype:{marker:55}}; return Array.prototype.marker; }
print('var-shadow:' + shadowVar());
{
    let Array = {prototype:{marker:33}};
    print('block-shadow:' + Array.prototype.marker);
}
function mutateParam(Array) { Array.prototype.marker = 7; return Array.prototype.marker; }
print('param-mutate:' + mutateParam({prototype:{}}));
"#;

const EXPECTED: &[&str] = &[
    "array-type:object",
    "array-same:true",
    "array-computed:true",
    "array-array:true",
    "array-length:0",
    "object-type:object",
    "object-same:true",
    "number-type:object",
    "string-type:object",
    "boolean-type:object",
    "proto-array-object:true",
    "proto-object-null:true",
    "proto-string-object:true",
    "proto-number-object:true",
    "proto-boolean-object:true",
    "instance-array:true",
    "instance-object:true",
    "instance-number:true",
    "instance-string:true",
    "instance-boolean:true",
    "string-length:0",
    "array-inherit:1",
    "array-mutate:2",
    "array-delete:undefined",
    "object-inherit:5",
    "array-object-inherit:5",
    "number-object-inherit:5",
    "number-inherit:7",
    "string-inherit:8",
    "boolean-inherit:9",
    "array-prototype-index:z:1",
    "array-instance-inherit:z",
    "array-prototype-delete:undefined:1",
    "boolean-defined:10",
    "array-prototype-length-set:3",
    "nested-real:true",
    "param-shadow:22",
    "var-shadow:55",
    "block-shadow:33",
    "param-mutate:7",
];

const PROTOTYPE_METHODS: &str = r#"
print('array-push:' + (Array.prototype.push === undefined));
print('array-sort:' + (Array.prototype.sort === undefined));
print('object-toString:' + (Object.prototype.toString === undefined));
print('number-toFixed:' + (Number.prototype.toFixed === undefined));
print('string-trim:' + (String.prototype.trim === undefined));
print('boolean-toString:' + (Boolean.prototype.toString === undefined));
print('array-keys:' + Object.keys(Array.prototype).length);
print('object-keys:' + Object.keys(Object.prototype).length);
print('number-keys:' + Object.keys(Number.prototype).length);
print('string-keys:' + Object.keys(String.prototype).length);
print('boolean-keys:' + Object.keys(Boolean.prototype).length);
"#;

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run prototype shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run prototype file")
}

fn native_shell() -> (std::ffi::OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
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
fn prototype_values_are_first_class_and_mutable() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn prototype_methods_are_installed_and_non_enumerable() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, PROTOTYPE_METHODS);
    assert_success("rust", &output);
    // Array push and sort, Object toString and primitive methods are installed on their
    // prototypes.
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "array-push:false\n\
         array-sort:false\n\
         object-toString:false\n\
         number-toFixed:false\n\
         string-trim:false\n\
         boolean-toString:false\n\
         array-keys:0\n\
         object-keys:0\n\
         number-keys:0\n\
         string-keys:0\n\
         boolean-keys:0\n"
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn prototype_access_matches_native() {
    let (native, lib) = native_shell();
    for script in [SCRIPT, PROTOTYPE_METHODS] {
        let expected = run_script(&native, Some(&lib), script);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, script);
        assert_success("native", &expected);
        assert_success("rust", &actual);
        assert_eq!(actual.stdout, expected.stdout);
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_prototype_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "get-by-id-untyped.js",
        "array-indexof-hole-with-prototype.js",
        "string-proto.js",
        "string-out-of-bounds-negative-proto-value.js",
        "index-of-hole-prototype.js",
        "empty-object-assign.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
