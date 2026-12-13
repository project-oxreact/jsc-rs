// SPDX-License-Identifier: BSD-3-Clause

//! The `in` operator over compiled bytecode: ordinary objects, arrays,
//! prototype chains, property keys and the TypeError for primitive bases.

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::values::ValueBits as Word;
use std::process::Command;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(100_000).unwrap()
}

fn text(source: &str) -> Vec<u16> {
    value(source).as_utf16().unwrap().to_vec()
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

#[test]
fn in_searches_own_and_inherited_properties() {
    for (source, expected) in [
        ("'a' in {a: 1}", true),
        ("'b' in {a: 1}", false),
        ("'a' in Object.create({a: 1})", true),
        ("'b' in Object.create({a: 1})", false),
        ("'a' in Object.create(Object.create({a: 1}))", true),
        ("0 in [1, 2]", true),
        ("1 in [1, 2]", true),
        ("2 in [1, 2]", false),
        ("0 in [1, , 3]", true),
        ("1 in [1, , 3]", false),
        ("2 in [1, , 3]", true),
        ("'length' in [1, , 3]", true),
        ("var a = [1]; a.extra = 7; 'extra' in a", true),
        ("var a = [1]; a.extra = 7; 1 in a", false),
        (
            "var o = {}; Object.defineProperty(o, 'x', {value: 1}); 'x' in o",
            true,
        ),
        (
            "var o = {}; Object.defineProperty(o, 'x', {value: 1, enumerable: false}); 'x' in o",
            true,
        ),
        ("var o = Object.freeze({a: 1}); 'a' in o", true),
        ("var o = Object.freeze({a: 1}); 'b' in o", false),
        ("var o = Object.create(null); o.x = 1; 'x' in o", true),
        (
            "var o = Object.create(null); o.x = 1; 'toString' in o",
            false,
        ),
        ("var o = Object.preventExtensions({}); 'x' in o", false),
        ("'x' in {x: undefined}", true),
        ("'x' in Object.create(null)", false),
    ] {
        assert_eq!(
            script(source).execute(100_000),
            Ok(if expected { Word::TRUE } else { Word::FALSE }),
            "{source}"
        );
    }
}

#[test]
fn in_converts_string_keys_without_calling_getters() {
    for (source, expected) in [
        ("[1] in {1: true}", true),
        ("[1, 2] in {'1,2': true}", true),
        ("[1, , 3] in {'1,,3': true}", true),
        ("({}) in {'[object Object]': true}", true),
        ("1.5 in {'1.5': true}", true),
        ("-0 in {0: true}", true),
        ("NaN in {NaN: true}", true),
        ("Infinity in {Infinity: true}", true),
        ("-Infinity in {'-Infinity': true}", true),
        ("true in {true: true}", true),
        ("false in {false: true}", true),
        ("null in {null: true}", true),
        ("undefined in {undefined: true}", true),
        ("'' in {'': true}", true),
        ("'0' in {0: true}", true),
        ("0.0 in {0: true}", true),
        ("/x/g in {'/x/g': true}", true),
    ] {
        assert_eq!(
            script(source).execute(100_000),
            Ok(if expected { Word::TRUE } else { Word::FALSE }),
            "{source}"
        );
    }
}

#[test]
fn in_rejects_primitive_bases_with_native_type_errors() {
    for (source, expected) in [
        (
            "var e; try { 1 in 5 } catch (x) { e = x.name + ':' + x.message } e",
            "TypeError:5 is not an Object. (evaluating '1 in 5')",
        ),
        (
            r#"var e; try { "x" in "abc" } catch (x) { e = x.name + ':' + x.message } e"#,
            r#"TypeError:"abc" is not an Object. (evaluating '"x" in "abc"')"#,
        ),
        (
            r#"var e; try { "x" in true } catch (x) { e = x.name + ':' + x.message } e"#,
            r#"TypeError:true is not an Object. (evaluating '"x" in true')"#,
        ),
        (
            r#"var e; try { "x" in null } catch (x) { e = x.name + ':' + x.message } e"#,
            r#"TypeError:null is not an Object. (evaluating '"x" in null')"#,
        ),
        (
            r#"var e; try { "x" in undefined } catch (x) { e = x.name + ':' + x.message } e"#,
            r#"TypeError:undefined is not an Object. (evaluating '"x" in undefined')"#,
        ),
        (
            r#"var v = 5; var e; try { "x" in v } catch (x) { e = x.name + ':' + x.message } e"#,
            r#"TypeError:v is not an Object. (evaluating '"x" in v')"#,
        ),
        (
            r#"var e; try { "x" in (5) } catch (x) { e = x.name + ':' + x.message } e"#,
            r#"TypeError:(5) is not an Object. (evaluating '"x" in (5)')"#,
        ),
        (
            r#"var e; try { "in" in 5 } catch (x) { e = x.name + ':' + x.message } e"#,
            r#"TypeError:5 is not an Object. (evaluating '"in" in 5')"#,
        ),
    ] {
        assert_eq!(text(source), utf16(expected), "{source}");
    }
}

#[test]
fn in_type_errors_preserve_unpaired_surrogate_code_units() {
    let message = text(
        r#"
        var value = "in\uD800";
        try { "in".length in value } catch (e) { e.message }
        "#,
    );
    assert!(message.contains(&0xD800), "message lost the surrogate");
    assert!(!message.contains(&0xFFFD), "message used a replacement");
}

#[test]
fn in_checks_the_base_before_converting_the_key() {
    assert_eq!(
        text(
            r#"
            var log = [];
            var o = {
                toString: function () {
                    log.push('convert');
                    throw new Error('conversion ran');
                }
            };
            try { o in 5 } catch (e) { log.push(e.name); }
            log.join(',')
            "#
        ),
        utf16("TypeError")
    );
    assert_eq!(
        text(
            r#"
            var order = [];
            try {
                (order.push('left'), 'x') in (order.push('right'), 5);
            } catch (e) {}
            order.join(',')
            "#
        ),
        utf16("left,right")
    );
}

#[test]
fn in_works_inside_functions_and_loops() {
    assert_eq!(
        script(
            r#"
            function has(object, key) { return key in object; }
            var array = [1, 2];
            var count = 0;
            for (var index = 0; index < 3; ++index) {
                if (index in array) ++count;
            }
            has({a: 1}, 'a') && !has({a: 1}, 'b') && count === 2
            "#
        )
        .execute(100_000),
        Ok(Word::TRUE)
    );
}

const OBJECT_KEY_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('plain', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; return [key in {a: 1}, log.join(',')].join('|'); });
show('valueof', function () { var log = [], key = {toString: function () { log.push('toString'); return {}; }, valueOf: function () { log.push('valueOf'); return 7; }}; return [key in {7: 1}, log.join(',')].join('|'); });
show('symbol-key', function () { var k = Symbol('k'), key = {}; key[Symbol.toPrimitive] = function () { return k; }; return key in {[k]: 1}; });
show('rhs-first', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { key in 1; return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('rhs-null', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { key in null; return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('proxy', function () { var log = [], p = new Proxy({a: 1}, {has: function (t, k) { log.push('has:' + String(k)); return k in t; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; return [key in p, log.join(',')].join('|'); });
show('proxy-symbol', function () { var log = [], k = Symbol('k'), p = new Proxy({[k]: 1}, {has: function (t, key) { log.push('has:' + String(key)); return key in t; }}); var key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('hook:' + hint); return k; }; return [key in p, log.join(',')].join('|'); });
show('proxy-throws', function () { var p = new Proxy({}, {has: function () { throw new RangeError('has'); }}); var key = {toString: function () { return 'a'; }}; try { key in p; return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('proxy-revoked', function () { var p = Proxy.revocable({}, {}); p.revoke(); var key = {toString: function () { return 'a'; }}; try { key in p.proxy; return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('key-throws', function () { var key = {toString: function () { throw new SyntaxError('key'); }}; var log = [], p = new Proxy({}, {has: function () { log.push('has'); return true; }}); try { key in p; return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('key-revokes', function () { var p = Proxy.revocable({}, {has: function () { return true; }}); var key = {toString: function () { p.revoke(); return 'a'; }}; try { key in p.proxy; return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('object-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return {}; }; try { key in {}; return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('no-default', function () { try { Object.create(null) in {}; return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('array-key', function () { return [1,2] in {'1,2': 1}; });
show('this-custom', function () { function Node(next) { this.next = next; this.value = next ? next.value + 1 : 0; } Node.prototype.toString = function () { return 'node' + this.value; }; var n = new Node(new Node()); return n in {node1: 1}; });
"#;

const OBJECT_KEY_EXPECTED: &str = "\
plain:true|key
valueof:true|toString,valueOf
symbol-key:true
rhs-first:TypeError|1 is not an Object. (evaluating 'key in 1')|
rhs-null:TypeError|null is not an Object. (evaluating 'key in null')|
proxy:true|key,has:a
proxy-symbol:true|hook:string,has:Symbol(k)
proxy-throws:RangeError|has
proxy-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
key-throws:SyntaxError|key|
key-revokes:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
object-result:TypeError|Symbol.toPrimitive returned an object
no-default:TypeError|No default value
array-key:true
this-custom:true
";

fn run_shell(source: &str) -> String {
    let output = Command::new("timeout")
        .arg("20s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Rust shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "rust: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn in_converts_object_keys_observably() {
    assert_eq!(run_shell(OBJECT_KEY_SCRIPT), OBJECT_KEY_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn in_object_keys_match_native_jsc() {
    let native = native_jsc(OBJECT_KEY_SCRIPT);
    assert_eq!(native, OBJECT_KEY_EXPECTED);
    assert_eq!(run_shell(OBJECT_KEY_SCRIPT), native);
}

fn native_jsc(source: &str) -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let output = Command::new("timeout")
        .arg("20s")
        .env("LD_LIBRARY_PATH", lib)
        .arg(&native)
        .arg("-e")
        .arg(source)
        .output()
        .expect("run native jsc");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn in_operator_matches_native_jsc() {
    let source = r#"
    function show(label, value) { print(label + '=' + value); }
    function attempt(label, thunk) {
        try { show(label, thunk()); }
        catch (error) { show(label, error.name + ':' + error.message); }
    }
    var o = {a: 1, "1,2": true, "[object Object]": true, "0": true};
    var child = Object.create(o);
    var array = [1, , 3];
    var bare = Object.create(null);
    bare.x = 1;
    var frozen = Object.freeze({a: 1});
    var hidden = {};
    Object.defineProperty(hidden, 'x', {value: 1, enumerable: false});
    attempt('own', function () { return 'a' in o; });
    attempt('missing', function () { return 'b' in o; });
    attempt('inherited', function () { return 'a' in child; });
    attempt('array0', function () { return 0 in array; });
    attempt('array1', function () { return 1 in array; });
    attempt('array2', function () { return 2 in array; });
    attempt('length', function () { return 'length' in array; });
    attempt('bare', function () { return 'x' in bare; });
    attempt('bareToString', function () { return 'toString' in bare; });
    attempt('hidden', function () { return 'x' in hidden; });
    attempt('frozen', function () { return 'a' in frozen; });
    attempt('arrayKey', function () { return [1, 2] in o; });
    attempt('holeKey', function () { return [1, , 3] in {'1,,3': true}; });
    attempt('objectKey', function () { return ({}) in o; });
    attempt('numberKey', function () { return 1.5 in {'1.5': true}; });
    attempt('negativeZeroKey', function () { return -0 in {'0': true}; });
    attempt('nanKey', function () { return NaN in {NaN: true}; });
    attempt('booleanKey', function () { return true in {true: true}; });
    attempt('nullKey', function () { return null in {null: true}; });
    attempt('undefinedKey', function () { return undefined in {undefined: true}; });
    attempt('regexpKey', function () { return /x/g in {'/x/g': true}; });
    attempt('numberBase', function () { return 1 in 5; });
    attempt('stringBase', function () { return 'x' in 'abc'; });
    attempt('booleanBase', function () { return 'x' in true; });
    attempt('nullBase', function () { return 'x' in null; });
    attempt('undefinedBase', function () { return 'x' in undefined; });
    var variable = 5;
    attempt('variableBase', function () { return 'x' in variable; });
    attempt('parenthesizedBase', function () { return 'x' in (variable); });
    attempt('ambiguousIn', function () { return 'in' in variable; });
    var order = [];
    try { (order.push('left'), 'x') in (order.push('right'), 5); } catch (e) {}
    show('order', order.join(','));
    "#;
    let expected = native_jsc(source);
    let output = Command::new("timeout")
        .arg("20s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Rust shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "rust: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8(output.stdout).unwrap();
    assert_eq!(actual, expected);
}

#[test]
#[ignore = "needs WEBKIT_SOURCE, NATIVE_JSC and WEBKIT_RELEASE"]
fn upstream_in_operator_stress_matches_native() {
    let path = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_SOURCE")
            .expect("WEBKIT_SOURCE must name the pinned WebKit checkout"),
    )
    .join("JSTests/stress/in-by-val-should-throw.js");
    assert!(path.is_file(), "missing {}", path.display());
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let run = |shell: &std::ffi::OsStr, native: bool| {
        let mut command = Command::new("timeout");
        command.args(["30s"]).arg(shell);
        if native {
            command.env("LD_LIBRARY_PATH", &lib);
        } else {
            // Each failed membership check captures an exception stack.
            command.args(["--max-instructions", "30000000"]);
        }
        command.arg(&path);
        let output = command.output().expect("run in operator test");
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{shell:?}: {:?} {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    };
    let expected = run(
        std::env::var_os("NATIVE_JSC")
            .expect("set NATIVE_JSC")
            .as_ref(),
        true,
    );
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), false);
    assert_eq!(actual, expected);
}
