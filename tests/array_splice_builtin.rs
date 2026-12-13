// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.splice` as a function of the realm, not as a method the compiler knows by
//! name. A call that names the method, `array.splice(1, 2)`, reads it from the receiver like
//! any other call, so an override on the array or on `Array.prototype`, a deletion, an accessor
//! and a proxy `get` trap are all seen, and the same function is the value of
//! `Array.prototype.splice` that script borrows with `call`, `apply`, `bind` and
//! `Reflect.apply`, aliases, and calls on a receiver that is not an array: an array-like, a
//! primitive, a typed array, an arguments object and a proxy. A typed array has no `splice`.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`), its
//! `length` is read and converted, then the start and the count, which depends on how many
//! arguments were passed: none give a count of 0, a start alone removes the rest. A new length
//! above 2 ** 53 - 1 is a `TypeError` before anything is changed. The array of the removed
//! elements is made with `ArraySpeciesCreate` (a `RangeError` where no array can have the
//! count) and filled index by index, each looked up afresh, with holes kept; then the tail is
//! moved, copying or deleting each index in the direction that cannot overwrite what is still
//! to be read, the items are stored and the length is set, and every one of those writes is a
//! `Set` or a `DeletePropertyOrThrow` that throws when refused: a frozen array, a non-writable
//! length, a non-configurable element and a trap that returns `false`. A plain array with
//! number arguments is still spliced in one step by the host method, which the frame tries
//! before the generic algorithm.
//!
//! The exceptions of a conversion, a getter, a trap and a constructor carry the frame of the
//! native function in their stacks, as `splice@[native code]`. A call across realms acts on the
//! receiver it is given, throws the errors of the realm of the function and makes its array in
//! that realm, unless the species names the `Array` of another one. A removed array that holds
//! the only reference to what was moved survives a collection.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_splice_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives host
//! errors no stack), and a move of an astronomical range, which neither shell finishes and
//! this engine ends in `Error::BudgetExceeded`. Running out of stack or of instructions is not a
//! result: those are separate outcomes that the tests below assert, and never accept in place
//! of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_splice_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_splice_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, with the species
/// constructor, the access order, typed arrays, proxies, the collector and the other realm.
const VALUES: &str = r##"// 1. splice is a function of Array.prototype with the length and name of the engine, and it is
// not a constructor.
var original = Array.prototype.splice;
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'splice');
print(typeof original, original.length, original.name, d.writable, d.enumerable, d.configurable, [].splice === original);
try { new original() } catch (e) { print(e.name, e.message) }
print(String(original).replace(/\s+/g, ' '), Array.prototype[Symbol.unscopables].splice);
print(Uint8Array.prototype.splice, typeof new Uint8Array(1).splice);
function show(a) { var r = []; for (var i = 0; i < a.length; ++i) r.push(i in a ? String(a[i]) : '-'); return r.join() + '|' + a.length }
var log = [];
function flush() { var r = log.join(); log = []; return r }
// 2. The arguments: nothing, a start, a count, items.
var a = [1, 2, 3, 4, 5];
print(show(a.splice()), show(a));
print(show(a.splice(undefined)), show(a));
a = [1, 2, 3, 4, 5];
print(show(a.splice(3)), show(a));
a = [1, 2, 3, 4, 5];
print(show(a.splice(1, undefined)), show(a));
a = [1, 2, 3, 4, 5];
print(show(a.splice(1, 2, 'x', 'y', 'z')), show(a));
print(show(a.splice(-2, 1)), show(a));
print(show(a.splice(100, 1, 'end')), show(a));
print(show(a.splice(0, -5, 'front')), show(a));
// 3. Sparse arrays: a hole is moved as a hole, and an inherited index is read and written.
var holey = [1, , 3, , 5];
print(show(holey.splice(1, 2)), show(holey));
holey = [1, , 3, , 5];
print(show(holey.splice(0, 1, 'a', 'b', 'c')), show(holey));
Array.prototype[1] = 'inherited';
var inheriting = [0, , 2, 3];
print(show(inheriting.splice(0, 2)), show(inheriting), inheriting.hasOwnProperty(0));
delete Array.prototype[1];
var sparse = [];
sparse[4] = 'x';
print(show(sparse.splice(1, 1)), show(sparse));
// 4. Borrowed, bound, aliased and applied, on array-likes and primitives.
var like = { length: 4, 0: 'a', 1: 'b', 3: 'd' };
print(show(original.call(like, 1, 2, 'x')), JSON.stringify(like));
print(show(original.apply([1, 2, 3], [1, 1])), show(original.bind([1, 2, 3], 0)(2)), show(Reflect.apply(original, [4, 5, 6], [1, 0, 'q'])));
(function () { var removed = original.call(arguments, 1, 1, 'y'); print(show(removed), show(arguments)) })(1, 2, 3);
for (var bad of [null, undefined]) {
    try { original.call(bad, 0) } catch (e) { print(e.name, e.message) }
}
var nothing = null;
try { nothing.splice(0) } catch (e) { print(e.name, e.message) }
try { original.call('abc', 0, 1) } catch (e) { print(e.name, e.message) }
print(show(original.call(5, 0, 0)), show(original.call({}, 0, 0, 'z')));
var alias = [].splice;
print(alias === original, show(alias.call([3, 4], 0, 1)));
// 5. The order of the reads and writes.
var order = [];
var traced = new Proxy([10, 20, 30, 40], {
    get: function (t, k, r) { order.push('get ' + String(k)); return Reflect.get(t, k, r) },
    has: function (t, k) { order.push('has ' + String(k)); return Reflect.has(t, k) },
    set: function (t, k, v, r) { order.push('set ' + String(k) + '=' + String(v)); return Reflect.set(t, k, v, r) },
    deleteProperty: function (t, k) { order.push('delete ' + String(k)); return Reflect.deleteProperty(t, k) },
    defineProperty: function (t, k, d) { order.push('define ' + String(k)); return Reflect.defineProperty(t, k, d) },
});
var start = { valueOf: function () { order.push('start'); return 1 } };
var count = { valueOf: function () { order.push('count'); return 1 } };
var removed = original.call(traced, start, count, 'x', 'y');
print(order.join(' | '));
print(show(removed), show(traced));
order = [];
original.call(traced, 0, 2);
print(order.join(' | '));
// 6. The species constructor makes the array of the removed elements.
class Tracked extends Array { constructor(...args) { super(...args); log.push('new ' + args.join('/')) } }
var tracked = Tracked.from([1, 2, 3, 4]);
log = [];
var cut = tracked.splice(1, 2, 'x');
print(cut instanceof Tracked, show(cut), show(tracked), flush());
class Plain extends Array { static get [Symbol.species]() { return Array } }
var plain = Plain.from([1, 2, 3]).splice(0, 2);
print(plain instanceof Plain, Array.isArray(plain), Object.getPrototypeOf(plain) === Array.prototype);
var odd = [1, 2, 3, 4];
odd.constructor = { [Symbol.species]: function (length) { this.made = length } };
var made = odd.splice(1, 2);
print(made.made, made[0], made[1], made.length, show(odd));
for (var species of [5, {}, function () {}.bind()]) {
    var bad = [1, 2];
    bad.constructor = { [Symbol.species]: species };
    try { bad.splice(0, 1); print('ok', show(bad)) } catch (e) { print(e.name, e.message, show(bad)) }
}
var number = [1, 2];
number.constructor = 5;
try { number.splice(0, 1) } catch (e) { print(e.name, e.message, show(number)) }
function Frozen() { return Object.freeze({}) }
var refusing = [1, 2];
refusing.constructor = { [Symbol.species]: Frozen };
try { refusing.splice(0, 1) } catch (e) { print(e.name, e.message, show(refusing)) }
var sets = [];
function Counting() { var o = {}; Object.defineProperty(o, 'length', { set: function (v) { sets.push('length=' + v) } }); return o }
var counted = [1, 2, 3];
counted.constructor = { [Symbol.species]: Counting };
counted.splice(0, 2);
print(sets.join(), show(counted));
// 7. Lengths that no array has.
try { original.call({ length: 9007199254740991 }, 0, 0, 'x') } catch (e) { print(e.name, e.message) }
var huge = { length: 9007199254740991, 9007199254740990: 'last' };
print(show(original.call(huge, 9007199254740990, 1)), huge.length);
var wide = { length: 4294967297, 4294967296: 'z' };
try { original.call(wide, 4294967296, 1, 'w') } catch (e) { print(e.name, e.message) }
// 8. Conversions that change the array before splice reads it.
var shrinking = [1, 2, 3, 4, 5];
print(show(shrinking.splice({ valueOf: function () { shrinking.length = 2; return 1 } }, 3, 'x')), show(shrinking));
var growing = [1, 2, 3];
print(show(growing.splice(0, { valueOf: function () { growing.push(4); return 2 } })), show(growing));
var freezing = [1, 2, 3];
try { freezing.splice({ valueOf: function () { Object.freeze(freezing); return 0 } }, 1, 'x') } catch (e) { print(e.name, e.message, show(freezing)) }
// 9. Writes that are refused.
var frozen = Object.freeze([1, 2, 3]);
for (var args of [[], [0, 0], [0, 1], [3, 0, 'x']]) {
    try { print(show(frozen.splice.apply(frozen, args))) } catch (e) { print(e.name, e.message) }
}
var sealed = Object.seal([1, 2, 3]);
try { sealed.splice(0, 1) } catch (e) { print(e.name, e.message, show(sealed)) }
var fixedLength = [1, 2, 3];
Object.defineProperty(fixedLength, 'length', { writable: false });
try { fixedLength.splice(0, 1) } catch (e) { print(e.name, e.message, show(fixedLength)) }
var pinned = [1, 2, 3];
Object.defineProperty(pinned, 2, { configurable: false });
try { pinned.splice(0, 1) } catch (e) { print(e.name, e.message, show(pinned)) }
var thrower = [1, 2, 3, 4];
Object.defineProperty(thrower, 2, { get: function () { throw new RangeError('element') }, configurable: true });
try { original.call(thrower, 0, 1) } catch (e) { print(e.name, e.message, thrower.length) }
var setter = [1, 2, 3];
Object.defineProperty(setter, 2, { get: function () { return 'three' }, set: function (v) { log.push('set ' + v) }, configurable: true });
setter.splice(0, 1);
print(flush(), show(setter));
var revocable = Proxy.revocable([1, 2], {});
revocable.revoke();
try { original.call(revocable.proxy, 0, 1) } catch (e) { print(e.name) }
try { original.call([1], Symbol()) } catch (e) { print(e.name, e.message) }
try { original.call([1], 0, 1n) } catch (e) { print(e.name, e.message) }
// 10. The collector runs while the removed array holds the only reference to what was moved.
var objects = [{ v: 1 }, { v: 2 }, { v: 3 }, { v: 4 }];
var taken = objects.splice({ valueOf: function () { gc(); return 1 } }, 2, { v: 9 });
objects.length = 0;
fullGC();
print(taken.map(function (o) { return o.v }).join());
var big = Array.from({ length: 50 }, function (_, i) { return { i: i } });
var tail = big.splice(40);
big.length = 0;
gc();
print(tail.length, tail[0].i, tail[9].i);
// 11. Overrides and deletion of the method itself.
var own = [1, 2, 3];
own.splice = function () { return 'own' };
print(own.splice(), show(original.call(own, 1)));
Array.prototype.splice = function () { return 'replaced' };
print([1].splice(), show(original.call([1, 2], 1)));
delete Array.prototype.splice;
try { [1].splice(0) } catch (e) { print(e.name) }
print(typeof [].splice, 'splice' in []);
Array.prototype.splice = original;
Array.prototype.splice = Array.prototype.reverse;
print(show([1, 2, 3].splice()));
Array.prototype.splice = original;
// 12. Another realm has its own function, and the array it makes is of the realm it runs in.
var other = createGlobalObject();
print(other.Array.prototype.splice === original, other.Array.prototype.splice.length, other.Array.prototype.splice.name);
var subject = [1, 2, 3];
var fromOther = other.Array.prototype.splice.call(subject, 1);
print(Object.getPrototypeOf(fromOther) === Array.prototype, Object.getPrototypeOf(fromOther) === other.Array.prototype, show(subject));
var ofOther = original.call(new other.Array(1, 2, 3), 1);
print(Object.getPrototypeOf(ofOther) === other.Array.prototype, show(ofOther));
var aimed = [1, 2];
aimed.constructor = { [Symbol.species]: other.Array };
print(Object.getPrototypeOf(aimed.splice(0, 1)) === other.Array.prototype);
try { other.Array.prototype.splice.call(null) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { original.call(Object.freeze([1]), 0, 1) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { other.Array.prototype.splice.call({ length: 9007199254740991 }, 0, 0, 1) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
"##;

const VALUES_OUT: [&str; 68] = [
    r##"function 2 splice true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new original()')"##,
    r##"function splice() { [native code] } undefined"##,
    r##"undefined undefined"##,
    r##"|0 1,2,3,4,5|5"##,
    r##"1,2,3,4,5|5 |0"##,
    r##"4,5|2 1,2,3|3"##,
    r##"|0 1,2,3,4,5|5"##,
    r##"2,3|2 1,x,y,z,4,5|6"##,
    r##"4|1 1,x,y,z,5|5"##,
    r##"|0 1,x,y,z,5,end|6"##,
    r##"|0 front,1,x,y,z,5,end|7"##,
    r##"-,3|2 1,-,5|3"##,
    r##"1|1 a,b,c,-,3,-,5|7"##,
    r##"0,inherited|2 2,3|2 true"##,
    r##"-|1 -,-,-,x|4"##,
    r##"b,-|2 {"0":"a","1":"x","2":"d","length":3}"##,
    r##"2|1 1,2|2 |0"##,
    r##"2|1 1,y,3|3"##,
    r##"TypeError null is not an object (evaluating 'original.call(bad, 0)')"##,
    r##"TypeError undefined is not an object (evaluating 'original.call(bad, 0)')"##,
    r##"TypeError null is not an object (evaluating 'nothing.splice')"##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"|0 |0"##,
    r##"true 3|1"##,
    r##"get length | start | count | get constructor | has 1 | get 1 | has 3 | get 3 | set 4=40 | define 4 | has 2 | get 2 | set 3=30 | define 3 | set 1=x | define 1 | set 2=y | define 2 | set length=5 | define length"##,
    r##"20|1 10,x,y,30,40|5"##,
    r##"get length | get constructor | has 0 | get 0 | has 1 | get 1 | has 2 | get 2 | set 0=y | define 0 | has 3 | get 3 | set 1=30 | define 1 | has 4 | get 4 | set 2=40 | define 2 | delete 4 | delete 3 | set length=3 | define length"##,
    r##"true 2,3|2 1,x,4|3 new 2"##,
    r##"false true true"##,
    r##"2 2 3 2 1,4|2"##,
    r##"TypeError Species construction did not get a valid constructor 1,2|2"##,
    r##"TypeError Species construction did not get a valid constructor 1,2|2"##,
    r##"ok 2|1"##,
    r##"TypeError Species construction did not get a valid constructor 1,2|2"##,
    r##"TypeError Attempting to define property on object that is not extensible. 1,2|2"##,
    r##"length=2 3|1"##,
    r##"TypeError Splice cannot produce an array of length larger than (2 ** 53) - 1"##,
    r##"last|1 9007199254740990"##,
    r##"2,-,-|3 1,x,-|3"##,
    r##"1,2|2 3|1"##,
    r##"TypeError Attempted to assign to readonly property. 1,2,3|3"##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"TypeError Unable to delete property. 2,3,3|3"##,
    r##"TypeError Attempted to assign to readonly property. 2,3,-|3"##,
    r##"TypeError Unable to delete property. 2,3,3|3"##,
    r##"RangeError element 4"##,
    r##" 2,three|2"##,
    r##"TypeError"##,
    r##"TypeError Cannot convert a symbol to a number"##,
    r##"TypeError Conversion from 'BigInt' to 'number' is not allowed."##,
    r##"2,3"##,
    r##"10 40 49"##,
    r##"own 2,3|2"##,
    r##"replaced 2|1"##,
    r##"TypeError"##,
    r##"undefined false"##,
    r##"3,2,1|3"##,
    r##"false 2 splice"##,
    r##"false true 1|1"##,
    r##"false 2,3|2"##,
    r##"true"##,
    r##"true false"##,
    r##"false true"##,
    r##"true false"##,
];

/// The stacks of the exceptions of conversions, getters, species constructors and length reads,
/// called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
function run(f) { try { f() } catch (e) { print(frames(e)) } }
var elements = [1, 2, 3];
Object.defineProperty(elements, 1, { get: function get() { throw new Error('g') }, configurable: true });
var made = [1];
made.constructor = { [Symbol.species]: function make() { throw new Error('species') } };
var lengthy = {};
Object.defineProperty(lengthy, 'length', { get: function lengthGetter() { throw new Error('length') } });
var converting = { valueOf: function convert() { throw new Error('convert') } };
var trapped = new Proxy([1, 2, 3], { set: function setter() { throw new Error('trap') } });
var f = Array.prototype.splice;
run(function () { [1, 2].splice(converting) });
run(function () { [1, 2].splice(0, converting) });
run(function () { f.call([1], converting) });
run(function () { f.apply([1], [0, converting]) });
run(function () { f.bind([1], converting)() });
run(function () { Reflect.apply(f, elements, [0, 2]) });
run(function () { f.call(lengthy) });
run(function () { f.call(made, 0, 1) });
run(function () { elements.splice(0, 3) });
run(function () { trapped.splice(0, 1) });
"##;

/// The typed array method of the same name, called on a view and through `Array.prototype`.
const TYPED: &str = r##"var u = new Uint8Array([3, 1, 2]); print(typeof u.splice, 'splice' in u, Object.getPrototypeOf(Uint8Array.prototype).splice); try { Array.prototype.splice.call(u, 0, 1) } catch (e) { print(e.name, e.message) } try { Array.prototype.splice.call(u, 3, 0) } catch (e) { print(e.name, e.message) } print(u.join()); class V extends Uint8Array { } print(typeof new V(2).splice);"##;

const TYPED_OUT: [&str; 5] = [
    r##"undefined false undefined"##,
    r##"TypeError Unable to delete property."##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"1,2,2"##,
    r##"undefined"##,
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
    assert!(expected.len() > 300, "{} lines", expected.len());
}

#[test]
fn the_function_is_borrowed_bound_and_shadowed_as_natively() {
    assert_eq!(lines(VALUES), VALUES_OUT);
}

#[test]
fn the_typed_array_method_is_another_function() {
    assert_eq!(lines(TYPED), TYPED_OUT);
}

/// The exception of a conversion, a getter, a species constructor or a length read names the
/// native function in its stack, whichever way the method was called, and the frames of the
/// script around it are in place.
#[test]
fn exceptions_carry_the_native_frame() {
    assert_eq!(
        lines(STACKS),
        [
            r##"convert splice@native  run global code"##,
            r##"convert splice@native  run global code"##,
            r##"convert splice@native  run global code"##,
            r##"convert splice@native  run global code"##,
            r##"convert splice@native  run global code"##,
            r##"get splice@native  run global code"##,
            r##"lengthGetter splice@native  run global code"##,
            r##"make splice@native  run global code"##,
            r##"get splice@native  run global code"##,
            r##"setter splice@native  run global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.splice; var again = { valueOf: function () { return f.call([1], again) } }; f.call([1], again)";
    let result = outcome(source, 50_000_000);
    assert!(matches!(result, Err(Error::StackOverflow)), "{result:?}");
    let caught = format!("try {{ {source} }} catch (e) {{ print(e.name, e.message) }}");
    assert_eq!(
        lines(&caught),
        ["RangeError Maximum call stack size exceeded."],
        "{caught}"
    );
}

/// A conversion, a getter, a trap and a species constructor that do not end, and a range that
/// has to be walked to the end, use up the instruction budget through the borrowed calls too.
/// That is its own error, and a small budget finds it.
#[test]
fn the_borrowed_calls_consume_the_instruction_budget() {
    for body in [
        "Array.prototype.splice.call([1, 2, 3], { valueOf: function () { for (;;) {} } })",
        "[1, 2, 3].splice({ valueOf: function () { for (;;) {} } })",
        "[1, 2, 3].splice(0, { valueOf: function () { for (;;) {} } })",
        "Array.prototype.splice.apply([1, 2, 3], [0, { valueOf: function () { for (;;) {} } }])",
        "Array.prototype.splice.bind([1, 2, 3], 0, { valueOf: function () { for (;;) {} } })()",
        "var a = [1, 2, 3]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); a.splice(0, 3)",
        "var o = { get length() { for (;;) {} } }; Array.prototype.splice.call(o)",
        "var o = { length: { valueOf: function () { for (;;) {} } } }; Array.prototype.splice.call(o)",
        "var p = new Proxy([1, 2, 3], { get: function () { for (;;) {} } }); Array.prototype.splice.call(p, 0, 1)",
        "var p = new Proxy([1, 2, 3], { set: function () { for (;;) {} } }); Array.prototype.splice.call(p, 0, 1)",
        "var p = new Proxy([1, 2, 3], { deleteProperty: function () { for (;;) {} } }); Array.prototype.splice.call(p, 0, 1)",
        "var a = [1]; a.constructor = { [Symbol.species]: function () { for (;;) {} } }; a.splice(0, 1)",
        // Ranges of objects that are not arrays, walked or moved one index at a time.
        "Array.prototype.splice.call({ length: 100000000 }, 0, 1)",
        "Array.prototype.splice.call({ length: 4294967295 }, 0, 1)",
        "Array.prototype.splice.call({ length: 9007199254740991 }, 0, 1)",
        "Array.prototype.splice.call({ length: 100000000 }, 1, 0, 'x')",
    ] {
        let result = outcome(body, 20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The splice of a plain array stays one host step, and nothing the script can see differs from
/// the generic algorithm: the same result and the same array for every plain range and item
/// count the corpus has no line for.
#[test]
fn the_plain_splice_and_the_generic_algorithm_agree() {
    let source = "var f = Array.prototype.splice; var bad = 0; \
         for (var n = 0; n < 5; ++n) for (var s = -6; s <= 6; ++s) for (var c = -2; c <= 6; ++c) \
           for (var k = 0; k < 3; ++k) { \
             var a = []; var b = {}; b.length = n; \
             for (var i = 0; i < n; ++i) { a.push(i * 10); b[i] = i * 10 } \
             var items = ['x', 'y', 'z'].slice(0, k); \
             var fast = a.splice.apply(a, [s, c].concat(items)); \
             var slow = f.apply(b, [s, c].concat(items)); \
             var left = Array.prototype.join.call(b, ','); \
             if (fast.join() !== slow.join() || a.join() !== left || a.length !== b.length) bad++ } \
         print(bad)";
    assert_eq!(lines(source), ["0"]);
}

/// A call with fewer arguments is not a call with `undefined`: the count of a start alone is the
/// rest of the array, and of no argument at all it is 0.
#[test]
fn the_number_of_arguments_decides_the_count() {
    let source = "var f = Array.prototype.splice; \
         print(f.call([1, 2, 3]).length, f.call([1, 2, 3], undefined).length, \
               f.call([1, 2, 3], 1).length, f.call([1, 2, 3], 1, undefined).length, \
               f.apply([1, 2, 3], [1]).length, f.apply([1, 2, 3], [1, undefined]).length)";
    assert_eq!(lines(source), ["0 3 2 0 2 0"]);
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
        "jsc_rs_array_splice_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 10);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "var f = Array.prototype.splice; var again = { valueOf: function () { return f.call([1], again) } }; try { f.call([1], again) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
