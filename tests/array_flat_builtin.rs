// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.flat` and `Array.prototype.flatMap` as functions of the realm, not as
//! methods the compiler knows by name. A call that names one, `array.flat()`, reads it from the
//! receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same functions are the
//! values of `Array.prototype.flat` and `flatMap` that script borrows with `call`, `apply`,
//! `bind` and `Reflect.apply`, aliases, and calls on a receiver that is not an array: an
//! array-like, a primitive, an arguments object and a proxy. A typed array, a string and an
//! ordinary object have neither method.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`) and its
//! `length` is read. `flat` then converts the depth (`undefined` is one, a negative number is
//! zero), and `flatMap` checks that the callback can be called. The result is made by
//! `ArraySpeciesCreate`, and every index that is present (`HasProperty`, then `Get`, so a hole is
//! skipped and an inherited value is read) is stored with `CreateDataPropertyOrThrow`, or, for an
//! array (a proxy of one too) while the depth lasts, flattened by the same function, one level
//! deeper in the stack. A cycle with an unbounded depth ends in the stack limit, as it does
//! natively, and an index past 2 ** 53 - 1 is a `TypeError`.
//!
//! A plain array and a depth that is a number or left out are flattened in one step by the host
//! method, and a plain array that `flatMap`'s callback returns is appended in one step. The
//! frames try that first, so that a conversion, a getter or a trap runs in the frame and an
//! exception carries `flat@[native code]` in its stack (`flatMap` shows it only for what comes
//! before its loop, as the pinned engine, which ends in a tail call, does). A call across
//! realms acts on the receiver it is given and throws the errors of the realm of the function.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_SOURCE=<source dir> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_flat_builtin -- --include-ignored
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
const CORPUS: &str = include_str!("array_flat_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_flat_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, on every kind of receiver,
/// with the order of the reads and writes, the limits, proxies, the collector and the other
/// realm.
const VALUES: &str = r##"// 1. flat and flatMap are functions of Array.prototype with the length and name of the engine, and neither is a constructor.
var fns = { flat: Array.prototype.flat, flatMap: Array.prototype.flatMap };
for (var k in fns) { var d = Object.getOwnPropertyDescriptor(Array.prototype, k); print(k, typeof fns[k], fns[k].length, fns[k].name, d.writable, d.enumerable, d.configurable, [][k] === fns[k], fns[k].hasOwnProperty('prototype')); try { new fns[k]() } catch (e) { print(e.name, e.message) } }
// 2. An alias, call, apply, bind and Reflect.apply act on the receiver they are given.
var a = [1, [2, [3]]]; var alias = a.flat;
print(alias.call(a).join('|'), alias.apply(a, [Infinity]).join('|'), alias.bind(a, 0)().length, Reflect.apply(fns.flatMap, a, [function (x) { return [x] }]).length, fns.flatMap.bind(a, function (x) { return x })().length);
try { alias() } catch (e) { print(e.name, e.message) }
try { fns.flat.call(null) } catch (e) { print(e.name, e.message) }
try { fns.flatMap.call(undefined, function () {}) } catch (e) { print(e.name, e.message) }
// 3. Array-likes, strings and primitives are converted with ToObject, and the result is a new array.
var o = { length: 3, 0: [1], 2: 'c' }; var w = fns.flat.call(o); print(w.join(), Array.isArray(w), o.length, JSON.stringify(o));
print(fns.flatMap.call('ab', function (c) { return [c, c] }).join(), fns.flat.call('abc').join(), fns.flat.call(7).length, fns.flatMap.call(true, function (x) { return x }).length);
// 4. A replacement, an own property and a deletion are seen by the call.
var saved = Array.prototype.flat;
Array.prototype.flat = function () { return 'replaced' }; print([[1]].flat(), saved.call([[1]]).join());
delete Array.prototype.flat; try { [[1]].flat() } catch (e) { print(e.name, e.message) }
Array.prototype.flat = saved;
var own = [[1], 2]; own.flatMap = function () { return 'own' }; print(own.flatMap(function (x) { return x }), fns.flatMap.call(own, function (x) { return x }).join(), [[1], 2].flatMap(function (x) { return x }).join());
var acc = [1]; Object.defineProperty(acc, 'flat', { get: function () { return function () { return 'accessor' } } }); print(acc.flat());
// 5. Holes and inherited values: a hole is skipped, an inherited index is read.
var h = [1, , [3, , 4]]; print(h.flat().length, Object.keys(h.flat()).join(), h.flat(Infinity).join());
Array.prototype[1] = ['inh']; print([0, , 2].flat().join(), [0, , 2].flatMap(function (x) { return [x] }).join()); delete Array.prototype[1];
// 6. The order of the reads: the length, the depth, the species, then the elements (a proxy shows has and get).
var log = []; var obs = new Proxy({ length: 2, 0: [1], 1: 2 }, { get: function (t, k) { log.push('get ' + String(k)); return t[k] }, has: function (t, k) { log.push('has ' + String(k)); return k in t } });
print(fns.flat.call(obs, { valueOf: function () { log.push('depth'); return 1 } }).join(), log.join(' | '));
log = []; print(fns.flatMap.call(obs, function (x) { log.push('cb'); return [x] }).length, log.join(' | '));
// 7. The depth: undefined is one, other values are converted with ToIntegerOrInfinity, and a negative one is zero.
var deep = [1, [2, [3, [4]]]]; var depths = [undefined, 0, 1, 2, -1, NaN, Infinity, '2', 1.9, null, true]; print(depths.map(function (d) { return fns.flat.call(deep, d).length }).join());
try { fns.flat.call(deep, Symbol()) } catch (e) { print(e.name) } try { fns.flat.call(deep, 1n) } catch (e) { print(e.name) }
// 8. A cycle: a depth that stops is fine, a depth that does not is a stack overflow, never a hang.
var cyc = [1]; cyc.push(cyc); print(cyc.flat(3).length); try { cyc.flat(Infinity) } catch (e) { print(e.name, e.message) }
var nest = [0]; for (var i = 0; i < 300; ++i) nest = [nest]; print(nest.flat(Infinity).length);
// 9. A getter that runs script, and one that throws.
var gt = [[1], [2], [3]]; Object.defineProperty(gt, 1, { get: function () { gt.length = 1; return ['got'] }, configurable: true }); print(gt.flat().join(), gt.length);
var th = [1, 2]; Object.defineProperty(th, 1, { get: function () { throw new RangeError('stop') }, configurable: true }); try { th.flat() } catch (e) { print(e.name, e.message) }
try { th.flatMap(function (x) { return x }) } catch (e) { print(e.name, e.message) }
// 10. The callback of flatMap: this, the arguments, a throw, a change of the array, a result that is not an array.
var self = { k: 'K' }; print([1, 2].flatMap(function (x, i, arr) { return [this.k, i, arr.length] }, self).join());
try { [1].flatMap(function () { throw new RangeError('cb') }) } catch (e) { print(e.name, e.message) }
var grow = [1, 2]; print(grow.flatMap(function (x, i) { if (i === 0) grow.push(9); return x }).join());
var shrink = [1, 2, 3]; print(shrink.flatMap(function (x, i) { if (i === 0) delete shrink[1]; return [x] }).join());
print([1, 2].flatMap(function (x) { return { length: 1, 0: x } }).length, [1].flatMap(function () { return new Proxy([7, 8], {}) }).join());
for (var bad of [1, 'f', {}, null, undefined, Symbol()]) { try { [1].flatMap(bad) } catch (e) { print(e.name, e.message) } }
// 11. The species of the result.
class A extends Array { } var sub = A.from([[1], [2]]); print(sub.flat() instanceof A, sub.flatMap(function (x) { return x }) instanceof A);
var called = []; var sp = [1, [2]]; sp.constructor = { [Symbol.species]: function (n) { called.push(n); return [] } }; print(sp.flat().join(), called.join());
var lenOnly = []; var sp2 = [1, [2]]; sp2.constructor = { [Symbol.species]: function () { return { set length(v) { lenOnly.push(v) } } } }; var r2 = sp2.flat(); print(Object.keys(r2).join(), lenOnly.length);
sp2.constructor = { [Symbol.species]: function () { return Object.freeze([]) } }; try { sp2.flat() } catch (e) { print(e.name) }
// 12. A proxy of an array is flattened through its traps; a revoked one throws.
print([new Proxy([1, 2], {}), 3].flat().join(), fns.flat.call(new Proxy([[1], [2]], {})).join());
var rv = Proxy.revocable([1], {}); rv.revoke(); try { [rv.proxy].flat() } catch (e) { print(e.name) }
// 13. Typed arrays, strings and objects have no flat.
print(typeof new Uint8Array(1).flat, typeof 'a'.flat, typeof ({}).flatMap, fns.flat.call(new Uint8Array([1, 2])).join());
// 14. The other realm: its own function, acting on a receiver of this one.
var g = createGlobalObject(); var gf = g.Array.prototype.flat; var local = [1, [2]]; var gr = gf.call(local);
print(gf !== fns.flat, gr.join(), gr instanceof g.Array, gr instanceof Array);
try { gf.call(null) } catch (e) { print(e instanceof g.TypeError, e instanceof TypeError) }
try { g.Array.prototype.flatMap.call(local, 1) } catch (e) { print(e instanceof g.TypeError, e instanceof TypeError) }
// 15. The collector between the reads and the stores keeps what was copied.
var held = []; for (var i = 0; i < 20; ++i) held.push([{ i: i }]); var out = 0; for (var i = 0; i < 20; ++i) { out += held.flat().length + held.flatMap(function (x) { return x }).length; if (i % 5 === 0) gc() } fullGC(); print(out);"##;

const VALUES_OUT: [&str; 49] = [
    r##"flat function 0 flat true false true true false"##,
    r##"TypeError function is not a constructor (evaluating 'new fns[k]()')"##,
    r##"flatMap function 1 flatMap true false true true false"##,
    r##"TypeError function is not a constructor (evaluating 'new fns[k]()')"##,
    r##"1|2|3 1|2|3 2 2 3"##,
    r##"TypeError Array.prototype.flat requires that |this| not be null or undefined"##,
    r##"TypeError Array.prototype.flat requires that |this| not be null or undefined"##,
    r##"TypeError Array.prototype.flatMap requires that |this| not be null or undefined"##,
    r##"1,c true 3 {"0":[1],"2":"c","length":3}"##,
    r##"a,a,b,b a,b,c 0 0"##,
    r##"replaced 1"##,
    r##"TypeError [[1]].flat is not a function. (In '[[1]].flat()', '[[1]].flat' is undefined)"##,
    r##"own 1,2 1,2"##,
    r##"accessor"##,
    r##"3 0,1,2 1,3,4"##,
    r##"0,inh,2 0,inh,2"##,
    r##"1,2 get length | depth | has 0 | get 0 | has 1 | get 1"##,
    r##"2 get length | has 0 | get 0 | cb | has 1 | get 1 | cb"##,
    r##"3,2,3,4,2,2,4,4,3,2,3"##,
    r##"TypeError"##,
    r##"TypeError"##,
    r##"5"##,
    r##"RangeError Maximum call stack size exceeded."##,
    r##"1"##,
    r##"1,got 1"##,
    r##"RangeError stop"##,
    r##"RangeError stop"##,
    r##"K,0,2,K,1,2"##,
    r##"RangeError cb"##,
    r##"1,2"##,
    r##"1,3"##,
    r##"2 7,8"##,
    r##"TypeError Array.prototype.flatMap callback must be a function"##,
    r##"TypeError Array.prototype.flatMap callback must be a function"##,
    r##"TypeError Array.prototype.flatMap callback must be a function"##,
    r##"TypeError Array.prototype.flatMap callback must be a function"##,
    r##"TypeError Array.prototype.flatMap callback must be a function"##,
    r##"TypeError Array.prototype.flatMap callback must be a function"##,
    r##"true true"##,
    r##"1,2 0"##,
    r##"0,1,length 0"##,
    r##"TypeError"##,
    r##"1,2,3 1,2"##,
    r##"TypeError"##,
    r##"undefined undefined undefined 1,2"##,
    r##"true 1,2 true false"##,
    r##"true false"##,
    r##"true false"##,
    r##"800"##,
];

/// The stacks of the exceptions of conversions, accessors and traps, called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
var fs = { flat: Array.prototype.flat, flatMap: Array.prototype.flatMap };
function boom() { throw new RangeError('stop') }
function withLength(get) { var o = { length: 2, 0: [1], 1: 'y' }; Object.defineProperty(o, 'length', { get: get, configurable: true }); return o }
function id(x) { return x }
for (var k in fs) {
  var f = fs[k];
  try { f.call(withLength(function lengthGetter() { boom() }), id) } catch (e) { print(k, frames(e)) }
  try { f.call({ length: { valueOf: function lengthOf() { boom() } } }, id) } catch (e) { print(k, frames(e)) }
  try { var o = { length: 2, 0: [1] }; Object.defineProperty(o, 1, { get: function elementGetter() { boom() }, configurable: true }); f.call(o, id) } catch (e) { print(k, frames(e)) }
  try { f.apply(new Proxy([[1], 2], { get: function trap() { boom() } }), [id]) } catch (e) { print(k, frames(e)) }
  try { var viaMethod = {}; viaMethod[k] = f; Object.defineProperty(viaMethod, 'length', { get: function lengthGetter() { boom() } }); viaMethod[k](id) } catch (e) { print(k, frames(e)) }
  try { f.bind(withLength(function lengthGetter() { boom() }))(id) } catch (e) { print(k, frames(e)) }
  try { Reflect.apply(f, withLength(function lengthGetter() { boom() }), [id]) } catch (e) { print(k, frames(e)) }
  try { (function outer() { f.call(withLength(function lengthGetter() { boom() }), id) })() } catch (e) { print(k, frames(e)) }
  try { var a = [[1], 2]; Object.defineProperty(a, 1, { get: function elementGetter() { boom() } }); a[k](id) } catch (e) { print(k, frames(e)) }
}
try { [[1], [[2]]].flat.call({ length: 1, 0: [{ get length() { boom() } }] }, 2) } catch (e) { print('flat', frames(e)) }
try { [1].flatMap(function cb() { boom() }) } catch (e) { print('flatMap', frames(e)) }
try { [1].flatMap(function cb() { return { get length() { boom() } } }) } catch (e) { print('flatMap', frames(e)) }
try { [1].flatMap(function cb() { return new Proxy([1], { get: function trap() { boom() } }) }) } catch (e) { print('flatMap', frames(e)) }
try { var sp = [1]; sp.constructor = {}; Object.defineProperty(sp.constructor, Symbol.species, { get: function speciesGetter() { boom() } }); sp.flat() } catch (e) { print('flat', frames(e)) }
try { var d = [[1]]; d.flat({ valueOf: function depthOf() { boom() } }) } catch (e) { print('flat', frames(e)) }
try { var n = [1, [2]]; Object.defineProperty(n, 1, { get: function elementGetter() { boom() } }); n.flat(2) } catch (e) { print('flat', frames(e)) }"##;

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
            r##"flat boom lengthGetter flat@native global code"##,
            r##"flat boom lengthOf flat@native global code"##,
            r##"flat boom elementGetter flat@native global code"##,
            r##"flat boom trap flat@native global code"##,
            r##"flat boom lengthGetter flat@native global code"##,
            r##"flat boom lengthGetter flat@native global code"##,
            r##"flat boom lengthGetter flat@native global code"##,
            r##"flat boom lengthGetter flat@native outer global code"##,
            r##"flat boom elementGetter flat@native global code"##,
            r##"flatMap boom lengthGetter flatMap@native global code"##,
            r##"flatMap boom lengthOf flatMap@native global code"##,
            r##"flatMap boom elementGetter global code"##,
            r##"flatMap boom trap flatMap@native global code"##,
            r##"flatMap boom lengthGetter flatMap@native global code"##,
            r##"flatMap boom lengthGetter flatMap@native global code"##,
            r##"flatMap boom lengthGetter flatMap@native global code"##,
            r##"flatMap boom lengthGetter flatMap@native outer global code"##,
            r##"flatMap boom elementGetter global code"##,
            r##"flatMap boom cb global code"##,
            r##"flatMap boom trap global code"##,
            r##"flat boom speciesGetter flat@native global code"##,
            r##"flat boom depthOf flat@native global code"##,
            r##"flat boom elementGetter flat@native global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.flat; var again = { get length() { return f.call(again) } }; f.call(again)";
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
        "Array.prototype.flat.call({ get length() { for (;;) {} } })",
        "Array.prototype.flatMap.call({ get length() { for (;;) {} } }, function () {})",
        "Array.prototype.flat.call({ length: { valueOf: function () { for (;;) {} } } })",
        "Array.prototype.flat.apply({ get length() { for (;;) {} } }, [])",
        "Array.prototype.flat.bind({ get length() { for (;;) {} } })()",
        "Array.prototype.flat.call({ length: 1 }, { valueOf: function () { for (;;) {} } })",
        "var o = { length: 2 }; Object.defineProperty(o, 1, { get: function () { for (;;) {} } }); Array.prototype.flat.call(o)",
        "var o = { length: 2 }; Object.defineProperty(o, 0, { get: function () { for (;;) {} } }); Array.prototype.flatMap.call(o, function () {})",
        "var p = new Proxy([1, 2], { get: function () { for (;;) {} } }); p.flat()",
        "var p = new Proxy([1, 2], { has: function () { for (;;) {} } }); p.flatMap(function () {})",
        "Object.defineProperty(Array.prototype, 1, { get: function () { for (;;) {} }, configurable: true }); [1, , 3].flat()",
        "var a = [1]; Object.defineProperty(a, 'flat', { get: function () { for (;;) {} } }); a.flat()",
        "var a = [1]; a.flatMap = function () { for (;;) {} }; a.flatMap(function () {})",
        "[1].flatMap(function () { for (;;) {} })",
        "[1].flatMap(function () { return new Proxy([1], { get: function () { for (;;) {} } }) })",
        "[[1]].flat({ valueOf: function () { for (;;) {} } })",
        "var a = [1]; a.constructor = { get [Symbol.species]() { for (;;) {} } }; a.flat()",
        "Array.prototype.flat.call({ length: 100000 })",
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
fn the_plain_flat_and_the_generic_algorithm_agree() {
    let source = "var F = Array.prototype.flat, M = Array.prototype.flatMap; var bad = 0; \
         function make(n, hole, nest) { var a = []; for (var i = 0; i < n; ++i) { if (i !== hole) a[i] = nest && i % 2 ? [i, [i * 10, , i * 100]] : i * 10 } a.length = n; return a } \
         function same(x, y) { if (x.length !== y.length) return false; \
           for (var i = 0; i < x.length; ++i) { if ((i in x) !== (i in y)) return false; \
             if (i in x && x[i] !== y[i] && !(Array.isArray(x[i]) && Array.isArray(y[i]) && same(x[i], y[i]))) return false } return true } \
         function run(f) { try { return f() } catch (e) { return e.name + ': ' + e.message } } \
         var depths = [undefined, 0, 1, 2, 3, -1, NaN, Infinity, 1.5, '2']; \
         for (var n = 0; n < 7; ++n) for (var h = -1; h < 6; ++h) for (var nest = 0; nest < 2; ++nest) { \
           for (var d = 0; d < depths.length; ++d) { var fast = make(n, h, nest); var slow = new Proxy(make(n, h, nest), {}); \
             var r1 = run(function () { return fast.flat(depths[d]) }); var r2 = run(function () { return F.call(slow, depths[d]) }); \
             if (typeof r1 === 'string' ? r1 !== r2 : !same(r1, r2)) bad++ } \
           var fast = make(n, h, nest); var slow = new Proxy(make(n, h, nest), {}); \
           var cb = function (x) { return [x, x] }; var cb2 = function (x, i) { return i % 2 ? x : [x] }; \
           if (!same(fast.flatMap(cb), M.call(slow, cb))) bad++; if (!same(fast.flatMap(cb2), M.call(slow, cb2))) bad++ } \
         print(bad)";
    assert_eq!(lines(source), ["0"]);
}

/// A call on a plain array whose method is the original function stays inline: `flat` is one
/// host step that answers it once the arguments have run, and `flatMap` runs its loop in the
/// caller after one host step that checks the array and the callback. Only an array that
/// something changed in the meantime calls the function. These programs end under exactly these
/// budgets and not under one instruction fewer: one instruction per `flat` call and about four
/// per element of `flatMap` more than before the methods became functions (the loop of 60 `flat`
/// calls ended under 1700, 60 `flatMap` calls that return arrays under 6433, and 60 that return
/// values under 5473), in return for the species, the proxies and the order of the conversions.
#[test]
fn the_plain_calls_keep_their_instruction_budget() {
    for (source, budget) in [
        (
            "var a=[1,[2,[3]],4,[5]]; for (var i = 0; i < 60; ++i) { a.flat(); a.flat(Infinity) }",
            1820,
        ),
        (
            "var a=[1,2,3,4]; for (var i = 0; i < 60; ++i) { a.flatMap(function (x) { return [x, x] }) }",
            7633,
        ),
        (
            "var a=[1,2,3,4]; for (var i = 0; i < 60; ++i) { a.flatMap(function (x) { return x }) }",
            6673,
        ),
        (
            "var a=[1,[2]]; a.flat(); a.flat(0); a.flat(-1); a.flat(2); [].flat(); [1,,[2,,3]].flat(); [[1],[2]].flatMap(function (x) { return x }); [].flatMap(function () {}); class A extends Array {} var b = new A(); b.push(1, [2]); b.flat(); b.flatMap(function (x) { return [x] })",
            454,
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
        "jsc_rs_array_flat_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 23);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "try { var f = Array.prototype.flat; var again = { get length() { return f.call(again) } }; f.call(again) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
