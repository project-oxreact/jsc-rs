// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.indexOf`, `lastIndexOf` and `includes` as functions of the realm, not as
//! methods the compiler knows by name. A call that names one, `array.indexOf(1)`, reads it from
//! the receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same functions are the
//! values of `Array.prototype.indexOf`, `lastIndexOf` and `includes` that script borrows with
//! `call`, `apply`, `bind` and `Reflect.apply`, aliases, and calls on a receiver that is not an
//! array: an array-like, a primitive, an arguments object and a proxy. Strings and typed arrays
//! keep their own functions.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`), its
//! `length` is read and converted, then `fromIndex`, then the elements from the start (or from
//! the end for `lastIndexOf`) with `HasProperty` and `Get` (only `Get` for `includes`, which
//! also finds `undefined` in a hole), so a getter, a conversion, an inherited index and a trap
//! are seen in that order, and a length above 2 ** 53 - 1 is clamped.
//!
//! An ordinary array with only data elements and no indexed property on its prototypes is still
//! searched by the compiler in place, and the call costs the same instructions as before. A
//! call that is not that, whatever the arguments, runs the function in a frame, so that an
//! exception carries `indexOf@[native code]`, `lastIndexOf@[native code]` or
//! `includes@[native code]` in its stack. A call across realms acts on the receiver it is given
//! and throws the errors of the realm of the function.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_SOURCE=<source dir> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_search_builtin -- --include-ignored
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
const CORPUS: &str = include_str!("array_search_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_search_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, on every kind of receiver,
/// with the order of the reads and writes, the limits, proxies, the collector and the other
/// realm.
const VALUES: &str = r##"// 1. The three searches are functions of Array.prototype with the length and name of the engine, and none is a constructor.
var fns = { indexOf: Array.prototype.indexOf, lastIndexOf: Array.prototype.lastIndexOf, includes: Array.prototype.includes };
for (var k in fns) { var d = Object.getOwnPropertyDescriptor(Array.prototype, k); print(k, typeof fns[k], fns[k].length, fns[k].name, d.writable, d.enumerable, d.configurable, [][k] === fns[k]); try { new fns[k]() } catch (e) { print(e.name, e.message) } }
// 2. An alias, call, apply, bind and Reflect.apply act on the receiver they are given.
var a = [1, 2, 3, 2]; var alias = a.indexOf;
print(alias.call(a, 2), alias.apply(a, [3]), alias.bind(a, 1)(), Reflect.apply(fns.lastIndexOf, a, [2]), fns.includes.call(a, 3), fns.includes.bind(a)(9));
try { alias() } catch (e) { print(e.name, e.message) }
try { fns.includes.call(null, 1) } catch (e) { print(e.name, e.message) }
try { fns.lastIndexOf.call(undefined, 1) } catch (e) { print(e.name, e.message) }
// 3. Array-likes, strings and primitives are converted with ToObject.
var o = { length: 3, 0: 'a', 2: 'c' }; print(fns.indexOf.call(o, 'c'), fns.lastIndexOf.call(o, 'a'), fns.includes.call(o, undefined), fns.includes.call(o, 'zz'));
print(fns.indexOf.call('abca', 'a', 1), fns.lastIndexOf.call('abca', 'a'), fns.includes.call('abc', 'b'), fns.indexOf.call(7, 1), fns.includes.call(true, 1));
print(fns.indexOf.call({}, 1), fns.includes.call({ length: -5 }, 1), fns.lastIndexOf.call({ length: 'x' }, 1));
// 4. A replacement, an own property and a deletion are seen by the call.
var saved = Array.prototype.includes;
Array.prototype.includes = function () { return 'replaced' }; print([1].includes(1), saved.call([1], 1));
delete Array.prototype.includes; try { [1].includes(1) } catch (e) { print(e.name, e.message) }
try { [1].includes(1, 0) } catch (e) { print(e.name, e.message) }
Array.prototype.includes = saved;
var own = [1, 2]; own.indexOf = function () { return 'own' }; print(own.indexOf(1), fns.indexOf.call(own, 2), [1, 2].indexOf(2));
var acc = [1]; Object.defineProperty(acc, 'lastIndexOf', { get: function () { return function () { return 'accessor' } } }); print(acc.lastIndexOf(1), acc.lastIndexOf(1, 0));
// 5. Holes: includes finds undefined in a hole, the others skip it; the inherited value is the one found.
var h = [1, , 3]; print(h.indexOf(undefined), h.lastIndexOf(undefined), h.includes(undefined), h.includes(2));
Array.prototype[1] = 'inh'; print(h.indexOf('inh'), h.lastIndexOf('inh'), h.includes('inh'), h.includes(undefined)); delete Array.prototype[1];
// 6. Same-value-zero and strict equality.
var z = [NaN, 0, -0]; print(z.indexOf(NaN), z.includes(NaN), z.lastIndexOf(NaN), z.indexOf(-0), z.includes(-0), z.lastIndexOf(0));
// 7. The order of the reads: the length, then fromIndex, then the elements.
var log = []; var obs = new Proxy({ length: 3, 0: 'a', 1: 'b', 2: 'c' }, { get: function (t, k) { log.push('get ' + String(k)); return t[k] }, has: function (t, k) { log.push('has ' + String(k)); return k in t } });
print(fns.indexOf.call(obs, 'b', { valueOf: function () { log.push('from'); return 0 } }), log.join(' | '));
log = []; print(fns.lastIndexOf.call(obs, 'a', { valueOf: function () { log.push('from'); return 2 } }), log.join(' | '));
log = []; print(fns.includes.call(obs, 'b', { valueOf: function () { log.push('from'); return 0 } }), log.join(' | '));
// 8. A getter that runs script, and one that throws.
var gt = [1, 2, 3]; Object.defineProperty(gt, 1, { get: function () { gt.length = 1; return 'got' }, configurable: true }); print(gt.indexOf('got'), gt.includes(undefined), gt.length);
var th = [1, 2]; Object.defineProperty(th, 1, { get: function () { throw new RangeError('stop') }, configurable: true }); try { th.indexOf(2) } catch (e) { print(e.name, e.message) }
try { th.includes(9) } catch (e) { print(e.name, e.message) }
// 9. A conversion that changes the array.
var m = [1, 2, 3]; print(m.indexOf(3, { valueOf: function () { m.length = 0; return 0 } }), m.length);
var m2 = [1, 2, 3]; print(m2.includes(undefined, { valueOf: function () { m2.length = 5; return 0 } }), m2.length);
// 10. A spread, an optional call and a call in a chain.
print([1, 2, 3].indexOf(...[2]), [1, 2, 3].includes?.(3), [1, 2, 3]?.lastIndexOf(1), [].indexOf?.call([5], 5));
var none = {}; print(none.indexOf?.(1), none?.includes?.(1));
// 11. A typed array has its own functions, and a string its own.
print(new Uint8Array([1, 2, 3]).indexOf(2), new Uint8Array([1, 2, 3]).includes(3), new Uint8Array([1, 2, 3, 2]).lastIndexOf(2), 'abc'.indexOf('c'), 'abc'.includes('b'), 'abcb'.lastIndexOf('b'));
print(Uint8Array.prototype.indexOf === Array.prototype.indexOf, String.prototype.indexOf === Array.prototype.indexOf);
// 12. A proxy of an array reads the function through its get trap.
var seen = []; var px = new Proxy([1, 2, 3], { get: function (t, k, r) { seen.push(String(k)); return Reflect.get(t, k, r) } });
print(px.indexOf(2), px.includes(3), seen.join());
// 13. The other realm: its own function, acting on a receiver of this one.
var g = createGlobalObject(); var gi = g.Array.prototype.indexOf; var local = [1, 2, 3];
print(gi !== fns.indexOf, gi.call(local, 3), g.Array.prototype.includes.call(local, 2), fns.lastIndexOf.call(g.eval('[5, 6, 5]'), 5));
try { gi.call(null) } catch (e) { print(e instanceof g.TypeError, e instanceof TypeError) }
// 14. Subclasses and the collector.
class A extends Array { } var sub = A.from([1, 2, 3]); print(sub.indexOf(2), sub.includes(3), sub.lastIndexOf(1));
var held = []; for (var i = 0; i < 20; ++i) held.push({ i: i }); var out = 0; for (var i = 0; i < 20; ++i) { out += held.indexOf(held[i]); if (i % 5 === 0) gc() } fullGC(); print(out);"##;

const VALUES_OUT: [&str; 38] = [
    r##"indexOf function 1 indexOf true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new fns[k]()')"##,
    r##"lastIndexOf function 1 lastIndexOf true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new fns[k]()')"##,
    r##"includes function 1 includes true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new fns[k]()')"##,
    r##"1 2 0 3 true false"##,
    r##"TypeError undefined is not an object (evaluating 'alias()')"##,
    r##"TypeError Array.prototype.includes requires that |this| not be null or undefined"##,
    r##"TypeError undefined is not an object (evaluating 'fns.lastIndexOf.call(undefined, 1)')"##,
    r##"2 0 true false"##,
    r##"3 3 true -1 false"##,
    r##"-1 false -1"##,
    r##"replaced true"##,
    r##"TypeError [1].includes is not a function. (In '[1].includes(1)', '[1].includes' is undefined)"##,
    r##"TypeError [1].includes is not a function. (In '[1].includes(1, 0)', '[1].includes' is undefined)"##,
    r##"own 1 1"##,
    r##"accessor accessor"##,
    r##"-1 -1 true false"##,
    r##"1 1 true false"##,
    r##"-1 true -1 1 true 2"##,
    r##"1 get length | from | has 0 | get 0 | has 1 | get 1"##,
    r##"0 get length | from | has 2 | get 2 | has 1 | get 1 | has 0 | get 0"##,
    r##"true get length | from | get 0 | get 1"##,
    r##"1 false 1"##,
    r##"RangeError stop"##,
    r##"RangeError stop"##,
    r##"-1 0"##,
    r##"false 5"##,
    r##"1 true 0 0"##,
    r##"undefined undefined"##,
    r##"1 true 3 2 true 3"##,
    r##"false false"##,
    r##"1 true indexOf,length,0,1,includes,length,0,1,2"##,
    r##"true 2 true 2"##,
    r##"true false"##,
    r##"1 true 0"##,
    r##"190"##,
];

/// The stacks of the exceptions of conversions, accessors and traps, called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
var fs = { indexOf: Array.prototype.indexOf, lastIndexOf: Array.prototype.lastIndexOf, includes: Array.prototype.includes };
function boom() { throw new RangeError('stop') }
function withLength(get) { var o = { length: 2, 0: 'x', 1: 'y' }; Object.defineProperty(o, 'length', { get: get, configurable: true }); return o }
for (var k in fs) {
  var f = fs[k];
  try { f.call(withLength(function lengthGetter() { boom() }), 'x') } catch (e) { print(k, frames(e)) }
  try { f.call({ length: { valueOf: function lengthOf() { boom() } } }, 'x') } catch (e) { print(k, frames(e)) }
  try { f.call({ length: 2 }, 'x', { valueOf: function fromOf() { boom() } }) } catch (e) { print(k, frames(e)) }
  try { var o = { length: 2, 0: 'x' }; Object.defineProperty(o, 1, { get: function elementGetter() { boom() }, configurable: true }); f.call(o, 'zz') } catch (e) { print(k, frames(e)) }
  try { f.apply(new Proxy([1, 2], { get: function trap() { boom() } }), [1]) } catch (e) { print(k, frames(e)) }
  try { var viaMethod = {}; viaMethod[k] = f; Object.defineProperty(viaMethod, 'length', { get: function lengthGetter() { boom() } }); viaMethod[k](1) } catch (e) { print(k, frames(e)) }
  try { f.bind(withLength(function lengthGetter() { boom() }))(1) } catch (e) { print(k, frames(e)) }
  try { Reflect.apply(f, withLength(function lengthGetter() { boom() }), [1]) } catch (e) { print(k, frames(e)) }
  try { (function outer() { f.call(withLength(function lengthGetter() { boom() }), 1) })() } catch (e) { print(k, frames(e)) }
  try { var a = [1, 2]; Object.defineProperty(a, 1, { get: function elementGetter() { boom() } }); a[k](5) } catch (e) { print(k, frames(e)) }
}"##;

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
            r##"indexOf boom lengthGetter indexOf@native global code"##,
            r##"indexOf boom lengthOf indexOf@native global code"##,
            r##"indexOf boom fromOf indexOf@native global code"##,
            r##"indexOf boom elementGetter indexOf@native global code"##,
            r##"indexOf boom trap indexOf@native global code"##,
            r##"indexOf boom lengthGetter indexOf@native global code"##,
            r##"indexOf boom lengthGetter indexOf@native global code"##,
            r##"indexOf boom lengthGetter indexOf@native global code"##,
            r##"indexOf boom lengthGetter indexOf@native outer global code"##,
            r##"indexOf boom elementGetter indexOf@native global code"##,
            r##"lastIndexOf boom lengthGetter lastIndexOf@native global code"##,
            r##"lastIndexOf boom lengthOf lastIndexOf@native global code"##,
            r##"lastIndexOf boom fromOf lastIndexOf@native global code"##,
            r##"lastIndexOf boom elementGetter lastIndexOf@native global code"##,
            r##"lastIndexOf boom trap lastIndexOf@native global code"##,
            r##"lastIndexOf boom lengthGetter lastIndexOf@native global code"##,
            r##"lastIndexOf boom lengthGetter lastIndexOf@native global code"##,
            r##"lastIndexOf boom lengthGetter lastIndexOf@native global code"##,
            r##"lastIndexOf boom lengthGetter lastIndexOf@native outer global code"##,
            r##"lastIndexOf boom elementGetter lastIndexOf@native global code"##,
            r##"includes boom lengthGetter includes@native global code"##,
            r##"includes boom lengthOf includes@native global code"##,
            r##"includes boom fromOf includes@native global code"##,
            r##"includes boom elementGetter includes@native global code"##,
            r##"includes boom trap includes@native global code"##,
            r##"includes boom lengthGetter includes@native global code"##,
            r##"includes boom lengthGetter includes@native global code"##,
            r##"includes boom lengthGetter includes@native global code"##,
            r##"includes boom lengthGetter includes@native outer global code"##,
            r##"includes boom elementGetter includes@native global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.indexOf; var again = { get length() { return f.call(again, 1) } }; f.call(again, 1)";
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
        "Array.prototype.indexOf.call({ get length() { for (;;) {} } }, 1)",
        "Array.prototype.lastIndexOf.call({ length: { valueOf: function () { for (;;) {} } } }, 1)",
        "Array.prototype.includes.apply({ get length() { for (;;) {} } }, [1])",
        "Array.prototype.includes.bind({ get length() { for (;;) {} } }, 1)()",
        "Array.prototype.indexOf.call({ length: 1 }, 1, { valueOf: function () { for (;;) {} } })",
        "var o = { length: 2 }; Object.defineProperty(o, 1, { get: function () { for (;;) {} } }); Array.prototype.indexOf.call(o, 9)",
        "var o = { length: 2 }; Object.defineProperty(o, 0, { get: function () { for (;;) {} } }); Array.prototype.lastIndexOf.call(o, 9)",
        "var o = { length: 2 }; Object.defineProperty(o, 0, { get: function () { for (;;) {} } }); Array.prototype.includes.call(o, 9)",
        "var p = new Proxy([1, 2], { get: function () { for (;;) {} } }); p.includes(2)",
        "var p = new Proxy([1, 2], { has: function () { for (;;) {} } }); p.indexOf(2)",
        "Object.defineProperty(Array.prototype, 1, { get: function () { for (;;) {} }, configurable: true }); [1, , 3].indexOf(9)",
        "var a = [1]; Object.defineProperty(a, 'includes', { get: function () { for (;;) {} } }); a.includes(2)",
        "var a = [1]; a.lastIndexOf = function () { for (;;) {} }; a.lastIndexOf(2)",
        "Array.prototype.includes.call({ length: 9007199254740991 }, 1)",
        "Array.prototype.indexOf.call({ length: 100000000 }, 1)",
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
fn the_plain_search_and_the_generic_algorithm_agree() {
    let source = "var fns = [Array.prototype.indexOf, Array.prototype.lastIndexOf, Array.prototype.includes]; var names = ['indexOf', 'lastIndexOf', 'includes']; var bad = 0; \
         function make(n, hole) { var a = []; for (var i = 0; i < n; ++i) { if (i !== hole) a[i] = i % 3 } a.length = n; return a } \
         for (var m = 0; m < 3; ++m) for (var n = 0; n < 7; ++n) for (var h = -1; h < 6; ++h) for (var v = -1; v < 4; ++v) for (var from = -8; from < 9; ++from) { \
           var fast = make(n, h); var slow = new Proxy(make(n, h), {}); var value = v < 0 ? undefined : v; \
           var r1 = fast[names[m]](value, from); var r2 = fns[m].call(slow, value, from); var r3 = fast[names[m]](value); var r4 = fns[m].call(slow, value); \
           if (r1 !== r2 || r3 !== r4) bad++ } \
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
            "var a = []; for (var i = 0; i < 100; ++i) a.push(i); var c = 0; for (var i = 0; i < 100; ++i) c += a.indexOf(i)",
            5115,
        ),
        (
            "var a = [1, 2, 3, 4, 5]; for (var i = 0; i < 80; ++i) { a.includes(i % 7); a.lastIndexOf(i % 5) }",
            3854,
        ),
        (
            "var h = [1, , 3]; h.indexOf(3); h.includes(undefined); h.lastIndexOf(1); [].indexOf(1); [].includes(1); class A extends Array {} var b = new A(); b.push(1, 2); b.indexOf(2); 'abc'.indexOf('b'); 'abc'.includes('c')",
            218,
        ),
        (
            "var a = [1, 2, 3, 4, 5]; for (var i = 0; i < 60; ++i) { a.indexOf(i % 6, 1); a.includes(i % 6, -2); a.lastIndexOf(i % 6, 3) }",
            4874,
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
        "jsc_rs_array_search_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 30);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "try { var f = Array.prototype.indexOf; var again = { get length() { return f.call(again, 1) } }; f.call(again, 1) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
