// SPDX-License-Identifier: BSD-3-Clause
//! `String.prototype.concat` reached through an explicit `.call`/`.apply`
//! on the prototype object, sharing the borrowed string lowering: observable
//! ToString of the receiver, then of each argument in order, concat's own
//! nullish message, and shadowing via the existing HasMethod check. The
//! ignored test runs a bounded corpus against the pinned native shell.
//!
//! ```text
//! NATIVE_JSC=<path to bounded/jsc> WEBKIT_RELEASE=<path to/release> \
//!   cargo test --test string_concat_borrowed_call -- --ignored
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
    script(source).execute_value(1_000_000).unwrap()
}

fn text(expected: &str) -> RuntimeValue {
    RuntimeValue::String(expected.encode_utf16().collect::<Vec<_>>().into())
}

/// The completion of `source`, or the caught exception's name + message.
fn caught(source: &str) -> String {
    value(&format!(
        "try {{ {source}; \"ok\" }} catch (e) {{ e.name + ': ' + e.message }}"
    ))
    .as_utf16()
    .map(String::from_utf16_lossy)
    .unwrap()
}

#[test]
fn call_and_apply_concatenate_in_order() {
    assert_eq!(
        value(r#"String.prototype.concat.call("ab", "c", "d")"#),
        text("abcd")
    );
    assert_eq!(value(r#"String.prototype.concat.call("a")"#), text("a"));
    // Primitives coerce with ToString.
    assert_eq!(
        value(r#"String.prototype.concat.call(1, 2, true)"#),
        text("12true")
    );
    // null and undefined stringify as their names.
    assert_eq!(
        value(r#"String.prototype.concat.call("a", null, undefined)"#),
        text("anullundefined")
    );
    // apply reads the list's length and elements in order.
    assert_eq!(
        value(r#"String.prototype.concat.apply("ab", ["c", 5])"#),
        text("abc5")
    );
    assert_eq!(
        value(r#"String.prototype.concat.apply("ab", ["c", "d", "e"])"#),
        text("abcde")
    );
    assert_eq!(
        value(r#"String.prototype.concat.apply("ab", [])"#),
        text("ab")
    );
    // Script toString hooks run in VM frames, receiver first, then args.
    assert_eq!(
        value(
            r#"var log = [];
                String.prototype.concat.call(
                    {toString(){ log.push("recv"); return "o1" }},
                    {toString(){ log.push("a0"); return "x" }},
                    {toString(){ log.push("a1"); return "y" }});
                log.join(",")"#
        ),
        text("recv,a0,a1")
    );
    assert_eq!(
        value(
            r#"String.prototype.concat.call({toString(){return "o1"}}, {toString(){return "o2"}})"#
        ),
        text("o1o2")
    );
    // An intact String wrapper converts to its held string.
    assert_eq!(
        value(r#"var w = Object("w"); String.prototype.concat.call(w, "-", w)"#),
        text("w-w")
    );
}

#[test]
fn errors_match_the_reference() {
    assert_eq!(
        caught(r#"String.prototype.concat.call(null, "x")"#),
        "TypeError: String.prototype.concat requires that |this| not be null or undefined"
    );
    assert_eq!(
        caught(r#"String.prototype.concat.apply(undefined, ["x"])"#),
        "TypeError: String.prototype.concat requires that |this| not be null or undefined"
    );
    assert_eq!(
        caught(r#"String.prototype.concat.call("a", Symbol())"#),
        "TypeError: Cannot convert a symbol to a string"
    );
    assert_eq!(
        caught(
            r#"String.prototype.concat.call({toString(){ throw new RangeError("hook") }}, "x")"#
        ),
        "RangeError: hook"
    );
}

#[test]
fn shadowing_wins_over_the_borrowed_method() {
    assert_eq!(
        value(
            r#"var p = String.prototype;
                p.concat = function () { return "ov:" + this };
                String.prototype.concat.call("ab", "c")"#
        ),
        text("ov:ab")
    );
    assert_eq!(
        caught(
            r#"var p = String.prototype; p.concat = 7;
                String.prototype.concat.call("ab", "c")"#
        ),
        "TypeError: String.prototype.concat.call is not a function. (In 'String.prototype.concat.call(\"ab\", \"c\")', 'String.prototype.concat.call' is undefined)"
    );
    // Without a shadow the borrowed intrinsic runs.
    assert_eq!(
        value(r#"String.prototype.concat.call("ab", "c", "d")"#),
        text("abcd")
    );
}

#[test]
fn first_class_aliases_wrappers_and_apply_order() {
    // Descriptor, length, name, prototype and non-constructibility.
    assert_eq!(
        value(
            r#"var d = Object.getOwnPropertyDescriptor(String.prototype, "concat");
               [d.writable, d.enumerable, d.configurable, typeof d.value,
                d.value.length, d.value.name,
                Object.getPrototypeOf(d.value) === Function.prototype].join(",")"#
        ),
        text("true,false,true,function,1,concat,true")
    );
    assert_eq!(
        caught(r#"new String.prototype.concat()"#),
        "TypeError: function is not a constructor (evaluating 'new String.prototype.concat()')"
    );
    // Detached alias, constructor alias, inherited receiver, method alias, dynamic key, bind, Reflect.apply, spread.
    assert_eq!(
        value(
            r#"var c = String.prototype.concat;
               var S = String;
               var inherited = Object.create(String.prototype);
               inherited.toString = function () { return "inh"; };
               var holder = { concat: c, toString() { return "h"; } };
               var k = "concat";
               var bound = c.bind("b", "-");
               [
                   c.call("a", "b", "c"),
                   S.prototype.concat.call("x", ...["y", "z"]),
                   inherited.concat("!"),
                   holder.concat("1", "2"),
                   "m"[k]("n", "o"),
                   bound("p", "q"),
                   Reflect.apply(c, "r", ["s", "t"]),
                   "d".concat(...["e", "f"])
               ].join("|")"#
        ),
        text("abc|xyz|inh!|h12|mno|b-pq|rst|def")
    );
    // Deleting String.prototype.concat removes it from lookups rather than falling back.
    assert_eq!(
        caught(r#"delete String.prototype.concat; "a".concat("b")"#),
        "TypeError: \"a\".concat is not a function. (In '\"a\".concat(\"b\")', '\"a\".concat' is undefined)"
    );
    // Wrapper with overridden toString or Symbol.toPrimitive runs its hook.
    assert_eq!(
        value(
            r#"var w = new String("raw");
               w.toString = function () { return "ov"; };
               var w2 = new String("raw2");
               w2[Symbol.toPrimitive] = function (hint) { return hint + ":p"; };
               w.concat("-", w2)"#
        ),
        text("ov-string:p")
    );
    // Function.prototype.apply validates and reads the argument list before concat runs.
    assert_eq!(
        value(
            r#"var log = [];
               var r = String.prototype.concat.apply(
                   { toString() { log.push("recv"); return "R"; } },
                   {
                       get length() { log.push("len"); return 2; },
                       get 0() { log.push("g0"); return { toString() { log.push("s0"); return "A"; } }; },
                       get 1() { log.push("g1"); return { toString() { log.push("s1"); return "B"; } }; }
                   }
               );
               r + ":" + log.join(",")"#
        ),
        text("RAB:len,g0,g1,recv,s0,s1")
    );
    assert_eq!(
        value(r#"String.prototype.concat.apply("ab", null)"#),
        text("ab")
    );
    assert_eq!(
        value(r#"String.prototype.concat.apply("ab", undefined)"#),
        text("ab")
    );
    assert_eq!(
        caught(r#"String.prototype.concat.apply(null, 123)"#),
        "TypeError: second argument to Function.prototype.apply must be an Array-like object"
    );
}

#[test]
fn symbols_cross_realm_overflow_gc_and_budgets() {
    // Symbols throw as receiver, in any argument position, or returned by a hook.
    assert_eq!(
        caught(r#"String.prototype.concat.call(Symbol("r"), "a")"#),
        "TypeError: Cannot convert a symbol to a string"
    );
    assert_eq!(
        caught(r#""a".concat("b", Symbol("s"))"#),
        "TypeError: Cannot convert a symbol to a string"
    );
    assert_eq!(
        caught(r#""a".concat("b", "c", { toString() { return Symbol(); } })"#),
        "TypeError: Cannot convert a symbol to a string"
    );
    // Cross-realm concat throws callee-realm errors and accepts cross-realm wrappers.
    assert_eq!(
        value(
            r#"var g = createGlobalObject();
               var gcConcat = g.String.prototype.concat;
               var errRealm = false, errLocal = true;
               try { gcConcat.call(null, "x"); } catch (e) {
                   errRealm = e instanceof g.TypeError;
                   errLocal = e instanceof TypeError;
               }
               var symRealm = false;
               try { gcConcat.call("a", Symbol()); } catch (e) {
                   symRealm = e instanceof g.TypeError && !(e instanceof TypeError);
               }
               var oomRealm = false;
               var big = "a".repeat(1 << 30);
               try { gcConcat.call(big, big); } catch (e) {
                   oomRealm = e instanceof g.RangeError && !(e instanceof RangeError);
               }
               var gw = new g.String("cross");
               var gw2 = new g.String("ov");
               gw2.toString = function () { return "hook"; };
               [
                   gcConcat !== String.prototype.concat,
                   gcConcat instanceof g.Function,
                   errRealm, errLocal, symRealm, oomRealm,
                   String.prototype.concat.call(gw, "-", gw2),
                   gcConcat.call(new String("local"), "!", gw)
               ].join("|")"#
        ),
        text("true|true|true|false|true|true|cross-hook|local!cross")
    );
    // Overflow ordering: 2-arg converts both args before OOM; 3-arg stops after arg 0 overflows.
    assert_eq!(
        value(
            r#"var big = "a".repeat(1 << 30);
               var c2 = false, c3 = false;
               try { big.concat(big, { toString() { c2 = true; return "x"; } }); } catch (e) {}
               try { big.concat(big, { toString() { c3 = true; return "x"; } }, "z"); } catch (e) {}
               [big.concat().length, c2, c3].join(",")"#
        ),
        text("1073741824,true,false")
    );
    // GC inside receiver/argument hooks and array-like getters preserves all live strings.
    assert_eq!(
        value(
            r#"var log = [];
               var r = String.prototype.concat.apply(
                   { toString() { gc(); log.push("r"); return "alpha"; } },
                   {
                       get length() { gc(); return 3; },
                       get 0() { gc(); return { toString() { gc(); return "-"; } }; },
                       get 1() { gc(); return { toString() { gc(); return "beta"; } }; },
                       get 2() { gc(); return { toString() { gc(); return "-gamma"; } }; }
                   }
               );
               gc();
               r + ":" + log.join(",")"#
        ),
        text("alpha-beta-gamma:r")
    );
    // Stack trace names concat as a native frame.
    assert_eq!(
        value(
            r#"try {
                   String.prototype.concat.call("a", { toString() { throw new Error("boom"); } });
               } catch (e) {
                   e.stack.indexOf("concat@[native code]") >= 0;
               }"#
        ),
        jsc_rs::values::ValueBits::from_bool(true).into()
    );
    // Instruction budget is enforced across long variadic concat lists.
    let mut parts = Vec::new();
    for i in 0..200 {
        parts.push(format!("\"{i}\""));
    }
    let long = format!("String.prototype.concat.call(\"x\", {})", parts.join(", "));
    assert!(matches!(
        script(&long).execute_value(50),
        Err(Error::BudgetExceeded(_))
    ));
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

const TIMEOUT: &str = "40s";

fn run_script(shell: &OsStr, native_lib: Option<&Path>, script: &str) -> Output {
    let mut command = Command::new("timeout");
    command.arg(TIMEOUT).arg(shell);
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

/// Bounded corpus: fixed receivers by fixed argument lists through both .call
/// and .apply, plus ordering, shadowing and error cases.
const CORPUS: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "ab", "abc", "a\ud800b", 5, true, Object("w")];
const args = [
    [], ["c"], ["c", "d"], ["c", 5, true], [null, undefined], [""],
    [Symbol()], ["x", {toString(){ return "o" }}], [[1,2]], ["c","d","e","f"],
];
for (let i = 0; i < receivers.length; i++) {
    for (let k = 0; k < args.length; k++) {
        const list = args[k];
        show("call r" + i + " a" + k, () => String.prototype.concat.call(receivers[i], ...list));
        show("apply r" + i + " a" + k, () => String.prototype.concat.apply(receivers[i], list));
    }
}
show("order", function () {
    let log = [];
    let r = String.prototype.concat.call(
        {toString(){ log.push("recv"); return "o1" }},
        {toString(){ log.push("a0"); return "x" }},
        {toString(){ log.push("a1"); return "y" }});
    return [r, log];
});
show("nullish", () => String.prototype.concat.call(null, "x"));
show("nullish2", () => String.prototype.concat.apply(undefined, ["x"]));
show("hook-throw", () => String.prototype.concat.call({toString(){ throw new RangeError("h") }}, "x"));
show("shadow", function () {
    String.prototype.concat = function () { return "ov:" + this };
    let r = String.prototype.concat.call("ab", "c");
    String.prototype.concat = undefined;
    return r;
});
show("notcallable", function () {
    String.prototype.concat = 7;
    try { String.prototype.concat.call("ab", "c"); } catch (e) { return e.name; }
    return "no-throw";
});
show("apply-order", function () {
    let orig = String.prototype.concat;
    let g = createGlobalObject();
    let log = [];
    let r = g.String.prototype.concat.apply(
        { toString() { log.push("recv"); return "R"; } },
        {
            get length() { log.push("len"); return 2; },
            get 0() { log.push("g0"); return { toString() { log.push("s0"); return "A"; } }; },
            get 1() { log.push("g1"); return { toString() { log.push("s1"); return "B"; } }; }
        }
    );
    return [r, log, orig === undefined];
});
show("apply-nullish-list", () => [
    createGlobalObject().String.prototype.concat.apply("ab", null),
    createGlobalObject().String.prototype.concat.apply("ab", undefined),
]);
show("apply-bad-list", () => createGlobalObject().String.prototype.concat.apply(null, 123));
show("wrapper-override", () => {
    let g = createGlobalObject();
    let w = new g.String("raw");
    w.toString = () => "override";
    return g.String.prototype.concat.call(w, "!");
});
"#;

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn borrowed_concat_corpus_matches_native() {
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), CORPUS);
    let actual = run_script(OsStr::new(env!("CARGO_BIN_EXE_jsc")), None, CORPUS);
    assert_success("native corpus", &expected);
    assert_success("rust corpus", &actual);
    let expected = String::from_utf8(expected.stdout).unwrap();
    let actual = String::from_utf8(actual.stdout).unwrap();
    // 8 receivers by 10 argument lists, call and apply, plus 10 fixed cases.
    let expected_lines = 8 * 10 * 2 + 10;
    assert_eq!(actual.lines().count(), expected_lines, "line count");
    assert_eq!(
        expected.lines().count(),
        expected_lines,
        "native line count"
    );
    for (i, (left, right)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(left, right, "output line {}", i + 1);
    }
    eprintln!("{expected_lines} borrowed-concat lines matched native JSC");
}

/// A missing environment variable is an error, not a skip.
#[test]
#[should_panic(expected = "JSC_RS_MISSING_PROBE must name the pinned jsc shell")]
fn a_missing_native_shell_is_an_error_not_a_skip() {
    let native = std::env::var_os("JSC_RS_MISSING_PROBE")
        .expect("JSC_RS_MISSING_PROBE must name the pinned jsc shell");
    let _ = native;
}
