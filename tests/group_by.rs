// SPDX-License-Identifier: BSD-3-Clause AND BSD-2-Clause
//
// Original jsc-rs test code is BSD-3-Clause. The cases mirror WebKit
// JSTests/stress/object-groupBy.js and map-groupBy.js at revision
// 6468bf53e0a3a1fb364fc0bd894b35dbc50af01b. The BSD-2-Clause copyrights and
// license text for those files are reproduced in
// src/interpreter/object/group_by.rs.

//! `Object.groupBy` and `Map.groupBy` regressions. The cases mirror the
//! pinned WebKit `JSTests/stress/{object,map}-groupBy.js` scripts for the
//! supported surface: null prototypes, symbol and special keys, ordering,
//! live source changes and abrupt callback completion.
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test group_by -- --ignored
//! ```

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function st(a) {
    let s = 'len=' + a.length + '[';
    for (let i = 0; i < a.length; i++) {
        s += (i in a) ? String(a[i]) : 'H';
        s += ',';
    }
    return s + ']';
}
function keyName(k) {
    return typeof k === 'symbol' ? 'sym:' + k.description : String(k);
}
function keys(o) {
    let ks = Reflect.ownKeys(o);
    let out = [];
    for (let i = 0; i < ks.length; i++)
        out.push(keyName(ks[i]));
    return out.join(',');
}
function mapState(m) {
    let out = [];
    for (let e of m)
        out.push(keyName(e[0]) + '=' + st(e[1]));
    return out.join(';');
}
function err(name, fn) {
    try {
        print(name + ':ok:' + String(fn()));
    } catch (e) {
        print(name + ':' + e.name + '|' + e.message);
    }
}

var o = Object.groupBy([1, 2, 3, 4], function (x) {
    return x === 1 ? '__proto__' : x === 2 ? 'constructor' : x === 3 ? '0' : '1';
});
print('object-keys:' + keys(o));
print('proto:' + (Object.getPrototypeOf(o) === null));
print('special:' + st(o['__proto__']) + ';' + st(o.constructor) + ';' +
      st(o['0']) + ';' + st(o['1']));
print('array-values:' + Object.groupBy([0, 1, 2, 3], function (x) {
    return x % 2;
})['1'].join(','));

var sym = Symbol('g');
var s = Object.groupBy([1, 2, 3], function (x) {
    return x === 1 ? sym : x === 2 ? 'a' : '2';
});
print('symbol-keys:' + keys(s));
print('symbol-values:' + st(s[sym]) + ';' + st(s.a) + ';' + st(s['2']));
var plainKey = {valueOf: function () { return 5; }};
print('object-key-plain:' + st(Object.groupBy([1], function () {
    return plainKey;
})['[object Object]']));
err('object-key-nullproto', function () {
    return Object.groupBy([1], function () { return Object.create(null); });
});
var sm = Map.groupBy([1, 2, 3], function (x) {
    return x === 1 ? sym : x === 2 ? 1 : '1';
});
print('map-keys:' + mapState(sm));

var bigOne = 1n;
var bigEqual = BigInt(1);
var bigGroups = Map.groupBy([1, 2, 3, 4, 5], function (x) {
    return x === 1 ? bigOne : x === 2 ? bigEqual : x === 3 ? 1 : x === 4 ? '1' : 2n;
});
print('bigint-group:' + bigGroups.size + '|' + mapState(bigGroups));
var bigObjectGroups = Object.groupBy([1, 2, 3, 4, 5], function (x) {
    return x === 1 ? bigOne : x === 2 ? bigEqual : x === 3 ? 1 : x === 4 ? '1' : 2n;
});
print('bigint-object-group:' + keys(bigObjectGroups) + '|' +
      st(bigObjectGroups['1']) + '|' + st(bigObjectGroups['2']));

var parity = Map.groupBy([3, 1, 2, 4], function (x, i) {
    return [x % 2, i];
});
print('array-key-identity:' + parity.size);
var ordered = Map.groupBy([3, 1, 2, 4], function (x) {
    return x % 2;
});
print('map-order:' + mapState(ordered));
print('object-order:' + keys(Object.groupBy([3, 1, 2, 4], function (x) {
    return x % 2;
})));

var a = [1, 2, 3];
var live = Map.groupBy(a, function (x, i) {
    if (i === 0) {
        a[1] = 9;
        a.push(4);
    }
    return x % 2;
});
print('array-live:' + mapState(live));
var short = [1, 2, 3, 4];
var shrunk = Object.groupBy(short, function (x, i) {
    if (i === 0)
        short.length = 2;
    return 0;
});
print('array-shrink:' + st(shrunk[0]));
var set = new Set([1, 2, 3]);
var setLive = Object.groupBy(set, function (x, i) {
    if (i === 0) {
        set.add(4);
        set.delete(2);
    }
    return x % 2;
});
print('set-live:' + st(setLive[1]) + ';' + st(setLive[0]));

var holes = new Array(4);
holes[1] = 'x';
print('holes:' + st(Object.groupBy(holes, function (x) {
    return x === undefined ? 'u' : 'v';
}).u));

var mapSource = new Map([['a', 1], ['b', 2]]);
var mapSourceGroups = Object.groupBy(mapSource, function (pair, i) {
    return pair[0] + i;
});
print('map-source:' + keys(mapSourceGroups) + ';' +
      st(mapSourceGroups.a0[0]) + ';' + st(mapSourceGroups.b1[0]));

var seen = [];
try {
    Object.groupBy([1, 2, 3, 4], function (x) {
        seen.push(x);
        if (x === 2)
            throw new Error('boom');
        return 0;
    });
} catch (e) {
    print('abrupt:' + e.name + '|' + e.message + '|' + seen.join(','));
}
var seen2 = [];
try {
    Map.groupBy([1, 2, 3], function (x) {
        seen2.push(x);
        if (x === 1)
            throw new Error('map-boom');
        return x;
    });
} catch (e) {
    print('map-abrupt:' + e.name + '|' + e.message + '|' + seen2.join(','));
}

err('object-null', function () { return Object.groupBy(null, function () {}); });
err('object-undefined', function () { return Object.groupBy(undefined, function () {}); });
err('object-callback', function () { return Object.groupBy([], null); });
err('object-notiter', function () { return Object.groupBy({}, function () {}); });
err('object-number', function () { return Object.groupBy(1, function () {}); });
err('map-null', function () { return Map.groupBy(null, function () {}); });
err('map-callback', function () { return Map.groupBy([], null); });
err('map-notiter', function () { return Map.groupBy({length: 1, 0: 1}, function () {}); });
err('map-number', function () { return Map.groupBy(1, function () {}); });

print('empty-object:' + keys(Object.groupBy([], function () {})) +
      ';proto:' + (Object.getPrototypeOf(Object.groupBy([], function () {})) === null));
print('empty-map:' + Map.groupBy([], function () {}).size);
print('string:' + st(Object.groupBy('wxyz', function (x) {
    return x < 'y' ? 'a' : 'b';
}).a) + ';' + mapState(Map.groupBy('wxyz', function (x) {
    return x < 'y' ? 'a' : 'b';
})));
print('indices:' + st(Object.groupBy([10, 20, 30], function (x, i) {
    return i % 2;
})['1']));
var count = 0;
Object.groupBy([1, 2, 3], function (x, i) {
    if (i !== count)
        throw new Error('bad index');
    count++;
});
print('indices-seen:' + count);
"#;

const EXPECTED: &[&str] = &[
    "object-keys:0,1,__proto__,constructor",
    "proto:true",
    "special:len=1[1,];len=1[2,];len=1[3,];len=1[4,]",
    "array-values:1,3",
    "symbol-keys:2,a,sym:g",
    "symbol-values:len=1[1,];len=1[2,];len=1[3,]",
    "object-key-plain:len=1[1,]",
    "object-key-nullproto:TypeError|No default value",
    "map-keys:sym:g=len=1[1,];1=len=1[2,];1=len=1[3,]",
    "bigint-group:4|1=len=2[1,2,];1=len=1[3,];1=len=1[4,];2=len=1[5,]",
    "bigint-object-group:1,2|len=4[1,2,3,4,]|len=1[5,]",
    "array-key-identity:4",
    "map-order:1=len=2[3,1,];0=len=2[2,4,]",
    "object-order:0,1",
    "array-live:1=len=3[1,9,3,];0=len=1[4,]",
    "array-shrink:len=2[1,2,]",
    "set-live:len=2[1,3,];len=1[4,]",
    "holes:len=3[undefined,undefined,undefined,]",
    "map-source:a0,b1;len=2[a,1,];len=2[b,2,]",
    "abrupt:Error|boom|1,2",
    "map-abrupt:Error|map-boom|1",
    "object-null:TypeError|Object.groupBy requires that the first argument not be null or undefined",
    "object-undefined:TypeError|Object.groupBy requires that the first argument not be null or undefined",
    "object-callback:TypeError|Object.groupBy requires that the second argument must be a function",
    "object-notiter:TypeError|Object.groupBy requires that the property of the first argument, items[Symbol.iterator] be a function",
    "object-number:TypeError|Object.groupBy requires that the property of the first argument, items[Symbol.iterator] be a function",
    "map-null:TypeError|Map.groupBy requires that the first argument not be null or undefined",
    "map-callback:TypeError|Map.groupBy requires that the second argument must be a function",
    "map-notiter:TypeError|Map.groupBy requires that the property of the first argument, items[Symbol.iterator] be a function",
    "map-number:TypeError|Map.groupBy requires that the property of the first argument, items[Symbol.iterator] be a function",
    "empty-object:;proto:true",
    "empty-map:0",
    "string:len=2[w,x,];a=len=2[w,x,];b=len=2[y,z,]",
    "indices:len=1[20,]",
    "indices-seen:3",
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
        .expect("run groupBy shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run groupBy file")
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
fn group_by_covers_null_prototypes_keys_order_live_changes_and_abrupt_completion() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn group_by_runs_user_object_key_conversion() {
    let source = "var key = {}; key.toString = function () { return 'x'; };
        print(Object.groupBy([1], function () { return key; }).x[0]);";
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
    assert_success("rust", &output);
    assert_eq!(output.stdout, b"1\n");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn group_by_matches_native() {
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
fn pinned_group_by_stress_files_document_known_gaps() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in ["object-groupBy.js", "map-groupBy.js"] {
        let path = root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        // The position of the unsupported call changes with bytecode
        // layout. Require a single diagnostic with a valid instruction
        // offset and the same opcode, and no partial script output.
        assert_eq!(actual.status.code(), Some(1), "{name}");
        assert!(actual.stdout.is_empty(), "{name}");
        let diagnostic = std::str::from_utf8(&actual.stderr).unwrap().trim_end();
        let offset = diagnostic
            .strip_prefix("Execution error: Unsupported { offset: ")
            .and_then(|tail| tail.strip_suffix(r#", opcode: "op_call" }"#))
            .and_then(|value| value.parse::<usize>().ok());
        assert!(offset.is_some(), "{name}: {diagnostic}");
    }
}
