// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.slice` as a function of the realm, not as a method the compiler knows by
//! name. A call that names the method, `array.slice(1)`, reads it from the receiver like any
//! other call, so an override on the array or on `Array.prototype`, a deletion, an accessor and
//! a proxy `get` trap are all seen, and the same function is the value of
//! `Array.prototype.slice` that script borrows with `call`, `apply`, `bind` and `Reflect.apply`,
//! aliases, and calls on a receiver that is not an array: an array-like, a primitive, a typed
//! array, an arguments object and a proxy. The typed array `slice` is another function and
//! keeps its own code, and so does the string one.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`), its
//! `length` is read and converted, then the start and the end, in that order. The result is
//! made with `ArraySpeciesCreate` before any element is read: for a receiver that `IsArray` (a
//! proxy of an array included) the `constructor` is read, and the species of it, and what is
//! not an object or not a constructor is a `TypeError`; for any other receiver, or when the
//! constructor is the `Array` of another realm or the species is `undefined` or `null`, the
//! result is a plain array of the realm of the function, and a count above 2 ** 32 - 1 is a
//! `RangeError`. Every index of the range is then looked up afresh, so a getter that deletes a
//! later element, adds one or shortens the array is seen by the indices that follow; a hole
//! stays a hole, an inherited index becomes an own one, and the elements are stored with
//! `CreateDataPropertyOrThrow`, whose refusal is the `TypeError` of the pinned engine. The
//! length of the result is set last. A plain array with number arguments is still copied in
//! one step by the host method, which the frame tries before the generic algorithm.
//!
//! The exceptions of a conversion, a getter, a trap and a constructor carry the frame of the
//! native function in their stacks, as `slice@[native code]`. A call across realms acts on the
//! receiver it is given, throws the errors of the realm of the function and makes its array in
//! that realm, unless the species names the `Array` of another one. A result that holds the
//! only reference to what was read survives a collection.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_slice_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives host
//! errors no stack), and a copy of an astronomical range of holes, which this engine ends in
//! `Error::BudgetExceeded`, like every walk that runs out of instructions. Running out of stack
//! or of instructions is not a result: those are separate outcomes that the tests below
//! assert, and never accept in place of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_slice_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_slice_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, with the species
/// constructor, the access order, typed arrays, proxies, the collector and the other realm.
const VALUES: &str = r##"// 1. slice is a function of Array.prototype with the length and name of the engine, and it is
// not a constructor.
var original = Array.prototype.slice;
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'slice');
print(typeof original, original.length, original.name, d.writable, d.enumerable, d.configurable, [].slice === original);
try { new original() } catch (e) { print(e.name, e.message) }
print(String(original).replace(/\s+/g, ' '), Array.prototype[Symbol.unscopables].slice);
print(Uint8Array.prototype.slice === original, 'abc'.slice === original);
function show(a) { var r = []; for (var i = 0; i < a.length; ++i) r.push(i in a ? String(a[i]) : '-'); return r.join() + '|' + a.length }
var log = [];
function flush() { var r = log.join(); log = []; return r }
// 2. Sparse arrays stay sparse, an inherited index becomes an own one, and only the range is read.
print(show([1, , 3, , 5].slice(1, 4)), show(new Array(4).slice(1)), show([1, 2, 3].slice(-2)));
Array.prototype[1] = 'inherited';
var holey = [0, , 2].slice();
print(show(holey), holey.hasOwnProperty(1));
delete Array.prototype[1];
var sparse = [];
sparse[3] = 'x';
sparse.length = 6;
print(show(sparse.slice(2)), show(sparse.slice(0, 3)));
// 3. Borrowed, bound, aliased and applied.
var like = { length: 4, 0: 'a', 2: 'c', 3: 'd' };
print(show(original.call(like, 1)), show(original.call('abcd', 1, 3)), show(original.call(5)));
print(show(original.apply([1, 2, 3], [1])), show(original.bind([1, 2, 3], 2)()), show(Reflect.apply(original, [4, 5, 6], [0, 2])));
(function () { print(show(original.call(arguments, 1)), show(Array.prototype.slice.apply(arguments, [2]))) })(1, 2, 3);
for (var bad of [null, undefined]) {
    try { original.call(bad) } catch (e) { print(e.name, e.message) }
}
var nothing = null;
try { nothing.slice(0) } catch (e) { print(e.name, e.message) }
var alias = [].slice;
print(alias === original, show(alias.call([3, 4], 1)));
// 4. The order of the reads: length, start, end, then the species, then the elements.
var order = [];
var source = new Proxy([10, 20, 30], {
    get: function (t, k, r) { order.push('get ' + String(k)); return Reflect.get(t, k, r) },
    has: function (t, k) { order.push('has ' + String(k)); return Reflect.has(t, k) },
});
var start = { valueOf: function () { order.push('start'); return 0 } };
var end = { valueOf: function () { order.push('end'); return 2 } };
var result = original.call(source, start, end);
print(order.join(' | '), show(result));
// 5. The species constructor.
class Tracked extends Array { constructor(...args) { super(...args); log.push('new ' + args.join('/')) } }
var tracked = Tracked.from([1, 2, 3, 4]);
log = [];
var copy = tracked.slice(1, 3);
print(copy instanceof Tracked, show(copy), flush());
class Plain extends Array { static get [Symbol.species]() { return Array } }
var plain = Plain.from([1, 2]).slice();
print(plain instanceof Plain, Array.isArray(plain), Object.getPrototypeOf(plain) === Array.prototype);
var odd = [1, 2, 3];
odd.constructor = { [Symbol.species]: function (length) { this.made = length } };
var made = odd.slice(1);
print(made.made, made[0], made[1], made.length);
for (var species of [5, {}, function () {}.bind()]) {
    var bad = [1];
    bad.constructor = { [Symbol.species]: species };
    try { bad.slice(); print('ok') } catch (e) { print(e.name, e.message) }
}
var undef = [1, 2];
undef.constructor = undefined;
print(show(undef.slice(1)));
var number = [1];
number.constructor = 5;
try { number.slice() } catch (e) { print(e.name, e.message) }
function Frozen() { return Object.freeze({}) }
var refusing = [1];
refusing.constructor = { [Symbol.species]: Frozen };
try { refusing.slice() } catch (e) { print(e.name, e.message) }
function Fixed() { var o = {}; Object.defineProperty(o, 0, { value: 'fixed' }); return o }
var pinned = [1];
pinned.constructor = { [Symbol.species]: Fixed };
try { pinned.slice() } catch (e) { print(e.name, e.message) }
try { original.call({ length: 4294967296 }, 0, 4294967296) } catch (e) { print(e.name, e.message) }
print(show(original.call({ length: 4294967296, 4294967295: 'last' }, 4294967295)));
var sets = [];
function Counting() { var o = {}; Object.defineProperty(o, 'length', { set: function (v) { sets.push('length=' + v) } }); return o }
var counted = [1, 2, 3];
counted.constructor = { [Symbol.species]: Counting };
counted.slice(0, 2);
print(sets.join());
// 6. Conversions that change the array while slice reads it.
var shrinking = [1, 2, 3, 4];
print(show(shrinking.slice({ valueOf: function () { shrinking.length = 2; return 0 } })), show(shrinking));
var growing = [1, 2, 3];
print(show(growing.slice(0, { valueOf: function () { growing.push(4); return 3 } })), growing.length);
var deleting = [1, 2, 3];
Object.defineProperty(deleting, 0, { get: function () { delete deleting[1]; return 'zero' }, configurable: true });
print(show(deleting.slice()));
var frozen = Object.freeze([1, 2, 3]);
print(show(frozen.slice(1)), Object.isFrozen(frozen.slice(1)));
// 7. Getters and traps that throw, and the proxies on the way.
var thrower = [1, 2, 3];
Object.defineProperty(thrower, 1, { get: function () { throw new RangeError('element') }, configurable: true });
try { original.call(thrower) } catch (e) { print(e.name, e.message) }
print(Array.isArray(new Proxy([1, 2], {}).slice()), show(new Proxy([1, 2, 3], {}).slice(1)));
var revocable = Proxy.revocable([1, 2], {});
revocable.revoke();
try { original.call(revocable.proxy) } catch (e) { print(e.name) }
try { original.call([1], Symbol()) } catch (e) { print(e.name, e.message) }
try { original.call([1], 0, 1n) } catch (e) { print(e.name, e.message) }
// 8. Typed arrays have a slice of their own, and the generic one reads them as array-likes.
var typed = new Uint8Array([3, 1, 2, 4]);
var typedSlice = typed.slice(1, 3);
print(typedSlice instanceof Uint8Array, typedSlice.join(), Array.isArray(original.call(typed, 1, 3)), show(original.call(typed, 1, 3)));
class Narrow extends Uint8Array { }
print(new Narrow([1, 2, 3]).slice(1) instanceof Narrow);
// 9. The collector runs while only the result holds what the walk read.
var objects = [{ v: 1 }, { v: 2 }, { v: 3 }, { v: 4 }];
var picked = objects.slice({ valueOf: function () { gc(); return 1 } }, 3);
objects.length = 0;
fullGC();
print(picked.map(function (o) { return o.v }).join());
var big = Array.from({ length: 50 }, function (_, i) { return { i: i } });
var tail = big.slice(40);
big.length = 0;
gc();
print(tail.length, tail[0].i, tail[9].i);
// 10. Overrides and deletion of the method itself.
var own = [1, 2, 3];
own.slice = function () { return 'own' };
print(own.slice(), show(original.call(own, 1)));
Array.prototype.slice = function () { return 'replaced' };
print([1].slice(), show(original.call([1, 2], 1)));
delete Array.prototype.slice;
try { [1].slice() } catch (e) { print(e.name) }
print(typeof [].slice, 'slice' in []);
Array.prototype.slice = original;
Array.prototype.slice = Array.prototype.reverse;
print(show([1, 2, 3].slice()));
Array.prototype.slice = original;
// 11. Another realm has its own function, and the array it makes is of the realm it runs in.
var other = createGlobalObject();
print(other.Array.prototype.slice === original, other.Array.prototype.slice.length, other.Array.prototype.slice.name);
var fromOther = other.Array.prototype.slice.call([1, 2, 3], 1);
print(Object.getPrototypeOf(fromOther) === Array.prototype, Object.getPrototypeOf(fromOther) === other.Array.prototype);
var ofOther = original.call(new other.Array(1, 2, 3), 1);
print(Object.getPrototypeOf(ofOther) === other.Array.prototype, show(ofOther));
var aimed = [1, 2];
aimed.constructor = { [Symbol.species]: other.Array };
print(Object.getPrototypeOf(aimed.slice()) === other.Array.prototype);
var named = [1, 2];
named.constructor = other.Array;
print(Object.getPrototypeOf(named.slice()) === Array.prototype);
try { other.Array.prototype.slice.call(null) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { original.call([1], Symbol()) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { other.Array.prototype.slice.call({ length: 4294967296 }, 0, 4294967296) } catch (e) { print(e instanceof other.RangeError, e instanceof RangeError) }
"##;

const VALUES_OUT: [&str; 54] = [
    r##"function 2 slice true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new original()')"##,
    r##"function slice() { [native code] } undefined"##,
    r##"false false"##,
    r##"-,3,-|3 -,-,-|3 2,3|2"##,
    r##"0,inherited,2|3 true"##,
    r##"-,x,-,-|4 -,-,-|3"##,
    r##"-,c,d|3 b,c|2 |0"##,
    r##"2,3|2 3|1 4,5|2"##,
    r##"2,3|2 3|1"##,
    r##"TypeError null is not an object (evaluating 'original.call(bad)')"##,
    r##"TypeError undefined is not an object (evaluating 'original.call(bad)')"##,
    r##"TypeError null is not an object (evaluating 'nothing.slice')"##,
    r##"true 4|1"##,
    r##"get length | start | end | get constructor | has 0 | get 0 | has 1 | get 1 10,20|2"##,
    r##"true 2,3|2 new 2"##,
    r##"false true true"##,
    r##"2 2 3 2"##,
    r##"TypeError Species construction did not get a valid constructor"##,
    r##"TypeError Species construction did not get a valid constructor"##,
    r##"ok"##,
    r##"2|1"##,
    r##"TypeError Species construction did not get a valid constructor"##,
    r##"TypeError Attempting to define property on object that is not extensible."##,
    r##"TypeError Attempting to change configurable attribute of unconfigurable property."##,
    r##"RangeError Length exceeded the maximum array length"##,
    r##"last|1"##,
    r##"length=2"##,
    r##"1,2,-,-|4 1,2|2"##,
    r##"1,2,3|3 4"##,
    r##"zero,-,3|3"##,
    r##"2,3|2 false"##,
    r##"RangeError element"##,
    r##"true 2,3|2"##,
    r##"TypeError"##,
    r##"TypeError Cannot convert a symbol to a number"##,
    r##"TypeError Conversion from 'BigInt' to 'number' is not allowed."##,
    r##"true 1,2 true 1,2|2"##,
    r##"true"##,
    r##"2,3"##,
    r##"10 40 49"##,
    r##"own 2,3|2"##,
    r##"replaced 2|1"##,
    r##"TypeError"##,
    r##"undefined false"##,
    r##"3,2,1|3"##,
    r##"false 2 slice"##,
    r##"false true"##,
    r##"false 2,3|2"##,
    r##"true"##,
    r##"true"##,
    r##"true false"##,
    r##"false true"##,
    r##"true false"##,
];

/// The stacks of the exceptions of conversions, getters, species constructors and length reads,
/// called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
function run(f) { try { f() } catch (e) { print(frames(e)) } }
var elements = [1, 2];
Object.defineProperty(elements, 1, { get: function get() { throw new Error('g') }, configurable: true });
var made = [1];
made.constructor = { [Symbol.species]: function make() { throw new Error('species') } };
var lengthy = {};
Object.defineProperty(lengthy, 'length', { get: function lengthGetter() { throw new Error('length') } });
var converting = { valueOf: function convert() { throw new Error('convert') } };
var f = Array.prototype.slice;
run(function () { [1, 2].slice(converting) });
run(function () { [1, 2].slice(0, converting) });
run(function () { f.call([1], converting) });
run(function () { f.apply([1], [0, converting]) });
run(function () { f.bind([1], converting)() });
run(function () { Reflect.apply(f, elements, []) });
run(function () { f.call(lengthy) });
run(function () { f.call(made) });
run(function () { elements.slice() });
"##;

/// The typed array method of the same name, called on a view and through `Array.prototype`.
const TYPED: &str = r##"var u = new Uint8Array([3, 1, 2, 4]); print(Uint8Array.prototype.slice === Array.prototype.slice, Object.getPrototypeOf(Uint8Array.prototype).slice.length, Object.getPrototypeOf(Uint8Array.prototype).slice.name); var s = u.slice(1, 3); print(s instanceof Uint8Array, s.join(), s.length); var g = Array.prototype.slice.call(u, 1, 3); print(Array.isArray(g), g.join()); class V extends Uint8Array { } print(new V([1, 2, 3]).slice(1) instanceof V, 'abcd'.slice(1, 3), 'abcd'.slice === Array.prototype.slice);"##;

const TYPED_OUT: [&str; 4] = [
    r##"false 2 slice"##,
    r##"true 1,2 2"##,
    r##"true 1,2"##,
    r##"true bc false"##,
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
    assert!(expected.len() > 250, "{} lines", expected.len());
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
            r##"convert slice@native  run global code"##,
            r##"convert slice@native  run global code"##,
            r##"convert slice@native  run global code"##,
            r##"convert slice@native  run global code"##,
            r##"convert slice@native  run global code"##,
            r##"get slice@native  run global code"##,
            r##"lengthGetter slice@native  run global code"##,
            r##"make slice@native  run global code"##,
            r##"get slice@native  run global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.slice; var again = { valueOf: function () { return f.call([1], again) } }; f.call([1], again)";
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
        "Array.prototype.slice.call([1, 2, 3], { valueOf: function () { for (;;) {} } })",
        "[1, 2, 3].slice({ valueOf: function () { for (;;) {} } })",
        "[1, 2, 3].slice(0, { valueOf: function () { for (;;) {} } })",
        "Array.prototype.slice.apply([1, 2, 3], [{ valueOf: function () { for (;;) {} } }])",
        "Array.prototype.slice.bind([1, 2, 3], { valueOf: function () { for (;;) {} } })()",
        "var a = [1, 2, 3]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); a.slice()",
        "var o = { get length() { for (;;) {} } }; Array.prototype.slice.call(o)",
        "var o = { length: { valueOf: function () { for (;;) {} } } }; Array.prototype.slice.call(o)",
        "var p = new Proxy([1, 2, 3], { get: function () { for (;;) {} } }); Array.prototype.slice.call(p)",
        "var p = new Proxy([1, 2, 3], { has: function () { for (;;) {} } }); Array.prototype.slice.call(p)",
        "var a = [1]; a.constructor = { [Symbol.species]: function () { for (;;) {} } }; a.slice()",
        "var a = [1]; Object.defineProperty(a, 'constructor', { get: function () { for (;;) {} } }); a.slice()",
        // Ranges of objects that are not arrays, walked one index at a time.
        "Array.prototype.slice.call({ length: 100000000 })",
        "Array.prototype.slice.call({ length: 4294967295 }, 0)",
    ] {
        let result = outcome(body, 20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The copy of a plain array stays one host step, and nothing the script can see differs from
/// the generic algorithm: the same result for every plain range the corpus has no line for.
#[test]
fn the_plain_copy_and_the_generic_algorithm_agree() {
    let source = "var f = Array.prototype.slice; var bad = 0; \
         for (var n = 0; n < 6; ++n) { var a = []; for (var i = 0; i < n; ++i) a.push(i * 10); \
           for (var s = -7; s <= 7; ++s) for (var e = -7; e <= 7; ++e) { \
             var fast = a.slice(s, e); var slow = f.call({ length: n, get 0() { return a[0] }, \
               1: a[1], 2: a[2], 3: a[3], 4: a[4], 5: a[5] }, s, e); \
             if (fast.join() !== slow.join() || fast.length !== slow.length) bad++ } } print(bad)";
    assert_eq!(lines(source), ["0"]);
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
        "jsc_rs_array_slice_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 9);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "var f = Array.prototype.slice; var again = { valueOf: function () { return f.call([1], again) } }; try { f.call([1], again) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
