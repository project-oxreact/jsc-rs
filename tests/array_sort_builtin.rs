// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.sort` and `toSorted` as functions of the realm, not as methods the compiler
//! knows by name. A call that names the method, `array.sort(compare)`, reads it from the
//! receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same function is the
//! value of `Array.prototype.sort` that script borrows with `call`, `apply`, `bind` and
//! `Reflect.apply`, aliases, and calls on a receiver that is not an array: an array-like, a
//! primitive, a typed array, an arguments object and a proxy. The sort itself is the one of
//! `tests/array_sort_access.rs`, which reads and writes the receiver in the order of the
//! pinned engine, and of `tests/array_comparators.rs`, which calls the comparator.
//!
//! The pinned engine checks the comparator before the receiver, then converts the receiver
//! with `ToObject`: a `TypeError` for `null` and `undefined`, a wrapper for a primitive, and a
//! typed array is an ordinary array-like to `Array.prototype.sort`.
//!
//! The exceptions of a comparator carry the frame of the native function in their stacks, as
//! `sort@[native code]` or `toSorted@[native code]`, at the call that reached the sort, however
//! the call was made.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_sort_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the sort itself throws (the engine gives host
//! errors no stack), the source position of a call through `bind` or on a `new` expression
//! (those differ for every function), and a receiver whose prototype is a proxy, which the
//! engine does not run. Running out of stack, of instructions or of room for the elements is
//! not a result: those are separate outcomes that the tests below assert, and never accept in
//! place of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_sort_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_sort_builtin/corpus.golden");

/// The functions as values, borrowed, bound, shadowed and deleted.
const VALUES: &str = r##"// 1. The methods are functions of Array.prototype, with the length and name of the engine, and
// they are not constructors.
var sort = Array.prototype.sort, toSorted = Array.prototype.toSorted;
print(typeof sort, sort.length, sort.name, typeof toSorted, toSorted.length, toSorted.name);
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'sort');
print(d.writable, d.enumerable, d.configurable, [].sort === sort, [].toSorted === toSorted);
try { new sort() } catch (e) { print(e.name, e.message) }
print(String(sort).replace(/\s+/g, ' '));
// 2. Borrowed with call, apply, bind and Reflect.apply, on arrays and on array-likes.
var desc = function (a, b) { return b - a };
print(sort.call([3, 1, 2]).join(), toSorted.call([3, 1, 2], desc).join());
print(sort.apply([3, 1, 2], [desc]).join(), toSorted.apply([3, 1, 2]).join());
var bound = sort.bind([3, 1, 2], desc);
print(bound().join(), toSorted.bind([2, 3, 1])().join(), Reflect.apply(sort, [3, 1, 2], [desc]).join());
var like = { length: 3, 0: 'b', 1: 'c', 2: 'a' };
print(sort.call(like) === like, like[0] + like[1] + like[2]);
var copy = toSorted.call({ length: 3, 0: 'b', 1: 'c', 2: 'a' });
print(Array.isArray(copy), copy.join(''));
print(sort.call(new Uint8Array([3, 1, 2])).join(), toSorted.call('cba').join(''));
// 3. The comparator is checked before the receiver.
try { sort.call(null, 5) } catch (e) { print(e.message) }
try { sort.call(null) } catch (e) { print(e.message) }
try { toSorted.call(undefined) } catch (e) { print(e.message) }
// 4. Shadowing, replacement and deletion are all seen by the call.
var a = [3, 1, 2];
a.sort = function () { return 'own' };
print(a.sort(), sort.call(a).join());
Array.prototype.toSorted = function () { return 'replaced' };
print([3, 1, 2].toSorted(), toSorted.call([3, 1, 2]).join());
Array.prototype.toSorted = toSorted;
delete Array.prototype.sort;
try { [3, 1, 2].sort() } catch (e) { print(e.name) }
Array.prototype.sort = sort;
print([3, 1, 2].sort().join());
"##;

const VALUES_OUT: [&str; 17] = [
    r##"function 1 sort function 1 toSorted"##,
    r##"true false true true true"##,
    r##"TypeError function is not a constructor (evaluating 'new sort()')"##,
    r##"function sort() { [native code] }"##,
    r##"1,2,3 3,2,1"##,
    r##"3,2,1 1,2,3"##,
    r##"3,2,1 1,2,3 3,2,1"##,
    r##"true abc"##,
    r##"true abc"##,
    r##"1,2,3 abc"##,
    r##"Array.prototype.sort requires the comparator argument to be a function or undefined"##,
    r##"null is not an object (evaluating 'sort.call(null)')"##,
    r##"Array.prototype.toSorted requires that |this| not be null or undefined"##,
    r##"own 1,2,3"##,
    r##"replaced 1,2,3"##,
    r##"TypeError"##,
    r##"1,2,3"##,
];

/// The stacks of the exceptions of comparators and getters, called in every way.
const COMPARATOR_STACKS: &str = r##"
function inner(a, b) { throw new Error('x') }
function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
function run(f) { try { f() } catch (e) { print(frames(e)) } }
var sort = Array.prototype.sort, toSorted = Array.prototype.toSorted;
run(function () { [2, 1].sort(inner) });
run(function () { sort.call([2, 1], inner) });
run(function () { toSorted.apply({ length: 2, 0: 2, 1: 1 }, [inner]) });
run(function () { Reflect.apply(toSorted, [2, 1], [inner]) });
run(function () { [2, 1].sort(function () { return [4, 3].toSorted(inner) }) });
run(function () { var a = [2, 1]; Object.defineProperty(a, 0, { get: function get() { throw new Error('g') }, configurable: true }); a.sort() });
"##;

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
    assert!(expected.len() > 400, "{} lines", expected.len());
}

#[test]
fn the_functions_are_borrowed_bound_and_shadowed_as_natively() {
    assert_eq!(lines(VALUES), VALUES_OUT);
}

/// The exception of a comparator names the native sort in its stack, whichever way the sort
/// was called, and the frames of the script around it are in place.
#[test]
fn comparator_exceptions_carry_the_native_frame() {
    assert_eq!(
        lines(COMPARATOR_STACKS),
        [
            "inner sort@native  run global code",
            "inner sort@native  run global code",
            "inner toSorted@native  run global code",
            "inner toSorted@native  run global code",
            "inner toSorted@native  sort@native  run global code",
            "get sort@native  run global code",
        ]
    );
}

/// A comparator that sorts again, through the borrowed function, until the stack is gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    for method in ["sort", "toSorted"] {
        let source = format!(
            "var f = Array.prototype.{method}; function deep() {{ return f.call([2, 1], function () {{ return deep() }}) }} deep()"
        );
        let result = outcome(&source, 50_000_000);
        assert!(
            matches!(result, Err(Error::StackOverflow)),
            "{method}: {result:?}"
        );
        let caught = format!(
            "var f = Array.prototype.{method}; function deep() {{ return f.call({{ length: 2, 0: 2, 1: 1 }}, function () {{ return deep() }}) }} \
             try {{ deep() }} catch (e) {{ print(e.name, e.message) }}"
        );
        assert_eq!(
            lines(&caught),
            ["RangeError Maximum call stack size exceeded."]
        );
    }
}

/// A comparator, a getter and a length that do not end use up the instruction budget through
/// the borrowed calls too. That is its own error.
#[test]
fn the_borrowed_calls_consume_the_instruction_budget() {
    for body in [
        "Array.prototype.sort.call([3, 2, 1], function () { for (;;) {} })",
        "Array.prototype.toSorted.apply([3, 2, 1], [function () { for (;;) {} }])",
        "Array.prototype.sort.bind({ length: 3, 0: 3, 1: 2, 2: 1 }, function () { for (;;) {} })()",
        "var a = [3, 2, 1]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); Array.prototype.sort.call(a)",
        "var p = new Proxy([3, 2, 1], { get: function (t, k, r) { for (;;) {} } }); Array.prototype.toSorted.call(p)",
        "Array.prototype.sort.call({ length: 100000000 })",
        "Array.prototype.sort.call({ length: 4294967295 })",
        "var f = Array.prototype.sort; f.call(new Proxy({ length: 4294967295 }, {}))",
    ] {
        let result = outcome(body, 2_000_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// A `toSorted` of more elements than a sort holds is refused, not sorted in part.
#[test]
fn more_elements_than_the_sort_holds_are_refused() {
    for body in [
        "Array.prototype.toSorted.call({ length: 2000000 })",
        "var f = Array.prototype.toSorted; f.call({ length: 1 << 21, 0: 1 })",
    ] {
        let result = outcome(body, 2_000_000);
        assert!(
            matches!(result, Err(Error::StringLimit)),
            "{body}: {result:?}"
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
        "jsc_rs_array_sort_builtin_{}_{number}.js",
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
    let stacks = compare_with_native(COMPARATOR_STACKS);
    assert_eq!(stacks.lines().count(), 6);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the
/// native shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "for (var m of ['sort', 'toSorted']) { var f = Array.prototype[m]; \
         function deep() { return f.call([2, 1], function () { return deep() }) } \
         try { deep() } catch (e) { print(e.name, e.message) } } \
         try { Array.prototype.toSorted.call({ length: 4294967296 }) } catch (e) { print(e.name) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        [
            "RangeError Maximum call stack size exceeded.",
            "RangeError Maximum call stack size exceeded.",
            "RangeError"
        ]
    );
}
