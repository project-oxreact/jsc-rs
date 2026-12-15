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
        .execute_interpreted_with_output_result(budget, |args| {
            printed.push(args.iter().map(show).collect::<Vec<_>>().join(" "));
            Ok(())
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
            function f(arr) { let x = 0; for (let i = 0; i < 400; i++) { x = (x + arr[i & 3] + i) & 65535; } return x; }
            function g(a) { let s = 0; for (let i = 0; i < a.length; i++) { s += a[i]; } return s; }
            let arr = [7, 9, 11, 13], big = [];
            for (let i = 0; i < 200; i++) { big[i] = i * 3; }
            let t = 0;
            for (let k = 0; k < 3; k++) { t += f(arr) + g(big) + g(arr); }
            print(t);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.gets >= 800, "{array:?}");
        assert!(array.lengths >= 150, "{array:?}");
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
        // Each kind in a program of its own: after a refusal the block stops trying for a while,
        // so a mixed run would count only the first kinds it met.
        let kinds: [(&str, &str); 8] = [
            ("hole", "[1, , 3, 4]"),
            ("not_number", "[1, '2', 3, 4]"),
            ("not_number", "[1, {}, 3, 4]"),
            ("not_number", "[1, null, 3, 4]"),
            (
                "accessor",
                "(() => { let a = [1, 2, 3, 4]; Object.defineProperty(a, 2, { get() { return 30; }, configurable: true }); return a; })()",
            ),
            ("not_array", "{ 0: 1, 1: 2, 2: 3, 3: 4, length: 4 }"),
            ("not_array", "new Uint8Array([1, 2, 3, 4])"),
            ("too_long", "new Array(4200).fill(1)"),
        ];
        for (reason, literal) in kinds {
            let source = format!(
                "function sum(a, n) {{ let s = 0; for (let i = 0; i < n; i++) {{ s += a[i % 4] | 0; }} return s; }}
                 let a = {literal}; let out = ''; for (let k = 0; k < 3; k++) {{ out += sum(a, 300) + ','; }} print(out); out.length;"
            );
            let expected = interpret(&source, BIG);
            let (actual, stats) = baseline(&source, BIG);
            assert_eq!(actual, expected, "{reason}: {literal}");
            let refusals = stats.array_native.refusals;
            let count = match reason {
                "hole" => refusals.hole,
                "not_number" => refusals.not_number,
                "accessor" => refusals.accessor,
                "not_array" => refusals.not_array,
                _ => refusals.too_long,
            };
            assert!(count >= 1, "{reason}: {literal}: {refusals:?}");
            assert_eq!(stats.array_native.gets, 0, "{literal}");
        }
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
            for (let k = 0; k < 4; k++) { t += probe(a, 450); }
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
            for (let k = 0; k < 4; k++) { t += probe(a, 450); }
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
            let t = run(a, 1900);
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
            let t = sum(a, 1900);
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
            function one(a, i) { return a[i & 1023] + a.length; }
            let big = []; for (let i = 0; i < 1500; i++) { big[i] = i; }
            let t = 0;
            for (let k = 0; k < 500; k++) { t += one(big, k); }
            print(t);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.skipped >= 50, "{array:?}");
        assert!(array.admitted < 400, "{array:?}");
    }

    #[test]
    fn loop_entry_in_the_middle_of_a_run_copies_and_reads_natively() {
        let stats = check(
            "
            function once(a) { let s = 0; for (let i = 0; i < 1900; i++) { s = (s + a[i & 3] * 3) & 1023; } return s; }
            let s = once([2, 4, 6, 8]);
            print(s);
            s;
            ",
        );
        assert!(stats.native_osr_entries >= 1, "{stats:?}");
        assert!(stats.array_native.gets >= 1000, "{:?}", stats.array_native);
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
                out += sum(frozen, 200) + ',' + sum(sealed, 200) + ',' + sum(fixed, 200) + ',' + poke(frozen) + ',' + poke(sealed) + ',' + poke(fixed) + ';';
            }
            print(out);
            out.length;
            ",
        );
        assert!(stats.array_native.gets >= 1200, "{:?}", stats.array_native);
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
            for (let k = 0; k < 4; k++) { t += sum(foreign, 200) + sum(local, 200) + churn(); }
            print(t);
            t;
            ",
        );
        assert!(stats.array_native.gets >= 1000, "{:?}", stats.array_native);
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
            for (let k = 0; k < 2; k++) { t += both(dense, 300) + both(dense, 300) + both(holey, 100) + only(dense, 100) + only(holey, 100); }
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
            for (let k = 0; k < 3; k++) { t += sum(p, 600); }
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
            for (let k = 0; k < 3; k++) { t += scan(a, 600); a[k] = a[k] * 2; }
            print(t, a.join());
            t;
            ",
        );
        assert!(stats.array_native.gets >= 1200, "{:?}", stats.array_native);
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
            for (let k = 0; k < 2; k++) { t += sum(nums, 500); }
            t += sum(strs, 100) + sum(mixed, 100) + sum(holes, 100) + sum(nums, 300);
            nums[2] = 'z'; t += sum(nums, 100);
            nums[2] = 9.5; t += sum(nums, 300);
            print(t);
            t;
            ",
        );
        assert!(stats.array_native.gets >= 600, "{:?}", stats.array_native);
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
        assert_eq!(interpret(&source, BIG).printed, ["2800|16|9|1|"]);
        let stats = check(&source);
        assert!(stats.array_native.gets > 0, "{:?}", stats.array_native);
    }
}

/// Native stores into copies of arrays, and what is given back to the arrays.
mod stores {
    use super::*;

    #[test]
    fn hot_in_place_updates_are_done_natively_and_every_element_is_given_back() {
        let stats = check(
            "
            function bump(a, n) { for (let i = 0; i < n; i++) { a[i & 7] = a[i & 7] + i; } return a[3]; }
            function scale(a, k) { for (let i = 0; i < a.length; i++) { a[i] = a[i] * k; } }
            let a = [1, 2, 3, 4, 5, 6, 7, 8], b = [0.5, 1.5, -0, NaN, 2, 3, 4, 5];
            let t = 0;
            for (let r = 0; r < 4; r++) { t += bump(a, 400); scale(b, 2); scale(a, 1); }
            print(t, a.join(), b.join(), 1 / b[2]);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.stores >= 1000, "{array:?}");
        assert!(array.write_backs >= 3, "{array:?}");
        assert_eq!(array.write_failures, 0, "{array:?}");
    }

    /// Two registers that hold one array share one copy: a store through either is read
    /// through both, before and after the entry ends.
    #[test]
    fn two_registers_holding_one_array_see_each_others_stores() {
        let stats = check(
            "
            function alias(a, b, n) {
                let s = 0;
                for (let i = 0; i < n; i++) { a[i & 3] = i; s += b[i & 3] + b.length; b[(i + 1) & 3] = s & 255; s += a[(i + 1) & 3]; }
                return s;
            }
            let x = [1, 2, 3, 4], y = [9, 9, 9, 9];
            let t = 0;
            for (let r = 0; r < 3; r++) { t += alias(x, x, 250) + alias(x, y, 150) + alias(y, x, 150); }
            print(t, x.join(), y.join());
            t;
            ",
        );
        assert!(
            stats.array_native.stores >= 1000,
            "{:?}",
            stats.array_native
        );
    }

    #[test]
    fn a_call_after_native_stores_sees_them_and_a_throw_keeps_them() {
        let stats = check(
            "
            let seen = '';
            function peek(a) { seen += a.join('') + ';'; return a.length; }
            function work(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    a[i & 3] = a[i & 3] + 1;
                    if ((i & 127) === 127) { s += peek(a); }
                    if (i === n - 5) { throw new Error('stop ' + a.join()); }
                }
                return s;
            }
            let a = [0, 0, 0, 0], msg = '';
            try { work(a, 600); } catch (e) { msg = e.message; }
            print(msg, a.join(), seen);
            a.length;
            ",
        );
        assert!(stats.array_native.stores >= 100, "{:?}", stats.array_native);
    }

    #[test]
    fn values_that_are_not_numbers_and_arrays_that_do_not_take_stores_leave_exactly() {
        let stats = check(
            "
            function put(a, v, n) { 'use strict'; let ok = 0; for (let i = 0; i < n; i++) { try { a[i & 3] = v; ok++; } catch (e) { ok -= 100; } } return ok; }
            function putSloppy(a, v, n) { let ok = 0; for (let i = 0; i < n; i++) { a[i & 3] = v; ok++; } return ok; }
            let plain = [1, 2, 3, 4], frozen = Object.freeze([1, 2, 3, 4]), sealed = Object.seal([1, 2, 3, 4]);
            let fixedElement = [1, 2, 3, 4]; Object.defineProperty(fixedElement, 2, { writable: false });
            let accessor = [1, 2, 3, 4]; Object.defineProperty(accessor, 1, { set(v) { this.log = (this.log || 0) + 1; }, get() { return 7; }, configurable: true });
            let out = [];
            for (const v of [5, 2.5, -0, 'str', undefined, null, true, {}, 12345678901]) {
                for (const a of [plain, frozen, sealed, fixedElement, accessor]) { out.push(put(a, v, 60) + ':' + a.join()); }
            }
            out.push(putSloppy(frozen, 9, 50), putSloppy(plain, 8, 50), accessor.log);
            print(out.join('|'));
            out.length;
            ",
        );
        assert!(stats.array_native.stores >= 50, "{:?}", stats.array_native);
    }

    #[test]
    fn appending_at_the_end_grows_the_array_within_the_room_and_beyond_it() {
        let stats = check(
            "
            function grow(a, n) { for (let i = 0; i < n; i++) { a[a.length] = i * 2; } return a.length; }
            function fill(a, n) { for (let i = 0; i < n; i++) { a[i] = i; } return a.length; }
            let a = [1, 2, 3], b = [], c = [], t = 0;
            for (let r = 0; r < 3; r++) { t += grow(a, 150) + grow(b, 5) + fill(c, 120) + grow(b, 70); }
            print(t, a.length, a[299], b.length, b[74], c.length, c[199]);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.appends >= 100, "{array:?}");
        assert_eq!(array.write_failures, 0, "{array:?}");
    }

    #[test]
    fn appends_that_a_prototype_extensibility_or_length_would_change_are_the_hosts() {
        let stats = check(
            "
            function grow(a, n) { for (let i = 0; i < n; i++) { a[a.length] = i; } return a.length; }
            function growStrict(a, n) { 'use strict'; let c = 0; for (let i = 0; i < n; i++) { try { a[a.length] = i; c++; } catch (e) { c += 1000; } } return c; }
            let log = 0;
            let plain = [1, 2], fixed = Object.preventExtensions([1, 2]), frozen = Object.freeze([1, 2]);
            let ro = [1, 2]; Object.defineProperty(ro, 'length', { writable: false });
            let t = [];
            for (let r = 0; r < 4; r++) { plain.length = 2; t.push(grow(plain, 120)); }
            t.push(grow(fixed, 40), growStrict(fixed, 20), growStrict(frozen, 20), growStrict(ro, 20));
            let proto = [1, 2];
            Object.defineProperty(Array.prototype, 2, { set(v) { log++; }, get() { return 'p'; }, configurable: true });
            t.push(grow(proto, 30), proto.length, log);
            delete Array.prototype[2];
            let more = [1, 2];
            for (let r = 0; r < 4; r++) { more.length = 2; t.push(grow(more, 100)); }
            t.push(more.length, log, more[2]);
            print(t.join(), plain.length, fixed.length);
            t.length;
            ",
        );
        assert!(
            stats.array_native.appends >= 100,
            "{:?}",
            stats.array_native
        );
    }

    #[test]
    fn shortening_the_length_pops_natively_and_never_what_cannot_be_deleted() {
        let stats = check(
            "
            function popAll(a) { let s = 0; while (a.length > 0) { let n = a.length - 1; s += a[n]; a.length = n; } return s; }
            function churn(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[a.length] = i; if ((i & 3) === 3) { s += a[a.length - 1]; a.length = a.length - 2; } } return s + a.length; }
            let big = []; for (let i = 0; i < 150; i++) { big[i] = i; }
            function trim(a, n) { for (let i = 0; i < n; i++) { a.length = a.length - 1; } return a.length; }
            let sealed = Object.seal([1, 2, 3, 4]), plain = [1, 2, 3, 4];
            let r = [];
            for (let k = 0; k < 4; k++) { r.push(popAll(big.slice())); }
            r.push(popAll(big), popAll(plain), big.length, plain.length, churn([1, 2, 3], 200));
            r.push(trim(sealed, 40), sealed.join());
            let again = []; for (let i = 0; i < 100; i++) { again[i] = i; }
            r.push(trim(again, 60), again.join().length);
            print(r.join());
            r.length;
            ",
        );
        let array = stats.array_native;
        assert!(array.shrinks >= 100, "{array:?}");
        assert_eq!(array.write_failures, 0, "{array:?}");
    }

    /// Shrinking and then appending in one entry rewrites elements the array already had and
    /// others it had dropped, in order.
    #[test]
    fn shrink_then_append_in_one_entry_gives_back_the_right_array() {
        let stats = check(
            "
            function mix(a, n) {
                for (let i = 0; i < n; i++) {
                    if ((i % 5) === 4) { a.length = a.length - 3; }
                    a[a.length] = i;
                    a[a.length] = i + 0.5;
                }
                return a.length;
            }
            let a = [10, 20, 30, 40, 50, 60], t = 0;
            for (let r = 0; r < 3; r++) { t += mix(a, 200); }
            print(t, a.join());
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.appends >= 200 && array.shrinks >= 10, "{array:?}");
    }

    #[test]
    fn stores_under_collection_pressure_and_in_functions_called_from_native_loops() {
        let stats = check(
            "
            function churn(n) { let keep = []; for (let i = 0; i < n; i++) { keep[i & 15] = { v: i, w: [i, i] }; } return keep.length; }
            function inc(a, k) { a[k] = a[k] + 1; return a[k]; }
            function run(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    a[i & 7] = a[i & 7] + 3;
                    if ((i & 127) === 127) { s += churn(40) + inc(a, 2); }
                }
                return s;
            }
            let a = [1, 2, 3, 4, 5, 6, 7, 8], t = 0;
            for (let k = 0; k < 3; k++) { t += run(a, 400); }
            print(t, a.join());
            t;
            ",
        );
        assert!(stats.array_native.stores >= 250, "{:?}", stats.array_native);
    }

    #[test]
    fn proxies_typed_arrays_and_arguments_objects_never_take_native_stores() {
        let stats = check(
            "
            function put(a, n) { let c = 0; for (let i = 0; i < n; i++) { a[i & 3] = i; c += a[i & 3]; } return c; }
            function viaArguments() { return put(arguments, 300); }
            let log = 0;
            let p = new Proxy([0, 0, 0, 0], { set(t, k, v, r) { log++; return Reflect.set(t, k, v, r); } });
            let ta = new Float64Array(4);
            print(put(p, 300), log, put(ta, 300), ta.join(), viaArguments(1, 2, 3, 4), put([0, 0, 0, 0], 300));
            log;
            ",
        );
        assert!(
            stats.array_native.refusals.not_array >= 1,
            "{:?}",
            stats.array_native
        );
    }
}

/// Cost of an access to an array copied into the frame against the same access through the
/// property handoff, taken as the slope between two loop sizes of one program so that start-up,
/// compilation and entry cost cancel. Run with `--ignored --nocapture`; it measures, it does not
/// assert a speed.
#[test]
#[ignore = "timing report"]
fn native_array_cost_report() {
    use std::time::Instant;

    // One element is a string, so the array is refused and each access takes the handoff.
    let programs = [
        (
            "read a[i & 31]",
            "function run(a, n) { let s = 0; for (let i = 0; i < n; i++) { s += a[i & 31]; } return s; }",
        ),
        (
            "update a[i & 31] = a[i & 31] + 1",
            "function run(a, n) { for (let i = 0; i < n; i++) { a[i & 31] = a[i & 31] + 1; } return a[1]; }",
        ),
        (
            "append then shorten",
            "function run(a, n) { for (let i = 0; i < n; i++) { a[a.length] = i; a.length = a.length - 1; } return a.length; }",
        ),
    ];
    let time = |source: &str| -> f64 {
        let mut samples = Vec::new();
        for _ in 0..21 {
            let script = compile_js(source);
            let mut tier = BaselineTier::new(&script);
            let begin = Instant::now();
            tier.execute_value_with_output(BIG, |_| {}).unwrap();
            samples.push(begin.elapsed().as_secs_f64());
        }
        samples.sort_by(f64::total_cmp);
        samples[10]
    };
    for (name, function) in programs {
        let mut per_iteration = [0.0f64; 2];
        let mut totals = [(0.0f64, 0.0f64); 2];
        for (slot, array) in ["[...Array(32).fill(1.5)]", "[...Array(32).fill(1.5), 'x']"]
            .into_iter()
            .enumerate()
        {
            let source =
                |n: usize| format!("{function} let a = {array}; let t = 0; t += run(a, {n}); t;");
            let (small, large) = (time(&source(500)), time(&source(2000)));
            totals[slot] = (small * 1e6, large * 1e6);
            per_iteration[slot] = (large - small) / 1500.0 * 1e9;
        }
        eprintln!(
            "{name}: copy {:.1}us/{:.1}us ({:.1} ns/iter), handoff {:.1}us/{:.1}us ({:.1} ns/iter) for 500/2000 iterations",
            totals[0].0, totals[0].1, per_iteration[0], totals[1].0, totals[1].1, per_iteration[1]
        );
    }
}

/// `push` and `pop` calls done in the copy of an array.
mod calls {
    use super::*;

    #[test]
    fn hot_push_and_pop_loops_are_native_from_the_method_check_to_the_result() {
        let stats = check(
            "
            function run(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) { a.push(i); a.push(i + 0.5); s += a.pop(); if (a.length > 40) { a.length = 3; } }
                return s + a.length;
            }
            let a = [1, 2, 3];
            print(run(a, 700), a.length, a.join().length);
            a.length;
            ",
        );
        let array = stats.array_native;
        assert!(array.pushes >= 350, "{array:?}");
        assert!(array.pops >= 150, "{array:?}");
        assert!(array.method_checks >= 500, "{array:?}");
        assert_eq!(array.write_failures, 0, "{array:?}");
        assert!(stats.native_call_handoffs <= 5, "{stats:?}");
    }

    #[test]
    fn results_are_the_new_length_the_popped_number_and_undefined_for_an_empty_array() {
        let stats = check(
            "
            function run(a, n) {
                let t = 0, u = 0;
                for (let i = 0; i < n; i++) {
                    t += a.push(i * 0.25 - 3);
                    const v = a.pop();
                    u += v;
                    if (a.pop() === undefined) { u += 1000; }
                    a.push(-0); a.push(NaN);
                    a.pop(); a.pop();
                }
                return t + u + a.length;
            }
            let a = [], b = [7];
            print(run(a, 300), run(b, 300), a.length, b.length, Object.is(b.pop(), 7), 1 / [-0].pop());
            a.length;
            ",
        );
        assert!(stats.array_native.pops >= 400, "{:?}", stats.array_native);
    }

    #[test]
    fn two_registers_holding_one_array_push_and_pop_through_each_other() {
        let stats = check(
            "
            function run(a, b, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    a.push(i);
                    s += b.length;
                    b.push(i + 1);
                    s += a.pop() + b.pop();
                    a[a.length] = 5; s += b[b.length - 1]; b.pop();
                }
                return s;
            }
            let x = [1, 2], y = [3];
            // Reach the loop OSR threshold with the aliased pair still live.
            run(x, x, 500);
            print(run(x, x, 200), run(x, y, 200), run(y, x, 200), x.join(), y.join());
            x.length;
            ",
        );
        assert!(stats.array_native.pushes >= 200, "{:?}", stats.array_native);
    }

    #[test]
    fn growth_past_the_room_and_shrinking_to_nothing_fall_back_and_come_back() {
        let stats = check(
            "
            function grow(a, n) { for (let i = 0; i < n; i++) { a.push(i); } return a.length; }
            function drain(a) { let s = 0; while (a.length > 0) { s += a.pop(); } return s + (a.pop() === undefined ? 1 : 0); }
            let a = [], t = 0;
            for (let r = 0; r < 3; r++) { t += grow(a, 250) + drain(a); }
            t += grow(a, 100);
            print(t, a.length, a[99]);
            t;
            ",
        );
        let array = stats.array_native;
        assert!(array.pushes >= 300 && array.pops >= 200, "{array:?}");
    }

    /// An override, a deletion or a getter of the method is seen by the call that follows it,
    /// whether it was made before the loop, in the middle or by another array.
    #[test]
    fn replacing_the_method_statically_or_per_array_is_seen_by_the_next_call() {
        let stats = check(
            "
            let log = 0;
            const push = Array.prototype.push, pop = Array.prototype.pop;
            const doublePush = function (v) { log++; return push.call(this, v * 2); };
            const loudPop = function () { log += 100; return pop.call(this); };
            const ownPush = function (v) { log += 10000; return 0; };
            function restorePop() { delete Array.prototype.pop; Array.prototype.pop = pop; }
            function dropOwn(a) { delete a.push; }
            function run(a, n, swap) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    if (i === swap) { Array.prototype.push = doublePush; }
                    if (i === swap + 40) { Array.prototype.push = push; }
                    if (i === swap + 60) { Array.prototype.pop = loudPop; }
                    if (i === swap + 90) { restorePop(); }
                    if (i === swap + 110) { a.push = ownPush; }
                    if (i === swap + 120) { dropOwn(a); }
                    a.push(i); s += a.pop(); a.push(i);
                    if (a.length > 30) { a.length = 5; }
                }
                return s;
            }
            let a = [1, 2, 3];
            for (let warm = 0; warm < 24; warm++) run([1, 2, 3], 12, 100);
            print(run(a, 300, 100), run(a, 300, 150), a.length, log, a.join());
            log;
            ",
        );
        let array = stats.array_native;
        assert!(array.method_checks + array.pops >= 3, "{array:?}");
    }

    #[test]
    fn a_getter_or_an_indexed_setter_on_a_prototype_is_called_as_the_script_it_is() {
        let stats = check(
            "
            let log = 0;
            const push = Array.prototype.push;
            function run(a, n) { let s = 0; for (let i = 0; i < n; i++) { a.push(i); s += a.length; if (a.length > 20) { a.length = 4; } } return s; }
            let a = [1, 2, 3, 4], out = [run(a, 200)];
            Object.defineProperty(Array.prototype, 'push', { get() { log++; return push; }, configurable: true });
            out.push(run(a, 100), log);
            Object.defineProperty(Array.prototype, 'push', { value: push, writable: true, configurable: true });
            Object.defineProperty(Array.prototype, 4, { set(v) { log += 1000; }, configurable: true });
            out.push(run(a, 100), log, a.length);
            delete Array.prototype[4];
            out.push(run(a, 200), a.join());
            print(out.join());
            out.length;
            ",
        );
        assert!(stats.array_native.pushes >= 150, "{:?}", stats.array_native);
    }

    /// Arrays push and pop cannot treat as plain take the host step with its errors, in strict
    /// and sloppy code alike.
    /// An indexed property on Object.prototype or on the prototype of a subclass is found by the
    /// store at the end like one on Array.prototype is.
    #[test]
    fn an_indexed_setter_or_read_only_property_beyond_array_prototype_stops_native_appends() {
        let stats = check(
            "
            let log = 0;
            function grow(a, n) { for (let i = 0; i < n; i++) { a[a.length] = i; a.push(i); if (a.length > 12) { a.length = 2; } } return a.length; }
            let a = [1, 2], out = [grow(a, 150)];
            Object.defineProperty(Object.prototype, 2, { set(v) { log += 1; }, get() { return 'g'; }, configurable: true });
            a.length = 2; out.push(grow(a, 150), log, a.join());
            delete Object.prototype[2];
            Object.defineProperty(Object.prototype, 3, { value: 'ro', writable: false, configurable: true });
            a.length = 2; try { out.push(grow(a, 150), log, a.join()); } catch (e) { out.push(e.message, a.join()); }
            delete Object.prototype[3];
            class Sub extends Array {}
            Sub.prototype[2] = 'sub';
            const s = new Sub(); s.push(1, 2); out.push(grow(s, 150), s.join());
            a.length = 2; out.push(grow(a, 150), a.join());
            print(out.join('|'));
            out.length;
            ",
        );
        assert!(
            stats.array_native.pushes + stats.array_native.appends >= 100,
            "{:?}",
            stats.array_native
        );
    }

    #[test]
    fn frozen_sealed_non_extensible_and_read_only_length_arrays_keep_their_errors() {
        let stats = check(
            "
            function pushes(a, n) { let c = 0; for (let i = 0; i < n; i++) { try { a.push(i); c++; a.pop(); } catch (e) { c += 1000; } } return c; }
            function pops(a, n) { let c = 0; for (let i = 0; i < n; i++) { try { c += a.pop() | 0; c++; } catch (e) { c += 1000; } } return c; }
            function sloppy(a, n) { let c = 0; for (let i = 0; i < n; i++) { try { c += a.push(i); } catch (e) { c += 7; } } return c; }
            function strict(a, n) { 'use strict'; let c = 0; for (let i = 0; i < n; i++) { try { c += a.push(i); } catch (e) { c += 7; } } return c; }
            let plain = [1, 2, 3, 4], frozen = Object.freeze([1, 2, 3, 4]), sealed = Object.seal([1, 2, 3, 4]);
            let fixed = Object.preventExtensions([1, 2, 3, 4]), ro = [1, 2, 3, 4]; Object.defineProperty(ro, 'length', { writable: false });
            let r = [];
            r.push(pushes(plain, 500) + ':' + plain.length, pops(plain, 50) + ':' + plain.length);
            for (const a of [plain, frozen, sealed, fixed, ro]) { r.push(pushes(a, 60) + ':' + a.join()); r.push(pops(a, 50) + ':' + a.join()); r.push(sloppy(a, 40), strict(a, 40)); }
            print(r.join('|'));
            r.length;
            ",
        );
        assert!(
            stats.array_native.pushes + stats.array_native.pops >= 100,
            "{:?}",
            stats.array_native
        );
    }

    /// An array that was sparse, or held other values, and then becomes dense numbers is
    /// copied from then on and left alone before.
    #[test]
    fn arrays_that_turn_from_sparse_or_mixed_to_dense_numbers_start_to_take_native_calls() {
        let stats = check(
            "
            function work(a, n) { let s = 0; for (let i = 0; i < n; i++) { a.push(i); s += a.pop(); a.push(s & 7); } return s + a.length; }
            let a = []; a[40] = 1.5;
            let out = [work(a, 120)];
            for (let i = 0; i < 41; i++) { a[i] = i; }
            out.push(work(a, 200), a.length);
            let m = [1, 'x', 3]; out.push(work(m, 100));
            m[1] = 2; out.push(work(m, 200), m.length);
            let h = [1, , 3]; out.push(work(h, 60)); h[1] = 9; out.push(work(h, 150), h.length);
            print(out.join());
            out.length;
            ",
        );
        assert!(stats.array_native.pushes >= 300, "{:?}", stats.array_native);
    }

    /// Native calls and the calls and handoffs between them leave the array as the interpreter
    /// would at every point where something else looks at it.
    #[test]
    fn writes_are_staged_for_every_exit_a_call_a_throw_and_a_budget_end() {
        let stats = check(
            "
            let seen = '';
            function peek(a) { seen += a.length + ',' + a[a.length - 1] + ';'; return a.length; }
            function run(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    a.push(i); a.push(i * 2); s += a.pop() + a.pop();
                    if ((i & 63) === 63) { s += peek(a); }
                    if (i === n - 4) { throw new Error('stop ' + a.join()); }
                }
                return s;
            }
            let a = [0, 0], msg = '';
            try { run(a, 1500); } catch (e) { msg = e.message; }
            print(msg.length, a.length, seen);
            a.length;
            ",
        );
        assert!(stats.array_native.pushes >= 200, "{:?}", stats.array_native);
        assert!(
            stats.array_native.write_backs >= 2,
            "{:?}",
            stats.array_native
        );
    }

    #[test]
    fn collections_between_native_calls_do_not_disturb_the_copies() {
        let stats = check(
            "
            function churn(n) { let keep = []; for (let i = 0; i < n; i++) { keep[i & 15] = { v: i, w: [i, i] }; } return keep.length; }
            function run(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    a.push(i); s += a.pop() + a.length;
                    if ((i & 127) === 127) { s += churn(40); }
                }
                return s;
            }
            let a = [1, 2, 3], t = 0;
            for (let k = 0; k < 3; k++) { t += run(a, 400); a.push(k); }
            print(t, a.join());
            t;
            ",
        );
        assert!(stats.array_native.pushes >= 600, "{:?}", stats.array_native);
    }

    #[test]
    fn proxies_typed_arrays_subclasses_and_other_realms_are_called_as_before() {
        let stats = check(
            "
            function run(a, n) { let s = 0; for (let i = 0; i < n; i++) { try { a.push(i); s += a.pop(); } catch (e) { s += 1000; } } return s; }
            class Sub extends Array {}
            let log = 0;
            let p = new Proxy([1, 2], { set(t, k, v, r) { log++; return Reflect.set(t, k, v, r); } });
            let other = createGlobalObject();
            let foreign = other.Array(1, 2, 3), sub = Sub.from([1, 2, 3]), ta = new Float64Array(4);
            print(run(p, 100), log, run(ta, 100), run(foreign, 200), foreign.length, run(sub, 200), sub.length, run([1, 2], 200));
            log;
            ",
        );
        assert!(stats.array_native.pushes >= 100, "{:?}", stats.array_native);
    }

    /// Calls that are not exactly `push(x)` and `pop()` on an array are the host's.
    #[test]
    fn other_argument_counts_methods_and_receivers_are_the_hosts() {
        let stats = check(
            "
            function spread(a) { return a.push(...[1, 2]); }
            function run(a, n) {
                let s = 0;
                for (let i = 0; i < n; i++) {
                    s += a.push(); s += a.push(i, i); s += a.pop(1); a.shift(); a.unshift(i);
                    s += spread(a); a.pop(); a.pop(); a.pop();
                    a.push('s'); a.pop(); a.push(undefined); a.pop(); a.push(i); s += a.pop();
                }
                return s + a.length;
            }
            let a = [1, 2, 3];
            print(run(a, 150), a.length);
            a.length;
            ",
        );
        assert!(
            stats.array_native.method_checks >= 50,
            "{:?}",
            stats.array_native
        );
    }
}

/// Cost of `push` and `pop` calls done in the copy of an array against the same calls through
/// the call handoff, as the slope between two loop sizes of one program so that start-up,
/// compilation and entry cost cancel; and the cost of an entry that does few calls. Run with
/// `--ignored --nocapture`; it measures, it does not assert a speed.
#[test]
#[ignore = "timing report"]
fn native_push_pop_cost_report() {
    use std::time::Instant;

    let time = |source: &str| -> f64 {
        let mut samples = Vec::new();
        for _ in 0..21 {
            let script = compile_js(source);
            let mut tier = BaselineTier::new(&script);
            let begin = Instant::now();
            tier.execute_value_with_output(BIG, |_| {}).unwrap();
            samples.push(begin.elapsed().as_secs_f64());
        }
        samples.sort_by(f64::total_cmp);
        samples[10]
    };
    // One element is a string, so the array is refused and each call takes the handoff.
    let arrays = ["[1.5, 2.5, 3.5]", "[1.5, 2.5, 'x']"];
    let programs = [
        (
            "one loop: push + pop",
            "function run(a, n) { for (let i = 0; i < n; i++) { a.push(i); a.pop(); } return a.length; } let a = ARRAY; run(a, N);",
            (500, 2000),
        ),
        (
            "one loop: push, push, pop, pop, length",
            "function run(a, n) { let s = 0; for (let i = 0; i < n; i++) { a.push(i); a.push(1.5); s += a.pop() + a.pop() + a.length; } return s; } let a = ARRAY; run(a, N);",
            (500, 2000),
        ),
        (
            "many entries: call with push + pop",
            "function one(a, i) { a.push(i); return a.pop(); } let a = ARRAY, t = 0; for (let i = 0; i < N; i++) { t += one(a, i); } t;",
            (500, 2000),
        ),
        (
            "many entries: call that reads the length only",
            "function one(a, i) { return a.length + i; } let a = ARRAY, t = 0; for (let i = 0; i < N; i++) { t += one(a, i); } t;",
            (500, 2000),
        ),
        (
            "many entries: call that touches no array",
            "function one(a, i) { return i + 1; } let a = ARRAY, t = 0; for (let i = 0; i < N; i++) { t += one(a, i); } t;",
            (500, 2000),
        ),
        (
            "many entries: call with one push",
            "function one(a, i) { return a.push(i); } let a = ARRAY, t = 0; for (let i = 0; i < N; i++) { t += one(a, i & 3); a.length = 3; } t;",
            (500, 2000),
        ),
    ];
    for (name, template, (small, large)) in programs {
        let mut per_iteration = [0.0f64; 2];
        for (slot, array) in arrays.into_iter().enumerate() {
            let source = |n: usize| {
                template
                    .replace("ARRAY", array)
                    .replace("N", &n.to_string())
            };
            let (low, high) = (time(&source(small)), time(&source(large)));
            per_iteration[slot] = (high - low) / (large - small) as f64 * 1e9;
        }
        eprintln!(
            "{name}: copy {:.1} ns/iter, handoff {:.1} ns/iter",
            per_iteration[0], per_iteration[1]
        );
    }
}
