// SPDX-License-Identifier: BSD-3-Clause
//! Live Array iterator regressions.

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
function drain(iterator) {
    let output = [];
    for (;;) {
        let result = iterator.next();
        if (result.done)
            break;
        output.push(result.value);
    }
    return output;
}
function showEntries(name, iterator) {
    let output = [];
    for (;;) {
        let result = iterator.next();
        if (result.done)
            break;
        output.push(result.value[0] + '=' + result.value[1]);
    }
    print(name + ':' + output.join(','));
}
var a = [10, 20, 30];
show('keys', drain(a.keys()));
show('values', drain(a.values()));
showEntries('entries', a.entries());
var steps = a.values();
var step1 = steps.next();
var step2 = steps.next();
var step3 = steps.next();
var step4 = steps.next();
var step5 = steps.next();
print('step:' + step1.value + ':' + step1.done + ',' +
      step2.value + ':' + step2.done + ',' +
      step3.value + ':' + step3.done + ',' +
      step4.value + ':' + step4.done + ',' +
      (step5.value === undefined) + ':' + step5.done);
var b = [1, 2, 3];
var bi = b.values();
b[1] = 9;
show('mutate', drain(bi));
var c = [1];
var ci = c.values();
print('grow1:' + ci.next().value);
c.push(2);
print('grow2:' + ci.next().value);
print('grow3:' + ci.next().done);
var d = [1, 2, 3];
var di = d.values();
print('shrink1:' + di.next().value);
d.length = 1;
print('shrink2:' + di.next().done);
var e = [1, , 3];
show('holes', drain(e.values()));
var proto = [];
proto[1] = 'p';
var f = [1, , 3];
Object.setPrototypeOf(f, proto);
show('inherited', drain(f.values()));
var g = [1, 2, 3];
var gi = g.entries();
var g1 = gi.next().value;
var g2 = gi.next().value;
print('entry:' + g1[0] + '=' + g1[1] + ',' + g2[0] + '=' + g2[1]);
var h = [1, 2, 3];
var hi = h.keys();
print('keysType:' + (typeof hi.next().value));
var o = [];
for (let x of [4, 5].values())
    o.push(x);
show('forofValues', o);
o = [];
for (let x of [4, 5].keys())
    o.push(x);
show('forofKeys', o);
o = [];
for (let x of [4, 5].entries())
    o.push(x[0] + '=' + x[1]);
show('forofEntries', o);
var src = [7, 8, 9];
var sit = src.values();
var first = sit.next().value;
var rest = Array.from(sit);
print('fromRest:' + first + ':' + state(rest));
print('fromRestDone:' + sit.next().done);
show('fromKeys', Array.from([7, 8].keys()));
show('fromValues', Array.from([7, 8].values()));
var fromEntries = Array.from([7, 8].entries());
print('fromEntries:' + fromEntries.length + ':' +
      fromEntries[0][0] + '=' + fromEntries[0][1] + ',' +
      fromEntries[1][0] + '=' + fromEntries[1][1]);
var k = [1, 2, 3];
var kit = k.keys();
var kfirst = kit.next().value;
k.push(4);
print('liveKeys:' + kfirst + ':' + state(Array.from(kit)));
var q = [1, 2, 3];
var qit = q.values();
var qout = [];
for (let x of qit) {
    qout.push(x);
    if (x === 2)
        break;
}
q.push(4);
for (let x of qit)
    qout.push(x);
show('breakContinue', qout);
print('display:' + String([1].values()));
show('mapKeys', drain(new Map([['a', 1], ['b', 2]]).keys()));
show('setValues', drain(new Set([3, 4]).values()));
show('fromSet', Array.from(new Set([5, 6])));
show('fromMapKeys', Array.from(new Map([['a', 7], ['b', 8]]).keys()));
"#;

const EXPECTED: &[&str] = &[
    "keys:len=3[0,1,2,]",
    "values:len=3[10,20,30,]",
    "entries:0=10,1=20,2=30",
    "step:10:false,20:false,30:false,undefined:true,true:true",
    "mutate:len=3[1,9,3,]",
    "grow1:1",
    "grow2:2",
    "grow3:true",
    "shrink1:1",
    "shrink2:true",
    "holes:len=3[1,undefined,3,]",
    "inherited:len=3[1,p,3,]",
    "entry:0=1,1=2",
    "keysType:number",
    "forofValues:len=2[4,5,]",
    "forofKeys:len=2[0,1,]",
    "forofEntries:len=2[0=4,1=5,]",
    "fromRest:7:len=2[8,9,]",
    "fromRestDone:true",
    "fromKeys:len=2[0,1,]",
    "fromValues:len=2[7,8,]",
    "fromEntries:2:0=7,1=8",
    "liveKeys:0:len=3[1,2,3,]",
    "breakContinue:len=4[1,2,3,4,]",
    "display:[object Array Iterator]",
    "mapKeys:len=2[a,b,]",
    "setValues:len=2[3,4,]",
    "fromSet:len=2[5,6,]",
    "fromMapKeys:len=2[a,b,]",
];

const ERRORS: &str = r#"
function caught(name, fn) {
    try { print(name + ':ok:' + fn()); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
caught('arrayNext', function () { return [1].next(); });
caught('iteratorKeys', function () { return [1].values().keys(); });
caught('iteratorValues', function () { return [1].values().values(); });
caught('iteratorEntries', function () { return [1].values().entries(); });
caught('plainKeys', function () { return ({0: 1, 1: 2, length: 2}).keys(); });
caught('numberKeys', function () { return (5).keys(); });
caught('mapKeys', function () { return new Map([['a', 1]]).keys().next().value; });
caught('mapNext', function () { return new Map([['a', 1]]).values().next().value; });
caught('setNext', function () { return new Set([1]).values().next().value; });
caught('extracted', function () { let keys = Array.prototype.keys; return keys(); });
caught('nullReceiver', function () { let entries = Array.prototype.entries; return entries.call(null); });
caught('arrayProtoKeys', function () { return Array.prototype.keys().next().done; });
"#;

const EXPECTED_ERRORS: &[&str] = &[
    "arrayNext:TypeError|[1].next is not a function. (In '[1].next()', '[1].next' is undefined)",
    "iteratorKeys:TypeError|[1].values().keys is not a function. (In '[1].values().keys()', '[1].values().keys' is undefined)",
    "iteratorValues:TypeError|[1].values().values is not a function. (In '[1].values().values()', '[1].values().values' is undefined)",
    "iteratorEntries:TypeError|[1].values().entries is not a function. (In '[1].values().entries()', '[1].values().entries' is undefined)",
    "plainKeys:TypeError|({0: 1, 1: 2, length: 2}).keys is not a function. (In '({0: 1, 1: 2, length: 2}).keys()', '({0: 1, 1: 2, length: 2}).keys' is undefined)",
    "numberKeys:TypeError|(5).keys is not a function. (In '(5).keys()', '(5).keys' is undefined)",
    "mapKeys:ok:a",
    "mapNext:ok:1",
    "setNext:ok:1",
    "extracted:TypeError|undefined is not an object (evaluating 'keys()')",
    "nullReceiver:TypeError|null is not an object (evaluating 'entries.call(null)')",
    "arrayProtoKeys:ok:true",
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
        .expect("run array iterator shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    // The hot loop resumes iterators and destructures results. Both
    // operations check for observable overrides on every iteration.
    if native_lib.is_none() && path.ends_with("array-iterator-fast-mid-iteration.js") {
        command.args(["--max-instructions", "20000000"]);
    }
    command.arg(path).output().expect("run array iterator file")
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
fn array_iterators_are_live_and_drain_through_array_from() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn array_iterator_receiver_boundaries_match_native() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, ERRORS);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED_ERRORS);
}

#[test]
fn typed_array_iterator_receiver_boundaries() {
    for (source, message) in [
        ("new Uint8Array([1]).next();", "TypeError"),
        ("new Uint8Array([1]).values().keys();", "TypeError"),
        ("new DataView(new ArrayBuffer(8)).values();", "TypeError"),
        ("new ArrayBuffer(8).keys();", "TypeError"),
        (
            "for (let x of new DataView(new ArrayBuffer(8))) {}",
            "TypeError",
        ),
    ] {
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert!(!output.status.success(), "{source}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{source}: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn array_iterators_match_native() {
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
fn pinned_array_iterator_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-iterator-to-this.js",
        "array-iterator-sinking.js",
        "array-iterator-materialize.js",
        "array-iterator-fast-mid-iteration.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
