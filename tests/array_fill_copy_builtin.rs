// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.fill` and `copyWithin` as functions of the realm, not as methods the
//! compiler knows by name. A call that names the method, `array.fill(0)`, reads it from the
//! receiver like any other call, so an override on the array or on `Array.prototype`, a
//! deletion, an accessor and a proxy `get` trap are all seen, and the same function is the
//! value of `Array.prototype.fill` that script borrows with `call`, `apply`, `bind` and
//! `Reflect.apply`, aliases, and calls on a receiver that is not an array: an array-like, a
//! primitive, a typed array, an arguments object and a proxy. The typed array methods of the
//! same names are other functions and keep their own code, and so does the typed dispatch of
//! a call on a view.
//!
//! Both methods convert the receiver with `ToObject` (a `TypeError` for `null` and
//! `undefined`, a wrapper for a primitive, whose indices cannot be written), then read
//! `length` once, then convert the offsets in order (`fill`: start, end; `copyWithin`:
//! target, start, end), and a conversion that changes the array does not change the length
//! that was read. An array of data elements with no indexed property on its prototype chain
//! and the length that was read is handled by the host. Any other receiver is read and
//! written by bytecode in the order of the pinned engine:
//!
//! * `fill` does a `Set` with `Throw` for each index from the start to the end.
//! * `copyWithin` copies backwards when the target is inside the source range. For each index
//!   it does `HasProperty`, then `Get` and `Set` with `Throw` when the source is present, or
//!   `DeleteProperty` of the target (a `TypeError` when refused) when it is not.
//!
//! The exceptions of a getter, a setter, a trap and a conversion carry the frame of the native
//! function in their stacks, as `fill@[native code]` or `copyWithin@[native code]`. A call
//! across realms acts on the receiver it is given and throws the errors of the realm of the
//! function.
//!
//! The corpus and the programs are compared with the pinned native shell. The live tests need
//! it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_fill_copy_builtin -- --include-ignored
//! ```
//!
//! Not covered: the stack of a `TypeError` that the method itself throws (the engine gives
//! host errors no stack), and a range of more writes than the engine bounds, where the pinned
//! engine writes them all and this engine ends in `Error::StringLimit` for an array and
//! `Error::BudgetExceeded` for any other object. Running out of stack, of instructions or of
//! room is not a result: those are separate outcomes that the tests below assert, and never
//! accept in place of an answer.

use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_fill_copy_builtin/corpus.js");
const GOLDEN: &str = include_str!("array_fill_copy_builtin/corpus.golden");

/// The functions as values, borrowed, bound, shadowed and deleted, with the access order and
/// the other realm.
const VALUES: &str = r##"// 1. The methods are functions of Array.prototype with the length and name of the engine, and
// they are not constructors.
var fill = Array.prototype.fill, copyWithin = Array.prototype.copyWithin;
print(typeof fill, fill.length, fill.name, typeof copyWithin, copyWithin.length, copyWithin.name);
var d = Object.getOwnPropertyDescriptor(Array.prototype, 'copyWithin');
print(d.writable, d.enumerable, d.configurable, [].fill === fill, [].copyWithin === copyWithin);
try { new fill() } catch (e) { print(e.name, e.message) }
print(String(copyWithin).replace(/\s+/g, ' '));
print(Uint8Array.prototype.fill === fill, Uint8Array.prototype.copyWithin === copyWithin);
// 2. Borrowed with call, apply, bind and Reflect.apply, on arrays, array-likes and primitives.
print(fill.call([1, 2, 3, 4], 0, 1, 3).join(), copyWithin.call([1, 2, 3, 4, 5], 0, 3).join());
print(fill.apply([1, 2, 3], [7]).join(), copyWithin.apply([1, 2, 3, 4, 5], [1, 0]).join());
print(fill.bind([1, 2, 3], 5, 1)().join(), Reflect.apply(copyWithin, [1, 2, 3, 4, 5], [0, 2]).join());
var like = { length: 4, 0: 'a', 1: 'b', 2: 'c' };
print(copyWithin.call(like, 1, 0) === like, [like[0], like[1], like[2], like[3]].join());
print(Object.keys(copyWithin.call({ length: 4, 0: 'a', 3: 'd' }, 1, 0)).join());
print(typeof fill.call(5, 1), fill.call(5, 1) instanceof Number);
try { fill.call('abc', 'x') } catch (e) { print(e.name, e.message) }
try { fill.call(null) } catch (e) { print(e.message) }
try { copyWithin.call(undefined, 0) } catch (e) { print(e.message) }
// 3. Overlapping copies go backwards when the target is inside the source.
print(copyWithin.call([1, 2, 3, 4, 5, 6, 7, 8], 2, 0, 6).join(), copyWithin.call([1, 2, 3, 4, 5, 6, 7, 8], 0, 2, 8).join());
var holey = [1, , 3, , 5];
print(Object.keys(copyWithin.call(holey.slice(), 1, 0)).join(), Object.keys(copyWithin.call(holey.slice(), 0, 1)).join());
// 4. The order of the conversions and of the access.
var log = [];
function number(name, value) { return { valueOf: function () { log.push(name); return value } } }
var watched = { get length() { log.push('length'); return 5 } };
copyWithin.call(watched, number('target', 0), number('start', 3), number('end', 5));
print(log.join(' '));
log = [];
fill.call(watched, 'v', number('start', 1), number('end', 2));
print(log.join(' '));
log = [];
var proxy = new Proxy([1, 2, 3, 4], {
    has: function (t, k) { log.push('has ' + k); return Reflect.has(t, k) },
    get: function (t, k, r) { log.push('get ' + String(k)); return Reflect.get(t, k, r) },
    set: function (t, k, v, r) { log.push('set ' + k + '=' + v); return Reflect.set(t, k, v, r) },
    deleteProperty: function (t, k) { log.push('delete ' + k); return Reflect.deleteProperty(t, k) },
});
copyWithin.call(proxy, 1, 0, 3);
print(log.join('; '));
// An element that the conversion removed does not change the length that was read.
var shrinking = [1, 2, 3, 4];
fill.call(shrinking, 0, { valueOf: function () { shrinking.length = 1; return 0 } });
print(shrinking.length, shrinking.join());
var thrower = [1, 2, 3, 4];
Object.defineProperty(thrower, 1, { get: function () { return 1 }, set: function (v) { throw new RangeError('set ' + v) }, configurable: true });
try { fill.call(thrower, 9) } catch (e) { print(e.name, e.message, thrower[0], thrower[2]) }
// 5. Shadowing, replacement and deletion are all seen by the call.
var own = [1, 2, 3];
own.fill = function () { return 'own' };
print(own.fill(), fill.call(own, 0).join());
Array.prototype.copyWithin = function () { return 'replaced' };
print([1, 2, 3].copyWithin(0, 1), copyWithin.call([1, 2, 3], 0, 1).join());
Array.prototype.copyWithin = copyWithin;
delete Array.prototype.fill;
try { [1, 2, 3].fill(0) } catch (e) { print(e.name) }
Array.prototype.fill = fill;
print([1, 2, 3].fill(0).join());
// 6. Another realm has its own functions, and a call made across realms acts on the receiver
// it is given and throws the errors of the realm of the function.
var other = createGlobalObject();
var otherFill = other.Array.prototype.fill;
print(otherFill === fill, otherFill.length, other.Array.prototype.copyWithin.length);
print(otherFill.call([1, 2, 3], 0, 1).join(), fill.call(new other.Array(1, 2, 3), 0, 1).join());
try { otherFill.call(null) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
try { fill.call(Object.freeze([1, 2]), 0) } catch (e) { print(e instanceof other.TypeError, e instanceof TypeError) }
print(otherFill.call(5, 1) instanceof other.Number, otherFill.call(5, 1) instanceof Number);
"##;

const VALUES_OUT: [&str; 30] = [
    r##"function 1 fill function 2 copyWithin"##,
    r##"true false true true true"##,
    r##"TypeError function is not a constructor (evaluating 'new fill()')"##,
    r##"function copyWithin() { [native code] }"##,
    r##"false false"##,
    r##"1,0,0,4 4,5,3,4,5"##,
    r##"7,7,7 1,1,2,3,4"##,
    r##"1,5,5 3,4,5,4,5"##,
    r##"true a,a,b,c"##,
    r##"0,1,length"##,
    r##"object true"##,
    r##"TypeError Attempted to assign to readonly property."##,
    r##"Array.prototype.fill requires that |this| not be null or undefined"##,
    r##"Array.prototype.copyWithin requires that |this| not be null or undefined"##,
    r##"1,2,1,2,3,4,5,6 3,4,5,6,7,8,7,8"##,
    r##"0,1,3 1,3,4"##,
    r##"length target start end"##,
    r##"length start end"##,
    r##"get length; has 2; get 2; set 3=3; has 1; get 1; set 2=2; has 0; get 0; set 1=1"##,
    r##"4 0,0,0,0"##,
    r##"RangeError set 9 9 3"##,
    r##"own 0,0,0"##,
    r##"replaced 2,3,3"##,
    r##"TypeError"##,
    r##"0,0,0"##,
    r##"false 1 2"##,
    r##"1,0,0 1,0,0"##,
    r##"true false"##,
    r##"false true"##,
    r##"true false"##,
];

/// The stacks of the exceptions of getters, setters and conversions, called in every way.
const STACKS: &str = r##"
function frames(e) { return String(e.stack).split('\n').map(function (l) { return l.slice(0, l.indexOf('@')) + (l.endsWith('[native code]') ? '@native' : '') }).join(' ') }
function run(f) { try { f() } catch (e) { print(frames(e)) } }
var fill = Array.prototype.fill, copyWithin = Array.prototype.copyWithin;
function trapped() {
    var a = [1, 2, 3, 4];
    Object.defineProperty(a, 1, {
        get: function get() { throw new Error('g') },
        set: function set(v) { throw new Error('s') },
        configurable: true
    });
    return a;
}
run(function () { trapped().fill(0) });
run(function () { fill.call(trapped(), 0) });
run(function () { copyWithin.apply(trapped(), [0, 1]) });
run(function () { Reflect.apply(copyWithin, trapped(), [1, 0]) });
run(function () { fill.call([1, 2, 3], 0, { valueOf: function valueOf() { throw new Error('v') } }) });
"##;

/// The typed array methods of the same names, called on a view and through `Array.prototype`.
const TYPED: &str = r##"var u = new Uint8Array([1, 2, 3, 4, 5]); print(Uint8Array.prototype.fill === Array.prototype.fill, Uint8Array.prototype.copyWithin === Array.prototype.copyWithin); print(u.fill(9, 3).join(), u.copyWithin(0, 3).join(), u.fill(0, 0, 0) === u); print(Array.prototype.fill.call(u, 7, 4) === u, u.join(), Array.prototype.copyWithin.call(u, 0, 4).join());"##;

const TYPED_OUT: [&str; 3] = [
    "false false",
    "1,2,3,9,9 9,9,3,9,9 true",
    "true 9,9,3,9,7 7,9,3,9,7",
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
    assert!(expected.len() > 450, "{} lines", expected.len());
}

#[test]
fn the_functions_are_borrowed_bound_and_shadowed_as_natively() {
    assert_eq!(lines(VALUES), VALUES_OUT);
}

#[test]
fn the_typed_array_methods_are_other_functions() {
    assert_eq!(lines(TYPED), TYPED_OUT);
}

/// The exception of a getter, a setter or a conversion names the native function in its stack,
/// whichever way the method was called, and the frames of the script around it are in place.
#[test]
fn exceptions_carry_the_native_frame() {
    assert_eq!(
        lines(STACKS),
        [
            "set fill@native  run global code",
            "set fill@native  run global code",
            "get copyWithin@native  run global code",
            "get copyWithin@native  run global code",
            "valueOf fill@native  run global code",
        ]
    );
}

/// A conversion that calls the method again, through the borrowed function, until the stack is
/// gone.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    for (method, prefix) in [("fill", "0, "), ("copyWithin", "")] {
        let source = format!(
            "var f = Array.prototype.{method}; var a = [1, 2]; \
             function again() {{ return f.call(a, {prefix}{{ valueOf: again }}) }}; f.call(a, {prefix}{{ valueOf: again }})"
        );
        let result = outcome(&source, 50_000_000);
        assert!(
            matches!(result, Err(Error::StackOverflow)),
            "{method}: {result:?}"
        );
        let caught = format!(
            "var f = Array.prototype.{method}; var a = [1, 2]; \
             function again() {{ return f.call(a, {prefix}{{ valueOf: again }}) }}; \
             try {{ f.call(a, {prefix}{{ valueOf: again }}) }} catch (e) {{ print(e.name, e.message) }}"
        );
        assert_eq!(
            lines(&caught),
            ["RangeError Maximum call stack size exceeded."],
            "{caught}"
        );
    }
}

/// A conversion, a getter, a setter and a trap that do not end, and a range that has to be
/// walked to the end, use up the instruction budget through the borrowed calls too. That is
/// its own error.
#[test]
fn the_borrowed_calls_consume_the_instruction_budget() {
    for body in [
        "Array.prototype.fill.call([1, 2, 3], 0, { valueOf: function () { for (;;) {} } })",
        "Array.prototype.fill.call([1, 2, 3], 0, 0, { valueOf: function () { for (;;) {} } })",
        "Array.prototype.copyWithin.apply([1, 2, 3], [{ valueOf: function () { for (;;) {} } }])",
        "Array.prototype.copyWithin.bind([1, 2, 3], 0, 1, { valueOf: function () { for (;;) {} } })()",
        "var a = [1, 2, 3]; Object.defineProperty(a, 1, { set: function () { for (;;) {} }, configurable: true }); Array.prototype.fill.call(a, 0)",
        "var a = [1, 2, 3]; Object.defineProperty(a, 0, { get: function () { for (;;) {} }, configurable: true }); Array.prototype.copyWithin.call(a, 1, 0)",
        "var p = new Proxy([1, 2, 3], { set: function () { for (;;) {} } }); Array.prototype.fill.call(p, 0)",
        "var p = new Proxy([1, 2, 3], { has: function () { for (;;) {} } }); Array.prototype.copyWithin.call(p, 0, 1)",
        "var p = new Proxy([1, , 3], { deleteProperty: function () { for (;;) {} } }); Array.prototype.copyWithin.call(p, 0, 1)",
        // A range of an object that is not an array, which is written one index at a time.
        "Array.prototype.fill.call({ length: 100000000 }, 0)",
        "Array.prototype.fill.call({ length: 9007199254740991 }, 0, 0)",
        "Array.prototype.copyWithin.call({ length: 100000000 }, 1, 0)",
        "Array.prototype.copyWithin.call({ length: 9007199254740991 }, 1, 0)",
        "var f = Array.prototype.fill; f.call(new Proxy({ length: 4294967295 }, {}), 0)",
        "var o = Object.create(Array.prototype); o.length = 100000000; o.copyWithin(1, 0)",
    ] {
        // Reach the loop and exhaust its budget before a sparse fill spends
        // minutes inserting properties. The host-limit probes below stay independent.
        let result = outcome(body, 20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// An array that holds more writes than the host bounds is refused, not written in part.
#[test]
fn more_writes_than_the_host_bounds_are_refused() {
    for body in [
        "var a = []; a.length = 4294967295; Array.prototype.fill.call(a, 0)",
        "var a = []; a.length = 4294967295; a.copyWithin(1, 0)",
        "var a = []; a.length = 4294967295; a[0] = 1; Array.prototype.copyWithin.call(a, 1, 0)",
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
        "jsc_rs_array_fill_copy_builtin_{}_{number}.js",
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
    assert_eq!(stacks.lines().count(), 5);
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the
/// native shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "for (var m of ['fill', 'copyWithin']) { var f = Array.prototype[m]; var a = [1, 2]; \
         var p = m === 'fill' ? [0] : []; \
         function again() { return f.apply(a, p.concat({ valueOf: again })) } \
         try { f.apply(a, p.concat({ valueOf: again })) } catch (e) { print(e.name, e.message) } }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        [
            "RangeError Maximum call stack size exceeded.",
            "RangeError Maximum call stack size exceeded.",
        ]
    );
}
