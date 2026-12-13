// SPDX-License-Identifier: BSD-3-Clause
//! Regression and live differential tests for exotic `StringObject` properties
//! (canonical indices, `length`, `defineProperty`, `delete`, integrity checks,
//! lone surrogates) and `String.prototype[Symbol.iterator]` /
//! `%StringIteratorPrototype%` under mutations, generic receivers, ropes,
//! cross-realm calls, GC, and budgets.

use jsc_rs::compiler::{RuntimeValue, Script, compile};
use jsc_rs::interpreter::Error;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script(source: &str) -> Script {
    let units: Vec<u16> = source.encode_utf16().collect();
    compile(&units).unwrap_or_else(|e| panic!("compile failed for `{source}`: {e:?}"))
}

fn value(source: &str) -> RuntimeValue {
    script(source)
        .execute_value(10_000_000)
        .unwrap_or_else(|e| panic!("execution failed for `{source}`: {e:?}"))
}

fn text(s: &str) -> RuntimeValue {
    RuntimeValue::String(s.encode_utf16().collect::<Vec<_>>().into())
}

fn caught(expr: &str) -> String {
    let source = format!("try {{ {expr}; 'OK' }} catch (e) {{ e.name + ': ' + e.message }}");
    value(&source).to_string()
}

#[test]
fn exotic_string_object_keys_define_delete_and_integrity() {
    assert_eq!(
        value(
            r#"var w = new String("ab");
               w.z = 1;
               w[5] = "f";
               w["01"] = "lead";
               w["-0"] = "neg";
               w["1.0"] = "dot";
               w["4294967295"] = "maxp1";
               var sym = Symbol("k");
               w[sym] = 7;
               var d0 = Object.getOwnPropertyDescriptor(w, "0");
               var dl = Object.getOwnPropertyDescriptor(w, "length");
               [
                   Reflect.ownKeys(w).map(k => typeof k === "symbol" ? "SYM" : k).join(","),
                   Object.keys(w).join(","),
                   Object.getOwnPropertyNames(w).join(","),
                   Object.getOwnPropertySymbols(w).length,
                   d0.value, d0.writable, d0.enumerable, d0.configurable,
                   dl.value, dl.writable, dl.enumerable, dl.configurable
               ].join("|")"#
        ),
        text(
            "0,1,5,length,z,01,-0,1.0,4294967295,SYM|0,1,5,z,01,-0,1.0,4294967295|0,1,5,length,z,01,-0,1.0,4294967295|1|a|false|true|false|2|false|false|false"
        )
    );

    // Define and delete on indices, length (including SameValue(+0, -0)), and ordinary keys.
    assert_eq!(
        value(
            r#"var w = new String("ab");
               var empty = new String("");
               w[2] = "c";
               w["-0"] = "x";
               var strictDelIdx = (function () { "use strict"; try { delete w[0]; return "ok"; } catch (e) { return e.name; } })();
               var strictDelLen = (function () { "use strict"; try { delete w.length; return "ok"; } catch (e) { return e.name; } })();
               [
                   Reflect.defineProperty(w, "0", { value: "a", writable: false, enumerable: true, configurable: false }),
                   Reflect.defineProperty(w, "0", { value: "a" }),
                   Reflect.defineProperty(w, "0", { value: "b" }),
                   Reflect.defineProperty(w, "0", { writable: true }),
                   Reflect.defineProperty(w, "0", { enumerable: false }),
                   Reflect.defineProperty(w, "0", { configurable: true }),
                   Reflect.defineProperty(w, "0", { get() { return "a"; } }),
                   Reflect.defineProperty(w, "length", { value: 2 }),
                   Reflect.defineProperty(w, "length", { value: 3 }),
                   Reflect.defineProperty(empty, "length", { value: +0 }),
                   Reflect.defineProperty(empty, "length", { value: -0 }),
                   delete w[0],
                   delete w.length,
                   strictDelIdx,
                   strictDelLen,
                   delete w[2],
                   delete w["-0"]
               ].join("|")"#
        ),
        text(
            "true|true|false|false|false|false|false|true|false|true|false|false|false|TypeError|TypeError|true|true"
        )
    );

    // Integrity operations and derived String subclass exotic properties.
    assert_eq!(
        value(
            r#"var w1 = new String("ab");
               Object.preventExtensions(w1);
               var w2 = new String("ab");
               w2.extra = 1;
               Object.seal(w2);
               w2.extra = 2;
               class Sub extends String { constructor(v) { super(v); } }
               var sub = new Sub("\uD83D\uDE00");
               var child = Object.create(new String("ab"));
               child[0] = "Z";
               [
                   Object.isExtensible(w1), Object.isSealed(w1), Object.isFrozen(w1),
                   Object.isSealed(w2), Object.isFrozen(w2), w2.extra,
                   sub.length, sub[0].charCodeAt(0), sub[1].charCodeAt(0),
                   Reflect.defineProperty(sub, "0", { value: "x" }),
                   delete sub[0], delete sub.length,
                   Object.prototype.hasOwnProperty.call(child, "0"), child[0], child[1]
               ].join("|")"#
        ),
        text("false|true|true|true|false|2|2|55357|56832|false|false|false|true|Z|b")
    );
}

#[test]
fn string_iterator_generic_receivers_ropes_and_mutations() {
    // 1. Generic receivers, nullish/Symbol errors, non-constructible, and descriptor metadata.
    assert_eq!(
        value(
            r#"var fn = String.prototype[Symbol.iterator];
               var proto = Object.getPrototypeOf(""[Symbol.iterator]());
               var iterProto = Object.getPrototypeOf(Object.getPrototypeOf([][Symbol.iterator]()));
               var dNext = Object.getOwnPropertyDescriptor(proto, "next");
               var dTag = Object.getOwnPropertyDescriptor(proto, Symbol.toStringTag);
               var log = [];
               var obj = { toString() { log.push("ts"); return "A\uD83D\uDE00\uD800"; } };
               var prim = { [Symbol.toPrimitive](h) { log.push("tp:" + h); return "xy"; } };
               var items1 = [...fn.call(obj)];
               var items2 = [...fn.call(prim)];
               var items3 = [...fn.call(12)];
               var it = "hi"[Symbol.iterator]();
               var step1 = it.next();
               var rest = [...it];
               var after = it.next();
               [
                   fn.name, fn.length,
                   Object.getPrototypeOf(proto) === iterProto,
                   dNext.writable, dNext.enumerable, dNext.configurable,
                   dTag.value, dTag.writable, dTag.enumerable, dTag.configurable,
                   items1.length, items1[0], items1[1].codePointAt(0), items1[2].charCodeAt(0),
                   items2.join(","), items3.join(","), log.join(","),
                   step1.value, step1.done, rest.join(","), after.value === undefined, after.done
               ].join("|")"#
        ),
        text(
            "[Symbol.iterator]|0|true|true|false|true|String Iterator|false|false|true|3|A|128512|55296|x,y|1,2|ts,tp:string|h|false|i|true|true"
        )
    );
    assert_eq!(
        caught("String.prototype[Symbol.iterator].call(null)"),
        "TypeError: Type error"
    );
    assert_eq!(
        caught("String.prototype[Symbol.iterator].call(undefined)"),
        "TypeError: Type error"
    );
    assert_eq!(
        caught("String.prototype[Symbol.iterator].call(Symbol('s'))"),
        "TypeError: Cannot convert a symbol to a string"
    );
    assert_eq!(
        caught("Object.getPrototypeOf(''[Symbol.iterator]()).next.call({})"),
        "TypeError: %StringIteratorPrototype%.next requires that |this| be a String Iterator instance"
    );
    assert_eq!(
        caught("new String.prototype[Symbol.iterator]()")
            .split(':')
            .next(),
        Some("TypeError")
    );

    // 2. Rope iteration across surrogate-pair leaf boundaries without flattening.
    assert_eq!(
        value(
            r#"var left = "a".repeat(200) + "\uD83D";
               var right = "\uDE00" + "b".repeat(200);
               var rope = left + right;
               var count = 0, emojiIndex = -1, emojiCp = 0;
               for (var ch of rope) {
                   if (ch.length === 2) { emojiIndex = count; emojiCp = ch.codePointAt(0); }
                   count++;
               }
               [rope.length, count, emojiIndex, emojiCp].join("|")"#
        ),
        text("402|401|200|128512")
    );

    // 3. Wrapper toString override, Symbol.iterator replacement, and %StringIteratorPrototype%.next/return mutations.
    assert_eq!(
        value(
            r#"var w = new String("ab");
               w.toString = function () { return "XY"; };
               var fromWrapper = [...w].join(",");
               var [d0, d1] = w;
               var proto = Object.getPrototypeOf(""[Symbol.iterator]());
               var origNext = proto.next;
               var origIter = String.prototype[Symbol.iterator];
               var midOut = [];
               for (var c of "abc") {
                   midOut.push(c);
                   if (c === "a") {
                       proto.next = function () { return { value: "MUT", done: false }; };
                   }
               }
               var afterMut = [];
               for (var c2 of "z") {
                   afterMut.push(c2);
                   if (afterMut.length >= 2) break;
               }
               proto.next = origNext;

               var closed = 0;
               proto.return = function () { closed++; return { value: undefined, done: true }; };
               for (var c3 of "abcd") {
                   if (c3 === "b") break;
               }
               delete proto.return;

               String.prototype[Symbol.iterator] = function () {
                   var i = 0;
                   return { next() { return i < 2 ? { value: "C" + i++, done: false } : { value: undefined, done: true }; } };
               };
               var customSpread = [..."hi"].join(",");
               var customFrom = Array.from("hi").join(",");
               var customSet = [...new Set("hi")].join(",");
               String.prototype[Symbol.iterator] = origIter;

               [fromWrapper, d0, d1, midOut.join(","), afterMut.join(","), closed, customSpread, customFrom, customSet].join("|")"#
        ),
        text("X,Y|X|Y|a,b,c|MUT,MUT|1|C0,C1|C0,C1|C0,C1")
    );

    // 4. Cross-realm String iterator, GC safety, and budget enforcement.
    assert_eq!(
        value(
            r#"var g = createGlobalObject();
               var gProto = Object.getPrototypeOf(g.String.prototype[Symbol.iterator].call(""));
               var lProto = Object.getPrototypeOf(""[Symbol.iterator]());
               var fit = g.String.prototype[Symbol.iterator].call({ toString() { return "pq"; } });
               var a = lProto.next.call(fit).value;
               gc();
               var b = fit.next().value;
               var errRealm = false;
               try { g.String.prototype[Symbol.iterator].call(null); } catch (e) { errRealm = e instanceof g.TypeError; }
               [Object.getPrototypeOf(fit) === gProto, gProto !== lProto, a, b, fit.next().done, errRealm].join("|")"#
        ),
        text("true|true|p|q|true|true")
    );
    assert!(matches!(
        script(r#"var s = "a".repeat(2000); var n = 0; for (var c of s) n++; n"#)
            .execute_value(200),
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
show("exotic-keys", () => {
    let w = new String("ab");
    w.z = 1; w[4] = "e"; w["01"] = "lead"; w["-0"] = "neg";
    return [Reflect.ownKeys(w), Object.keys(w), Object.getOwnPropertyNames(w)];
});
show("exotic-define", () => {
    let w = new String("ab"), e = new String("");
    return [
        Reflect.defineProperty(w, "0", { value: "a" }),
        Reflect.defineProperty(w, "0", { value: "x" }),
        Reflect.defineProperty(w, "0", { writable: true }),
        Reflect.defineProperty(w, "length", { value: 2 }),
        Reflect.defineProperty(w, "length", { value: 3 }),
        Reflect.defineProperty(e, "length", { value: +0 }),
        Reflect.defineProperty(e, "length", { value: -0 })
    ];
});
show("exotic-delete", () => {
    let w = new String("ab");
    w[2] = "c"; w["-0"] = "x";
    let strictIdx = (() => { "use strict"; try { delete w[0]; return "ok"; } catch (e) { return e.name; } })();
    let strictLen = (() => { "use strict"; try { delete w.length; return "ok"; } catch (e) { return e.name; } })();
    return [delete w[0], delete w.length, strictIdx, strictLen, delete w[2], delete w["-0"]];
});
show("exotic-integrity", () => {
    let w = new String("ab");
    Object.preventExtensions(w);
    let child = Object.create(new String("ab"));
    child[0] = "Z";
    return [Object.isSealed(w), Object.isFrozen(w), Object.prototype.hasOwnProperty.call(child, "0"), child[0], child[1]];
});
show("iter-generic", () => {
    let log = [];
    let o = { toString() { log.push("ts"); return "A\uD83D\uDE00\uD800"; } };
    let out = [...String.prototype[Symbol.iterator].call(o)].map(c => c.codePointAt(0));
    return [out, log];
});
show("iter-null", () => String.prototype[Symbol.iterator].call(null));
show("iter-sym", () => String.prototype[Symbol.iterator].call(Symbol("s")));
show("iter-brand", () => Object.getPrototypeOf(""[Symbol.iterator]()).next.call({}));
show("iter-wrapper-override", () => {
    let w = new String("ab");
    w.toString = () => "XY";
    let [a, b] = w;
    return [[...w], a, b];
});
show("iter-next-mutation", () => {
    let proto = Object.getPrototypeOf(""[Symbol.iterator]());
    let orig = proto.next;
    let first = [];
    for (let c of "abc") {
        first.push(c);
        if (c === "a") proto.next = () => ({ value: "M", done: false });
    }
    let second = [];
    for (let c of "z") {
        second.push(c);
        if (second.length === 2) break;
    }
    proto.next = orig;
    return [first, second];
});
show("iter-return-hook", () => {
    let proto = Object.getPrototypeOf(""[Symbol.iterator]());
    let closed = 0;
    proto.return = () => { closed++; return { value: undefined, done: true }; };
    for (let c of "abc") { if (c === "b") break; }
    delete proto.return;
    return closed;
});
show("iter-symbol-replace", () => {
    let orig = String.prototype[Symbol.iterator];
    String.prototype[Symbol.iterator] = function () {
        let i = 0;
        return { next: () => i < 2 ? { value: "R" + i++, done: false } : { value: undefined, done: true } };
    };
    let res = [[..."hi"], Array.from("hi")];
    String.prototype[Symbol.iterator] = orig;
    return res;
});
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn string_exotic_and_iteration_corpus_matches_native() {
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
    eprintln!("{expected_lines} string-exotic-and-iteration lines matched native JSC");
}
