// SPDX-License-Identifier: BSD-3-Clause
//! Scripted getters on the descriptor object accepted by
//! `Object.defineProperty` and `Reflect.defineProperty`.

use std::path::PathBuf;
use std::process::{Command, Output};

const TIMEOUT: &str = "20s";

const SCRIPT: &str = r#"
function t(name, fn) {
    try { print(name + ':ok:' + String(fn())); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
t('order-data', function () {
    let log = [];
    let d = {get value(){ log.push('value'); return 7 }, get writable(){ log.push('writable'); return true },
             get enumerable(){ log.push('enumerable'); return true }, get configurable(){ log.push('configurable'); return true }};
    let o = {};
    Object.defineProperty(o, 'x', d);
    return [o.x, Object.keys(o).join(','), log.join(',')].join('|');
});
t('order-accessor', function () {
    let log = [];
    let g = function(){ return 5 }, s = function(v){ this.v = v };
    let d = {get get(){ log.push('get'); return g }, get set(){ log.push('set'); return s },
             get enumerable(){ log.push('enum'); return true }, get configurable(){ log.push('conf'); return true }};
    let o = {};
    Object.defineProperty(o, 'x', d);
    let x = Object.getOwnPropertyDescriptor(o, 'x');
    return [x.get === g, x.set === s, x.enumerable, x.configurable, log.join(',')].join('|');
});
t('inherited', function () {
    let log = [];
    let proto = {get value(){ log.push('proto value'); return 3 }, get enumerable(){ log.push('proto enum'); return true }};
    let d = Object.create(proto);
    let o = {};
    Object.defineProperty(o, 'x', d);
    return [o.x, Object.keys(o).join(','), log.join(',')].join('|');
});
t('throws', function () {
    let log = [];
    let d = {get enumerable(){ log.push('e'); return true }, get value(){ log.push('v'); throw new Error('boom') },
             get writable(){ log.push('w'); return true }};
    let o = {};
    try { Object.defineProperty(o, 'x', d) } catch (e) { return [e.name, e.message, log.join(','), Object.getOwnPropertyNames(o).length].join('|'); }
});
t('badget', function () {
    let log = [];
    let d = {get get(){ log.push('get'); return 1 }, get set(){ log.push('set'); return function(){} }};
    let o = {};
    try { Object.defineProperty(o, 'x', d) } catch (e) { return [e.name, e.message, log.join(',')].join('|'); }
});
t('badset', function () {
    let log = [];
    let d = {get set(){ log.push('set'); return 2 }, get get(){ log.push('get'); return function(){} }};
    let o = {};
    try { Object.defineProperty(o, 'x', d) } catch (e) { return [e.name, e.message, log.join(',')].join('|'); }
});
t('mutate-add', function () {
    let log = [];
    let d = {get enumerable(){ log.push('e'); Object.defineProperty(d, 'value', {value: 9, configurable: true}); return true },
             get configurable(){ log.push('c'); return true }};
    let o = {};
    Object.defineProperty(o, 'x', d);
    return [o.x, log.join(',')].join('|');
});
t('mutate-delete', function () {
    let log = [];
    let d = {get enumerable(){ log.push('e'); delete d.value; return false }, value: 4, get value(){ log.push('v'); return 5 }};
    let o = {};
    Object.defineProperty(o, 'x', d);
    return [String(o.x), Object.keys(o).join(','), log.join(',')].join('|');
});
t('mutate-target', function () {
    let o = {before: 1};
    let d = {get value(){ o.during = 2; return 3 }, get enumerable(){ return true },
             get writable(){ return true }, get configurable(){ return true }};
    Object.defineProperty(o, 'x', d);
    return [o.before, o.during, o.x, Object.keys(o).join(',')].join('|');
});
t('mutate-writable', function () {
    let log = [];
    let d = {get value(){ log.push('v'); this.writable = 1; return 7 }};
    let o = {};
    Object.defineProperty(o, 'x', d);
    return [o.x, Object.getOwnPropertyDescriptor(o, 'x').writable, log.join(',')].join('|');
});
t('mixed', function () {
    let log = [];
    let d = {get enumerable(){ log.push('e'); return true }, get configurable(){ log.push('c'); return true },
             get value(){ log.push('v'); return 1 }, get writable(){ log.push('w'); return true },
             get get(){ log.push('g'); return function(){} }, get set(){ log.push('s'); return function(){} }};
    let o = {};
    try { Object.defineProperty(o, 'x', d) } catch (e) { return [e.name, e.message, log.join(','), Object.getOwnPropertyNames(o).length].join('|'); }
});
t('value-identity', function () {
    let v = {n: 1};
    let d = {get value(){ return v }, get writable(){ return true }, get enumerable(){ return true }, get configurable(){ return true }};
    let o = {};
    Object.defineProperty(o, 'x', d);
    return [o.x === v, Object.getOwnPropertyDescriptor(o, 'x').value === v].join('|');
});
t('undefined-halves', function () {
    let log = [];
    let d = {get get(){ log.push('g'); return undefined }, get set(){ log.push('s'); return undefined },
             get enumerable(){ log.push('e'); return true }};
    let o = {};
    Object.defineProperty(o, 'x', d);
    let x = Object.getOwnPropertyDescriptor(o, 'x');
    return [x.get === undefined, x.set === undefined, x.enumerable, log.join(',')].join('|');
});
t('gc-root', function () {
    function make() {
        let value = {n: 1};
        return {get value(){ gc(); return value }, get writable(){ return true },
                get enumerable(){ return true }, get configurable(){ return true }};
    }
    let d = make();
    gc();
    let o = {};
    Object.defineProperty(o, 'x', d);
    gc();
    return [o.x.n, Object.getOwnPropertyDescriptor(o, 'x').value.n].join('|');
});
t('reflect', function () {
    let log = [];
    let g = function(){ return 4 };
    let d = {get get(){ log.push('g'); return g }, get enumerable(){ log.push('e'); return true }};
    let o = {};
    let ok = Reflect.defineProperty(o, 'x', d);
    return [ok, o.x, log.join(',')].join('|');
});
t('reflect-reject', function () {
    let log = [];
    let o = {};
    Object.defineProperty(o, 'x', {value: 1, configurable: false});
    let d = {get value(){ log.push('v'); return 2 }};
    let ok = Reflect.defineProperty(o, 'x', d);
    return [ok, o.x, log.join(',')].join('|');
});
t('not-object', function () {
    try { Object.defineProperty({}, 'x', 1) } catch (e) { return [e.name, e.message].join('|'); }
});
"#;

const EXPECTED: &[&str] = &[
    "order-data:ok:7|x|enumerable,configurable,value,writable",
    "order-accessor:ok:true|true|true|true|enum,conf,get,set",
    "inherited:ok:3|x|proto enum,proto value",
    "throws:ok:Error|boom|e,v|0",
    "badget:ok:TypeError|Getter must be a function.|get",
    "badset:ok:TypeError|Setter must be a function.|get,set",
    "mutate-add:ok:9|e,c",
    "mutate-delete:ok:undefined||e",
    "mutate-target:ok:1|2|3|before,during,x",
    "mutate-writable:ok:7|true|v",
    "mixed:ok:TypeError|Invalid property.  'value' present on property with getter or setter.|e,c,v,w,g,s|0",
    "value-identity:ok:true|true",
    "undefined-halves:ok:true|true|true|e,g,s",
    "gc-root:ok:1|1",
    "reflect:ok:true|4|e,g",
    "reflect-reject:ok:false|1|v",
    "not-object:ok:TypeError|Property description must be an object.",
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
        .expect("run descriptor getter shell")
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
fn descriptor_getters_cover_order_mutation_and_errors() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn descriptor_getters_match_native_jsc() {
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
