// SPDX-License-Identifier: BSD-3-Clause
//! Numeric typed-array iterator regressions.

use std::ffi::OsStr;
use std::path::Path;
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
var buffer = new ArrayBuffer(8);
var all = new Uint8Array(buffer);
for (var i = 0; i < 8; i++)
    all[i] = i;
var view = new Uint8Array(buffer, 2, 3);
show('values', drain(view.values()));
show('keys', drain(view.keys()));
showEntries('entries', view.entries());
var iterator = view.values();
print('step:' + iterator.next().value + ',' + iterator.next().value + ',' + iterator.next().value);
print('done:' + iterator.next().done + ':' + (iterator.next().value === undefined));
var forValues = [];
for (let x of view)
    forValues.push(x);
show('forofValues', forValues);
var forKeys = [];
for (let x of view.keys())
    forKeys.push(x);
show('forofKeys', forKeys);
var forEntries = [];
for (let x of view.entries())
    forEntries.push(x[0] + '=' + x[1]);
show('forofEntries', forEntries);
show('fromTyped', Array.from(view));
show('fromValues', Array.from(view.values()));
show('fromKeys', Array.from(view.keys()));
var fromEntries = Array.from(view.entries());
print('fromEntries:' + fromEntries.length + ':' +
      fromEntries[0][0] + '=' + fromEntries[0][1] + ',' +
      fromEntries[2][0] + '=' + fromEntries[2][1]);
show('cb', Array.from(view, function (x, index) { return x + index; }));
show('iterCb', Array.from(view.values(), function (x, index) { return x + index; }));
show('keysCb', Array.from(view.keys(), function (x) { return x * 10; }));
show('entriesCb', Array.from(view.entries(), function (entry) { return entry[0] + entry[1]; }));
show('thisArg', Array.from(view, function (x) { return x + this.n; }, {n: 10}));
show('int8', drain(new Int8Array([-1, 2, -3]).values()));
show('uint8', drain(new Uint8Array([1, 255]).values()));
show('clamped', drain(new Uint8ClampedArray([1, 300, -5]).values()));
show('int16', drain(new Int16Array([-1000, 2000]).keys()));
show('uint16', Array.from(new Uint16Array([1, 2, 3])));
show('int32', Array.from(new Int32Array([1, -2]).entries()));
show('uint32', Array.from(new Uint32Array([1, 2]).values()));
show('float32', Array.from(new Float32Array([1.5, -2.25]).values()));
show('float64', Array.from(new Float64Array([1.5, -2.25]).values()));
var mutated = new Uint8Array([1, 2, 3]);
var mutatedOutput = [];
for (let x of mutated) {
    mutatedOutput.push(x);
    if (x === 1)
        mutated[1] = 9;
}
show('mutateLoop', mutatedOutput);
show('set', Array.from(new Set(new Uint8Array([3, 1, 3]))));
try {
    new Map(new Uint8Array([1, 2]));
    print('map:no-throw');
} catch (e) {
    print('map:' + e.name);
}
print('protoSame:' + (Object.getPrototypeOf(new Uint8Array(1).values()) ===
      Object.getPrototypeOf([].values())));
print('display:' + String(new Uint8Array(1).values()));
"#;

const EXPECTED: &[&str] = &[
    "values:len=3[2,3,4,]",
    "keys:len=3[0,1,2,]",
    "entries:0=2,1=3,2=4",
    "step:2,3,4",
    "done:true:true",
    "forofValues:len=3[2,3,4,]",
    "forofKeys:len=3[0,1,2,]",
    "forofEntries:len=3[0=2,1=3,2=4,]",
    "fromTyped:len=3[2,3,4,]",
    "fromValues:len=3[2,3,4,]",
    "fromKeys:len=3[0,1,2,]",
    "fromEntries:3:0=2,2=4",
    "cb:len=3[2,4,6,]",
    "iterCb:len=3[2,4,6,]",
    "keysCb:len=3[0,10,20,]",
    "entriesCb:len=3[2,4,6,]",
    "thisArg:len=3[12,13,14,]",
    "int8:len=3[-1,2,-3,]",
    "uint8:len=2[1,255,]",
    "clamped:len=3[1,255,0,]",
    "int16:len=2[0,1,]",
    "uint16:len=3[1,2,3,]",
    "int32:len=2[0,1,1,-2,]",
    "uint32:len=2[1,2,]",
    "float32:len=2[1.5,-2.25,]",
    "float64:len=2[1.5,-2.25,]",
    "mutateLoop:len=3[1,9,3,]",
    "set:len=2[3,1,]",
    "map:TypeError",
    "protoSame:true",
    "display:[object Array Iterator]",
];

const RESIZE: &str = r#"
function caught(name, fn) {
    try { print(name + ':ok:' + fn()); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
var buffer = new ArrayBuffer(8, {maxByteLength: 24});
var view = new Uint8Array(buffer, 4, 4);
view[0] = 10; view[1] = 11; view[2] = 12; view[3] = 13;
var iterator = view.values();
print('r1:' + iterator.next().value);
buffer.resize(6);
caught('oob-next', function () { var r = iterator.next(); return r.done + ':' + String(r.value); });
buffer.resize(12);
caught('revive-next', function () { var r = iterator.next(); return r.done + ':' + String(r.value); });
var auto = new Uint8Array(buffer);
auto[0] = 1; auto[1] = 2;
var autoIterator = auto.values();
print('auto1:' + autoIterator.next().value);
buffer.resize(20);
print('auto2:' + autoIterator.next().value);
print('auto3:' + autoIterator.next().value);
buffer.resize(1);
caught('auto-shrink', function () { var r = autoIterator.next(); return r.done + ':' + String(r.value); });
buffer.resize(20);
caught('auto-regrow', function () { var r = autoIterator.next(); return r.done + ':' + String(r.value); });
var rb = new ArrayBuffer(8, {maxByteLength: 8});
var oob = new Uint8Array(rb, 0, 8);
var oobIterator = oob.values();
rb.resize(0);
caught('oob-start', function () { var r = oobIterator.next(); return r.done + ':' + String(r.value); });
rb.resize(8);
caught('oob-regrow', function () { var r = oobIterator.next(); return r.done + ':' + String(r.value); });
var rb2 = new ArrayBuffer(8, {maxByteLength: 8});
var oob2 = new Uint8Array(rb2, 0, 4);
oob2[0] = 1; oob2[1] = 2;
rb2.resize(0);
caught('forof-oob', function () { let o = []; for (let x of oob2) o.push(x); return o.join(','); });
caught('from-oob', function () { return Array.from(oob2).length; });
caught('from-cb-oob', function () { return Array.from(oob2, function (x) { return x; }).length; });
caught('keys-oob', function () { return oob2.keys().next().done; });
var rb3 = new ArrayBuffer(8, {maxByteLength: 8});
var oob3 = new Uint8Array(rb3, 0, 2);
oob3[0] = 1; oob3[1] = 2;
var oob3Iterator = oob3.values();
print('consume:' + oob3Iterator.next().value + ',' + oob3Iterator.next().value);
print('done:' + oob3Iterator.next().done);
rb3.resize(0);
caught('done-then-oob', function () { var r = oob3Iterator.next(); return r.done + ':' + String(r.value); });
"#;

const EXPECTED_RESIZE: &[&str] = &[
    "r1:10",
    "oob-next:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "revive-next:ok:false:11",
    "auto1:1",
    "auto2:2",
    "auto3:0",
    "auto-shrink:ok:true:undefined",
    "auto-regrow:ok:true:undefined",
    "oob-start:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "oob-regrow:ok:false:0",
    "forof-oob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "from-oob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "from-cb-oob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "keys-oob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "consume:1,2",
    "done:true",
    "done-then-oob:ok:true:undefined",
];

const OOB_CREATE: &str = r#"
function caught(name, fn) {
    try { print(name + ':ok:' + String(fn())); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
var buffer = new ArrayBuffer(8, {maxByteLength: 8});
var view = new Uint8Array(buffer, 0, 8);
buffer.resize(0);
caught('valuesCreate', function () { return 'created:' + (typeof view.values()); });
caught('keysCreate', function () { return 'created:' + (typeof view.keys()); });
caught('entriesCreate', function () { return 'created:' + (typeof view.entries()); });
caught('valuesNext', function () { return view.values().next().done; });
caught('forof', function () { let r = 0; for (let x of view) r += x; return r; });
caught('from', function () { return Array.from(view).length; });
caught('fromCb', function () { return Array.from(view, function (x) { return x; }).length; });
caught('setOob', function () { return new Set(view).size; });
var buffer2 = new ArrayBuffer(8, {maxByteLength: 16});
var view2 = new Uint8Array(buffer2, 0, 8);
view2[0] = 1;
var iterator = view2.values();
print('inb:' + iterator.next().value);
buffer2.resize(0);
caught('afterOobNext', function () { return iterator.next().done; });
caught('fromIterOob', function () { return Array.from(iterator).length; });
caught('forofIterOob', function () { let r = 0; for (let x of iterator) r += x; return r; });
"#;

const EXPECTED_OOB_CREATE: &[&str] = &[
    "valuesCreate:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "keysCreate:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "entriesCreate:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "valuesNext:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "forof:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "from:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "fromCb:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "setOob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "inb:1",
    "afterOobNext:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "fromIterOob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
    "forofIterOob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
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
        .expect("run typed iterator shell")
}

fn native_shell() -> (std::ffi::OsString, std::path::PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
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
fn typed_array_iterators_cover_values_keys_entries_and_array_from() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn typed_array_iterators_respect_resizes_and_out_of_bounds_views() {
    for (source, expected) in [(RESIZE, EXPECTED_RESIZE), (OOB_CREATE, EXPECTED_OOB_CREATE)] {
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert_success("rust", &output);
        let actual = String::from_utf8(output.stdout).unwrap();
        assert_eq!(actual.lines().collect::<Vec<_>>(), expected);
    }
}

#[test]
fn typed_array_iterator_drains_are_bounded() {
    for source in [
        "Array.from(new Uint8Array(2000000));",
        "Array.from(new Uint8Array(2000000).values());",
        "Array.from(new Uint8Array(2000000).keys());",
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
fn typed_array_iterators_match_native() {
    let (native, lib) = native_shell();
    for (label, source, expected) in [
        ("values", SCRIPT, EXPECTED),
        ("resize", RESIZE, EXPECTED_RESIZE),
        ("oob", OOB_CREATE, EXPECTED_OOB_CREATE),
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
