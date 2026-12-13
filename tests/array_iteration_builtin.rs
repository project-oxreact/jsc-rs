// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.forEach`, `find`, `findIndex`, `findLast` and `findLastIndex` as functions of
//! the realm, not as methods the compiler knows by name. A call that names the method,
//! `array.find(callback)`, reads it from the receiver like any other call, so an override on
//! the array or on `Array.prototype`, a deletion, an accessor and a proxy `get` trap are all
//! seen, and the same function is the value of `Array.prototype.find` that script borrows with
//! `call`, `apply`, `bind` and `Reflect.apply`, aliases, and calls on a receiver that is not an
//! array: an array-like, a primitive, a typed array, an arguments object and a proxy. Because
//! they are properties of `Array.prototype`, `typeof [].find` is `"function"`, and a `with`
//! statement over an array finds `forEach` and does not find the names of
//! `Array.prototype[Symbol.unscopables]`, which include the four `find` methods.
//!
//! The typed array methods of the same names are other functions and keep their own code, and
//! so does the typed dispatch of a call on a view.
//!
//! All five convert the receiver with `ToObject` (a `TypeError` for `null` and `undefined`, a
//! wrapper for a primitive), read `length` and convert it, and only then check that the
//! callback is callable. The length is read once. Every index below it is then visited, in
//! ascending order, or descending for `findLast` and `findLastIndex`, and read when it is
//! reached, so a change made by a callback, a getter or a trap is seen by the indices that
//! follow:
//!
//! * `forEach` skips the indices that `HasProperty` does not find, including those that a
//!   callback has deleted.
//! * The `find` methods read every index, a hole as `undefined` (inherited indices
//!   included), and stop at the first callback result that is truthy.
//!
//! The callback gets `(element, index, receiver)` and `thisArg` as its `this`. The exceptions of
//! a getter, a trap, a conversion and the callback carry the frame of the native function in
//! their stacks, as `find@[native code]`. A call across realms acts on the receiver it is given
//! and throws the errors of the realm of the function.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_iteration_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives host
//! errors no stack); a receiver whose prototype is a proxy, which this engine does not support
//! for any method; `Function.prototype.caller` and `arguments.callee.caller`; and a walk over
//! an astronomical length of holes, which the pinned engine finishes at once for `forEach` on
//! an array and this engine ends in `Error::BudgetExceeded`, like every walk that runs out of
//! instructions. Running out of stack or of instructions is not a result: those are separate
//! outcomes that the tests below assert, and never accept in place of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_iteration_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_iteration_builtin/corpus.golden");

/// The functions as values, borrowed, bound, shadowed and deleted, with the access order, the
/// `with` statement, the typed arrays and the other realm.
const VALUES: &str = r##"// 1. The methods are functions of Array.prototype with the length and name of the engine, and
// they are not constructors. The find family is hidden from `with`, forEach is not.
var names = ['forEach', 'find', 'findIndex', 'findLast', 'findLastIndex'];
var originals = {};
names.forEach(function (name) { originals[name] = Array.prototype[name] });
print(names.map(function (name) {
    var f = Array.prototype[name], d = Object.getOwnPropertyDescriptor(Array.prototype, name);
    return [typeof f, f.length, f.name, d.writable, d.enumerable, d.configurable, [][name] === f, Array.prototype[Symbol.unscopables][name]].join(' ');
}).join('; '));
try { new originals.find(function () {}) } catch (e) { print(e.name, e.message) }
print(String(originals.forEach).replace(/\s+/g, ' '));
var array = [], find = 'Cocoa', forEach = 'Hidden';
with (array) { print(typeof find, find, typeof forEach) }
print(Object.keys(Array.prototype[Symbol.unscopables]).sort().join());
// 2. Borrowed with call, apply, bind and Reflect.apply, on arrays, array-likes and primitives.
var log = [];
function visit(v, i, a) { log.push(i + ':' + v); return false }
function flush() { var r = log.join(); log = []; return r }
print(originals.forEach.call(['a', 'b'], visit), flush());
print(originals.find.apply([5, 6, 7], [function (v) { return v > 5 }]), originals.findIndex.call([5, 6, 7], function (v) { return v > 5 }));
print(originals.findLast.bind([5, 6, 7])(function (v) { return v < 7 }), Reflect.apply(originals.findLastIndex, [5, 6, 7], [function (v) { return v < 7 }]));
var like = { length: 3, 0: 'x', 2: 'z' };
print(originals.find.call(like, visit), flush());
print(originals.forEach.call(like, visit), flush());
print(originals.findLast.call('abc', visit), flush());
print(originals.forEach.call(new String('ab'), function (v, i, a) { log.push(typeof a + (a instanceof String)) }), flush());
print(originals.findIndex.call(5, visit), flush() === '');
for (var bad of [null, undefined]) {
    try { originals.find.call(bad, visit) } catch (e) { print(e.name, e.message) }
}
// 3. Holes: forEach skips them, the find family reads them as undefined, and both read inherited
// indices.
var holey = [1, , 3];
holey.forEach(visit); print(flush());
holey.find(visit); print(flush());
holey.findLast(visit); print(flush());
Array.prototype[1] = 'inherited';
holey.forEach(visit); print(flush());
delete Array.prototype[1];
// 4. The order of the conversions and the checks, and the callback that is not a function.
var order = [];
var weird = { get length() { order.push('length'); return { valueOf: function () { order.push('valueOf'); return 0 } } } };
for (var name of names) {
    try { originals[name].call(weird, 5) } catch (e) { order.push(e.name + ': ' + e.message) }
}
print(order.join(' | '));
try { [1].find() } catch (e) { print(e.message) }
try { [].forEach({}) } catch (e) { print(e.message) }
// 5. The callback gets (element, index, array) and thisArg, and the length is read once.
var seen = [], marker = {};
[7].find(function (v, i, a) { seen.push(arguments.length, v, i, a.length, this === marker); return false }, marker);
print(seen.join());
var grow = [1, 2, 3];
grow.forEach(function (v, i) { if (i === 0) grow.push(4); log.push(v) });
print(flush(), grow.length);
var shrink = [1, 2, 3, 4];
print(shrink.find(function (v, i) { if (i === 0) shrink.length = 2; log.push(v); return false }), flush());
var deleted = [1, 2, 3];
deleted.forEach(function (v, i) { if (i === 0) delete deleted[1]; log.push(v) });
print(flush());
print([1, 2, 3, 4].findLast(function (v, i, a) { log.push(v); return v === 3 }), flush());
// 6. Getters, setters and proxies are seen in the order of the walk.
var traps = [];
var proxy = new Proxy([1, , 3], {
    has: function (t, k) { traps.push('has ' + k); return Reflect.has(t, k) },
    get: function (t, k, r) { traps.push('get ' + String(k)); return Reflect.get(t, k, r) },
});
proxy.forEach(function (v) { });
print(traps.join('; '));
traps = [];
originals.findLast.call(proxy, function (v) { return v === undefined });
print(traps.join('; '));
var throwing = [1, 2, 3];
Object.defineProperty(throwing, 1, { get: function () { throw new RangeError('element') }, configurable: true });
for (var name of names) {
    try { originals[name].call(throwing, function () { return false }) } catch (e) { print(name, e.name, e.message) }
}
// 7. Overrides, deletion and aliases of the methods themselves.
var own = [1, 2, 3];
own.find = function () { return 'own' };
print(own.find(), originals.find.call(own, function (v) { return v === 2 }));
var saved = Array.prototype.forEach;
Array.prototype.forEach = function () { return 'replaced' };
print([1].forEach(), saved.call([1], function () { }));
delete Array.prototype.forEach;
try { [1].forEach(function () { }) } catch (e) { print(e.name) }
Array.prototype.forEach = saved;
Array.prototype.findIndex = Array.prototype.reverse;
print([1, 2, 3].findIndex(function () { return true }).join());
Array.prototype.findIndex = originals.findIndex;
var alias = [1, 2, 3].find;
print(alias === originals.find, alias.call([4, 5], function (v) { return v === 5 }));
// 8. Typed arrays have functions of their own, and the generic ones read them as array-likes.
var typed = new Uint8Array([3, 1, 2]);
print(Uint8Array.prototype.find === originals.find, Uint8Array.prototype.forEach === originals.forEach);
print(typed.find(function (v) { return v < 3 }), typed.findLastIndex(function (v) { return v > 1 }), originals.find.call(typed, function (v) { return v < 2 }));
print(originals.forEach.call(typed, visit), flush());
try { Uint8Array.prototype.find.call([1], visit) } catch (e) { print(e.name) }
// 9. Another realm has its own functions, and a call made across realms acts on the receiver it
// is given, calls back with the receiver it converted, and throws the errors of the realm of
// the function.
var other = createGlobalObject();
print(other.Array.prototype.find === originals.find, other.Array.prototype.find.length, other.Array.prototype.forEach.name);
print(other.Array.prototype.find.call([1, 2], function (v) { return v === 2 }), originals.findLastIndex.call(new other.Array(1, 2), function (v) { return v === 1 }));
try { other.Array.prototype.forEach.call(null, visit) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { originals.forEach.call([1], 5) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
other.Array.prototype.forEach.call(5, function (v, i, a) { print(a instanceof other.Number, a instanceof Number) });
other.Array.prototype.forEach.call('s', function (v, i, a) { print(a instanceof other.String, a instanceof String) });
"##;

const VALUES_OUT: [&str; 48] = [
    r##"function 1 forEach true false true true ; function 1 find true false true true true; function 1 findIndex true false true true true; function 1 findLast true false true true true; function 1 findLastIndex true false true true true"##,
    r##"TypeError function is not a constructor (evaluating 'new originals.find(function () {})')"##,
    r##"function forEach() { [native code] }"##,
    r##"string Cocoa function"##,
    r##"at,copyWithin,entries,fill,find,findIndex,findLast,findLastIndex,flat,flatMap,includes,keys,toReversed,toSorted,toSpliced,values"##,
    r##"undefined 0:a,1:b"##,
    r##"6 1"##,
    r##"6 1"##,
    r##"undefined 0:x,1:undefined,2:z"##,
    r##"undefined 0:x,2:z"##,
    r##"undefined 2:c,1:b,0:a"##,
    r##"undefined objecttrue,objecttrue"##,
    r##"-1 true"##,
    r##"TypeError Array.prototype.find requires that |this| not be null or undefined"##,
    r##"TypeError Array.prototype.find requires that |this| not be null or undefined"##,
    r##"0:1,2:3"##,
    r##"0:1,1:undefined,2:3"##,
    r##"2:3,1:undefined,0:1"##,
    r##"0:1,1:inherited,2:3"##,
    r##"length | valueOf | TypeError: Array.prototype.forEach callback must be a function | length | valueOf | TypeError: Array.prototype.find callback must be a function | length | valueOf | TypeError: Array.prototype.findIndex callback must be a function | length | valueOf | TypeError: Array.prototype.findLast callback must be a function | length | valueOf | TypeError: Array.prototype.findLastIndex callback must be a function"##,
    r##"Array.prototype.find callback must be a function"##,
    r##"Array.prototype.forEach callback must be a function"##,
    r##"3,7,0,1,true"##,
    r##"1,2,3 4"##,
    r##"undefined 1,2,,"##,
    r##"1,3"##,
    r##"3 4,3"##,
    r##"get forEach; get length; has 0; get 0; has 1; has 2; get 2"##,
    r##"get length; get 2; get 1"##,
    r##"forEach RangeError element"##,
    r##"find RangeError element"##,
    r##"findIndex RangeError element"##,
    r##"findLast RangeError element"##,
    r##"findLastIndex RangeError element"##,
    r##"own 2"##,
    r##"replaced undefined"##,
    r##"TypeError"##,
    r##"3,2,1"##,
    r##"true 5"##,
    r##"false false"##,
    r##"1 2 1"##,
    r##"undefined 0:3,1:1,2:2"##,
    r##"TypeError"##,
    r##"false 1 forEach"##,
    r##"2 0"##,
    r##"true false"##,
    r##"false true"##,
    r##"true false"##,
];

/// The stacks of the exceptions of callbacks, getters and length reads, called in every way.
const STACKS: &str = r##"
function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
function run(f) { try { f() } catch (e) { print(frames(e)) } }
function cb() { throw new Error('cb') }
function quiet() { return false }
var elements = [1, 2];
var lengthy = {};
Object.defineProperty(lengthy, 'length', { get: function lengthGetter() { throw new Error('length') } });
Object.defineProperty(elements, 1, { get: function get() { throw new Error('g') }, configurable: true });
['forEach', 'find', 'findIndex', 'findLast', 'findLastIndex'].forEach(function (name) {
    var f = Array.prototype[name];
    run(function () { [1, 2][name](cb) });
    run(function () { f.call([1], cb) });
    run(function () { f.apply([1], [cb]) });
    run(function () { Reflect.apply(f, elements, [quiet]) });
    run(function () { f.call(lengthy, quiet) });
});
"##;

/// The typed array methods of the same names, called on a view and through `Array.prototype`.
const TYPED: &str = r##"var u = new Uint8Array([3, 1, 2]); var seen = []; print(Uint8Array.prototype.find === Array.prototype.find, Uint8Array.prototype.forEach === Array.prototype.forEach); print(u.find(function (v) { return v < 3 }), u.findIndex(function (v) { return v < 3 }), u.findLast(function (v) { return v < 3 }), u.findLastIndex(function (v) { return v < 3 }), u.forEach(function (v, i, a) { seen.push(v + ':' + (a === u)) }), seen.join()); print(Array.prototype.find.call(u, function (v) { return v < 2 }), Object.getPrototypeOf(Uint8Array.prototype).find.length, Object.getPrototypeOf(Uint8Array.prototype).forEach.name); var b = new ArrayBuffer(4, { maxByteLength: 8 }); var r = new Uint8Array(b); r.set([1, 2, 3, 4]); var out = []; r.forEach(function (v, i) { if (i === 0) b.resize(2); out.push(v) }); print(out.join()); out = []; b.resize(4); r.set([1, 2, 3, 4]); Array.prototype.forEach.call(r, function (v, i) { if (i === 0) b.resize(2); out.push(v) }); print(out.join());"##;

const TYPED_OUT: [&str; 5] = [
    r##"false false"##,
    r##"1 1 2 2 undefined 3:true,1:true,2:true"##,
    r##"1 1 forEach"##,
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
    assert!(expected.len() > 1500, "{} lines", expected.len());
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
            r##"cb forEach@native  run  forEach@native global code"##,
            r##"cb forEach@native  run  forEach@native global code"##,
            r##"cb forEach@native  run  forEach@native global code"##,
            r##"get forEach@native  run  forEach@native global code"##,
            r##"lengthGetter forEach@native  run  forEach@native global code"##,
            r##"cb find@native  run  forEach@native global code"##,
            r##"cb find@native  run  forEach@native global code"##,
            r##"cb find@native  run  forEach@native global code"##,
            r##"get find@native  run  forEach@native global code"##,
            r##"lengthGetter find@native  run  forEach@native global code"##,
            r##"cb findIndex@native  run  forEach@native global code"##,
            r##"cb findIndex@native  run  forEach@native global code"##,
            r##"cb findIndex@native  run  forEach@native global code"##,
            r##"get findIndex@native  run  forEach@native global code"##,
            r##"lengthGetter findIndex@native  run  forEach@native global code"##,
            r##"cb findLast@native  run  forEach@native global code"##,
            r##"cb findLast@native  run  forEach@native global code"##,
            r##"cb findLast@native  run  forEach@native global code"##,
            r##"get findLast@native  run  forEach@native global code"##,
            r##"lengthGetter findLast@native  run  forEach@native global code"##,
            r##"cb findLastIndex@native  run  forEach@native global code"##,
            r##"cb findLastIndex@native  run  forEach@native global code"##,
            r##"cb findLastIndex@native  run  forEach@native global code"##,
            r##"get findLastIndex@native  run  forEach@native global code"##,
            r##"lengthGetter findLastIndex@native  run  forEach@native global code"##,
        ]
    );
}

/// A callback that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    for method in ["forEach", "find", "findIndex", "findLast", "findLastIndex"] {
        let source = format!(
            "var f = Array.prototype.{method}; function again() {{ return f.call([1], again) }}; \
             f.call([1], again)"
        );
        let result = outcome(&source, 50_000_000);
        assert!(
            matches!(result, Err(Error::StackOverflow)),
            "{method}: {result:?}"
        );
        let caught = format!(
            "var f = Array.prototype.{method}; function again() {{ return f.call([1], again) }}; \
             try {{ f.call([1], again) }} catch (e) {{ print(e.name, e.message) }}"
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
    let methods = ["forEach", "find", "findIndex", "findLast", "findLastIndex"];
    // Only `forEach` asks whether an index is there before it reads it.
    let has_trap = "var p = new Proxy([1, 2, 3], { has: function () { for (;;) {} } }); \
                    Array.prototype.forEach.call(p, function () {})";
    assert!(matches!(
        outcome(has_trap, 300_000),
        Err(Error::BudgetExceeded(_))
    ));
    for method in methods {
        for body in [
            "Array.prototype.M.call([1, 2, 3], function () { for (;;) {} })",
            "[1, 2, 3].M(function () { for (;;) {} })",
            "Array.prototype.M.apply([1, 2, 3], [function () { for (;;) {} }])",
            "Array.prototype.M.bind([1, 2, 3], function () { for (;;) {} })()",
            "var a = [1, 2, 3]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); a.M(function () { return false })",
            "var o = { get length() { for (;;) {} } }; Array.prototype.M.call(o, function () {})",
            "var o = { length: { valueOf: function () { for (;;) {} } } }; Array.prototype.M.call(o, function () {})",
            "var p = new Proxy([1, 2, 3], { get: function () { for (;;) {} } }); Array.prototype.M.call(p, function () {})",
            // Ranges of objects that are not arrays, walked one index at a time.
            "Array.prototype.M.call({ length: 100000000 }, function () { return false })",
            "Array.prototype.M.call({ length: 9007199254740991 }, function () { return false })",
            "var a = []; a.length = 4294967295; Array.prototype.M.call(a, function () { return false })",
            "var a = []; a.length = 4294967295; a.M(function () { return false })",
        ] {
            let body = body.replace(".M", &format!(".{method}"));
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
        "jsc_rs_array_iteration_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 25);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "for (var m of ['forEach', 'find', 'findIndex', 'findLast', 'findLastIndex']) { \
         var f = Array.prototype[m]; function again() { return f.call([1], again) } \
         try { f.call([1], again) } catch (e) { print(e.name, e.message) } }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."; 5]
    );
}
