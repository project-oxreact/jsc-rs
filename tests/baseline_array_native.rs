// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Native reads of dense numeric arrays in the opt-in Baseline tier: counts taken from the
//! generated code itself, mutation between entries, refusals and exact instruction budgets
//! against the interpreter.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::baseline::{BaselineStats, BaselineTier};
use jsc_rs::compiler::{RuntimeValue, compile};

fn compile_js(source: &str) -> jsc_rs::compiler::Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile js")
}

fn show(value: &RuntimeValue) -> String {
    match value.as_utf16() {
        Some(units) => String::from_utf16_lossy(units),
        None => format!("{value:?}"),
    }
}

/// What a run observed: printed lines and the completion or the error.
#[derive(Debug, PartialEq)]
struct Run {
    printed: Vec<String>,
    outcome: Result<String, String>,
}

fn interpret(source: &str, budget: usize) -> Run {
    let script = compile_js(source);
    let mut printed = Vec::new();
    let outcome = script
        .execute_value_with_output(budget, |args| {
            printed.push(args.iter().map(show).collect::<Vec<_>>().join(" "));
        })
        .map(|value| show(&value))
        .map_err(|error| format!("{error:?}"));
    Run { printed, outcome }
}

fn baseline(source: &str, budget: usize) -> (Run, BaselineStats) {
    let script = compile_js(source);
    let mut tier = BaselineTier::new(&script);
    let mut printed = Vec::new();
    let outcome = tier
        .execute_value_with_output(budget, |args| {
            printed.push(args.iter().map(show).collect::<Vec<_>>().join(" "));
        })
        .map(|value| show(&value))
        .map_err(|error| format!("{error:?}"));
    (Run { printed, outcome }, tier.stats().clone())
}

const BIG: usize = 50_000_000;

/// The least budget under which the interpreter finishes `source`.
fn least_budget(source: &str) -> usize {
    let (mut low, mut high) = (1usize, 4_000_000usize);
    assert!(
        !matches!(interpret(source, high).outcome, Err(ref e) if e.contains("BudgetExceeded")),
        "program needs more than {high} instructions"
    );
    while low < high {
        let mid = low + (high - low) / 2;
        if matches!(&interpret(source, mid).outcome, Err(e) if e.contains("BudgetExceeded")) {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    low
}

/// Run `source` in the interpreter and in Baseline: the printed lines and the completion
/// match, and the budget that is just enough for one is just enough for the other.
fn check(source: &str) -> BaselineStats {
    let expected = interpret(source, BIG);
    let (actual, stats) = baseline(source, BIG);
    assert_eq!(actual, expected, "result diverged");
    assert!(
        expected.outcome.is_ok(),
        "the program must finish: {expected:?}"
    );
    let exact = least_budget(source);
    let (at, _) = baseline(source, exact);
    assert_eq!(
        at, expected,
        "baseline needs more than {exact} instructions"
    );
    // Running out in the middle of a loop, whatever instruction it falls on, stops at the same
    // place with the same output.
    for budget in [exact - 1, exact / 2, exact / 3, exact / 5 + 7] {
        let (cut, _) = baseline(source, budget);
        assert_eq!(
            cut,
            interpret(source, budget),
            "baseline and interpreter differ at budget {budget} of {exact}"
        );
    }
    stats
}

/// The line the program printed, from the interpreter, so that a test can pin what the program
/// means and not only that both tiers agree on it.
fn says(source: &str) -> String {
    interpret(source, BIG).printed.remove(0)
}

/// Like [`check`] without the exact-budget sweep, for programs too long to bisect.
fn check_result(source: &str) -> BaselineStats {
    let expected = interpret(source, BIG);
    let (actual, stats) = baseline(source, BIG);
    assert_eq!(actual, expected, "result diverged");
    assert!(
        expected.outcome.is_ok(),
        "the program must finish: {expected:?}"
    );
    stats
}

const WARM: &str = "
    function readAt(a, i) { return a[i]; }
    function writeAt(a, i, v) { a[i] = v; return a.length; }
    function writeStrict(a, i, v) { 'use strict'; a[i] = v; return a.length; }
    function lengthOf(a) { return a.length; }
    (function warm() {
        let a = [1, 2, 3];
        for (let k = 0; k < 80; k++) {
            readAt(a, k % 3);
            writeAt(a, k % 3, k);
            writeStrict(a, k % 3, k);
            lengthOf(a);
        }
    })();
    let out = '';
    function note(x) { out += String(x) + '|'; }
    function tryNote(f) { try { note(f()); } catch (e) { note(e.name + ': ' + e.message); } }
";

fn warmed(body: &str) -> String {
    format!("{WARM}\n{body}\nprint(out);\nout.length;")
}

/// Native reads of arrays copied into the frame: counts that come from the native code itself.
mod native {
    use super::*;

    /// A hot read-only loop over a dense numeric array runs with no property handoff.
    #[test]
    fn a_hot_read_only_loop_answers_every_element_and_length_read_natively() {
        let stats = check(
            "
            function f(arr) { let x = 0; for (let i = 0; i < 3000; i++) { x = (x + arr[i & 3] + i) & 65535; } return x; }
            function g(a) { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i]; } return s; }
            let arr = [7, 9, 11, 13], big = [];
            for (let i = 0; i < 400; i++) { big[i] = i * 3; }
            let t = 0;
            for (let k = 0; k < 6; k++) { t += f(arr) + g(big) + g(arr); }
            print(t);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.gets >= 18_000, "{array:?}");
        assert!(array.lengths >= 1_900, "{array:?}");
        // Only the instructions around an entry are left to the handoff.
        assert!(
            stats.native_property_handoffs * 20 < array.gets,
            "{stats:?}"
        );
    }

    #[test]
    fn doubles_negative_zero_and_nan_read_back_bit_for_bit() {
        let stats = check(
            "
            function scan(a) {
                let s = 0, neg = 0, bits = '';
                for (let i = 0; i < a.length; i++) {
                    s += a[i];
                    if (1 / a[i] < 0) { neg++; }
                }
                return s + ':' + neg + ':' + (a[3] !== a[3]);
            }
            let mixed = [1.5, -0, 2, NaN, 0.1, 3, -4.25, 1e300, Infinity];
            let out = '';
            for (let k = 0; k < 300; k++) { out = scan(mixed); }
            print(out);
            out.length;
            ",
        );
        assert!(stats.array_native.gets >= 400, "{:?}", stats.array_native);
    }

    /// Every array that is not plain numeric data is refused, counted, and read as before.
    #[test]
    fn arrays_that_are_not_dense_numbers_are_refused_and_read_by_the_interpreter() {
        let stats = check(
            "
            function sum(a, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i % 4] | 0; } return s; }
            let holes = [1, , 3, 4], strings = [1, '2', 3, 4], objects = [1, {}, 3, 4], flags = [1, true, 3, 4];
            let nulls = [1, null, 3, 4], undef = [1, undefined, 3, 4];
            let accessor = [1, 2, 3, 4];
            Object.defineProperty(accessor, 2, { get() { return 30; }, configurable: true });
            let plain = { 0: 1, 1: 2, 2: 3, 3: 4, length: 4 };
            let typed = new Uint8Array([1, 2, 3, 4]);
            let lengthy = []; for (let i = 0; i < 5000; i++) { lengthy[i] = i; }
            let out = '';
            for (let k = 0; k < 4; k++) {
                for (const a of [holes, strings, objects, flags, nulls, undef, accessor, plain, typed, lengthy]) {
                    out += sum(a, 300) + ',';
                }
            }
            print(out);
            out.length;
            ",
        );
        let refusals = stats.array_native.refusals;
        assert!(refusals.hole >= 1, "{refusals:?}");
        assert!(refusals.not_number >= 3, "{refusals:?}");
        assert!(refusals.accessor >= 1, "{refusals:?}");
        assert!(refusals.not_array >= 2, "{refusals:?}");
        assert!(refusals.too_long >= 1, "{refusals:?}");
        assert_eq!(stats.array_native.gets, 0, "{:?}", stats.array_native);
    }

    /// Indexes the copy cannot answer leave before they are read and are answered by the VM.
    #[test]
    fn indexes_past_the_end_take_the_handoff_and_other_keys_leave_the_block_exactly() {
        let stats = check(
            "
            function probe(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    const x = a[i % 7], y = a[9], z = a[1000000], w = a[a.length];
                    s += (x === void 0 ? 1 : x) + (y === void 0 ? 2 : y) + (z === void 0 ? 3 : z) + (w === void 0 ? 4 : w);
                }
                return s;
            }
            let a = [3, 1, 4, 1, 5];
            let t = 0;
            for (let k = 0; k < 4; k++) { t += probe(a, 1500); }
            print(t);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.gets >= 500, "{array:?}");
        assert!(stats.native_property_handoffs >= 500, "{stats:?}");
    }

    /// Negative, fractional, large and string keys are not the native path's: they leave the
    /// block as they always did, and the answers are the interpreter's.
    #[test]
    fn negative_fractional_large_and_string_keys_are_answered_as_before() {
        check(
            "
            function probe(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    s += (a[i & 3] | 0) + (a[-1] | 0) + (a[1.5] | 0) + (a['2'] | 0) + (a[4294967295] | 0) + (a['x'] | 0);
                }
                return s;
            }
            let a = [3, 1, 4, 1, 5];
            a.x = 7; a[-1] = 100;
            let t = 0;
            for (let k = 0; k < 4; k++) { t += probe(a, 700); }
            print(t);
            t;
            ",
        );
    }

    /// A store, a call or any other effect leaves native code, and the next entry copies the
    /// array again, so a read never sees a value from before.
    #[test]
    fn changes_between_entries_are_seen_by_the_next_native_read() {
        let stats = check(
            "
            let log = '';
            function mutate(a, k) {
                if (k % 5 === 0) { a[1] = a[1] + 100; }
                if (k % 7 === 0) { a.push(k); }
                if (k % 11 === 0) { a.pop(); }
                if (k % 13 === 0) { a[0] = 2.5; }
                if (k % 17 === 0) { a.length = a.length - 1; }
            }
            function run(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    s += a[0] + a[1] + a[a.length - 1];
                    mutate(a, i);
                }
                return s;
            }
            let a = [1, 2, 3, 4];
            let t = run(a, 3000);
            print(t, a.join());
            t;
            ",
        );
        assert!(
            stats.array_native.admitted >= 100,
            "{:?}",
            stats.array_native
        );
        assert!(stats.array_native.gets >= 400, "{:?}", stats.array_native);
    }

    #[test]
    fn an_element_that_becomes_an_accessor_hole_or_string_is_not_read_natively() {
        let stats = check(
            "
            function sum(a, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 3] | 0; if (i === 1500) { mutateIt(a, 1); } if (i === 2500) { mutateIt(a, 2); } if (i === 3500) { mutateIt(a, 3); } } return s; }
            let mode = 0;
            function mutateIt(a, which) {
                if (which === 1) { Object.defineProperty(a, 2, { get() { return 1000; }, configurable: true }); }
                if (which === 2) { delete a[1]; Array.prototype[1] = 7; }
                if (which === 3) { a[0] = '12'; }
            }
            let a = [1, 2, 3, 4];
            let t = sum(a, 4000);
            delete Array.prototype[1];
            print(t);
            t;
            ",
        );
        assert!(stats.array_native.gets >= 500, "{:?}", stats.array_native);
        assert!(
            stats.array_native.refusals.total() >= 1,
            "{:?}",
            stats.array_native
        );
    }

    #[test]
    fn more_arrays_than_slots_are_read_natively_where_there_is_a_slot_and_by_handoff_elsewhere() {
        let stats = check(
            "
            function many(a, b, c, d, e, f, g, h, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    s += a[i & 1] + b[i & 1] + c[i & 1] + d[i & 1] + e[i & 1] + f[i & 1] + g[i & 1] + h[i & 1];
                }
                return s;
            }
            let t = 0;
            for (let k = 0; k < 4; k++) { t += many([1, 2], [3, 4], [5, 6], [7, 8], [9, 10], [11, 12], [13, 14], [15, 16], 300); }
            print(t);
            t;
            ",
        );
        assert!(stats.array_native.gets >= 3000, "{:?}", stats.array_native);
        assert!(stats.array_index_hits > 0, "{:?}", stats.array_native);
    }

    /// A long array whose entries each answer one read is not copied each time.
    #[test]
    fn copies_that_do_not_pay_back_off_and_the_answers_stay_exact() {
        let stats = check(
            "
            function walk(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) { s += a[i]; a[i] = s & 255; }
                return s;
            }
            let big = []; for (let i = 0; i < 2000; i++) { big[i] = i; }
            let t = 0;
            for (let k = 0; k < 3; k++) { t += walk(big, 1500); }
            print(t);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.skipped >= 100, "{array:?}");
        assert!(array.admitted < 1000, "{array:?}");
    }

    #[test]
    fn loop_entry_in_the_middle_of_a_run_copies_and_reads_natively() {
        let stats = check(
            "
            function once(a) { let s = 0; for (let i = 0; i < 6000; i++) { s = (s + a[i & 3] * 3) & 1023; } return s; }
            let s = once([2, 4, 6, 8]);
            print(s);
            s;
            ",
        );
        assert!(stats.native_osr_entries >= 1, "{stats:?}");
        assert!(stats.array_native.gets >= 3000, "{:?}", stats.array_native);
    }

    #[test]
    fn frozen_sealed_and_read_only_length_arrays_read_natively_and_still_refuse_stores() {
        let stats = check(
            "
            function sum(a, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 3]; } return s; }
            function poke(a) { a[1] = 99; return a[1]; }
            let frozen = Object.freeze([1, 2, 3, 4]), sealed = Object.seal([5, 6, 7, 8]);
            let fixed = [9, 10, 11, 12]; Object.defineProperty(fixed, 'length', { writable: false });
            let out = '';
            for (let k = 0; k < 3; k++) {
                out += sum(frozen, 300) + ',' + sum(sealed, 300) + ',' + sum(fixed, 300) + ',' + poke(frozen) + ',' + poke(sealed) + ',' + poke(fixed) + ';';
            }
            print(out);
            out.length;
            ",
        );
        assert!(stats.array_native.gets >= 2000, "{:?}", stats.array_native);
    }

    #[test]
    fn arrays_of_another_global_and_pooled_garbage_do_not_confuse_the_copies() {
        let stats = check(
            "
            function sum(a, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 3]; } return s; }
            function churn() { let junk = []; for (let i = 0; i < 40; i++) { junk[i] = [i, i + 1]; } return junk.length; }
            let other = createGlobalObject();
            let foreign = other.Array(10, 20, 30, 40), local = [1, 2, 3, 4];
            let t = 0;
            for (let k = 0; k < 20; k++) { t += sum(foreign, 200) + sum(local, 200) + churn(); }
            print(t);
            t;
            ",
        );
        assert!(stats.array_native.gets >= 5000, "{:?}", stats.array_native);
    }

    #[test]
    fn a_read_that_throws_after_a_native_read_reports_the_same_error_and_frames() {
        let source = warmed(
            "
            function reader(a, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 3]; } return s + a[9].x; }
            function outer(a, n) { return reader(a, n); }
            let a = [1, 2, 3, 4];
            for (let k = 0; k < 3; k++) { tryNote(() => outer(a, 400)); }
            Array.prototype[9] = { x: 5 };
            note(outer(a, 400));
            delete Array.prototype[9];
            ",
        );
        check(&source);
    }

    /// `in` shares the instruction handler of the element read and must never be answered as
    /// one: it returns a Boolean, and a hole or an index past the end is `false`, not a value.
    #[test]
    fn membership_tests_in_hot_loops_stay_booleans_beside_native_reads() {
        let stats = check(
            "
            function both(a, n) {
                let hits = 0, sum = 0;
                for (let i = 0; i < n; i++) {
                    if ((i % 6) in a) { hits++; }
                    sum += a[i % 4];
                }
                return hits * 1000 + sum;
            }
            function only(a, n) { let hits = 0; for (let i = 0; i < n; i++) { if ((i & 7) in a) hits++; } return hits; }
            let dense = [3, 1, 4, 1], holey = [3, , 4, 1];
            let t = 0;
            for (let k = 0; k < 3; k++) { t += both(dense, 600) + both(holey, 600) + only(dense, 600) + only(holey, 600); }
            print(t, (2 in dense), (9 in dense), (1 in holey));
            t;
            ",
        );
        // The element reads of `both` on the dense array are native; no `in` is.
        assert!(stats.array_native.gets >= 100, "{:?}", stats.array_native);
    }

    #[test]
    fn proxies_and_revoked_proxies_of_arrays_are_never_copied() {
        let stats = check(
            "
            function sum(a, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 3] | 0; } return s; }
            let log = 0;
            let p = new Proxy([1, 2, 3, 4], { get(t, k, r) { log++; return Reflect.get(t, k, r); } });
            let r = Proxy.revocable([1, 2, 3, 4], {});
            let t = 0;
            for (let k = 0; k < 3; k++) { t += sum(p, 700); }
            r.revoke();
            let threw = 0;
            try { sum(r.proxy, 10); } catch (e) { threw = e.name === 'TypeError' ? 1 : 2; }
            print(t, log > 0, threw);
            t;
            ",
        );
        assert_eq!(stats.array_native.gets, 0, "{:?}", stats.array_native);
        assert!(
            stats.array_native.refusals.not_array >= 1,
            "{:?}",
            stats.array_native
        );
    }

    /// Collections between entries must not see a copy as a root, and a copy must never keep a
    /// value the collector has moved on from: the copy holds only numbers.
    #[test]
    fn collections_between_entries_do_not_disturb_copies_or_their_arrays() {
        let stats = check(
            "
            function churn(n) { let keep = []; for (let i = 0; i < n; i++) { keep[i & 15] = { v: i, w: [i] }; } return keep.length; }
            function scan(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    s += a[i & 7];
                    if ((i & 255) === 255) { s += churn(60); }
                }
                return s;
            }
            let a = [1, 2, 3, 4, 5, 6, 7, 8];
            let t = 0;
            for (let k = 0; k < 6; k++) { t += scan(a, 700); a[k] = a[k] * 2; }
            print(t, a.join());
            t;
            ",
        );
        assert!(stats.array_native.gets >= 1500, "{:?}", stats.array_native);
    }

    /// A function that was compiled with arrays of numbers meets other kinds later; the
    /// answers stay the interpreter's and nothing stale is read.
    #[test]
    fn a_block_that_meets_other_kinds_after_it_was_hot_reads_each_correctly() {
        let stats = check(
            "
            function sum(a, n) { let s = 0; for (let i = 0; i < n; i++) { const v = a[i & 3]; s += typeof v === 'number' ? v : 100; } return s; }
            let nums = [1, 2, 3, 4], strs = ['a', 'b', 'c', 'd'], mixed = [1, 'x', 3, {}], holes = [1, , 3, 4];
            let t = 0;
            for (let k = 0; k < 5; k++) { t += sum(nums, 700); }
            t += sum(strs, 300) + sum(mixed, 300) + sum(holes, 300) + sum(nums, 700);
            nums[2] = 'z'; t += sum(nums, 300);
            nums[2] = 9.5; t += sum(nums, 700);
            print(t);
            t;
            ",
        );
        assert!(stats.array_native.gets >= 2000, "{:?}", stats.array_native);
        assert!(
            stats.array_native.refusals.total() >= 1,
            "{:?}",
            stats.array_native
        );
    }

    #[test]
    fn a_getter_replacing_itself_changes_only_later_reads() {
        let source = warmed(
            "
            let a = [2, 4, 6];
            let calls = 0;
            function scan(arr, n) {
                let total = 0;
                for (let k = 0; k < n; ++k) total += arr[1];
                return total;
            }
            note(scan(a, 700));
            Object.defineProperty(a, 1, {
                configurable: true,
                get() {
                    ++calls;
                    Object.defineProperty(a, 1, { value: 9, writable: true });
                    return 7;
                }
            });
            note(scan(a, 2));
            note(scan(a, 1));
            note(calls);
            ",
        );
        assert_eq!(says(&source), "2800|16|9|1|");
        let stats = check_result(&source);
        assert!(stats.array_native.gets > 0, "{:?}", stats.array_native);
    }
}
