// SPDX-License-Identifier: BSD-3-Clause
//! `String` objects through the shell: `Object("ab")`, `new String`, the
//! `length` and indexed UTF-16 own properties with their attributes,
//! enumeration, assignment, deletion and redefinition of them, the
//! conversions that read the string out of a wrapper, and the receiver errors
//! of `valueOf` and `toString`.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_objects -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! A conversion that would have to call script, because `valueOf`, `toString`
//! or `Symbol.toPrimitive` of a wrapper was replaced, stops with an explicit
//! unsupported error, and so does a string longer than a wrapper can hold. The
//! tests below pin each of those.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "exotic",
        include_str!("string_objects/exotic.js"),
        include_str!("string_objects/exotic.txt"),
    ),
    (
        "conversions",
        include_str!("string_objects/conversions.js"),
        include_str!("string_objects/conversions.txt"),
    ),
    (
        "arguments",
        include_str!("string_objects/arguments.js"),
        include_str!("string_objects/arguments.txt"),
    ),
    (
        "inherited",
        include_str!("string_objects/inherited.js"),
        include_str!("string_objects/inherited.txt"),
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
fn a_string_object_has_a_length_and_read_only_characters() {
    let source = "var w = new String('a\\u00e9'); var d = Object.getOwnPropertyDescriptor(w, '1'); \
        var l = Object.getOwnPropertyDescriptor(w, 'length'); \
        [w.length, w[1], d.writable, d.enumerable, d.configurable, l.value, l.writable, l.enumerable, l.configurable].join()";
    assert_eq!(
        text(source),
        "2,\u{e9},false,true,false,2,false,false,false"
    );
}

#[test]
fn characters_are_code_units_not_code_points() {
    assert_eq!(
        text(
            "var w = new String('a\\ud83d\\ude00'); [w.length, w[1].charCodeAt(0), w[2].charCodeAt(0), Object.keys(w).join('')].join()"
        ),
        "3,55357,56832,012"
    );
}

#[test]
fn the_held_string_is_not_a_property() {
    assert_eq!(
        text(
            "var w = new String('ab'); w.x = 1; [Reflect.ownKeys(w).join(), Object.getOwnPropertySymbols(w).length].join('|')"
        ),
        "0,1,length,x|0"
    );
}

#[test]
fn a_string_object_is_a_new_object_each_time() {
    assert_eq!(text("Object('a') === Object('a')"), "false");
    assert_eq!(text("var w = new String('a'); Object(w) === w"), "true");
    assert_eq!(
        text("typeof new String('a') + typeof String('a') + typeof Object('a')"),
        "objectstringobject"
    );
    assert_eq!(
        text("new String('a') == 'a' && new String('a') !== 'a'"),
        "true"
    );
}

#[test]
fn string_prototype_is_a_string_object_of_the_empty_string() {
    assert_eq!(
        text(
            "[String.prototype.length, String.prototype.valueOf() === '', String.prototype.toString() === '', typeof String.prototype, String.prototype.constructor === String, Object.getPrototypeOf(new String('a')) === String.prototype].join()"
        ),
        "0,true,true,object,true,true"
    );
}

#[test]
fn members_reject_what_is_not_a_string() {
    for source in [
        "String.prototype.valueOf.call(1)",
        "String.prototype.toString.call({})",
        "String.prototype.valueOf.call(new Number(1))",
        "String.prototype.toString.call(undefined)",
    ] {
        let guarded =
            format!("try {{ {source}; 'no error' }} catch (e) {{ e.name + ': ' + e.message }}");
        assert_eq!(text(&guarded), "TypeError: Type error", "{source}");
    }
}

#[test]
fn a_string_object_cannot_be_made_of_a_symbol() {
    assert_eq!(
        text("try { new String(Symbol('a')) } catch (e) { e.name }"),
        "TypeError"
    );
    assert_eq!(text("String(Symbol('a'))"), "Symbol(a)");
}

#[test]
fn a_sloppy_function_boxes_a_string_this_and_a_strict_one_does_not() {
    let source = "String.prototype.kind = function () { return typeof this; }; \
        String.prototype.strictKind = function () { 'use strict'; return typeof this; }; \
        var s = 'a'; [s.kind(), s.strictKind()].join()";
    assert_eq!(text(source), "object,string");
}

#[test]
fn strict_code_cannot_store_on_a_string() {
    let strict = "'use strict'; var s = 'ab', r; try { s[0] = 'z'; r = 'stored' } catch (e) { r = e.message } r";
    assert_eq!(text(strict), "Attempted to assign to readonly property.");
    assert_eq!(
        text("var s = 'ab'; s[0] = 'z'; s.x = 1; s + s.x"),
        "abundefined"
    );
}

#[test]
fn the_wrapper_of_a_long_string_is_refused_by_name() {
    assert_eq!(
        text("var w = new String('y'.repeat(16384)); w.length + w[16383]"),
        "16384y"
    );
    for source in [
        "new String('y'.repeat(16385))",
        "Object('y'.repeat(20000))",
        "var f = function () { return this; }; f.call('y'.repeat(16385))",
    ] {
        let error = eval(source).unwrap_err();
        assert!(
            error.contains("Unsupported") && error.contains("string wrapper"),
            "{source}\n{error}"
        );
    }
}

#[test]
fn a_replaced_primitive_hook_is_unsupported_not_ignored() {
    for source in [
        "var o = new String('a'); o.toString = function () { return 'T'; }; `${o}`",
        "var old = String.prototype.valueOf; String.prototype.valueOf = function () { return 'V'; }; new String('a') + ''",
        "var o = new String('a'); o[Symbol.toPrimitive] = function () { return 'P'; }; o + ''",
        "var o = new String(' a '); o.toString = function () { return 'T'; }; o.trim()",
    ] {
        let error = eval(source).unwrap_err();
        assert!(
            error.contains("Unsupported") && error.contains("Symbol.toPrimitive"),
            "{source}\n{error}"
        );
    }
}

#[test]
fn an_index_stored_through_a_string_object_creates_an_own_property() {
    // JavaScriptCore keeps the characters of a string object virtual, so the
    // prototype walk of an indexed store does not see them.
    let source = "var o = Object.create(new String('ab')); o[0] = 'z'; \
        var d = Object.getOwnPropertyDescriptor(o, '0'); \
        [o[0], d.writable, d.enumerable, d.configurable, Object.keys(o).join()].join()";
    assert_eq!(text(source), "z,true,true,true,0");
    // `length` is a real read-only property, so it rejects.
    assert_eq!(
        text(
            "var o = Object.create(new String('ab')); o.length = 9; o.length + typeof Object.getOwnPropertyDescriptor(o, 'length')"
        ),
        "2undefined"
    );
}

#[test]
fn an_inherited_string_character_does_not_hide_a_declared_setter() {
    // The setter would run script from inside the store, which is not
    // supported, and the store is not made to look as if it had no setter.
    let error = eval(
        "var p = {}; Object.defineProperty(p, '0', {set: function () {}, configurable: true}); \
         var s = new String('ab'); Object.setPrototypeOf(s, p); Object.create(s)[0] = 'z'",
    )
    .unwrap_err();
    assert!(
        error.contains("Unsupported") && error.contains("string index store"),
        "{error}"
    );
}

#[test]
fn an_index_past_the_string_can_hold_an_accessor() {
    assert_eq!(
        text(
            "let s=new String('ab'); Object.defineProperty(s, '5', {
                 get: function () { return this.length + 1 }, configurable: true
             }); s[5]"
        ),
        "3"
    );
}

#[test]
fn typed_array_elements_convert_wrapper_strings() {
    // ToNumber of a String wrapper reads its valueOf result, like native.
    assert_eq!(
        text("new Uint8Array([new String('1'), new String('2.9'), new String('x')]).join(',')"),
        "1,2,0"
    );
    assert_eq!(text("new Uint8Array([new String('1')])[0]"), "1");
}
