// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.sort` and `toSorted` on objects whose elements run script when they are
//! read or written: arrays with accessor elements, own or inherited, objects that are not
//! arrays and inherit the method, and proxies. The host cannot call script, so the compiler
//! lowers these calls to bytecode that does the property access (`compiler::array_sort_access`)
//! around the same sort that ordinary arrays use. The access follows `sortCompact` and
//! `sortCommit` of the pinned engine:
//!
//! * `sort` reads `length`, then each index with `HasProperty` and `Get`, skips the holes, and
//!   counts the `undefined` values apart from the rest. After the sort it `Set`s the sorted
//!   values, then the `undefined`s, and `DeleteProperty`s every other index below the length
//!   it read, a `TypeError` when one is refused. A `Set` that fails throws after the ones
//!   before it.
//! * `toSorted` reads the length (a `RangeError` above 2 ** 32 - 1), then every index with
//!   `Get` and no `HasProperty`, defines the values in a new array, and sorts that.
//!
//! The corpus and the programs below are compared with the pinned native shell. The live tests
//! need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_sort_access -- --include-ignored
//! ```
//!
//! Running out of stack, of instructions or of room for the elements is not a result: those
//! are separate outcomes (`Error::StackOverflow`, `Error::BudgetExceeded` and
//! `Error::StringLimit`, or a refusal) that the tests below assert and never accept in place
//! of an answer.
//!
//! Not covered: a proxy with a `get` trap, because the engine has no methods as values, and
//! `sort` on an object that does not inherit it, which is a refusal here and a `TypeError`
//! natively.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line after the helpers, and
/// what the pinned native shell printed for them.
const CORPUS: &str = include_str!("array_sort_access/corpus.js");
const GOLDEN: &str = include_str!("array_sort_access/corpus.golden");

/// The reads and writes of accessors, own and inherited.
const READS: &str = r##"// The log is a string: an array would push through the accessor installed on its prototype.
var log = '';
function watch(array, index, value) {
    Object.defineProperty(array, index, {
        get: function () { log += 'get' + index + ' '; return value },
        set: function (v) { log += 'set' + index + '=' + v + ' ' },
        configurable: true
    });
}
// 1. A getter and a setter on the array itself: read in order, written in order. The setter
// does not store, so the element stays what the getter says.
var a = [30, 10, 20, 40];
watch(a, 1, 25);
print(a.sort() === a, log);
print(a[0], a[1], a[2], a[3]);
// 2. An index inherited from a prototype with a setter is read through its getter and written
// through its setter, and the hole in the array stays one.
log = '';
var holes = [3, , 1, 2];
Object.defineProperty(Array.prototype, 1, { get: function () { log += 'proto get '; return 9 }, set: function (v) { log += 'proto set ' + v + ' ' }, configurable: true });
print(holes.sort() === holes, log, 1 in holes);
log = '';
print(holes.toSorted().join(), log);
delete Array.prototype[1];
// 3. toSorted reads every index with Get and no HasProperty, and builds a new array.
log = '';
var source = [3, 1, 2];
watch(source, 0, 7);
var copy = source.toSorted();
print(copy.join(), log, Array.isArray(copy), 0 in copy, source.length);
// 4. What the writes leave below the length is deleted: a hole before the end moves the
// values to the front and the rest go.
var gap = [5, , 3, , 1];
print(gap.sort() === gap, Object.keys(gap).join(), gap.length, 3 in gap);
// 5. A getter that throws stops the sort before anything is written; a setter that throws
// stops it after the writes before it.
var thrower = [3, 2, 1];
Object.defineProperty(thrower, 1, { get: function () { throw new RangeError('get') }, configurable: true });
try { thrower.sort() } catch (e) { print(e.name + ': ' + e.message, thrower[0], thrower[2]) }
var late = [3, 2, 1];
Object.defineProperty(late, 1, { get: function () { return 5 }, set: function (v) { throw new RangeError('set ' + v) }, configurable: true });
try { late.sort() } catch (e) { print(e.name + ': ' + e.message, late[0], late[2]) }
// 6. A getter that changes the array: the values already read are sorted anyway.
var change = [3, 2, 1, 0];
Object.defineProperty(change, 0, { get: function () { change[3] = 'new'; change.length = 2; return 9 }, set: function (v) {}, configurable: true });
print(change.sort() === change, change.length, Object.keys(change).join());
"##;

const READS_OUT: [&str; 9] = [
    r##"true get1 set1=25 "##,
    r##"20 25 30 40"##,
    r##"true proto get proto set 2  true"##,
    r##"1,3,9,9 proto get "##,
    r##"1,2,7 get0  true true 3"##,
    r##"true 0,1,2 5 false"##,
    r##"RangeError: get 3 1"##,
    r##"RangeError: set 3 1 1"##,
    r##"true 2 0,1"##,
];

/// The traps of a proxy, in the order of the native sort.
const PROXIES: &str = r##"// A proxy answers each step with a trap, in the order of sortCompact and sortCommit: `has`
// and then the read for each index, `set` for each sorted value and each undefined, and
// `deleteProperty` for every index of the length that remains, even one that is absent.
var log = [];
function traps(extra) {
    var handler = {
        has: function (t, k) { log.push('has ' + k); return Reflect.has(t, k) },
        set: function (t, k, v, r) { log.push('set ' + k + '=' + v); return Reflect.set(t, k, v, r) },
        deleteProperty: function (t, k) { log.push('delete ' + k); return Reflect.deleteProperty(t, k) },
    };
    for (var name in extra) handler[name] = extra[name];
    return handler;
}
var target = [3, , 1, undefined];
var p = new Proxy(target, traps({}));
print(p.sort() === p, log.join('; '));
print(Object.keys(target).join(), target.length, 3 in target);
log = [];
var q = new Proxy([2, 1], traps({ set: function (t, k, v) { log.push('set ' + k); return k !== '1' && Reflect.set(t, k, v) } }));
try { q.sort() } catch (e) { print(e.name + ': ' + e.message) }
print(log.join('; '));
log = [];
var refused = new Proxy([3, 1, 2, 4], traps({ deleteProperty: function (t, k) { log.push('delete ' + k); return false } }));
print(refused.sort().length, log.join('; '));
log = [];
var holey = [3, 1, 2];
holey.length = 5;
var r = new Proxy(holey, traps({ deleteProperty: function (t, k) { log.push('delete ' + k); return false } }));
try { r.sort() } catch (e) { print(e.name + ': ' + e.message) }
print(log.join('; '));
log = [];
var copy = new Proxy([3, 1, 2], traps({}));
print(copy.toSorted().join(), log.join('; '));
"##;

const PROXIES_OUT: [&str; 8] = [
    r##"true has 0; has 1; has 2; has 3; set 0=1; set 1=3; set 2=undefined; delete 3"##,
    r##"0,1,2 4 false"##,
    r##"TypeError: Proxy object's 'set' trap returned falsy value for property '1'"##,
    r##"has 0; has 1; set 0; set 1"##,
    r##"4 has 0; has 1; has 2; has 3; set 0=1; set 1=2; set 2=3; set 3=4"##,
    r##"TypeError: Unable to delete property."##,
    r##"has 0; has 1; has 2; has 3; has 4; set 0=1; set 1=2; set 2=3; delete 3"##,
    r##"1,2,3 "##,
];

/// An object that inherits the method and is not an array.
const ARRAY_LIKES: &str = r##"// An object that is not an array and inherits the method: the length is read once, with
// ToLength, then the same reads and writes, and toSorted makes an array of the length.
var log = [];
function arrayLike(values) {
    var o = Object.create(Array.prototype);
    for (var i = 0; i < values.length; ++i) o[i] = values[i];
    Object.defineProperty(o, 'length', { get: function () { log.push('length'); return values.length }, configurable: true });
    return o;
}
var o = arrayLike([3, 1, 2]);
print(o.sort() === o, o[0], o[1], o[2], log.join());
log = [];
var copy = arrayLike([3, , 1]).toSorted();
print(copy.join(), copy.length, Array.isArray(copy), 1 in copy, log.join());
// A length that is not an array length: sort works to the length, toSorted is a RangeError.
var big = Object.create(Array.prototype);
big.length = 4294967296;
try { big.toSorted(); print('no error') } catch (e) { print(e.name + ': ' + e.message) }
// A comparator that is not a function is a TypeError before the length is read.
var checked = arrayLike([2, 1]);
log = [];
try { checked.sort(5) } catch (e) { print(e.name) }
print(log.length);
// Elements that are objects are converted after every element is read, in order.
log = [];
var objects = arrayLike([{ toString: function () { log.push('b'); return 'b' } }, { toString: function () { log.push('a'); return 'a' } }]);
objects.sort();
print(log.join(), objects[0].toString(), objects[1].toString());
"##;

const ARRAY_LIKES_OUT: [&str; 6] = [
    r##"true 1 2 3 length"##,
    r##"1,3, 3 true true length"##,
    r##"RangeError: Array length must be a positive integer of safe magnitude."##,
    r##"TypeError"##,
    r##"0"##,
    r##"length,b,a a b"##,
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

/// Whether this engine refuses `source` outright, as opposed to running it.
fn refused(source: &str) -> bool {
    match compile(&source.encode_utf16().collect::<Vec<_>>()) {
        Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
        Err(other) => panic!("{source}: {other:?}"),
        Ok(script) => matches!(
            script.execute_value(10_000_000),
            Err(Error::Unsupported { .. })
        ),
    }
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let out = lines(CORPUS);
    let expected: Vec<&str> = GOLDEN.lines().collect();
    assert_eq!(out.len(), expected.len());
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert!(expected.len() > 400, "{} lines", expected.len());
}

#[test]
fn accessors_are_read_and_written_in_the_order_of_the_native_sort() {
    assert_eq!(lines(READS), READS_OUT);
}

#[test]
fn proxy_traps_run_in_the_order_of_the_native_sort() {
    assert_eq!(lines(PROXIES), PROXIES_OUT);
}

#[test]
fn objects_that_are_not_arrays_are_read_and_written_as_array_likes() {
    assert_eq!(lines(ARRAY_LIKES), ARRAY_LIKES_OUT);
}

/// A throw ends the sort where it happens: the values written before it stay, and nothing
/// after it runs.
#[test]
fn a_throw_from_any_step_reaches_the_script_with_its_own_value() {
    let out = lines(
        r#"function show(a) { var s = ''; for (var i = 0; i < a.length; ++i) { var d = Object.getOwnPropertyDescriptor(a, i); s += (d && 'value' in d ? (typeof d.value === 'object' ? 'object' : String(d.value)) : 'acc') + ',' } return s }
           function run(array, call) { try { call(array) } catch (e) { return String(e) + ' ' + show(array) } return 'no throw' }
           var get = [3, 2, 1]; Object.defineProperty(get, 2, { get: function () { throw 'get' }, configurable: true });
           var set = [3, 2, 1]; Object.defineProperty(set, 1, { get: function () { return 9 }, set: function () { throw 'set' }, configurable: true });
           var cmp = [3, 2, 1]; Object.defineProperty(cmp, 1, { get: function () { return 9 }, set: function () {}, configurable: true });
           var str = [{ toString: function () { throw 'str' } }, 2, 1]; Object.defineProperty(str, 1, { get: function () { return 9 }, configurable: true });
           print(run(get, function (a) { a.sort() }));
           print(run(get, function (a) { a.toSorted() }));
           print(run(set, function (a) { a.sort() }));
           print(run(cmp, function (a) { a.sort(function () { throw 'cmp' }) }));
           print(run(str, function (a) { a.sort() }));"#,
    );
    assert_eq!(
        out,
        [
            "get 3,2,acc,",
            "get 3,2,acc,",
            "set 1,acc,1,",
            "cmp 3,acc,1,",
            "str object,acc,1,",
        ]
    );
}

/// A script that does not catch the end of its stack gets the engine's own error, which no
/// sort turns into an answer, and one that does catch it sees the `RangeError` that the
/// native shell throws.
#[test]
fn exhausting_the_stack_is_an_error_and_not_a_result() {
    for method in ["sort", "toSorted"] {
        let source = format!(
            "var a = [3, 2, 1]; Object.defineProperty(a, 1, {{ get: function () {{ return a.{method}() && 5 }}, configurable: true }}); a.{method}()"
        );
        let result = outcome(&source, 50_000_000);
        assert!(
            matches!(result, Err(Error::StackOverflow)),
            "{method}: {result:?}"
        );
        let caught = format!(
            "var a = [3, 2, 1]; Object.defineProperty(a, 1, {{ get: function () {{ return a.{method}() && 5 }}, configurable: true }}); \
             try {{ a.{method}() }} catch (e) {{ print(e.name, e.message) }}"
        );
        assert_eq!(
            lines(&caught),
            ["RangeError Maximum call stack size exceeded."]
        );
    }
    // The same through an array-like and a proxy.
    for source in [
        "var o = Object.create(Array.prototype); o.length = 3; Object.defineProperty(o, 1, { get: function () { return o.sort() && 5 }, configurable: true }); o.sort()",
        "var t = [3, 2, 1]; var p = new Proxy(t, { has: function (t, k) { return p.sort() && true } }); p.sort()",
    ] {
        let result = outcome(source, 50_000_000);
        assert!(
            matches!(result, Err(Error::StackOverflow)),
            "{source}: {result:?}"
        );
    }
}

/// Every step of the access runs in the script's own frames, so a step that does not end, and
/// a length that is too long to read, use up the instruction budget. That is its own error.
#[test]
fn the_access_consumes_the_instruction_budget() {
    for body in [
        // A getter, a setter, a trap and a comparator that do not end.
        "var a = [3, 2, 1]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); a.sort()",
        "var a = [3, 2, 1]; Object.defineProperty(a, 1, { get: function () { for (;;) {} }, configurable: true }); a.toSorted()",
        "var a = [3, 2, 1]; Object.defineProperty(a, 1, { get: function () { return 5 }, set: function () { for (;;) {} }, configurable: true }); a.sort()",
        "var p = new Proxy([3, , 1], { deleteProperty: function () { for (;;) {} } }); p.sort()",
        "var p = new Proxy([3, 2, 1, 4], { has: function (t, k) { for (;;) {} } }); p.sort()",
        "var p = new Proxy([3, 2, 1, 4], { set: function (t, k, v) { for (;;) {} } }); p.sort()",
        "var a = [3, 2, 1]; Object.defineProperty(a, 1, { get: function () { return 5 }, configurable: true }); a.sort(function () { for (;;) {} })",
        // A length that has to be read to the end.
        "var o = Object.create(Array.prototype); o.length = 100000000; o.sort()",
        "var o = Object.create(Array.prototype); o.length = 100000000; o[0] = 2; o.toSorted()",
        "var o = Object.create(Array.prototype); o.length = 4294967295; o.sort()",
        "var p = new Proxy(Object.create(Array.prototype), {}); p.length = 4294967295; p.sort()",
    ] {
        let result = outcome(body, 2_000_000);
        // `toSorted` of a length that does not fit is a refusal and not a budget.
        if body.contains("o.length = 100000000; o[0] = 2; o.toSorted()") {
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

/// An object with more elements than a sort holds is refused, not sorted in part.
#[test]
fn more_elements_than_the_sort_holds_are_refused() {
    for body in [
        "var o = Object.create(Array.prototype); o.length = 2000000; o.toSorted()",
        "var o = Object.create(Array.prototype); o.length = 1 << 21; o[0] = 1; o.toSorted()",
        "var a = []; a.length = 2000000; Object.defineProperty(a, 1, { get: function () { return 1 }, configurable: true }); a.toSorted()",
    ] {
        let result = outcome(body, 10_000_000);
        assert!(
            matches!(result, Err(Error::StringLimit)),
            "{body}: {result:?}"
        );
    }
    // A length above 2 ** 32 - 1 is the RangeError that the native shell throws.
    assert_eq!(
        lines(
            "var o = Object.create(Array.prototype); o.length = 4294967296; try { o.toSorted() } catch (e) { print(e.name) }"
        ),
        ["RangeError"]
    );
}

/// The elements of a sort that script reads are reserved against the realm as they arrive
/// and given back when the sort's object is collected, so a sort that a throw abandons costs
/// nothing in the end, and a sort that does not fit is refused, not answered.
#[test]
fn a_sort_that_script_reads_reserves_storage_and_gives_it_back() {
    let out = lines(
        r#"var word = 'x';
           for (var i = 0; i < 11; ++i) word += word;
           var strings = [];
           for (var i = 0; i < 500; ++i) strings.push(word + i);
           var thrown = 0;
           // Each of these holds the strings of 500 elements, 2 MB, until it is collected:
           // 200 of them are far more than the realm can hold at once.
           for (var i = 0; i < 200; ++i) {
               var a = strings.slice();
               Object.defineProperty(a, 0, { get: function () { return 'a' }, set: function () {}, configurable: true });
               a.push({ toString: function () { throw 1 } });
               try { a.sort() } catch (e) { ++thrown }
           }
           print(thrown);"#,
    );
    assert_eq!(out, ["200"]);
    // 7 buffers of 16 MiB and one 8 KiB short of 16 MiB leave 8 KiB: a sort of 100 elements
    // takes 4.8 KiB, so strings of more than 16 bytes each do not fit.
    let full = "var keep = []; for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24)); \
                var last = new Uint8Array((1 << 24) - 8192); \
                var small = [], long = []; \
                for (var i = 0; i < 100; ++i) small.push(100 - i); \
                for (var i = 0; i < 100; ++i) long.push('abcdefghijklmnopqrst' + i); \
                var get = { get: function () { return 7 }, set: function () {}, configurable: true }; \
                Object.defineProperty(small, 5, get); Object.defineProperty(long, 5, get); ";
    for body in ["long.sort()", "long.toSorted()"] {
        let result = script(&format!("{full} {body}")).execute_value(10_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{body}: {result:?}"
        );
    }
    // A sort that fits runs and gives its reservation back, so the next one fits too.
    let out = lines(&format!(
        "{full} for (var round = 0; round < 5; ++round) small.sort(); \
         print(small.toSorted()[0], small[99])"
    ));
    assert_eq!(out, ["1 99"]);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 2] = [
    // An object that does not inherit the method is a TypeError natively.
    "try { print(({ length: 2, 0: 2, 1: 1 }).sort()) } catch (e) { print(e.name) }",
    // The string of a date needs the time zone.
    "var a = [new Date(0), 'a']; Object.defineProperty(a, 1, { get: function () { return 'b' }, set: function () {}, configurable: true }); print(a.sort().length)",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for source in REFUSED {
        assert!(refused(source), "{source}");
    }
}

// ---------------------------------------------------------------------------------------
// Live comparison with the pinned native shell.
// ---------------------------------------------------------------------------------------

fn required(name: &str, value: Option<std::ffi::OsString>) -> std::ffi::OsString {
    value.unwrap_or_else(|| panic!("set {name} to run the live comparison"))
}

fn live_binaries() -> (std::ffi::OsString, std::path::PathBuf) {
    let native = required("NATIVE_JSC", std::env::var_os("NATIVE_JSC"));
    let release = required("WEBKIT_RELEASE", std::env::var_os("WEBKIT_RELEASE"));
    (native, std::path::Path::new(&release).join("lib"))
}

/// Run a program and return its output. The native shell needs its own libraries.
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

static PROGRAMS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Write `program` to a file of its own.
fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_array_sort_access_{}_{number}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    file
}

/// Run `program` in both shells and return the output they agree on.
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

/// The programs whose output the other tests spell out, so those expectations are the native
/// ones.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    for (program, expected) in [
        (READS, &READS_OUT[..]),
        (PROXIES, &PROXIES_OUT[..]),
        (ARRAY_LIKES, &ARRAY_LIKES_OUT[..]),
    ] {
        let output = compare_with_native(program);
        assert_eq!(output.lines().collect::<Vec<_>>(), expected, "{program}");
    }
}

/// The uncaught stack exhaustion of the tests above is a `RangeError` natively, and the
/// native shell throws what the script catches.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_throws_what_this_engine_reports_as_a_limit() {
    let output = compare_with_native(
        "var a = [3, 2, 1]; Object.defineProperty(a, 1, { get: function () { return a.sort() && 5 }, configurable: true }); \
         try { a.sort() } catch (e) { print(e.name, e.message) } \
         var o = Object.create(Array.prototype); o.length = 4294967296; try { o.toSorted() } catch (e) { print(e.name) }",
    );
    assert_eq!(
        output.lines().collect::<Vec<_>>(),
        ["RangeError Maximum call stack size exceeded.", "RangeError"]
    );
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_this_engine_refuses() {
    let (native, library) = live_binaries();
    for source in REFUSED {
        let file = program_file(source);
        let output = run_program(&native, Some(&library), &file);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(!output.is_empty(), "{source}");
    }
}
