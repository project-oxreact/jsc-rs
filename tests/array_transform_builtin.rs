// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.map` and `filter` as functions of the realm, not as methods the compiler
//! knows by name. A call that names the method, `array.map(callback)`, reads it from the
//! receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same function is the
//! value of `Array.prototype.map` that script borrows with `call`, `apply`, `bind` and
//! `Reflect.apply`, aliases, and calls on a receiver that is not an array: an array-like, a
//! primitive, a typed array, an arguments object and a proxy. The typed array methods of the
//! same names are other functions and keep their own code, and so does the typed dispatch of a
//! call on a view.
//!
//! Both convert the receiver with `ToObject` (a `TypeError` for `null` and `undefined`, a
//! wrapper for a primitive), read `length` and convert it, check that the callback is
//! callable, and only then make the result, with `ArraySpeciesCreate`: for a receiver that
//! `IsArray` (a proxy of an array included) the `constructor` is read, and the species of it,
//! and what is not an object or not a constructor is a `TypeError`; for any other receiver, or
//! when the species is `undefined` or `null` or the `Array` of another realm, the result is a
//! plain array of this realm, and a length above 2 ** 32 - 1 is a `RangeError`. `map` asks
//! for the length and `filter` for 0. Every present index below the length that was read is
//! then read as it is reached, in ascending order, so a change made by a callback, a getter or
//! a trap is seen by the indices that follow, and the callback gets `(element, index,
//! receiver)` and `thisArg`. A hole is skipped, an inherited index is not. `map` stores each
//! result at its own index (a hole stays a hole) and `filter` at the next free one, both with
//! `CreateDataPropertyOrThrow`, whose refusal is the `TypeError` of the pinned engine.
//!
//! The exceptions of a getter, a trap, a constructor and the callback carry the frame of the
//! native function in their stacks, as `map@[native code]`. A call across realms acts on the
//! receiver it is given and throws the errors of the realm of the function. A result that
//! holds the only reference to what the callbacks made survives a collection.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_transform_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives host
//! errors no stack), and a walk over an astronomical length of holes, which the pinned engine
//! finishes at once for `filter` and this engine ends in `Error::BudgetExceeded`, like every
//! walk that runs out of instructions. Running out of stack or of instructions is not a
//! result: those are separate outcomes that the tests below assert, and never accept in place
//! of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_transform_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_transform_builtin/corpus.golden");

/// The functions as values, borrowed, bound, shadowed and deleted, with the species
/// constructor, the access order, typed arrays, proxies, the collector and the other realm.
const VALUES: &str = r##"// 1. The methods are functions of Array.prototype with the length and name of the engine, and
// they are not constructors.
var names = ['map', 'filter'];
var originals = {};
names.forEach(function (name) { originals[name] = Array.prototype[name] });
print(names.map(function (name) {
    var f = Array.prototype[name], d = Object.getOwnPropertyDescriptor(Array.prototype, name);
    return [typeof f, f.length, f.name, d.writable, d.enumerable, d.configurable, [][name] === f, Array.prototype[Symbol.unscopables][name]].join(' ');
}).join('; '));
try { new originals.map(function () {}) } catch (e) { print(e.name, e.message) }
print(String(originals.filter).replace(/\s+/g, ' '));
// 2. Sparse arrays keep their holes under map and lose them under filter, and the callback is
// not called for a hole.
var log = [];
function flush() { var r = log.join(); log = []; return r }
function show(a) { var r = []; for (var i = 0; i < a.length; ++i) r.push(i in a ? String(a[i]) : '-'); return r.join() + '|' + a.length }
print(show([1, , 3, , 5].map(function (v, i) { log.push(i); return v * 2 })), flush());
print(show([1, , 3, , 5].filter(function (v, i) { log.push(i); return v > 1 })), flush());
print(show(new Array(3).map(function () { return 1 })), show(new Array(3).filter(function () { return true })));
Array.prototype[1] = 'inherited';
print(show([0, , 2].map(function (v) { return v })), show([0, , 2].filter(function () { return true })));
delete Array.prototype[1];
// 3. Borrowed, bound, aliased and applied.
var like = { length: 3, 0: 'a', 2: 'c' };
print(show(originals.map.call(like, function (v) { return v + v })), show(originals.filter.call('abcd', function (v, i) { return i % 2 })));
print(show(originals.map.apply([1, 2], [function (v) { return -v }])), show(originals.filter.bind([1, 2, 3], function (v) { return v > 1 })()));
print(originals.map.call(5, function (v) { return v }).length, show(Reflect.apply(originals.filter, [4, 5], [Boolean])));
for (var bad of [null, undefined]) {
    try { originals.map.call(bad, Boolean) } catch (e) { print(e.name, e.message) }
}
var alias = [].map;
print(alias === originals.map, show(alias.call([3], function (v) { return v + 1 })));
// 4. The callback is checked after the length and before the constructor is read.
var order = [];
var watched = new Proxy([1, 2], { get: function (t, k, r) { order.push('get ' + String(k)); return Reflect.get(t, k, r) } });
try { originals.map.call(watched, 5) } catch (e) { order.push(e.name + ': ' + e.message) }
originals.filter.call(watched, function () { order.push('callback'); return true });
print(order.join(' | '));
// 5. The species constructor: map asks for the length, filter for 0, and a constructor that
// is not one is a TypeError.
class Tracked extends Array { constructor(...args) { super(...args); log.push('new ' + args.join('/')) } }
var tracked = Tracked.from([1, 2, 3]);
log = [];
var mapped = tracked.map(function (v) { return v * 2 });
print(mapped instanceof Tracked, show(mapped), flush());
var kept = tracked.filter(function (v) { return v > 1 });
print(kept instanceof Tracked, show(kept), flush());
class Plain extends Array { static get [Symbol.species]() { return Array } }
var plain = Plain.from([1, 2]).map(function (v) { return v });
print(plain instanceof Plain, Array.isArray(plain), Object.getPrototypeOf(plain) === Array.prototype);
var odd = [1, 2];
odd.constructor = { [Symbol.species]: function (length) { this.made = length } };
var made = odd.map(function (v) { return v });
print(made.made, made[0], made[1], made.length);
for (var species of [5, {}, function () {}.bind()]) {
    var bad = [1];
    bad.constructor = { [Symbol.species]: species };
    try { bad.map(Boolean); print('ok') } catch (e) { print(e.name, e.message) }
}
function Frozen() { return Object.freeze({}) }
var refusing = [1];
refusing.constructor = { [Symbol.species]: Frozen };
try { refusing.map(function (v) { return v }) } catch (e) { print(e.name, e.message) }
try { originals.map.call({ length: 4294967296 }, function () { throw new Error('never') }) } catch (e) { print(e.name, e.message) }
print(show(originals.filter.call({ length: 2, 0: 'x', 1: 'y' }, Boolean)), show(originals.map.call({ constructor: Tracked, length: 1, 0: 'z' }, String)));
// 6. Mutation under the callback: the length is read once, each index is read when it is reached.
var growing = [1, 2, 3];
print(show(growing.map(function (v, i) { if (i === 0) growing.push(9); return v })), growing.length);
var shrinking = [1, 2, 3, 4];
print(show(shrinking.map(function (v, i) { if (i === 0) shrinking.length = 2; return v })));
print(show(shrinking.filter(function () { return true })));
var deleting = [1, 2, 3];
print(show(deleting.filter(function (v, i) { if (i === 0) delete deleting[1]; return true })));
var changing = [1, 2, 3];
print(show(changing.map(function (v, i) { if (i === 0) changing[2] = 'changed'; return v })));
print(show(Object.freeze([1, 2]).map(function (v) { return v + 1 })));
// 7. Getters, setters and proxies, in the order of the walk.
var traps = [];
var proxy = new Proxy([1, , 3], {
    has: function (t, k) { traps.push('has ' + k); return Reflect.has(t, k) },
    get: function (t, k, r) { traps.push('get ' + String(k)); return Reflect.get(t, k, r) },
});
var viaProxy = originals.map.call(proxy, function (v) { return v });
print(traps.join('; '));
print(show(viaProxy), Array.isArray(viaProxy));
traps = [];
originals.filter.call(proxy, Boolean);
print(traps.join('; '));
var revocable = Proxy.revocable([1, 2], {});
revocable.revoke();
try { originals.map.call(revocable.proxy, Boolean) } catch (e) { print(e.name) }
var thrower = [1, 2, 3];
Object.defineProperty(thrower, 1, { get: function () { throw new RangeError('element') }, configurable: true });
for (var name of names) {
    try { originals[name].call(thrower, Boolean) } catch (e) { print(name, e.name, e.message) }
}
try { [1, 2, 3].map(function (v, i) { log.push(i); if (i === 1) throw new RangeError('stop'); return v }) } catch (e) { print(e.name, e.message, flush()) }
// 8. Typed arrays have functions of their own, and the generic ones read them as array-likes.
var typed = new Uint8Array([3, 1, 2]);
print(Uint8Array.prototype.map === originals.map, Uint8Array.prototype.filter === originals.filter);
var typedMap = typed.map(function (v) { return v * 100 });
print(typedMap instanceof Uint8Array, Array.prototype.join.call(typedMap), typed.filter(function (v) { return v > 1 }).join());
var genericMap = originals.map.call(typed, function (v) { return v * 100 });
print(Array.isArray(genericMap), show(genericMap), show(originals.filter.call(typed, function (v) { return v > 1 })));
// 9. The collector runs while the result holds the only reference to what the callbacks made.
var objects = [1, 2, 3, 4, 5, 6].map(function (v) { gc(); return { v: v } });
print(objects.map(function (o) { return o.v }).join());
var survivors = [1, 2, 3, 4, 5, 6].filter(function (v) { fullGC(); return v % 2 === 0 });
print(survivors.join());
var wrapped = Array.from({ length: 20 }, function (_, i) { return i }).filter(function (v) { if (v % 5 === 0) gc(); return v % 4 === 0 });
print(wrapped.join());
// 10. Overrides, deletion and aliases of the methods themselves.
var own = [1, 2, 3];
own.map = function () { return 'own' };
print(own.map(), show(originals.map.call(own, function (v) { return v })));
var saved = Array.prototype.filter;
Array.prototype.filter = function () { return 'replaced' };
print([1].filter(), show(saved.call([1, 2], Boolean)));
delete Array.prototype.filter;
try { [1].filter(function () { }) } catch (e) { print(e.name) }
Array.prototype.filter = saved;
Array.prototype.map = Array.prototype.reverse;
print([1, 2, 3].map().join());
Array.prototype.map = originals.map;
// 11. Another realm has its own functions, and the array it makes is of the realm of the
// constructor that was asked for.
var other = createGlobalObject();
print(other.Array.prototype.map === originals.map, other.Array.prototype.filter.length, other.Array.prototype.map.name);
var fromOther = other.Array.prototype.map.call([1, 2], function (v) { return v });
print(Object.getPrototypeOf(fromOther) === Array.prototype, Object.getPrototypeOf(fromOther) === other.Array.prototype);
var ofOther = originals.filter.call(new other.Array(1, 2, 3), function (v) { return v > 1 });
print(Object.getPrototypeOf(ofOther) === other.Array.prototype, show(ofOther));
try { other.Array.prototype.map.call(null, Boolean) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { originals.filter.call([1], 5) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { other.Array.prototype.map.call({ length: 4294967296 }, Boolean) } catch (e) { print(e instanceof other.RangeError, e instanceof RangeError) }
"##;

const VALUES_OUT: [&str; 53] = [
    r##"function 1 map true false true true ; function 1 filter true false true true "##,
    r##"TypeError function is not a constructor (evaluating 'new originals.map(function () {})')"##,
    r##"function filter() { [native code] }"##,
    r##"2,-,6,-,10|5 0,2,4"##,
    r##"3,5|2 0,2,4"##,
    r##"-,-,-|3 |0"##,
    r##"0,inherited,2|3 0,inherited,2|3"##,
    r##"aa,-,cc|3 b,d|2"##,
    r##"-1,-2|2 2,3|2"##,
    r##"0 4,5|2"##,
    r##"TypeError Array.prototype.map requires that |this| not be null or undefined"##,
    r##"TypeError Array.prototype.map requires that |this| not be null or undefined"##,
    r##"true 4|1"##,
    r##"get length | TypeError: Array.prototype.map callback must be a function | get length | get constructor | get 0 | callback | get 1 | callback"##,
    r##"true 2,4,6|3 new 3"##,
    r##"true 2,3|2 new 0"##,
    r##"false true true"##,
    r##"2 1 2 undefined"##,
    r##"TypeError Species construction did not get a valid constructor"##,
    r##"TypeError Species construction did not get a valid constructor"##,
    r##"ok"##,
    r##"TypeError Attempting to define property on object that is not extensible."##,
    r##"RangeError Array length must be a positive integer of safe magnitude."##,
    r##"x,y|2 z|1"##,
    r##"1,2,3|3 4"##,
    r##"1,2,-,-|4"##,
    r##"1,2|2"##,
    r##"1,3|2"##,
    r##"1,2,changed|3"##,
    r##"2,3|2"##,
    r##"get length; get constructor; has 0; get 0; has 1; has 2; get 2"##,
    r##"1,-,3|3 true"##,
    r##"get length; get constructor; has 0; get 0; has 1; has 2; get 2"##,
    r##"TypeError"##,
    r##"map RangeError element"##,
    r##"filter RangeError element"##,
    r##"RangeError stop 0,1"##,
    r##"false false"##,
    r##"true 44,100,200 3,2"##,
    r##"true 300,100,200|3 3,2|2"##,
    r##"1,2,3,4,5,6"##,
    r##"2,4,6"##,
    r##"0,4,8,12,16"##,
    r##"own 1,2,3|3"##,
    r##"replaced 1,2|2"##,
    r##"TypeError"##,
    r##"3,2,1"##,
    r##"false 1 map"##,
    r##"false true"##,
    r##"false 2,3|2"##,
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
var made = [1];
made.constructor = { [Symbol.species]: function make() { throw new Error('species') } };
var lengthy = {};
Object.defineProperty(lengthy, 'length', { get: function lengthGetter() { throw new Error('length') } });
['map', 'filter'].forEach(function (name) {
    var f = Array.prototype[name];
    run(function () { [1, 2][name](cb, 0) });
    run(function () { f.call([1], cb, 0) });
    run(function () { f.apply([1], [cb, 0]) });
    run(function () { Reflect.apply(f, elements, [quiet, 0]) });
    run(function () { f.call(lengthy, quiet) });
    run(function () { f.call(made, quiet) });
});
"##;

/// The typed array methods of the same names, called on a view and through `Array.prototype`.
const TYPED: &str = r##"var u = new Uint8Array([3, 1, 2]); var seen = []; print(Uint8Array.prototype.map === Array.prototype.map, Uint8Array.prototype.filter === Array.prototype.filter); var m = u.map(function (v, i, a) { seen.push(v + ':' + (a === u)); return v * 100 }); print(m instanceof Uint8Array, m.join(), seen.join()); print(u.filter(function (v) { return v > 1 }).join(), Object.getPrototypeOf(Uint8Array.prototype).map.length, Object.getPrototypeOf(Uint8Array.prototype).filter.name); var g = Array.prototype.map.call(u, function (v) { return v * 100 }); print(Array.isArray(g), g.join(), Array.prototype.filter.call(u, function (v) { return v > 1 }).join()); class V extends Uint8Array { } print(new V([1, 2, 3]).map(function (v) { return v + 1 }) instanceof V);"##;

const TYPED_OUT: [&str; 5] = [
    r##"false false"##,
    r##"true 44,100,200 3:true,1:true,2:true"##,
    r##"3,2 1 filter"##,
    r##"true 300,100,200 3,2"##,
    r##"true"##,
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
    assert!(expected.len() > 500, "{} lines", expected.len());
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
            r##"make"##,
            r##"cb"##,
            r##"cb"##,
            r##"cb"##,
            r##"get"##,
            r##"lengthGetter"##,
            r##"make"##,
        ]
    );
}

/// A callback that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    for method in ["map", "filter"] {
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
    let methods = ["map", "filter"];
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
            let go = "false";
            // `map` makes its result first, and a length above 2 ** 32 - 1 is refused there.
            if method == "map" && body.contains("9007199254740991") {
                continue;
            }
            let body = body.replace(".M", &format!(".{method}")).replace("GO", go);
            let result = outcome(&body, 300_000);
            assert!(
                matches!(result, Err(Error::BudgetExceeded(_))),
                "{body}: {result:?}"
            );
        }
    }
}

/// `map` asks for an array of the length of the receiver before it reads an element, so a
/// length that no array has is an error that the script can catch, and no callback runs.
#[test]
fn a_length_no_array_has_is_a_range_error_before_any_callback() {
    let source = "var called = 0; try { Array.prototype.map.call({ length: 9007199254740991 }, \
                  function () { called++ }) } catch (e) { print(e.name, e.message, called) }";
    assert_eq!(
        lines(source),
        ["RangeError Array length must be a positive integer of safe magnitude. 0"]
    );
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
        "jsc_rs_array_transform_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 12);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "for (var m of ['map', 'filter']) { \
         var f = Array.prototype[m]; function again() { return f.call([1], again, 0) } \
         try { f.call([1], again, 0) } catch (e) { print(e.name, e.message) } }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."; 2]
    );
}
