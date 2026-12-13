// SPDX-License-Identifier: BSD-3-Clause
//! Symbols through the shell: `Symbol(description)`, identity and equality,
//! the `Symbol.for` registry, coercion errors, symbol-keyed properties and
//! the `Object` and `Reflect` functions that list them.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test symbols -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` is unset or wrong, and kills a shell that
//! outlives its timeout.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "print as a function",
        r#"let log = print;
           try { log(Symbol()) } catch (e) { log(e.name, e.message) }
           Promise.resolve(Symbol()).then(log).catch(e => log("rejected", e.name));"#,
        "TypeError Cannot convert a symbol to a string\nrejected TypeError\n",
    ),
    (
        "basics",
        include_str!("symbols/basics.js"),
        include_str!("symbols/basics.txt"),
    ),
    (
        "semantics",
        include_str!("symbols/semantics.js"),
        include_str!("symbols/semantics.txt"),
    ),
    (
        "pressure",
        include_str!("symbols/pressure.js"),
        include_str!("symbols/pressure.txt"),
    ),
];

fn run_ours(script: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_jsc"))
        .args(["-e", script])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn scripts_print_what_the_native_shell_printed() {
    for (name, script, expected) in SCRIPTS {
        assert_eq!(run_ours(script), *expected, "{name}");
    }
}

fn native_jsc() -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell"),
    );
    assert!(
        path.is_file(),
        "NATIVE_JSC is not a file: {}",
        path.display()
    );
    path
}

/// Runs the native shell on `script` and kills it after a minute.
fn run_native(script: &str) -> String {
    let mut command = Command::new(native_jsc());
    command
        .args(["-e", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(release) = std::env::var_os("WEBKIT_RELEASE") {
        command.env("LD_LIBRARY_PATH", PathBuf::from(release).join("lib"));
    }
    let mut child = command.spawn().expect("native jsc starts");
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native jsc timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
#[ignore = "requires NATIVE_JSC to point to a native jsc shell"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_native(script);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_ours(script), native, "{name}");
    }
}

const FOR_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('string', function () { return Symbol.keyFor(Symbol.for('k')) + '|' + (Symbol.for('k') === Symbol.for('k')); });
show('number', function () { return Symbol.keyFor(Symbol.for(1)) + '|' + (Symbol.for(1) === Symbol.for('1')); });
show('missing', function () { return String(Symbol.keyFor(Symbol.for())); });
show('undefined', function () { return Symbol.keyFor(Symbol.for(undefined)); });
show('null', function () { return Symbol.keyFor(Symbol.for(null)); });
show('symbol', function () { return Symbol.keyFor(Symbol.for(Symbol('x'))); });
show('objects', function () { return Symbol.keyFor(Symbol.for({})) + '|' + Symbol.keyFor(Symbol.for([1, 2])); });
show('custom', function () { var log = [], key = {toString: function () { log.push('toString'); return 'custom'; }}; return Symbol.keyFor(Symbol.for(key)) + '|' + log.join(','); });
show('valueof', function () { var log = [], key = {toString: function () { log.push('toString'); return {}; }, valueOf: function () { log.push('valueOf'); return 7; }}; return Symbol.keyFor(Symbol.for(key)) + '|' + log.join(','); });
show('primitive-hook', function () { var log = [], key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('prim:' + hint); return 'hook'; }; return Symbol.keyFor(Symbol.for(key)) + '|' + log.join(','); });
show('throw-toString', function () { var key = {toString: function () { throw new RangeError('toString'); }}; Symbol.for(key); return 'no'; });
show('throw-valueOf', function () { var key = {toString: function () { return {}; }, valueOf: function () { throw new SyntaxError('valueOf'); }}; Symbol.for(key); return 'no'; });
show('throw-primitive', function () { var key = {}; key[Symbol.toPrimitive] = function () { throw new EvalError('prim'); }; Symbol.for(key); return 'no'; });
show('symbol-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return Symbol('bad'); }; Symbol.for(key); return 'no'; });
show('no-default', function () { Symbol.for(Object.create(null)); return 'no'; });
show('shadowed', function () { Symbol.for({toString: 1}); return 'no'; });
show('shadowed-valueof', function () { return Symbol.keyFor(Symbol.for({valueOf: 1})); });
show('gc', function () { var s = Symbol.for('gc-key'); var weak = s; s = null; gc(); var again = Symbol.for('gc-key'); return Symbol.keyFor(again) + '|' + (weak === again); });
"#;

const FOR_EXPECTED: &str = "\
string:k|true
number:1|true
missing:undefined
undefined:undefined
null:null
symbol:TypeError|Cannot convert a symbol to a string
objects:[object Object]|1,2
custom:custom|toString
valueof:7|toString,valueOf
primitive-hook:hook|prim:string
throw-toString:RangeError|toString
throw-valueOf:SyntaxError|valueOf
throw-primitive:EvalError|prim
symbol-result:TypeError|Cannot convert a symbol to a string
no-default:TypeError|No default value
shadowed:TypeError|No default value
shadowed-valueof:[object Object]
gc:gc-key|true
";

#[test]
fn symbol_for_converts_its_key_observably() {
    assert_eq!(run_ours(FOR_SCRIPT), FOR_EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn symbol_for_matches_native_jsc() {
    let native = run_native(FOR_SCRIPT);
    assert_eq!(native, FOR_EXPECTED);
    assert_eq!(run_ours(FOR_SCRIPT), native);
}

const CREATE_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + f()); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('none', function () { var s = Symbol(); return String(s.description) + '|' + s.toString(); });
show('undefined', function () { var s = Symbol(undefined); return String(s.description) + '|' + s.toString(); });
show('null', function () { var s = Symbol(null); return s.description + '|' + s.toString(); });
show('string', function () { var s = Symbol('x'); return s.description + '|' + s.toString(); });
show('number', function () { var s = Symbol(1); return s.description + '|' + s.toString(); });
show('symbol', function () { return String(Symbol(Symbol('x'))); });
show('wrapper', function () { return String(Symbol(Object(Symbol('x')))); });
show('object', function () { var s = Symbol({}); return s.description + '|' + s.toString(); });
show('array', function () { var s = Symbol([1, 2]); return s.description + '|' + s.toString(); });
show('custom', function () { var log = [], key = {toString: function () { log.push('toString'); return 'custom'; }}; var s = Symbol(key); return s.description + '|' + log.join(','); });
show('valueof', function () { var log = [], key = {toString: function () { log.push('toString'); return {}; }, valueOf: function () { log.push('valueOf'); return 7; }}; return [Symbol(key).description, log.join(',')].join('|'); });
show('primitive-hook', function () { var log = [], key = {}; key[Symbol.toPrimitive] = function (hint) { log.push('prim:' + hint); return 'hook'; }; return [Symbol(key).description, log.join(',')].join('|'); });
show('throw-toString', function () { Symbol({toString: function () { throw new RangeError('toString'); }}); return 'no'; });
show('throw-valueOf', function () { Symbol({toString: function () { return {}; }, valueOf: function () { throw new SyntaxError('valueOf'); }}); return 'no'; });
show('throw-primitive', function () { var key = {}; key[Symbol.toPrimitive] = function () { throw new EvalError('prim'); }; Symbol(key); return 'no'; });
show('symbol-result', function () { var key = {}; key[Symbol.toPrimitive] = function () { return Symbol('bad'); }; Symbol(key); return 'no'; });
show('no-default', function () { Symbol(Object.create(null)); return 'no'; });
show('shadowed', function () { Symbol({toString: 1}); return 'no'; });
show('shadowed-valueof', function () { return Symbol({valueOf: 1}).description; });
show('identity', function () { var s = Symbol('same'); return (s === Symbol('same')) + '|' + s.toString(); });
show('order', function () { var log = [], key = {toString: function () { log.push('toString'); return 'k'; }}; function arg() { log.push('arg'); return key; } var s = Symbol(arg()); return [s.description, log.join(',')].join('|'); });
show('extra-order', function () { var log = [], key = {toString: function () { log.push('toString'); return 'k'; }}; function arg() { log.push('arg'); return 1; } var s = Symbol(key, arg()); return [s.description, log.join(',')].join('|'); });
show('gc', function () { var s = Symbol('gc'); var weak = s; s = null; gc(); return String(weak.description) + '|' + weak.toString(); });
"#;

const CREATE_EXPECTED: &str = "\
none:undefined|Symbol()
undefined:undefined|Symbol()
null:null|Symbol(null)
string:x|Symbol(x)
number:1|Symbol(1)
symbol:TypeError|Cannot convert a symbol to a string
wrapper:TypeError|Cannot convert a symbol to a string
object:[object Object]|Symbol([object Object])
array:1,2|Symbol(1,2)
custom:custom|toString
valueof:7|toString,valueOf
primitive-hook:hook|prim:string
throw-toString:RangeError|toString
throw-valueOf:SyntaxError|valueOf
throw-primitive:EvalError|prim
symbol-result:TypeError|Cannot convert a symbol to a string
no-default:TypeError|No default value
shadowed:TypeError|No default value
shadowed-valueof:[object Object]
identity:false|Symbol(same)
order:k|arg,toString
extra-order:k|arg,toString
gc:gc|Symbol(gc)
";

#[test]
fn symbol_constructor_converts_its_description_observably() {
    assert_eq!(run_ours(CREATE_SCRIPT), CREATE_EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn symbol_constructor_matches_native_jsc() {
    let native = run_native(CREATE_SCRIPT);
    assert_eq!(native, CREATE_EXPECTED);
    assert_eq!(run_ours(CREATE_SCRIPT), native);
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    eval_with(source, 50_000_000)
}

fn eval_with(source: &str, budget: usize) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script.execute_value(budget).map_err(|e| format!("{e:?}"))
}

#[test]
fn a_conversion_error_unwinds_to_the_nearest_handler() {
    let source = r#"
        var s = Symbol('s'), log = [];
        function inner() { return s + 1 }
        function middle() { try { return inner() } catch (e) { log.push('middle'); throw e } }
        try { middle() } catch (e) { log.push(e.name + ': ' + e.message) }
        // A comparison in a branch, a loop condition and a template literal.
        try { if (s < 1) log.push('no') } catch (e) { log.push('branch ' + e.message) }
        try { for (var i = 0; i < s; i++) {} } catch (e) { log.push('loop ' + e.message) }
        try { log.push(`${s}`) } catch (e) { log.push('template ' + e.message) }
        log.join('|')
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "middle|TypeError: Cannot convert a symbol to a number|branch Cannot convert a symbol to a number|\
         loop Cannot convert a symbol to a number|template Cannot convert a symbol to a string"
    );
}

#[test]
fn a_symbol_keeps_its_identity_through_every_place_that_can_hold_it() {
    let source = r#"
        var s = Symbol('held');
        function holder() { return function () { return s } }
        var holders = [s, {v: s}, new Map([[s, s]]), new Set([s])];
        var closure = holder();
        var o = {}; o[s] = s;
        var same = holders[0] === s && holders[1].v === s && holders[2].get(s) === s
          && holders[3].has(s) && closure() === s && o[s] === s
          && Object.getOwnPropertySymbols(o)[0] === s;
        same + ':' + (Symbol('held') === s) + ':' + holders[2].has(Symbol('held'))
    "#;
    assert_eq!(eval(source).unwrap().to_string(), "true:false:false");
}

#[test]
fn symbols_are_not_values_of_other_types() {
    let source = r#"
        var s = Symbol('t');
        [typeof s, typeof {}, s == 's', s == 'Symbol(t)', s === s, s == null, !s, !!s, Object.is(s, s)].join()
    "#;
    assert_eq!(
        eval(source).unwrap().to_string(),
        "symbol,object,false,false,true,false,false,true,true"
    );
}

#[test]
fn a_description_longer_than_the_string_limit_is_refused() {
    // Native builds it; here it would have to be flattened past the host
    // limit, which is refused rather than attempted.
    let source = "var big = 'y'.repeat(1 << 28); Symbol(big)";
    let error = eval(source).unwrap_err();
    assert!(error.contains("StringLimit"), "{error}");
}

#[test]
fn spread_preserves_symbol_identity_and_computed_keys() {
    let source = "let k = Symbol('k'); let obj = {[k](){return 7}}; let copy = [...new Set([k])]; obj[copy[0]]()";
    assert_eq!(eval(source).unwrap().to_string(), "7");
}

const SOURCE_SCRIPT: &str = r#"
function show(name, f) { try { print(name + ':' + JSON.stringify(f())); } catch (e) { print(name + ':' + e.name + '|' + e.message); } }
show('symbol-name', function () { return Symbol.name + '|' + Symbol.length; });
show('for-info', function () { return Symbol.for.name + '|' + Symbol.for.length; });
show('key-for-info', function () { return Symbol.keyFor.name + '|' + Symbol.keyFor.length; });
show('symbol', function () { return String(Symbol); });
show('for', function () { return String(Symbol.for); });
show('key-for', function () { return String(Symbol.keyFor); });
show('symbol-description', function () { return Symbol(Symbol.for).description; });
show('registered-symbol', function () { return Symbol.for(Symbol).description; });
show('script-function', function () { return String(function named(a, b) {}); });
show('function-key', function () { var key = function () {}; return Symbol.for(key).description + '|' + (Symbol.for(key).description === String(key)); });
"#;

const SOURCE_EXPECTED: &str = "\
symbol-name:\"Symbol|0\"
for-info:\"for|1\"
key-for-info:\"keyFor|1\"
symbol:\"function Symbol() {\\n    [native code]\\n}\"
for:\"function for() {\\n    [native code]\\n}\"
key-for:\"function keyFor() {\\n    [native code]\\n}\"
symbol-description:\"function for() {\\n    [native code]\\n}\"
registered-symbol:\"function Symbol() {\\n    [native code]\\n}\"
script-function:\"function named(a, b) {}\"
function-key:\"function () {}|true\"
";

#[test]
fn symbol_functions_give_native_source_strings() {
    assert_eq!(run_ours(SOURCE_SCRIPT), SOURCE_EXPECTED);
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn symbol_sources_match_native_jsc() {
    let native = run_native(SOURCE_SCRIPT);
    assert_eq!(native, SOURCE_EXPECTED);
    assert_eq!(run_ours(SOURCE_SCRIPT), native);
}

#[test]
fn symbol_function_info_is_available_and_shadowed_conversion_is_rejected() {
    let source = "[typeof Symbol.keyFor.name, Symbol.keyFor.name, Symbol.for.name, \
                  Symbol.name, Symbol.length, Symbol.for.length, Symbol.keyFor.length].join('|')";
    assert_eq!(
        eval(source).unwrap().to_string(),
        "string|keyFor|for|Symbol|0|1|1"
    );
    assert!(eval("Symbol({toString: 1})").is_err());
}
