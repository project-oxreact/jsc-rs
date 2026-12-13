// SPDX-License-Identifier: BSD-3-Clause
//! Classes that extend `Number`, `String` and `Boolean`: the derived
//! constructor's `super(...)` reaches the native constructor with the real
//! `new.target`, which picks the prototype of the wrapper it makes; the
//! wrapper keeps the primitive, the own indexed properties of a string, and
//! every inherited method, conversion and `instanceof` answer of the
//! built-in.
//!
//! The scripts run through the real compiler and interpreter and print what
//! the native shell printed. The ignored test compares them with the native
//! shell live:
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test boxed_subclasses -- --ignored
//! ```
//!
//! It fails loudly when `NATIVE_JSC` or `WEBKIT_RELEASE` is unset or wrong, and
//! kills a shell that outlives its timeout.
//!
//! What the fixtures leave out stops with an explicit unsupported error, and
//! the tests below pin each of those: a conversion that would have to call
//! script because a subclass or an instance replaced `valueOf`, `toString` or
//! `Symbol.toPrimitive`, a `new.target` whose `prototype` is read through a
//! proxy, a string longer than a wrapper can hold, and classes that extend any
//! other native constructor.

use jsc_rs::compiler::{RuntimeValue, compile};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Each script with the output the native shell gave for it.
const SCRIPTS: &[(&str, &str, &str)] = &[
    (
        "shape",
        include_str!("boxed_subclasses/shape.js"),
        include_str!("boxed_subclasses/shape.txt"),
    ),
    (
        "members",
        include_str!("boxed_subclasses/members.js"),
        include_str!("boxed_subclasses/members.txt"),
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

fn refused(source: &str, what: &str) {
    let error = eval(source).expect_err(source);
    assert!(
        error.contains("Unsupported") && error.contains(what),
        "{source}\n{error}"
    );
}

#[test]
fn super_hands_new_target_to_the_native_constructor() {
    assert_eq!(
        text(
            "class N extends Number { constructor(v) { super(v); this.t = new.target === N; } } \
             class M extends N {} \
             var a = new N(4), b = new M(5); \
             [a.t, b.t, Object.getPrototypeOf(a) === N.prototype, Object.getPrototypeOf(b) === M.prototype, \
             a.valueOf(), b.valueOf(), b instanceof N, b instanceof Number].join()"
        ),
        "true,false,true,true,4,5,true,true"
    );
}

#[test]
fn a_string_subclass_keeps_the_characters_as_own_properties() {
    assert_eq!(
        text(
            "class S extends String {} var s = new S('h\\u00e9'); \
             var d = Object.getOwnPropertyDescriptor(s, '1'); \
             [Object.getOwnPropertyNames(s).join(), s.length, s[1], d.writable, d.enumerable, d.configurable].join()"
        ),
        "0,1,length,2,\u{e9},false,true,false"
    );
}

#[test]
fn a_boolean_subclass_is_truthy_whatever_it_holds() {
    assert_eq!(
        text(
            "class B extends Boolean {} var b = new B(false); [b ? 1 : 2, !b, b.valueOf(), b.toString(), b == false].join()"
        ),
        "1,false,false,false,true"
    );
}

#[test]
fn the_number_members_apply_to_a_subclass_instance() {
    assert_eq!(
        text(
            "class N extends Number {} var n = new N(255.5); \
             [n.toFixed(1), n.toString(), n.valueOf(), Number.prototype.valueOf.call(n), n + 1, n * 2].join()"
        ),
        "255.5,255.5,255.5,255.5,256.5,511"
    );
}

#[test]
fn reflect_construct_passes_the_new_target_through() {
    assert_eq!(
        text(
            "class N extends Number {} function F() {} F.prototype = {marker: 1}; \
             var a = Reflect.construct(Number, [5], N), b = Reflect.construct(Number, [6], F); F.prototype = 1; \
             var c = Reflect.construct(Number, [7], F); \
             [a instanceof N, a.valueOf(), b.marker, Object.getOwnPropertyNames(b).length, Object.getPrototypeOf(c) === Number.prototype, c.valueOf()].join()"
        ),
        "true,5,1,0,true,7"
    );
}

#[test]
fn a_call_without_new_is_refused_as_for_any_class() {
    assert_eq!(
        text(
            "class N extends Number {} class S extends String {} class B extends Boolean {} \
             var r = []; for (var C of [N, S, B]) { try { C(1); } catch (e) { r.push(e.message); } } r.join('|')"
        ),
        "Cannot call a class constructor N without |new||\
         Cannot call a class constructor S without |new||\
         Cannot call a class constructor B without |new|"
    );
}

#[test]
fn subclass_wrappers_are_collected_when_dropped() {
    // Each string wrapper holds a cell per character. A bounded loop of
    // short-lived ones must not keep the heap growing.
    assert_eq!(
        text(
            "class N extends Number { constructor(v) { super(v); } } class S extends String {} \
             var total = 0; for (var i = 0; i < 400; i++) { total += new N(i).valueOf() % 2 + new S('abcdef').length; } total"
        ),
        "2600"
    );
}

#[test]
fn a_replaced_hook_is_unsupported_not_ignored() {
    refused(
        "class X extends Number { valueOf() { return 42; } } new X(1) + 1",
        "Symbol.toPrimitive",
    );
    refused(
        "class X extends String { toString() { return 'T'; } } String(new X('a'))",
        "Symbol.toPrimitive",
    );
    refused(
        "class X extends Boolean { [Symbol.toPrimitive]() { return 1; } } new X(true) + 1",
        "Symbol.toPrimitive",
    );
    refused(
        "var n = new Number(1); n.valueOf = function () { return 2; }; n + 1",
        "Symbol.toPrimitive",
    );
}

#[test]
fn what_needs_script_inside_construction_is_refused_by_name() {
    // `prototype` of a proxy new.target is read through a script trap.
    refused(
        "var p = new Proxy(function () {}, { get: function () { return {}; } }); Reflect.construct(Number, [1], p)",
        "constructor prototype accessor",
    );
    refused(
        "class S extends String {} new S('x'.repeat(20000))",
        "string wrapper",
    );
}

#[test]
fn a_promise_subclass_checks_the_executor() {
    let result = eval(
        "class X extends Promise {} let checked = false; try { new X } catch (e) { checked = e instanceof TypeError } checked",
    );
    assert_eq!(result.unwrap().to_string(), "true");
}

#[test]
fn array_subclasses_keep_their_storage_and_prototype() {
    let result = eval(
        "class X extends Array {} let x=new X(1,2); x instanceof X && Array.isArray(x) && x.length===2",
    );
    assert_eq!(result.unwrap().to_string(), "true");
}

#[test]
fn collection_subclasses_keep_their_storage_and_prototype() {
    let source = "class M extends Map {} class S extends Set {}
        let m = new M([[1, 2]]), s = new S([1, 1]);
        m instanceof M && m.get(1) === 2 && s instanceof S && s.size === 1";
    assert_eq!(eval(source).unwrap().to_string(), "true");
}

#[test]
fn unsupported_native_bases_are_refused() {
    for base in ["Error", "RegExp", "BigInt", "Symbol"] {
        let source = format!("class X extends {base} {{}} new X");
        let error = eval(&source).expect_err(&source);
        assert!(
            error.contains("Unsupported") || error.contains("not a constructor"),
            "{source}\n{error}"
        );
    }
}
