// SPDX-License-Identifier: BSD-3-Clause
//! Well-known symbols through the shell: `Symbol.iterator`,
//! `Symbol.toStringTag` and the rest as stable symbols, their properties on the
//! built-in prototypes and on `Symbol` itself, symbol-keyed lookups, and what
//! happens when a script replaces or shadows them.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test well_known_symbols -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! A protocol that would need a script call, such as a replaced
//! `Symbol.iterator` function or `Symbol.match`, stops with an explicit
//! unsupported error that names it. `Symbol.hasInstance` runs its hook
//! through the instance frame and is no longer refused.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "tag comparison",
        r#"let key=Symbol.toStringTag, a={[key]:'T'}, b=Object.create(a);
           print(a=='[object T]', '[object T]'==b, a===b, b!='[object T]');
           b[key]='\ud800';print(b=='[object \ud800]',b=='[object \ufffd]');
           print(a+'!',a===a,b===a);"#,
        "true true false false\ntrue false\n[object T]! true false\n",
    ),
    (
        "identity",
        include_str!("well_known_symbols/identity.js"),
        include_str!("well_known_symbols/identity.txt"),
    ),
    (
        "prototypes",
        include_str!("well_known_symbols/prototypes.js"),
        include_str!("well_known_symbols/prototypes.txt"),
    ),
    (
        "protocols",
        include_str!("well_known_symbols/protocols.js"),
        include_str!("well_known_symbols/protocols.txt"),
    ),
    (
        "constructor",
        include_str!("well_known_symbols/constructor.js"),
        include_str!("well_known_symbols/constructor.txt"),
    ),
    (
        "pressure",
        include_str!("well_known_symbols/pressure.js"),
        include_str!("well_known_symbols/pressure.txt"),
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
    let release = PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    assert!(
        release.is_dir(),
        "WEBKIT_RELEASE has no lib directory: {}",
        release.display()
    );
    let mut child = Command::new(native_jsc())
        .args(["-e", script])
        .env("LD_LIBRARY_PATH", release)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("native jsc starts");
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
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn scripts_match_native_jsc() {
    for (name, script, expected) in SCRIPTS {
        let native = run_native(script);
        assert_eq!(native, *expected, "{name}: stored output is stale");
        assert_eq!(run_ours(script), native, "{name}");
    }
}

/// The completion value, or why the source did not compile or run.
fn eval(source: &str) -> Result<RuntimeValue, String> {
    let script =
        compile(&source.encode_utf16().collect::<Vec<_>>()).map_err(|e| format!("{e:?}"))?;
    script
        .execute_value(50_000_000)
        .map_err(|e| format!("{e:?}"))
}

fn text(source: &str) -> String {
    eval(source)
        .unwrap_or_else(|e| panic!("{source}\n{e}"))
        .to_string()
}

#[test]
fn every_well_known_symbol_is_one_stable_symbol() {
    let source = r#"
        var names = ['asyncIterator', 'hasInstance', 'isConcatSpreadable', 'iterator', 'match',
          'matchAll', 'replace', 'search', 'species', 'split', 'toPrimitive', 'toStringTag',
          'unscopables', 'dispose', 'asyncDispose'];
        var seen = new Set(), bad = [];
        for (var i = 0; i < names.length; i++) {
          var s = Symbol[names[i]];
          seen.add(s);
          if (typeof s !== 'symbol' || s !== Symbol[names[i]] || s.description !== 'Symbol.' + names[i]
              || s.toString() !== 'Symbol(Symbol.' + names[i] + ')' || Symbol.keyFor(s) !== undefined
              || s === Symbol.for('Symbol.' + names[i]) || s === Symbol('Symbol.' + names[i])) bad.push(names[i]);
        }
        seen.size + ':' + bad.join()
    "#;
    assert_eq!(text(source), "15:");
}

#[test]
fn the_compiled_name_and_the_computed_name_are_the_same_symbol() {
    let source = "var k = 'iter' + 'ator'; Symbol[k] === Symbol.iterator && Symbol['toStringTag'] === Symbol.toStringTag";
    assert_eq!(text(source), "true");
}

#[test]
fn built_in_prototypes_have_the_symbol_keyed_properties_with_native_descriptors() {
    let source = r#"
        function d(o, k) {
          var x = Object.getOwnPropertyDescriptor(o, k);
          return [typeof x.value, x.writable, x.enumerable, x.configurable].join('/');
        }
        var mi = Object.getPrototypeOf(new Map().keys());
        [Map.prototype[Symbol.iterator] === Map.prototype.entries,
         Set.prototype[Symbol.iterator] === Set.prototype.values,
         Array.prototype[Symbol.iterator] === Array.prototype.values,
         d(Map.prototype, Symbol.iterator), d(Set.prototype, Symbol.toStringTag),
         d(mi, Symbol.toStringTag), mi[Symbol.toStringTag],
         Object.getPrototypeOf([].keys())[Symbol.toStringTag],
         d(Array.prototype, Symbol.unscopables)].join('|')
    "#;
    assert_eq!(
        text(source),
        "true|true|true|function/true/false/true|string/false/false/true|string/false/false/true|Map Iterator|Array Iterator|object/false/false/true"
    );
}

#[test]
fn a_tag_decides_the_string_form_and_a_shadowing_property_wins() {
    assert_eq!(text("String({[Symbol.toStringTag]: 'T'})"), "[object T]");
    assert_eq!(text("String({[Symbol.toStringTag]: 5})"), "[object Object]");
    assert_eq!(text("String(new Map())"), "[object Map]");
    let defined = "var m = new Map(); Object.defineProperty(m, Symbol.toStringTag, {value: 'Own'}); String(m)";
    assert_eq!(text(defined), "[object Own]");
    // The inherited tag is not writable, so an assignment leaves it alone.
    let assigned = "var m = new Map(); m[Symbol.toStringTag] = 'X'; String(m)";
    assert_eq!(text(assigned), "[object Map]");
    // Without a prototype there is no toString to reach, so the conversion fails.
    let removed = "var m = new Map(); Object.setPrototypeOf(m, null); var r; try { String(m); } catch (e) { r = e.name + ': ' + e.message; } r";
    assert_eq!(text(removed), "TypeError: No default value");
}

#[test]
fn a_replaced_iterator_that_is_not_a_function_is_not_iterable() {
    for source in [
        "var m = new Map([[1, 2]]); m[Symbol.iterator] = 5; [...m]",
        "var s = new Set([1]); Object.defineProperty(s, Symbol.iterator, {value: undefined}); for (var x of s) ;",
        "var a = [1]; Object.defineProperty(a, Symbol.iterator, {value: 1}); [...a]",
        "var s = new Set([1]); Object.defineProperty(s, Symbol.iterator, {value: 0}); Array.from(s)",
        "var s = new Set([1]); Object.defineProperty(s, Symbol.iterator, {value: 0}); new Set(s)",
    ] {
        let guarded =
            format!("var r; try {{ {source}; r = 'no error'; }} catch (e) {{ r = e.name; }} r");
        assert_eq!(text(&guarded), "TypeError", "{source}");
    }
}

#[test]
fn a_replaced_iterator_function_is_called() {
    for (source, expected) in [
        (
            "var m = new Map([[1, 2]]); m[Symbol.iterator] = function () { return [][Symbol.iterator](); }; [...m].length",
            "0",
        ),
        (
            "var m = new Map([[1, 2]]); m[Symbol.iterator] = Map.prototype.values; [...m].join()",
            "2",
        ),
        (
            "var a = [1]; a[Symbol.iterator] = function () { return [][Symbol.iterator](); }; for (var x of a) throw x; 'ok'",
            "ok",
        ),
        (
            "Array.prototype[Symbol.iterator] = function () { return [].values(); }; [...[1, 2]].length",
            "0",
        ),
        (
            "var r;for (var x of {[Symbol.iterator]: function () { return [1].values(); }}) r=x; r",
            "1",
        ),
        (
            "var t = new Uint8Array(2); t[Symbol.iterator] = function () {}; var r; try{[...t]}catch(e){r=e.name}r",
            "TypeError",
        ),
    ] {
        assert_eq!(eval(source).unwrap().to_string(), expected, "{source}");
    }
}

#[test]
fn constructor_overrides_are_explicit() {
    for source in [
        "var s = new Set([1]); s[Symbol.iterator] = function () {}; new Set(s)",
        "var a = [1]; a[Symbol.iterator] = function () {}; Array.from(a)",
        "var s = new Set([1]); s[Symbol.iterator] = function () {}; Array.from(s)",
    ] {
        assert_eq!(
            text(&format!("var r;try{{{source}}}catch(e){{r=e.name}}r")),
            "TypeError",
            "{source}"
        );
    }
}

#[test]
fn extracted_string_iterator_requires_a_receiver() {
    assert_eq!(
        text("var r;var f='ab'[Symbol.iterator];try{f()}catch(e){r=e.name}r"),
        "TypeError"
    );
}

#[test]
fn protocols_run_script_hooks_in_order() {
    assert_eq!(
        text(
            "function C() {} Object.defineProperty(C,Symbol.hasInstance,{value:()=>true}); 1 instanceof C"
        ),
        "true"
    );
    assert_eq!(text("'abc'.startsWith({[Symbol.match]:false})"), "false");
    assert_eq!(
        text(
            "let log='';let obj={get [Symbol.match](){log+='m';return false},
              toString(){log+='s';return 'a'}}; 'abc'.startsWith(obj)+':'+log"
        ),
        "true:ms"
    );
    assert_eq!(
        text("let r;try{'abc'.startsWith({[Symbol.match]:true})}catch(e){r=e.name}r"),
        "TypeError"
    );
}

#[test]
fn untouched_objects_keep_their_ordinary_conversions() {
    // None of these has a protocol method, so none of them is refused.
    assert_eq!(text("+{}"), "NaN");
    assert_eq!(text("[1].concat([2], [3]).length"), "3");
    assert_eq!(
        text("'abc'.replace(/b/, 'x') + 'a-b'.split('-').length"),
        "axc2"
    );
    assert_eq!(text("function F() {} new F() instanceof F"), "true");
}

#[test]
fn a_shadowed_symbol_is_the_users_binding() {
    let source = r#"
        var seen = [];
        (function (Symbol) { seen.push(Symbol.iterator); })({iterator: 'param'});
        (function () { var Symbol = {iterator: 'var', toStringTag: 'tag'}; seen.push(Symbol.iterator, Symbol['toStringTag']); })();
        { let Symbol = {iterator: 'let'}; seen.push(Symbol.iterator); }
        seen.push(typeof Symbol.iterator);
        seen.join()
    "#;
    assert_eq!(text(source), "param,var,tag,let,symbol");
}

#[test]
fn regexp_species_is_a_configurable_identity_getter() {
    let source = r#"
        var d=Object.getOwnPropertyDescriptor(RegExp,Symbol.species), other={};
        var result=[RegExp[Symbol.species]===RegExp, d.get.call(other)===other,
                    d.get.name, d.get.length, typeof d.set, d.enumerable, d.configurable];
        RegExp[Symbol.species]=1;
        result.push(RegExp[Symbol.species]===RegExp);
        Object.defineProperty(RegExp,Symbol.species,{value:42});
        result.push(RegExp[Symbol.species]);
        result.join('|')
    "#;
    assert_eq!(
        text(source),
        "true|true|get [Symbol.species]|0|undefined|false|true|true|42"
    );
}
