// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.toLocaleString` as a function of the realm, not as a method the compiler
//! knows by name. A call that names the method, `array.toLocaleString()`, reads it from the
//! receiver like any other call, so an override on the array or on `Array.prototype` and an
//! accessor are seen, and the same function is the value of `Array.prototype.toLocaleString`
//! that script borrows with `call`, `apply`, `bind` and `Reflect.apply`, aliases, and calls on
//! a receiver that is not an array: an array-like, a primitive and a proxy.
//!
//! The receiver is converted with `ToObject` (a `TypeError` for `null` and `undefined`), its
//! `length` is read, and each element is read with `Get` in turn: `undefined` and `null` are
//! empty, anything else has its own `toLocaleString` called with the two arguments of the call
//! and the result converted with `ToString` (so a result that is an object runs its `toString`),
//! and the pieces are joined by commas. A nested array runs this function again.
//!
//! A call on a plain array stays in place at the call site, and ends under the instructions it
//! always did for elements that are primitives. A call that is not that runs the function in a
//! frame, so that an exception carries `toLocaleString@[native code]` in its stack; a plain
//! array's call that stays in place does not, as before. A date in an array is not converted
//! (the engine limits the bytecode of its `toLocaleString`), which is the same limit as before,
//! and `String.prototype.toLocaleString` and `Object.prototype.toLocaleString` are not functions
//! that script can read (they belong to the string and object owners).
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_SOURCE=<source dir> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_locale_builtin -- --include-ignored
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
const CORPUS: &str = include_str!("array_locale_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_locale_builtin/corpus.golden");

/// The function as a value, borrowed, bound, shadowed and deleted, on every kind of receiver,
/// with the order of the reads and writes, the limits, proxies, the collector and the other
/// realm.
const VALUES: &str = r##"// 1. toLocaleString is a function of Array.prototype with the length and name of the engine, and not a constructor.
var original = Array.prototype.toLocaleString;
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'toLocaleString');
print(typeof original, original.length, original.name, d.writable, d.enumerable, d.configurable, [].toLocaleString === original);
try { new original() } catch (e) { print(e.name, e.message) }
// 2. An alias, call, apply, bind and Reflect.apply act on the receiver they are given.
var a = [1234.5, 'x']; var alias = a.toLocaleString;
print(alias.call(a), alias.apply([7], []), alias.bind([8, 9])(), Reflect.apply(original, [1234.5], []));
try { alias() } catch (e) { print(e.name, e.message) }
try { original.call(null) } catch (e) { print(e.name, e.message) }
try { original.call(undefined) } catch (e) { print(e.name, e.message) }
// 3. Array-likes and primitives are converted with ToObject.
print(original.call({ length: 2, 0: 'a', 1: 1234.5 }), original.call('ab'), original.call(7) === '', original.call({}) === '');
// 4. Each element's own toLocaleString is called with the two arguments, and its result is converted.
var log = []; var el = { toLocaleString: function (l, o) { log.push(String(l) + ':' + typeof o); return { toString: function () { return 'ts' } } } };
print([el, el].toLocaleString('de', {}), log.join());
print([null, undefined, 1, , 'z'].toLocaleString());
var el2 = { toLocaleString: function () { return Symbol() } }; try { [el2].toLocaleString() } catch (e) { print(e.name, e.message) }
try { [{ toLocaleString: 1 }].toLocaleString() } catch (e) { print(e.name, e.message) }
try { [1, { toLocaleString: function () { throw new RangeError('boom') } }].toLocaleString() } catch (e) { print(e.name, e.message) }
// 5. A replacement, an own property and a deletion are seen by the call.
var saved = Array.prototype.toLocaleString;
Array.prototype.toLocaleString = function () { return 'replaced' }; print([1].toLocaleString(), [[1], [2]].toLocaleString(), saved.call([[3]]));
Array.prototype.toLocaleString = saved;
var own = [1, 2]; own.toLocaleString = function () { return 'own' }; print(own.toLocaleString(), saved.call(own));
delete Array.prototype.toLocaleString; print([1, 2].toLocaleString()); Array.prototype.toLocaleString = saved;
// 6. A nested array runs its own toLocaleString, and an inherited element is read.
print([[1234.5, [2]], 3].toLocaleString());
Array.prototype[1] = 'inh'; print([0, , 2].toLocaleString()); delete Array.prototype[1];
// 7. The order of the reads: the length, then each element in turn.
var order = []; var obs = new Proxy({ length: 2, 0: 'a', 1: 'b' }, { get: function (t, k) { order.push('get ' + String(k)); return t[k] } });
print(original.call(obs), order.join(' | '));
// 8. A getter that runs script, and one that throws.
var gt = [1, 2, 3]; Object.defineProperty(gt, 1, { get: function () { gt.length = 1; return 'got' }, configurable: true }); print(gt.toLocaleString(), gt.length);
var th = [1, 2]; Object.defineProperty(th, 0, { get: function () { throw new RangeError('stop') }, configurable: true }); try { th.toLocaleString() } catch (e) { print(e.name, e.message) }
// 9. A spread, an optional call, a proxy and a typed array.
var o = { toLocaleString: function (l) { return 'L' + l } }; var ar = [o, o];
print(ar.toLocaleString(...['de']), ar?.toLocaleString('x'), ar.toLocaleString?.());
print(new Proxy([1234.5, 'p'], {}).toLocaleString(), new Uint8Array([1, 2, 3]).toLocaleString(), Uint8Array.prototype.toLocaleString === original);
// 10. The other realm: its own function, acting on a receiver of this one.
var g = createGlobalObject(); var gf = g.Array.prototype.toLocaleString;
print(gf !== original, gf.call([1234.5, 'z']), gf.call({ length: 1, 0: 5 }));
try { gf.call(null) } catch (e) { print(e instanceof g.TypeError, e instanceof TypeError) }
// 11. The collector between the elements keeps what is converted.
var held = []; for (var i = 0; i < 20; ++i) held.push({ toLocaleString: function () { return 'v' } }); var out = 0; for (var i = 0; i < 20; ++i) { out += held.toLocaleString().length; if (i % 5 === 0) gc() } fullGC(); print(out);"##;

const VALUES_OUT: [&str; 25] = [
    r##"function 0 toLocaleString true false true true"##,
    r##"TypeError function is not a constructor (evaluating 'new original()')"##,
    r##"1,234.5,x 7 8,9 1,234.5"##,
    r##"TypeError undefined is not an object (evaluating 'alias()')"##,
    r##"TypeError null is not an object (evaluating 'original.call(null)')"##,
    r##"TypeError undefined is not an object (evaluating 'original.call(undefined)')"##,
    r##"a,1,234.5 a,b true true"##,
    r##"ts,ts de:object,de:object"##,
    r##",,1,,z"##,
    r##"TypeError Cannot convert a symbol to a string"##,
    r##"TypeError toLocaleString is not callable"##,
    r##"RangeError boom"##,
    r##"replaced replaced replaced"##,
    r##"own 1,2"##,
    r##"1,2"##,
    r##"1,234.5,2,3"##,
    r##"0,inh,2"##,
    r##"a,b get length | get 0 | get 1"##,
    r##"1,got, 1"##,
    r##"RangeError stop"##,
    r##"Lde,Lde Lx,Lx Lundefined,Lundefined"##,
    r##"1,234.5,p 1,2,3 false"##,
    r##"true 1,234.5,z 5"##,
    r##"true false"##,
    r##"780"##,
];

/// The stacks of the exceptions of conversions, accessors and traps, called in every way.
const STACKS: &str = r##"function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
var f = Array.prototype.toLocaleString;
function boom() { throw new RangeError('stop') }
function withLength(get) { var o = { length: 2, 0: 'x', 1: 'y' }; Object.defineProperty(o, 'length', { get: get, configurable: true }); return o }
try { f.call(withLength(function lengthGetter() { boom() })) } catch (e) { print(frames(e)) }
try { f.call({ length: { valueOf: function lengthOf() { boom() } } }) } catch (e) { print(frames(e)) }
try { var o = { length: 2, 0: 'x' }; Object.defineProperty(o, 1, { get: function elementGetter() { boom() }, configurable: true }); f.call(o) } catch (e) { print(frames(e)) }
try { f.call({ length: 1, 0: { toLocaleString: function elementMethod() { boom() } } }) } catch (e) { print(frames(e)) }
try { f.apply(new Proxy([1, 2], { get: function trap() { boom() } }), []) } catch (e) { print(frames(e)) }
try { var viaMethod = { toLocaleString: f }; Object.defineProperty(viaMethod, 'length', { get: function lengthGetter() { boom() } }); viaMethod.toLocaleString() } catch (e) { print(frames(e)) }
try { f.bind(withLength(function lengthGetter() { boom() }))() } catch (e) { print(frames(e)) }
try { Reflect.apply(f, withLength(function lengthGetter() { boom() }), []) } catch (e) { print(frames(e)) }
try { (function outer() { f.call(withLength(function lengthGetter() { boom() })) })() } catch (e) { print(frames(e)) }
try { var a = [1, 2]; Object.defineProperty(a, 1, { get: function elementGetter() { boom() } }); a.toLocaleString() } catch (e) { print(frames(e)) }"##;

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
    assert!(expected.len() > 40, "{} lines", expected.len());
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
            r##"boom lengthGetter toLocaleString@native global code"##,
            r##"boom lengthOf toLocaleString@native global code"##,
            r##"boom elementGetter toLocaleString@native global code"##,
            r##"boom elementMethod toLocaleString@native global code"##,
            r##"boom trap toLocaleString@native global code"##,
            r##"boom lengthGetter toLocaleString@native global code"##,
            r##"boom lengthGetter toLocaleString@native global code"##,
            r##"boom lengthGetter toLocaleString@native global code"##,
            r##"boom lengthGetter toLocaleString@native outer global code"##,
            r##"boom elementGetter toLocaleString@native global code"##,
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    let source = "var f = Array.prototype.toLocaleString; var again = { get length() { return f.call(again) } }; f.call(again)";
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
        "Array.prototype.toLocaleString.call({ get length() { for (;;) {} } })",
        "Array.prototype.toLocaleString.call({ length: { valueOf: function () { for (;;) {} } } })",
        "Array.prototype.toLocaleString.apply({ get length() { for (;;) {} } }, [])",
        "Array.prototype.toLocaleString.bind({ get length() { for (;;) {} } })()",
        "var o = { length: 2 }; Object.defineProperty(o, 1, { get: function () { for (;;) {} } }); Array.prototype.toLocaleString.call(o)",
        "Array.prototype.toLocaleString.call({ length: 1, 0: { toLocaleString: function () { for (;;) {} } } })",
        "[{ toLocaleString: function () { for (;;) {} } }].toLocaleString()",
        "[{ toLocaleString: function () { return { toString: function () { for (;;) {} } } } }].toLocaleString()",
        "var p = new Proxy([1, 2], { get: function () { for (;;) {} } }); p.toLocaleString()",
        "var a = [1]; Object.defineProperty(a, 'toLocaleString', { get: function () { for (;;) {} } }); a.toLocaleString()",
        "var a = [1]; a.toLocaleString = function () { for (;;) {} }; a.toLocaleString()",
        "Array.prototype.toLocaleString.call({ length: 100000 })",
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
fn the_plain_locale_and_the_generic_algorithm_agree() {
    let source = "var f = Array.prototype.toLocaleString; var bad = 0; \
         function make(n, hole) { var a = []; for (var i = 0; i < n; ++i) { if (i !== hole) a[i] = i % 2 ? 'v' + i : i * 1000.5 } a.length = n; return a } \
         for (var n = 0; n < 7; ++n) for (var h = -1; h < 6; ++h) for (var k = 0; k < 3; ++k) { \
           var fast = make(n, h); var slow = new Proxy(make(n, h), {}); \
           if (fast.toLocaleString() !== f.call(slow)) bad++; \
           var arrays = [fast, [make(n, h), null], make(n, h)]; var proxies = [slow, [new Proxy(make(n, h), {}), null], new Proxy(make(n, h), {})]; \
           if (arrays.toLocaleString() !== f.call(proxies)) bad++ } \
         print(bad)";
    assert_eq!(lines(source), ["0"]);
}

/// A call on a plain array stays in place at the call site: these programs end under exactly
/// these budgets and not under one instruction fewer. A flat array of primitives used to end
/// under 7514 (the first program, now 8414: the result of an element's own `toLocaleString` is
/// converted by bytecode, so that an object result runs its `toString`), and an array with a
/// nested array under 5474 (the third, now 9074: the nested array runs the function).
#[test]
fn the_plain_calls_keep_their_instruction_budget() {
    for (source, budget) in [
        (
            "var a = [1,\"x\",3,null,5]; for (var i = 0; i < 60; ++i) { a.toLocaleString() }",
            8414,
        ),
        (
            "var o = { toLocaleString: function () { return 'v' } }; var a = [o, 1, 'x', null, o]; for (var i = 0; i < 40; ++i) { a.toLocaleString() } [].toLocaleString(); [[1]].toLocaleString(); class A extends Array {} var b = new A(); b.push(1, 2); b.toLocaleString();",
            6006,
        ),
        (
            "var a = [1,[2],3]; for (var i = 0; i < 60; ++i) { a.toLocaleString() }",
            9074,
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
        "jsc_rs_array_locale_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 10);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the native
/// shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "try { var f = Array.prototype.toLocaleString; var again = { get length() { return f.call(again) } }; f.call(again) } catch (e) { print(e.name, e.message) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded."]
    );
}
