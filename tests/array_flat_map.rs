// SPDX-License-Identifier: BSD-3-Clause
//! Array.prototype.flatMap regressions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function state(array) {
    let result = 'len=' + array.length + '[';
    for (let index = 0; index < array.length; index++) {
        result += (index in array) ? String(array[index]) : 'H';
        result += ',';
    }
    return result + ']';
}
function show(name, array) {
    print(name + ':' + state(array));
}
show('double', [1, 2, 3].flatMap(function (x) { return [x, x * 2]; }));
show('scalar', [1, 2, 3].flatMap(function (x) { return x; }));
show('one-level', [42].flatMap(function (x) { return [[x]]; }));
show('empty', [1, 2, 3].flatMap(function (x) { return []; }));
show('three', [42].flatMap(function (x) { return [x, x, x]; }));
show('mixed', [42, [43], 44].flatMap(function (x) { return [x, x]; }));
var holes = [1, , 3];
show('holes', holes.flatMap(function (x) { return [x]; }));
var proto = [];
proto[1] = 'p';
var inherited = [1, , 3];
Object.setPrototypeOf(inherited, proto);
show('inherited', inherited.flatMap(function (x) { return [x]; }));
var allHoles = [];
allHoles.length = 6;
show('allholes', allHoles.flatMap(function (x) { return [x, x]; }));
show('emptySource', [].flatMap(function (x) { return [x]; }));
var original = [1];
print('fresh:' + (original.flatMap(function (x) { return x; }) !== original));
show('thisArg', [42].flatMap(function (x) { return [x, this.value]; }, {value: 'Cocoa'}));
show('index', [10, 20].flatMap(function (x, index) { return [index, x]; }));
var returned = [];
returned.length = 3;
returned[0] = 'a';
returned[2] = 'c';
show('returnedHoles', [1].flatMap(function () { return returned; }));
show('returnedUndefined', [1].flatMap(function () { return [undefined]; }));
show('callbackUndefined', [1].flatMap(function () { }));
var returnedProto = [];
returnedProto[1] = 'z';
var returnedInherited = [];
returnedInherited.length = 3;
returnedInherited[0] = 'x';
returnedInherited[2] = 'y';
Object.setPrototypeOf(returnedInherited, returnedProto);
show('returnedInherited', [1].flatMap(function () { return returnedInherited; }));
var source = [1, 2, 3];
var order = [];
var mapped = source.flatMap(function (x, index, array) {
    order.push(x + ':' + index + ':' + (array === source));
    return [x];
});
print('order:' + order.join(','));
show('orderResult', mapped);
var mutated = [1, 2, 3, 4];
var seen = '';
var mutationResult = mutated.flatMap(function (x) {
    seen += x;
    if (x === 1) {
        delete mutated[1];
        mutated[4] = 5;
    }
    return [x];
});
print('mutateSeen:' + seen);
show('mutate', mutationResult);
print('mutateSourceLen:' + mutated.length);
var arrayLikeResult = [1].flatMap(function () { return {length: 2, 0: 'a', 1: 'b'}; });
print('arraylike:' + arrayLikeResult.length + ':' + Array.isArray(arrayLikeResult[0]));
var typed = new Uint8Array([1, 2]);
var typedResult = [1].flatMap(function () { return typed; });
print('typed:' + typedResult.length + ':' + Array.isArray(typedResult[0]) + ':' + typedResult[0].length);
var cyclic = [];
cyclic[0] = cyclic;
var cyclicResult = [1].flatMap(function () { return cyclic; });
print('cycle:' + cyclicResult.length + ':' + (cyclicResult[0] === cyclic));
show('arrayProtoReturn', [1].flatMap(function () { return Array.prototype; }));
show('mixedReturn', [42, [43], 44].flatMap(function (value) { return value; }));
var source2 = [1, 2];
var shared = [9, 8];
show('sameReturn', source2.flatMap(function () { return shared; }));
var calls = 0;
var callResult = [1, 2, 3].flatMap(function (x) {
    calls++;
    if (x === 2)
        source2.length = 0;
    return [x];
});
print('calls:' + calls + ':' + state(callResult));
"#;

const EXPECTED: &[&str] = &[
    "double:len=6[1,2,2,4,3,6,]",
    "scalar:len=3[1,2,3,]",
    "one-level:len=1[42,]",
    "empty:len=0[]",
    "three:len=3[42,42,42,]",
    "mixed:len=6[42,42,43,43,44,44,]",
    "holes:len=2[1,3,]",
    "inherited:len=3[1,p,3,]",
    "allholes:len=0[]",
    "emptySource:len=0[]",
    "fresh:true",
    "thisArg:len=2[42,Cocoa,]",
    "index:len=4[0,10,1,20,]",
    "returnedHoles:len=2[a,c,]",
    "returnedUndefined:len=1[undefined,]",
    "callbackUndefined:len=1[undefined,]",
    "returnedInherited:len=3[x,z,y,]",
    "order:1:0:true,2:1:true,3:2:true",
    "orderResult:len=3[1,2,3,]",
    "mutateSeen:134",
    "mutate:len=3[1,3,4,]",
    "mutateSourceLen:5",
    "arraylike:1:false",
    "typed:1:false:2",
    "cycle:1:true",
    "arrayProtoReturn:len=0[]",
    "mixedReturn:len=3[42,43,44,]",
    "sameReturn:len=4[9,8,9,8,]",
    "calls:3:len=3[1,2,3,]",
];

const ERRORS: &str = r#"
function show(name, fn) {
    try { print(name + ':ok:' + fn()); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
show('missing', function () { return [].flatMap(); });
show('null', function () { return [1].flatMap(null); });
show('number', function () { return [1].flatMap(1); });
show('throw', function () {
    return [1, 2].flatMap(function (x) {
        if (x === 2)
            throw new Error('boom');
        return [x];
    });
});
show('emptyThrow', function () { return [].flatMap(1); });
"#;

const EXPECTED_ERRORS: &[&str] = &[
    "missing:TypeError|Array.prototype.flatMap callback must be a function",
    "null:TypeError|Array.prototype.flatMap callback must be a function",
    "number:TypeError|Array.prototype.flatMap callback must be a function",
    "throw:Error|boom",
    "emptyThrow:TypeError|Array.prototype.flatMap callback must be a function",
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
        .expect("run Array.prototype.flatMap shell")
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
        .expect("run Array.prototype.flatMap file")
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
fn flat_map_preserves_lookup_and_flattening_order() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn flat_map_reports_callback_errors_natively() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, ERRORS);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED_ERRORS);
}

#[test]
fn flat_map_bounds_dense_result_append() {
    let output = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        "var inner=[];for(var i=0;i<524289;i++)inner.push(i);[1,2].flatMap(function(){return inner;});",
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("StringLimit"),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn flat_map_matches_native() {
    let (native, lib) = native_shell();
    for (label, source, expected) in [
        ("values", SCRIPT, EXPECTED),
        ("errors", ERRORS, EXPECTED_ERRORS),
    ] {
        let native_output = run_script(&native, Some(&lib), source);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert_success(&format!("native {label}"), &native_output);
        assert_success(&format!("rust {label}"), &actual);
        let native_text = String::from_utf8_lossy(&native_output.stdout);
        assert_eq!(native_text.lines().collect::<Vec<_>>(), expected, "{label}");
        assert_eq!(actual.stdout, native_output.stdout, "{label}");
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_flat_regressions_after_flat_map() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-prototype-flat-hole.js",
        "array-prototype-flat-undefined-depth.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
