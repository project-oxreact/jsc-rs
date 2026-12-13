// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.concat` as a function of the realm, not as a method the compiler knows by
//! name. A call that names the method, `array.concat(1, [2])`, reads it from the receiver like
//! any other call, so an override on the array or on `Array.prototype`, a deletion, an accessor
//! and a proxy `get` trap are all seen, and the same function is the value of
//! `Array.prototype.concat` that script borrows with `call`, `apply`, `bind` and
//! `Reflect.apply`, aliases, and calls on a receiver that is not an array: an array-like, a
//! primitive, an arguments object and a proxy. `String.prototype.concat` is another function and
//! keeps its own behaviour.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`), and
//! the array of the result is made with `ArraySpeciesCreate` before anything is read. Then the
//! receiver and each argument in turn is an element or is spread: an object is asked for
//! `Symbol.isConcatSpreadable` (read once, a getter runs), and only when that is `undefined` is
//! `IsArray` the answer, which sees through a proxy and throws for a revoked one. A spread
//! object has its `length` read and converted, a total above 2 ** 53 - 1 is a `TypeError`
//! before an element is copied, and each index is asked for with `HasProperty` and read with
//! `Get`, so holes stay holes and an inherited index is found. Every element is stored with
//! `CreateDataPropertyOrThrow`, a refused definition throws, and the length is set last.
//!
//! An array that nothing can observe, whose arguments are plain too, is still copied in one
//! step by the host method. The frame tries that before the generic algorithm, so that a
//! species constructor, a flag, a trap, an accessor or a conversion runs in the frame and an
//! exception carries `concat@[native code]` in its stack. A call across realms acts on the
//! receiver it is given, throws the errors of the realm of the function and makes its array in
//! the realm of the receiver unless the species names the `Array` of another one. The result
//! that holds the only reference to what was copied survives a collection.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_SOURCE=<source dir> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_concat_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives host
//! errors no stack), the copy of an array-like of an astronomical length, which neither shell
//! finishes and this engine ends in `Error::BudgetExceeded`, and `String.prototype.concat` as a
//! value, which is a method that the compiler knows by name. Running out of stack or of
//! instructions is not a result: those are separate outcomes that the tests below assert, and
//! never accept in place of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_concat_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_concat_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, with the species
/// constructor, the access order, typed arrays, proxies, the collector and the other realm.
const VALUES: &str = r##"// 1. concat is a function of Array.prototype with the length and name of the engine, and it is
// not a constructor.
var original = Array.prototype.concat;
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'concat');
print(typeof original, original.length, original.name, d.writable, d.enumerable, d.configurable, [].concat === original);
try { new original() } catch (e) { print(e.name, e.message) }
print(String(original).replace(/\s+/g, ' '), Array.prototype[Symbol.unscopables].concat);
print(typeof Uint8Array.prototype.concat, typeof new Uint8Array(1).concat, 'abc'.concat !== original);
function show(a) { var r = []; for (var i = 0; i < a.length; ++i) r.push(i in a ? String(a[i]) : '-'); return r.join() + '|' + a.length }
var log = [];
function flush() { var r = log.join(); log = []; return r }
// 2. Arrays are spread one level, everything else is one element, and holes stay holes.
print(show([1, 2].concat()), show([1, 2].concat([3, 4], 5, [[6]], undefined, null)));
print(show([1, , 3].concat([, 5], [, ,])), show(new Array(2).concat(new Array(1))));
var nested = [[1]];
print(show(nested.concat()), nested.concat()[0] === nested[0]);
// 3. Symbol.isConcatSpreadable decides, and only when it is read from an object.
var arraylike = { length: 2, 0: 'a', 1: 'b' };
print(show([0].concat(arraylike)), show([0].concat(Object.assign({}, arraylike, { [Symbol.isConcatSpreadable]: true }))));
var unspread = [7, 8];
unspread[Symbol.isConcatSpreadable] = false;
print(show([0].concat(unspread)), [0].concat(unspread)[1] === unspread);
print(show([0].concat(Object.assign({ length: 1, 0: 'z' }, { [Symbol.isConcatSpreadable]: 1 }))), show([0].concat(Object.assign({ length: 1, 0: 'z' }, { [Symbol.isConcatSpreadable]: 0 }))));
print(show([0].concat('ab', new String('cd'), 5, true)), typeof [0].concat(new String('cd'))[1]);
print(show([0].concat(new Uint8Array([1, 2]))), show([0].concat(Object.assign(new Uint8Array([1, 2]), { [Symbol.isConcatSpreadable]: true }))));
Array.prototype[Symbol.isConcatSpreadable] = false;
print(show([1].concat([2])), [1].concat([2])[0].length);
delete Array.prototype[Symbol.isConcatSpreadable];
Object.prototype[Symbol.isConcatSpreadable] = true;
print(show([1].concat({ length: 1, 0: 'o' })), show([1].concat(function () { })));
delete Object.prototype[Symbol.isConcatSpreadable];
// 4. The order of the reads: the flag, then the length, then each index in turn.
var spied = {};
Object.defineProperty(spied, Symbol.isConcatSpreadable, { get: function () { log.push('flag'); return true } });
Object.defineProperty(spied, 'length', { get: function () { log.push('length'); return 2 } });
Object.defineProperty(spied, 0, { get: function () { log.push('get0'); return 'a' } });
spied[1] = 'b';
print(show([].concat(spied, spied)), flush());
var receiver = { length: 1, 0: 'r' };
Object.defineProperty(receiver, Symbol.isConcatSpreadable, { get: function () { log.push('receiver flag'); return true } });
print(show(original.call(receiver, [1])), flush());
// 5. Reads that run script can change what is not yet read.
var later = [3, 4];
var changer = [1];
Object.defineProperty(changer, 0, { get: function () { later.length = 0; log.push('changed'); return 'c' }, configurable: true });
print(show([].concat(changer, later)), flush());
var flagged = [3, 4];
Object.defineProperty(changer, 0, { get: function () { flagged[Symbol.isConcatSpreadable] = false; return 'c' }, configurable: true });
print(show([].concat(changer, flagged)), [].concat(changer, flagged)[1] === flagged);
var inner = { get length() { return [1, 2].concat([3]).length - 3 }, [Symbol.isConcatSpreadable]: true };
print(show([9].concat(inner, [8])));
// 6. Inherited and accessor elements are read through the prototype chain.
Array.prototype[1] = 'inherited';
print(show([0, , 2].concat([, 4])), [0, , 2].concat([, 4]).hasOwnProperty(1));
delete Array.prototype[1];
// 7. The array the result is made as: the constructor of the receiver, its species, the arrays
// of other realms.
class Sub extends Array { }
var made = Sub.from([1, 2]).concat([3]);
print(made instanceof Sub, show(made));
class Plain extends Array { static get [Symbol.species]() { log.push('species'); return Array } }
var plain = Plain.from([1]).concat([2]);
print(plain instanceof Plain, Array.isArray(plain), flush());
var counted = [1, 2];
counted.constructor = { [Symbol.species]: function Maker(length) { log.push('make' + length); this.made = true } };
var custom = counted.concat([3], 4);
print(custom.made, Object.keys(custom).join(), custom.length, flush());
counted.constructor = { [Symbol.species]: function () { return Object.freeze([]) } };
try { counted.concat(0) } catch (e) { print(e.name, e.message) }
counted.constructor = 5;
try { counted.concat(0) } catch (e) { print(e.name, e.message) }
counted.constructor = { [Symbol.species]: null };
print(show(counted.concat(0)), Array.isArray(counted.concat(0)));
var other = createGlobalObject();
var foreign = other.Array.prototype.concat.call([1], [2]);
print(Object.getPrototypeOf(foreign) === other.Array.prototype, show(foreign));
print(Object.getPrototypeOf([1].concat(other.eval('[2, 3]'))) === Array.prototype, show([1].concat(other.eval('[2, 3]'))));
var crossing = [1];
crossing.constructor = other.Array;
print(Object.getPrototypeOf(crossing.concat(2)) === other.Array.prototype);
try { other.Array.prototype.concat.call(null) } catch (e) { print(e instanceof other.TypeError, e.message) }
// 8. Proxies are arrays when their target is, and each trap is hit in the order of the reads.
var traps = new Proxy([1, 2], {
  get: function (t, k, r) { log.push('get:' + String(k)); return Reflect.get(t, k, r) },
  has: function (t, k) { log.push('has:' + String(k)); return Reflect.has(t, k) },
});
print(show([0].concat(traps)), flush());
print(show(original.call(traps, [9])), flush());
var revocable = Proxy.revocable([1], {});
revocable.revoke();
try { [].concat(revocable.proxy) } catch (e) { print(e.name, e.message) }
// 9. Lengths too large for an array are a TypeError before any element is copied.
try { [1].concat({ length: 2 ** 53 - 1, [Symbol.isConcatSpreadable]: true }) } catch (e) { print(e.name, e.message) }
// 10. Borrowed, bound, applied and found by name.
print(show(original.call({ length: 1, 0: 'a' }, 1)), show(original.apply([1], [[2], 3])), show(original.bind([1], [2])(3)));
print(show(Reflect.apply(original, [1], [[2]])), show(Function.prototype.call.call(original, [1], 2)));
print(show(original.call('ab', 'c')), show(original.call(5)), original.call(5)[0] instanceof Number);
try { original.call(null) } catch (e) { print(e.name, e.message) }
try { original.call(undefined, 1) } catch (e) { print(e.name, e.message) }
var holder = { concat: original, length: 1, 0: 'h' };
print(show(holder.concat('i')), holder.concat('i')[0] === holder);
(function () { print(show(original.call(arguments, 4))) })(1, 2);
var shadow = [1];
shadow.concat = function () { return 'own' };
print(shadow.concat(), show(original.call(shadow, 2)));
Array.prototype.concat = function () { return 'replaced' };
print([1].concat(2), show(original.call([1], 2)), 'ab'.concat('c'));
Array.prototype.concat = original;
delete Array.prototype.concat;
try { [1].concat(2) } catch (e) { print(e.name, e.message) }
print('concat' in [], 'ab'.concat('c'));
Array.prototype.concat = original;
var viaProxy = new Proxy([1], { get: function (t, k, r) { if (k === 'concat') return function () { return 'trapped' }; return Reflect.get(t, k, r) } });
print(viaProxy.concat(2), show(original.call(viaProxy, 2)));
// 11. The strings keep their own method.
print('a'.concat('b', 1, null, [2, 3]), new String('x').concat('y'), 'abc'.concat !== original);
// 12. A result collected while only it holds what was copied.
var held = [{ v: 1 }, { v: 2 }];
var copy = held.concat([{ v: 3 }]);
held.length = 0;
gc();
fullGC();
print(copy.length, copy[0].v, copy[2].v);
"##;

const VALUES_OUT: [&str; 48] = [
    r##"function 1 concat true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new original()')"##,
    r##"function concat() { [native code] } undefined"##,
    r##"undefined undefined true"##,
    r##"1,2|2 1,2,3,4,5,6,undefined,null|8"##,
    r##"1,-,3,-,5,-,-|7 -,-,-|3"##,
    r##"1|1 true"##,
    r##"0,[object Object]|2 0,a,b|3"##,
    r##"0,7,8|2 true"##,
    r##"0,z|2 0,[object Object]|2"##,
    r##"0,ab,cd,5,true|5 object"##,
    r##"0,1,2|2 0,1,2|3"##,
    r##"1,2|2 1"##,
    r##"1,o|2 1|1"##,
    r##"a,b,a,b|4 flag,length,get0,flag,length,get0"##,
    r##"r,1|2 receiver flag"##,
    r##"c|1 changed"##,
    r##"c,3,4|2 true"##,
    r##"9,8|2"##,
    r##"0,inherited,2,-,4|5 true"##,
    r##"true 1,2,3|3"##,
    r##"false true species"##,
    r##"true 0,1,2,3,made,length 4 make0"##,
    r##"TypeError Attempting to define numeric property on array with non-writable length property."##,
    r##"TypeError Species construction did not get a valid constructor"##,
    r##"1,2,0|3 true"##,
    r##"true 1,2|2"##,
    r##"true 1,2,3|3"##,
    r##"false"##,
    r##"true Array.prototype.concat requires that |this| not be null or undefined"##,
    r##"0,1,2|3 get:Symbol(Symbol.isConcatSpreadable),get:length,has:0,get:0,has:1,get:1"##,
    r##"1,2,9|3 get:constructor,get:Symbol(Symbol.isConcatSpreadable),get:length,has:0,get:0,has:1,get:1"##,
    r##"TypeError Proxy has already been revoked. No more operations are allowed to be performed on it"##,
    r##"TypeError Length exceeded the maximum array length"##,
    r##"[object Object],1|2 1,2,3|3 1,2,3|3"##,
    r##"1,2|2 1,2|2"##,
    r##"ab,c|2 5|1 true"##,
    r##"TypeError Array.prototype.concat requires that |this| not be null or undefined"##,
    r##"TypeError Array.prototype.concat requires that |this| not be null or undefined"##,
    r##"[object Object],i|2 true"##,
    r##"[object Arguments],4|2"##,
    r##"own 1,2|2"##,
    r##"replaced 1,2|2 abc"##,
    r##"TypeError [1].concat is not a function. (In '[1].concat(2)', '[1].concat' is undefined)"##,
    r##"false abc"##,
    r##"trapped 1,2|2"##,
    r##"ab1null2,3 xy true"##,
    r##"3 1 3"##,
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
lengthy[Symbol.isConcatSpreadable] = true;
var flagged = {};
Object.defineProperty(flagged, Symbol.isConcatSpreadable, { get: function flagGetter() { throw new Error('flag') } });
var f = Array.prototype.concat;
run(function () { [1, 2].concat(lengthy) });
run(function () { [1, 2].concat(flagged) });
run(function () { [1, 2].concat(elements) });
run(function () { f.call([1], flagged) });
run(function () { f.apply([1], [elements]) });
run(function () { f.bind([1], lengthy)() });
run(function () { Reflect.apply(f, elements, [0, 2]) });
run(function () { f.call(made, 0, 1) });
run(function () { f.call(null) });
run(function () { elements.concat() });
"##;

/// The typed array method of the same name, called on a view and through `Array.prototype`.
const TYPED: &str = r##"var u = new Uint8Array([3, 1, 2]); print(typeof u.concat, 'concat' in u, Object.getPrototypeOf(Uint8Array.prototype).concat); var r = Array.prototype.concat.call(u, 4); print(r.length, r[0] === u, Array.isArray(r)); r = [0].concat(u); print(r.length, r[1] === u); u[Symbol.isConcatSpreadable] = true; print(Array.prototype.concat.call([0], u).join()); class V extends Uint8Array { } print(typeof new V(2).concat); var species = [1, 2]; species.constructor = { [Symbol.species]: function () { return new Uint8Array(4) } }; try { r = species.concat([3]); print(r.constructor.name, r.join()) } catch (e) { print(e.name, e.message) }"##;

const TYPED_OUT: [&str; 6] = [
    r##"undefined false undefined"##,
    r##"2 true true"##,
    r##"2 true"##,
    r##"0,3,1,2"##,
    r##"undefined"##,
    r##"TypeError Attempted to assign to readonly property."##,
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
            r##"lengthGetter concat@native  run global code"##,
            r##"flagGetter concat@native  run global code"##,
            r##"get concat@native  run global code"##,
            r##"flagGetter concat@native  run global code"##,
            r##"get concat@native  run global code"##,
            r##"lengthGetter concat@native  run global code"##,
            r##"get concat@native  run global code"##,
            r##"make concat@native  run global code"##,
            r##"concat@native  run global code"##,
            r##"get concat@native  run global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.concat; var again = { get [Symbol.isConcatSpreadable]() { return f.call([1], again) }, length: 0 }; f.call([1], again)";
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
        "Array.prototype.concat.call([1, 2, 3], { get [Symbol.isConcatSpreadable]() { for (;;) {} } })",
        "[1, 2, 3].concat({ get [Symbol.isConcatSpreadable]() { for (;;) {} } })",
        "[1, 2, 3].concat([4], { length: { valueOf: function () { for (;;) {} } }, [Symbol.isConcatSpreadable]: true })",
        "Array.prototype.concat.apply([1, 2, 3], [{ get [Symbol.isConcatSpreadable]() { for (;;) {} } }])",
        "Array.prototype.concat.bind([1, 2, 3], { get [Symbol.isConcatSpreadable]() { for (;;) {} } })()",
        "var a = [1, 2, 3]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); [].concat(a)",
        "var o = { get length() { for (;;) {} }, [Symbol.isConcatSpreadable]: true }; Array.prototype.concat.call([], o)",
        "var p = new Proxy([1, 2, 3], { get: function () { for (;;) {} } }); Array.prototype.concat.call([], p)",
        "var p = new Proxy([1, 2, 3], { has: function () { for (;;) {} } }); Array.prototype.concat.call([], p)",
        "var a = [1]; a.constructor = { [Symbol.species]: function () { for (;;) {} } }; a.concat(1)",
        "var a = [1]; Object.defineProperty(a, 'constructor', { get: function () { for (;;) {} } }); a.concat(1)",
        // Ranges of objects that are not arrays, walked one index at a time.
        "Array.prototype.concat.call([], { length: 100000000, [Symbol.isConcatSpreadable]: true })",
        "Array.prototype.concat.call({ length: 4294967295, [Symbol.isConcatSpreadable]: true }, 1)",
        "Array.prototype.concat.call([], { length: 9007199254740990, [Symbol.isConcatSpreadable]: true })",
    ] {
        let result = outcome(body, 20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The concatenation of plain arrays stays one host step, and nothing the script can see differs
/// from the generic algorithm: the same result for every combination of lengths, holes and
/// argument counts, the arrays of the arguments being made spreadable explicitly to take the
/// generic path.
#[test]
fn the_plain_concat_and_the_generic_algorithm_agree() {
    let source = "var f = Array.prototype.concat; var bad = 0; \
         function make(n, hole) { var a = []; for (var i = 0; i < n; ++i) { if (i !== hole) a[i] = i * 10 } a.length = n; return a } \
         function flag(a) { Object.defineProperty(a, Symbol.isConcatSpreadable, { get: function () { return true } }); return a } \
         function same(x, y) { if (x.length !== y.length) return false; \
           for (var i = 0; i < x.length; ++i) { if ((i in x) !== (i in y) || (i in x && x[i] !== y[i] && !(x[i] instanceof Array && y[i] instanceof Array))) return false } return true } \
         for (var n = 0; n < 4; ++n) for (var m = 0; m < 4; ++m) for (var h = -1; h < 3; ++h) for (var k = 0; k < 3; ++k) { \
           var rest = []; for (var j = 0; j < k; ++j) rest.push(j === 1 ? j : make(m + j, h)); \
           var fast = make(n, h).concat.apply(make(n, h), rest); \
           var slow = f.apply(flag(make(n, h)), rest.map(function (x) { return typeof x === 'number' ? x : flag(make(x.length, h)) })); \
           if (!same(fast, slow)) bad++ } \
         print(bad)";
    assert_eq!(lines(source), ["0"]);
}

/// The receiver is the first element of the walk: an array that says it is not spreadable is the
/// one element of the result, and no argument is not an empty result.
#[test]
fn the_receiver_is_asked_for_its_flag_too() {
    let source = "var a = [1, 2]; a[Symbol.isConcatSpreadable] = false; \
         var r = a.concat(); var s = [1, 2].concat(); \
         print(r.length, r[0] === a, s.length, s !== a)";
    assert_eq!(lines(source), ["1 true 2 true"]);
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
        "jsc_rs_array_concat_builtin_{}_{number}.js",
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
        "var f = Array.prototype.concat; var again = { get [Symbol.isConcatSpreadable]() { return f.call([1], again) }, length: 0 }; try { f.call([1], again) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
