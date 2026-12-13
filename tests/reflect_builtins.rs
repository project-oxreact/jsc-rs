// SPDX-License-Identifier: BSD-3-Clause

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

#[test]
fn reflect_ordinary_data_operations_share_object_space() {
    assert_eq!(
        script(
            r"
            var o = {x: 1};
            Reflect.get(o, 'x') === 1 && Reflect.has(o, 'x') &&
                Reflect.set(o, 'x', 2) && o.x === 2 &&
                Reflect.defineProperty(o, 'y', {value: 3, enumerable: true, configurable: true}) &&
                o.y === 3 && Reflect.deleteProperty(o, 'y') &&
                !Reflect.has(o, 'y') &&
                Reflect.getPrototypeOf(o) === Object.getPrototypeOf(o) &&
                Reflect.isExtensible(o)
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            var inherited = Object.create({x: 1});
            var receiver = {};
            Reflect.get(Object.getPrototypeOf({}), '__proto__', receiver) ===
                Object.getPrototypeOf(receiver) &&
                Reflect.set(inherited, 'y', 2, receiver) &&
                receiver.y === 2 && !Reflect.has(inherited, 'y') &&
                Reflect.has(inherited, 'x')
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn reflect_descriptor_reads_own_data_without_boxing() {
    let source = r"
        let proto = {inherited: 1};
        let o = Object.create(proto);
        let k = Symbol('k');
        Object.defineProperty(o, k, {value: proto, writable: true});
        let d = Reflect.getOwnPropertyDescriptor(o, k);
        let ok = d.value === proto && d.writable && !d.enumerable && !d.configurable;
        d.value = 7;
        let bad = 0;
        for (let target of ['s', false, 1, 1n, Symbol(), null, undefined]) {
            try { Reflect.getOwnPropertyDescriptor(target, {toString(){throw 9}}) }
            catch (e) { if (e.name === 'TypeError') bad++ }
        }
        ok && bad === 7 && o[k] === proto &&
            Reflect.getOwnPropertyDescriptor(o, 'inherited') === undefined &&
            Reflect.getOwnPropertyDescriptor([,2], 0) === undefined &&
            Reflect.getOwnPropertyDescriptor([,2], 1).value === 2 &&
            Reflect.getOwnPropertyDescriptor({undefined: 4}).value === 4
    ";
    assert_eq!(script(source).execute(100_000), Ok(Word::TRUE));
}

#[test]
fn reflect_own_keys_and_prototype_operations_keep_order() {
    assert_eq!(
        text(
            r"
            var o = {b: 1, 2: 2, a: 3, 1: 4};
            Object.defineProperty(o, 'hidden', {value: 5});
            var keys = Reflect.ownKeys(o);
            keys.join(',') + '|' +
                Reflect.ownKeys([1,,3]).join(',') + '|' +
                Reflect.ownKeys(Object.create(null)).length
            "
        ),
        "1,2,b,a,hidden|0,2,length|0"
            .encode_utf16()
            .collect::<Vec<_>>()
    );

    assert_eq!(
        script(
            r"
            var a = {};
            var b = {};
            Reflect.setPrototypeOf(a, b) === true &&
                Reflect.getPrototypeOf(a) === b &&
                Reflect.preventExtensions(b) === true &&
                Reflect.isExtensible(b) === false &&
                Reflect.preventExtensions(a) === true &&
                Reflect.setPrototypeOf(a, {}) === false
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn reflect_define_property_distinguishes_false_from_exceptions() {
    assert_eq!(
        script(
            r"
            var frozen = Object.preventExtensions({});
            var readonly = {};
            Object.defineProperty(readonly, 'x', {
                value: 1, writable: false, configurable: false
            });
            var nonconfig = {};
            Object.defineProperty(nonconfig, 'x', {
                value: 1, writable: true, configurable: false
            });
            Reflect.defineProperty(frozen, 'x', {value: 1}) === false &&
                Reflect.defineProperty(readonly, 'x', {value: 2}) === false &&
                Reflect.set(readonly, 'x', 2) === false &&
                Reflect.deleteProperty(nonconfig, 'x') === false &&
                Reflect.deleteProperty(nonconfig, 'missing') === true
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    assert_eq!(
        script(
            r"
            var a = [1, 2, 3];
            Reflect.defineProperty(a, 'length', {value: 1}) &&
                a.length === 1 && !(1 in a) &&
                Reflect.defineProperty(a, 'length', {value: 3}) &&
                a.length === 3 && !(1 in a)
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );

    for (source, expected) in [
        (
            "var e; try { Reflect.defineProperty([], 'length', {value:-1}) } catch (x) { e=x.name+':'+x.message } e",
            "RangeError:Invalid array length",
        ),
        (
            "var e; try { Reflect.defineProperty({}, 'x', 1) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Property description must be an object.",
        ),
        (
            "var e; try { Reflect.get(1, 'x') } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Reflect.get requires the first argument be an object",
        ),
        (
            "var e; try { Reflect.set(1, 'x', 2) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Reflect.set requires the first argument be an object",
        ),
        (
            "var e; try { Reflect.ownKeys(null) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Reflect.ownKeys requires the first argument be an object",
        ),
        (
            "var e; try { Reflect.setPrototypeOf({}, 1) } catch (x) { e=x.name+':'+x.message } e",
            "TypeError:Reflect.setPrototypeOf requires the second argument be either an object or null",
        ),
    ] {
        assert_eq!(
            text(source),
            expected.encode_utf16().collect::<Vec<_>>(),
            "{source}"
        );
    }
}

#[test]
fn invalid_accessor_redefinitions_never_call_the_callback() {
    assert_eq!(
        script(
            r"
            let o = {}, calls = 0, refused = 0;
            Object.defineProperty(o, 'x', {value: 42});
            let d = {get(){ calls++ }, set(v){ calls++ }};
            try { Object.defineProperty(o, 'x', d) }
            catch(e) { if (e.name === 'TypeError') refused++ }
            !Reflect.defineProperty(o, 'x', d) &&
            !Reflect.defineProperty(Object.preventExtensions({}), 'x', d) &&
            refused === 1 && calls === 0 && o.x === 42
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn reflect_define_property_installs_script_accessors_and_reports_rejections() {
    assert_eq!(
        script(
            r"
            var getter = function () { return this.value }, setter = function (v) { this.value = v };
            var o = {value: 1};
            var defined = Reflect.defineProperty(o, 'x', {
                get: getter, set: setter, enumerable: true, configurable: true
            });
            var d = Reflect.getOwnPropertyDescriptor(o, 'x');
            var same = Reflect.defineProperty(o, 'x', {get: getter});
            var fixed = {};
            Object.defineProperty(fixed, 'x', {get: getter});
            var replaced = Reflect.defineProperty(fixed, 'x', {get: setter});
            var halves = Reflect.defineProperty({}, 'y', {get: undefined, set: undefined});
            defined === true && d.get === getter && d.set === setter &&
                d.enumerable === true && d.configurable === true &&
                o.x === 1 && (o.x = 5, o.value === 5) &&
                same === true && replaced === false && halves === true &&
                Reflect.defineProperty(Object.preventExtensions({}), 'z', {get: getter}) === false
            "
        )
        .execute(10_000),
        Ok(Word::TRUE)
    );
}

#[test]
fn reflect_is_shadowable() {
    assert_eq!(
        text("var Reflect = {get: 7, ownKeys: 'local'}; Reflect.get + ':' + Reflect.ownKeys"),
        "7:local".encode_utf16().collect::<Vec<_>>()
    );
}

const HAS_KEY_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('plain', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; return [Reflect.has({a: 1}, key), log.join(',')].join('|'); });
show('valueof', function () { var log = [], key = {toString: function () { log.push('toString'); return {}; }, valueOf: function () { log.push('valueOf'); return 7; }}; return [Reflect.has({7: 1}, key), log.join(',')].join('|'); });
show('symbol', function () { var k = Symbol('k'), key = {}; key[Symbol.toPrimitive] = function (hint) { return k; }; return Reflect.has({[k]: 1}, key); });
show('inherited', function () { var key = {toString: function () { return 'a'; }}; return Reflect.has(Object.create({a: 1}), key); });
show('target-first', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Reflect.has(1, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('target-null', function () { var log = [], key = {toString: function () { log.push('key'); return 'a'; }}; try { Reflect.has(null, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('proxy', function () { var log = [], p = new Proxy({a: 1}, {has: function (t, k) { log.push('has:' + String(k)); return k in t; }}); var key = {toString: function () { log.push('key'); return 'a'; }}; return [Reflect.has(p, key), log.join(',')].join('|'); });
show('proxy-symbol', function () { var log = [], k = Symbol('k'), p = new Proxy({[k]: 1}, {has: function (t, key) { log.push('has:' + String(key)); return key in t; }}); var key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('hook:' + hint); return k; }; return [Reflect.has(p, key), log.join(',')].join('|'); });
show('proxy-throws', function () { var p = new Proxy({}, {has: function () { throw new RangeError('has'); }}); var key = {toString: function () { return 'a'; }}; try { Reflect.has(p, key); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('proxy-revoked', function () { var p = Proxy.revocable({}, {}); p.revoke(); var key = {toString: function () { return 'a'; }}; try { Reflect.has(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('key-throws', function () { var key = {toString: function () { throw new SyntaxError('key'); }}; var log = [], p = new Proxy({}, {has: function () { log.push('has'); return true; }}); try { Reflect.has(p, key); return 'no'; } catch (e) { return [e.name, e.message, log.join(',')].join('|'); } });
show('key-revokes', function () { var p = Proxy.revocable({}, {has: function () { return true; }}); var key = {toString: function () { p.revoke(); return 'a'; }}; try { Reflect.has(p.proxy, key); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('object-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return {}; }; try { Reflect.has({}, key); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('no-default', function () { try { Reflect.has({}, Object.create(null)); return 'no'; } catch (e) { return [e.name, e.message].join('|'); } });
show('array-key', function () { return Reflect.has({'1,2': 1}, [1,2]); });
"#;

const HAS_KEY_EXPECTED: &str = "\
plain:true|key
valueof:true|toString,valueOf
symbol:true
inherited:true
target-first:TypeError|Reflect.has requires the first argument be an object|
target-null:TypeError|Reflect.has requires the first argument be an object|
proxy:true|key,has:a
proxy-symbol:true|hook:string,has:Symbol(k)
proxy-throws:RangeError|has
proxy-revoked:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
key-throws:SyntaxError|key|
key-revokes:TypeError|Proxy has already been revoked. No more operations are allowed to be performed on it
object-result:TypeError|Symbol.toPrimitive returned an object
no-default:TypeError|No default value
array-key:true
";

fn run_has_shell(source: &str) -> String {
    let output = Command::new("timeout")
        .arg("20s")
        .arg(env!("CARGO_BIN_EXE_jsc"))
        .arg("-e")
        .arg(source)
        .output()
        .expect("run Reflect.has shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "rust: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn reflect_has_converts_object_keys_observably() {
    assert_eq!(run_has_shell(HAS_KEY_SCRIPT), HAS_KEY_EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn reflect_has_object_keys_match_native_jsc() {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    let output = Command::new("timeout")
        .arg("20s")
        .arg(&native)
        .env("LD_LIBRARY_PATH", lib)
        .arg("-e")
        .arg(HAS_KEY_SCRIPT)
        .output()
        .expect("run native Reflect.has shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "native: {:?} {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let native_stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(native_stdout, HAS_KEY_EXPECTED);
    assert_eq!(run_has_shell(HAS_KEY_SCRIPT), native_stdout);
}

fn native_reflect() -> String {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = std::path::PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");

    let source = r#"
        var o = {x: 1, b: 2, 2: 3, 1: 4};
        Object.defineProperty(o, 'hidden', {value: 5});
        print(Reflect.get(o, 'x'), Reflect.has(o, 'x'), Reflect.has(o, 'missing'));
        print(Reflect.ownKeys(o).join(','));
        var d = Reflect.getOwnPropertyDescriptor(o, 'hidden');
        print(d.value, d.writable, d.configurable, d.enumerable, Object.keys(d).join(','));
        print(Reflect.getOwnPropertyDescriptor(o, 'missing'));
        var key = Symbol('name');
        o[key] = 23;
        print(Reflect.getOwnPropertyDescriptor(o, key).value);
        try { Reflect.getOwnPropertyDescriptor('str', {toString(){throw 9}}); }
        catch (e) { print(e.name, e.message); }
        print(Reflect.set(o, 'x', 6), o.x, Reflect.deleteProperty(o, 'b'), 'b' in o);
        print(Reflect.getPrototypeOf(o) === Object.getPrototypeOf({}));
        print(Reflect.isExtensible(o), Reflect.preventExtensions(o), Reflect.isExtensible(o));
        var a = [1, 2, 3];
        print(Reflect.defineProperty(a, 'length', {value: 1}), a.length, 1 in a);
        var frozen = Object.preventExtensions({});
        print(Reflect.defineProperty(frozen, 'x', {value: 1}), Reflect.set(frozen, 'x', 1));
        var nonconfig = {};
        Object.defineProperty(nonconfig, 'x', {value: 1, configurable: false});
        for (let d of [{get(){}}, {set(v){}}, {get:()=>1, configurable:true},
                       {set:()=>2, enumerable:true}, {get:42}, {get(){}, value:2}]) {
            try {
                print(Reflect.defineProperty(nonconfig, 'x', d));
                Object.defineProperty(nonconfig, 'x', d);
            } catch (e) { print(e.name, e.message); }
        }
        print(Reflect.deleteProperty(nonconfig, 'x'), Reflect.deleteProperty(nonconfig, 'missing'));
        var proto = {inherited: 1};
        var child = Object.create(proto);
        print(Reflect.has(child, 'inherited'), Reflect.get(child, 'inherited'));
        print(Reflect.setPrototypeOf(child, null), Reflect.getPrototypeOf(child) === null);
        try { Reflect.get(1, 'x'); } catch (e) { print(e.name + ':' + e.message); }
        try { Reflect.set(1, 'x', 2); } catch (e) { print(e.name + ':' + e.message); }
        try { Reflect.deleteProperty(1, 'x'); } catch (e) { print(e.name + ':' + e.message); }
        try { Reflect.ownKeys(null); } catch (e) { print(e.name + ':' + e.message); }
        try { Reflect.defineProperty([], 'length', {value: -1}); } catch (e) { print(e.name + ':' + e.message); }
        try { Reflect.defineProperty({}, 'x', 1); } catch (e) { print(e.name + ':' + e.message); }
        try { Reflect.setPrototypeOf({}, 1); } catch (e) { print(e.name + ':' + e.message); }
        var getter = function () { return this.value }, setter = function (v) { this.value = v };
        var accessor = {value: 2};
        print(Reflect.defineProperty(accessor, 'x', {get: getter, set: setter, enumerable: true, configurable: true}),
              accessor.x, accessor.x = 6, accessor.value);
        var ad = Reflect.getOwnPropertyDescriptor(accessor, 'x');
        print(ad.get === getter, ad.set === setter, ad.enumerable, ad.configurable);
        var halves = {};
        print(Reflect.defineProperty(halves, 'g', {get: undefined, set: undefined}),
              Reflect.getOwnPropertyDescriptor(halves, 'g').get === undefined);
        var fixed = {};
        Object.defineProperty(fixed, 'f', {get: getter});
        print(Reflect.defineProperty(fixed, 'f', {get: getter}), Reflect.defineProperty(fixed, 'f', {get: setter}));
    "#;

    let run = |shell: &std::ffi::OsStr, native: bool| {
        let mut command = Command::new("timeout");
        command.arg("20s").arg(shell);
        if native {
            command.env("LD_LIBRARY_PATH", &lib);
        }
        command
            .arg("-e")
            .arg(source)
            .output()
            .expect("run Reflect shell")
    };
    let expected = run(&native, true);
    let actual = run(env!("CARGO_BIN_EXE_jsc").as_ref(), false);
    assert!(
        expected.status.success() && expected.stderr.is_empty(),
        "native: {:?} {}",
        expected.status,
        String::from_utf8_lossy(&expected.stderr)
    );
    assert!(
        actual.status.success() && actual.stderr.is_empty(),
        "rust: {:?} {}",
        actual.status,
        String::from_utf8_lossy(&actual.stderr)
    );
    let actual = String::from_utf8(actual.stdout).unwrap();
    assert_eq!(actual, String::from_utf8(expected.stdout).unwrap());
    actual
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn reflect_matches_native_jsc() {
    assert!(native_reflect().lines().count() >= 14);
}

#[test]
fn throwing_constructors_validate_before_dispatch() {
    let source = r#"
        let log = [];
        function F() {}
        for (let f of [Symbol, BigInt]) {
            let a = { get length() { log.push('length'); return 0; } };
            try { Reflect.construct(f, a, null); } catch (e) { log.push(e.message); }
            try { Reflect.construct(f, 0); } catch (e) { log.push(e.message); }
            try { Reflect.construct(f, a); } catch (e) { log.push(e.message); }
            log.push(Object.getPrototypeOf(Reflect.construct(F, [], f)) === f.prototype);
        }
        log.join('|')
    "#;
    let expected = [
        "Reflect.construct requires the third argument be a constructor if present",
        "Reflect.construct requires the second argument be an object",
        "length",
        "function is not a constructor (evaluating 'Reflect.construct(f, a)')",
        "true",
    ]
    .join("|");
    assert_eq!(
        String::from_utf16(&text(source)).unwrap(),
        [expected.as_str(); 2].join("|")
    );
}
