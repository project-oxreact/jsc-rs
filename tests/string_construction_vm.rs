// SPDX-License-Identifier: BSD-3-Clause
//! `String` construction: `new String`, derived `class S extends String` /
//! `super(...)`, `Reflect.construct`, observable `newTarget.prototype`
//! getters, `Proxy` `newTarget` trap ordering, constructor replacement,
//! foreign realms, GC, budgets, explicit refusal boundaries, and a small
//! bounded comparison against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_construction_vm -- --ignored
//! ```

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

fn value(source: &str) -> RuntimeValue {
    script(source).execute_value(2_000_000).unwrap()
}

fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

fn caught(source: &str) -> String {
    value(&format!(
        "try {{ {source}; \"ok\" }} catch (e) {{ e.name + ': ' + e.message }}"
    ))
    .as_utf16()
    .map(String::from_utf16_lossy)
    .unwrap()
}

#[test]
fn observable_prototype_getters_proxy_new_target_and_super_order() {
    // 1. ToString(arg) runs before Get(newTarget, "prototype").
    assert_eq!(
        value(
            r#"var log = [];
               var custom = Object.create(String.prototype);
               custom.tag = "ok";
               var NT = String.bind();
               Object.defineProperty(NT, "prototype", {
                   get() { gc(); log.push("proto"); return custom; }
               });
               var s = Reflect.construct(
                   String,
                   [{ toString() { gc(); log.push("arg"); return "hi"; } }],
                   NT
               );
               [Object.getPrototypeOf(s) === custom, s.tag, s.valueOf(), s.length, s[0], s[1], log.join(",")].join("|")"#
        ),
        text("true|ok|hi|2|h|i|arg,proto")
    );
    // 2. Symbol argument or throwing arg hook aborts before reading newTarget.prototype.
    assert_eq!(
        value(
            r#"var log = [];
               var NT = String.bind();
               Object.defineProperty(NT, "prototype", {
                   get() { log.push("proto"); return String.prototype; }
               });
               var e1 = "", e2 = "";
               try { Reflect.construct(String, [Symbol("x")], NT); } catch (e) { e1 = e.name; }
               try {
                   Reflect.construct(String, [{ toString() { log.push("hook"); throw new RangeError("a"); } }], NT);
               } catch (e) { e2 = e.name + ":" + e.message; }
               [e1, e2, log.join(",")].join("|")"#
        ),
        text("TypeError|RangeError:a|hook")
    );
    // 3. Throwing prototype getter runs after arg conversion and includes String@[native code].
    assert_eq!(
        value(
            r#"var log = [];
               var NT = String.bind();
               Object.defineProperty(NT, "prototype", {
                   get() { log.push("proto"); throw new RangeError("bad-proto"); }
               });
               var name = "", msg = "", hasFrame = false;
               try {
                   Reflect.construct(String, [{ toString() { log.push("arg"); return "ok"; } }], NT);
               } catch (e) {
                   name = e.name;
                   msg = e.message;
                   hasFrame = e.stack.indexOf("String@[native code]") >= 0;
               }
               [name, msg, hasFrame, log.join(",")].join("|")"#
        ),
        text("RangeError|bad-proto|true|arg,proto")
    );
    // 4. Proxy newTarget trap ordering, custom prototype, non-object fallback, and revoked proxy.
    assert_eq!(
        value(
            r#"var log = [];
               var custom = Object.create(String.prototype);
               var P = new Proxy(function () {}, {
                   get(t, k, r) {
                       gc();
                       log.push("get:" + String(k));
                       return k === "prototype" ? custom : Reflect.get(t, k, r);
                   }
               });
               var s = Reflect.construct(String, [{ toString() { log.push("arg"); return "xy"; } }], P);
               // Non-object prototype returned by Proxy falls back to target realm's String.prototype.
               var P2 = new Proxy(function () {}, {
                   get(t, k, r) { return k === "prototype" ? null : Reflect.get(t, k, r); }
               });
               var s2 = Reflect.construct(String, ["z"], P2);
               // Revoked Proxy throws TypeError.
               var rev = Proxy.revocable(function () {}, {});
               rev.revoke();
               var revErr = "";
               try { Reflect.construct(String, ["z"], rev.proxy); } catch (e) { revErr = e.name; }
               // Proxy revoking itself inside get trap while returning non-object throws on GetFunctionRealm.
               var rev2 = Proxy.revocable(function () {}, {
                   get(t, k, r) {
                       if (k === "prototype") { rev2.revoke(); return 123; }
                       return Reflect.get(t, k, r);
                   }
               });
               var rev2Err = "";
               try { Reflect.construct(String, ["z"], rev2.proxy); } catch (e) { rev2Err = e.name; }
               [
                   Object.getPrototypeOf(s) === custom, s.length, s[0], s[1],
                   log.join(","),
                   Object.getPrototypeOf(s2) === String.prototype, s2.valueOf(),
                   revErr, rev2Err
               ].join("|")"#
        ),
        text("true|2|x|y|arg,get:prototype|true|z|TypeError|TypeError")
    );
    // 5. Derived class super() / super(arg) forwarding Reflect.construct newTarget.
    assert_eq!(
        value(
            r#"var log = [];
               class Sub extends String {
                   constructor(x) {
                       log.push("sub");
                       if (arguments.length === 0) super();
                       else super(x);
                       this.extra = 9;
                   }
               }
               var a = new Sub();
               var b = new Sub({ toString() { log.push("arg"); return "ab"; } });
               var custom = Object.create(Sub.prototype);
               var P = new Proxy(function () {}, {
                   get(t, k, r) {
                       if (k === "prototype") { log.push("p"); return custom; }
                       return Reflect.get(t, k, r);
                   }
               });
               var c = Reflect.construct(Sub, [{ toString() { log.push("c"); return "cd"; } }], P);
               [
                   a.valueOf(), a.length, a.extra,
                   b.valueOf(), b.length, b[0], b instanceof Sub, b instanceof String,
                   Object.getPrototypeOf(c) === custom, c.valueOf(), c.extra,
                   log.join(",")
               ].join("|")"#
        ),
        text("|0|9|ab|2|a|true|true|true|cd|9|sub,sub,arg,sub,c,p")
    );
}

#[test]
fn constructor_replacement_foreign_realms_symbols_refusals_and_budgets() {
    // 1. String constructor replacement before/after class declaration and saved alias.
    assert_eq!(
        value(
            r#"var orig = String;
               class Stable extends String { constructor(x) { super(x); } }
               String = function Fake(x) {
                   if (new.target) { this.fake = "new:" + x; return; }
                   return "call:" + x;
               };
               var callFake = String("a");
               var newFake = new String("b");
               var fromStable = new Stable("c");
               var fromOrig = new orig("d");
               String = orig;
               [callFake, newFake.fake, fromStable.valueOf(), fromStable instanceof orig, fromOrig.valueOf()].join("|")"#
        ),
        text("call:a|new:b|c|true|d")
    );
    // 2. Foreign realms: non-object prototype fallback uses newTarget's realm, errors come from callee realm.
    assert_eq!(
        value(
            r#"var g = createGlobalObject();
               var F = g.Function();
               F.prototype = 42;
               var s1 = Reflect.construct(String, ["ok"], F);
               var P = new Proxy(g.Function(), {
                   get(t, k, r) { return k === "prototype" ? undefined : Reflect.get(t, k, r); }
               });
               var s2 = Reflect.construct(String, ["px"], P);
               var L = function () {};
               L.prototype = null;
               var s3 = Reflect.construct(g.String, ["loc"], L);
               var foreignErr = false, localErr = true;
               try { Reflect.construct(g.String, [Symbol("s")], L); } catch (e) {
                   foreignErr = e instanceof g.TypeError;
                   localErr = e instanceof TypeError;
               }
               class ForeignSub extends g.String { constructor(x) { super(x); } }
               var s4 = new ForeignSub("fs");
               [
                   Object.getPrototypeOf(s1) === g.String.prototype,
                   Object.getPrototypeOf(s2) === g.String.prototype,
                   Object.getPrototypeOf(s3) === String.prototype,
                   foreignErr, localErr,
                   s4 instanceof ForeignSub, s4 instanceof g.String, s4 instanceof String,
                   g.String(Symbol("desc"))
               ].join("|")"#
        ),
        text("true|true|true|true|false|true|true|false|Symbol(desc)")
    );
    // 3. String(Symbol()) vs new String(Symbol()) vs String({ toString() { return Symbol(); } }).
    assert_eq!(value(r#"String(Symbol("tag"))"#), text("Symbol(tag)"));
    assert_eq!(
        caught(r#"new String(Symbol("tag"))"#),
        "TypeError: Cannot convert a symbol to a string"
    );
    assert_eq!(
        caught(r#"String({ toString() { return Symbol("tag"); } })"#),
        "TypeError: Cannot convert a symbol to a string"
    );
    // 4. Explicit refusal boundary: oversized string wrapper.
    assert!(matches!(
        script(r#"class S extends String {} new S("a".repeat(20000))"#).execute_value(200_000),
        Err(Error::Unsupported {
            opcode: "string wrapper",
            ..
        })
    ));
    // A Proxy prototype is kept, as in the native shell.
    assert_eq!(
        value(
            r#"var NT = String.bind(), p = new Proxy({}, {});
               Object.defineProperty(NT, "prototype", { get() { return p; } });
               var s = Reflect.construct(String, ["a"], NT);
               String(Object.getPrototypeOf(s) === p) + String.prototype.valueOf.call(s) + s.length"#
        ),
        text("truea1")
    );
    // 5. Budget enforcement inside observable prototype getter.
    assert!(matches!(
        script(
            r#"var NT = String.bind();
               Object.defineProperty(NT, "prototype", {
                   get() { for (var i = 0; i < 1000; i++) {} return String.prototype; }
               });
               Reflect.construct(String, ["a"], NT)"#
        )
        .execute_value(50),
        Err(Error::BudgetExceeded(_))
    ));
}

// ---------------------------------------------------------------------------------------
// Small bounded live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

const TIMEOUT: &str = "40s";

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT);
    if native_lib.is_none()
        && let Some(wrapper) = std::env::var_os("RUST_SHELL")
    {
        command.arg(wrapper);
    }
    command.arg(shell);
    if let Some(lib) = native_lib {
        command.env("LD_LIBRARY_PATH", lib);
    }
    command
        .args(["-e", script])
        .output()
        .expect("run JavaScript shell")
}

fn assert_success(label: &str, output: &Output) {
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{label}: {:?}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn native_shell() -> (OsString, PathBuf) {
    let native = std::env::var_os("NATIVE_JSC").expect("NATIVE_JSC must name the pinned jsc shell");
    let release = std::env::var_os("WEBKIT_RELEASE")
        .expect("WEBKIT_RELEASE must name the pinned WebKit release directory");
    let lib = PathBuf::from(release).join("lib");
    assert!(lib.is_dir(), "WEBKIT_RELEASE has no lib directory");
    (native, lib)
}

const CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
show("call-empty", () => [String(), String(undefined), String(null), String(Symbol("s"))]);
show("new-empty", () => {
    let a = new String(), b = new String(undefined);
    return [a.valueOf(), a.length, b.valueOf(), b.length];
});
show("new-sym", () => new String(Symbol("s")));
show("call-hook-sym", () => String({ toString() { return Symbol("s"); } }));
show("proto-getter-order", () => {
    let log = [];
    let custom = Object.create(String.prototype);
    let NT = String.bind();
    Object.defineProperty(NT, "prototype", { get() { log.push("proto"); return custom; } });
    let s = Reflect.construct(String, [{ toString() { log.push("arg"); return "hi"; } }], NT);
    return [Object.getPrototypeOf(s) === custom, s.valueOf(), s.length, log];
});
show("proto-getter-skip-on-sym", () => {
    let log = [];
    let NT = String.bind();
    Object.defineProperty(NT, "prototype", { get() { log.push("proto"); return String.prototype; } });
    try { Reflect.construct(String, [Symbol()], NT); } catch (e) { return [e.name, log]; }
});
show("proto-getter-throw", () => {
    let log = [];
    let NT = String.bind();
    Object.defineProperty(NT, "prototype", { get() { log.push("proto"); throw new RangeError("p"); } });
    try { Reflect.construct(String, [{ toString() { log.push("arg"); return "hi"; } }], NT); }
    catch (e) { return [e.name, e.message, log]; }
});
show("proxy-newtarget", () => {
    let log = [];
    let custom = Object.create(String.prototype);
    let P = new Proxy(function () {}, {
        get(t, k, r) { log.push("get:" + String(k)); return k === "prototype" ? custom : Reflect.get(t, k, r); }
    });
    let s = Reflect.construct(String, [{ toString() { log.push("arg"); return "xy"; } }], P);
    return [Object.getPrototypeOf(s) === custom, s.length, s[0], s[1], log];
});
show("proxy-non-obj-foreign", () => {
    let g = createGlobalObject();
    let P = new Proxy(g.Function(), {
        get(t, k, r) { return k === "prototype" ? 7 : Reflect.get(t, k, r); }
    });
    let s = Reflect.construct(String, ["ok"], P);
    return [Object.getPrototypeOf(s) === g.String.prototype, s instanceof g.String, s instanceof String];
});
show("derived-super", () => {
    class S extends String { constructor(x) { if (arguments.length === 0) super(); else super(x); this.k = 1; } }
    let a = new S(), b = new S("ab");
    return [a.valueOf(), a.length, a.k, b.valueOf(), b.length, b[0], b instanceof S, b instanceof String];
});
show("foreign-errors", () => {
    let g = createGlobalObject();
    let L = function () {};
    L.prototype = null;
    try { Reflect.construct(g.String, [Symbol()], L); }
    catch (e) { return [e.name, e instanceof g.TypeError, e instanceof TypeError]; }
});
show("ctor-replace", () => {
    let orig = String;
    class Keep extends String { constructor(x) { super(x); } }
    String = function (x) { return "rep:" + x; };
    let r = [String("a"), new Keep("b").valueOf()];
    String = orig;
    return r;
});
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn string_construction_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    let expected_lines = 12;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} string-construction lines matched native JSC");
}
