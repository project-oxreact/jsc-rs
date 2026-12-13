// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.reverse` and `toReversed` as functions of the realm, not as methods the
//! compiler knows by name. A call that names the method, `array.reverse()`, reads it from the
//! receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same function is the
//! value of `Array.prototype.reverse` that script borrows with `call`, `apply`, `bind` and
//! `Reflect.apply`, aliases, and calls on a receiver that is not an array: an array-like, a
//! primitive, a typed array, an arguments object and a proxy. The typed array methods of the
//! same names are other functions and keep their own code.
//!
//! Both methods convert the receiver with `ToObject` (a `TypeError` for `null` and
//! `undefined`, a wrapper for a primitive, whose indices cannot be written). An array of data
//! elements with no indexed property on its prototype chain is reversed or copied by the host.
//! Any other receiver is read and written by bytecode in the order of the pinned engine:
//!
//! * `reverse` reads `length` once, then for each pair `HasProperty` and `Get` of the lower
//!   index, then of the upper one. A pair with neither present is left alone. Otherwise each
//!   end is `Set` to the value of the other, or deleted when the other is absent, and a
//!   write or a delete that is refused is a `TypeError`.
//! * `toReversed` reads the length (a `RangeError` above 2 ** 32 - 1), then `Get`s each index
//!   from the end, with no `HasProperty`, so a hole reads through the prototype chain and is
//!   present in the copy.
//!
//! The exceptions of a getter, a setter and a trap carry the frame of the native function in
//! their stacks, as `reverse@[native code]` or `toReversed@[native code]`.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_reverse_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives
//! host errors no stack), and a length of 2 ** 32 or more that is not a `toReversed` refusal,
//! where the pinned engine walks the whole length and this engine ends the loop in
//! `Error::BudgetExceeded`. Running out of stack, of instructions or of room for the elements
//! is not a result: those are separate outcomes that the tests below assert, and never accept
//! in place of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_reverse_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_reverse_builtin/corpus.golden");

/// The functions as values, borrowed, bound, shadowed and deleted, with the access order.
const VALUES: &str = r##"// 1. The methods are functions of Array.prototype with the length and name of the engine, and
// they are not constructors.
var reverse = Array.prototype.reverse, toReversed = Array.prototype.toReversed;
print(typeof reverse, reverse.length, reverse.name, typeof toReversed, toReversed.length, toReversed.name);
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'reverse');
print(d.writable, d.enumerable, d.configurable, [].reverse === reverse, [].toReversed === toReversed);
try { new reverse() } catch (e) { print(e.name, e.message) }
print(String(toReversed).replace(/\s+/g, ' '));
// 2. Borrowed with call, apply, bind and Reflect.apply, on arrays, array-likes and primitives.
print(reverse.call([1, 2, 3]).join(), toReversed.call([1, 2, 3]).join());
print(reverse.apply([1, 2, 3], []).join(), toReversed.apply([1, 2, 3], []).join());
print(reverse.bind([1, 2, 3])().join(), Reflect.apply(toReversed, [1, 2, 3], []).join());
var like = { length: 3, 0: 'a', 1: 'b', 2: 'c' };
print(reverse.call(like) === like, like[0] + like[1] + like[2]);
var copy = toReversed.call({ length: 3, 0: 'a', 1: 'b', 2: 'c' });
print(Array.isArray(copy), copy.join(''));
print(toReversed.call('abc').join(''), typeof reverse.call(5));
try { reverse.call('abc') } catch (e) { print(e.name, e.message) }
try { reverse.call(null) } catch (e) { print(e.message) }
try { toReversed.call(undefined) } catch (e) { print(e.message) }
// 3. Holes: reverse keeps them where they land, toReversed fills them with undefined.
var holey = [1, , 3, , ];
print(Object.keys(reverse.call(holey.slice())).join(), Object.keys(toReversed.call(holey)).join());
// An inherited element is read, and is written to the other end as an own one.
Array.prototype[1] = 'inherited';
var a = [0, , 2, 3];
print(reverse.call(a).join(), Object.keys(a).join());
print(toReversed.call([0, , 2]).join());
delete Array.prototype[1];
// 4. The order of the access, through accessors and a proxy.
var log = [];
var watched = new Proxy([1, , 3, 4], {
    has: function (t, k) { log.push('has ' + k); return Reflect.has(t, k) },
    get: function (t, k, r) { log.push('get ' + String(k)); return Reflect.get(t, k, r) },
    set: function (t, k, v, r) { log.push('set ' + k + '=' + v); return Reflect.set(t, k, v, r) },
    deleteProperty: function (t, k) { log.push('delete ' + k); return Reflect.deleteProperty(t, k) },
    defineProperty: function (t, k, d) { log.push('define ' + k); return Reflect.defineProperty(t, k, d) },
    getOwnPropertyDescriptor: function (t, k) { log.push('gopd ' + k); return Reflect.getOwnPropertyDescriptor(t, k) },
});
reverse.call(watched);
print(log.join('; '));
log = [];
toReversed.call(watched);
print(log.join('; '));
var thrower = [1, 2, 3, 4];
Object.defineProperty(thrower, 0, { get: function () { return 1 }, set: function (v) { throw new RangeError('set ' + v) }, configurable: true });
try { reverse.call(thrower) } catch (e) { print(e.name, e.message, thrower[3]) }
// 5. Shadowing, replacement and deletion are all seen by the call.
var own = [1, 2, 3];
own.reverse = function () { return 'own' };
print(own.reverse(), reverse.call(own).join());
Array.prototype.toReversed = function () { return 'replaced' };
print([1, 2, 3].toReversed(), toReversed.call([1, 2, 3]).join());
Array.prototype.toReversed = toReversed;
delete Array.prototype.reverse;
try { [1, 2, 3].reverse() } catch (e) { print(e.name) }
Array.prototype.reverse = reverse;
print([1, 2, 3].reverse().join());
"##;

const VALUES_OUT: [&str; 23] = [
    r##"function 0 reverse function 0 toReversed"##,
    r##"true false true true true"##,
    r##"TypeError function is not a constructor (evaluating 'new reverse()')"##,
    r##"function toReversed() { [native code] }"##,
    r##"3,2,1 3,2,1"##,
    r##"3,2,1 3,2,1"##,
    r##"3,2,1 3,2,1"##,
    r##"true cba"##,
    r##"true cba"##,
    r##"cba object"##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"null is not an object (evaluating 'reverse.call(null)')"##,
    r##"Array.prototype.toReversed requires that |this| not be null or undefined"##,
    r##"1,3 0,1,2,3"##,
    r##"3,2,inherited,0 0,1,2,3"##,
    r##"2,inherited,0"##,
    r##"get length; has 0; get 0; has 3; get 3; set 0=4; gopd 0; define 0; set 3=1; gopd 3; define 3; has 1; has 2; get 2; set 1=3; gopd 1; define 1; delete 2"##,
    r##"get length; get 3; get 2; get 1; get 0"##,
    r##"RangeError set 4 4"##,
    r##"own 3,2,1"##,
    r##"replaced 3,2,1"##,
    r##"TypeError"##,
    r##"3,2,1"##,
];

/// The stacks of the exceptions of getters, called in every way.
const GETTER_STACKS: &str = r##"
function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
function run(f) { try { f() } catch (e) { print(frames(e)) } }
var reverse = Array.prototype.reverse, toReversed = Array.prototype.toReversed;
function thrower(index) {
    var a = [1, 2, 3, 4];
    Object.defineProperty(a, index, { get: function get() { throw new Error('g') }, configurable: true });
    return a;
}
run(function () { thrower(1).reverse() });
run(function () { reverse.call(thrower(2)) });
run(function () { toReversed.apply(thrower(0), []) });
run(function () { Reflect.apply(toReversed, thrower(3), []) });
run(function () { thrower(1).toReversed() });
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
    assert!(expected.len() > 450, "{} lines", expected.len());
}

#[test]
fn the_functions_are_borrowed_bound_and_shadowed_as_natively() {
    assert_eq!(lines(VALUES), VALUES_OUT);
}

/// The exception of a getter names the native function in its stack, whichever way the method
/// was called, and the frames of the script around it are in place.
#[test]
fn getter_exceptions_carry_the_native_frame() {
    assert_eq!(
        lines(GETTER_STACKS),
        [
            "get reverse@native  run global code",
            "get reverse@native  run global code",
            "get toReversed@native  run global code",
            "get toReversed@native  run global code",
            "get toReversed@native  run global code",
        ]
    );
}

/// A getter that reverses again, through the borrowed function, until the stack is gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    for method in ["reverse", "toReversed"] {
        let source = format!(
            "var f = Array.prototype.{method}; var o = {{ length: 2 }}; \
             Object.defineProperty(o, 0, {{ get: function () {{ return f.call(o) }}, configurable: true }}); f.call(o)"
        );
        let result = outcome(&source, 50_000_000);
        assert!(
            matches!(result, Err(Error::StackOverflow)),
            "{method}: {result:?}"
        );
        let caught = format!(
            "var f = Array.prototype.{method}; var o = {{ length: 2 }}; \
             Object.defineProperty(o, 0, {{ get: function () {{ return f.call(o) }}, configurable: true }}); \
             try {{ f.call(o) }} catch (e) {{ print(e.name, e.message) }}"
        );
        assert_eq!(
            lines(&caught),
            ["RangeError Maximum call stack size exceeded."],
            "{caught}"
        );
    }
}

/// A getter, a setter, a trap and a length that do not end use up the instruction budget
/// through the borrowed calls too. That is its own error.
#[test]
fn the_borrowed_calls_consume_the_instruction_budget() {
    for body in [
        "var a = [3, 2, 1]; Object.defineProperty(a, 0, { get: function () { for (;;) {} }, configurable: true }); Array.prototype.reverse.call(a)",
        "var a = [3, 2, 1]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); Array.prototype.toReversed.call(a)",
        "var a = [3, 2, 1, 4]; Object.defineProperty(a, 0, { get: function () { return 1 }, set: function () { for (;;) {} }, configurable: true }); Array.prototype.reverse.apply(a, [])",
        "var p = new Proxy([3, 2, 1], { has: function (t, k) { for (;;) {} } }); Array.prototype.reverse.call(p)",
        "var p = new Proxy([3, 2, 1], { get: function (t, k, r) { for (;;) {} } }); Array.prototype.toReversed.bind(p)()",
        "var p = new Proxy([3, 2, , ], { deleteProperty: function () { for (;;) {} } }); Array.prototype.reverse.call(p)",
        // A length that has to be walked to the end.
        "Array.prototype.reverse.call({ length: 100000000 })",
        "Array.prototype.reverse.call({ length: 4294967296, 0: 1 })",
        "Array.prototype.reverse.call({ length: 9007199254740991 })",
        "var f = Array.prototype.reverse; f.call(new Proxy({ length: 4294967295 }, {}))",
        "var o = Object.create(Array.prototype); o.length = 100000000; o.reverse()",
        "var o = Object.create(Array.prototype); o.length = 100000000; o[0] = 1; o.toReversed()",
    ] {
        let result = outcome(body, 2_000_000);
        // A copy of more elements than the engine holds is a refusal and not a budget.
        if body.contains("o[0] = 1; o.toReversed()") {
            assert!(
                matches!(result, Err(Error::StringLimit)),
                "{body}: {result:?}"
            );
            continue;
        }
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// A `toReversed` of more elements than the engine holds is refused, not copied in part, and
/// one above 2 ** 32 - 1 is the `RangeError` of the pinned engine.
#[test]
fn more_elements_than_the_copy_holds_are_refused() {
    for body in [
        "Array.prototype.toReversed.call({ length: 2000000 })",
        "var f = Array.prototype.toReversed; f.call({ length: 1 << 21, 0: 1 })",
    ] {
        let result = outcome(body, 2_000_000);
        assert!(
            matches!(result, Err(Error::StringLimit)),
            "{body}: {result:?}"
        );
    }
    assert_eq!(
        lines(
            "try { Array.prototype.toReversed.call({ length: 4294967296 }) } catch (e) { print(e.name, e.message) }"
        ),
        ["RangeError Array length must be a positive integer of safe magnitude."]
    );
}

/// The typed array methods of the same names are not these functions, and keep working on
/// views and through `Array.prototype` receivers alike.
#[test]
fn the_typed_array_methods_are_other_functions() {
    assert_eq!(
        lines(
            "var u = new Uint8Array([1, 2, 3]); \
             print(Uint8Array.prototype.reverse === Array.prototype.reverse, Uint8Array.prototype.toReversed === Array.prototype.toReversed); \
             print(u.reverse() === u, u.join(), u.toReversed().join(), u.toReversed() instanceof Uint8Array); \
             print(Array.prototype.reverse.call(u) === u, u.join(), Array.isArray(Array.prototype.toReversed.call(u)))"
        ),
        ["false false", "true 3,2,1 1,2,3 true", "true 1,2,3 true"]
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
        "jsc_rs_array_reverse_builtin_{}_{number}.js",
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
    let stacks = compare_with_native(GETTER_STACKS);
    assert_eq!(stacks.lines().count(), 5);
    let typed = compare_with_native(
        "var u = new Uint8Array([1, 2, 3]); \
         print(Uint8Array.prototype.reverse === Array.prototype.reverse, Uint8Array.prototype.toReversed === Array.prototype.toReversed); \
         print(u.reverse() === u, u.join(), u.toReversed().join(), u.toReversed() instanceof Uint8Array); \
         print(Array.prototype.reverse.call(u) === u, u.join(), Array.isArray(Array.prototype.toReversed.call(u)))",
    );
    assert_eq!(
        typed.lines().collect::<Vec<_>>(),
        ["false false", "true 3,2,1 1,2,3 true", "true 1,2,3 true"]
    );
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the
/// native shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "for (var m of ['reverse', 'toReversed']) { var f = Array.prototype[m]; var o = { length: 2 }; \
         Object.defineProperty(o, 0, { get: function () { return f.call(o) }, configurable: true }); \
         try { f.call(o) } catch (e) { print(e.name, e.message) } } \
         try { Array.prototype.toReversed.call({ length: 4294967296 }) } catch (e) { print(e.name) }",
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
