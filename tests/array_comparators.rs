// SPDX-License-Identifier: BSD-3-Clause
//! `Array.prototype.sort` and `toSorted` with a comparator that is a function. The compiler
//! lowers the call to a loop of ordinary bytecode, so the comparator shares the call stack,
//! the exception handlers and the instruction budget of the script, and the sort itself
//! (`jsc_rs::comparator_sort`) asks that loop for each comparison, in the order of the pinned
//! engine's stable sort: a binary insertion sort for a short input, then Powersort with a
//! galloping merge. A comparator with side effects, or one that is not a consistent order,
//! therefore sees and gets what the pinned shell gives.
//!
//! As natively, the elements are read once, before the first call: `sort` reads the present
//! slots below the length, inherited ones included, and `toSorted` reads every index. The
//! `undefined` elements are not compared and go after the others, and the holes after those.
//! The result is written back at the end, so a comparator that throws leaves the array as it
//! was, a change the comparator makes is overwritten, and a frozen or read-only array throws
//! at the first write, after the comparisons. All of it is compared with the pinned native
//! shell. The live tests need it:
//!
//! ```text
//! NATIVE_JSC=<bounded jsc wrapper> WEBKIT_RELEASE=<release dir> \
//!     cargo test --release --test array_comparators -- --include-ignored
//! ```
//!
//! Not covered here: a comparator whose result is an object, a bound function as a comparator,
//! and an array with elements that are accessors, own or inherited. They are refused.

use jsc_rs::compiler::{Error as CompileError, Script, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run, one independent statement per line, and what the pinned native
/// shell printed for them.
const CORPUS: &str = include_str!("array_comparators/corpus.js");
const GOLDEN: &str = include_str!("array_comparators/corpus.golden");

const CALLS: &str = r#"// The calls the comparator sees, in the order the pinned engine makes them.
function sorted(values, compare) {
    var log = [];
    var copy = values.slice();
    var result = copy.sort(function (a, b) { log.push(a + ':' + b); return compare(a, b); });
    return result.join() + ' <- ' + log.length + ' calls: ' + log.join(' ');
}
var up = function (a, b) { return a - b };
// Fewer than eight elements are only insertion sorted, each new element searched for by
// bisection.
print(sorted([], up));
print(sorted([1], up));
print(sorted([2, 1], up));
print(sorted([3, 1, 2], up));
print(sorted([5, 4, 3, 2, 1], up));
print(sorted([1, 2, 3, 4, 5, 6, 7], up));
print(sorted([3, 1, 4, 1, 5, 9, 2], up));
// A longer array is cut into runs, which are extended to 64 by insertion, then merged.
var seed = 7;
var next = function () { seed = (seed * 1103515245 + 12345) % 2147483648; return seed % 100 };
var long = [];
for (var i = 0; i < 20; ++i) long.push(next());
print(sorted(long, up));
// A run that is already in order costs one call for each neighbour, a run that is
// strictly descending is reversed.
var ordered = [];
for (var i = 0; i < 30; ++i) ordered.push(i);
print(sorted(ordered, up).split(' <- ')[1].split(' ')[0]);
print(sorted(ordered.slice().reverse(), up).split(' <- ')[1].split(' ')[0]);
// Merging two long runs where one side keeps winning gallops: far fewer calls than a
// linear merge makes.
var swap = [];
for (var i = 0; i < 300; ++i) swap.push((i + 150) % 300);
var log = [];
swap.sort(function (a, b) { log.push(1); return a - b });
print(log.length, swap[0], swap[299]);
var blocks = [];
for (var i = 0; i < 200; ++i) blocks.push((Math.floor(i / 30) ^ 1) * 30 + i % 30);
log = [];
blocks.sort(function (a, b) { log.push(1); return a - b });
print(log.length, blocks.slice(0, 5).join(), blocks[199]);
// toSorted calls it the same way, on a copy.
var source = [4, 2, 5, 1, 3];
var calls = [];
var copy = source.toSorted(function (a, b) { calls.push(a + ':' + b); return a - b });
print(copy.join(), source.join(), calls.join(' '));
// The comparator is called with two arguments and no receiver.
var seen = [];
[2, 1].sort(function (a, b) { 'use strict'; seen.push(this === undefined, arguments.length, typeof a); return 0 });
print(seen.join());"#;
const CALLS_OUT: [&str; 14] = [
    r#" <- 0 calls: "#,
    r#"1 <- 0 calls: "#,
    r#"1,2 <- 1 calls: 1:2"#,
    r#"1,2,3 <- 3 calls: 1:3 2:3 2:1"#,
    r#"1,2,3,4,5 <- 8 calls: 4:5 3:5 3:4 2:4 2:3 1:4 1:3 1:2"#,
    r#"1,2,3,4,5,6,7 <- 10 calls: 2:1 3:2 4:2 4:3 5:3 5:4 6:3 6:5 7:4 7:6"#,
    r#"1,1,2,3,4,5,9 <- 11 calls: 1:3 4:3 1:3 1:1 5:3 5:4 9:3 9:5 2:4 2:1 2:3"#,
    r#"0,0,12,12,16,16,20,20,28,40,56,56,60,60,72,76,84,84,96,96 <- 61 calls: 40:16 0:40 0:40 0:16 12:16 12:0 0:16 0:12 0:0 56:12 56:40 76:16 76:56 96:16 96:56 96:76 12:40 12:12 12:16 96:16 96:76 96:96 16:40 16:12 16:16 20:16 20:76 20:56 20:40 28:20 28:76 28:56 28:40 84:20 84:76 84:96 84:96 60:28 60:84 60:56 60:76 60:28 60:76 60:56 60:60 56:40 56:76 56:60 56:56 20:40 20:16 20:20 20:28 72:40 72:76 72:60 72:60 84:40 84:72 84:96 84:84"#,
    r#"29"#,
    r#"29"#,
    r#"321 0 299"#,
    r#"303 0,1,2,3,4 229"#,
    r#"1,2,3,4,5 4,2,5,1,3 2:4 5:4 1:4 1:2 3:4 3:2"#,
    r#"true,2,number"#,
];

const HOLES: &str = r#"// Holes, undefined and inherited elements.
var show = function (a) {
    var out = [];
    for (var i = 0; i < a.length; ++i) out.push(i in a ? (a[i] === undefined ? 'u' : String(a[i])) : 'h');
    return a.length + '[' + out.join(',') + ']';
};
var log = [];
var up = function (a, b) { log.push(a + ':' + b); return a - b };
// Holes stay at the end and the length is kept; undefined goes before the holes, and the
// comparator is never called with it.
var a = [3, , 1, undefined, 2, , 0];
a.sort(up);
print(show(a), log.join(' '));
// toSorted fills the holes in with undefined.
log = [];
var b = [3, , 1, undefined, 2, , 0];
print(show(b.toSorted(up)), show(b), log.join(' '));
// An array of only holes or undefined asks nothing.
log = [];
print(show(new Array(4).sort(up)), show([undefined, undefined].sort(up)), log.length);
// Elements inherited from the prototype are read like the array's own, and written as its own.
Array.prototype[1] = 9;
Array.prototype[3] = 0;
log = [];
var c = [3, , 1, , 2];
c.sort(up);
print(show(c), Object.keys(c).join(), log.join(' '));
log = [];
var d = [3, , 1, , 2];
print(show(d.toSorted(up)), Object.keys(d).join());
delete Array.prototype[1];
delete Array.prototype[3];
// Only indexes below the length are read, and own elements past what was sorted are deleted.
Array.prototype[8] = 'past';
var e = [2, 1, , , ];
e.sort(up);
print(show(e), 8 in e);
delete Array.prototype[8];
// A huge sparse array is sorted by its present elements.
var s = [];
s[100000] = 1;
s[5] = 3;
s[50000] = 2;
s.sort(up);
print(s.length, Object.keys(s).join(), s[0], s[1], s[2]);
// A read-only inherited element cannot be written over.
Object.defineProperty(Array.prototype, 1, { value: 'ro', writable: false, configurable: true });
var f = [3, , 1];
try { f.sort(function (a, b) { return String(a) < String(b) ? -1 : 1 }) } catch (error) { print(error.name + ': ' + error.message) }
print(f.join());
delete Array.prototype[1];"#;
const HOLES_OUT: [&str; 9] = [
    r#"7[0,1,2,3,u,h,h] 1:3 2:3 2:1 0:2 0:1"#,
    r#"7[0,1,2,3,u,u,u] 7[3,h,1,u,2,h,0] 1:3 2:3 2:1 0:2 0:1"#,
    r#"4[h,h,h,h] 2[u,u] 0"#,
    r#"5[0,1,2,3,9] 0,1,2,3,4 9:3 1:9 1:3 0:3 0:1 2:3 2:1"#,
    r#"5[0,1,2,3,9] 0,2,4"#,
    r#"4[1,2,h,h] true"#,
    r#"100001 0,1,2 1 2 3"#,
    r#"TypeError: Attempted to assign to readonly property."#,
    r#"1,ro,1"#,
];

const MUTATION: &str = r#"// The sort works on what the array held when it began and writes the result back at the end.
var show = function (a) {
    var out = [];
    for (var i = 0; i < a.length; ++i) out.push(i in a ? String(a[i]) : 'h');
    return a.length + '[' + out.join(',') + ']';
};
var run = function (name, array, mutate) {
    var calls = 0, log = [];
    try {
        array.sort(function (a, b) { log.push(a + ':' + b); ++calls; mutate(array, calls); return a - b });
        print(name, show(array), log.join(' '));
    } catch (error) {
        print(name, error.name + ': ' + error.message, show(array), log.join(' '));
    }
};
run('push', [3, 1, 2], function (a) { a.push(99) });
run('pop', [3, 1, 2], function (a) { a.pop() });
run('clear', [3, 1, 2], function (a) { a.length = 0 });
run('shrink', [5, 4, 3, 2, 1], function (a) { a.length = 2 });
run('grow', [3, 1, 2], function (a) { a.length = 10 });
run('write', [3, 1, 2], function (a) { a[0] = 100; a[2] = -100 });
run('delete', [3, 1, 2], function (a) { delete a[1] });
run('reverse', [3, 1, 2], function (a, n) { if (n == 1) a.reverse() });
run('resort', [3, 1, 2], function (a, n) { if (n == 1) a.sort(function (x, y) { return y - x }) });
run('freeze', [3, 1, 2], function (a) { Object.freeze(a) });
run('seal', [3, 1, 2, , ], function (a) { Object.seal(a) });
run('prevent', [3, 1, 2, , ], function (a) { Object.preventExtensions(a) });
run('readonly', [3, 1, 2], function (a) { Object.defineProperty(a, 1, { writable: false }) });
run('nonconfigurable', [3, 1, 2, , ], function (a) { Object.defineProperty(a, 2, { configurable: false }) });
run('length', [3, 1, 2], function (a) { Object.defineProperty(a, 'length', { writable: false }) });
// The sort is not seen from the comparator until it is done, and toSorted never is.
var seen = [];
var a = [3, 1, 2];
a.sort(function (x, y) { seen.push(a.join()); return x - y });
print(seen.join(' '), a.join());
var b = [3, 1, 2];
var copy = b.toSorted(function (x, y) { b.push(7); return x - y });
print(copy.join(), b.join());
// Sorting the array from its own comparator.
var depth = 0, deepest = 0;
var recursive = function (x, y) { ++depth; deepest = Math.max(deepest, depth); if (depth < 3) [2, 1, 0].sort(recursive); --depth; return x - y };
print([3, 1, 2, 5, 4].sort(recursive).join(), deepest);
// A frozen array that has nothing to sort is left alone.
var one = Object.freeze([1]);
print(one.sort(function () { throw 1 }) === one);"#;
const MUTATION_OUT: [&str; 19] = [
    r#"push 6[1,2,3,99,99,99] 1:3 2:3 2:1"#,
    r#"pop 3[1,2,3] 1:3 2:3 2:1"#,
    r#"clear 3[1,2,3] 1:3 2:3 2:1"#,
    r#"shrink 5[1,2,3,4,5] 4:5 3:5 3:4 2:4 2:3 1:4 1:3 1:2"#,
    r#"grow 10[1,2,3,h,h,h,h,h,h,h] 1:3 2:3 2:1"#,
    r#"write 3[1,2,3] 1:3 2:3 2:1"#,
    r#"delete 3[1,2,3] 1:3 2:3 2:1"#,
    r#"reverse 3[1,2,3] 1:3 2:3 2:1"#,
    r#"resort 3[1,2,3] 1:3 2:3 2:1"#,
    r#"freeze TypeError: Attempted to assign to readonly property. 3[3,1,2] 1:3 2:3 2:1"#,
    r#"seal 4[1,2,3,h] 1:3 2:3 2:1"#,
    r#"prevent 4[1,2,3,h] 1:3 2:3 2:1"#,
    r#"readonly TypeError: Attempted to assign to readonly property. 3[1,1,2] 1:3 2:3 2:1"#,
    r#"nonconfigurable 4[1,2,3,h] 1:3 2:3 2:1"#,
    r#"length 3[1,2,3] 1:3 2:3 2:1"#,
    r#"3,1,2 3,1,2 3,1,2 1,2,3"#,
    r#"1,2,3 3,1,2,7,7,7"#,
    r#"1,2,3,4,5 3"#,
    r#"true"#,
];

const THROWING: &str = r#"// A comparator that throws abandons the sort, and the array is as it was.
var thrown = function (compare) {
    try { compare(); return 'no exception' } catch (error) { return typeof error === 'object' ? error.name + ': ' + error.message : 'threw ' + String(error) }
};
for (var k = 1; k <= 5; ++k) {
    var a = [5, 3, 8, 1, 9, 2, 7, 4, 6];
    var calls = 0;
    print(k, thrown(function () { a.sort(function (x, y) { if (++calls == k) throw new RangeError('at ' + k); return x - y }) }), a.join(), calls);
}
var b = [3, 2, 1];
print(thrown(function () { b.sort(function () { throw undefined }) }), b.join());
print(thrown(function () { b.toSorted(function () { throw 'text' }) }), b.join());
print(thrown(function () { b.sort(function () { throw 7 }) }), b.join());
var c = [3, 2, 1];
print(thrown(function () { c.sort(function () { return new Array(-1) }) }), c.join());
// finally blocks of the comparator run, and a comparator can catch its own exceptions.
var log = [];
print(c.sort(function (x, y) { try { throw 1 } catch (e) { return x - y } finally { log.push('f') } }).join(), log.length);
// Many abandoned sorts are harmless.
var d = [];
for (var i = 0; i < 500; ++i) d.push(i % 17);
var caught = 0;
for (var i = 0; i < 100; ++i) try { d.sort(function () { throw i }) } catch (e) { ++caught }
print(caught, d.slice(0, 8).join());
// A throw during a nested sort passes through both.
var e = [3, 2, 1];
print(thrown(function () { e.sort(function (x, y) { [2, 1].sort(function () { throw new TypeError('inner') }); return 0 }) }), e.join());"#;
const THROWING_OUT: [&str; 12] = [
    r#"1 RangeError: at 1 5,3,8,1,9,2,7,4,6 1"#,
    r#"2 RangeError: at 2 5,3,8,1,9,2,7,4,6 2"#,
    r#"3 RangeError: at 3 5,3,8,1,9,2,7,4,6 3"#,
    r#"4 RangeError: at 4 5,3,8,1,9,2,7,4,6 4"#,
    r#"5 RangeError: at 5 5,3,8,1,9,2,7,4,6 5"#,
    r#"threw undefined 3,2,1"#,
    r#"threw text 3,2,1"#,
    r#"threw 7 3,2,1"#,
    r#"RangeError: Array length must be a positive integer of safe magnitude. 3,2,1"#,
    r#"1,2,3 3"#,
    r#"100 0,1,2,3,4,5,6,7"#,
    r#"TypeError: inner 3,2,1"#,
];

const RESULTS: &str = r#"// What a comparator may answer, and the checks before the first call.
var results = [true, false, undefined, null, NaN, -0, 0, 1, -1, 0.5, -0.5, Infinity, -Infinity, '-1', '1', 'abc', '', [], [-1], [1], {}, 1e300 * -1e300];
for (var i = 0; i < results.length; ++i) {
    var answer = results[i];
    var a = [4, 2, 5, 1, 3];
    var calls = 0;
    a.sort(function () { ++calls; return answer });
    print(typeof answer, String(answer), a.join(), calls);
}
// Only a number below zero, or false, puts the first element first. A boolean comparator that
// answers a > b is therefore a working one, and a < b is not.
print([5, 3, 9, 1, 7].sort(function (x, y) { return x > y }).join(), [5, 3, 9, 1, 7].sort(function (x, y) { return x < y }).join());
// A symbol or a BigInt cannot become a number.
var thrown = function (f) { try { f(); return 'no exception' } catch (e) { return e.name + ': ' + e.message } };
print(thrown(function () { [2, 1].sort(function () { return Symbol() }) }));
print(thrown(function () { [2, 1].sort(function () { return 1n }) }));
// Anything that is neither a function nor undefined is a TypeError, whatever the receiver.
var values = [null, 0, 1, 'f', true, {}, [], Symbol(), 1n, NaN];
var receivers = [function () { return [3, 1, 2] }, function () { return [] }, function () { return [1] }, function () { return new Array(3) }];
for (var i = 0; i < values.length; ++i) {
    var value = values[i];
    print(typeof value, receivers.map(function (make) { return thrown(function () { make().sort(value) }) + ' / ' + thrown(function () { make().toSorted(value) }) }).filter(function (x, j, all) { return all.indexOf(x) == j }).join(' | '));
}
print([3, 1, 2].sort(undefined).join(), [10, 9, 1].sort().join(), [10, 9, 1].sort(function () { return 0 }).join());
// The result is the array, and toSorted is a new array that is not frozen.
var a = [3, 1, 2];
print(a.sort(function (x, y) { return x - y }) === a, a.toSorted(function (x, y) { return x - y }) === a);
var frozen = Object.freeze([3, 1, 2]);
var copy = frozen.toSorted(function (x, y) { return x - y });
copy.push(4);
print(copy.join(), Object.isFrozen(copy));
// Stable: equal keys keep their order, and a comparator that is not an order does not break it.
var items = [];
for (var i = 0; i < 100; ++i) items.push({ key: (i * 7) % 5, index: i });
var inOrder = items.toSorted(function (x, y) { return x.key - y.key });
print(inOrder.every(function (item, i) { return i == 0 || inOrder[i - 1].key < item.key || (inOrder[i - 1].key == item.key && inOrder[i - 1].index < item.index) }));
var odd = [];
for (var i = 0; i < 70; ++i) odd.push((i * 37) % 71);
var n = 0;
odd.sort(function () { return ++n % 3 == 0 ? -1 : 1 });
print(odd.length, n, odd.slice(0, 10).join());"#;
const RESULTS_OUT: [&str; 40] = [
    r#"boolean true 4,2,5,1,3 6"#,
    r#"boolean false 3,1,5,2,4 8"#,
    r#"undefined undefined 4,2,5,1,3 6"#,
    r#"object null 4,2,5,1,3 6"#,
    r#"number NaN 4,2,5,1,3 6"#,
    r#"number 0 4,2,5,1,3 6"#,
    r#"number 0 4,2,5,1,3 6"#,
    r#"number 1 4,2,5,1,3 6"#,
    r#"number -1 3,1,5,2,4 8"#,
    r#"number 0.5 4,2,5,1,3 6"#,
    r#"number -0.5 3,1,5,2,4 8"#,
    r#"number Infinity 4,2,5,1,3 6"#,
    r#"number -Infinity 3,1,5,2,4 8"#,
    r#"string -1 3,1,5,2,4 8"#,
    r#"string 1 4,2,5,1,3 6"#,
    r#"string abc 4,2,5,1,3 6"#,
    r#"string  4,2,5,1,3 6"#,
    r#"object  4,2,5,1,3 6"#,
    r#"object -1 3,1,5,2,4 8"#,
    r#"object 1 4,2,5,1,3 6"#,
    r#"object [object Object] 4,2,5,1,3 6"#,
    r#"number -Infinity 3,1,5,2,4 8"#,
    r#"1,3,5,7,9 9,7,5,3,1"#,
    r#"TypeError: Cannot convert a symbol to a number"#,
    r#"TypeError: Conversion from 'BigInt' to 'number' is not allowed."#,
    r#"object TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"number TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"number TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"string TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"boolean TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"object TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"object TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"symbol TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"bigint TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"number TypeError: Array.prototype.sort requires the comparator argument to be a function or undefined / TypeError: Array.prototype.toSorted requires the comparator argument to be a function or undefined"#,
    r#"1,2,3 1,10,9 10,9,1"#,
    r#"true false"#,
    r#"1,2,3,4 false"#,
    r#"true"#,
    r#"70 312 0,37,62,6,3,28,43,46,21,61"#,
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
    assert!(expected.len() > 1500, "{} lines", expected.len());
}

#[test]
fn the_comparator_sees_the_calls_of_the_stable_sort() {
    assert_eq!(lines(CALLS), CALLS_OUT);
}

#[test]
fn holes_undefined_and_inherited_elements_are_read_and_written_as_natively() {
    assert_eq!(lines(HOLES), HOLES_OUT);
}

#[test]
fn the_sort_works_on_a_snapshot_and_commits_it_at_the_end() {
    assert_eq!(lines(MUTATION), MUTATION_OUT);
}

#[test]
fn a_comparator_that_throws_leaves_the_array_alone() {
    assert_eq!(lines(THROWING), THROWING_OUT);
}

#[test]
fn results_and_bad_comparators_are_handled_as_natively() {
    assert_eq!(lines(RESULTS), RESULTS_OUT);
}

/// The comparator is script code, so an endless one is stopped by the instruction budget like
/// any other loop, and so is a long sort.
#[test]
fn comparators_consume_the_instruction_budget() {
    for body in [
        "a.sort(function () { for (;;) {} })",
        "a.toSorted(function () { for (;;) {} })",
        "a.sort(function (x, y) { return x - y })",
        "a.toSorted(function (x, y) { return y - x })",
    ] {
        let source = format!("var a = []; for (var i = 0; i < 4096; ++i) a.push(i); {body}");
        let result = script(&source).execute_value(20_000);
        assert!(
            matches!(result, Err(Error::BudgetExceeded(_))),
            "{body}: {result:?}"
        );
    }
}

/// The sort reserves what it holds against the realm like a buffer, and gives it back when
/// its object is collected. A sort that is abandoned by a comparator that throws therefore
/// costs nothing in the end, and a sort that does not fit is refused, not answered.
#[test]
fn a_sort_reserves_storage_and_gives_it_back() {
    let out = lines(
        r#"var big = [];
           for (var i = 0; i < 20000; ++i) big.push(i % 97);
           var thrown = 0;
           // Each of these holds 320 KB until it is collected: 400 of them are far more than
           // the realm can hold at once.
           for (var i = 0; i < 400; ++i) {
               try { big.sort(function () { throw 1 }) } catch (e) { ++thrown }
           }
           print(thrown);"#,
    );
    assert_eq!(out, ["400"]);
    // 7 buffers of 16 MiB and one 2.5 KiB short of 16 MiB leave 2.5 KiB: a sort of 100
    // elements takes 1.6 KiB, and one of 200 takes more than is left.
    let full = "var keep = []; for (var i = 0; i < 7; ++i) keep.push(new Uint8Array(1 << 24)); \
                var last = new Uint8Array((1 << 24) - 2560); \
                var small = [], large = []; \
                for (var i = 0; i < 100; ++i) small.push(100 - i); \
                for (var i = 0; i < 200; ++i) large.push(200 - i); ";
    for body in [
        "large.sort(function (x, y) { return x - y })",
        "large.toSorted(function (x, y) { return x - y })",
    ] {
        let result = script(&format!("{full} {body}")).execute_value(10_000_000);
        assert!(
            matches!(result, Err(Error::Unsupported { .. })),
            "{body}: {result:?}"
        );
    }
    // A sort that fits runs and gives its reservation back, so the next one fits too.
    let out = lines(&format!(
        "{full} for (var round = 0; round < 5; ++round) {{ \
         small.sort(function (x, y) {{ return x - y }}); small.reverse() }} \
         print(small.toSorted(function (x, y) {{ return x - y }})[0], small.sort(function (x, y) {{ return y - x }})[0])"
    ));
    assert_eq!(out, ["1 100"]);
}

/// More elements than the sort holds are refused, not sorted in part.
#[test]
fn a_sort_of_more_elements_than_it_holds_is_refused() {
    let result = script("var a = []; a.length = 2000000; a.toSorted(function () { return 0 })")
        .execute_value(10_000_000);
    assert!(matches!(result, Err(Error::StringLimit)), "{result:?}");
}

/// Programs that run natively and that this engine must refuse, not answer. Each prints
/// something natively.
const REFUSED: [&str; 7] = [
    // A result that is an object converts through its own methods.
    "print([3, 1, 2].sort(function (x, y) { return { valueOf() { return x - y } } }) + '')",
    "print([3, 1, 2].sort(function (x, y) { return new Number(x - y) }) + '')",
    // A bound function is not something the loop can call.
    "print([3, 1, 2].sort(function (x, y) { return x - y }.bind(null)) + '')",
    // A method that the script put on a prototype further up the chain is not looked for.
    "Object.prototype.sort = function () { return 'polluted' }; var a = [3, 1, 2]; print(a.sort(function (x, y) { return x - y }).join())",
    // Elements that are accessors run script when they are read or written.
    "var a = [3, 1, 2]; Object.defineProperty(a, 1, { get: function () { return 5 }, set: function (v) { print('set', v) }, configurable: true }); print(a.sort(function (x, y) { return x - y }) + '')",
    "Object.defineProperty(Array.prototype, 1, { get: function () { return 5 }, configurable: true }); try { print([3, , 1].sort(function (x, y) { return x - y }) + '') } catch (e) { print(e.name) }",
    "Object.defineProperty(Array.prototype, 1, { get: function () { return 5 }, configurable: true }); print([3, , 1].toSorted(function (x, y) { return x - y }) + '')",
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
        "jsc_rs_array_comparators_{}_{number}.js",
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
        (CALLS, &CALLS_OUT[..]),
        (HOLES, &HOLES_OUT[..]),
        (MUTATION, &MUTATION_OUT[..]),
        (THROWING, &THROWING_OUT[..]),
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
