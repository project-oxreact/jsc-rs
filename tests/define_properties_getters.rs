// SPDX-License-Identifier: BSD-3-Clause
//! Descriptor getters and deferred definitions for `Object.defineProperties`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function t(name, fn) {
    try { print(name + ':ok:' + String(fn())); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
t('all-before-define', function () {
    let log = [], target = {};
    let props = {
        a: {get value(){ log.push('a:' + Object.hasOwn(target, 'a')); return 1 }, get enumerable(){ return true }},
        b: {get value(){ log.push('b:' + Object.hasOwn(target, 'a')); return 2 }, get enumerable(){ return true }}
    };
    Object.defineProperties(target, props);
    return [Object.getOwnPropertyNames(target).join(','), target.a, target.b, log.join(',')].join('|');
});
t('throw-before-define', function () {
    let log = [], target = {};
    let props = {
        a: {get value(){ log.push('a'); return 1 }, get enumerable(){ return true }},
        b: {get value(){ log.push('b'); throw new Error('boom') }, get enumerable(){ return true }}
    };
    try { Object.defineProperties(target, props) } catch (e) { return [e.name, e.message, log.join(','), Object.getOwnPropertyNames(target).length].join('|'); }
});
t('accessor-error', function () {
    let log = [], target = {};
    let props = {
        a: {get value(){ log.push('a'); return 1 }, get enumerable(){ return true }},
        b: {get value(){ log.push('b'); return 2 }, get enumerable(){ return true }, get get(){ log.push('g'); return 3 }}
    };
    try { Object.defineProperties(target, props) } catch (e) { return [e.name, e.message, log.join(','), Object.getOwnPropertyNames(target).length].join('|'); }
});
t('mutation-delete', function () {
    let log = [], target = {};
    let props = {a: {get value(){ log.push('a'); delete props.b; return 1 }, get enumerable(){ return true }}, b: {value: 2}, c: {value: 4}};
    try { Object.defineProperties(target, props) } catch (e) { return [e.name, e.message, log.join(','), Object.getOwnPropertyNames(target).length].join('|'); }
});
t('mutation-hide', function () {
    let log = [], target = {};
    let props = {a: {get value(){ log.push('a'); Object.defineProperty(props, 'c', {enumerable: false}); return 1 }, get enumerable(){ return true }}, b: {value: 2}, c: {value: 4}};
    Object.defineProperties(target, props);
    return [Object.getOwnPropertyNames(target).join(','), target.a, target.b, target.c, log.join(',')].join('|');
});
t('mutation-slow-delete', function () {
    let log = [], target = {}, props = {};
    Object.defineProperty(props, 'a', {get: function(){ log.push('a'); delete props.b; return {value: 1} }, enumerable: true});
    props.b = {value: 2};
    Object.defineProperties(target, props);
    return [Object.getOwnPropertyNames(target).join(','), target.a, target.b, log.join(',')].join('|');
});
t('symbol-order', function () {
    let s = Symbol('s'), log = [], target = {};
    let props = {b: {value: 1}, 2: {value: 2}, a: {value: 3}, 1: {value: 4}};
    props[s] = {get value(){ log.push('s'); return 5 }, get enumerable(){ return true }};
    Object.defineProperty(props, 'hidden', {value: {value: 6}, enumerable: false});
    Object.defineProperties(target, props);
    return [Object.getOwnPropertyNames(target).join(','), Object.getOwnPropertySymbols(target).length, target[s], log.join(',')].join('|');
});
t('accessor-identity', function () {
    let g = function(){ return 7 }, s = function(v){ this.v = v };
    let target = {};
    Object.defineProperties(target, {x: {get: g, set: s, enumerable: true, configurable: true}, y: {get: undefined, set: undefined}});
    let x = Object.getOwnPropertyDescriptor(target, 'x'), y = Object.getOwnPropertyDescriptor(target, 'y');
    return [x.get === g, x.set === s, x.enumerable, x.configurable, target.x, target.x = 4, target.v, y.get === undefined, y.set === undefined].join('|');
});
t('definition-failure', function () {
    let log = [], target = {};
    Object.defineProperty(target, 'b', {value: 0, configurable: false});
    let props = {a: {value: 1, enumerable: true}, b: {get value(){ log.push('b'); return 2 }, get enumerable(){ return true }}, c: {value: 3}};
    try { Object.defineProperties(target, props) } catch (e) { return [e.name, e.message, log.join(','), Object.getOwnPropertyNames(target).join(','), target.a, target.b].join('|'); }
});
t('generic', function () {
    let target = {};
    Object.defineProperty(target, 'x', {value: 1, writable: true, enumerable: true, configurable: true});
    Object.defineProperties(target, {x: {enumerable: false}});
    let d = Object.getOwnPropertyDescriptor(target, 'x');
    return [d.value, d.writable, d.enumerable, d.configurable, Object.keys(target).length].join('|');
});
t('inherited-ignored', function () {
    let target = {}, proto = {inherited: {value: 9}}, props = Object.create(proto);
    props.own = {value: 1};
    Object.defineProperties(target, props);
    return [Object.getOwnPropertyNames(target).join(','), target.own, target.inherited].join('|');
});
t('gc-root', function () {
    function make() {
        let value = {n: 1};
        return {get a(){ gc(); return {value: value} }, get b(){ return {value: {n: 2}} }};
    }
    let props = make();
    gc();
    let target = {};
    Object.defineProperties(target, props);
    gc();
    return [target.a.n, target.b.n].join('|');
});
"#;

const EXPECTED: &[&str] = &[
    "all-before-define:ok:a,b|1|2|a:false,b:false",
    "throw-before-define:ok:Error|boom|a,b|0",
    "accessor-error:ok:TypeError|Getter must be a function.|a,b,g|0",
    "mutation-delete:ok:TypeError|Property description must be an object.|a|0",
    "mutation-hide:ok:a,b,c|1|2|4|a",
    "mutation-slow-delete:ok:a|1||a",
    "symbol-order:ok:1,2,b,a|1|5|s",
    "accessor-identity:ok:true|true|true|true|7|4|4|true|true",
    "definition-failure:ok:TypeError|Attempting to change enumerable attribute of unconfigurable property.|b|b,a|1|0",
    "generic:ok:1|true|false|true|0",
    "inherited-ignored:ok:own|1|",
    "gc-root:ok:1|2",
];

fn run_script(shell: &std::ffi::OsStr, native_lib: Option<&Path>, source: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", source])
        .output()
        .expect("run defineProperties shell")
}

fn run_file(shell: &std::ffi::OsStr, native_lib: Option<&Path>, path: &Path) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell).arg(path);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command.output().expect("run defineProperties file")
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
fn define_properties_getters_convert_before_definition() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn define_properties_getters_match_native_jsc() {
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

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_define_properties_scripts_match_native() {
    let root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    for name in [
        "object-define-properties-index-adjust.js",
        "symbol-define-property.js",
    ] {
        let path = root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
