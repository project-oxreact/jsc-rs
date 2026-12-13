// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.unshift` as a function of the realm, not as a method the compiler knows by
//! name. A call that names the method, `array.unshift(0)`, with or without a spread, reads it from
//! the receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same function is the value
//! of `Array.prototype.unshift` that script borrows with `call`, `apply`, `bind` and
//! `Reflect.apply`, aliases, and calls on a receiver that is not an array: an array-like, a
//! primitive, an arguments object and a proxy.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`) and its
//! `length` is read and converted. With arguments, a new length above 2 ** 53 - 1 is a `TypeError`
//! and a new length above an array length is a `RangeError` for an array, both before anything
//! moves; then each index from the last is moved up by the number of arguments with
//! `HasProperty`, `Get` and a strict `Set` (or its place deleted, for a hole), the arguments are
//! stored and the length is set, with the moves that were made before a failure left in place.
//!
//! An extensible array whose elements all have the default attributes, whose length can change,
//! whose prototypes hold no indexed property and that has room for the arguments is still
//! unshifted in one step by the host method, and the call costs the same instructions as before.
//! The frame tries that before the generic algorithm, so that a getter, a conversion or a trap
//! runs in the frame and an exception carries `unshift@[native code]` in its stack. A call across
//! realms acts on the receiver it is given and throws the errors of the realm of the function.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_SOURCE=<source dir> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_unshift_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives host
//! errors no stack), an array-like of an astronomical length whose elements would have to be
//! visited, which neither shell finishes and this engine ends in `Error::BudgetExceeded`, and
//! a proxy as the prototype of an array, which the engine does not support. Running out of stack
//! or of instructions is not a result: those are separate outcomes that the tests below assert,
//! and never accept in place of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_unshift_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_unshift_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, on every kind of receiver,
/// with the order of the reads and writes, the limits, proxies, the collector and the other
/// realm.
const VALUES: &str = r##"// 1. unshift is a function of Array.prototype with the length and name of the engine, and it is not a constructor.
var original = Array.prototype.unshift;
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'unshift');
print(typeof original, original.length, original.name, d.writable, d.enumerable, d.configurable, [].unshift === original);
try { new original() } catch (e) { print(e.name, e.message) }
// 2. An alias, call, apply, bind and Reflect.apply act on the receiver they are given.
var a = [1]; var alias = a.unshift; print(alias.call(a, 2, 3), a.join());
print(original.apply([], [1, 2]), original.bind([9], 8)(7), Reflect.apply(original, [1], [2]));
try { alias(1) } catch (e) { print(e.name, e.message) }
try { original.call(null, 1) } catch (e) { print(e.name, e.message) }
// 3. An array-like moves its elements up and gets the arguments; holes stay holes.
var o = { length: 2, 0: 'a' }; print(original.call(o, 'x', 'y'), JSON.stringify(o));
var p = {}; print(original.call(p, 5), JSON.stringify(p));
var h = [1, , 3]; print(h.unshift('x', 'y'), Object.keys(h).join(), h.length);
try { original.call('ab', 1) } catch (e) { print(e.name, e.message) }
print(original.call(7, 1), original.call(true));
// 4. A replacement, an own property and a deletion are seen by the call.
var saved = Array.prototype.unshift;
Array.prototype.unshift = function () { return 'replaced' }; print([1].unshift(2), saved.call([1], 2));
delete Array.prototype.unshift; try { [1].unshift(2) } catch (e) { print(e.name, e.message) }
Array.prototype.unshift = saved;
var own = [1]; own.unshift = function () { return 'own' }; print(own.unshift(1), saved.call(own, 1), own.length);
// 5. Limits: a length past a safe integer and past an array length.
try { original.call({ length: 2 ** 53 - 1 }, 1) } catch (e) { print(e.name, e.message) }
print(original.call({ length: 2 ** 53 - 1 }), original.call({ length: 2 ** 53 + 5 }));
var full = []; full.length = 4294967295;
try { full.unshift(1) } catch (e) { print(e.name, e.message, full.length) }
var near = []; near.length = 4294967294;
try { near.unshift(1, 2) } catch (e) { print(e.name, e.message, near.length) }
// 6. A frozen array, a sealed one, a length that cannot be written and elements that cannot be changed.
var f = Object.freeze([1]); try { f.unshift(2) } catch (e) { print(e.name, e.message) }
var s = Object.seal([1, 2]); try { s.unshift(3) } catch (e) { print(e.name, e.message, s.join()) }
var w = [1, 2]; Object.defineProperty(w, 'length', { writable: false }); try { w.unshift(3) } catch (e) { print(e.name, e.message, w.length, w.join()) }
var ro = [1, 2, 3]; Object.defineProperty(ro, 1, { value: 'ro', writable: false }); try { ro.unshift('x') } catch (e) { print(e.name, e.message, ro.length, ro.join()) }
var ne = [1, 2]; Object.preventExtensions(ne); try { ne.unshift(3) } catch (e) { print(e.name, e.message, ne.join()) }
// 7. The reads and writes in order: the length, each move from the last, the arguments, then the length.
var log = []; var obs = new Proxy({ length: 2, 0: 'a', 1: 'b' }, { get: function (t, k) { log.push('get ' + String(k)); return t[k] }, has: function (t, k) { log.push('has ' + String(k)); return k in t }, set: function (t, k, v) { log.push('set ' + String(k) + ' ' + String(v)); t[k] = v; return true }, deleteProperty: function (t, k) { log.push('delete ' + String(k)); return delete t[k] } });
print(original.call(obs, 'x', 'y'), log.join(' | '));
var conv = { length: { valueOf: function () { log.push('valueOf'); return 1 } }, 0: 'x' }; log = []; print(original.call(conv, 'z'), log.join(), conv.length, conv[0], conv[1]);
// 8. A hole takes the inherited value, and an inherited setter is reached by a move.
Array.prototype[1] = 'inherited'; var ih = [0, , 2]; print(ih.unshift('n'), ih.join(), Object.keys(ih).join()); delete Array.prototype[1];
Object.defineProperty(Array.prototype, 2, { set: function (v) { print('setter', v) }, configurable: true }); var is = [0, 1]; print(is.unshift('n'), Object.keys(is).join()); delete Array.prototype[2];
// 9. A getter that runs script, and one that throws.
var gt = [1, 2, 3]; Object.defineProperty(gt, 2, { get: function () { gt.length = 1; return 'got' }, configurable: true }); print(gt.unshift('x'), gt.length, Object.keys(gt).join());
var th = [1, 2]; Object.defineProperty(th, 1, { get: function () { throw new RangeError('stop') }, configurable: true }); try { th.unshift('x') } catch (e) { print(e.name, e.message, th.length) }
// 10. A refusing trap is a TypeError.
try { original.call(new Proxy([1, 2], { deleteProperty: function () { return false } }), 0) } catch (e) { print(e.name, e.message) }
try { original.call(new Proxy([1, 2], { set: function () { return false } }), 0) } catch (e) { print(e.name, e.message) }
// 11. A typed array has no unshift, and unshift of a typed array is not an array method.
print(typeof new Uint8Array(1).unshift, 'unshift' in Uint8Array.prototype);
try { original.call(new Uint8Array(2), 1) } catch (e) { print(e.name, e.message) }
// 12. The other realm: its own function, with the errors of its realm, acting on a receiver of this one.
var g = createGlobalObject(); var gp = g.Array.prototype.unshift; var local = [1, 2];
print(gp !== original, gp.call(local, 0), local.join(), gp.call(g.eval('[5]'), 4), original.call(g.eval('[7]'), 6));
try { gp.call(null) } catch (e) { print(e instanceof g.TypeError, e instanceof TypeError) }
// 13. The collector between the moves and the stores keeps what was unshifted.
var held = []; for (var i = 0; i < 20; ++i) { original.call(held, { i: i }); if (i % 5 === 0) gc() } fullGC(); print(held.length, held[0].i, held[19].i);
// 14. A spread call finds the function too.
var sp = [1]; sp.unshift(...[2, 3], ...'ab'); print(sp.join(), [].unshift(...[]));
var shadow = [1]; shadow.unshift = function () { return 'spread own' }; print(shadow.unshift(...[1]));"##;

const VALUES_OUT: [&str; 38] = [
    r##"function 1 unshift true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new original()')"##,
    r##"3 2,3,1"##,
    r##"2 3 2"##,
    r##"TypeError undefined is not an object (evaluating 'alias(1)')"##,
    r##"TypeError null is not an object (evaluating 'original.call(null, 1)')"##,
    r##"4 {"0":"x","1":"y","2":"a","length":4}"##,
    r##"1 {"0":5,"length":1}"##,
    r##"5 0,1,2,4 5"##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"1 0"##,
    r##"replaced 2"##,
    r##"TypeError [1].unshift is not a function. (In '[1].unshift(2)', '[1].unshift' is undefined)"##,
    r##"own 2 2"##,
    r##"TypeError unshift cannot produce an array of length larger than (2 ** 53) - 1"##,
    r##"9007199254740991 9007199254740991"##,
    r##"RangeError Length exceeded the maximum array length 4294967295"##,
    r##"RangeError Length exceeded the maximum array length 4294967294"##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"TypeError Attempted to assign to readonly property. 1,2"##,
    r##"TypeError Attempted to assign to readonly property. 2 1,2"##,
    r##"TypeError Attempted to assign to readonly property. 4 1,ro,ro,3"##,
    r##"TypeError Attempted to assign to readonly property. 1,2"##,
    r##"4 get length | has 1 | get 1 | set 3 b | has 0 | get 0 | set 2 a | set 0 x | set 1 y | set length 4"##,
    r##"2 valueOf 2 z x"##,
    r##"4 n,0,inherited,2 0,1,2,3"##,
    r##"setter 1"##,
    r##"3 0,1"##,
    r##"4 4 0,1,3"##,
    r##"RangeError stop 2"##,
    r##"TypeError Proxy object's 'set' trap returned falsy value for property '2'"##,
    r##"undefined false"##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"true 3 0,1,2 2 2"##,
    r##"true false"##,
    r##"20 19 0"##,
    r##"2,3,a,b,1 0"##,
    r##"spread own"##,
];

/// The stacks of the exceptions of conversions, accessors and traps, called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
var f = Array.prototype.unshift;
function boom() { throw new RangeError('stop') }
function withLength(get, set) { var o = { length: 1, 0: 'x' }; Object.defineProperty(o, 'length', { get: get || function () { return 1 }, set: set || function () { }, configurable: true }); return o }
try { f.call(withLength(function lengthGetter() { boom() }), 1) } catch (e) { print(frames(e)) }
try { f.call({ length: { valueOf: function lengthOf() { boom() } } }, 1) } catch (e) { print(frames(e)) }
try { var o = { length: 1 }; Object.defineProperty(o, 0, { get: function elementGetter() { boom() }, configurable: true }); f.call(o, 1) } catch (e) { print(frames(e)) }
try { var o = { length: 1, 0: 'x' }; Object.defineProperty(o, 1, { set: function indexSetter(v) { boom() }, configurable: true }); f.call(o, 1) } catch (e) { print(frames(e)) }
try { f.call(withLength(null, function lengthSetter(v) { boom() }), 1) } catch (e) { print(frames(e)) }
try { f.apply(new Proxy([1], { set: function trap() { boom() } }), [0]) } catch (e) { print(frames(e)) }
try { var viaMethod = { unshift: f }; Object.defineProperty(viaMethod, 'length', { get: function lengthGetter() { boom() } }); viaMethod.unshift(1) } catch (e) { print(frames(e)) }
try { f.bind(withLength(function lengthGetter() { boom() }), 1)() } catch (e) { print(frames(e)) }
try { Reflect.apply(f, withLength(function lengthGetter() { boom() }), [1]) } catch (e) { print(frames(e)) }
try { (function outer() { f.call(withLength(function lengthGetter() { boom() }), 1) })() } catch (e) { print(frames(e)) }"##;

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(20_000_000, |args| {
            out.push(
                args.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        })
        .unwrap();
    out
}

/// How `source` ends when it is run with `budget` instructions.
fn outcome(source: &str, budget: usize) -> Result<(), Error> {
    script(source).execute_value(budget).map(drop)
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    // The source text of a function has line breaks, so compare by the lines of the output.
    let joined = lines(CORPUS).join("\n");
    let out: Vec<&str> = joined.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(expected.len() > 200, "{} lines", expected.len());
}

#[test]
fn the_function_is_borrowed_bound_and_shadowed_as_natively() {
    assert_eq!(lines(VALUES), VALUES_OUT);
}

/// The exception of a conversion, an accessor or a trap names the native function in its stack,
/// whichever way the method was called, and the frames of the script around it are in place.
#[test]
fn exceptions_carry_the_native_frame() {
    assert_eq!(
        lines(STACKS),
        [
            r##"boom lengthGetter unshift@native global code"##,
            r##"boom lengthOf unshift@native global code"##,
            r##"boom elementGetter unshift@native global code"##,
            r##"boom indexSetter unshift@native global code"##,
            r##"boom lengthSetter unshift@native global code"##,
            r##"boom trap unshift@native global code"##,
            r##"boom lengthGetter unshift@native global code"##,
            r##"boom lengthGetter unshift@native global code"##,
            r##"boom lengthGetter unshift@native global code"##,
            r##"boom lengthGetter unshift@native outer global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.unshift; var again = { get length() { return f.call(again, 1) } }; f.call(again, 1)";
    let result = outcome(source, 50_000_000);
    assert!(matches!(result, Err(Error::StackOverflow)), "{result:?}");
    let caught = format!("try {{ {source} }} catch (e) {{ print(e.name, e.message) }}");
    assert_eq!(
        lines(&caught),
        ["RangeError Maximum call stack size exceeded."],
        "{caught}"
    );
}

/// A conversion, an accessor, a trap, an inherited setter and a replacement of the method that
/// do not end use up the instruction budget through every way of calling it. That is its own
/// error, and a small budget finds it.
#[test]
fn the_calls_consume_the_instruction_budget() {
    for body in [
        "Array.prototype.unshift.call({ get length() { for (;;) {} } }, 1)",
        "Array.prototype.unshift.call({ length: { valueOf: function () { for (;;) {} } } }, 1)",
        "Array.prototype.unshift.apply({ get length() { for (;;) {} } }, [1])",
        "Array.prototype.unshift.bind({ get length() { for (;;) {} } }, 1)()",
        "var o = { length: 1 }; Object.defineProperty(o, 0, { get: function () { for (;;) {} }, configurable: true }); Array.prototype.unshift.call(o, 1)",
        "var o = { length: 1, 0: 'x' }; Object.defineProperty(o, 1, { set: function () { for (;;) {} }, configurable: true }); Array.prototype.unshift.call(o, 1)",
        "var o = { length: 1, 0: 'x', set length(v) { for (;;) {} } }; Array.prototype.unshift.call(o, 1)",
        "var p = new Proxy([1, 2], { set: function () { for (;;) {} } }); p.unshift(0)",
        "var p = new Proxy([1, 2], { has: function () { for (;;) {} } }); p.unshift(0)",
        "Object.defineProperty(Array.prototype, 1, { get: function () { for (;;) {} }, configurable: true }); [1, , 3].unshift(0)",
        "var a = [1]; Object.defineProperty(a, 'unshift', { get: function () { for (;;) {} } }); a.unshift(2)",
        "var a = [1]; a.unshift = function () { for (;;) {} }; a.unshift(2)",
        "Array.prototype.unshift.call({ length: 100000000 }, 1)",
        "Array.prototype.unshift.call({ length: 9007199254740990 }, 1)",
    ] {
        let result = outcome(body, 20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The host step of a plain array and the generic algorithm of the function give the same
/// results for every combination of lengths, holes and argument counts: the generic one is
/// forced by calling the function on a proxy that traps nothing.
#[test]
fn the_plain_unshift_and_the_generic_algorithm_agree() {
    let source = "var f = Array.prototype.unshift; var bad = 0; \
         function make(n, hole) { var a = []; for (var i = 0; i < n; ++i) { if (i !== hole) a[i] = i * 10 } a.length = n; return a } \
         function same(x, y) { if (x.length !== y.length) return false; \
           for (var i = 0; i < x.length; ++i) { if ((i in x) !== (i in y) || (i in x && x[i] !== y[i])) return false } return true } \
         for (var n = 0; n < 6; ++n) for (var h = -1; h < 5; ++h) for (var k = 0; k < 5; ++k) { \
           var args = []; for (var j = 0; j < k; ++j) args.push(j * 3 + 1); \
           var fast = make(n, h); var slow = new Proxy(make(n, h), {}); \
           var r1 = fast.unshift.apply(fast, args); var r2 = f.apply(slow, args); \
           if (r1 !== r2 || !same(fast, slow)) bad++ } \
         print(bad)";
    assert_eq!(lines(source), ["0"]);
}

/// A call on a plain array is still the one host step it was before the method became a
/// function: these programs end under exactly the budgets they ended under then, and not under
/// one instruction fewer. The numbers are the smallest budgets measured on the engine before
/// the change.
#[test]
fn the_plain_calls_keep_their_instruction_budget() {
    for (source, budget) in [
        (
            "var a = []; for (var i = 0; i < 100; ++i) a.unshift(i)",
            1909,
        ),
        (
            "var a = []; for (var i = 0; i < 40; ++i) a.unshift(i, -i); [].unshift()",
            898,
        ),
    ] {
        let ended = outcome(source, budget);
        assert!(ended.is_ok(), "{source}: {ended:?}");
        let short = outcome(source, budget - 1);
        assert!(
            matches!(short, Err(Error::BudgetExceeded(_))),
            "{source}: {short:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

static PROGRAMS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("{name} must be set"))
}

fn live_binaries() -> (std::ffi::OsString, std::path::PathBuf) {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    (native, std::path::Path::new(&release).join("lib"))
}

fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    file: &std::path::Path,
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    } else {
        // The corpus is one long program: give this engine the budget the tests above give it.
        command.args(["--max-instructions", "20000000"]);
    }
    command.arg(file);
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {}",
        shell.to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_array_unshift_builtin_{}_{number}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    file
}

fn compare_with_native(program: &str) -> String {
    let (native, library) = live_binaries();
    let file = program_file(program);
    let expected = run_program(&native, Some(&library), &file);
    let actual = run_program(env!("CARGO_BIN_EXE_jsc").as_ref(), None, &file);
    std::fs::remove_file(&file).expect("remove the program");
    assert_eq!(
        expected.lines().count(),
        actual.lines().count(),
        "line counts"
    );
    for (index, (want, got)) in expected.lines().zip(actual.lines()).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    expected
}

/// The recorded output is what the pinned shell prints today, so it cannot rot, and the real
/// shell prints the same.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_corpus() {
    let expected = compare_with_native(CORPUS);
    assert_eq!(expected, GOLDEN, "the recorded output is stale");
}

/// The programs whose output the tests above spell out, so those expectations are the native
/// ones.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    let output = compare_with_native(VALUES);
    assert_eq!(output.lines().collect::<Vec<_>>(), VALUES_OUT);
    let stacks = compare_with_native(STACKS);
    assert_eq!(stacks.lines().count(), 10);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "try { var f = Array.prototype.unshift; var again = { get length() { return f.call(again, 1) } }; f.call(again, 1) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
