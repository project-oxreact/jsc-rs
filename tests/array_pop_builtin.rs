// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.pop` as a function of the realm, not as a method the compiler knows by
//! name. A call that names the method, `array.pop()`, reads it from the receiver like any
//! other call, so an override on the array or on `Array.prototype`, a deletion, an accessor and a
//! proxy `get` trap are all seen, and the same function is the value of `Array.prototype.pop`
//! that script borrows with `call`, `apply`, `bind` and `Reflect.apply`, aliases, and calls on a
//! receiver that is not an array: an array-like, a primitive, an arguments object and a proxy.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`) and its
//! `length` is read and converted. An empty receiver gets its length set to 0 and answers
//! `undefined`; otherwise the last index is read with `Get`, deleted with a strict
//! `DeletePropertyOrThrow` (a non-configurable element, a frozen array and a trap that refuses
//! are a `TypeError`), and the length is set to the index, so a hole reads the inherited value
//! and a read-only length is a `TypeError` after the deletion.
//!
//! An array that nothing can observe, with a writable length and a last element that is a data
//! property, is still popped in one step by the host method, and the call costs the same
//! instructions as before. The frame tries that before the generic algorithm, so that a getter,
//! a conversion or a trap runs in the frame and an exception carries `pop@[native code]` in its
//! stack. A call across realms acts on the receiver it is given and throws the errors of the
//! realm of the function.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_SOURCE=<source dir> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_pop_builtin -- --include-ignored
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
const CORPUS: &str = include_str!("array_pop_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_pop_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, on every kind of receiver,
/// with the order of the reads and writes, the limits, proxies, the collector and the other
/// realm.
const VALUES: &str = r##"// 1. pop is a function of Array.prototype with the length and name of the engine, and it is not a constructor.
var original = Array.prototype.pop;
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'pop');
print(typeof original, original.length, original.name, d.writable, d.enumerable, d.configurable, [].pop === original);
try { new original() } catch (e) { print(e.name, e.message) }
// 2. An alias, call, apply, bind and Reflect.apply act on the receiver they are given.
var a = [1, 2, 3]; var alias = a.pop; print(alias.call(a), a.join());
print(original.apply([4, 5], []), original.bind([9, 8])(), Reflect.apply(original, [1, 2], []));
try { alias() } catch (e) { print(e.name, e.message) }
try { original.call(null) } catch (e) { print(e.name, e.message) }
// 3. An array-like loses its last index and gets its length; a primitive is boxed, and a string refuses.
var o = { length: 2, 0: 'a', 1: 'b' }; print(original.call(o), JSON.stringify(o));
var p = {}; print(original.call(p), JSON.stringify(p));
try { original.call('ab') } catch (e) { print(e.name, e.message) }
print(original.call(7), original.call(true));
// 4. A replacement, an own property and a deletion are seen by the call.
var saved = Array.prototype.pop;
Array.prototype.pop = function () { return 'replaced' }; print([1].pop(), saved.call([1, 2]));
delete Array.prototype.pop; try { [1].pop() } catch (e) { print(e.name, e.message) }
Array.prototype.pop = saved;
var own = [1, 2]; own.pop = function () { return 'own' }; print(own.pop(), saved.call(own), own.length);
// 5. Limits: a length past a safe integer and past an array length.
print(original.call({ length: 2 ** 53 + 5, 9007199254740991: 'x' }));
var big = { length: 2 ** 53 - 1, 9007199254740990: 'last' }; print(original.call(big), big.length, 9007199254740990 in big);
var huge = []; huge.length = 4294967295; print(huge.pop(), huge.length);
var wide = { length: 4294967296, 4294967295: 'w' }; print(original.call(wide), wide.length);
// 6. A frozen array, a sealed one, a length that cannot be written and an element that cannot be deleted.
var f = Object.freeze([1]); try { f.pop() } catch (e) { print(e.name, e.message) }
var fe = Object.freeze([]); try { fe.pop() } catch (e) { print(e.name, e.message) }
var w = [1, 2]; Object.defineProperty(w, 'length', { writable: false }); try { w.pop() } catch (e) { print(e.name, e.message, w.length, w[1]) }
var nc = [1, 2]; Object.defineProperty(nc, 1, { value: 'x', configurable: false }); try { nc.pop() } catch (e) { print(e.name, e.message, nc.length) }
var ne = [1, 2]; Object.preventExtensions(ne); print(ne.pop(), ne.length);
// 7. The reads and writes in order: the length, the last index, its deletion, then the length.
var log = []; var obs = new Proxy({ length: 2, 1: 'e' }, { get: function (t, k) { log.push('get ' + String(k)); return t[k] }, deleteProperty: function (t, k) { log.push('delete ' + String(k)); return delete t[k] }, set: function (t, k, v) { log.push('set ' + String(k) + ' ' + String(v)); t[k] = v; return true } });
print(original.call(obs), log.join(' | '));
var conv = { length: { valueOf: function () { log.push('valueOf'); return 2 } }, 1: 'c' }; log = []; print(original.call(conv), log.join(), conv.length);
// 8. A hole reads the inherited value, and the deletion does not touch it.
Array.prototype[1] = 'inherited'; var h = [0, , ]; print(h.pop(), h.length, Object.keys(h).join()); delete Array.prototype[1];
Object.defineProperty(Object.prototype, 1, { get: function () { return 'og' }, configurable: true }); print(original.call({ length: 2 }));
delete Object.prototype[1];
// 9. A getter that runs script, and one that throws.
var gt = [1, 2, 3]; Object.defineProperty(gt, 2, { get: function () { gt.length = 1; return 'got' }, configurable: true }); print(gt.pop(), gt.length);
var th = [1, 2]; Object.defineProperty(th, 1, { get: function () { throw new RangeError('stop') }, configurable: true }); try { th.pop() } catch (e) { print(e.name, e.message, th.length) }
// 10. A proxy sees the reads and the deletion in order, and a refusing trap is a TypeError.
try { original.call(new Proxy([1, 2], { deleteProperty: function () { return false } })) } catch (e) { print(e.name, e.message) }
// 11. A typed array has no pop, and pop of a typed array is not an array method.
print(typeof new Uint8Array(1).pop, 'pop' in Uint8Array.prototype);
try { original.call(new Uint8Array(2)) } catch (e) { print(e.name, e.message) }
// 12. The other realm: its own function, with the errors of its realm, acting on a receiver of this one.
var g = createGlobalObject(); var gp = g.Array.prototype.pop; var local = [1, 2];
print(gp !== original, gp.call(local), local.join(), gp.call(g.eval('[5, 6]')), original.call(g.eval('[7, 8]')));
try { gp.call(null) } catch (e) { print(e instanceof g.TypeError, e instanceof TypeError) }
// 13. The collector between the read and the deletion keeps what was popped.
var held = []; for (var i = 0; i < 20; ++i) held.push({ i: i }); var out = []; while (held.length) { out.push(original.call(held)); if (held.length % 5 === 0) gc() } fullGC(); print(out.length, out[0].i, out[19].i);
// 14. A plain loop of pushes and pops.
var s = []; for (var i = 0; i < 50; ++i) s.push(i); var sum = 0; while (s.length) sum += s.pop(); print(sum, s.length, s.pop());"##;

const VALUES_OUT: [&str; 35] = [
    r##"function 0 pop true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new original()')"##,
    r##"3 1,2"##,
    r##"5 8 2"##,
    r##"TypeError undefined is not an object (evaluating 'alias()')"##,
    r##"TypeError null is not an object (evaluating 'original.call(null)')"##,
    r##"b {"0":"a","length":1}"##,
    r##"undefined {"length":0}"##,
    r##"TypeError Unable to delete property."##,
    r##"undefined undefined"##,
    r##"replaced 2"##,
    r##"TypeError [1].pop is not a function. (In '[1].pop()', '[1].pop' is undefined)"##,
    r##"own 2 1"##,
    r##"undefined"##,
    r##"last 9007199254740990 false"##,
    r##"undefined 4294967294"##,
    r##"w 4294967295"##,
    r##"TypeError Unable to delete property."##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"TypeError Attempted to assign to readonly property. 2 undefined"##,
    r##"TypeError Unable to delete property. 2"##,
    r##"2 1"##,
    r##"e get length | get 1 | delete 1 | set length 1"##,
    r##"c valueOf 1"##,
    r##"inherited 1 0"##,
    r##"og"##,
    r##"got 2"##,
    r##"RangeError stop 2"##,
    r##"TypeError Unable to delete property."##,
    r##"undefined false"##,
    r##"TypeError Unable to delete property."##,
    r##"true 2 1 6 8"##,
    r##"true false"##,
    r##"20 19 0"##,
    r##"1225 0 undefined"##,
];

/// The stacks of the exceptions of conversions, accessors and traps, called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
var f = Array.prototype.pop;
function boom() { throw new RangeError('stop') }
function withLength(get, set) { var o = { length: 1, 0: 'x' }; Object.defineProperty(o, 'length', { get: get || function () { return 1 }, set: set || function () { }, configurable: true }); return o }
try { f.call(withLength(function lengthGetter() { boom() })) } catch (e) { print(frames(e)) }
try { f.call({ length: { valueOf: function lengthOf() { boom() } } }) } catch (e) { print(frames(e)) }
try { var o = { length: 1 }; Object.defineProperty(o, 0, { get: function elementGetter() { boom() }, configurable: true }); f.call(o) } catch (e) { print(frames(e)) }
try { f.call(withLength(null, function lengthSetter(v) { boom() })) } catch (e) { print(frames(e)) }
try { f.apply(new Proxy([1], { deleteProperty: function trap() { boom() } }), []) } catch (e) { print(frames(e)) }
try { var viaMethod = { pop: f }; Object.defineProperty(viaMethod, 'length', { get: function lengthGetter() { boom() } }); viaMethod.pop() } catch (e) { print(frames(e)) }
try { f.bind(withLength(function lengthGetter() { boom() }))() } catch (e) { print(frames(e)) }
try { Reflect.apply(f, withLength(function lengthGetter() { boom() }), []) } catch (e) { print(frames(e)) }
try { (function outer() { f.call(withLength(function lengthGetter() { boom() })) })() } catch (e) { print(frames(e)) }"##;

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
            r##"boom lengthGetter pop@native global code"##,
            r##"boom lengthOf pop@native global code"##,
            r##"boom elementGetter pop@native global code"##,
            r##"boom lengthSetter pop@native global code"##,
            r##"boom trap pop@native global code"##,
            r##"boom lengthGetter pop@native global code"##,
            r##"boom lengthGetter pop@native global code"##,
            r##"boom lengthGetter pop@native global code"##,
            r##"boom lengthGetter pop@native outer global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.pop; var again = { get length() { return f.call(again) } }; f.call(again)";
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
        "Array.prototype.pop.call({ get length() { for (;;) {} } })",
        "Array.prototype.pop.call({ length: { valueOf: function () { for (;;) {} } } })",
        "Array.prototype.pop.apply({ get length() { for (;;) {} } }, [])",
        "Array.prototype.pop.bind({ get length() { for (;;) {} } })()",
        "var o = { length: 1 }; Object.defineProperty(o, 0, { get: function () { for (;;) {} }, configurable: true }); Array.prototype.pop.call(o)",
        "var o = { length: 1, 0: 'x', set length(v) { for (;;) {} } }; Array.prototype.pop.call(o)",
        "var p = new Proxy([1], { deleteProperty: function () { for (;;) {} } }); p.pop()",
        "var p = new Proxy([1], { get: function () { for (;;) {} } }); p.pop()",
        "var a = [1, 2]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); a.pop()",
        "Object.defineProperty(Array.prototype, 1, { get: function () { for (;;) {} }, configurable: true }); [1, , ].pop()",
        "var a = [1]; Object.defineProperty(a, 'pop', { get: function () { for (;;) {} } }); a.pop()",
        "var a = [1]; a.pop = function () { for (;;) {} }; a.pop()",
        "Array.prototype.pop.call({ length: 2 ** 53 - 1, get 9007199254740990() { for (;;) {} } })",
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
fn the_plain_pop_and_the_generic_algorithm_agree() {
    let source = "var f = Array.prototype.pop; var bad = 0; \
         function make(n, hole) { var a = []; for (var i = 0; i < n; ++i) { if (i !== hole) a[i] = i * 10 } a.length = n; return a } \
         function same(x, y) { if (x.length !== y.length) return false; \
           for (var i = 0; i < x.length; ++i) { if ((i in x) !== (i in y) || (i in x && x[i] !== y[i])) return false } return true } \
         for (var n = 0; n < 6; ++n) for (var h = -1; h < 5; ++h) for (var k = 0; k < 4; ++k) { \
           var fast = make(n, h); var slow = new Proxy(make(n, h), {}); \
           var ok = true; for (var j = 0; j < k; ++j) { var r1 = fast.pop(); var r2 = f.call(slow); if (r1 !== r2 || !same(fast, slow)) ok = false } \
           if (!ok) bad++ } \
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
            "var a = [1, 2, 3]; for (var i = 0; i < 100; ++i) { a.push(i); a.pop() }",
            2812,
        ),
        (
            "var a = [1, 2, 3, 4, 5, 6]; for (var j = 0; j < 100; ++j) a.pop(); [].pop()",
            1724,
        ),
        (
            "class A extends Array {} var a = new A(); for (var i = 0; i < 40; ++i) a.push(i); a.pop(); var h = [1, , 3]; h.push(4); h.pop(); h.pop()",
            845,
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
        "jsc_rs_array_pop_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 9);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "try { var f = Array.prototype.pop; var again = { get length() { return f.call(again) } }; f.call(again) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
