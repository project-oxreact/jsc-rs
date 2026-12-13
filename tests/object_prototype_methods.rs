// SPDX-License-Identifier: BSD-3-Clause
//! Direct Object.prototype method regressions.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "30s";

const SCRIPT: &str = r#"
function show(name, value) {
    print(name + ':' + value);
}
var object = {a: 1};
Object.defineProperty(object, 'hidden', {value: 2, enumerable: false});
show('own-a', object.hasOwnProperty('a'));
show('own-hidden', object.hasOwnProperty('hidden'));
show('own-missing', object.hasOwnProperty('z'));
show('enum-a', object.propertyIsEnumerable('a'));
show('enum-hidden', object.propertyIsEnumerable('hidden'));
show('enum-missing', object.propertyIsEnumerable('z'));
var deleted = {x: 1};
show('before-delete', deleted.hasOwnProperty('x'));
delete deleted.x;
show('after-delete', deleted.hasOwnProperty('x'));
show('enum-after-delete', deleted.propertyIsEnumerable('x'));
var proto = {inherited: 1};
var child = Object.create(proto);
child.own = 2;
show('own-inherited', child.hasOwnProperty('inherited'));
show('enum-inherited', child.propertyIsEnumerable('inherited'));
show('own-own', child.hasOwnProperty('own'));
show('proto-chain', proto.isPrototypeOf(child));
show('object-proto-chain', Object.prototype.isPrototypeOf(child));
show('array-proto-array', Array.prototype.isPrototypeOf([]));
show('array-proto-object', Array.prototype.isPrototypeOf({}));
show('array-proto-self', Array.prototype.isPrototypeOf(Array.prototype));
show('object-proto-object', Object.prototype.isPrototypeOf(Object.prototype));
show('object-proto-null', Object.prototype.isPrototypeOf(null));
show('object-proto-undef', Object.prototype.isPrototypeOf(undefined));
show('object-proto-number', Object.prototype.isPrototypeOf(1));
show('object-proto-string', Object.prototype.isPrototypeOf('x'));
show('string-index', 'abc'.hasOwnProperty('0'));
show('string-length', 'abc'.hasOwnProperty('length'));
show('string-two', 'abc'.hasOwnProperty('01'));
show('string-neg', 'abc'.hasOwnProperty(-1));
show('string-enum-index', 'abc'.propertyIsEnumerable('0'));
show('string-enum-length', 'abc'.propertyIsEnumerable('length'));
show('number-own', (5).hasOwnProperty('length'));
show('number-enum', (5).propertyIsEnumerable('x'));
show('boolean-own', true.hasOwnProperty('x'));
show('string-proto-isp', String.prototype.isPrototypeOf('x'));
show('number-proto-isp', Number.prototype.isPrototypeOf(1));
show('bool-proto-isp', Boolean.prototype.isPrototypeOf(true));
var array = [10, , 30];
array.named = 1;
show('array-index', array.hasOwnProperty('1'));
show('array-length', array.hasOwnProperty('length'));
show('array-enum-index', array.propertyIsEnumerable('0'));
show('array-enum-length', array.propertyIsEnumerable('length'));
show('array-enum-hole', array.propertyIsEnumerable('1'));
show('string-proto-length', String.prototype.hasOwnProperty('length'));
show('string-proto-enum-length', String.prototype.propertyIsEnumerable('length'));
show('array-proto-length', Array.prototype.hasOwnProperty('length'));
show('array-proto-enum-length', Array.prototype.propertyIsEnumerable('length'));
show('object-proto-own-proto', Object.prototype.hasOwnProperty('__proto__'));
show('object-proto-enum-proto', Object.prototype.propertyIsEnumerable('__proto__'));
Object.prototype.marker = 7;
show('inherited-own', ({}).hasOwnProperty('marker'));
show('object-proto-own-marker', Object.prototype.hasOwnProperty('marker'));
show('inherited-enum', ({}).propertyIsEnumerable('marker'));
delete Object.prototype.marker;
function makeArguments() { return arguments; }
var args = makeArguments(1, 2, 3);
show('args-length-own', args.hasOwnProperty('length'));
show('args-length-enum', args.propertyIsEnumerable('length'));
show('args-index-own', args.hasOwnProperty('0'));
show('args-index-enum', args.propertyIsEnumerable('0'));
"#;

const EXPECTED: &[&str] = &[
    "own-a:true",
    "own-hidden:true",
    "own-missing:false",
    "enum-a:true",
    "enum-hidden:false",
    "enum-missing:false",
    "before-delete:true",
    "after-delete:false",
    "enum-after-delete:false",
    "own-inherited:false",
    "enum-inherited:false",
    "own-own:true",
    "proto-chain:true",
    "object-proto-chain:true",
    "array-proto-array:true",
    "array-proto-object:false",
    "array-proto-self:false",
    "object-proto-object:false",
    "object-proto-null:false",
    "object-proto-undef:false",
    "object-proto-number:false",
    "object-proto-string:false",
    "string-index:true",
    "string-length:true",
    "string-two:false",
    "string-neg:false",
    "string-enum-index:true",
    "string-enum-length:false",
    "number-own:false",
    "number-enum:false",
    "boolean-own:false",
    "string-proto-isp:false",
    "number-proto-isp:false",
    "bool-proto-isp:false",
    "array-index:false",
    "array-length:true",
    "array-enum-index:true",
    "array-enum-length:false",
    "array-enum-hole:false",
    "string-proto-length:true",
    "string-proto-enum-length:false",
    "array-proto-length:true",
    "array-proto-enum-length:false",
    "object-proto-own-proto:true",
    "object-proto-enum-proto:false",
    "inherited-own:false",
    "object-proto-own-marker:true",
    "inherited-enum:false",
    "args-length-own:true",
    "args-length-enum:false",
    "args-index-own:true",
    "args-index-enum:true",
];

const ERRORS: &str = r#"
function show(name, fn) {
    try { print(name + ':ok:' + fn()); }
    catch (e) { print(name + ':' + e.name + '|' + e.message); }
}
show('nullOwn', function () { return null.hasOwnProperty('x'); });
show('undefOwn', function () { return undefined.hasOwnProperty('x'); });
show('nullIsp', function () { return null.isPrototypeOf({}); });
show('undefEnum', function () { return undefined.propertyIsEnumerable('x'); });
show('shadowOwn5', function () { var o = {hasOwnProperty: 5}; return o.hasOwnProperty('x'); });
show('shadowOwnUndef', function () { var o = {propertyIsEnumerable: undefined}; return o.propertyIsEnumerable('x'); });
show('shadowOwnIsp', function () { var o = {isPrototypeOf: 5}; return o.isPrototypeOf({}); });
show('shadowProto', function () {
    var original = Object.prototype.hasOwnProperty;
    Object.prototype.hasOwnProperty = 5;
    var result;
    try { result = ({}).hasOwnProperty('x'); }
    catch (e) { Object.prototype.hasOwnProperty = original; throw e; }
    Object.prototype.hasOwnProperty = original;
    return result;
});
show('shadowStringProto', function () {
    var original = String.prototype.hasOwnProperty;
    String.prototype.hasOwnProperty = 5;
    var result;
    try { result = 'abc'.hasOwnProperty('0'); }
    catch (e) { String.prototype.hasOwnProperty = original; throw e; }
    String.prototype.hasOwnProperty = original;
    return result;
});
show('nullProto', function () { var o = Object.create(null); return o.hasOwnProperty('x'); });
show('nullProtoShadow', function () { var o = Object.create(null); o.hasOwnProperty = 5; return o.hasOwnProperty('x'); });
show('nullProtoEnum', function () { var o = Object.create(null); return o.propertyIsEnumerable('x'); });
show('shadowStringValue', function () { var o = {hasOwnProperty: 'abc'}; return o.hasOwnProperty('x'); });
show('shadowNullValue', function () { var o = {hasOwnProperty: null}; return o.hasOwnProperty('x'); });
"#;

const EXPECTED_ERRORS: &[&str] = &[
    "nullOwn:TypeError|null is not an object (evaluating 'null.hasOwnProperty')",
    "undefOwn:TypeError|undefined is not an object (evaluating 'undefined.hasOwnProperty')",
    "nullIsp:TypeError|null is not an object (evaluating 'null.isPrototypeOf')",
    "undefEnum:TypeError|undefined is not an object (evaluating 'undefined.propertyIsEnumerable')",
    "shadowOwn5:TypeError|o.hasOwnProperty is not a function. (In 'o.hasOwnProperty('x')', 'o.hasOwnProperty' is 5)",
    "shadowOwnUndef:TypeError|o.propertyIsEnumerable is not a function. (In 'o.propertyIsEnumerable('x')', 'o.propertyIsEnumerable' is undefined)",
    "shadowOwnIsp:TypeError|o.isPrototypeOf is not a function. (In 'o.isPrototypeOf({})', 'o.isPrototypeOf' is 5)",
    "shadowProto:TypeError|({}).hasOwnProperty is not a function. (In '({}).hasOwnProperty('x')', '({}).hasOwnProperty' is 5)",
    "shadowStringProto:TypeError|'abc'.hasOwnProperty is not a function. (In ''abc'.hasOwnProperty('0')', ''abc'.hasOwnProperty' is 5)",
    "nullProto:TypeError|o.hasOwnProperty is not a function. (In 'o.hasOwnProperty('x')', 'o.hasOwnProperty' is undefined)",
    "nullProtoShadow:TypeError|o.hasOwnProperty is not a function. (In 'o.hasOwnProperty('x')', 'o.hasOwnProperty' is 5)",
    "nullProtoEnum:TypeError|o.propertyIsEnumerable is not a function. (In 'o.propertyIsEnumerable('x')', 'o.propertyIsEnumerable' is undefined)",
    "shadowStringValue:TypeError|o.hasOwnProperty is not a function. (In 'o.hasOwnProperty('x')', 'o.hasOwnProperty' is \"abc\")",
    "shadowNullValue:TypeError|o.hasOwnProperty is not a function. (In 'o.hasOwnProperty('x')', 'o.hasOwnProperty' is null)",
];

const TO_STRING_CALL: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('alias',function(){let tag=Object.prototype.toString;fullGC();return [tag.name,tag.length,tag.call(new Uint16Array(0)),tag.apply(null,[])].join('|')});
show('foreign',function(){let g=createGlobalObject(),tag=g.Object.prototype.toString;return tag.call({get [Symbol.toStringTag](){return 'foreign'}})});
show('regexp-alias',function(){let text=RegExp.prototype.toString;return text.call({source:'x',flags:'i'})});
show('symbol', function () { return Object.prototype.toString.call(Symbol('x')); });
show('boxed-symbol', function () { return Object.prototype.toString.call(Object(Symbol('x'))); });
show('symbol-tag-deleted', function () { var tag = Symbol.prototype[Symbol.toStringTag]; delete Symbol.prototype[Symbol.toStringTag]; try { return [Object.prototype.toString.call(Symbol()), Object.prototype.toString.call(Object(Symbol()))].join('|'); } finally { Symbol.prototype[Symbol.toStringTag] = tag; } });
show('null', function () { return Object.prototype.toString.call(null); });
show('undefined', function () { return Object.prototype.toString.call(undefined); });
show('number', function () { return Object.prototype.toString.call(1); });
show('boxed-number', function () { return Object.prototype.toString.call(new Number(1)); });
show('string', function () { return Object.prototype.toString.call('x'); });
show('array', function () { return Object.prototype.toString.call([]); });
show('function', function () { return Object.prototype.toString.call(function () {}); });
show('plain', function () { return Object.prototype.toString.call({}); });
show('custom', function () { var o = {}; o[Symbol.toStringTag] = 'X'; return Object.prototype.toString.call(o); });
show('inherited', function () { var p = {}; p[Symbol.toStringTag] = 'P'; var o = Object.create(p); return Object.prototype.toString.call(o); });
show('getter', function () { var log = [], o = {}; Object.defineProperty(o, Symbol.toStringTag, {get: function () { log.push('get'); return 'G'; }, configurable: true}); return [Object.prototype.toString.call(o), log.join(',')].join('|'); });
show('inherited-getter', function () { var log = [], p = {}; Object.defineProperty(p, Symbol.toStringTag, {get: function () { log.push('get'); return 'PG'; }, configurable: true}); var o = Object.create(p); return [Object.prototype.toString.call(o), log.join(',')].join('|'); });
show('getter-throws', function () { var o = {}; Object.defineProperty(o, Symbol.toStringTag, {get: function () { throw new RangeError('tag'); }, configurable: true}); return Object.prototype.toString.call(o); });
show('nonstring', function () { var o = {}; o[Symbol.toStringTag] = 5; return Object.prototype.toString.call(o); });
show('accessor-nonstring', function () { var o = {}; Object.defineProperty(o, Symbol.toStringTag, {get: function () { return 5; }, configurable: true}); return Object.prototype.toString.call(o); });
show('tag-symbol', function () { var o = {}; o[Symbol.toStringTag] = Symbol('t'); return Object.prototype.toString.call(o); });
show('proxy', function () { var log = [], o = {}; o[Symbol.toStringTag] = 'PX'; var p = new Proxy(o, {get: function (t, k) { log.push('get:' + String(k)); return t[k]; }}); return [Object.prototype.toString.call(p), log.join(',')].join('|'); });
show('array-nonstring', function () { Object.defineProperty(Array.prototype, Symbol.toStringTag, {get: function () { return 5; }, configurable: true}); try { return Object.prototype.toString.call([]); } finally { delete Array.prototype[Symbol.toStringTag]; } });
"#;

const EXPECTED_TO_STRING_CALL: &[&str] = &[
    "alias:toString|0|[object Uint16Array]|[object Null]",
    "foreign:[object foreign]",
    "regexp-alias:/x/i",
    "symbol:[object Symbol]",
    "boxed-symbol:[object Symbol]",
    "symbol-tag-deleted:[object Object]|[object Object]",
    "null:[object Null]",
    "undefined:[object Undefined]",
    "number:[object Number]",
    "boxed-number:[object Number]",
    "string:[object String]",
    "array:[object Array]",
    "function:[object Function]",
    "plain:[object Object]",
    "custom:[object X]",
    "inherited:[object P]",
    "getter:[object G]|get",
    "inherited-getter:[object PG]|get",
    "getter-throws:RangeError|tag",
    "nonstring:[object Object]",
    "accessor-nonstring:[object Object]",
    "tag-symbol:[object Object]",
    "proxy:[object PX]|get:Symbol(Symbol.toStringTag)",
    "array-nonstring:[object Array]",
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
        .expect("run Object.prototype method shell")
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
        .expect("run Object.prototype method file")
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
fn object_prototype_methods_use_descriptors_and_prototypes() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, SCRIPT);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED);
}

#[test]
fn object_prototype_to_string_call_observes_tags() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, TO_STRING_CALL);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED_TO_STRING_CALL);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn object_prototype_to_string_call_matches_native() {
    let (native, lib) = native_shell();
    let native_output = run_script(&native, Some(&lib), TO_STRING_CALL);
    let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, TO_STRING_CALL);
    assert_success("native", &native_output);
    assert_success("rust", &actual);
    assert_eq!(
        String::from_utf8_lossy(&native_output.stdout)
            .lines()
            .collect::<Vec<_>>(),
        EXPECTED_TO_STRING_CALL
    );
    assert_eq!(actual.stdout, native_output.stdout);
}

#[test]
fn object_prototype_methods_report_shadowing_and_nullish_errors() {
    let output = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, ERRORS);
    assert_success("rust", &output);
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual.lines().collect::<Vec<_>>(), EXPECTED_ERRORS);
}

#[test]
fn object_prototype_methods_are_direct_only() {
    let output = run_script(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        "print(Object.prototype.hasOwnProperty === undefined, \
         Object.prototype.isPrototypeOf === undefined, \
         Object.prototype.propertyIsEnumerable === undefined);",
    );
    assert_success("rust", &output);
    assert_eq!(output.stdout, b"true true true\n");
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn object_prototype_methods_match_native() {
    let (native, lib) = native_shell();
    for (label, source, expected) in [
        ("values", SCRIPT, EXPECTED),
        ("errors", ERRORS, EXPECTED_ERRORS),
    ] {
        let native_output = run_script(&native, Some(&lib), source);
        let actual = run_script(env!("CARGO_BIN_EXE_jsc").as_ref(), None, source);
        assert_success(&format!("native {label}"), &native_output);
        assert_success(&format!("rust {label}"), &actual);
        let native_lines = String::from_utf8_lossy(&native_output.stdout);
        assert_eq!(
            native_lines.lines().collect::<Vec<_>>(),
            expected,
            "{label}"
        );
        assert_eq!(actual.stdout, native_output.stdout, "{label}");
    }
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn pinned_object_prototype_stress_files() {
    let source_root = PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    );
    let (native, lib) = native_shell();
    for name in [
        "array-concat-multiple-arguments-holes.js",
        "for-in-has-own-property-complex.js",
        "for-in-has-own-property-shouldnt-flush-registers.js",
        "arguments-length-always-dont-enum.js",
        "for-in-enumerable-shadow.js",
    ] {
        let path = source_root.join("JSTests/stress").join(name);
        let expected = run_file(&native, Some(&lib), &path);
        let actual = run_file(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &path);
        assert_success(&format!("native {name}"), &expected);
        assert_success(&format!("rust {name}"), &actual);
        assert_eq!(actual.stdout, expected.stdout, "{name}");
    }
}
