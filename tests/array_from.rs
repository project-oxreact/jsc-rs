// SPDX-License-Identifier: BSD-3-Clause
//! Bounded Array.from regressions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? String(array[index]) : 'H';
        result += ',';
    }
    return result + ']';
}
function show(name, value) {
    print(name + ':' + state(value));
}
var str = Array.from('a\u{1F600}b');
print('str:' + str.length + ':' + str[0] + ':' + str[1].length + ':' + str[1].charCodeAt(0) + ':' + str[1].charCodeAt(1) + ':' + str[2]);
var lone = Array.from('\uD800x\uDC00');
print('lone:' + lone.length + ':' + lone[0].charCodeAt(0) + ':' + lone[1] + ':' + lone[2].charCodeAt(0));
show('empty-string', Array.from(''));
show('number', Array.from(42));
show('boolean', Array.from(true));
show('holes', Array.from([1,,3]));
show('single-hole', Array.from([,]));
show('all-holes', Array.from(new Array(3)));
show('array-like', Array.from({length:3,0:'a',2:'c'}));
show('array-like-holes', Array.from({length:3}));
show('empty-object', Array.from({}));
show('negative-length', Array.from({length:-2,0:'x'}));
show('fractional-length', Array.from({length:2.9,0:'x',1:'y',2:'z'}));
show('string-length', Array.from({length:'2',0:'x',1:'y'}));
show('null-length', Array.from({length:null,0:'x'}));
show('no-length', Array.from({0:'x',1:'y'}));
show('zero-length', Array.from({length:0,0:'x'}));
var a = [1];
var b = Array.from(a);
print('fresh:' + (a !== b) + ' array:' + Array.isArray(b) + ' length:' + b.length);
show('nested', Array.from([['a'],['b']]));
var sparse = [];
sparse.length = 10000;
sparse[9999] = 'z';
var copied = Array.from(sparse);
print('sparse:' + copied.length + ':' + (0 in copied) + ':' + copied[0] + ':' + copied[9999]);
var proto = {length:2,0:'a',1:'b'};
var inherited = Object.create(proto);
show('inherited', Array.from(inherited));
show('present-undefined', Array.from({length:2,0:undefined,1:7}));
try { Array.from(null); } catch (e) { print('null:' + e.name + '|' + e.message); }
try { Array.from(undefined); } catch (e) { print('undefined:' + e.name + '|' + e.message); }
"#;

const EXPECTED: &[&str] = &[
    "str:3:a:2:55357:56832:b",
    "lone:3:55296:x:56320",
    "empty-string:len=0[]",
    "number:len=0[]",
    "boolean:len=0[]",
    "holes:len=3[1,undefined,3,]",
    "single-hole:len=1[undefined,]",
    "all-holes:len=3[undefined,undefined,undefined,]",
    "array-like:len=3[a,undefined,c,]",
    "array-like-holes:len=3[undefined,undefined,undefined,]",
    "empty-object:len=0[]",
    "negative-length:len=0[]",
    "fractional-length:len=2[x,y,]",
    "string-length:len=2[x,y,]",
    "null-length:len=0[]",
    "no-length:len=0[]",
    "zero-length:len=0[]",
    "fresh:true array:true length:1",
    "nested:len=2[a,b,]",
    "sparse:10000:true:undefined:z",
    "inherited:len=2[a,b,]",
    "present-undefined:len=2[undefined,7,]",
    "null:TypeError|Array.from requires an array-like object - not null or undefined",
    "undefined:TypeError|Array.from requires an array-like object - not null or undefined",
];

fn run_script(shell: &OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run Array.from shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run Array.from file")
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
fn array_from_strings_holes_and_array_likes() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn array_from_rejects_callbacks_and_oversized_inputs() {
    for source in [
        "Array.from([1,2], function(x){ return x; });",
        "Array.from([1,2], x => x);",
    ] {
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert!(!output.status.success(), "{source}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Unsupported"),
            "{source}: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    for source in [
        "Array.from({length:2000000});",
        "Array.from({length:Infinity});",
        "Array.from(new Array(2000000));",
    ] {
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert!(!output.status.success(), "{source}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("StringLimit"),
            "{source}: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn array_from_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_array_from_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    let name = "array-from-abs-and-floor.js";
    let path = source_root.join("JSTests/stress").join(name);
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_success(&format!("native {name}"), &expected);
    assert_success(&format!("rust {name}"), &actual);
    assert_eq!(actual.stdout, expected.stdout, "{name}");
}
