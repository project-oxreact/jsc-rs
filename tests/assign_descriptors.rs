// SPDX-License-Identifier: BSD-3-Clause
//! `Object.assign` and own-property descriptor regressions for typed-array
//! sources and virtual indices.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function t(name, fn) {
    try { print(name + ':ok:' + String(fn())); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
function keys(o) {
    let ks = Reflect.ownKeys(o);
    let out = [];
    for (let i = 0; i < ks.length; i++) {
        let k = ks[i];
        out.push(typeof k === 'symbol' ? 'sym:' + k.description : String(k));
    }
    return out.join(',');
}
function desc(o, k) {
    let x = Object.getOwnPropertyDescriptor(o, k);
    return x ? [typeof x.value === 'undefined' ? 'undef' : x.value,
        x.writable, x.enumerable, x.configurable].join(',') : 'none';
}

t('assign-typed', function () {
    return JSON.stringify(Object.assign({}, new Uint8Array([7, 8])));
});
t('assign-typed-offset', function () {
    let v = new Uint8Array(new ArrayBuffer(4), 1, 2);
    v[0] = 5; v[1] = 6;
    return JSON.stringify(Object.assign({}, v));
});
t('assign-typed-extra', function () {
    let v = new Uint8Array([7, 8]);
    v.x = 3;
    let k = Symbol('k');
    v[k] = 4;
    let o = Object.assign({}, v);
    return [o[0], o[1], o.x, o[k]].join(',');
});
t('assign-typed-oob', function () {
    let ab = new ArrayBuffer(8, {maxByteLength: 8});
    let v = new Uint8Array(ab, 0, 4);
    v[0] = 1;
    ab.resize(0);
    return JSON.stringify(Object.assign({}, v));
});
t('assign-string', function () {
    return JSON.stringify(Object.assign({}, 'ab'));
});
t('assign-symbol', function () {
    let k = Symbol('k');
    let src = {a: 1};
    src[k] = 2;
    let o = Object.assign({}, src);
    return [o.a, Object.getOwnPropertySymbols(o).length, o[k]].join(',');
});
t('assign-nonenum', function () {
    let src = {a: 1};
    Object.defineProperty(src, 'b', {value: 2, enumerable: false});
    return Object.keys(Object.assign({}, src)).join(',');
});
t('assign-order', function () {
    return Object.keys(Object.assign({}, {b: 1, 2: 2, a: 3, 1: 4})).join(',');
});
t('assign-later', function () {
    let o = Object.assign({}, {a: 1, b: 2}, {a: 3, c: 4});
    return Object.keys(o).join(',') + ':' + o.a;
});
t('assign-null-sources', function () {
    return JSON.stringify(Object.assign({}, null, undefined, 5, true, 1n, Symbol('x')));
});
t('assign-array', function () {
    return JSON.stringify(Object.assign({}, [7, 8]));
});
t('assign-typed-frozen', function () {
    return Object.assign(Object.freeze({}), new Uint8Array([7]));
});
t('assign-typed-noext', function () {
    return Object.assign(Object.preventExtensions({}), new Uint8Array([7]));
});
t('assign-index-noext', function () {
    return Object.assign(Object.preventExtensions({}), {0: 7});
});

t('gopd-typed-keys', function () {
    return keys(Object.getOwnPropertyDescriptors(new Uint8Array([7, 8])));
});
t('gopd-typed-desc', function () {
    let x = Object.getOwnPropertyDescriptors(new Uint8Array([7, 8]));
    return [x[0].value, x[0].writable, x[0].enumerable, x[0].configurable].join(',');
});
t('gopd-typed-extra', function () {
    let v = new Uint8Array([7, 8]);
    v.x = 3;
    let k = Symbol('k');
    v[k] = 4;
    let x = Object.getOwnPropertyDescriptors(v);
    return keys(x) + ':' + x.x.value + ':' + x[k].value;
});
t('gopd-typed-oob', function () {
    let ab = new ArrayBuffer(8, {maxByteLength: 8});
    let v = new Uint8Array(ab, 0, 4);
    v[0] = 1;
    ab.resize(0);
    return keys(Object.getOwnPropertyDescriptors(v));
});
t('gopd-dataview', function () {
    return keys(Object.getOwnPropertyDescriptors(new DataView(new ArrayBuffer(8))));
});
t('gopd-arraybuffer', function () {
    return keys(Object.getOwnPropertyDescriptors(new ArrayBuffer(8)));
});
t('gopd-order', function () {
    let src = {b: 1, 2: 2, a: 3, 1: 4};
    Object.defineProperty(src, 'hidden', {value: 5});
    let x = Object.getOwnPropertyDescriptors(src);
    return keys(x) + ':' + x[1].value + ':' + x.a.value + ':' + x.hidden.enumerable;
});
t('gopd-symbol', function () {
    let k = Symbol('k');
    let x = Object.getOwnPropertyDescriptors({a: 1, [k]: 2});
    return keys(x) + ':' + x[k].value;
});
t('gopd-null', function () {
    return Object.getOwnPropertyDescriptors(null);
});
t('gopd-undefined', function () {
    return Object.getOwnPropertyDescriptors(undefined);
});
t('get-typed-index', function () {
    return desc(new Uint8Array([7, 8]), 0);
});
t('get-typed-missing', function () {
    return desc(new Uint8Array([7, 8]), 2);
});
"#;

const EXPECTED: &[&str] = &[
    "assign-typed:ok:{\"0\":7,\"1\":8}",
    "assign-typed-offset:ok:{\"0\":5,\"1\":6}",
    "assign-typed-extra:ok:7,8,3,4",
    "assign-typed-oob:ok:{}",
    "assign-string:ok:{\"0\":\"a\",\"1\":\"b\"}",
    "assign-symbol:ok:1,1,2",
    "assign-nonenum:ok:a",
    "assign-order:ok:1,2,b,a",
    "assign-later:ok:a,b,c:3",
    "assign-null-sources:ok:{}",
    "assign-array:ok:{\"0\":7,\"1\":8}",
    "assign-typed-frozen:TypeError|Attempted to assign to readonly property.",
    "assign-typed-noext:TypeError|Attempted to assign to readonly property.",
    "assign-index-noext:TypeError|Attempted to assign to readonly property.",
    "gopd-typed-keys:ok:0,1",
    "gopd-typed-desc:ok:7,true,true,true",
    "gopd-typed-extra:ok:0,1,x,sym:k:3:4",
    "gopd-typed-oob:ok:",
    "gopd-dataview:ok:",
    "gopd-arraybuffer:ok:",
    "gopd-order:ok:1,2,b,a,hidden:4:3:false",
    "gopd-symbol:ok:a,sym:k:2",
    "gopd-null:TypeError|null is not an object (evaluating 'Object.getOwnPropertyDescriptors(null)')",
    "gopd-undefined:TypeError|undefined is not an object (evaluating 'Object.getOwnPropertyDescriptors(undefined)')",
    "get-typed-index:ok:7,true,true,true",
    "get-typed-missing:ok:none",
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
        .expect("run assignment shell")
}

fn run_file(shell: &OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.arg(path).output().expect("run assignment file")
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
fn assign_and_descriptors_cover_typed_sources_and_ordering() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn assign_and_descriptors_match_native() {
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
fn pinned_object_assign_scripts_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "object-assign-values-order.js",
        "object-assign-enumerable.js",
        "object-assign-empty.js",
        "object-assign-self-assign.js",
        "object-assign-undefined.js",
    ] {
        let path = root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
