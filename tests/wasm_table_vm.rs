// SPDX-License-Identifier: BSD-3-Clause
//! `WebAssembly.Table` in compiled scripts: construction, `length`, `get`, `set` and `grow`, tables
//! that scripts and instances share (imported, exported, grown from either side), the values an
//! `externref` table holds and how long they live, and the limits. The live tests compare the real
//! shell with the pinned native one.
//!
//! ```text
//! NATIVE_JSC=<path to jsc> WEBKIT_RELEASE=<release dir> \
//!     cargo test --test wasm_table_vm -- --include-ignored
//! ```

use jsc_rs::compiler::{Error as CompileError, compile};
use jsc_rs::interpreter::Error;
use std::process::Command;

/// The programs both shells run: the modules, then one independent statement per line, and what
/// the pinned native shell printed for them.
const CORPUS: &str = include_str!("wasm_table_vm/corpus.js");
const GOLDEN: &str = include_str!("wasm_table_vm/corpus.golden");
/// The same for tables of functions, over modules whose functions sit in their own tables.
const FUNCREF: &str = include_str!("wasm_table_vm/funcref.js");
const FUNCREF_GOLDEN: &str = include_str!("wasm_table_vm/funcref.golden");

/// The corpus up to its first test, which defines the modules and helpers.
fn prelude() -> &'static str {
    let end = CORPUS.find("t('").expect("the corpus has tests");
    &CORPUS[..end]
}

fn program(body: &str) -> String {
    format!("{}\n{body}", prelude())
}

fn funcref_program(body: &str) -> String {
    let end = FUNCREF.find("t('").expect("the corpus has tests");
    format!("{}\n{body}", &FUNCREF[..end])
}

fn lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    compile(&source.encode_utf16().collect::<Vec<_>>())
        .unwrap()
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

fn refused(source: &str) -> bool {
    match compile(&source.encode_utf16().collect::<Vec<_>>()) {
        Err(CompileError::Unsupported { .. } | CompileError::Binding { .. }) => true,
        Err(other) => panic!("{source}: {other:?}"),
        Ok(script) => matches!(
            script.execute_value(100_000_000),
            Err(Error::Unsupported { .. })
        ),
    }
}

#[test]
fn the_corpus_prints_what_the_native_shell_printed() {
    let printed = lines(CORPUS).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 200, "{} lines", expected.len());
}

#[test]
fn the_funcref_corpus_prints_what_the_native_shell_printed() {
    let printed = lines(FUNCREF).join("\n");
    let out: Vec<&str> = printed.lines().collect();
    let expected: Vec<&str> = FUNCREF_GOLDEN.lines().collect();
    for (index, (got, want)) in out.iter().zip(&expected).enumerate() {
        assert_eq!(got, want, "output line {}", index + 1);
    }
    assert_eq!(out.len(), expected.len());
    assert!(expected.len() > 135, "{} lines", expected.len());
}

/// Programs over the funcref corpus modules and what the native shell printed for each.
const FUNCREF_PROGRAMS: &[(&str, &[&str])] = &[
    // A function of one instance in the table of another, however it gets there.
    (
        "var a = E(), b = E(); a.tab.set(3, b.seven); print(a.callind(3), a.tab.get(3) === b.seven)",
        &["7 true"],
    ),
    (
        "var a = E(), b = E(); a.tab.grow(1, b.seven); print(a.tab.length, a.tab.get(4) === b.seven)",
        &["5 true"],
    ),
    (
        "var a = E(), b = E(); b.tab.set(0, a.tab.get(2)); print(b.tab.get(0) === a.tab.get(2), b.callind(0))",
        &["true 5"],
    ),
    (
        "var a = E(), b = E(); var h = FT(1); h.set(0, b.seven); a.tab.set(0, h.get(0)); print(a.callind(0), a.tab.get(0) === b.seven)",
        &["7 true"],
    ),
    (
        r#"var T = FT(4);
(function () { for (var i = 0; i < 4; i++) { var e = E(); T.set(i, e.tab.get(i % 3)); } })();
for (var i = 0; i < 3000; i++) { var junk = E(); junk.tab.get(2); }
print(T.get(0)(), T.get(1)(3), T.get(2)(), T.get(3)());
print(T.get(0) === T.get(3), T.get(0) === T.get(1), T.length);"#,
        &["7 4 5 7", "false false 4"],
    ),
    (
        r#"var tb = E().tab, f = tb.get(2), g = tb.get(0);
for (var i = 0; i < 3000; i++) { var junk = E(); junk.tab.get(2); }
print(tb.get(2) === f, f(), g(), tb.length);
print(tb.grow(1, f), tb.get(4) === f, tb.get(4)(), tb.length);
tb.set(0, f); print(tb.get(0) === f, tb.get(0)(), g === tb.get(0));"#,
        &["true 5 7 4", "4 true 5 5", "true 5 false"],
    ),
    (
        r#"var A = [E().seven, E().inc]; A.push(E().tab.get(2));
var U = FT(3); for (var i = 0; i < 3; i++) U.set(i, A[i]);
var e = E(), T = FT(1), n = 0;
for (var i = 0; i < 140000; i++) { T.set(0, i % 3 == 0 ? e.seven : i % 3 == 1 ? e.inc : e.tab.get(2)); n += T.get(0) === e.seven ? 1 : 0; }
print(n, T.get(0)(), T.length);
A = null;
for (var i = 0; i < 3000; i++) { var junk = E(); }
print(U.get(0)(), U.get(1)(1), U.get(2)(), U.get(0) === U.get(0), U.get(1) === U.get(2));"#,
        &["46667 1 1", "7 2 5 true false"],
    ),
    (
        r#"var a = E(), b = E(), T = FT(2);
T.set(0, a.seven); T.set(1, b.tab.get(1));
print(T.get(0) === a.seven, T.get(1) === b.inc, T.get(1) === a.inc);
a.tab.set(3, T.get(0)); print(a.tab.get(3) === a.seven, a.callind(3));
a.tab.grow(1, T.get(0)); print(a.tab.length, a.tab.get(4) === a.seven, a.callind(4));"#,
        &["true true false", "true 7", "5 true 7"],
    ),
];

fn check_funcref(index: usize) {
    let (body, expected) = FUNCREF_PROGRAMS[index];
    assert_eq!(lines(&funcref_program(body)), expected, "{body}");
}

#[test]
fn functions_in_a_table_the_script_made_outlive_their_instances() {
    check_funcref(0);
}

#[test]
fn a_function_is_one_object_however_it_is_reached_and_survives_collection() {
    check_funcref(1);
}

#[test]
fn funcref_tables_recycle_their_handles_and_keep_the_ones_in_use() {
    check_funcref(2);
}

#[test]
fn functions_move_between_tables_of_the_same_instance_and_the_scripts() {
    check_funcref(3);
}

/// What the engine runs and this one refuses: a table of functions that an instance imports.
const FUNCREF_REFUSED: &[&str] = &[
    "var b = E(); print(inst(IMPF, { env: { t: b.tab } }) !== null)",
    "print(inst(IMPF, { env: { t: FT(2) } }) !== null)",
];

#[test]
fn an_imported_table_of_functions_is_refused() {
    for &body in FUNCREF_REFUSED {
        assert!(refused(&funcref_program(body)), "{body}");
    }
}

/// Programs over the corpus modules and what the native shell printed for each.
const PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"var a = { n: 1 }, b = { n: 2 }, T = TB(2); T.set(0, a); T.set(1, b);
var x = inst(IMP2, { env: { t: T } }).exports, y = inst(IMP2, { env: { t: T } }).exports;
x.swap(0, 1); print(T.get(0) === b, T.get(1) === a);
y.dup(0, 1); print(T.get(1) === b, x.isnull(1));
x.toown(0, 0); print(x.own.get(0) === b, y.own.get(0));
var z = inst(IMPT, { env: { t: x.own } }).exports; print(z.grow(2), x.own.length, x.ownsize(), z.t === x.own);
x.own.set(3, a); z.clear(3); print(x.own.get(3), z.isnull(3), z.isnull(0));"#,
        &["true true", "true 0", "true null", "2 4 4 true", "null 1 0"],
    ),
    (
        r#"var T = new WebAssembly.Table({ element: 'externref', initial: 2, maximum: 4 });
print(T.grow(1), T.grow(1), T.length);
try { T.grow(1) } catch (e) { print(e.name, e.message) }
try { T.get(4) } catch (e) { print(e.name, e.message) }
try { T.set(4, 1) } catch (e) { print(e.name, e.message) }
try { T.get(-1) } catch (e) { print(e.name, e.message) }
try { new WebAssembly.Table({ element: 'externref', initial: 10000001 }) } catch (e) { print(e.name, e.message) }
try { new WebAssembly.Table({ element: 'externref', initial: 5, maximum: 4 }) } catch (e) { print(e.name, e.message) }
try { new WebAssembly.Table({ element: 'externref', initial: 1, minimum: 1 }) } catch (e) { print(e.name, e.message) }
try { WebAssembly.Table({ element: 'externref', initial: 1 }) } catch (e) { print(e.name, e.message) }
print(new WebAssembly.Table({ element: 'externref', initial: 3, maximum: 4294967295 }).length);
print(new WebAssembly.Table({ element: 'externref', minimum: '2' }).length, new WebAssembly.Table({ element: 'externref', initial: 1.9 }).length);"#,
        &[
            "2 3 4",
            "RangeError WebAssembly.Table.prototype.grow could not grow the table",
            "RangeError WebAssembly.Table.prototype.get expects an integer less than the length of the table",
            "RangeError WebAssembly.Table.prototype.set expects an integer less than the length of the table",
            "TypeError Expect an integer argument in the range: [0, 2^32 - 1]",
            "RangeError WebAssembly.Table 'initial' value is above the upper bound 10000000",
            "RangeError 'maximum' property must be greater than or equal to the 'initial' property",
            "TypeError WebAssembly.Table 'initial' and 'minimum' options are specified at the same time",
            "TypeError calling WebAssembly.Table constructor without new is invalid",
            "3",
            "2 1",
        ],
    ),
    (
        r#"var T = TB(1), last;
for (var i = 0; i < 200000; i++) { last = { i: i }; T.set(0, last); }
print(T.get(0) === last, T.get(0).i);
var keep = TB(64, null), junk;
for (var i = 0; i < 64; i++) keep.set(i, { id: i, s: 'k' + i });
for (var r = 0; r < 100; r++) { junk = []; for (var j = 0; j < 300; j++) junk.push({ a: j, b: 'x' + j + r }); }
var ok = 0; for (var i = 0; i < 64; i++) if (keep.get(i).id === i && keep.get(i).s === 'k' + i) ok++;
print(ok);"#,
        &["true 199999", "64"],
    ),
    (
        r#"var n = 0;
for (var i = 0; i < 1000; i++) { var T = new WebAssembly.Table({ element: 'externref', initial: 1 }); n += T.length }
print(n);
var m = 0;
for (var i = 0; i < 400; i++) { var e = inst(IMP2, { env: { t: TB(2) } }).exports; m += e.ownsize() }
print(m);"#,
        &["1000", "800"],
    ),
    (
        r#"var e = (function () { return inst(IMP2, { env: { t: TB(3, 'v') } }).exports })();
var junk;
for (var r = 0; r < 100; r++) { junk = []; for (var j = 0; j < 300; j++) junk.push({ a: j, b: 'x' + j + r }); }
print(e.size(), e.t.get(1), e.t.length, e.own.length);
e.t.set(0, e.own); print(e.t.get(0) === e.own, e.isnull(0));
var t2 = e.t; e = null;
for (var r = 0; r < 100; r++) { junk = []; for (var j = 0; j < 300; j++) junk.push({ a: j, b: 'x' + j + r }); }
print(t2.get(0).length, t2.get(1));"#,
        &["3 v 3 2", "true 0", "2 v"],
    ),
    (
        r#"var T = new WebAssembly.Table({ element: 'externref', initial: 2 }, 'init');
var s = Symbol('s'), big = 2n ** 70n, f = function () { return 1 }, o = {};
T.set(0, s); T.set(1, big);
print(T.get(0) === s, T.get(1) === big, T.grow(3, o), T.get(2) === o, T.get(4) === o);
T.set(2, f); T.set(3, -0); T.set(4, NaN);
print(T.get(2) === f, Object.is(T.get(3), -0), Object.is(T.get(4), NaN));
T.set(0, undefined); T.set(1, null);
print(T.get(0), T.get(1), T.get(0) === undefined, T.get(1) === null);"#,
        &[
            "true true 2 true true",
            "true true true",
            "undefined null true true",
        ],
    ),
];

fn check(index: usize) {
    let (body, expected) = PROGRAMS[index];
    assert_eq!(lines(&program(body)), expected, "{body}");
}

#[test]
fn tables_are_shared_between_scripts_and_instances_in_both_directions() {
    check(0);
}

#[test]
fn limits_and_conversions_throw_the_engines_errors() {
    check(1);
}

#[test]
fn values_live_as_long_as_a_table_holds_them_and_no_longer() {
    check(2);
}

#[test]
fn tables_are_collected_and_their_room_is_given_back() {
    check(3);
}

#[test]
fn instances_and_tables_keep_each_other_alive() {
    check(4);
}

#[test]
fn every_kind_of_value_keeps_its_identity() {
    check(5);
}

/// Programs about what keeps a table's values alive, over the corpus modules, and what the native
/// shell printed for each. The cycles are only observable through the room a table reserves, which
/// a leak would fill, and through the handles, which a leak would run out of.
const LIFETIME_PROGRAMS: &[(&str, &[&str])] = &[
    (
        r#"function mk(n) { return new WebAssembly.Table({ element: 'externref', initial: n }); }
for (var i = 0; i < 20; i++) { var T = mk(1000000); T.set(0, { t: T }); }
print('object cycles');
for (var i = 0; i < 20; i++) { var U = mk(1000000); U.set(0, U); }
print('self cycles');
for (var i = 0; i < 10; i++) { var A = mk(1000000), B = mk(1000000); A.set(0, B); B.set(0, A); A.set(1, [A, B]); }
print('table pairs');
for (var i = 0; i < 20; i++) { var V = mk(1000000); var I = inst(IMPT, { env: { t: V } }); V.set(0, I); V.set(1, I.exports); }
print('instance cycles');"#,
        &[
            "object cycles",
            "self cycles",
            "table pairs",
            "instance cycles",
        ],
    ),
    (
        r#"function mk(n) { return new WebAssembly.Table({ element: 'externref', initial: n }); }
var kept = mk(4), n = 0;
for (var i = 0; i < 2200; i++) {
  var T = mk(64);
  for (var j = 0; j < 64; j++) T.set(j, { t: T, i: i, j: j });
  n += T.get(63).t === T && T.get(3).j === 3 ? 1 : 0;
}
print(n);
kept.set(0, 'alive');
print(kept.get(0), kept.length);"#,
        &["2200", "alive 4"],
    ),
    (
        r#"function mk(n) { return new WebAssembly.Table({ element: 'externref', initial: n }); }
function churn() { for (var i = 0; i < 20; i++) mk(1000000); }
var GM = mod(TY, sec(2, vec([impTable('env', 't', EXT, 2)])), funcs([2, 2, 0]), sec(6, vec([[0x6f, 1, 0xd0, 0x6f, 0x0b]])),
  exports([exp('t', 1, 0), exp('save', 0, 0), exp('load', 0, 1), exp('gnull', 0, 2)]),
  code([body([0x20, 0, 0x25, 0, 0x24, 0]), body([0x20, 0, 0x23, 0, 0x26, 0]), body([0x23, 0, 0xd1])]));
var e = (function () {
  var T = mk(2);
  T.set(0, { tag: 'kept only by a global' });
  var e = inst(GM, { env: { t: T } }).exports;
  e.save(0);
  T.set(0, null);
  return e;
})();
churn();
print(e.gnull());
e.load(1);
print(e.t.get(1).tag, e.t.get(0), e.gnull());
var T2 = mk(2); var e2 = inst(GM, { env: { t: T2 } }).exports;
T2.set(0, { v: 1 }); e2.save(0); T2.set(0, null);
e2 = null; T2 = null;
churn();
print('dropped');"#,
        &["0", "kept only by a global null 0", "dropped"],
    ),
    (
        r#"function mk(n) { return new WebAssembly.Table({ element: 'externref', initial: n }); }
function churn() { for (var i = 0; i < 20; i++) mk(1000000); }
var T = mk(4);
var objs = [{ id: 0 }, { id: 1 }, 'two', { id: 3 }];
for (var i = 0; i < 4; i++) T.set(i, objs[i]);
var x = inst(IMP2, { env: { t: T } }).exports, y = inst(IMP2, { env: { t: T } }).exports;
x.growown(2); x.toown(0, 1); y.toown(3, 0);
var own = x.own, yown = y.own;
objs = null; T = null; x = null; y = null;
churn();
print(own.get(1).id, yown.get(0).id, own.length, yown.length);
own.set(0, yown.get(0));
print(own.get(0) === yown.get(0), own.get(1) !== own.get(0));"#,
        &["0 3 4 2", "true true"],
    ),
    (
        r#"function mk(n) { return new WebAssembly.Table({ element: 'externref', initial: n }); }
var A = mk(64), B = mk(64), objs = [];
for (var i = 0; i < 64; i++) { var a = { a: i }, b = { b: i }; objs.push(a, b); A.set(i, a); B.set(i, b); }
var C = mk(1);
for (var i = 0; i < 30000; i++) { C.set(0, { c: i }); if (i % 10000 == 0) { A.set(0, A.get(0)); } }
var ok = 0, distinct = 0;
for (var i = 0; i < 64; i++) { if (A.get(i) === objs[2 * i] && B.get(i) === objs[2 * i + 1]) ok++; if (A.get(i) !== B.get(i) && A.get(i).a === i && B.get(i).b === i) distinct++; }
print(ok, distinct, C.get(0).c);
var D = mk(64);
for (var i = 0; i < 64; i++) D.set(i, A.get(i));
for (var i = 0; i < 30000; i++) C.set(0, i % 7 ? { c: i } : 'str' + i);
for (var i = 0; i < 64; i++) if (D.get(i) !== objs[2 * i]) throw 'lost ' + i;
print('shared', D.get(63).a, A.get(63) === D.get(63));"#,
        &["64 64 29999", "shared 63 true"],
    ),
];

fn check_lifetime(index: usize) {
    let (body, expected) = LIFETIME_PROGRAMS[index];
    assert_eq!(lines(&program(body)), expected, "{body}");
}

/// A table that holds an object that holds the table is garbage once the script lets go, with its
/// reserved room: the values of a table are reachable only through the table.
#[test]
fn cycles_through_tables_and_instances_are_collected() {
    check_lifetime(0);
}

/// The handles of dead tables come back, so cycles can be made past the number of handles there are.
#[test]
fn the_handles_of_collected_cycles_are_reused() {
    check_lifetime(1);
}

/// A value that only an instance's global holds, after the script and the table let go, lives as
/// long as the instance does and dies with it.
#[test]
fn an_instance_keeps_what_its_globals_hold() {
    check_lifetime(2);
}

/// Tables shared by live instances keep the values that wasm code moved between them, with nothing
/// else holding them, and the instances' own tables are reachable through the script's.
#[test]
fn shared_tables_keep_their_values_across_collections() {
    check_lifetime(3);
}

/// A handle names one value at a time: tables that hold values keep them, and each value its own,
/// while other tables make and release thousands of handles around them.
#[test]
fn handles_stay_unique_while_others_are_recycled() {
    check_lifetime(4);
}

/// Programs that run natively and require an unsupported interface here.
const REFUSED: &[&str] = &[
    // Room for growth is reserved when a table is made, so what passes it, or the buffer budget, is
    // refused where the engine's own limit is ten million entries.
    "print(new WebAssembly.Table({ element: 'externref', initial: 10000000 }).length)",
    "var tb = new WebAssembly.Table({ element: 'externref', initial: 2 }); print(tb.grow(9999998))",
    "print(inst(OWN).exports.t.grow(1000000))",
    "var held = []; for (var i = 0; i < 300; i++) held.push(new WebAssembly.Table({ element: 'externref', initial: 1 })); print(held.length)",
    // Importing a table of functions: its entries would be functions of any instance, where an
    // instance runs the indices of its own.
    "print(inst(IMPF, { env: { t: new WebAssembly.Table({ element: 'funcref', initial: 2 }) } }) !== null)",
    // 64-bit tables take and give BigInts.
    "print(new WebAssembly.Table({ element: 'externref', initial: 1n, address: 'i64' }).length)",
    // The prototype members are not function values here.
    "var tb = new WebAssembly.Table({ element: 'externref', initial: 1 }); print(typeof tb.get)",
    "var tb = new WebAssembly.Table({ element: 'externref', initial: 1 }); var g = tb.get; print(g.call(tb, 0))",
    "var tb = new WebAssembly.Table({ element: 'externref', initial: 1 }); print(tb.grow === tb.grow)",
    "print(typeof WebAssembly.Table)",
    "print(new WebAssembly.Table({ element: 'externref', initial: 1 }) instanceof WebAssembly.Table)",
    "print(WebAssembly.Table.prototype.get.call({}, 0))",
    "print(Object.getPrototypeOf(new WebAssembly.Table({ element: 'externref', initial: 1 })))",
    // for-in lists the prototype's enumerable members.
    "var n = 0; for (var k in new WebAssembly.Table({ element: 'externref', initial: 1 })) n++; print(n)",
    // Conversions and getters that would run script code.
    "print(new WebAssembly.Table({ element: { toString() { return 'externref' } }, initial: 1 }).length)",
    "print(new WebAssembly.Table({ get element() { return 'externref' }, initial: 1 }).length)",
    "print(new WebAssembly.Table({ element: 'externref', initial: { valueOf() { return 2 } } }).length)",
    "var tb = new WebAssembly.Table({ element: 'externref', initial: 2 }); print(tb.get({ valueOf() { return 1 } }))",
];

#[test]
fn unsupported_paths_fail_explicitly() {
    for &body in REFUSED {
        assert!(refused(&program(body)), "{body}");
    }
}

/// More live tables than the budget has room for are refused, not truncated, and the room comes
/// back when they die.
#[test]
fn live_tables_are_bounded_by_the_realm_budget() {
    let kept = "var held = []; for (var i = 0; i < 100; i++) held.push(new WebAssembly.Table({ element: 'externref', initial: 1 })); print(held.length);";
    assert_eq!(lines(&program(kept)), ["100"]);
    let more = "var held = []; for (var i = 0; i < 300; i++) held.push(new WebAssembly.Table({ element: 'externref', initial: 1 })); print(held.length);";
    assert!(refused(&program(more)));
    // A table that declares its maximum reserves only that much.
    let small = "var held = []; for (var i = 0; i < 3000; i++) held.push(new WebAssembly.Table({ element: 'externref', initial: 1, maximum: 8 })); print(held.length);";
    assert_eq!(lines(&program(small)), ["3000"]);
}

#[test]
fn a_table_too_big_for_the_budget_is_refused_not_truncated() {
    let big = "print(new WebAssembly.Table({ element: 'externref', initial: 2000000 }).length);";
    assert_eq!(lines(&program(big)), ["2000000"]);
    let too_big =
        "print(new WebAssembly.Table({ element: 'externref', initial: 2200000 }).length);";
    assert!(refused(&program(too_big)));
}

#[test]
fn making_big_tables_over_and_over_ends_the_script_at_the_wasm_budget() {
    let program = program(
        "for (;;) new WebAssembly.Table({ element: 'externref', initial: 1000000, maximum: 1000000 });",
    );
    let script = compile(&program.encode_utf16().collect::<Vec<_>>()).unwrap();
    assert!(matches!(
        script.execute_value(1_000_000_000),
        Err(Error::BudgetExceeded(_))
    ));
}

#[test]
fn a_table_the_script_gave_a_member_still_calls_it() {
    // The script's own method is the callee; the other members stay the table's.
    let out = lines(&program(
        "var tb = TB(2); tb.get = function () { return 'mine' }; tb.set(1, 5); print(tb.get(1), tb.length);",
    ));
    assert_eq!(out, ["mine 2"]);
}

#[test]
fn more_distinct_values_than_the_pool_holds_are_refused() {
    let held = "var T = new WebAssembly.Table({ element: 'externref', initial: 140000, maximum: 140000 }); for (var i = 0; i < 140000; i++) T.set(i, { i: i }); print(T.get(139999).i);";
    assert!(refused(&program(held)));
    // The same values over time, each replacing the last, are not.
    let churn =
        "var T = TB(1); for (var i = 0; i < 140000; i++) T.set(0, { i: i }); print(T.get(0).i);";
    assert_eq!(lines(&program(churn)), ["139999"]);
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

fn run_program(
    shell: &std::ffi::OsStr,
    library: Option<&std::path::Path>,
    file: &std::path::Path,
    extra: &[&str],
) -> String {
    let mut command = Command::new("timeout");
    command.arg("120s").arg(shell).args(extra).arg(file);
    if let Some(library) = library {
        command.env("LD_LIBRARY_PATH", library);
    }
    let output = command.output().expect("run the shell");
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{}: {}",
        shell.to_string_lossy(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("UTF-8 output")
}

static PROGRAMS_WRITTEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn program_file(program: &str) -> std::path::PathBuf {
    let number = PROGRAMS_WRITTEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!(
        "jsc_rs_wasm_table_vm_{}_{number}.js",
        std::process::id()
    ));
    std::fs::write(&file, program).expect("write the program");
    file
}

/// Run `program` in both shells and return the output they agree on.
fn compare_with_native(program: &str) -> String {
    let (native, library) = live_binaries();
    let file = program_file(program);
    let expected = run_program(&native, Some(&library), &file, &[]);
    let actual = run_program(
        env!("CARGO_BIN_EXE_jsc").as_ref(),
        None,
        &file,
        &["--max-instructions", "100000000"],
    );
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

/// The programs whose output the tests above spell out, so those expectations are native.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_programs() {
    for &(body, expected) in PROGRAMS {
        let printed = compare_with_native(&program(body));
        assert_eq!(printed.lines().collect::<Vec<_>>(), expected, "{body}");
    }
    for body in [
        "var tb = TB(2); tb.get = function () { return 'mine' }; tb.set(1, 5); print(tb.get(1), tb.length);",
        "var held = []; for (var i = 0; i < 100; i++) held.push(new WebAssembly.Table({ element: 'externref', initial: 1 })); print(held.length);",
        "var held = []; for (var i = 0; i < 3000; i++) held.push(new WebAssembly.Table({ element: 'externref', initial: 1, maximum: 8 })); print(held.length);",
        "print(new WebAssembly.Table({ element: 'externref', initial: 2000000 }).length);",
        "var T = TB(1); for (var i = 0; i < 140000; i++) T.set(0, { i: i }); print(T.get(0).i);",
    ] {
        compare_with_native(&program(body));
    }
}

/// The funcref corpus and its programs, as the native shell prints them.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_funcref_corpus_and_programs() {
    let expected = compare_with_native(FUNCREF);
    assert_eq!(expected, FUNCREF_GOLDEN, "the recorded output is stale");
    for &(body, expected) in FUNCREF_PROGRAMS {
        let printed = compare_with_native(&funcref_program(body));
        assert_eq!(printed.lines().collect::<Vec<_>>(), expected, "{body}");
    }
}

#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_the_funcref_programs_this_engine_refuses() {
    let (native, library) = live_binaries();
    for &body in FUNCREF_REFUSED {
        let wrapped =
            format!("try {{ {body} }} catch (e) {{ print('threw', e.name) }}\nprint('done')");
        let file = program_file(&funcref_program(&wrapped));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.ends_with("done\n"), "{body}: {output}");
    }
}

/// The lifetime programs, as the native shell prints them.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_lifetime_programs() {
    for &(body, expected) in LIFETIME_PROGRAMS {
        let printed = compare_with_native(&program(body));
        assert_eq!(printed.lines().collect::<Vec<_>>(), expected, "{body}");
    }
}

/// What this engine refuses is what the native shell runs, so each refusal marks a real gap.
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn native_runs_what_this_engine_refuses() {
    let (native, library) = live_binaries();
    for &body in REFUSED {
        // The native shell runs the program to its end, whatever it throws.
        let wrapped =
            format!("try {{ {body} }} catch (e) {{ print('threw', e.name) }}\nprint('done')");
        let file = program_file(&program(&wrapped));
        let output = run_program(&native, Some(&library), &file, &[]);
        std::fs::remove_file(&file).expect("remove the program");
        assert!(output.ends_with("done\n"), "{body}: {output}");
    }
}
