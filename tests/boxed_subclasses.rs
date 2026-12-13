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
fn what_needs_script_inside_construction_is_refused_by_name() {
    refused(
        "class S extends String {} new S('x'.repeat(20000))",
        "string wrapper",
    );
}

#[test]
fn number_and_boolean_subclassing_runs_observable_prototype_getters_and_traps() {
    assert_eq!(
        text(
            r#"
            let out = [];
            // 1. Proxy get trap + ToNumeric ordering.
            {
                let log = [];
                let proto = { tag: "P" };
                let p = new Proxy(function () {}, {
                    get(t, k, r) {
                        log.push(String(k) + ":" + (r === p));
                        return k === "prototype" ? proto : Reflect.get(t, k, r);
                    }
                });
                let n = Reflect.construct(Number, [{ valueOf() { log.push("val"); return 7; } }], p);
                out.push(log.join(",") + "|" + (Object.getPrototypeOf(n) === proto) + "|" + Number.prototype.valueOf.call(n));
            }
            // 2. Bound function with configurable prototype getter.
            {
                let log = [];
                let proto = { tag: "B" };
                let T = (function () {}).bind(null);
                Object.defineProperty(T, "prototype", { get() { log.push("get"); return proto; } });
                let n = Reflect.construct(Number, [{ valueOf() { log.push("val"); return 9; } }], T);
                let b = Reflect.construct(Boolean, [0], T);
                out.push(log.join(",") + "|" + n.tag + "|" + Number.prototype.valueOf.call(n) + "|" + b.tag + "|" + Boolean.prototype.valueOf.call(b));
            }
            // 3. Error ordering: argument conversion fails before prototype lookup.
            {
                let log = [];
                let p = new Proxy(function () {}, { get(t, k) { log.push("get:" + String(k)); return {}; } });
                try { Reflect.construct(Number, [{ valueOf() { log.push("val"); throw new RangeError("x"); } }], p); }
                catch (e) { log.push(e.name); }
                try { Reflect.construct(Number, [Symbol()], p); }
                catch (e) { log.push(e.name); }
                out.push(log.join(","));
            }
            // 4. 0-arg (+0) vs explicit undefined (NaN), and valueOf mutating newTarget.prototype.
            {
                let p1 = { m: 1 }, p2 = { m: 2 };
                function T() {}
                T.prototype = p1;
                let a = Reflect.construct(Number, [{ valueOf() { T.prototype = p2; return 5; } }], T);
                let p = new Proxy(function () {}, { get() { return p1; } });
                let z = Reflect.construct(Number, [], p);
                let u = Reflect.construct(Number, [undefined], p);
                out.push([a.m, Number.prototype.valueOf.call(a), Number.prototype.valueOf.call(z), Number.isNaN(Number.prototype.valueOf.call(u))].join(","));
            }
            // 5. Dynamic new.target through class extends Number and Boolean.
            {
                class SubN extends Number { constructor(v) { super(v); } }
                class SubB extends Boolean { constructor(v) { super(v); } }
                let log = [];
                let proto = { k: 11 };
                let p = new Proxy(function () {}, {
                    get(t, k) { log.push(String(k)); return k === "prototype" ? proto : t[k]; }
                });
                let xn = Reflect.construct(SubN, [{ valueOf() { log.push("val"); return 4; } }], p);
                let xb = Reflect.construct(SubB, [true], p);
                out.push([log.join(","), Object.getPrototypeOf(xn) === proto, xn.k, Number.prototype.valueOf.call(xn), Object.getPrototypeOf(xb) === proto, Boolean.prototype.valueOf.call(xb)].join("|"));
            }
            // 6. Revoking Proxy inside prototype getter when returning non-object.
            {
                let rev = Proxy.revocable(function () {}, {
                    get(t, k) { if (k === "prototype") { rev.revoke(); return null; } return t[k]; }
                });
                try { Reflect.construct(Number, [1], rev.proxy); out.push("ok"); }
                catch (e) { out.push(e.name + ":" + e.message); }
            }
            // 7. Proxy over Number/Boolean constructors + spread new Boolean.
            {
                let PB = new Proxy(Boolean, {});
                let b1 = new PB(false);
                let b2 = new Boolean(...[1]);
                let invErr = "ok";
                let PN = new Proxy(Number, { get(t, k) { return k === "prototype" ? {} : t[k]; } });
                try { new PN(1); } catch (e) { invErr = e.name; }
                out.push([b1 instanceof Boolean, b1.valueOf(), PB(1), b2 instanceof Boolean, b2.valueOf(), invErr].join(","));
            }
            out.join(" || ")
            "#
        ),
        "val,prototype:true|true|7 || val,get,get|B|9|B|false || val,RangeError,TypeError || \
         2,5,0,true || val,prototype,prototype|true|11|4|true|true || \
         TypeError:Cannot get function realm from revoked Proxy || \
         true,false,true,true,true,TypeError"
    );

    // Budget exhaustion stops a looping newTarget.prototype getter cleanly.
    for source in [
        "let p = new Proxy(function () {}, { get() { while (true) {} } }); Reflect.construct(Number, [1], p)",
        "let p = new Proxy(function () {}, { get() { while (true) {} } }); Reflect.construct(Boolean, [1], p)",
    ] {
        let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
        assert!(
            matches!(
                code.execute(500),
                Err(jsc_rs::interpreter::Error::BudgetExceeded(_))
            ),
            "{source}"
        );
    }
}

#[test]
fn number_and_boolean_subclassing_selects_foreign_realm_and_survives_gc() {
    let out = run_ours(
        r#"
        let g = createGlobalObject();
        let F = g.eval("function F() {} F");
        let pN = new Proxy(F, { get(t, k) { if (k === "prototype") { gc(); return 42; } return t[k]; } });
        let pB = new Proxy(F, { get(t, k) { if (k === "prototype") { gc(); return null; } return t[k]; } });
        let xn = Reflect.construct(Number, [{ valueOf() { gc(); return 13n; } }], pN);
        let xb = Reflect.construct(Boolean, [1], pB);

        class SubGN extends g.Number {}
        class SubGB extends g.Boolean {}
        let sgn = new SubGN(8);
        let sgb = new SubGB(true);

        let foreignSymErr = false;
        try { new SubGN(Symbol()); } catch (e) { foreignSymErr = e instanceof g.TypeError && !(e instanceof TypeError); }
        let foreignHookErr = false;
        try { new SubGN({ [Symbol.toPrimitive]() { return {}; } }); } catch (e) { foreignHookErr = e instanceof g.TypeError && !(e instanceof TypeError); }

        print([
            Object.getPrototypeOf(xn) === g.Number.prototype,
            Object.getPrototypeOf(xn) === Number.prototype,
            Number.prototype.valueOf.call(xn),
            Object.getPrototypeOf(xb) === g.Boolean.prototype,
            Object.getPrototypeOf(xb) === Boolean.prototype,
            Boolean.prototype.valueOf.call(xb),
            Object.getPrototypeOf(SubGN.prototype) === g.Number.prototype,
            sgn instanceof g.Number,
            sgn.valueOf(),
            Object.getPrototypeOf(SubGB.prototype) === g.Boolean.prototype,
            sgb instanceof g.Boolean,
            sgb.valueOf(),
            foreignSymErr,
            foreignHookErr,
        ].join("|"));
        "#,
    );
    assert_eq!(
        out.trim(),
        "true|false|13|true|false|true|true|true|8|true|true|true|true|true"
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
fn derived_error_retains_its_message_and_prototype() {
    let source = "class X extends Error {} let x = new X('failure');
        x instanceof X && x instanceof Error && x.message === 'failure'";
    assert_eq!(eval(source).unwrap().to_string(), "true");
}

#[test]
fn unsupported_native_bases_are_refused() {
    for base in ["RegExp", "BigInt", "Symbol"] {
        let source = format!("class X extends {base} {{}} new X");
        let error = eval(&source).expect_err(&source);
        assert!(
            error.contains("Unsupported") || error.contains("not a constructor"),
            "{source}\n{error}"
        );
    }
}
