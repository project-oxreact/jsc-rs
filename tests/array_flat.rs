// SPDX-License-Identifier: BSD-3-Clause
//! Array.prototype.flat regressions.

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
function show(name, value) {
    print(name + ':' + state(value));
}
show('default', [1, [2, [3]]].flat());
show('zero', [1, [2, [3]]].flat(0));
show('one', [1, [2, [3]]].flat(1));
show('two', [1, [2, [3]]].flat(2));
show('inf', [1, [2, [3, [4]]]].flat(Infinity));
show('neg', [1, [2]].flat(-1));
show('nan', [1, [2]].flat(NaN));
show('frac', [1, [2, [3]]].flat(1.9));
show('str', [1, [2, [3]]].flat('1'));
show('undef', [1, [2]].flat(undefined));
show('nullDepth', [1, [2]].flat(null));
var holes = [1, , 3];
show('holes', holes.flat());
var nestedHoles = [];
nestedHoles.length = 3;
nestedHoles[1] = [2, , 3];
show('nestedholes', nestedHoles.flat());
var proto = [];
proto[1] = 'p';
var inherited = [1, , 3];
Object.setPrototypeOf(inherited, proto);
show('inherited', inherited.flat());
var nestedProto = [];
nestedProto[1] = [2, , [3]];
var inheritedNested = [1, , 3];
Object.setPrototypeOf(inheritedNested, nestedProto);
show('inheritedNested', inheritedNested.flat());
show('arrayProto', [Array.prototype].flat());
show('emptyArrays', [[], [[]], [[[]]]].flat(Infinity));
var withUndefined = [undefined, [undefined]].flat();
print('undefinedPresent:' + withUndefined.length + ':' + (withUndefined[0] === undefined) + ':' + (withUndefined[1] === undefined));
var cycle = [];
cycle.push(cycle);
try { var cycleResult = cycle.flat(Infinity); print('cycle-inf:ok:' + cycleResult.length); }
catch (e) { print('cycle-inf:' + e.name + '|' + e.message); }
print('cycle-10:ok:' + cycle.flat(10).length);
var deep = 1;
for (var i = 0; i < 5000; i++) deep = [deep];
show('deep', deep.flat(Infinity));
var sparse = [];
sparse.length = 2000000;
sparse[0] = 1;
sparse[1999999] = 2;
show('largeSparse', sparse.flat());
"#;

const EXPECTED: &[&str] = &[
    "default:len=3[1,2,3,]",
    "zero:len=2[1,2,3,]",
    "one:len=3[1,2,3,]",
    "two:len=3[1,2,3,]",
    "inf:len=4[1,2,3,4,]",
    "neg:len=2[1,2,]",
    "nan:len=2[1,2,]",
    "frac:len=3[1,2,3,]",
    "str:len=3[1,2,3,]",
    "undef:len=2[1,2,]",
    "nullDepth:len=2[1,2,]",
    "holes:len=2[1,3,]",
    "nestedholes:len=2[2,3,]",
    "inherited:len=3[1,p,3,]",
    "inheritedNested:len=4[1,2,3,3,]",
    "arrayProto:len=0[]",
    "emptyArrays:len=0[]",
    "undefinedPresent:2:true:true",
    "cycle-inf:RangeError|Maximum call stack size exceeded.",
    "cycle-10:ok:1",
    "deep:len=1[1,]",
    "largeSparse:len=2[1,2,]",
];

const LIMITS: &str = r#"
function show(name, fn) {
    try { print(name + ':ok:' + fn()); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
var deep = 1;
for (var i = 0; i < 50000; i++) deep = [deep];
show('deep-limit', function () { return deep.flat(Infinity); });
var cycle = new Array(1000);
cycle[0] = cycle;
show('cycle-limit', function () { return cycle.flat(Infinity); });
var ok = 1;
for (var j = 0; j < 20000; j++) ok = [ok];
show('deep-ok', function () { return ok.flat(Infinity).length; });
show('cycle-finite', function () { return cycle.flat(10).length; });
"#;

const EXPECTED_LIMITS: &[&str] = &[
    "deep-limit:RangeError|Maximum call stack size exceeded.",
    "cycle-limit:RangeError|Maximum call stack size exceeded.",
    "deep-ok:ok:1",
    "cycle-finite:ok:1",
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
        .expect("run Array.prototype.flat shell")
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
        .expect("run Array.prototype.flat file")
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
fn flat_skips_holes_and_flattens_inherited_values() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn flat_bounds_cycles_and_deep_nesting_without_rust_recursion() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, LIMITS);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED_LIMITS);

    let output = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        "var inner=[];for(var i=0;i<524289;i++)inner.push(i);[inner,inner].flat(Infinity);",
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
fn flat_matches_native() {
    let (native, lib) = native_shell();
    for (label, source, expected) in [
        ("values", SCRIPT, EXPECTED),
        ("limits", LIMITS, EXPECTED_LIMITS),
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
fn pinned_array_flat_stress_files() {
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
