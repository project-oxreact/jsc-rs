// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.some`, `every`, `reduce` and `reduceRight` as functions of the realm, not as
//! methods the compiler knows by name. A call that names the method, `array.reduce(add)`, reads
//! it from the receiver like any other call, so an override on the array or on
//! `Array.prototype`, a deletion, an accessor and a proxy `get` trap are all seen, and the same
//! function is the value of `Array.prototype.reduce` that script borrows with `call`, `apply`,
//! `bind` and `Reflect.apply`, aliases, and calls on a receiver that is not an array: an
//! array-like, a primitive, a typed array, an arguments object and a proxy. The typed array
//! methods of the same names are other functions and keep their own code, and so does the typed
//! dispatch of a call on a view, including a buffer that a callback resizes or detaches.
//!
//! All four convert the receiver with `ToObject` (a `TypeError` for `null` and `undefined`, a
//! wrapper for a primitive), read `length` and convert it, and only then check that the
//! callback is callable. The length is read once. Every index below it is then asked
//! `HasProperty` and, when it is there, read as it is reached, in ascending order, or
//! descending for `reduceRight`, so a change made by a callback, a getter or a trap is seen by
//! the indices that follow. A hole is skipped, an inherited index is not.
//!
//! * `some` stops at the first callback result that is truthy, `every` at the first that is
//!   not; on no elements they answer `false` and `true`.
//! * `reduce` and `reduceRight` fold from the initial value, or, when none was passed (an
//!   `undefined` that was passed counts as passed), from the first present element in the order
//!   of the walk, which then is not given to the callback. With neither, the answer is a
//!   `TypeError` before any callback runs. The callback gets
//!   `(accumulator, element, index, receiver)` and an undefined `this`.
//!
//! The exceptions of a getter, a trap, a conversion and the callback carry the frame of the
//! native function in their stacks, as `reduce@[native code]`. A call across realms acts on the
//! receiver it is given and throws the errors of the realm of the function. A fold that holds
//! nothing but its accumulator survives a collection.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_reduction_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives host
//! errors no stack), and a walk over an astronomical length of holes, which the pinned engine
//! finishes at once for an array and this engine ends in `Error::BudgetExceeded`, like every
//! walk that runs out of instructions. Running out of stack or of instructions is not a
//! result: those are separate outcomes that the tests below assert, and never accept in place
//! of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_reduction_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_reduction_builtin/corpus.golden");

/// The functions as values, borrowed, bound, shadowed and deleted, with the access order, short
/// circuits, typed arrays, proxies, the collector and the other realm.
const VALUES: &str = r##"// 1. The methods are functions of Array.prototype with the length and name of the engine, and
// they are not constructors. None of them is hidden from `with`.
var names = ['some', 'every', 'reduce', 'reduceRight'];
var originals = {};
names.forEach(function (name) { originals[name] = Array.prototype[name] });
print(names.map(function (name) {
    var f = Array.prototype[name], d = Object.getOwnPropertyDescriptor(Array.prototype, name);
    return [typeof f, f.length, f.name, d.writable, d.enumerable, d.configurable, [][name] === f, Array.prototype[Symbol.unscopables][name]].join(' ');
}).join('; '));
try { new originals.reduce(function () {}) } catch (e) { print(e.name, e.message) }
print(String(originals.reduceRight).replace(/\s+/g, ' '));
var array = [], some = 'outer', reduce = 'outer';
with (array) { print(typeof some, typeof reduce) }
// 2. Short circuit, holes and inherited indices.
var log = [];
function visit(result) { return function (v, i) { log.push(i + ':' + v); return result(v, i) } }
function flush() { var r = log.join(); log = []; return r }
print([1, 2, 3].some(visit(function (v) { return v === 2 })), flush());
print([1, 2, 3].every(visit(function (v) { return v < 2 })), flush());
print([].some(visit(Boolean)), [].every(visit(Boolean)), flush() === '');
print([1, , 3].some(visit(function () { return false })), flush());
print([1, , 3].every(visit(function () { return true })), flush());
Array.prototype[1] = 'inherited';
print([1, , 3].some(visit(function () { return false })), flush());
delete Array.prototype[1];
print([0, '', null].some(visit(function (v) { return v })), [1, 'x', {}].every(visit(function (v) { return v })), flush());
print(originals.some.call('abc', visit(function (v) { return v === 'b' })), flush());
print(originals.every.call({ length: 2, 0: 'a', 1: 'b' }, visit(function () { return true })), flush());
// 3. The folds: the initial value, the first present element, and the order of the checks.
function add(a, b) { return a + b }
print([1, 2, 3].reduce(add), [1, 2, 3].reduce(add, 10), [1, 2, 3].reduceRight(add, ''), [1, 2, 3].reduceRight(add));
print([1, 2, 3].reduce(function (a, b) { return String(a) + b }, undefined));
print([, 1, , 2].reduce(visit(function (v, i) { return v }), 'seed'), flush());
print([, 1, , 2, ,].reduce(function (a, b, i) { log.push(i); return a + b }), flush());
print([, 1, , 2, ,].reduceRight(function (a, b, i) { log.push(i); return a + b }), flush());
print([7].reduce(function () { throw new Error('never') }), [7].reduceRight(function () { throw new Error('never') }));
print([].reduce(add, 'only'), [].reduceRight(add, undefined));
for (var name of ['reduce', 'reduceRight']) {
    try { originals[name].call([], add) } catch (e) { print(e.name, e.message) }
    try { originals[name].call([, ,], add) } catch (e) { print(e.name, e.message) }
}
var count = [];
function arity() { return originals.reduce.apply([1, 2], arguments) }
print(originals.reduce.call([1, 2], function () { count.push(arguments.length); return 0 }), count.join());
print(arity(add), arity(add, 5), arity(function (a, b) { return a === undefined ? 'seeded undefined' : 'no seed' }, undefined));
print([1, 2].reduce.bind([1, 2], add)(), [1, 2].reduce.bind([1, 2], add, 10)(), [1, 2].reduce(...[add]), [1, 2].reduce(...[add, undefined]));
var order = [];
var weird = { get length() { order.push('length'); return { valueOf: function () { order.push('valueOf'); return 0 } } } };
for (var name of names) {
    try { originals[name].call(weird, 5) } catch (e) { order.push(e.name + ': ' + e.message) }
}
print(order.join(' | '));
try { [].reduce(5) } catch (e) { print(e.message) }
try { [1].some() } catch (e) { print(e.message) }
// 4. Mutation, re-entry and throws.
var shrinking = [1, 2, 3, 4];
print(shrinking.reduce(function (a, v, i) { if (i === 0) shrinking.length = 2; log.push(v); return a + v }, 0), flush());
var growing = [1, 2];
print(growing.reduce(function (a, v, i) { if (i === 0) growing.push(9); log.push(v); return a + v }, 0), flush());
var deleting = [1, 2, 3];
print(deleting.some(function (v, i) { if (i === 0) delete deleting[1]; log.push(v); return false }), flush());
print(deleting.reduce(function (a, v) { log.push(v); return a }, 'x'), flush());
print([1, 2, 3].reduce(function (a, v) { return a + [v, v].reduce(add) }, 0));
try { [1, 2, 3].reduce(function (a, v, i) { log.push(i); if (i === 2) throw new RangeError('stop'); return a }, 0) } catch (e) { print(e.name, e.message, flush()) }
try { [1, 2, 3].some(function (v, i) { if (i === 1) throw 'thrown'; return false }) } catch (e) { print(e) }
var thrower = [1, 2, 3];
Object.defineProperty(thrower, 0, { get: function () { throw new RangeError('seed') }, configurable: true });
for (var name of names) {
    try { originals[name].call(thrower, function () { return false }) } catch (e) { print(name, e.name, e.message) }
}
// 5. Typed arrays have functions of their own, the generic ones read them as array-likes, and a
// buffer that is resized or detached by a callback is seen by the next read.
var typed = new Uint8Array([3, 1, 2]);
print(Uint8Array.prototype.reduce === originals.reduce, Uint8Array.prototype.some === originals.some);
print(typed.reduce(add), typed.reduceRight(add, 10), typed.some(function (v) { return v === 2 }), typed.every(function (v) { return v > 1 }));
print(originals.reduce.call(typed, add), originals.every.call(typed, function (v) { return v < 4 }));
try { new Uint8Array(0).reduce(add) } catch (e) { print(e.name, e.message) }
try { originals.reduce.call(new Uint8Array(0), add) } catch (e) { print(e.name, e.message) }
var buffer = new ArrayBuffer(4, { maxByteLength: 8 });
var view = new Uint8Array(buffer);
view.set([1, 2, 3, 4]);
print(view.reduce(function (a, v, i) { if (i === 0) buffer.resize(2); log.push(v); return a + v }, 0), flush());
buffer.resize(4); view.set([1, 2, 3, 4]);
print(originals.reduce.call(view, function (a, v, i) { if (i === 0) buffer.resize(2); log.push(v); return a + v }, 0), flush());
var moved = new ArrayBuffer(3), cut = new Uint8Array(moved);
cut.set([1, 2, 3]);
print(originals.some.call(cut, function (v, i) { if (i === 0) moved.transfer(); log.push(v); return false }), flush());
try { cut.every(function () { return true }) } catch (e) { print(e.name) }
// 6. Proxies are asked in the order of the walk.
var traps = [];
var proxy = new Proxy([1, , 3], {
    has: function (t, k) { traps.push('has ' + k); return Reflect.has(t, k) },
    get: function (t, k, r) { traps.push('get ' + String(k)); return Reflect.get(t, k, r) },
});
originals.reduce.call(proxy, add);
print(traps.join('; '));
traps = [];
originals.reduceRight.call(proxy, add, 0);
print(traps.join('; '));
traps = [];
originals.some.call(proxy, function () { return false });
print(traps.join('; '));
// 7. The collector runs while a fold holds nothing but its accumulator.
var chain = [1, 2, 3, 4, 5, 6].reduce(function (a, v) { gc(); return { v: v, prev: a } }, null);
var walked = [];
for (var node = chain; node; node = node.prev) walked.push(node.v);
print(walked.join());
var held = [1, 2, 3].reduceRight(function (a, v, i) { fullGC(); a.push({ i: i }); return a }, []);
print(held.map(function (o) { return o.i }).join());
print([{ a: 1 }, { a: 2 }].some(function (o) { gc(); return o.a === 2 }));
// 8. Overrides, deletion and aliases of the methods themselves.
var own = [1, 2, 3];
own.reduce = function () { return 'own' };
print(own.reduce(), originals.reduce.call(own, add));
var saved = Array.prototype.every;
Array.prototype.every = function () { return 'replaced' };
print([1].every(), saved.call([1], function () { return true }));
delete Array.prototype.every;
try { [1].every(function () { }) } catch (e) { print(e.name) }
Array.prototype.every = saved;
Array.prototype.some = Array.prototype.reverse;
print([1, 2, 3].some().join());
Array.prototype.some = originals.some;
// 9. Another realm has its own functions, calls back with the receiver it converted, and throws
// its own errors.
var other = createGlobalObject();
print(other.Array.prototype.reduce === originals.reduce, other.Array.prototype.some.length, other.Array.prototype.reduceRight.name);
print(other.Array.prototype.reduce.call([1, 2, 3], add), originals.reduceRight.call(new other.Array(1, 2, 3), add), other.Array.prototype.every.call([1, 2], Boolean));
try { other.Array.prototype.reduce.call([], add) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { originals.some.call(null, add) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { other.Array.prototype.every.call([1], 5) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
other.Array.prototype.some.call(5, function (v, i, a) { print(a instanceof other.Number, a instanceof Number) });
"##;

const VALUES_OUT: [&str; 65] = [
    r##"function 1 some true false true true ; function 1 every true false true true ; function 1 reduce true false true true ; function 1 reduceRight true false true true "##,
    r##"TypeError function is not a constructor (evaluating 'new originals.reduce(function () {})')"##,
    r##"function reduceRight() { [native code] }"##,
    r##"function function"##,
    r##"true 0:1,1:2"##,
    r##"false 0:1,1:2"##,
    r##"false true true"##,
    r##"false 0:1,2:3"##,
    r##"true 0:1,2:3"##,
    r##"false 0:1,1:inherited,2:3"##,
    r##"false true 0:0,1:,2:null,0:1,1:x,2:[object Object]"##,
    r##"true 0:a,1:b"##,
    r##"true 0:a,1:b"##,
    r##"6 16 321 6"##,
    r##"undefined123"##,
    r##"seed 1:seed,2:seed"##,
    r##"3 3"##,
    r##"3 1"##,
    r##"7 7"##,
    r##"only undefined"##,
    r##"TypeError reduce of empty array with no initial value"##,
    r##"TypeError reduce of empty array with no initial value"##,
    r##"TypeError reduceRight of empty array with no initial value"##,
    r##"TypeError reduceRight of empty array with no initial value"##,
    r##"0 4"##,
    r##"3 8 no seed"##,
    r##"3 13 3 NaN"##,
    r##"length | valueOf | TypeError: Array.prototype.some callback must be a function | length | valueOf | TypeError: Array.prototype.every callback must be a function | length | valueOf | TypeError: Array.prototype.reduce callback must be a function | length | valueOf | TypeError: Array.prototype.reduceRight callback must be a function"##,
    r##"Array.prototype.reduce callback must be a function"##,
    r##"Array.prototype.some callback must be a function"##,
    r##"3 1,2"##,
    r##"3 1,2"##,
    r##"false 1,3"##,
    r##"x 1,3"##,
    r##"12"##,
    r##"RangeError stop 0,1,2"##,
    r##"thrown"##,
    r##"some RangeError seed"##,
    r##"every RangeError seed"##,
    r##"reduce RangeError seed"##,
    r##"reduceRight RangeError seed"##,
    r##"false false"##,
    r##"6 16 true false"##,
    r##"6 true"##,
    r##"TypeError TypedArray.prototype.reduce of empty array with no initial value"##,
    r##"TypeError reduce of empty array with no initial value"##,
    r##"NaN 1,2,,"##,
    r##"3 1,2"##,
    r##"false 1"##,
    r##"TypeError"##,
    r##"get length; has 0; get 0; has 1; has 2; get 2"##,
    r##"get length; has 2; get 2; has 1; has 0; get 0"##,
    r##"get length; has 0; get 0; has 1; has 2; get 2"##,
    r##"6,5,4,3,2,1"##,
    r##"2,1,0"##,
    r##"true"##,
    r##"own 6"##,
    r##"replaced true"##,
    r##"TypeError"##,
    r##"3,2,1"##,
    r##"false 1 reduceRight"##,
    r##"6 6 true"##,
    r##"true false"##,
    r##"false true"##,
    r##"true false"##,
];

/// The stacks of the exceptions of callbacks, getters and length reads, called in every way.
const STACKS: &str = r##"
function frames(e) { return String(e.stack).split('\\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
function run(f) { try { f() } catch (e) { print(frames(e)) } }
function cb() { throw new Error('cb') }
function quiet() { return false }
var elements = [1, 2];
Object.defineProperty(elements, 1, { get: function get() { throw new Error('g') }, configurable: true });
var lengthy = {};
Object.defineProperty(lengthy, 'length', { get: function lengthGetter() { throw new Error('length') } });
['some', 'every', 'reduce', 'reduceRight'].forEach(function (name) {
    var f = Array.prototype[name];
    run(function () { [1, 2][name](cb, 0) });
    run(function () { f.call([1], cb, 0) });
    run(function () { f.apply([1], [cb, 0]) });
    run(function () { Reflect.apply(f, elements, [quiet, 0]) });
    run(function () { f.call(lengthy, quiet) });
});
"##;

/// The typed array methods of the same names, called on a view and through `Array.prototype`.
const TYPED: &str = r##"var u = new Uint8Array([3, 1, 2]); var seen = []; print(Uint8Array.prototype.some === Array.prototype.some, Uint8Array.prototype.reduce === Array.prototype.reduce); print(u.some(function (v) { return v === 1 }), u.every(function (v) { return v > 1 }), u.reduce(function (a, v) { return a + v }), u.reduceRight(function (a, v, i, arr) { seen.push(v + ':' + (arr === u)); return a + v }, 0), seen.join()); print(Array.prototype.reduce.call(u, function (a, v) { return a + v }, 10), Object.getPrototypeOf(Uint8Array.prototype).reduce.length, Object.getPrototypeOf(Uint8Array.prototype).every.name); var b = new ArrayBuffer(4, { maxByteLength: 8 }); var r = new Uint8Array(b); r.set([1, 2, 3, 4]); var out = []; r.every(function (v, i) { if (i === 0) b.resize(2); out.push(v); return true }); print(out.join()); out = []; b.resize(4); r.set([1, 2, 3, 4]); Array.prototype.some.call(r, function (v, i) { if (i === 0) b.resize(2); out.push(v); return false }); print(out.join());"##;

const TYPED_OUT: [&str; 5] = [
    r##"false false"##,
    r##"true false 6 6 2:true,1:true,3:true"##,
    r##"16 1 every"##,
    r##"1,2,,"##,
    r##"1,2"##,
];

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
    assert!(expected.len() > 800, "{} lines", expected.len());
}

#[test]
fn the_functions_are_borrowed_bound_and_shadowed_as_natively() {
    assert_eq!(lines(VALUES), VALUES_OUT);
}

#[test]
fn the_typed_array_methods_are_other_functions() {
    assert_eq!(lines(TYPED), TYPED_OUT);
}

/// The exception of a callback, a getter or a length read names the native function in its
/// stack, whichever way the method was called, and the frames of the script around it are in
/// place.
#[test]
fn exceptions_carry_the_native_frame() {
    assert_eq!(
        lines(STACKS),
        [
            r##"cb"##,
            r##"cb"##,
            r##"cb"##,
            r##"get"##,
            r##"lengthGetter"##,
            r##"cb"##,
            r##"cb"##,
            r##"cb"##,
            r##"lengthGetter"##,
            r##"cb"##,
            r##"cb"##,
            r##"cb"##,
            r##"get"##,
            r##"lengthGetter"##,
            r##"cb"##,
            r##"cb"##,
            r##"cb"##,
            r##"get"##,
            r##"lengthGetter"##,
        ]
    );
}

/// A callback that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    for method in ["some", "every", "reduce", "reduceRight"] {
        let source = format!(
            "var f = Array.prototype.{method}; function again() {{ return f.call([1], again, 0) }}; \
             f.call([1], again, 0)"
        );
        let result = outcome(&source, 50_000_000);
        assert!(
            matches!(result, Err(Error::StackOverflow)),
            "{method}: {result:?}"
        );
        let caught = format!(
            "var f = Array.prototype.{method}; function again() {{ return f.call([1], again, 0) }}; \
             try {{ f.call([1], again, 0) }} catch (e) {{ print(e.name, e.message) }}"
        );
        assert_eq!(
            lines(&caught),
            ["RangeError Maximum call stack size exceeded."],
            "{caught}"
        );
    }
}

/// A callback, a getter and a trap that do not end, and a range that has to be walked to the
/// end, use up the instruction budget through the borrowed calls too. That is its own error.
#[test]
fn the_borrowed_calls_consume_the_instruction_budget() {
    let methods = ["some", "every", "reduce", "reduceRight"];
    for method in methods {
        for body in [
            "Array.prototype.M.call([1, 2, 3], function () { for (;;) {} })",
            "[1, 2, 3].M(function () { for (;;) {} })",
            "Array.prototype.M.apply([1, 2, 3], [function () { for (;;) {} }])",
            "Array.prototype.M.bind([1, 2, 3], function () { for (;;) {} })()",
            "var a = [1, 2, 3]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); a.M(function () { return GO })",
            "var o = { get length() { for (;;) {} } }; Array.prototype.M.call(o, function () {})",
            "var o = { length: { valueOf: function () { for (;;) {} } } }; Array.prototype.M.call(o, function () {})",
            "var p = new Proxy([1, 2, 3], { get: function () { for (;;) {} } }); Array.prototype.M.call(p, function () {})",
            "var p = new Proxy([1, 2, 3], { has: function () { for (;;) {} } }); Array.prototype.M.call(p, function () {})",
            "var o = { length: 3, 0: 'seed', 2: 'x' }; Object.defineProperty(o, 1, { get: function () { for (;;) {} } }); Array.prototype.M.call(o, function () { return GO }, 0)",
            // Ranges of objects that are not arrays, walked one index at a time.
            "Array.prototype.M.call({ length: 100000000 }, function () { return GO })",
            "Array.prototype.M.call({ length: 9007199254740991 }, function () { return GO })",
            "var a = []; a.length = 4294967295; Array.prototype.M.call(a, function () { return GO })",
            "var a = []; a.length = 4294967295; a.M(function () { return GO })",
        ] {
            // The callback that keeps the walk going: `every` stops at a falsy result.
            let go = if method == "every" { "true" } else { "false" };
            let body = body.replace(".M", &format!(".{method}")).replace("GO", go);
            let result = outcome(&body, 300_000);
            assert!(
                matches!(result, Err(Error::BudgetExceeded(_))),
                "{body}: {result:?}"
            );
        }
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
        "jsc_rs_array_reduction_builtin_{}_{number}.js",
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
    assert_eq!(
        compare_with_native(TYPED).lines().collect::<Vec<_>>(),
        TYPED_OUT
    );
    let stacks = compare_with_native(STACKS);
    assert_eq!(stacks.lines().count(), 19);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "for (var m of ['some', 'every', 'reduce', 'reduceRight']) { \
         var f = Array.prototype[m]; function again() { return f.call([1], again, 0) } \
         try { f.call([1], again, 0) } catch (e) { print(e.name, e.message) } }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."; 4]
    );
}
