// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.sort` and `toSorted` in the default order, and with a comparator whose
//! result is an object. Both run script that the host cannot call: the `toString`,
//! `valueOf` and `Symbol.toPrimitive` of an element that is an object, and the same hooks of a
//! comparator's result. The compiler lowers the call to the loop that the comparator form
//! already uses (`Compiler::typed_sort`), which asks the sort for the next element to convert
//! and runs `ToString` on it with ordinary bytecode, so the hooks share the call stack, the
//! exception handlers and the instruction budget of the script.
//!
//! As natively, the elements are read once, then each one that is not `undefined` is converted,
//! in order and once, before anything is written: a conversion that throws leaves the array
//! as it was, and a change that a conversion makes is overwritten by the result. The strings
//! are compared by UTF-16 code units and equal strings keep their order. A result that is an
//! object is converted with `ToNumber` and not looked at as a boolean, so a `Boolean` object
//! is a number like any other. All of it is compared with the pinned native shell. The live
//! tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_default_sort -- --include-ignored
//! ```
//!
//! Not covered here: an array whose elements are accessors, own or inherited, an element that
//! is a `Date` (its string needs the time zone), and the
//! method as a value (`Array.prototype.sort.call`). They are refused or unsupported.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("array_default_sort/corpus.js");
const GOLDEN: &str = include_str!("array_default_sort/corpus.golden");

const ORDER: &str = r#"// The elements are read once, then each one that is not undefined is converted to a string, in
// order and once, before anything is written. Elements that are objects run script.
var log = [];
function named(name, text) { return { name: name, toString: function () { log.push(name); return text } } }
function names(array) { return array.map(function (x) { return typeof x === 'object' ? x.name : String(x) }).join() }
var a = [named('a', 'c'), 2, named('b', 'a'), , undefined, named('c', 'b')];
print(a.sort() === a, names(a), a.length, 3 in a, 4 in a, 5 in a);
print(log.join());
log = [];
var b = [named('a', 'c'), , named('b', 'a'), undefined];
var c = b.toSorted();
print(names(c), c.length, 1 in c, names(b), 1 in b);
print(log.join());
// A lone element is still converted, but an array of fewer than two elements is not looked at.
log = [];
var one = [named('lone', 'x'), undefined];
one.sort();
print(log.join());
log = [];
[named('single', 'x')].sort();
[named('single', 'x')].toSorted();
print(log.length);
// The conversions happen before the first write, so the array is unchanged while they run.
log = [];
var d = [3, 1, 2];
d.push({ toString: function () { log.push(typeof d[0] + d.length); return '0' } });
d.sort();
print(typeof d[0]);
print(log.join('|'), d.map(String).join());
// Equal strings stay in the order they had, whatever the elements are.
var e = [named('p', 'k'), 'k', named('q', 'k'), 'j', named('r', 'j')];
e.sort();
print(names(e));
// The keys are compared by code units, not by code points or numbers.
print([10, 9, 1, '￿', '𐀀', 'a', 100, -1, 0.5].sort().map(function (x) { return String(x).length + ':' + String(x).charCodeAt(0).toString(16) }).join());
"#;

const ORDER_OUT: [&str; 10] = [
    r#"true 2,b,c,a,undefined, 6 true true false"#,
    r#"a,b,c"#,
    r#"b,a,undefined,undefined 4 true a,,b,undefined false"#,
    r#"a,b"#,
    r#"lone"#,
    r#"0"#,
    r#"object"#,
    r#"number4 0,1,2,3"#,
    r#"j,r,p,k,q"#,
    r#"2:2d,3:30,1:31,2:31,3:31,1:39,1:61,2:d800,1:ffff"#,
];

const HOOKS: &str = r#"// An object is converted as ToString does it: Symbol.toPrimitive with the hint "string", or
// toString and then valueOf, and a symbol anywhere in it is a TypeError.
function attempt(f) { try { return f() } catch (e) { return e.name + ': ' + e.message } }
var log = [];
var primitive = { [Symbol.toPrimitive]: function (hint) { log.push(hint); return 'p' + hint } };
print(attempt(function () { return [primitive, 'a', 'pstring'].sort().map(String).join() }), log.join());
log = [];
var both = { toString: function () { log.push('toString'); return {} }, valueOf: function () { log.push('valueOf'); return 'v' } };
print(attempt(function () { return [both, 'u'].sort().length }), log.join());
log = [];
var neither = { toString: function () { return {} }, valueOf: function () { return {} } };
print(attempt(function () { return [neither, 'u'].sort().length }));
print(attempt(function () { return [{ toString: function () { return Symbol('s') } }, 'u'].sort().length }));
print(attempt(function () { return [{ [Symbol.toPrimitive]: function () { return {} } }, 'u'].sort().length }));
print(attempt(function () { return [{ [Symbol.toPrimitive]: 1 }, 'u'].sort().length }));
print(attempt(function () { return [{ [Symbol.toPrimitive]: null, toString: function () { return 'n' } }, 'a'].sort().length }));
print(attempt(function () { return [Object.create(null), 'a'].sort().length }));
print(attempt(function () { return [Symbol('s'), 'u'].sort().length }));
log = [];
var getter = { get toString() { log.push('get'); return function () { log.push('call'); return 'g' } } };
print(attempt(function () { return [getter, 'a'].sort().length }), log.join());
// Primitives, and the objects that convert as they always did.
print([10n, 9n, 100n, -1n].sort().join(), [[10], [9], [1, 2], []].sort().join('|'), [{}, 'a', '[object Object]'].sort().length);
print([new Number(10), new String('9'), new Boolean(false), 1].sort().map(String).join(), [new Error('x'), 'E'].sort().map(String).join('|'));
"#;

const HOOKS_OUT: [&str; 12] = [
    r#"a,pstring,pstring string,string"#,
    r#"2 toString,valueOf"#,
    r#"TypeError: No default value"#,
    r#"TypeError: Cannot convert a symbol to a string"#,
    r#"TypeError: Symbol.toPrimitive returned an object"#,
    r#"TypeError: Symbol.toPrimitive is not a function, undefined, or null"#,
    r#"2"#,
    r#"TypeError: No default value"#,
    r#"TypeError: Cannot convert a symbol to a string"#,
    r#"2 get,call"#,
    r#"-1,10,100,9 |1,2|10|9 3"#,
    r#"1,10,9,false E|Error: x"#,
];

const ABRUPT: &str = r#"// A conversion that throws stops the sort. Nothing has been written, so the array is as it was,
// and no later element is converted.
function attempt(f) { try { f(); return 'no error' } catch (e) { return e instanceof Error ? e.name + ': ' + e.message : 'threw ' + String(e) } }
var log = [];
function make(throwAt) {
    var count = 0;
    return [5, 3, 1, 4, 2].map(function (n) {
        return { n: n, toString: function () { log.push(n); if (count++ === throwAt) throw new RangeError('at ' + throwAt); return 's' + n } };
    });
}
function numbers(array) { return array.map(function (x) { return x.n }).join() }
for (var at = 0; at < 5; ++at) {
    log = [];
    var a = make(at);
    var before = numbers(a);
    print(attempt(function () { a.sort() }), log.join(), before === numbers(a));
    log = [];
    var b = make(at);
    print(attempt(function () { b.toSorted() }), log.join());
}
var plain = [3, { toString: function () { throw undefined } }, 1];
print(attempt(function () { plain.sort() }), plain[0], plain[2]);
print(attempt(function () { [3, { toString: function () { throw 5 } }, 1].sort() }));
// A symbol is a TypeError at its place in the order.
log = [];
var mixed = [{ toString: function () { log.push('before'); return 'a' } }, Symbol('s'), { toString: function () { log.push('after'); return 'b' } }];
print(attempt(function () { mixed.sort() }), log.join());
// A frozen array throws when the first sorted value is written, after the conversions.
log = [];
var frozen = [{ toString: function () { log.push('a'); return 'b' } }, { toString: function () { log.push('b'); return 'a' } }];
Object.freeze(frozen);
print(attempt(function () { frozen.sort() }), log.join());
print(frozen[0].toString(), frozen[1].toString());
log = [];
print(frozen.toSorted().map(function (x) { return x.toString() }).join(), log.length);
var done = [3, 1, 2];
print(attempt(function () { try { done.sort() } finally { log.push('finally') } }), done.join());
"#;

const ABRUPT_OUT: [&str; 17] = [
    r#"RangeError: at 0 5 true"#,
    r#"RangeError: at 0 5"#,
    r#"RangeError: at 1 5,3 true"#,
    r#"RangeError: at 1 5,3"#,
    r#"RangeError: at 2 5,3,1 true"#,
    r#"RangeError: at 2 5,3,1"#,
    r#"RangeError: at 3 5,3,1,4 true"#,
    r#"RangeError: at 3 5,3,1,4"#,
    r#"RangeError: at 4 5,3,1,4,2 true"#,
    r#"RangeError: at 4 5,3,1,4,2"#,
    r#"threw undefined 3 1"#,
    r#"threw 5"#,
    r#"TypeError: Cannot convert a symbol to a string before"#,
    r#"TypeError: Attempted to assign to readonly property. a,b"#,
    r#"b a"#,
    r#"a,b 4"#,
    r#"no error 1,2,3"#,
];

const SNAPSHOT: &str = r#"// The array may change while its elements are converted: the sort goes on with what the array
// held when it began, and writes the result at the end over whatever the array has become.
var log = [];
var a = [3, 1, { toString: function () { a.length = 0; a.push('x', 'y'); log.push('changed'); return '5' } }, 2];
a.sort();
print(a.join(), a.length, log.join());
var b = [{ toString: function () { b[1] = 'zzz'; b[2] = 'yyy'; return '5' } }, 2, 1];
print(b.sort().map(String).join());
var c = [{ toString: function () { c[9] = 'far'; return '5' } }, 2, 1];
c.sort();
print(c.join(), c.length, 9 in c);
var d = [{ toString: function () { d.length = 1; return '5' } }, 2, 1, 0];
d.sort();
print(d.length, d.join());
// A sort inside a conversion sorts its own snapshot.
var nested = 0;
var inner = [{ toString: function () { if (nested++ === 0) { inner.sort(); log.push('inner') } return '5' } }, 2, 1];
log = [];
print(inner.sort().map(String).join(), log.join());
// The receiver is frozen by a conversion: the writes fail.
var e = [{ toString: function () { Object.freeze(e); return '5' } }, 2, 1];
try { e.sort() } catch (error) { print(error.name) }
print(e.length, Object.isFrozen(e));
// toSorted does not touch the receiver, and the copy is what it was.
var f = [3, { toString: function () { f.push('late'); return '1' } }, 2];
var g = f.toSorted();
print(g.length, f.length, g.map(String).join());
// A length that was fixed before the sort throws when the tail is removed.
var h = [2, 1, , ];
Object.defineProperty(h, 'length', { writable: false });
print(h.sort().length);
"#;

const SNAPSHOT_OUT: [&str; 9] = [
    r#"1,2,3,5 2 changed,changed"#,
    r#"1,2,5"#,
    r#"1,2,5,,,,,,,far 10 true"#,
    r#"4 0,1,2,5"#,
    r#"1,2,5 inner"#,
    r#"TypeError"#,
    r#"3 true"#,
    r#"3 4 1,2,3"#,
    r#"3"#,
];

const RESULTS: &str = r#"// A comparator result that is an object is converted with ToNumber: its Symbol.toPrimitive, or
// valueOf and then toString, run once for each comparison. A boolean that is not an object is
// special: false orders the first element first, a Boolean object is a number like any other.
function attempt(f) { try { return f() } catch (e) { return e instanceof Error ? e.name + ': ' + e.message : 'threw ' + String(e) } }
var log = [];
var values = [3, 1, 2];
print(attempt(function () { return values.slice().sort(function (x, y) { return { valueOf: function () { log.push(x + ':' + y); return x - y } } }).join() }), log.join(' '));
log = [];
print(attempt(function () { return values.slice().sort(function (x, y) { return { [Symbol.toPrimitive]: function (hint) { log.push(hint); return x - y } } }).join() }), log.join(' '));
print(attempt(function () { return values.slice().sort(function (x, y) { return new Number(x - y) }).join() }));
print(attempt(function () { return values.slice().sort(function (x, y) { return { toString: function () { return String(x - y) } } }).join() }));
print(attempt(function () { return values.slice().sort(function (x, y) { return { valueOf: function () { return {} }, toString: function () { return String(y - x) } } }).join() }));
print(attempt(function () { return values.slice().sort(function (x, y) { return [x - y] }).join() }));
print(attempt(function () { return values.slice().sort(function (x, y) { return {} }).join() }));
print(attempt(function () { return values.slice().sort(function (x, y) { return new Boolean(x > y) }).join() }), attempt(function () { return values.slice().sort(function (x, y) { return x > y }).join() }));
print(attempt(function () { return values.slice().sort(function (x, y) { return new Boolean(x < y) }).join() }));
print(attempt(function () { return values.slice().sort(function (x, y) { return new String('-1') }).join() }));
// What is thrown, by the hook or by the conversion, stops the sort and leaves the array.
var a = [3, 1, 2];
print(attempt(function () { return a.sort(function (x, y) { return { valueOf: function () { throw new RangeError('hook') } } }) }), a.join());
print(attempt(function () { return a.sort(function (x, y) { return { valueOf: function () { return Symbol('s') } } }) }), a.join());
print(attempt(function () { return a.sort(function (x, y) { return { valueOf: function () { return 1n } } }) }), a.join());
print(attempt(function () { return a.sort(function (x, y) { return { [Symbol.toPrimitive]: function () { return {} } } }) }), a.join());
print(attempt(function () { return a.sort(function (x, y) { return Object.create(null) }) }), a.join());
// The same for toSorted and for typed arrays.
print(attempt(function () { return values.toSorted(function (x, y) { return { valueOf: function () { return y - x } } }).join() }));
print(attempt(function () { return new Int8Array(values).sort(function (x, y) { return { valueOf: function () { return y - x } } }).join() }));
print(attempt(function () { return new Float64Array(values).toSorted(function (x, y) { return new Boolean(x > y) }).join() }));
print(attempt(function () { return new Int8Array(values).sort(function (x, y) { return { valueOf: function () { throw new RangeError('typed') } } }).join() }));
// A hook may sort or change the array that is being sorted.
var b = [3, 2, 1];
print(attempt(function () { return b.sort(function (x, y) { return { valueOf: function () { b.push(0); b.length = 0; return x - y } } }).join() }), b.length);
"#;

const RESULTS_OUT: [&str; 20] = [
    r#"1,2,3 1:3 2:3 2:1"#,
    r#"1,2,3 number number number"#,
    r#"1,2,3"#,
    r#"1,2,3"#,
    r#"3,2,1"#,
    r#"1,2,3"#,
    r#"3,1,2"#,
    r#"3,1,2 1,2,3"#,
    r#"3,1,2"#,
    r#"2,1,3"#,
    r#"RangeError: hook 3,1,2"#,
    r#"TypeError: Cannot convert a symbol to a number 3,1,2"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed. 3,1,2"#,
    r#"TypeError: Symbol.toPrimitive returned an object 3,1,2"#,
    r#"TypeError: No default value 3,1,2"#,
    r#"3,2,1"#,
    r#"3,2,1"#,
    r#"3,1,2"#,
    r#"RangeError: typed"#,
    r#"1,2,3 3"#,
];

fn script(source: &str) -> Script {
    compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap()
}

/// The lines `print` produced, with the arguments joined by spaces.
fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    script(source)
        .execute_value_with_output(100_000_000, |args| {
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
fn elements_are_converted_in_order_once_before_anything_is_written() {
    assert_eq!(lines(ORDER), ORDER_OUT);
}

#[test]
fn the_hooks_of_to_string_run_as_natively() {
    assert_eq!(lines(HOOKS), HOOKS_OUT);
}

#[test]
fn a_conversion_that_throws_leaves_the_array_alone() {
    assert_eq!(lines(ABRUPT), ABRUPT_OUT);
}

#[test]
fn the_sort_works_on_a_snapshot_that_the_conversions_may_not_change() {
    assert_eq!(lines(SNAPSHOT), SNAPSHOT_OUT);
}

#[test]
fn a_comparator_result_that_is_an_object_is_converted_to_a_number() {
    assert_eq!(lines(RESULTS), RESULTS_OUT);
}

/// The hooks run in the script's own frames, so a conversion that does not end, and a lot of
/// them, use up the instruction budget.
#[test]
fn conversions_consume_the_instruction_budget() {
    for body in [
        "[{ toString: function () { for (;;) {} } }, 1].sort()",
        "[{ toString: function () { for (;;) {} } }, 1].toSorted()",
        "[2, 1].sort(function () { return { valueOf: function () { for (;;) {} } } })",
        "new Int8Array([2, 1]).sort(function () { return { valueOf: function () { for (;;) {} } } })",
        "a.sort()",
        "a.toSorted()",
    ] {
        let source = format!(
            "var a = []; for (var i = 0; i < 4096; ++i) a.push({{ toString: function () {{ return 's' + i }} }}); {body}"
        );
        let result = script(&source).execute_value(20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The strings of a sort are reserved against the realm with the rest of what it holds, and
/// given back when its object is collected. A sort that a conversion abandons therefore
/// costs nothing in the end, and a sort that does not fit is refused, not answered.
#[test]
fn a_sort_reserves_storage_and_gives_it_back() {
    let out = lines(
        r#"var word = 'x';
           for (var i = 0; i < 7; ++i) word += word;
           var strings = [];
           for (var i = 0; i < 5000; ++i) strings.push(word + i);
           var thrown = 0;
           // Each of these holds the strings of 5000 elements, 1.3 MB, until it is collected:
           // 300 of them are far more than the realm can hold at once.
           for (var i = 0; i < 300; ++i) {
               var a = strings.slice();
               a.push({ toString: function () { throw 1 } });
               try { a.sort() } catch (e) { ++thrown }
           }
           print(thrown);"#,
    );
    assert_eq!(out, ["300"]);
    // 7 buffers of 16 MiB and one 8 KiB short of 16 MiB leave 8 KiB: a sort of 100 elements
    // takes 4.8 KiB, so strings of more than 16 bytes each do not fit.
    let full = "var keep = []; for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24)); \
                var last = new Uint8Array((1 << 24) - 8192); \
                var small = [], long = []; \
                for (var i = 0; i < 100; ++i) small.push(100 - i); \
                for (var i = 0; i < 100; ++i) long.push('abcdefghijklmnopqrst' + i); ";
    for body in ["long.sort()", "long.toSorted()"] {
        let result = script(&format!("{full} {body}")).execute_value(10_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{body}: {result:?}"
        );
    }
    // A sort that fits runs and gives its reservation back, so the next one fits too.
    let out = lines(&format!(
        "{full} for (var round = 0; round < 5; ++round) {{ \
         small.sort(); small.reverse() }} \
         print(small.toSorted()[0], small.sort()[99])"
    ));
    assert_eq!(out, ["1 99"]);
}

/// More elements than the sort holds are refused, not sorted in part.
#[test]
fn a_sort_of_more_elements_than_it_holds_is_refused() {
    let result = script("var a = []; a.length = 2000000; a.toSorted()").execute_value(10_000_000);
    assert!(matches!(result, Err(Error::StringLimit)), "{result:?}");
}

const FUNCTION_ORDER: &str = r"
let f = function () { return 1 };
let a = [f, 'g', 'e'];
print(a.toSorted()[1] === f, a[0] === f);
print(a.sort()[1] === f, a[0], a[2]);";
const FUNCTION_ORDER_OUT: [&str; 2] = ["true true", "true e g"];

#[test]
fn default_sort_compares_functions_by_their_source() {
    assert_eq!(lines(FUNCTION_ORDER), FUNCTION_ORDER_OUT);
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 5] = [
    // Elements that are accessors run script when they are read or written.
    "var a = [3, 1, 2]; Object.defineProperty(a, 1, { get: function () { return 5 }, set: function (v) { print('set', v) }, configurable: true }); print(a.sort() + '')",
    "var a = [3, 1, 2]; Object.defineProperty(a, 1, { get: function () { return 5 }, configurable: true }); print(a.toSorted() + '')",
    "Object.defineProperty(Array.prototype, 1, { get: function () { return 5 }, configurable: true }); try { print([3, , 1].sort() + '') } catch (e) { print(e.name) }",
    "Object.defineProperty(Array.prototype, 1, { get: function () { return 5 }, configurable: true }); print([3, , 1].toSorted() + '')",
    // The string of a date needs the time zone.
    "print([new Date(0), 'a'].sort().length)",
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
        command.args(["--max-instructions", "100000000"]);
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
        "jsc_rs_array_default_sort_{}_{number}.js",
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
        (ORDER, &ORDER_OUT[..]),
        (FUNCTION_ORDER, &FUNCTION_ORDER_OUT[..]),
        (HOOKS, &HOOKS_OUT[..]),
        (ABRUPT, &ABRUPT_OUT[..]),
        (SNAPSHOT, &SNAPSHOT_OUT[..]),
        (RESULTS, &RESULTS_OUT[..]),
    ] {
        let output = compare_with_native(program);
        assert_eq!(output.lines().collect::<Vec<_>>(), expected, "{program}");
    }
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
