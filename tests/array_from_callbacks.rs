// SPDX-License-Identifier: BSD-3-Clause
//! Callback-enabled Array.from regressions.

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
function caught(name, fn) {
    try { print(name + ':ok:' + fn()); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
show('noCallback', Array.from([1, , 3]));
show('undefinedMap', Array.from([1, , 3], undefined));
show('undefinedMapThis', Array.from([1, , 3], undefined, {x: 1}));
caught('nullMapNoItems', function () { return Array.from(null, undefined); });
caught('nullMap', function () { return Array.from(null, function (x) { return x; }); });
caught('nonCallableNull', function () { return Array.from(null, 5); });
caught('nonCallable', function () { return Array.from([1], 5); });
caught('throw', function () {
    return Array.from([1, 2], function (x) {
        if (x === 2)
            throw new Error('boom');
        return x;
    });
});
show('empty', Array.from([], function (x) { return x; }));
show('string', Array.from('a\u{1F600}b', function (x, index) { return x + index; }));
show('arrayLike', Array.from({length: 2, 0: 'a', 1: 'b'}, function (x, index) { return x + index; }));
show('scalar', Array.from(42, function (x) { return x; }));
show("bigint", Array.from(42n, function () { throw 1; }));
show('thisArg', Array.from([1], function (x) { return x + this.v; }, {v: 5}));
show('thisStrictUndefined', Array.from([1], function () { "use strict"; return this === undefined; }));
show('holes', Array.from([1, , 3], function (x, index) { return String(x) + index; }));
show('arrayLikeHoles', Array.from({length: 3, 0: 'a', 2: 'c'}, function (x, index) { return String(x) + index; }));
var inheritedProto = [];
inheritedProto[1] = 'p';
var inherited = [1, , 3];
Object.setPrototypeOf(inherited, inheritedProto);
show('inherited', Array.from(inherited, function (x, index) { return String(x) + index; }));
var grown = [1, 2];
show('grow', Array.from(grown, function (x, index) {
    if (index === 0)
        grown.push(3);
    return x * 10;
}));
show('growSrc', grown);
var shrunk = [1, 2, 3];
show('shrink', Array.from(shrunk, function (x, index) {
    if (index === 0)
        shrunk.length = 1;
    return x;
}));
show('shrinkSrc', shrunk);
var like = {length: 2, 0: 'a', 1: 'b'};
show('likeShrink', Array.from(like, function (x, index) {
    if (index === 0)
        like.length = 1;
    return x;
}));
print('likeLen:' + like.length);
var deleted = [1, 2, 3];
show('deleteFuture', Array.from(deleted, function (x, index) {
    if (index === 0)
        delete deleted[1];
    return x;
}));
show('deleteSrc', deleted);
var mutated = [1, 2];
show('arrayMutate', Array.from(mutated, function (x, index) {
    if (index === 0)
        mutated[1] = 9;
    return x;
}));
var likeMutated = {length: 2, 0: 'a', 1: 'b'};
show('likeMutate', Array.from(likeMutated, function (x, index) {
    if (index === 0)
        likeMutated[1] = 'B';
    return x;
}));
show('returnedArray', Array.from([1], function (x) { return [x]; }));
show('arrow', Array.from({length: 3}, (_, index) => index * 2));
var values = new Set([1, 2, 3]);
show('set', Array.from(values, function (x, i) {
    if (!i) { values.delete(2); values.add(4); }
    return x + i;
}));
var pairs = new Map([['a', 1], ['b', 2]]);
show('map', Array.from(pairs, function (pair, i) {
    if (!i) pairs.set('b', 7);
    return pair[0] + pair[1];
}));
var cursor = values.values();
cursor.next();
caught('abrupt', function () {
    return Array.from(cursor, function (x) { throw new Error('step' + x); });
});
show('resume', Array.from(cursor, x => x + 1));
show('exhausted', Array.from(cursor, x => x));
show("arrayIterator", Array.from([7, 8].entries(), pair => pair[0] + pair[1]));
show('arrowString', Array.from('ab', (x, index) => x + index));
"#;

const EXPECTED: &[&str] = &[
    "noCallback:len=3[1,undefined,3,]",
    "undefinedMap:len=3[1,undefined,3,]",
    "undefinedMapThis:len=3[1,undefined,3,]",
    "nullMapNoItems:TypeError|Array.from requires an array-like object - not null or undefined",
    "nullMap:TypeError|Array.from requires an array-like object - not null or undefined",
    "nonCallableNull:TypeError|Array.from requires that the second argument, when provided, be a function",
    "nonCallable:TypeError|Array.from requires that the second argument, when provided, be a function",
    "throw:Error|boom",
    "empty:len=0[]",
    "string:len=3[a0,😀1,b2,]",
    "arrayLike:len=2[a0,b1,]",
    "scalar:len=0[]",
    "bigint:len=0[]",
    "thisArg:len=1[6,]",
    "thisStrictUndefined:len=1[true,]",
    "holes:len=3[10,undefined1,32,]",
    "arrayLikeHoles:len=3[a0,undefined1,c2,]",
    "inherited:len=3[10,p1,32,]",
    "grow:len=3[10,20,30,]",
    "growSrc:len=3[1,2,3,]",
    "shrink:len=1[1,]",
    "shrinkSrc:len=1[1,]",
    "likeShrink:len=2[a,b,]",
    "likeLen:1",
    "deleteFuture:len=3[1,undefined,3,]",
    "deleteSrc:len=3[1,H,3,]",
    "arrayMutate:len=2[1,9,]",
    "likeMutate:len=2[a,B,]",
    "returnedArray:len=1[1,]",
    "arrow:len=3[0,2,4,]",
    "set:len=3[1,4,6,]",
    "map:len=2[a1,b7,]",
    "abrupt:Error|step3",
    "resume:len=1[5,]",
    "exhausted:len=0[]",
    "arrayIterator:len=2[7,9,]",
    "arrowString:len=2[a0,b1,]",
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
        .expect("run Array.from callback shell")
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
        .expect("run Array.from callback file")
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
fn callback_array_from_matches_native_semantics() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn callback_array_from_rejects_unsupported_iterables_and_bounds() {
    {
        let source = "Array.from(new Uint8Array([1,2]), function(x){return x;});";
        let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert!(!output.status.success(), "{source}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Unsupported"),
            "{source}: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    for source in [
        "Array.from({length:2000000}, function(x){return x;});",
        "var a=[];a.length=2000000;Array.from(a,function(x){return x;});",
        "var a=[1];Array.from(a,function(x){a.length=2000000;return x;});",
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
fn callback_array_from_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    let expected_text = String::from_utf8_lossy(&expected.stdout);
    assert_eq!(expected_text.lines().collect::<Vec<_>>(), EXPECTED);
    assert_eq!(actual.stdout, expected.stdout);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_no_callback_array_from_regressions() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-from-abs-and-floor.js",
        "array-from-direct-arguments.js",
        "array-from-cloned-arguments.js",
        "array-from-scoped-arguments.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
