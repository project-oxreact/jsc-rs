// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs test code is BSD-3-Clause. The cases mirror WebKit
// JSTests/stress/object-from-entries.js at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b for the supported surface. The
// BSD-2-Clause copyrights and license text for that file are reproduced in
// src/interpreter/object/from_entries.rs.

//! `Object.fromEntries` regressions: supported iterables, object entries,
//! symbol and duplicate keys, `__proto__` as an own data property, ordering
//! and errors.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function keys(o) { return Object.keys(o).join(','); }
function err(name, fn) {
    try { print(name + ':ok:' + String(fn())); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}

err('null', function () { return Object.fromEntries(null); });
err('undefined', function () { return Object.fromEntries(undefined); });
err('number', function () { return Object.fromEntries(1); });
err('true', function () { return Object.fromEntries(true); });
err('false', function () { return Object.fromEntries(false); });
err('symbol', function () { return Object.fromEntries(Symbol('s')); });
err('bigint', function () { return Object.fromEntries(1n); });
err('object', function () { return Object.fromEntries({}); });
err('dataview', function () { return Object.fromEntries(new DataView(new ArrayBuffer(8))); });
err('arraybuffer', function () { return Object.fromEntries(new ArrayBuffer(8)); });
err('string', function () { return Object.fromEntries('ab'); });
err('array-primitive', function () { return Object.fromEntries([1]); });
err('set-values', function () { return Object.fromEntries(new Set([1, 2])); });
err('typed-values', function () { return Object.fromEntries(new Uint8Array([1, 2])); });
err('bad-after-good', function () { return Object.fromEntries([['a', 1], 0]); });
err('null-key', function () { return Object.fromEntries([[Object.create(null), 1]]); });

print('empty:' + JSON.stringify(Object.fromEntries([])));
print('empty-string:' + JSON.stringify(Object.fromEntries('')));
print('empty-map:' + JSON.stringify(Object.fromEntries(new Map())));
var pair = Object.fromEntries([['a', 1], ['b', 2]]);
print('pairs:' + keys(pair) + ':' + pair.a + ',' + pair.b);
var descriptor = Object.getOwnPropertyDescriptor(pair, 'a');
print('desc:' + [descriptor.writable, descriptor.enumerable, descriptor.configurable,
      descriptor.value].join(','));
var duplicate = Object.fromEntries([['a', 1], ['b', 2], ['a', 3]]);
print('duplicates:' + keys(duplicate) + ':' + duplicate.a);
var proto = Object.fromEntries([['__proto__', {x: 1}]]);
var protoDescriptor = Object.getOwnPropertyDescriptor(proto, '__proto__');
print('proto:' + (Object.getPrototypeOf(proto) === Object.prototype) + ':' +
      [protoDescriptor.writable, protoDescriptor.enumerable,
       protoDescriptor.configurable, protoDescriptor.value.x].join(',') + ':' +
      keys(proto) + ':' + Object.hasOwn(proto, '__proto__'));
var sym = Symbol('k');
var symbol = Object.fromEntries([[sym, 42], ['a', 1], [2, 'two'], [1, 'one']]);
print('symbols:' + Object.keys(symbol).join(',') + ':' +
      Object.getOwnPropertySymbols(symbol).length + ':' + symbol[sym]);
var numeric = Object.fromEntries([[2, 'b'], [1, 'a'], ['x', 'x'], [2, 'c']]);
print('numeric:' + keys(numeric) + ':' + numeric[2]);
var missing = Object.fromEntries([['a'], []]);
print('missing:' + keys(missing) + ':' + String(missing.a) + ':' +
      String(missing.undefined));
var big = Object.fromEntries([[1n, 'big'], [1, 'num'], ['1', 'str']]);
print('bigint:' + keys(big) + ':' + big['1']);
var objectKey = Object.fromEntries([[{}, 'obj']]);
print('object-key:' + keys(objectKey));
var arrayKey = Object.fromEntries([[['x', 'y'], 1]]);
print('array-key:' + keys(arrayKey) + ':' + arrayKey['x,y']);
var map = Object.fromEntries(new Map([['a', 1], ['b', 2]]));
print('map:' + keys(map) + ':' + map.a + ',' + map.b);
var mapIterator = Object.fromEntries(new Map([['a', 1], ['b', 2]]).entries());
print('map-iter:' + keys(mapIterator) + ':' + mapIterator.b);
var arrayIterator = Object.fromEntries([['a', 1], ['b', 2]].entries());
print('array-iter:' + keys(arrayIterator) + ':' + arrayIterator.a + ',' +
      arrayIterator.b);
var typedIterator = Object.fromEntries(new Uint8Array([7, 8]).entries());
print('typed-iter:' + keys(typedIterator) + ':' + typedIterator[0] + ',' +
      typedIterator[1]);
var partial = [['a', 1], ['b', 2]].entries();
partial.next();
print('partial:' + keys(Object.fromEntries(partial)));
var setPairs = Object.fromEntries(new Set([['a', 1], ['b', 2]]));
print('set-pairs:' + keys(setPairs) + ':' + setPairs.b);
err('typed-oob', function () {
    var buffer = new ArrayBuffer(8, {maxByteLength: 8});
    var view = new Uint8Array(buffer, 0, 4);
    view[0] = 1;
    buffer.resize(0);
    return Object.fromEntries(view);
});
"#;

const EXPECTED: &[&str] = &[
    "null:TypeError|null is not an object",
    "undefined:TypeError|undefined is not an object",
    "number:TypeError|number is not iterable",
    "true:TypeError|true is not iterable",
    "false:TypeError|false is not iterable",
    "symbol:TypeError|value is not iterable",
    "bigint:TypeError|value is not iterable",
    "object:TypeError|{} is not iterable",
    "dataview:TypeError|{} is not iterable",
    "arraybuffer:TypeError|{} is not iterable",
    "string:TypeError|Object.fromEntries requires the first iterable parameter yields objects",
    "array-primitive:TypeError|Object.fromEntries requires the first iterable parameter yields objects",
    "set-values:TypeError|Object.fromEntries requires the first iterable parameter yields objects",
    "typed-values:TypeError|Object.fromEntries requires the first iterable parameter yields objects",
    "bad-after-good:TypeError|Object.fromEntries requires the first iterable parameter yields objects",
    "null-key:TypeError|No default value",
    "empty:{}",
    "empty-string:{}",
    "empty-map:{}",
    "pairs:a,b:1,2",
    "desc:true,true,true,1",
    "duplicates:a,b:3",
    "proto:true:true,true,true,1:__proto__:true",
    "symbols:1,2,a:1:42",
    "numeric:1,2,x:c",
    "missing:a,undefined:undefined:undefined",
    "bigint:1:str",
    "object-key:[object Object]",
    "array-key:x,y:1",
    "map:a,b:1,2",
    "map-iter:a,b:2",
    "array-iter:0,1:undefined,undefined",
    "typed-iter:0,1:7,8",
    "partial:1",
    "set-pairs:a,b:2",
    "typed-oob:TypeError|Underlying ArrayBuffer has been detached from the view or out-of-bounds",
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
        .expect("run Object.fromEntries shell")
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
        .expect("run Object.fromEntries file")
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
fn from_entries_covers_supported_iterables_keys_ordering_and_errors() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn from_entries_matches_native() {
    let (native, lib) = native_shell();
    let native_output = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &native_output);
    assert_success("rust", &actual);
    let native_text = String::from_utf8_lossy(&native_output.stdout);
    assert_eq!(native_text.lines().collect::<Vec<_>>(), EXPECTED);
    assert_eq!(actual.stdout, native_output.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_object_from_entries_script_stops_at_constructor_reflection() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let path = root.join("JSTests/stress/object-from-entries.js");
    let (native, lib) = native_shell();
    let expected = run_file(&native, Some(&lib), &path);
    let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
    assert_success("native object-from-entries.js", &expected);
    assert!(
        !actual.status.success(),
        "object-from-entries.js unexpectedly ran"
    );
    assert!(
        String::from_utf8_lossy(&actual.stderr).contains("Invalid or unsupported binding Object"),
        "object-from-entries.js should stop at Object constructor reflection: {:?}",
        String::from_utf8_lossy(&actual.stderr)
    );
}
