// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).

//! Baseline execution of computed member accesses and typed array memory sites: that the real
//! bytecode of `a[i]` compiles, which sites the host answers, and that every answer, exception
//! and instruction count matches the interpreter.

#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::baseline::{BaselineStats, BaselineTier, SlowExitReason};
use jsc_rs::compiler::{Script, compile};
use jsc_rs::interpreter::{Error, RuntimeValue};

fn script(source: &str) -> Script {
    let utf16: Vec<u16> = source.encode_utf16().collect();
    compile(&utf16).expect("compile js")
}

/// What the interpreter and the Baseline tier each print and return for `source`.
struct Run {
    value: RuntimeValue,
    printed: Vec<String>,
    stats: BaselineStats,
}

fn interpreted(source: &str, budget: usize) -> Result<(RuntimeValue, Vec<String>), Error> {
    let mut printed = Vec::new();
    let value = script(source).execute_value_with_output(budget, |args| {
        printed.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    })?;
    Ok((value, printed))
}

fn baseline(source: &str, budget: usize) -> Result<Run, Error> {
    let script = script(source);
    let mut tier = BaselineTier::new(&script);
    let mut printed = Vec::new();
    let value = tier.execute_value_with_output(budget, |args| {
        printed.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
    })?;
    Ok(Run {
        value,
        printed,
        stats: tier.stats().clone(),
    })
}

/// The same program through both tiers, which must agree on everything they show.
fn both(source: &str) -> Run {
    let (value, printed) = interpreted(source, 50_000_000).expect("interpreter runs");
    let run = baseline(source, 50_000_000).expect("baseline runs");
    assert_eq!(run.value, value, "{source}");
    assert_eq!(run.printed, printed, "{source}");
    run
}

/// The least budget a program completes with, which both tiers must agree on exactly.
fn least_budget(source: &str, run: impl Fn(&str, usize) -> bool) -> usize {
    let (mut low, mut high) = (0usize, 5_000_000usize);
    assert!(run(source, high));
    while low + 1 < high {
        let middle = (low + high) / 2;
        if run(source, middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

const MEMBERS: &str = "
    function ld(a, i) { return a[i]; }
    function st(a, i, v) { a[i] = v; }
    function len(a) { return a.length; }
    let a = new Uint8Array(32);
    let t = 0;
    for (let r = 0; r < 100; r++) { st(a, r & 31, r * 3); t = t + ld(a, r & 31) + len(a); }
    t;
";

#[test]
fn computed_member_sites_compile_and_the_host_converts_their_keys() {
    let run = both(MEMBERS);
    assert_eq!(run.stats.compiled_blocks, 3, "{:?}", run.stats);
    assert_eq!(run.stats.refused_blocks, 0);
    // One conversion per compiled load; the store and the named access need none.
    assert!(run.stats.property_key_conversions >= 50, "{:?}", run.stats);
}

#[test]
fn keys_that_are_cells_leave_the_block_at_the_type_test() {
    let source = "
        function ld(o, k) { return o[k]; }
        let o = { x: 7, 3: 9 };
        let t = 0;
        for (let i = 0; i < 60; i++) { t += ld(o, 'x') + ld(o, 3) + (ld(o, 'missing') === undefined ? 1 : 0); }
        t;
    ";
    let run = both(source);
    let (_, _, reason) = run
        .stats
        .last_slow_exit
        .expect("a string key leaves the block");
    assert_eq!(reason, SlowExitReason::NonScalarPredicate);
}

#[test]
fn object_keys_convert_in_script_as_they_do_in_the_interpreter() {
    let source = "
        function ld(o, k) { return o[k]; }
        let o = { x: 1, y: 2 };
        let log = [];
        let key = { toString() { log.push('s'); return 'y'; } };
        let t = 0;
        for (let i = 0; i < 40; i++) t += ld(o, i % 2 ? 'x' : key);
        print(t, log.length);
        try { ld(null, 1); } catch (e) { print(e.name); }
        try { ld(undefined, { toString() { print('no'); return 'x'; } }); } catch (e) { print(e.name); }
    ";
    let run = both(source);
    assert!(run.stats.compiled_blocks >= 1);
}

#[test]
fn budgets_and_exhaustion_match_the_interpreter_exactly() {
    let interpreter = least_budget(MEMBERS, |s, b| interpreted(s, b).is_ok());
    let tier = least_budget(MEMBERS, |s, b| baseline(s, b).is_ok());
    assert_eq!(tier, interpreter);
    assert!(matches!(
        baseline(MEMBERS, interpreter - 1),
        Err(Error::BudgetExceeded(_))
    ));
}

const HELPERS: &str = "
    function ld(a, i) { return a[i]; }
    function st(a, i, v) { a[i] = v; }
";

/// `HELPERS`, a warm-up that compiles both, and then `body`.
fn program(body: &str) -> String {
    format!(
        "{HELPERS}
        let warm = new Uint8Array(4);
        for (let w = 0; w < 30; w++) {{ st(warm, w & 3, w); ld(warm, w & 3); }}
        {body}"
    )
}

#[test]
fn numeric_elements_of_every_view_type_are_loaded_and_stored_by_the_host() {
    let source = program(
        "
        const types = [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array,
                       Uint32Array, Float32Array, Float64Array];
        const values = [0, 1, -1, 127, 128, 255, 256, 300, -129, 65535, 65536, 2 ** 31, 2 ** 32 + 5,
                        -(2 ** 31) - 1, 1.5, 2.5, -0.5, 0.1, NaN, Infinity, -Infinity, 2 ** 53, 1e300];
        let out = [];
        for (const T of types) {
            const a = new T(values.length);
            for (let i = 0; i < values.length; i++) st(a, i, values[i]);
            let row = [];
            for (let i = 0; i < values.length; i++) row.push(Object.is(ld(a, i), -0) ? '-0' : String(ld(a, i)));
            out.push(row.join());
        }
        print(out.join('|'));
        ",
    );
    let run = both(&source);
    // The sites meet nine view kinds, so they answer four of them and then stop specializing.
    assert!(run.stats.typed_store_hits >= 40, "{:?}", run.stats);
    assert!(run.stats.typed_load_hits >= 100, "{:?}", run.stats);
    assert!(run.stats.typed_megamorphic_sites >= 1, "{:?}", run.stats);
}

#[test]
fn values_that_convert_in_script_and_odd_keys_are_left_to_the_interpreter() {
    let source = program(
        "
        const a = new Int16Array(8);
        let log = [];
        st(a, 0, { valueOf() { log.push('v'); return 5; } });
        st(a, 1, '7'); st(a, 2, true); st(a, 3, undefined); st(a, 4, null); st(a, 5, 2n === 2n);
        try { st(a, 6, 1n); } catch (e) { log.push(e.name); }
        try { st(a, 7, Symbol('s')); } catch (e) { log.push(e.name); }
        st(a, '2', 9); st(a, -1, 1); st(a, 1.5, 1); st(a, '01', 1); st(a, 8, 1); st(a, 2 ** 32, 1);
        a.foo = 1; st(a, 'foo', 2);
        print(Array.from(a).join(), log.join(), a.foo, ld(a, '2'), ld(a, -1), ld(a, 1.5), ld(a, 8), ld(a, 'foo'), ld(a, 4294967295));
        const big = new BigInt64Array(2);
        st(big, 0, 3n); print(String(ld(big, 0)), String(ld(big, 1)));
        try { st(big, 1, 3); } catch (e) { print(e.name); }
        ",
    );
    let run = both(&source);
    assert!(run.stats.typed_misses >= 8, "{:?}", run.stats);
}

#[test]
fn detach_shrink_and_grow_are_seen_by_the_next_access() {
    let source = program(
        "
        const buffer = new ArrayBuffer(8, { maxByteLength: 16 });
        const fixed = new Uint8Array(buffer, 2, 4);
        const tracking = new Uint8Array(buffer);
        for (let i = 0; i < 16; i++) { if (i < 8) { st(tracking, i, i + 1); } }
        let log = [];
        for (let round = 0; round < 3; round++) {
            for (let i = 0; i < 6; i++) log.push(ld(fixed, i), ld(tracking, i + 4));
            if (round === 0) buffer.resize(5);
            if (round === 1) buffer.resize(16);
        }
        for (let i = 0; i < 6; i++) st(tracking, i + 8, 42);
        log.push(Array.from(tracking).join());
        const doomed = new Float64Array(4);
        for (let i = 0; i < 4; i++) st(doomed, i, i + 0.5);
        const kept = ld(doomed, 3);
        doomed.buffer.transfer();
        log.push(kept, ld(doomed, 0), ld(doomed, 3));
        st(doomed, 0, 1);
        log.push(doomed.length, doomed.byteLength);
        print(log.join());
        ",
    );
    let run = both(&source);
    assert!(run.stats.typed_invalidations >= 2, "{:?}", run.stats);
    assert!(run.stats.typed_load_hits > 0 && run.stats.typed_store_hits > 0);
}

#[test]
fn shared_buffers_answer_through_their_locked_storage() {
    let source = program(
        "
        const shared = new SharedArrayBuffer(16, { maxByteLength: 32 });
        const view = new Int32Array(shared);
        const other = new Int32Array(shared);
        for (let i = 0; i < view.length; i++) st(view, i, i * 3 - 5);
        let log = [];
        for (let i = 0; i < view.length; i++) log.push(ld(other, i));
        Atomics.add(view, 1, 100);
        log.push(ld(other, 1));
        shared.grow(32);
        log.push(view.length, ld(view, 7), ld(view, 8));
        for (let i = 4; i < 8; i++) st(view, i, -i);
        log.push(Array.from(other).join());
        print(log.join());
        ",
    );
    let run = both(&source);
    assert!(run.stats.typed_load_hits > 0 && run.stats.typed_store_hits > 0);
}

#[test]
fn a_site_that_meets_too_many_view_kinds_stops_specializing() {
    let source = program(
        "
        const kinds = [new Int8Array(4), new Uint16Array(4), new Int32Array(4), new Float32Array(4),
                       new Float64Array(4), new Uint8ClampedArray(4)];
        let t = 0;
        for (let r = 0; r < 12; r++) { const v = kinds[r % kinds.length]; st(v, r & 3, r); t += ld(v, r & 3); }
        print(t);
        ",
    );
    let run = both(&source);
    assert!(run.stats.typed_megamorphic_sites >= 1, "{:?}", run.stats);
    assert!(run.stats.typed_invalidations >= 1);
}

#[test]
fn collections_between_accesses_do_not_disturb_typed_sites() {
    let source = program(
        "
        const a = new Float64Array(64);
        let keep = [];
        for (let round = 0; round < 40; round++) {
            for (let i = 0; i < 64; i++) st(a, i, round + i / 8);
            for (let g = 0; g < 50; g++) keep.push({ n: g, s: 'x' + g });
            if (keep.length > 400) keep = [];
        }
        let t = 0;
        for (let i = 0; i < 64; i++) t += ld(a, i);
        print(t, keep.length);
        ",
    );
    let run = both(&source);
    assert!(run.stats.typed_store_hits >= 1000, "{:?}", run.stats);
}

const TYPED: &str = "
    function ld(a, i) { return a[i]; }
    function st(a, i, v) { a[i] = v; }
    const a = new Uint16Array(16);
    let t = 0;
    for (let r = 0; r < 120; r++) { st(a, r & 15, r * 7); t += ld(a, (r + 3) & 15); }
    t;
";

#[test]
fn typed_sites_charge_the_instructions_the_interpreter_charges() {
    let interpreter = least_budget(TYPED, |s, b| interpreted(s, b).is_ok());
    let tier = least_budget(TYPED, |s, b| baseline(s, b).is_ok());
    assert_eq!(tier, interpreter);
    let run = baseline(TYPED, interpreter).unwrap();
    assert!(run.stats.typed_load_hits > 50 && run.stats.typed_store_hits > 50);
    for short in [interpreter - 1, interpreter - 40, interpreter / 2] {
        assert!(matches!(
            baseline(TYPED, short),
            Err(Error::BudgetExceeded(_))
        ));
        assert!(matches!(
            interpreted(TYPED, short),
            Err(Error::BudgetExceeded(_))
        ));
    }
}
