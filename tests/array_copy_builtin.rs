// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.with` and `Array.prototype.toSpliced` as functions of the realm, not as
//! methods the compiler knows by name. A call that names one, `array.with(0, 1)`, reads it from
//! the receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same functions are the
//! values of `Array.prototype.with` and `toSpliced` that script borrows with `call`, `apply`,
//! `bind` and `Reflect.apply`, aliases, and calls on a receiver that is not an array: an
//! array-like, a primitive, an arguments object and a proxy. Typed arrays keep their own `with`.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`), its
//! `length` is read, then the arguments are converted (the index for `with`, the start and the
//! count for `toSpliced`), the index is checked against the length (`RangeError`), the length of
//! the copy is checked against 2 ** 32 - 1 (`RangeError`) and 2 ** 53 - 1 (`TypeError`), and
//! then each element is read with `Get` and stored in a new array that is never a subclass, so a
//! hole reads the inherited value and every index of the result is present.
//!
//! A plain array and number arguments are copied in one step by the host method. The frame
//! tries that first, so that a conversion, a getter or a trap runs in the frame and an exception
//! carries `with@[native code]` or `toSpliced@[native code]` in its stack. A call across realms
//! acts on the receiver it is given and throws the errors of the realm of the function.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_SOURCE=<source dir> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_copy_builtin -- --include-ignored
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
const CORPUS: &str = include_str!("array_copy_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_copy_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, on every kind of receiver,
/// with the order of the reads and writes, the limits, proxies, the collector and the other
/// realm.
const VALUES: &str = r##"// 1. with and toSpliced are functions of Array.prototype with the length and name of the engine, and neither is a constructor.
var fns = { with: Array.prototype.with, toSpliced: Array.prototype.toSpliced };
for (var k in fns) { var d = Object.getOwnPropertyDescriptor(Array.prototype, k); print(k, typeof fns[k], fns[k].length, fns[k].name, d.writable, d.enumerable, d.configurable, [][k] === fns[k]); try { new fns[k]() } catch (e) { print(e.name, e.message) } }
// 2. An alias, call, apply, bind and Reflect.apply act on the receiver they are given.
var a = [1, 2, 3]; var alias = a.with;
print(alias.call(a, 0, 'x').join(), alias.apply(a, [1, 'y']).join(), alias.bind(a, 2)('z').join(), Reflect.apply(fns.toSpliced, a, [1, 1]).join(), fns.toSpliced.bind(a, 0, 1)().join());
try { alias() } catch (e) { print(e.name, e.message) }
try { fns.with.call(null, 0, 1) } catch (e) { print(e.name, e.message) }
try { fns.toSpliced.call(undefined, 0) } catch (e) { print(e.name, e.message) }
// 3. Array-likes, strings and primitives are converted with ToObject, and the result is a new array.
var o = { length: 3, 0: 'a', 2: 'c' }; var w = fns.with.call(o, 1, 'x'); print(w.join(), Array.isArray(w), o.length, JSON.stringify(o));
print(fns.toSpliced.call(o, 1, 1, 'p', 'q').join(), fns.with.call('abc', 1, 'x').join(), fns.toSpliced.call('abc', 1).join(), fns.toSpliced.call(7, 0, 0, 'x').length, fns.toSpliced.call(true, 0).length);
// 4. A replacement, an own property and a deletion are seen by the call.
var saved = Array.prototype.with;
Array.prototype.with = function () { return 'replaced' }; print([1].with(0, 1), saved.call([1], 0, 2).join());
delete Array.prototype.with; try { [1].with(0, 1) } catch (e) { print(e.name, e.message) }
Array.prototype.with = saved;
var own = [1, 2]; own.toSpliced = function () { return 'own' }; print(own.toSpliced(0, 1), fns.toSpliced.call(own, 0, 1).join(), [1, 2].toSpliced(0, 1).join());
var acc = [1]; Object.defineProperty(acc, 'with', { get: function () { return function () { return 'accessor' } } }); print(acc.with(0, 1));
// 5. Holes and inherited values are read, so every index of the result is present.
var h = [1, , 3]; print(Object.keys(h.with(0, 'x')).join(), Object.keys(h.toSpliced(0, 0)).join(), h.toSpliced(0, 0)[1]);
Array.prototype[1] = 'inh'; print([0, , 2].with(0, 'x').join(), [0, , 2].toSpliced(2, 1).join()); delete Array.prototype[1];
// 6. The order of the reads: the length, the conversions, then the elements.
var log = []; var obs = new Proxy({ length: 3, 0: 'a', 1: 'b', 2: 'c' }, { get: function (t, k) { log.push('get ' + String(k)); return t[k] }, has: function (t, k) { log.push('has ' + String(k)); return k in t } });
print(fns.with.call(obs, { valueOf: function () { log.push('index'); return 1 } }, 'z').join(), log.join(' | '));
log = []; print(fns.toSpliced.call(obs, { valueOf: function () { log.push('start'); return 1 } }, { valueOf: function () { log.push('count'); return 1 } }, 'q').join(), log.join(' | '));
// 7. The limits: an index outside the array, a length no array has, a length past the safe integers.
try { [1, 2].with(2, 0) } catch (e) { print(e.name, e.message) }
try { [1, 2].with(-3, 0) } catch (e) { print(e.name, e.message) }
try { fns.with.call({ length: 2 ** 32 }, 0, 0) } catch (e) { print(e.name, e.message) }
try { fns.toSpliced.call({ length: 2 ** 32 }, 0, 0) } catch (e) { print(e.name, e.message) }
try { fns.toSpliced.call({ length: 2 ** 53 - 1 }, 0, 0, 1) } catch (e) { print(e.name, e.message) }
print(fns.toSpliced.call({ length: 2 ** 32 }, 0, 2 ** 32).length);
// 8. A getter that runs script, and one that throws.
var gt = [1, 2, 3]; Object.defineProperty(gt, 1, { get: function () { gt.length = 1; return 'got' }, configurable: true }); print(gt.with(0, 'x').join(), gt.length);
var th = [1, 2]; Object.defineProperty(th, 1, { get: function () { throw new RangeError('stop') }, configurable: true }); try { th.with(0, 1) } catch (e) { print(e.name, e.message) }
try { th.toSpliced(0, 0) } catch (e) { print(e.name, e.message) }
// 9. A conversion that changes the array.
var m = [1, 2, 3]; print(m.with({ valueOf: function () { m.length = 0; return 1 } }, 'z').join(), m.length);
var m2 = [1, 2, 3]; print(m2.toSpliced(1, { valueOf: function () { m2.push(4, 5); return 1 } }).join(), m2.length);
// 10. A spread, an optional call, a proxy, a typed array and a subclass.
print([1, 2, 3].with(...[1, 'x']).join(), [1, 2, 3].toSpliced?.(0, 1).join(), [1, 2, 3]?.with(0, 'y').join());
var seen = []; var px = new Proxy([1, 2, 3], { get: function (t, k, r) { seen.push(String(k)); return Reflect.get(t, k, r) } }); print(px.with(0, 'x').join(), seen.join());
print(typeof new Uint8Array(1).with, typeof new Uint8Array(1).toSpliced, new Uint8Array([1, 2, 3]).with(1, 9).join(), Uint8Array.prototype.with === Array.prototype.with);
class A extends Array { } var sub = A.from([1, 2, 3]); var sw = sub.with(0, 'x'); print(sw.join(), sw instanceof A, sub.toSpliced(0, 1) instanceof A);
// 11. The other realm: its own function, acting on a receiver of this one.
var g = createGlobalObject(); var gw = g.Array.prototype.with; var local = [1, 2, 3]; var gr = gw.call(local, 0, 'x');
print(gw !== fns.with, gr.join(), gr instanceof g.Array, gr instanceof Array, g.Array.prototype.toSpliced.call(local, 1, 1).join());
try { gw.call(null) } catch (e) { print(e instanceof g.TypeError, e instanceof TypeError) }
try { gw.call(local, 9, 0) } catch (e) { print(e instanceof g.RangeError, e instanceof RangeError) }
// 12. The collector between the reads and the stores keeps what was copied.
var held = []; for (var i = 0; i < 20; ++i) held.push({ i: i }); var out = 0; for (var i = 0; i < 20; ++i) { out += held.with(i, null).length + held.toSpliced(i, 1).length; if (i % 5 === 0) gc() } fullGC(); print(out);"##;

const VALUES_OUT: [&str; 37] = [
    r##"with function 2 with true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new fns[k]()')"##,
    r##"toSpliced function 2 toSpliced true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new fns[k]()')"##,
    r##"x,2,3 1,y,3 1,2,z 1,3 2,3"##,
    r##"TypeError Array.prototype.with requires that |this| not be null or undefined"##,
    r##"TypeError Array.prototype.with requires that |this| not be null or undefined"##,
    r##"TypeError Array.prototype.toSpliced requires that |this| not be null or undefined"##,
    r##"a,x,c true 3 {"0":"a","2":"c","length":3}"##,
    r##"a,p,q,c a,x,c a 1 0"##,
    r##"replaced 2"##,
    r##"TypeError [1].with is not a function. (In '[1].with(0, 1)', '[1].with' is undefined)"##,
    r##"own 2 2"##,
    r##"accessor"##,
    r##"0,1,2 0,1,2 undefined"##,
    r##"x,inh,2 0,inh"##,
    r##"a,z,c get length | index | get 0 | get 2"##,
    r##"a,q,c get length | start | count | get 0 | get 2"##,
    r##"RangeError Array index out of range"##,
    r##"RangeError Array index out of range"##,
    r##"RangeError Array length must be a positive integer of safe magnitude."##,
    r##"RangeError Array length must be a positive integer of safe magnitude."##,
    r##"TypeError Array length exceeds 2**53 - 1"##,
    r##"0"##,
    r##"x,got, 1"##,
    r##"RangeError stop"##,
    r##"RangeError stop"##,
    r##",z, 0"##,
    r##"1,3 5"##,
    r##"1,x,3 2,3 y,2,3"##,
    r##"x,2,3 with,length,1,2"##,
    r##"function undefined 1,9,3 false"##,
    r##"x,2,3 false false"##,
    r##"true x,2,3 true false 1,3"##,
    r##"true false"##,
    r##"true false"##,
    r##"780"##,
];

/// The stacks of the exceptions of conversions, accessors and traps, called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
var fs = { with: Array.prototype.with, toSpliced: Array.prototype.toSpliced };
function boom() { throw new RangeError('stop') }
function withLength(get) { var o = { length: 2, 0: 'x', 1: 'y' }; Object.defineProperty(o, 'length', { get: get, configurable: true }); return o }
for (var k in fs) {
  var f = fs[k];
  try { f.call(withLength(function lengthGetter() { boom() }), 0, 1) } catch (e) { print(k, frames(e)) }
  try { f.call({ length: { valueOf: function lengthOf() { boom() } } }, 0, 1) } catch (e) { print(k, frames(e)) }
  try { f.call({ length: 2 }, { valueOf: function indexOf() { boom() } }, 1) } catch (e) { print(k, frames(e)) }
  try { f.call({ length: 2 }, 0, { valueOf: function countOf() { boom() } }, 1) } catch (e) { print(k, frames(e)) }
  try { var o = { length: 2, 0: 'x' }; Object.defineProperty(o, 1, { get: function elementGetter() { boom() }, configurable: true }); f.call(o, 0, 0) } catch (e) { print(k, frames(e)) }
  try { f.apply(new Proxy([1, 2], { get: function trap() { boom() } }), [0, 0]) } catch (e) { print(k, frames(e)) }
  try { var viaMethod = {}; viaMethod[k] = f; Object.defineProperty(viaMethod, 'length', { get: function lengthGetter() { boom() } }); viaMethod[k](0, 0) } catch (e) { print(k, frames(e)) }
  try { f.bind(withLength(function lengthGetter() { boom() }))(0, 0) } catch (e) { print(k, frames(e)) }
  try { Reflect.apply(f, withLength(function lengthGetter() { boom() }), [0, 0]) } catch (e) { print(k, frames(e)) }
  try { (function outer() { f.call(withLength(function lengthGetter() { boom() }), 0, 0) })() } catch (e) { print(k, frames(e)) }
  try { var a = [1, 2]; Object.defineProperty(a, 1, { get: function elementGetter() { boom() } }); a[k](0, 0) } catch (e) { print(k, frames(e)) }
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
    assert!(expected.len() > 100, "{} lines", expected.len());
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
            r##"with boom lengthGetter with@native global code"##,
            r##"with boom lengthOf with@native global code"##,
            r##"with boom indexOf with@native global code"##,
            r##"with boom elementGetter with@native global code"##,
            r##"with boom trap with@native global code"##,
            r##"with boom lengthGetter with@native global code"##,
            r##"with boom lengthGetter with@native global code"##,
            r##"with boom lengthGetter with@native global code"##,
            r##"with boom lengthGetter with@native outer global code"##,
            r##"with boom elementGetter with@native global code"##,
            r##"toSpliced boom lengthGetter toSpliced@native global code"##,
            r##"toSpliced boom lengthOf toSpliced@native global code"##,
            r##"toSpliced boom indexOf toSpliced@native global code"##,
            r##"toSpliced boom countOf toSpliced@native global code"##,
            r##"toSpliced boom elementGetter toSpliced@native global code"##,
            r##"toSpliced boom trap toSpliced@native global code"##,
            r##"toSpliced boom lengthGetter toSpliced@native global code"##,
            r##"toSpliced boom lengthGetter toSpliced@native global code"##,
            r##"toSpliced boom lengthGetter toSpliced@native global code"##,
            r##"toSpliced boom lengthGetter toSpliced@native outer global code"##,
            r##"toSpliced boom elementGetter toSpliced@native global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.with; var again = { get length() { return f.call(again, 0, 1) } }; f.call(again, 0, 1)";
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
        "Array.prototype.with.call({ get length() { for (;;) {} } }, 0, 1)",
        "Array.prototype.toSpliced.call({ length: { valueOf: function () { for (;;) {} } } }, 0)",
        "Array.prototype.with.apply({ get length() { for (;;) {} } }, [0, 1])",
        "Array.prototype.toSpliced.bind({ get length() { for (;;) {} } }, 0)()",
        "Array.prototype.with.call({ length: 1 }, { valueOf: function () { for (;;) {} } }, 1)",
        "Array.prototype.toSpliced.call({ length: 1 }, { valueOf: function () { for (;;) {} } })",
        "Array.prototype.toSpliced.call({ length: 1 }, 0, { valueOf: function () { for (;;) {} } })",
        "var o = { length: 2 }; Object.defineProperty(o, 1, { get: function () { for (;;) {} } }); Array.prototype.with.call(o, 0, 1)",
        "var o = { length: 2 }; Object.defineProperty(o, 0, { get: function () { for (;;) {} } }); Array.prototype.toSpliced.call(o, 1, 0)",
        "var p = new Proxy([1, 2], { get: function () { for (;;) {} } }); p.with(0, 1)",
        "var p = new Proxy([1, 2], { get: function () { for (;;) {} } }); p.toSpliced(0, 1)",
        "Object.defineProperty(Array.prototype, 1, { get: function () { for (;;) {} }, configurable: true }); [1, , 3].with(0, 1)",
        "var a = [1]; Object.defineProperty(a, 'toSpliced', { get: function () { for (;;) {} } }); a.toSpliced(0)",
        "var a = [1]; a.with = function () { for (;;) {} }; a.with(0, 1)",
        "Array.prototype.with.call({ length: 100000 }, 0, 1)",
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
fn the_plain_copy_and_the_generic_algorithm_agree() {
    let source = "var W = Array.prototype.with, S = Array.prototype.toSpliced; var bad = 0; \
         function make(n, hole) { var a = []; for (var i = 0; i < n; ++i) { if (i !== hole) a[i] = i * 10 } a.length = n; return a } \
         function same(x, y) { if (x.length !== y.length) return false; \
           for (var i = 0; i < x.length; ++i) { if ((i in x) !== (i in y) || (i in x && x[i] !== y[i])) return false } return true } \
         function run(f) { try { return f() } catch (e) { return e.name + ': ' + e.message } } \
         for (var n = 0; n < 6; ++n) for (var h = -1; h < 5; ++h) { \
           for (var i = -8; i < 9; ++i) { var fast = make(n, h); var slow = new Proxy(make(n, h), {}); \
             var r1 = run(function () { return fast.with(i, 'v') }); var r2 = run(function () { return W.call(slow, i, 'v') }); \
             if (typeof r1 === 'string' ? r1 !== r2 : !same(r1, r2)) bad++ } \
           for (var s = -8; s < 9; s += 1) for (var c = -2; c < 8; c += 1) for (var k = 0; k < 3; ++k) { var fast = make(n, h); var slow = new Proxy(make(n, h), {}); \
             var items = []; for (var j = 0; j < k; ++j) items.push('i' + j); \
             var r1 = fast.toSpliced.apply(fast, [s, c].concat(items)); var r2 = S.apply(slow, [s, c].concat(items)); if (!same(r1, r2)) bad++; \
             var r3 = fast.toSpliced(s); var r4 = S.call(slow, s); if (!same(r3, r4)) bad++ } } \
         print(bad)";
    assert_eq!(lines(source), ["0"]);
}

/// A call on a plain array whose method is the original function stays inline: one host step
/// answers it once the arguments have run, and only an array that something changed in the
/// meantime calls the function. These programs end under exactly these budgets and not under one
/// instruction fewer, which is one instruction per call more than before the method became a
/// function (a loop of 60 `with` calls ended under 1334, and now ends under 1394).
#[test]
fn the_plain_calls_keep_their_instruction_budget() {
    for (source, budget) in [
        (
            "var a = [1,2,3,4,5]; for (var i = 0; i < 60; ++i) { a.with(i % 5, i); a.toSpliced(1, 2, i, i) }",
            2354,
        ),
        (
            "var a = [1,2,3,4,5]; for (var i = 0; i < 60; ++i) { a.with(i % 5, i) }",
            1394,
        ),
        (
            "var a = [1,2,3,4,5]; for (var i = 0; i < 60; ++i) { a.toSpliced(1, 2, i, i) }",
            1454,
        ),
        (
            "var a = [1,2,3,4,5]; a.toSpliced(); a.toSpliced(1); a.toSpliced(1,1); a.with(-1, 0); [].toSpliced(0,0,1); var h=[1,,3]; h.with(0,1); h.toSpliced(0,1); class A extends Array {} var b = new A(); b.push(1, 2); b.with(0, 5); b.toSpliced(0,1)",
            176,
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
        "jsc_rs_array_copy_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 21);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "try { var f = Array.prototype.with; var again = { get length() { return f.call(again, 0, 1) } }; f.call(again, 0, 1) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
