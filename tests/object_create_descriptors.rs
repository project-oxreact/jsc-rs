// SPDX-License-Identifier: BSD-3-Clause
//! Descriptor getters, key order and abrupt completion for
//! `Object.create(proto, properties)`.

use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function t(name, fn) {
    try { print(name + ':ok:' + String(fn())); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
t('order', function () {
    let log = [], proto = {base: 1};
    let o = Object.create(proto, {
        a: {get value(){ log.push('a'); return 2 }, get enumerable(){ return true }},
        b: {get value(){ log.push('b'); return 3 }, get enumerable(){ return true }}
    });
    return [Object.getPrototypeOf(o) === proto, o.base, o.a, o.b, Object.keys(o).join(','), log.join(',')].join('|');
});
t('accessor', function () {
    let g = function(){ return 4 }, s = function(v){ this.v = v };
    let o = Object.create(null, {x: {get: g, set: s, enumerable: true, configurable: true}});
    let d = Object.getOwnPropertyDescriptor(o, 'x');
    return [o.x, d.get === g, d.set === s, Object.getPrototypeOf(o) === null, o.x = 7, o.v].join('|');
});
t('throws', function () {
    let log = [];
    try {
        Object.create({}, {
            a: {get value(){ log.push('a'); return 1 }, get enumerable(){ return true }},
            b: {get value(){ log.push('b'); throw new Error('boom') }, get enumerable(){ return true }}
        });
    } catch (e) { return [e.name, e.message, log.join(',')].join('|'); }
});
t('bad-proto', function () { Object.create(5); });
t('missing-proto', function () { Object.create(); });
t('null-props', function () { Object.create({}, null); });
t('undefined-props', function () {
    let p = {};
    let o = Object.create(p, undefined);
    return [Object.getPrototypeOf(o) === p, Object.getOwnPropertyNames(o).length].join('|');
});
t('scalar-props', function () {
    let o = Object.create(null, 5);
    return Object.getOwnPropertyNames(o).length;
});
t('string-props', function () { Object.create({}, 'ab'); });
t('empty-string-props', function () {
    let o = Object.create({}, '');
    return Object.getOwnPropertyNames(o).length;
});
t('mutation-delete', function () {
    let log = [];
    let props = {a: {get value(){ log.push('a'); delete props.b; return 1 }, get enumerable(){ return true }}, b: {value: 2}, c: {value: 4}};
    try { Object.create({}, props); } catch (e) { return [e.name, e.message, log.join(',')].join('|'); }
});
t('mutation-hide', function () {
    let log = [];
    let props = {a: {get value(){ log.push('a'); Object.defineProperty(props, 'c', {enumerable: false}); return 1 }, get enumerable(){ return true }}, b: {value: 2}, c: {value: 4}};
    let o = Object.create({}, props);
    return [Object.getOwnPropertyNames(o).join(','), o.a, o.b, o.c, log.join(',')].join('|');
});
t('symbols', function () {
    let s = Symbol('s'), log = [];
    let props = {b: {value: 1}, 1: {value: 2}};
    props[s] = {get value(){ log.push('s'); return 3 }, get enumerable(){ return true }};
    let o = Object.create(null, props);
    return [Object.getOwnPropertyNames(o).join(','), Object.getOwnPropertySymbols(o).length, o[s], log.join(',')].join('|');
});
t('proto-getters-not-read', function () {
    let log = [];
    let bad = {get value(){ log.push('proto'); return 1 }};
    try { Object.create(5, {a: bad}); } catch (e) { return [e.name, log.join(',')].join('|'); }
});
"#;

const EXPECTED: &[&str] = &[
    "order:ok:true|1|2|3|a,b|a,b",
    "accessor:ok:4|true|true|true|7|7",
    "throws:ok:Error|boom|a,b",
    "bad-proto:TypeError|Object prototype may only be an Object or null.",
    "missing-proto:TypeError|Object prototype may only be an Object or null.",
    "null-props:TypeError|null is not an object (evaluating 'Object.create({}, null)')",
    "undefined-props:ok:true|0",
    "scalar-props:ok:0",
    "string-props:TypeError|Property description must be an object.",
    "empty-string-props:ok:0",
    "mutation-delete:ok:TypeError|Property description must be an object.|a",
    "mutation-hide:ok:a,b,c|1|2|4|a",
    "symbols:ok:1,b|1|3|s",
    "proto-getters-not-read:ok:TypeError|",
];

fn run_script(
    shell: &std::ffi::OsStr,
    native_lib: Option<&std::path::Path>,
    source: &str,
) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run Object.create shell")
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
fn object_create_converts_properties_before_definition() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn object_create_descriptors_match_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let expected = run_script(&native, Some(&lib), SCRIPT);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("native", &expected);
    assert_success("rust", &actual);
    assert_eq!(
        String::from_utf8_lossy(&expected.stdout)
            .lines()
            .collect::<Vec<_>>(),
        EXPECTED
    );
    assert_eq!(actual.stdout, expected.stdout);
}
