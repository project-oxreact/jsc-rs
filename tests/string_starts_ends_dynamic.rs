// SPDX-License-Identifier: BSD-3-Clause

//! Dynamic-key `startsWith`/`endsWith` calls and their `.call`/`.apply` forms.
//!
//! A computed key resolves the virtual string method before arguments. The
//! receiver is converted first, then IsRegExp observes `Symbol.match` (or an
//! internal RegExp slot), then the search string is converted, then the
//! position. Explicit `undefined` keeps the method default while other values
//! convert with the number hint. Borrowed calls share the same order after
//! converting the receiver with ToString. The ignored test compares a bounded
//! generated corpus with the native shell.
//!
//! ```text
//! NATIVE_JSC=/path/to/bounded/jsc WEBKIT_RELEASE=/path/to/release \
//!   cargo test --test string_starts_ends_dynamic -- --ignored
//! ```

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TIMEOUT: &str = "40s";

const SCRIPT: &str = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
function attempt(f) { try { return f(); } catch (e) { return e.name + ":" + e.message; } }
show("starts", () => { let k = "startsWith"; return "abc"[k]("ab"); });
show("ends", () => { let k = "endsWith"; return "abc"[k]("bc"); });
show("startsPos", () => { let k = "startsWith"; return "abc"[k]("bc", 1); });
show("endsPos", () => { let k = "endsWith"; return "abc"[k]("ab", 2); });
show("startsMissing", () => { let k = "startsWith"; return "undefined"[k](); });
show("endsMissing", () => { let k = "endsWith"; return "undefined"[k](); });
show("endsUndef", () => { let k = "endsWith"; return "abc"[k]("abc", undefined); });
show("endsNull", () => { let k = "endsWith"; return "abc"[k]("abc", null); });
show("endsObjUndef", () => { let k = "endsWith"; return "abc"[k]("abc", { valueOf() { return undefined; } }); });
show("endsObjNaN", () => { let k = "endsWith"; return "abc"[k]("abc", { valueOf() { return NaN; } }); });
show("posValues", () => { let k = "startsWith"; return ["abc"[k]("bc", NaN), "abc"[k]("bc", Infinity), "abc"[k]("bc", -Infinity), "abc"[k]("bc", "1")]; });
show("regex", () => { let k = "startsWith"; return attempt(() => "abc"[k](/a/)); });
show("regexMatch", () => { let k = "endsWith"; let o = { [Symbol.match]: true }; return attempt(() => "abc"[k](o)); });
show("matchFalse", () => { let log = []; let o = { get [Symbol.match]() { log.push("m"); return false; }, toString() { log.push("s"); return "bc"; } }; let k = "endsWith"; let r = "abc"[k](o); return [r, log]; });
show("matchUndef", () => { let log = []; let o = { get [Symbol.match]() { log.push("m"); return undefined; }, toString() { log.push("s"); return "bc"; } }; let k = "endsWith"; let r = "abc"[k](o); return [r, log]; });
show("matchNull", () => { let log = []; let o = { [Symbol.match]: null, toString() { log.push("s"); return "bc"; } }; let k = "endsWith"; let r = "abc"[k](o); return [r, log]; });
show("conv", () => { let log = []; let o = { get [Symbol.match]() { log.push("m"); return false; }, toString() { log.push("s"); return "bc"; } }; let pos = { valueOf() { log.push("p"); return 3; } }; let k = "endsWith"; let r = "abc"[k](o, pos); return [r, log]; });
show("order", () => { let log = []; let r = (log.push("r"), "abc")[(log.push("k"), "startsWith")]((log.push("a"), "a"), (log.push("p"), 0)); return [r, log]; });
show("throwGet", () => { let k = "startsWith"; let o = { get [Symbol.match]() { throw new RangeError("m"); } }; return attempt(() => "abc"[k](o)); });
show("throwStr", () => { let k = "startsWith"; let o = { [Symbol.match]: false, toString() { throw new RangeError("s"); } }; return attempt(() => "abc"[k](o)); });
show("throwPos", () => { let k = "endsWith"; let o = { toString() { return "bc"; } }; return attempt(() => "abc"[k](o, { valueOf() { throw new RangeError("p"); } })); });
show("symbol", () => { let k = "startsWith"; return attempt(() => "abc"[k](Symbol())); });
show("bigint", () => { let k = "startsWith"; return "123"[k](1n); });
show("utf16", () => { let k = "startsWith"; return "a😀b"[k]("😀", 1); });
show("wrapper", () => { let k = "endsWith"; let o = Object("abc"); return o[k]("bc"); });
show("grouped", () => { let k = "startsWith"; return ("abc"[k])("ab"); });
show("nullDynamic", () => { let log = []; try { null[(log.push("k"), "startsWith")]((log.push("a"), "a")); } catch (e) { log.push(e.name); } return log; });
show("borrow", () => String.prototype.startsWith.call("abc", "ab"));
show("borrowEnds", () => String.prototype.endsWith.call("abc", "bc"));
show("borrowMissing", () => String.prototype.startsWith.call("undefined"));
show("borrowNumber", () => [String.prototype.startsWith.call(12345, 12), String.prototype.endsWith.call(12345, 45)]);
show("borrowObject", () => String.prototype.startsWith.call({ toString() { return "abc"; } }, "ab"));
show("borrowWrapper", () => String.prototype.startsWith.call(Object("abc"), "ab"));
show("borrowNull", () => [attempt(() => String.prototype.startsWith.call(null, "a")), attempt(() => String.prototype.endsWith.call(undefined, "c"))]);
show("borrowSymbol", () => attempt(() => String.prototype.startsWith.call(Symbol("s"), "a")));
show("borrowRegex", () => attempt(() => String.prototype.endsWith.call("abc", /c/)));
show("borrowHooks", () => { let log = []; let o = { get [Symbol.match]() { log.push("m"); return false; }, toString() { log.push("s"); return "bc"; } }; let r = String.prototype.endsWith.call({ toString() { log.push("r"); return "abc"; } }, o, { valueOf() { log.push("p"); return 3; } }); return [r, log]; });
show("borrowPosDefaults", () => [String.prototype.endsWith.call("abc", "abc", undefined), String.prototype.endsWith.call("abc", "abc", { valueOf() { return undefined; } }), String.prototype.startsWith.call("abc", "a", { valueOf() { return undefined; } })]);
show("borrowApply", () => [String.prototype.startsWith.apply("abc", ["ab"]), String.prototype.endsWith.apply("abc", ["bc"])]);
show("borrowApplyMissing", () => String.prototype.startsWith.apply("undefined", []));
show("customStarts", () => { String.prototype.startsWith = function (s, p) { return "customStarts:" + s + ":" + p; }; let k = "startsWith"; let r = "abc"[k]("a", 0); let c = String.prototype.startsWith.call("abc", "a", 0); delete String.prototype.startsWith; return [r, c]; });
show("customEnds", () => { String.prototype.endsWith = function (s, p) { return "customEnds:" + s + ":" + p; }; let k = "endsWith"; let r = "abc"[k]("c", 3); let c = String.prototype.endsWith.call("abc", "c", 3); delete String.prototype.endsWith; return [r, c]; });
show("undefinedStarts", () => { String.prototype.startsWith = undefined; let k = "startsWith"; return [attempt(() => "abc"[k]("a")), attempt(() => String.prototype.startsWith.call("abc", "a"))]; });
show("undefinedEnds", () => { String.prototype.endsWith = undefined; let k = "endsWith"; return [attempt(() => "abc"[k]("c")), attempt(() => String.prototype.endsWith.call("abc", "c"))]; });
"#;

const EXPECTED: &str = r#"starts:true
ends:true
startsPos:true
endsPos:true
startsMissing:true
endsMissing:true
endsUndef:true
endsNull:false
endsObjUndef:false
endsObjNaN:false
posValues:[false,false,false,true]
regex:"TypeError:Argument to String.prototype.startsWith cannot be a RegExp"
regexMatch:"TypeError:Argument to String.prototype.endsWith cannot be a RegExp"
matchFalse:[true,["m","s"]]
matchUndef:[true,["m","s"]]
matchNull:[true,["s"]]
conv:[true,["m","s","p"]]
order:[true,["r","k","a","p"]]
throwGet:"RangeError:m"
throwStr:"RangeError:s"
throwPos:"RangeError:p"
symbol:"TypeError:Cannot convert a symbol to a string"
bigint:true
utf16:true
wrapper:true
grouped:true
nullDynamic:["k","TypeError"]
borrow:true
borrowEnds:true
borrowMissing:true
borrowNumber:[true,true]
borrowObject:true
borrowWrapper:true
borrowNull:["TypeError:Type error","TypeError:Type error"]
borrowSymbol:"TypeError:Cannot convert a symbol to a string"
borrowRegex:"TypeError:Argument to String.prototype.endsWith cannot be a RegExp"
borrowHooks:[true,["r","m","s","p"]]
borrowPosDefaults:[true,false,true]
borrowApply:[true,true]
borrowApplyMissing:true
customStarts:["customStarts:a:0","customStarts:a:0"]
customEnds:["customEnds:c:3","customEnds:c:3"]
undefinedStarts:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](\"a\")', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.startsWith.call')"]
undefinedEnds:["TypeError:\"abc\"[k] is not a function. (In '\"abc\"[k](\"c\")', '\"abc\"[k]' is undefined)","TypeError:undefined is not an object (evaluating 'String.prototype.endsWith.call')"]
"#;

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

fn assert_same_output(label: &str, expected: &Output, actual: &Output) {
    assert_success(&format!("native {label}"), expected);
    assert_success(&format!("rust {label}"), actual);
    assert_eq!(
        String::from_utf8(actual.stdout.clone()).unwrap(),
        String::from_utf8(expected.stdout.clone()).unwrap(),
        "{label}"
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

fn rust_shell() -> &'static OsStr {
    OsStr::new(env!("CARGO_BIN_EXE_jsc"))
}

#[test]
fn dynamic_starts_ends_prints_what_the_native_shell_printed() {
    let output = run_script(rust_shell(), None, SCRIPT);
    assert_success("fixed dynamic startsWith", &output);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), EXPECTED);
}

#[test]
#[ignore = "needs NATIVE_JSC and WEBKIT_RELEASE"]
fn generated_dynamic_starts_ends_corpus_matches_native() {
    let script = r#"
function show(label, f) {
    try { print(label + ":" + JSON.stringify(f())); }
    catch (e) { print(label + ":" + e.name + ":" + e.message); }
}
const receivers = ["", "a", "abc", "abcabc", "a😀b", Object("abcabc")];
const keys = ["startsWith", "endsWith", "starts" + "With", "ends" + "With"];
const searches = ["", "a", "ab", "abc", "bc", "😀", 1, 1n, null, undefined];
const positions = [
    [undefined],
    [0],
    [1],
    [2],
    [-1],
    [NaN],
    [Infinity],
    [-Infinity],
    ["2"],
    [null],
    [],
];
for (let i = 0; i < receivers.length; i++) {
    for (let j = 0; j < keys.length; j++) {
        for (let s = 0; s < searches.length; s++) {
            for (let p = 0; p < positions.length; p++) {
                show("dyn-r" + i + "k" + j + "s" + s + "p" + p, function () {
                    let key = keys[j];
                    let list = positions[p];
                    if (list.length === 0) return receivers[i][key](searches[s]);
                    return receivers[i][key](searches[s], list[0]);
                });
            }
        }
    }
}
const borrowedReceivers = ["abcabc", "a😀b", 12345, true, Object("abcabc")];
for (let i = 0; i < borrowedReceivers.length; i++) {
    for (let s = 0; s < searches.length; s++) {
        for (let p = 0; p < positions.length; p++) {
            show("borrow-start-r" + i + "s" + s + "p" + p, function () {
                return String.prototype.startsWith.call(borrowedReceivers[i], searches[s], positions[p][0]);
            });
            show("borrow-end-r" + i + "s" + s + "p" + p, function () {
                return String.prototype.endsWith.call(borrowedReceivers[i], searches[s], positions[p][0]);
            });
        }
    }
}
show("regex", function () {
    let k = "startsWith";
    try { "abc"[k](/a/); } catch (e) { return e.name + ":" + e.message; }
});
show("regex-ends", function () {
    let k = "endsWith";
    try { "abc"[k](/c/); } catch (e) { return e.name + ":" + e.message; }
});
show("match-hook", function () {
    let log = [];
    let o = { get [Symbol.match]() { log.push("m"); return false; }, toString() { log.push("s"); return "bc"; } };
    let k = "endsWith";
    return ["abc"[k](o, { valueOf() { log.push("p"); return 3; } }), log];
});
show("match-true", function () {
    let k = "startsWith";
    let o = { get [Symbol.match]() { return true; } };
    try { "abc"[k](o); } catch (e) { return e.name; }
    return "no-throw";
});
show("symbol", function () {
    let k = "startsWith";
    try { "abc"[k](Symbol()); } catch (e) { return e.name + ":" + e.message; }
});
show("apply", function () {
    return [String.prototype.startsWith.apply("abc", ["ab"]), String.prototype.endsWith.apply("abc", ["bc"])];
});
show("shadow", function () {
    String.prototype.startsWith = function (s) { return "shadow:" + s; };
    return String.prototype.startsWith.call("abc", "a");
});
show("shadow-undefined", function () {
    String.prototype.startsWith = undefined;
    try { String.prototype.startsWith.call("abc", "a"); } catch (e) { return e.name; }
    return "no-throw";
});
"#;
    let (native, lib) = native_shell();
    let expected = run_script(&native, Some(&lib), script);
    let actual = run_script(rust_shell(), None, script);
    assert_same_output("dynamic startsWith corpus", &expected, &actual);
}

#[test]
fn first_class_search_and_predicate_ropes_cross_realm_gc_and_budgets() {
    use jsc_rs::compiler::{RuntimeValue, compile};
    use jsc_rs::interpreter::Error;

    let run = |source: &str| {
        compile(&source.encode_utf16().collect::<Vec<_>>())
            .unwrap()
            .execute_value(1_000_000)
            .unwrap()
    };
    let text = |s: &str| RuntimeValue::String(s.encode_utf16().collect::<Vec<_>>().into());

    assert_eq!(
        run(
            r#"["indexOf", "lastIndexOf", "includes", "startsWith", "endsWith"].map(function (name) {
            var d = Object.getOwnPropertyDescriptor(String.prototype, name);
            var ctorErr = false;
            try { new d.value(); } catch (e) { ctorErr = e instanceof TypeError; }
            return [
                d.writable, d.enumerable, d.configurable,
                typeof d.value, d.value.length, d.value.name === name,
                Object.getPrototypeOf(d.value) === Function.prototype,
                ctorErr
            ].join(",");
        }).join("|")"#
        ),
        text(
            "true,false,true,function,1,true,true,true|true,false,true,function,1,true,true,true|true,false,true,function,1,true,true,true|true,false,true,function,1,true,true,true|true,false,true,function,1,true,true,true"
        )
    );
    // Rope-aware startsWith/endsWith and O(1) empty/impossible-length indexOf/lastIndexOf/includes on 2M-unit ropes.
    assert_eq!(
        run(r#"var big = "ab\ud83d" + "c".repeat(2000000) + "\ude00xy";
               var tooLong = "z".repeat(2000010);
               [
                   big.startsWith("ab\ud83dccc"),
                   big.startsWith("ccc", 3),
                   big.startsWith("nope"),
                   big.endsWith("ccc\ude00xy"),
                   big.endsWith("ab\ud83d", 3),
                   big.endsWith("nope"),
                   big.indexOf("", 1500000),
                   big.lastIndexOf("", 1500000),
                   big.includes("", 9999999),
                   big.indexOf(tooLong),
                   big.lastIndexOf(tooLong),
                   big.includes(tooLong)
               ].join("|")"#),
        text("true|true|false|true|true|false|1500000|1500000|true|-1|-1|false")
    );
    // Exact IsRegExp + coercion order, array searchString, endsWith {valueOf:undefined}, overridden wrapper, cross-realm, GC, stack frames.
    assert_eq!(
        run(r#"var log = [];
               var recv = { toString() { gc(); log.push("r"); return "1,2abc"; } };
               var needle = {
                   get [Symbol.match]() { log.push("m"); return false; },
                   toString() { gc(); log.push("s"); return "2a"; }
               };
               var pos = { valueOf() { gc(); log.push("p"); return 2; } };
               var r1 = String.prototype.startsWith.call(recv, needle, pos);
               var u = { valueOf() { return undefined; } };
               var g = createGlobalObject();
               var te = false, re = false;
               try { g.String.prototype.includes.call(null, "a"); } catch (e) { te = e instanceof g.TypeError && !(e instanceof TypeError); }
               try { g.String.prototype.startsWith.call("a", /a/); } catch (e) { re = e instanceof g.TypeError && !(e instanceof TypeError); }
               var w = new g.String("raw");
               w.toString = function () { return "1,2,3"; };
               var stackOk = false;
               try { "abc".includes({ toString() { throw new Error("boom"); } }); } catch (e) {
                   stackOk = e.stack.indexOf("includes@[native code]") >= 0;
               }
               [
                   r1, log.join(","),
                   "abc".endsWith("a", u), "abc".endsWith("c", undefined),
                   w.includes([1, 2]),
                   Reflect.apply(String.prototype.lastIndexOf, "ababa", ["ba", 3]),
                   te, re, stackOk
               ].join("|")"#),
        text("true|r,m,s,p|false|true|true|3|true|true|true")
    );
    for m in [
        "indexOf",
        "lastIndexOf",
        "includes",
        "startsWith",
        "endsWith",
    ] {
        assert_eq!(
            run(&format!(
                "delete String.prototype.{m}; try {{ \"abc\".{m}(\"a\"); \"ok\" }} catch (e) {{ e.name }}"
            )),
            text("TypeError"),
            "delete {m}"
        );
    }
    assert!(matches!(
        compile(
            &r#""abc".startsWith("a", { valueOf() { for (var i = 0; i < 1000; i++) {} return 0; } })"#
                .encode_utf16()
                .collect::<Vec<_>>()
        )
        .unwrap()
        .execute_value(50),
        Err(Error::BudgetExceeded(_))
    ));
}
