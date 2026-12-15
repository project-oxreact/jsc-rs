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
    let value = script(source).execute_interpreted_with_output_result(budget, |args| {
        printed.push(
            args.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" "),
        );
        Ok(())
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

/// Typed loads, stores and member reads answered without the interpreter, by the host at a
/// handoff or by generated code.
fn loads(stats: &jsc_rs::baseline::BaselineStats) -> usize {
    stats.typed_load_hits + stats.typed_native.loads
}

fn stores(stats: &jsc_rs::baseline::BaselineStats) -> usize {
    stats.typed_store_hits + stats.typed_native.stores
}

fn members(stats: &jsc_rs::baseline::BaselineStats) -> usize {
    stats.typed_member_hits + stats.typed_native.members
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
fn computed_member_sites_compile_and_integer_keys_are_converted_natively() {
    let run = both(MEMBERS);
    assert_eq!(run.stats.compiled_blocks, 3, "{:?}", run.stats);
    assert_eq!(run.stats.refused_blocks, 0);
    // An Int32 key is its own property key, so no load leaves for the host to convert it.
    assert_eq!(run.stats.property_key_conversions, 0, "{:?}", run.stats);
    assert!(loads(&run.stats) >= 50, "{:?}", run.stats);
}

#[test]
fn keys_that_are_not_int32_are_still_converted_by_the_host() {
    let source = "
        function ld(a, i) { return a[i]; }
        const a = new Float64Array(8);
        for (let i = 0; i < 8; i++) a[i] = i * 1.5;
        let t = 0;
        for (let r = 0; r < 80; r++) t += ld(a, r & 7) + ld(a, (r & 7) + 0.0) + ld(a, String(r & 7)) + ld(a, -1 + (r & 1) * 0.5);
        t;
    ";
    let run = both(source);
    // The fractional keys are not Int32, so they take the host's conversion; the string keys
    // leave at the type test before they reach it.
    assert!(run.stats.property_key_conversions >= 30, "{:?}", run.stats);
    assert!(run.stats.slow_exits >= 30, "{:?}", run.stats);
}

#[test]
fn negative_and_extreme_int32_keys_read_the_way_the_interpreter_reads_them() {
    let source = "
        function ld(a, i) { return a[i]; }
        function st(a, i, v) { a[i] = v; return a[i]; }
        const a = new Int16Array(4);
        const o = { '-1': 'minus one', '2147483647': 'max', '-2147483648': 'min' };
        const keys = [0, 3, 4, -1, 2147483647, -2147483648, 2147483646];
        const out = [];
        for (let r = 0; r < 40; r++) for (const k of keys) { out.push(ld(a, k), st(a, k, r), ld(o, k)); }
        print(out.slice(0, 60).join(), out.length);
    ";
    both(source);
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

fn numeric_elements_of_every_view_type_are_loaded_and_stored_by_the_host_source() -> String {
    program(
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
    )
}

#[test]
fn numeric_elements_of_every_view_type_are_loaded_and_stored_by_the_host() {
    let source = numeric_elements_of_every_view_type_are_loaded_and_stored_by_the_host_source();
    let run = both(&source);
    // The sites meet nine view kinds, so they answer four of them and then stop specializing.
    assert!(stores(&run.stats) >= 40, "{:?}", run.stats);
    assert!(loads(&run.stats) >= 100, "{:?}", run.stats);
    assert!(run.stats.typed_megamorphic_sites >= 1, "{:?}", run.stats);
}

fn values_that_convert_in_script_and_odd_keys_are_left_to_the_interpreter_source() -> String {
    program(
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
    )
}

#[test]
fn values_that_convert_in_script_and_odd_keys_are_left_to_the_interpreter() {
    let source = values_that_convert_in_script_and_odd_keys_are_left_to_the_interpreter_source();
    let run = both(&source);
    assert!(run.stats.typed_misses >= 8, "{:?}", run.stats);
}

fn detach_shrink_and_grow_are_seen_by_the_next_access_source() -> String {
    program(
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
    )
}

#[test]
fn detach_shrink_and_grow_are_seen_by_the_next_access() {
    let source = detach_shrink_and_grow_are_seen_by_the_next_access_source();
    let run = both(&source);
    assert!(run.stats.typed_invalidations >= 2, "{:?}", run.stats);
    assert!(loads(&run.stats) > 0 && stores(&run.stats) > 0);
}

fn shared_buffers_answer_through_their_locked_storage_source() -> String {
    program(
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
    )
}

#[test]
fn shared_buffers_answer_through_their_locked_storage() {
    let source = shared_buffers_answer_through_their_locked_storage_source();
    let run = both(&source);
    assert!(loads(&run.stats) > 0 && stores(&run.stats) > 0);
}

fn a_site_that_meets_too_many_view_kinds_stops_specializing_source() -> String {
    program(
        "
        const kinds = [new Int8Array(4), new Uint16Array(4), new Int32Array(4), new Float32Array(4),
                       new Float64Array(4), new Uint8ClampedArray(4)];
        let t = 0;
        for (let r = 0; r < 12; r++) { const v = kinds[r % kinds.length]; st(v, r & 3, r); t += ld(v, r & 3); }
        print(t);
        ",
    )
}

#[test]
fn a_site_that_meets_too_many_view_kinds_stops_specializing() {
    let source = a_site_that_meets_too_many_view_kinds_stops_specializing_source();
    let run = both(&source);
    // Every kind is a window of its own kind, so generated code answers all of them.
    assert!(
        loads(&run.stats) >= 8 && stores(&run.stats) >= 8,
        "{:?}",
        run.stats
    );
    assert_eq!(run.stats.typed_megamorphic_sites, 0, "{:?}", run.stats);
}

#[test]
fn a_host_site_that_meets_too_many_view_kinds_stops_specializing() {
    // Views of resizable buffers are not windowed, so the host's per-site cache answers them.
    let source = program(
        "
        const make = (T) => new T(new ArrayBuffer(32, { maxByteLength: 64 }), 0, 4);
        const kinds = [make(Int8Array), make(Uint16Array), make(Int32Array), make(Float32Array),
                       make(Float64Array), make(Uint8ClampedArray)];
        let t = 0;
        for (let r = 0; r < 12; r++) { const v = kinds[r % kinds.length]; st(v, r & 3, r); t += ld(v, r & 3); }
        print(t);
        ",
    );
    let run = both(&source);
    assert!(run.stats.typed_megamorphic_sites >= 1, "{:?}", run.stats);
    assert!(run.stats.typed_invalidations >= 1);
}

fn collections_between_accesses_do_not_disturb_typed_sites_source() -> String {
    program(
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
    )
}

#[test]
fn collections_between_accesses_do_not_disturb_typed_sites() {
    let source = collections_between_accesses_do_not_disturb_typed_sites_source();
    let run = both(&source);
    assert!(stores(&run.stats) >= 1000, "{:?}", run.stats);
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
    assert!(loads(&run.stats) > 50 && stores(&run.stats) > 50);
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

const MEMBER_HELPERS: &str = "
    function len(a) { return a.length; }
    function bytes(a) { return a.byteLength; }
    function offset(a) { return a.byteOffset; }
";

fn member_program(body: &str) -> String {
    format!(
        "{MEMBER_HELPERS}
        const warm = new Uint16Array(4);
        for (let w = 0; w < 30; w++) {{ len(warm); bytes(warm); offset(warm); len([1, 2]); len('abc'); }}
        {body}"
    )
}

fn length_byte_length_and_byte_offset_are_read_by_the_host_source() -> String {
    member_program(
        "
        const buffer = new ArrayBuffer(64);
        const views = [new Int8Array(buffer, 3, 10), new Float64Array(buffer, 8, 4), new Uint32Array(5),
                       new Uint8ClampedArray(buffer), new BigInt64Array(2)];
        let out = [];
        for (let r = 0; r < 20; r++) for (const v of views) out.push(len(v), bytes(v), offset(v));
        out.push(len({ length: 7 }), len([1, 2, 3]), len('hello'), len(function (a, b) {}), bytes(buffer));
        print(out.join());
        ",
    )
}

#[test]
fn length_byte_length_and_byte_offset_are_read_by_the_host() {
    let source = length_byte_length_and_byte_offset_are_read_by_the_host_source();
    let run = both(&source);
    assert!(members(&run.stats) >= 200, "{:?}", run.stats);
}

fn a_script_that_changes_what_the_lookup_finds_is_seen_by_the_next_read_source() -> String {
    member_program(
        "
        const proto = Object.getPrototypeOf(Uint8Array.prototype);
        const a = new Uint8Array(6), b = new Uint8Array(6), c = new Uint8Array(6), d = new Uint8Array(6);
        let out = [];
        const read = () => out.push(len(a), len(b), len(c), len(d), bytes(a), offset(a));
        read();
        Object.defineProperty(a, 'length', { value: 99 });
        read();
        const saved = Object.getOwnPropertyDescriptor(proto, 'length');
        Object.defineProperty(proto, 'length', { get() { return -1; }, configurable: true });
        read();
        Object.defineProperty(proto, 'length', saved);
        read();
        delete a.length;
        Object.setPrototypeOf(b, { length: 'plain' });
        Object.setPrototypeOf(c, null);
        class Sub extends Uint8Array { get length() { return 'sub'; } }
        Object.setPrototypeOf(d, Sub.prototype);
        read();
        Object.setPrototypeOf(b, Uint8Array.prototype);
        Object.setPrototypeOf(c, Uint8Array.prototype);
        Object.setPrototypeOf(d, Uint8Array.prototype);
        Object.defineProperty(Uint8Array.prototype, 'length', { value: 'shadow', configurable: true });
        read();
        delete Uint8Array.prototype.length;
        read();
        print(out.join());
        ",
    )
}

#[test]
fn a_script_that_changes_what_the_lookup_finds_is_seen_by_the_next_read() {
    let source = a_script_that_changes_what_the_lookup_finds_is_seen_by_the_next_read_source();
    let run = both(&source);
    assert!(run.stats.typed_invalidations >= 1, "{:?}", run.stats);
    assert!(members(&run.stats) > 0);
}

fn members_follow_the_live_buffer_through_detach_shrink_and_growth_source() -> String {
    member_program(
        "
        const resizable = new ArrayBuffer(8, { maxByteLength: 32 });
        const tracking = new Uint16Array(resizable, 2);
        const fixed = new Uint16Array(resizable, 2, 3);
        const shared = new SharedArrayBuffer(8, { maxByteLength: 32 });
        const grown = new Int32Array(shared);
        const doomed = new Float32Array(4);
        let out = [];
        const read = () => out.push(len(tracking), bytes(tracking), offset(tracking), len(fixed), bytes(fixed),
                                    offset(fixed), len(grown), bytes(grown), len(doomed), bytes(doomed), offset(doomed));
        read();
        resizable.resize(32); shared.grow(24);
        read();
        resizable.resize(5);
        read();
        resizable.resize(1);
        read();
        resizable.resize(20);
        doomed.buffer.transfer();
        read();
        print(out.join());
        ",
    )
}

#[test]
fn members_follow_the_live_buffer_through_detach_shrink_and_growth() {
    let source = members_follow_the_live_buffer_through_detach_shrink_and_growth_source();
    let run = both(&source);
    assert!(members(&run.stats) >= 60, "{:?}", run.stats);
}

const MEMBERS_LOOP: &str = "
    function len(a) { return a.length; }
    function bytes(a) { return a.byteLength; }
    const a = new Int16Array(10);
    let t = 0;
    for (let r = 0; r < 100; r++) t += len(a) + bytes(a);
    t;
";

#[test]
fn member_sites_charge_the_instructions_the_interpreter_charges() {
    let interpreter = least_budget(MEMBERS_LOOP, |s, b| interpreted(s, b).is_ok());
    let tier = least_budget(MEMBERS_LOOP, |s, b| baseline(s, b).is_ok());
    assert_eq!(tier, interpreter);
    let run = baseline(MEMBERS_LOOP, interpreter).unwrap();
    assert!(members(&run.stats) >= 100, "{:?}", run.stats);
}

/// Every program above that prints, which the native shell must print the same for.
fn live_programs() -> Vec<(&'static str, String)> {
    vec![
        (
            "numeric_elements_of_every_view_type_are_loaded_and_stored_by_the_host",
            numeric_elements_of_every_view_type_are_loaded_and_stored_by_the_host_source(),
        ),
        (
            "values_that_convert_in_script_and_odd_keys_are_left_to_the_interpreter",
            values_that_convert_in_script_and_odd_keys_are_left_to_the_interpreter_source(),
        ),
        (
            "detach_shrink_and_grow_are_seen_by_the_next_access",
            detach_shrink_and_grow_are_seen_by_the_next_access_source(),
        ),
        (
            "shared_buffers_answer_through_their_locked_storage",
            shared_buffers_answer_through_their_locked_storage_source(),
        ),
        (
            "a_site_that_meets_too_many_view_kinds_stops_specializing",
            a_site_that_meets_too_many_view_kinds_stops_specializing_source(),
        ),
        (
            "collections_between_accesses_do_not_disturb_typed_sites",
            collections_between_accesses_do_not_disturb_typed_sites_source(),
        ),
        (
            "length_byte_length_and_byte_offset_are_read_by_the_host",
            length_byte_length_and_byte_offset_are_read_by_the_host_source(),
        ),
        (
            "a_script_that_changes_what_the_lookup_finds_is_seen_by_the_next_read",
            a_script_that_changes_what_the_lookup_finds_is_seen_by_the_next_read_source(),
        ),
        (
            "members_follow_the_live_buffer_through_detach_shrink_and_growth",
            members_follow_the_live_buffer_through_detach_shrink_and_growth_source(),
        ),
    ]
}

/// The programs through the pinned native shell, by its bounded wrapper:
///
/// ```text
/// NATIVE_JSC=<bounded jsc> WEBKIT_RELEASE=<release> cargo test --features baseline-jit \
///     --test baseline_typed_memory -- --ignored
/// ```
#[test]
#[ignore = "requires NATIVE_JSC and WEBKIT_RELEASE"]
fn the_tier_prints_what_the_native_shell_prints() {
    use std::process::Command;
    let native = std::env::var_os("NATIVE_JSC").expect("set NATIVE_JSC to the native jsc shell");
    let release = std::path::PathBuf::from(
        std::env::var_os("WEBKIT_RELEASE").expect("set WEBKIT_RELEASE to the WebKit release"),
    )
    .join("lib");
    for (name, source) in live_programs() {
        let output = Command::new(&native)
            .args(["-e", &source])
            .env("LD_LIBRARY_PATH", &release)
            .output()
            .expect("the native shell starts");
        assert!(output.status.success(), "{name}: {output:?}");
        let native_lines: Vec<String> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        let run = baseline(&source, 50_000_000).expect("baseline runs");
        assert_eq!(run.printed, native_lines, "{name}");
    }
    // Keep the native comparison short. The counter tests below use
    // longer runs of these loops to exercise repeated window moves.
    let slices = SRC_HOT_SLICES_OF_LARGE_VIEWS.replace(", 1500)", ", 320)");
    let edges = SRC_WINDOW_EDGES_AND_MISSES.replace(", 1600)", ", 150)");
    let written: Vec<(String, String)> = write_paths()
        .into_iter()
        .map(|(path, poke)| {
            (
                format!("writes_through_{path}"),
                write_between_entries(&poke),
            )
        })
        .collect();
    for (name, source) in hostile_programs()
        .into_iter()
        .chain(range_programs(&slices, &edges))
        .chain(
            written
                .iter()
                .map(|(name, source)| (name.as_str(), source.as_str())),
        )
    {
        let output = Command::new(&native)
            .args(["-e", source])
            .env("LD_LIBRARY_PATH", &release)
            .output()
            .expect("the native shell starts");
        assert!(output.status.success(), "{name}: {output:?}");
        let native_lines: Vec<String> = String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        let run = baseline(source, 50_000_000).expect("baseline runs");
        assert_eq!(run.printed, native_lines, "{name}");
    }
}

#[test]
fn hot_loops_over_typed_arrays_enter_natively_by_osr_and_answer_at_their_sites() {
    let source = "
        function work(a, n) {
            let s = 0;
            for (let i = 0; i < n; i++) { a[i % a.length] = i; s += a[(i * 7) % a.length]; }
            return s;
        }
        const a = new Int32Array(64);
        print(work(a, 3000), a[0], a[63], a.length);
        const b = new Float64Array(8);
        let t = 0;
        for (let i = 0; i < 2000; i++) { b[i & 7] = i / 4; t += b[(i + 3) & 7]; }
        print(t, b[5]);
    ";
    let run = both(source);
    assert!(run.stats.native_osr_entries >= 1, "{:?}", run.stats);
    assert!(loads(&run.stats) >= 1000, "{:?}", run.stats);
    assert!(stores(&run.stats) >= 1000, "{:?}", run.stats);
    assert!(members(&run.stats) >= 1000, "{:?}", run.stats);
    let interpreter = least_budget(source, |s, b| interpreted(s, b).is_ok());
    let tier = least_budget(source, |s, b| baseline(s, b).is_ok());
    assert_eq!(tier, interpreter);
}

#[test]
fn a_detach_in_the_middle_of_a_hot_loop_leaves_the_tier_at_that_access() {
    let source = "
        function sweep(a, n, cut) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                if (i === cut) a.buffer.transfer();
                s += a[i & 15] === undefined ? 1000 : a[i & 15];
                a[i & 15] = i;
            }
            return s + a.length;
        }
        let results = [];
        for (let round = 0; round < 6; round++) results.push(sweep(new Uint8Array(16), 400, round * 70 + 30));
        results.push(sweep(new Uint8Array(16), 400, 100000));
        print(results.join());
    ";
    let run = both(source);
    // Generated code answered the loop until the detach, and the host then saw the detached
    // view and left it to the interpreter.
    assert!(loads(&run.stats) >= 100, "{:?}", run.stats);
    assert!(run.stats.typed_misses >= 1, "{:?}", run.stats);
}

#[test]
fn integer_keys_do_not_escape_into_object_rest_or_proxy_traps() {
    let run = both(
        "
        function rest(o, k){let {[k]:v,...r}=o;return v+':'+Object.keys(r).join();}
        function load(o, k){return o[k]}
        let seen = '';
        let a = new Proxy({2:7},{get(t,k){seen=typeof k;return t[k]}});
        let result = '';
        for(let i=0;i<64;i++){result=rest({2:7,x:8},2); load(a,2)}
        print(result,seen); 0;
    ",
    );
    assert_eq!(run.printed, ["7:x string"]);
}

// ---- generated code over buffer images --------------------------------------------------------

fn native(stats: &jsc_rs::baseline::BaselineStats) -> usize {
    stats.typed_native.loads + stats.typed_native.stores + stats.typed_native.members
}

const SRC_VIEWS_THAT_ALIAS_ONE_BUFFER_SEE_EACH_OTHERS_STORES_INSIDE_A_NATIVE_RUN: &str = "
        function pun(f, u, w, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                f[i & 3] = i * 0.5 - 3;
                u[(i & 7) + 8] = i;
                w[i & 1] = w[(i + 1) & 1] + u[i & 15];
                s += f[(i + 1) & 3] + u[(i * 3) & 31] + w[i & 1];
            }
            return s;
        }
        function run(buffer, n) { return pun(new Float64Array(buffer), new Uint8Array(buffer), new Int32Array(buffer, 8, 2), n); }
        const out = [];
        for (let r = 0; r < 3; r++) out.push(run(new ArrayBuffer(32), 300));
        const shared = new ArrayBuffer(32);
        out.push(run(shared, 400), new Uint8Array(shared).join(), new Float64Array(shared).join());
        print(out.join('|'));
    ";

#[test]
fn views_that_alias_one_buffer_see_each_others_stores_inside_a_native_run() {
    let source = SRC_VIEWS_THAT_ALIAS_ONE_BUFFER_SEE_EACH_OTHERS_STORES_INSIDE_A_NATIVE_RUN;
    let run = both(source);
    assert!(native(&run.stats) >= 1000, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

const SRC_A_BASE_REGISTER_THAT_CHANGES_BETWEEN_ITERATIONS_FINDS_ITS_OWN_WINDOW: &str = "
        function swap(a, b, plain, n) {
            let s = 0, cur = a;
            for (let i = 0; i < n; i++) {
                cur[i & 3] = i + 100;
                s += cur[(i + 1) & 3];
                cur = (i & 1) ? a : b;
                if (i === 150) cur = plain;
                if (i === 151) cur = a;
            }
            return s;
        }
        function drive(n) {
            const a = new Int16Array(4), b = new Float32Array(4), plain = [1, 2, 3, 4];
            const s = swap(a, b, plain, n);
            return s + ':' + a.join() + ':' + b.join() + ':' + plain.join();
        }
        const out = [];
        for (let r = 0; r < 3; r++) out.push(drive(300));
        print(out.join('|'));
    ";

#[test]
fn a_base_register_that_changes_between_iterations_finds_its_own_window() {
    let source = SRC_A_BASE_REGISTER_THAT_CHANGES_BETWEEN_ITERATIONS_FINDS_ITS_OWN_WINDOW;
    let run = both(source);
    assert!(native(&run.stats) >= 300, "{:?}", run.stats);
}

const SRC_WHAT_GENERATED_CODE_STORED_IS_VISIBLE_AT_EVERY_EXIT_AND_THEN_CHANGES_NOTHING_ELSE: &str =
    "
        const view = new Int32Array(8);
        const other = new Uint8Array(view.buffer);
        const log = [];
        function peek() { return view[2] + ':' + other[8]; }
        function loop(a, n, cut) {
            for (let i = 0; i < n; i++) {
                a[i & 7] = i * 5;
                if (i === cut) log.push(peek());
            }
            return a[3];
        }
        for (let r = 0; r < 4; r++) log.push(loop(view, 200, 100 + r), peek());
        print(log.join('|'));
    ";

#[test]
fn what_generated_code_stored_is_visible_at_every_exit_and_then_changes_nothing_else() {
    let source =
        SRC_WHAT_GENERATED_CODE_STORED_IS_VISIBLE_AT_EVERY_EXIT_AND_THEN_CHANGES_NOTHING_ELSE;
    let run = both(source);
    assert!(native(&run.stats) >= 200, "{:?}", run.stats);
}

#[test]
fn exits_of_every_kind_give_the_images_back() {
    // Whatever instruction the budget runs out at, the interpreter and the tier agree.
    let source = "
        function fill(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i & 15] = i; s += a[(i * 3) & 15]; } return s; }
        const view = new Int16Array(16);
        print(fill(view, 600), Array.from(view).join());
    ";
    let interpreter = least_budget(source, |s, b| interpreted(s, b).is_ok());
    for budget in [
        interpreter / 7,
        interpreter / 3,
        interpreter / 2,
        interpreter - 1,
    ] {
        match (interpreted(source, budget), baseline(source, budget)) {
            (Ok((value, printed)), Ok(run)) => {
                assert_eq!(run.value, value, "budget {budget}");
                assert_eq!(run.printed, printed, "budget {budget}");
            }
            (Err(a), Err(b)) => assert_eq!(format!("{a:?}"), format!("{b:?}"), "budget {budget}"),
            (a, b) => panic!("budget {budget}: {:?} vs {:?}", a.is_ok(), b.is_ok()),
        }
    }
    let run = both(source);
    assert!(native(&run.stats) >= 100, "{:?}", run.stats);
}

const SRC_A_DETACH_OR_TRANSFER_INSIDE_A_NATIVE_RUN_IS_NEVER_MISSED: &str = "
        function work(a, n, cut) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                if (i === cut) a.buffer.transfer();
                a[i & 7] = i;
                s += (a[(i + 3) & 7] === undefined ? 1000 : a[(i + 3) & 7]) + a.length + a.byteLength;
            }
            return s;
        }
        const out = [];
        for (let r = 0; r < 4; r++) out.push(work(new Int32Array(8), 300, r * 90 + 5));
        out.push(work(new Int32Array(8), 300, 100000));
        print(out.join('|'));
    ";

#[test]
fn a_detach_or_transfer_inside_a_native_run_is_never_missed() {
    let source = SRC_A_DETACH_OR_TRANSFER_INSIDE_A_NATIVE_RUN_IS_NEVER_MISSED;
    both(source);
}

const SRC_SMALL_ODD_AND_EMPTY_VIEWS_READ_AND_WRITE_INSIDE_THEIR_OWN_BOUNDS: &str = "
        function edge(buffer) {
            const views = [new Uint8Array(buffer, 3, 5), new Int16Array(buffer, 2, 0), new Uint16Array(buffer, 6, 3),
                           new Int8Array(buffer, 15, 1), new Float32Array(buffer, 4, 2)];
            let s = 0;
            for (let i = 0; i < 60; i++) for (const v of views) {
                v[i % 7] = i * 3 - 20; v[-1] = 9; v[v.length] = 9; v[v.length + 4] = 9;
                s += (v[i % 7] ?? -1) + (v[-1] ?? 0) + v.length + v.byteOffset;
            }
            return s + new Uint8Array(buffer).join();
        }
        print(edge(new ArrayBuffer(16)), edge(new ArrayBuffer(24)));
    ";

#[test]
fn small_odd_and_empty_views_read_and_write_inside_their_own_bounds() {
    let source = SRC_SMALL_ODD_AND_EMPTY_VIEWS_READ_AND_WRITE_INSIDE_THEIR_OWN_BOUNDS;
    both(source);
}

const SRC_NAN_PAYLOADS_SIGNED_ZERO_AND_WIDE_VALUES_SURVIVE_THE_IMAGE_ROUND_TRIP: &str = "
        function touch(bytes, f64, f32, u32, i32, c, n) {
            let s = 0;
            for (let i = 0; i < n; i++) {
                bytes[15] = i & 1;                // a store elsewhere in the same image
                u32[i & 3] = 0xfffffff0 + (i & 15);
                s += u32[i & 3] + i32[i & 3];
                c[i & 3] = i * 40 - 100;
                s += c[(i + 1) & 3] + (f64[0] !== f64[0] ? 1 : 0) + (f32[0] !== f32[0] ? 1 : 0);
            }
            return s;
        }
        const bytes = new Uint8Array(16);
        const f64 = new Float64Array(bytes.buffer, 0, 1), f32 = new Float32Array(bytes.buffer, 8, 1);
        bytes.set([1, 0, 0, 0, 0, 0, 0xf8, 0x7f, 1, 0, 0xc0, 0x7f, 0, 0, 0, 0]);
        const u32 = new Uint32Array(4), i32 = new Int32Array(u32.buffer), c = new Uint8ClampedArray(4);
        const out = [touch(bytes, f64, f32, u32, i32, c, 1500), bytes.join(), u32.join(), c.join(), Object.is(f64[0], NaN)];
        function zero(z, n) { for (let i = 0; i < n; i++) { z[0] = -0; z[1] = z[0] + 0 * i; } return 0; }
        const z = new Float64Array(2);
        zero(z, 1200);
        out.push(Object.is(z[0], -0), Object.is(z[1], 0), 1 / z[0]);
        print(out.join('|'));
    ";

#[test]
fn nan_payloads_signed_zero_and_wide_values_survive_the_image_round_trip() {
    let source = SRC_NAN_PAYLOADS_SIGNED_ZERO_AND_WIDE_VALUES_SURVIVE_THE_IMAGE_ROUND_TRIP;
    let run = both(source);
    assert!(native(&run.stats) >= 300, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

const SRC_ARRAYS_BEYOND_THE_WINDOW_LIMITS_ARE_ANSWERED_BY_THE_HOST_NOT_COPIED: &str = "
        function wide(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i & 255] = i; s += a[(i * 5) & 255]; } return s; }
        const big = new Uint8Array(40000), many = [];
        for (let k = 0; k < 10; k++) many.push(new Int8Array(8));
        function crowd(n) {
            let s = 0;
            for (let i = 0; i < n; i++) { const v = many[i % 10]; v[i & 7] = i; s += v[(i + 1) & 7]; }
            return s;
        }
        print(wide(big, 600), crowd(400), wide(new Uint8Array(300), 200));
    ";

#[test]
fn arrays_beyond_the_window_limits_are_windowed_in_part_and_never_copied_whole() {
    let source = SRC_ARRAYS_BEYOND_THE_WINDOW_LIMITS_ARE_ANSWERED_BY_THE_HOST_NOT_COPIED;
    let run = both(source);
    // The 40,000 byte array is imaged a window at a time, never whole.
    assert!(native(&run.stats) > 0, "{:?}", run.stats);
    assert!(
        run.stats.typed_native.bytes_copied < 40_000,
        "{:?}",
        run.stats
    );
}

const SRC_THE_PROTOTYPE_CHAIN_AND_OWN_PROPERTIES_OF_A_VIEW_ARE_STILL_LOOKED_AT_FOR_MEMBERS: &str = "
        function read(a) { return a.length + a.byteLength + a.byteOffset; }
        const a = new Int16Array(new ArrayBuffer(32), 4, 6), b = new Int16Array(6);
        const proto = Object.getPrototypeOf(Int16Array.prototype);
        const saved = Object.getOwnPropertyDescriptor(proto, 'length');
        const out = [];
        for (let r = 0; r < 60; r++) {
            if (r === 20) Object.defineProperty(b, 'length', { value: 77 });
            if (r === 30) Object.defineProperty(proto, 'length', { get() { return -5; }, configurable: true });
            if (r === 45) Object.defineProperty(proto, 'length', saved);
            if (r === 50) Object.setPrototypeOf(a, Object.prototype);
            out.push(read(a), read(b));
        }
        print(out.join());
    ";

#[test]
fn the_prototype_chain_and_own_properties_of_a_view_are_still_looked_at_for_members() {
    let source =
        SRC_THE_PROTOTYPE_CHAIN_AND_OWN_PROPERTIES_OF_A_VIEW_ARE_STILL_LOOKED_AT_FOR_MEMBERS;
    both(source);
}

/// The programs of this section that print, which the native shell must print the same for.
fn hostile_programs() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "views_that_alias_one_buffer_see_each_others_stores_inside_a_native_run",
            SRC_VIEWS_THAT_ALIAS_ONE_BUFFER_SEE_EACH_OTHERS_STORES_INSIDE_A_NATIVE_RUN,
        ),
        (
            "a_base_register_that_changes_between_iterations_finds_its_own_window",
            SRC_A_BASE_REGISTER_THAT_CHANGES_BETWEEN_ITERATIONS_FINDS_ITS_OWN_WINDOW,
        ),
        (
            "what_generated_code_stored_is_visible_at_every_exit_and_then_changes_nothing_else",
            SRC_WHAT_GENERATED_CODE_STORED_IS_VISIBLE_AT_EVERY_EXIT_AND_THEN_CHANGES_NOTHING_ELSE,
        ),
        (
            "a_detach_or_transfer_inside_a_native_run_is_never_missed",
            SRC_A_DETACH_OR_TRANSFER_INSIDE_A_NATIVE_RUN_IS_NEVER_MISSED,
        ),
        (
            "small_odd_and_empty_views_read_and_write_inside_their_own_bounds",
            SRC_SMALL_ODD_AND_EMPTY_VIEWS_READ_AND_WRITE_INSIDE_THEIR_OWN_BOUNDS,
        ),
        (
            "nan_payloads_signed_zero_and_wide_values_survive_the_image_round_trip",
            SRC_NAN_PAYLOADS_SIGNED_ZERO_AND_WIDE_VALUES_SURVIVE_THE_IMAGE_ROUND_TRIP,
        ),
        (
            "arrays_beyond_the_window_limits_are_answered_by_the_host_not_copied",
            SRC_ARRAYS_BEYOND_THE_WINDOW_LIMITS_ARE_ANSWERED_BY_THE_HOST_NOT_COPIED,
        ),
        (
            "the_prototype_chain_and_own_properties_of_a_view_are_still_looked_at_for_members",
            SRC_THE_PROTOTYPE_CHAIN_AND_OWN_PROPERTIES_OF_A_VIEW_ARE_STILL_LOOKED_AT_FOR_MEMBERS,
        ),
    ]
}

#[test]
fn indexed_membership_does_not_load_the_element() {
    let source = "
        function check(a,n) {
            let sum = 0;
            for (let i=0;i<n;i++) {
                let k = i & 3;
                let value = a[k];
                if ((k in a) !== true || ((k+4) in a) !== false) return -1;
                sum += value;
            }
            return sum;
        }
        print(check(new Uint8Array([0,1,2,3]),850));";
    let run = both(source);
    assert_eq!(run.printed, ["1273"]);
    assert!(run.stats.native_osr_entries > 0);
}

#[test]
fn ordinary_arrays_are_left_alone_and_do_not_pay_for_a_look_at_every_entry() {
    // `a[i]` here is an ordinary array access in a block with typed sites. No window is ever
    // built, the host answers as before, and the plan stops scanning the frame after a few
    // entries that find nothing.
    let source = "
        function bump(x) { return x + 1; }
        function run(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i & 7] = bump(i); s += a[(i + 3) & 7]; } return s; }
        print(run([0, 1, 2, 3, 4, 5, 6, 7], 3000), run('abcdefgh'.split(''), 600));
    ";
    let run = both(source);
    assert_eq!(run.stats.typed_native.fills, 0, "{:?}", run.stats);
    assert_eq!(native(&run.stats), 0, "{:?}", run.stats);
    assert!(run.stats.typed_native.skips > 0, "{:?}", run.stats);
}

// ---- sub-range images ---------------------------------------------------------------------------

const SRC_HOT_SLICES_OF_LARGE_VIEWS: &str = "
    function slice(a, from, n) {
        let s = 0;
        for (let i = 0; i < n; i++) { a[from + (i & 63)] = i; s += a[from + ((i * 5) & 63)]; }
        return s;
    }
    const big = new Float64Array(16384), ints = new Int16Array(65536);
    const out = [];
    for (const from of [0, 8000, 16320, 4096]) out.push(slice(big, from, 1500));
    out.push(slice(ints, 65472, 1500), slice(ints, 30000, 1500));
    out.push(big[0], big[63], big[8000], big[16383], big[4096 + 63], ints[65535], ints[30063], ints[100]);
    print(out.join('|'));
";

#[test]
fn hot_slices_of_large_views_are_imaged_a_window_at_a_time_and_written_back_as_stored() {
    let run = both(SRC_HOT_SLICES_OF_LARGE_VIEWS);
    let stats = &run.stats.typed_native;
    assert!(native(&run.stats) >= 4000, "{:?}", run.stats);
    // Views of 131,072 bytes each: a fill copies windows, never a view, and what is written back
    // is the few hundred bytes the loops stored, not the windows.
    assert!(stats.bytes_copied <= stats.fills * 16_384, "{stats:?}");
    assert!(stats.bytes_written < 4_096, "{stats:?}");
    assert_eq!(stats.write_failures, 0);
}

const SRC_MIXED_VIEWS_OVER_ONE_RANGE: &str = "
    function mix(f, w, u, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            f[(i & 7) + 2000] = i * 0.25;
            w[2 * ((i * 3) & 7) + 4000 + 3] = i;       // straddles two doubles
            u[16000 + (i & 31) * 2 + 1] = i * 3;       // bytes inside the same doubles
            s += f[((i + 1) & 7) + 2000] + w[(i & 15) + 4000] + u[16000 + (i & 63)];
        }
        return s;
    }
    const buffer = new ArrayBuffer(65536 * 2);
    const out = [mix(new Float64Array(buffer), new Uint16Array(buffer, 4), new Uint8Array(buffer), 1800)];
    const bytes = new Uint8Array(buffer);
    let h = 0;
    for (let i = 15990; i < 16100; i++) h = (h * 31 + bytes[i]) | 0;
    for (let i = 16000; i < 16100; i++) h = (h * 17 + bytes[i - 7]) | 0;
    out.push(h, bytes[16000], bytes[16001], bytes[16063], bytes[15999], bytes[16064]);
    print(out.join('|'));
";

#[test]
fn views_of_mixed_types_that_overlap_in_part_stay_byte_exact_over_a_shared_image() {
    let run = both(SRC_MIXED_VIEWS_OVER_ONE_RANGE);
    assert!(native(&run.stats) >= 5000, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

const SRC_WINDOW_EDGES_AND_MISSES: &str = "
    function sweep(a, step, n) {
        let s = 0, k = 0;
        for (let i = 0; i < n; i++) {
            a[k] = i + 1;
            s += a[k] + a[(k + 1) % a.length];
            k = (k + step) % a.length;
        }
        return s;
    }
    const a = new Int32Array(8192), b = new Uint8Array(70000), c = new Float32Array(9000);
    const out = [];
    for (const step of [1, 63, 64, 65, 1021, 4097]) out.push(sweep(a, step, 1600), sweep(c, step, 1600));
    out.push(sweep(b, 997, 1600), a[0], a[63], a[64], a[8191], b[1], b[997], c[1], c[4097]);
    print(out.join('|'));
";

#[test]
fn accesses_that_miss_the_window_leave_for_the_host_and_move_the_next_window() {
    let run = both(SRC_WINDOW_EDGES_AND_MISSES);
    let stats = &run.stats.typed_native;
    assert!(native(&run.stats) > 1000, "{:?}", run.stats);
    assert!(stats.window_moves > 0, "{stats:?}");
    // The misses were answered by the host from the live buffer.
    assert!(
        run.stats.typed_load_hits + run.stats.typed_store_hits > 0,
        "{:?}",
        run.stats
    );
}

const SRC_RANGES_UNDER_CALLBACKS: &str = "
    const log = [];
    const view = new Float64Array(32768);
    const probe = new Proxy({}, { get(t, k) { log.push(view[100] + ':' + view[12000] + ':' + view[32767]); return 0; } });
    function touch(a, n, cut) {
        for (let i = 0; i < n; i++) {
            a[100] = i; a[12000] = i * 2; a[32767] = i * 3;
            if (i === cut) probe.anything;
            if (i === cut + 1) a.buffer.transfer();
        }
        return a[100];
    }
    const out = [touch(view, 1000, 700), touch(new Float64Array(32768), 1000, 5), touch(new Float64Array(32768), 1000, 3000)];
    print(log.join('|'), out.join());
";

#[test]
fn stores_in_a_window_are_seen_by_traps_and_callbacks_and_a_detach_is_never_missed() {
    let run = both(SRC_RANGES_UNDER_CALLBACKS);
    assert!(native(&run.stats) > 0, "{:?}", run.stats);
}

fn range_programs<'a>(slices: &'a str, edges: &'a str) -> Vec<(&'static str, &'a str)> {
    vec![
        ("float16_sign_exponent_boundaries", SRC_FLOAT16_BOUNDARIES),
        (
            "uint32_across_two_to_the_31",
            SRC_UINT32_ACROSS_THE_INT32_LIMIT,
        ),
        ("float16_stores_then_loads", SRC_FLOAT16_STORES_THEN_LOADS),
        (
            "float16_stores_that_run_script",
            SRC_FLOAT16_STORES_THAT_CAN_RUN_SCRIPT,
        ),
        ("call_heavy_loop", SRC_CALL_HEAVY_LOOP_OVER_ONE_SLICE),
        (
            "calls_that_detach_and_transfer",
            SRC_CALLS_THAT_DETACH_AND_TRANSFER,
        ),
        ("strided_sweep", SRC_STRIDED_SWEEP),
        ("forward_and_backward_sweeps", SRC_DIRECTIONAL_SWEEPS),
        ("muted_view_beside_an_alias", SRC_MUTED_VIEW_BESIDE_AN_ALIAS),
        ("hot_slices", slices),
        ("mixed_overlap", SRC_MIXED_VIEWS_OVER_ONE_RANGE),
        ("window_edges", edges),
        ("callbacks", SRC_RANGES_UNDER_CALLBACKS),
        ("column_walk", SRC_COLUMN_WALK),
        ("stride_forward_and_writes", SRC_STRIDE_FORWARD_AND_WRITES),
        (
            "stride_reverse_zero_and_unit",
            SRC_STRIDE_REVERSE_ZERO_AND_UNIT,
        ),
        (
            "stride_wrapped_and_negative",
            SRC_STRIDE_WRAPPED_AND_NEGATIVE_KEYS,
        ),
        ("stride_overflowing_int32", SRC_STRIDE_THAT_OVERFLOWS_INT32),
        ("stride_neighbours", SRC_STRIDE_NEIGHBOURS),
        ("stride_past_the_end", SRC_STRIDE_PAST_THE_END),
        ("strided_aliases", SRC_STRIDED_ALIASES),
        ("strided_narrow_types", SRC_STRIDED_NARROW_TYPES),
        (
            "strided_byte_and_wide_types",
            SRC_STRIDED_BYTE_AND_WIDE_TYPES,
        ),
        ("strided_integer_types", SRC_STRIDED_INTEGER_TYPES),
        ("strided_thrown_conversion", SRC_STRIDED_THROWN_CONVERSION),
        ("strided_transfer", SRC_STRIDED_TRANSFER),
    ]
}

// ---- scalar conversions ---------------------------------------------------------------------------

const SRC_FLOAT16_BOUNDARIES: &str = "
    function decode(h, out, n) { for (let i = 0; i < n; i++) out[i] = h[i]; return 0; }
    function fold(u, n) { let x = 0; for (let i = 0; i < n; i++) x = (x * 31 + u[i]) | 0; return x; }
    const bits = new Uint16Array(1024);
    // Both signs and all 32 exponents, including zero and the special values.
    const mantissas = [0, 1, 2, 3, 15, 127, 255, 256, 511, 512, 513, 767, 1000, 1021, 1022, 1023];
    for (let i = 0; i < bits.length; i++) bits[i] = ((i >> 4) << 10) | mantissas[i & 15];
    const out = new Float64Array(bits.length);
    const halves = new Float16Array(bits.buffer);
    decode(halves, out, 512);
    decode(halves, out, bits.length);
    // Test NaN positions separately. Storing an arbitrary NaN can preserve
    // or canonicalize its payload in different tiers of the native engine.
    let nanPositions = 0;
    for (let i = 0; i < out.length; i++) {
        if (out[i] !== out[i]) {
            nanPositions = (nanPositions * 31 + i) | 0;
            out[i] = 0;
        }
    }
    const words = new Uint32Array(out.buffer);
    print(fold(words, words.length), nanPositions, out[0], out[1], out[240], out[495], out[496], out[1008], Object.is(out[512], -0));
";

#[test]
fn half_precision_sign_exponent_and_mantissa_boundaries_match_the_interpreter() {
    let run = both(SRC_FLOAT16_BOUNDARIES);
    assert!(run.stats.typed_native.loads >= 768, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

const SRC_UINT32_ACROSS_THE_INT32_LIMIT: &str = "
    function widen(u, out, n) { let s = 0; for (let i = 0; i < n; i++) { const v = u[i & 63]; out[i & 63] = v; s += v; } return s; }
    const u = new Uint32Array(64), out = new Float64Array(64);
    for (let i = 0; i < 64; i++) u[i] = [0, 1, 0x7ffffffe, 0x7fffffff, 0x80000000, 0x80000001, 0xfffffffe, 0xffffffff][i & 7] + (i >> 3);
    print(widen(u, out, 2000), out.join());
    const v = new Uint32Array(8);
    function fill(a, n) { for (let i = 0; i < n; i++) a[i & 7] = i * 2147483 - 1000000000; return a[3]; }
    print(fill(v, 2000), v.join());
";

#[test]
fn uint32_elements_above_the_int32_limit_load_as_doubles_in_generated_code() {
    let run = both(SRC_UINT32_ACROSS_THE_INT32_LIMIT);
    assert!(native(&run.stats) >= 2000, "{:?}", run.stats);
}

// 256 values (16 exponents around the edges of half precision times 16 mantissa classes around
// the rounding bit, signs alternating) stored natively into a Float16Array, and Number stores of
// computed Int32 and double values, in at most 1,856 iterations in all. Only that a stored NaN is a
// NaN is compared: the bits of a NaN are not hashed.
const SRC_FLOAT16_STORES_THEN_LOADS: &str = "
    const exps = [0, 1, 0x3e5, 0x3e6, 0x3e7, 0x3ee, 0x3f0, 0x3f1, 0x3ff, 0x400, 0x40d, 0x40e, 0x40f, 0x410, 0x7fe, 0x7ff];
    const his = [0, 0, 0x1ffff, 0x200, 0x200, 0x600, 0x600, 0x3ff, 0xfffff, 0x55555, 0x201, 0x5ff, 0x400, 0x800, 0x1ff, 0x7ffff];
    const los = [0, 1, 0xffffffff, 0, 1, 0, 0xffffffff, 0xffffffff, 0xffffffff, 0x55555555, 0, 0, 0, 0, 0, 0];
    const f = new Float64Array(256), w = new Uint32Array(f.buffer);
    for (let k = 0; k < 256; k++) {
        const e = exps[k >> 4], c = k & 15;
        w[2 * k] = los[c];
        w[2 * k + 1] = (((k + (k >> 4)) & 1) ? 0x80000000 : 0) | (e << 20) | his[c];
    }
    function run(f, h, g, n) {
        for (let i = 0; i < n; i++) {
            const k = i & 255;
            h[k] = f[k];
            g[i & 63] = (i & 1) ? i * 37 - 70000 : i * 0.37 - 5;
        }
        return 0;
    }
    const h = new Float16Array(256), g = new Float16Array(64);
    run(f, h, g, 1280);
    let x = 0, nans = 0;
    const hu = new Uint16Array(h.buffer), gu = new Uint16Array(g.buffer);
    for (let k = 0; k < 256; k++) { if (h[k] !== h[k]) nans++; else x = (x * 31 + hu[k]) | 0; }
    for (let k = 0; k < 64; k++) { if (g[k] !== g[k]) nans++; else x = (x * 31 + gu[k]) | 0; }
    print(x, nans, h[0], Object.is(h[0], 0), Object.is(g[0], -0), h[2], h[3], h[16], h[17], h[255]);
";

#[test]
fn float16_stores_round_in_generated_code_as_the_host_rounds_them() {
    let run = both(SRC_FLOAT16_STORES_THEN_LOADS);
    // Both arrays take their stores natively: the host answers none of them once the loop is in
    // generated code, apart from the first iterations before it is entered.
    assert!(run.stats.typed_native.stores >= 1000, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

const SRC_FLOAT16_STORES_THAT_CAN_RUN_SCRIPT: &str = "
    let calls = 0;
    const objects = [{ valueOf() { calls++; return 1.5; } }, '2.5', undefined, true, null, [3], 1e999, -1e-9];
    function put(h, n) {
        for (let i = 0; i < n; i++) h[i & 31] = (i & 7) === 7 ? objects[(i >> 3) & 7] : i * 0.1;
        return 0;
    }
    const h = new Float16Array(32);
    put(h, 1200);
    let big = 'none';
    try { h[0] = 1n; } catch (e) { big = e.constructor.name; }
    print(calls, h[7], h[15], h[23], h[31], big, Object.is(h[31], -0));
";

#[test]
fn float16_stores_of_values_that_are_not_numbers_leave_for_the_host_and_run_their_script_there() {
    let run = both(SRC_FLOAT16_STORES_THAT_CAN_RUN_SCRIPT);
    // Every eighth store leaves for script, and the host answers it: generated code stores the
    // rest, and what a conversion wrote is in the buffer before the next entry reads it.
    assert!(run.stats.typed_native.stores > 400, "{:?}", run.stats);
    assert!(
        run.stats.typed_store_hits + run.stats.typed_misses > 50,
        "{:?}",
        run.stats
    );
}

// ---- locality and backoff ----------------------------------------------------------------------------

const SRC_STRIDED_SWEEP: &str = "
    function run(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i & 8191] = i; s += a[(i * 7) & 8191]; } return s; }
    const a = new Float64Array(16384);
    print(run(a, 1800), a[0], a[1], a[1799], a[1800], a[8191]);
";

#[test]
fn a_large_view_swept_wider_than_a_window_stops_being_copied_once_its_windows_do_not_pay() {
    let run = both(SRC_STRIDED_SWEEP);
    let stats = &run.stats.typed_native;
    // Cold: the loop enters generated code after about 500 iterations, and each miss until the
    // view is muted costs a fill. Nothing like a fill per miss: 1,800 iterations would copy
    // far more than the two million bytes this bounds.
    assert!(stats.muted > 0, "{stats:?}");
    assert!(stats.unprofitable > 0, "{stats:?}");
    assert!(stats.bytes_copied < 1_000_000, "{stats:?}");
    // What the muted view's accesses cost is the host's answers, which are counted as such.
    assert!(
        run.stats.typed_load_hits + run.stats.typed_store_hits > 1000,
        "{:?}",
        run.stats
    );
    assert_eq!(stats.write_failures, 0);
}

const SRC_DIRECTIONAL_SWEEPS: &str = "
    function up(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i * 3] = i; s += a[i * 3 + 1]; } return s; }
    function down(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[16000 - i * 3] = i; s += a[16001 - i * 3]; } return s; }
    const a = new Float64Array(16384), b = new Float64Array(16384);
    print(up(a, 1000), down(b, 1000), a[0], a[2], a[3], a[2997], b[16000], b[15997], b[13003], b[13004]);
";

#[test]
fn windows_over_a_sweep_are_placed_ahead_of_it_in_either_direction() {
    let run = both(SRC_DIRECTIONAL_SWEEPS);
    let stats = &run.stats.typed_native;
    assert!(native(&run.stats) >= 1500, "{:?}", run.stats);
    // A window of 1,024 doubles is 8 KiB; windows ahead of the sweep serve long runs, so the
    // fills are few and a view's windows cover it more than once at most.
    assert!(stats.fills <= 12, "{stats:?}");
    assert!(stats.bytes_copied < 160_000, "{stats:?}");
    assert_eq!(stats.write_failures, 0);
}

const SRC_MUTED_VIEW_BESIDE_AN_ALIAS: &str = "
    function run(a, b, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            a[i & 31] = i;
            s += a[(i * 3) & 31];
            if ((i & 63) === 0) { b[(i >> 6) & 7] = s; s += b[((i >> 6) + 1) & 7]; }
        }
        return s;
    }
    const buffer = new ArrayBuffer(1 << 17);
    const a = new Float64Array(buffer), b = new Float64Array(buffer, 8, 16000);
    print(run(a, b, 1900), a[0], a[1], a[7], a[8], a[31], b[0], b[7]);
    const c = new Uint8Array(buffer, 0, 64);
    print(run(a, b, 300), c[0], c[8], c[9], c[63]);
";

#[test]
fn a_muted_view_is_answered_by_the_host_from_a_buffer_its_windowed_alias_has_written_back() {
    let run = both(SRC_MUTED_VIEW_BESIDE_AN_ALIAS);
    assert!(native(&run.stats) >= 1000, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

// ---- images kept across handoffs ------------------------------------------------------------------------

const SRC_CALL_HEAVY_LOOP_OVER_ONE_SLICE: &str = "
    function bump(x) { return x + 1; }
    function run(a, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            a[i & 31] = bump(i);
            s += a[(i + 1) & 31] + a[(i * 3) & 31] + a[(i * 5) & 31] + a[(i * 7) & 31];
        }
        return s;
    }
    const a = new Float64Array(4096);
    print(run(a, 1800), a[0], a[1], a[31], a[32]);
";

#[test]
fn an_inlined_numeric_call_keeps_the_typed_window_open() {
    let run = both(SRC_CALL_HEAVY_LOOP_OVER_ONE_SLICE);
    let stats = &run.stats.typed_native;
    assert!(run.stats.inlined_call_hits > 0, "{:?}", run.stats);
    assert!(native(&run.stats) >= 6000, "{stats:?}");
    assert_eq!(stats.fills, 1, "{stats:?}");
    assert_eq!(stats.write_backs, 1, "{stats:?}");
}

#[test]
fn a_loop_that_calls_a_function_every_iteration_starts_each_entry_from_the_bytes_the_last_left() {
    // A captured input forces a handoff even when pure numeric leaves inline.
    let source = SRC_CALL_HEAVY_LOOP_OVER_ONE_SLICE.replace(
        "function bump(x) { return x + 1; }",
        "let delta = 1; function bump(x) { return x + delta; }",
    );
    let run = both(&source);
    let stats = &run.stats.typed_native;
    // The slice reaches the loop under several cell words, an argument and the copies a
    // computed access makes, and they are one view: its windows pay, and nearly every access
    // of the iterations after the loop enters generated code, about 1,300 of 1,800 and five
    // accesses each, is answered in generated code.
    assert!(native(&run.stats) >= 6000, "{:?}", run.stats);
    assert_eq!(stats.muted, 0, "{stats:?}");
    assert!(stats.fills >= 4, "{stats:?}");
    // Nothing writes the buffer but the loop itself, whose stores are written back before each
    // call and are exactly what the kept bytes hold: every fill after the first begins from them.
    assert!(stats.images_reused + 1 >= stats.images, "{stats:?}");
    assert!(stats.bytes_copied <= 2 * 1024, "{stats:?}");
    assert!(stats.bytes_reused > 0, "{stats:?}");
    assert_eq!(stats.write_failures, 0);
}

// A loop that calls a function every iteration and reads and writes twelve elements of one slice
// between the calls, so its windows pay and every entry could start from the bytes the last left.
// The callee writes the same buffer every third iteration, through one way to write a buffer that
// is not the loop's own view: another element type, a DataView, a bulk fill, a bulk set, or a store
// whose conversion runs script that writes. Every native load after one must see what it wrote.
fn write_between_entries(poke: &str) -> String {
    format!(
        "
        const buf = new ArrayBuffer(1024);
        const f = new Float64Array(buf), u8 = new Uint8Array(buf), dv = new DataView(buf);
        const f32 = new Float32Array(buf, 0, 8), u16 = new Uint16Array(buf);
        const word = {{ valueOf() {{ u8[(this.n++ * 11) & 255] = 77; return 4.5; }}, n: 0 }};
        function poke(i) {{ {poke} return i; }}
        function run(f, n) {{
            let s = 0;
            for (let i = 0; i < n; i++) {{
                f[i & 31] = poke(i) + f[(i * 3) & 31];
                s += f[(i + 1) & 31] + f[(i + 2) & 31] + f[(i + 3) & 31] + f[(i + 4) & 31]
                   + f[(i + 5) & 31] + f[(i + 6) & 31] + f[(i + 7) & 31] + f[(i * 7) & 31];
                f[(i + 9) & 31] = s;
            }}
            return s;
        }}
        print(run(f, 1500), u8[0], u8[7], u8[40], f[3], f[5], f[16], f[31]);
        "
    )
}

fn write_paths() -> Vec<(&'static str, String)> {
    let every_third = |body: &str| format!("if (i % 3 === 0) {{ {body} }}");
    vec![
        (
            "an element of a view of another type",
            every_third("u8[(i * 7) & 255] = i;"),
        ),
        (
            "a view of narrower elements",
            every_third("f32[i & 7] = i * 0.5;"),
        ),
        (
            "a DataView",
            every_third("dv.setUint16((i * 3) & 255, i * 13, true);"),
        ),
        (
            "a bulk fill",
            every_third("u8.fill(i & 255, (i & 15) * 8, (i & 15) * 8 + 4);"),
        ),
        (
            "a bulk set",
            every_third("u16.set([i, i + 1, i + 2], i & 31);"),
        ),
        (
            "a conversion that runs script",
            every_third("f[(i + 11) & 31] = word;"),
        ),
    ]
}

#[test]
fn bytes_kept_across_a_handoff_are_never_used_after_anything_writes_the_buffer_in_between() {
    for (path, poke) in write_paths() {
        let source = write_between_entries(&poke);
        let run = both(&source);
        let stats = &run.stats.typed_native;
        // Windows that pay are kept, and some entries do start from the kept bytes and some,
        // right after a write, must not: what is asserted is the print, which `both` compares.
        assert!(native(&run.stats) > 100, "{path}: {:?}", run.stats);
        assert!(stats.images_reused > 0, "{path}: {stats:?}");
        assert!(stats.bytes_copied > stats.images * 8, "{path}: {stats:?}");
        assert_eq!(stats.write_failures, 0, "{path}");
    }
}

const SRC_CALLS_THAT_DETACH_AND_TRANSFER: &str = "
    let buf = new ArrayBuffer(512);
    let f = new Float64Array(buf);
    let moved = null;
    function mid(i) {
        if (i === 700) moved = buf.transfer();
        if (i === 900) { const g = new Float64Array(moved); g[3] = 123; }
        return i;
    }
    function run(f, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            f[i & 15] = mid(i);
            s += f[(i + 1) & 15] + f[(i * 3) & 15] + f[3];
        }
        return s;
    }
    print(run(f, 1200), f.length, f[3], new Float64Array(moved)[3], new Float64Array(moved)[1]);
";

#[test]
fn a_transfer_between_entries_leaves_nothing_to_reuse_and_nothing_stale_in_either_buffer() {
    let run = both(SRC_CALLS_THAT_DETACH_AND_TRANSFER);
    assert!(run.stats.typed_native.fills > 0, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

#[test]
fn a_budget_that_runs_out_during_reuse_ends_where_the_interpreter_ends() {
    let source = "
        function bump(x) { return x + 1; }
        function run(a, n) {
            let s = 0;
            for (let i = 0; i < n; i++) { a[i & 7] = bump(i); s += a[(i + 1) & 7] + a[(i * 3) & 7] + a[(i * 5) & 7] + a[(i * 7) & 7]; }
            return s;
        }
        print(run(new Float64Array(64), 560));
    ";
    let interpreter = least_budget(source, |s, b| interpreted(s, b).is_ok());
    let tier = least_budget(source, |s, b| baseline(s, b).is_ok());
    assert_eq!(interpreter, tier);
    // At a budget just below what it needs, both fail the same way, with the same output.
    let below = interpreter - 1;
    let a = interpreted(source, below).err().map(|e| format!("{e:?}"));
    let b = baseline(source, below).err().map(|e| format!("{e:?}"));
    assert_eq!(a, b);
    assert!(a.is_some());
}

// ---- strided windows ------------------------------------------------------------------------------

const SRC_COLUMN_WALK: &str = "
    function fill(m, c, n) { for (let r = 0; r < n; r++) m[r * 256 + c] = r + c * 0.25; return 0; }
    function col(m, c, n) { let s = 0; for (let r = 0; r < n; r++) s += m[r * 256 + c]; return s; }
    const m = new Float64Array(256 * 256);
    for (let c = 0; c < 3; c++) fill(m, c, 256);
    let t = 0;
    for (let c = 0; c < 3; c++) t += col(m, c, 256);
    print(t, m[0], m[1], m[3], m[256], m[257], m[256 * 255 + 2], m[256 * 255 + 3], m[256 * 200 + 1]);
";

#[test]
fn a_column_of_a_large_matrix_is_gathered_as_runs_and_stored_back_as_runs() {
    let run = both(SRC_COLUMN_WALK);
    let stats = &run.stats.typed_native;
    assert!(stats.runs_windows > 0 && stats.runs_images > 0, "{stats:?}");
    assert!(native(&run.stats) > 400, "{:?}", run.stats);
    assert!(
        stats.write_backs > 0 && stats.bytes_written > 0,
        "{stats:?}"
    );
    // Runs of one element out of 256: whatever was staged was a fraction of the 512 KiB.
    assert!(stats.bytes_copied < 200_000, "{stats:?}");
    assert_eq!(stats.write_failures, 0);
}

// Each program is under 2,048 loop iterations in all, counting the one that fills the view with a
// value for each block of it, and each hot function has the 600 or more the tier needs to
// compile it.
const SRC_STRIDE_FORWARD_AND_WRITES: &str = "
    function fwd(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[i * 33]; return s; }
    function put(a, n) { for (let i = 0; i < n; i++) a[i * 33 + 1] = i + 0.5; return 0; }
    const a = new Float64Array(40000);
    for (let b = 0; b < 100; b++) a.fill(b + 0.5, b * 400, (b + 1) * 400);
    print(fwd(a, 650), put(a, 650), a[1], a[34], a[1 + 33 * 649], a[0], a[2], fwd(a, 600));
";

const SRC_STRIDE_REVERSE_ZERO_AND_UNIT: &str = "
    function rev(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[39999 - i * 33]; return s; }
    function zero(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[(i * 0) + 5]; return s; }
    function unit(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[i + 5]; return s; }
    const a = new Float64Array(40000);
    for (let b = 0; b < 100; b++) a.fill(b * 0.25, b * 400, (b + 1) * 400);
    print(rev(a, 650), zero(a, 600), unit(a, 600), rev(a, 40) - 1);
";

const SRC_STRIDE_WRAPPED_AND_NEGATIVE_KEYS: &str = "
    function wrapped(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[(i * 33) % 40000]; return s; }
    function negative(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[-(i * 33)] === undefined ? 1 : 0; return s; }
    const a = new Float64Array(40000);
    for (let b = 0; b < 100; b++) a.fill(b * 0.5 + 1, b * 400, (b + 1) * 400);
    print(wrapped(a, 650), negative(a, 650), wrapped(a, 40) + negative(a, 8));
";

const SRC_STRIDE_THAT_OVERFLOWS_INT32: &str = "
    function wide(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[(i * 1048576) | 0] === undefined ? 1 : 0; return s; }
    function huge(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[i * 134217728] === undefined ? 1 : 0; return s; }
    const a = new Uint8Array(1 << 21);
    for (let i = 0; i < 2; i++) a[i * 1048576] = 9;
    print(wide(a, 900), huge(a, 900), a[0], a[1048576], wide(a, 3));
";

const SRC_STRIDE_NEIGHBOURS: &str = "
    function walk(a, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            s += a[i * 33];
            if (i % 5 === 4) { s += a[i * 33 + 1] + a[i * 33 - 1] + a[i * 33 + 32] + a[i * 33 + 34]; a[i * 33 + 16] = i; }
        }
        return s;
    }
    const a = new Float64Array(40000);
    for (let b = 0; b < 100; b++) a.fill(b * 0.125 + 1, b * 400, (b + 1) * 400);
    print(walk(a, 900), a[16], a[33 + 16], a[33 * 899 + 16], a[33 * 4 + 16], walk(a, 900));
";

const SRC_STRIDE_PAST_THE_END: &str = "
    function beyond(a, n) { let s = 0; for (let i = 0; i < n; i++) s += a[i * 33] === undefined ? 1 : 0; return s; }
    function put(a, n) { for (let i = 0; i < n; i++) a[i * 33] = i + 1; return 0; }
    const small = new Float64Array(8000);
    print(beyond(small, 950), put(small, 950), small[0], small[33], small[33 * 242], small[33 * 243],
        small[7999], beyond(small, 20));
";

/// The strided programs, and for each the accesses generated code must have answered and whether
/// windows of runs must have: a window that is read wrongly misses, and the host answers right,
/// so only a count of what generated code did shows a window that is not working.
fn stride_programs() -> Vec<(&'static str, &'static str, usize, bool)> {
    vec![
        (
            "stride_forward_and_writes",
            SRC_STRIDE_FORWARD_AND_WRITES,
            600,
            true,
        ),
        (
            "stride_reverse_zero_and_unit",
            SRC_STRIDE_REVERSE_ZERO_AND_UNIT,
            250,
            true,
        ),
        (
            "stride_wrapped_and_negative",
            SRC_STRIDE_WRAPPED_AND_NEGATIVE_KEYS,
            100,
            true,
        ),
        (
            "stride_overflowing_int32",
            SRC_STRIDE_THAT_OVERFLOWS_INT32,
            0,
            false,
        ),
        ("stride_neighbours", SRC_STRIDE_NEIGHBOURS, 300, true),
        ("stride_past_the_end", SRC_STRIDE_PAST_THE_END, 0, false),
    ]
}

#[test]
fn strides_of_every_kind_read_and_write_as_the_interpreter_does() {
    for (name, source, least, runs) in stride_programs() {
        let run = both(source);
        let stats = &run.stats.typed_native;
        assert_eq!(stats.write_failures, 0, "{name}");
        assert!(native(&run.stats) >= least, "{name}: {:?}", run.stats);
        assert_eq!(stats.runs_windows > 0, runs, "{name}: {stats:?}");
    }
}

const SRC_STRIDED_ALIASES: &str = "
    const buf = new ArrayBuffer(1 << 18);
    const f = new Float64Array(buf), u8 = new Uint8Array(buf), u16 = new Uint16Array(buf);
    const skew = new Float64Array(buf, 8, 32000);
    function run(f, u8, u16, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            f[i * 33] = i + 0.5;
            u8[i * 264 + 3] = i;
            s += f[i * 33] + u8[i * 264 + 1] + u16[i * 132 + 1];
        }
        return s;
    }
    function two(f, skew, n) {
        let s = 0;
        for (let i = 0; i < n; i++) { skew[i * 33] = i; s += f[i * 33 + 1] + skew[i * 33]; }
        return s;
    }
    const s1 = run(f, u8, u16, 900);
    const s2 = two(f, skew, 900);
    print(s1, s2, f[0], f[33], f[66], f[1], f[34], u8[3], u8[267], u16[1], skew[0], skew[33]);
";

#[test]
fn views_of_other_types_over_the_bytes_of_a_strided_window_are_never_stale() {
    let run = both(SRC_STRIDED_ALIASES);
    let stats = &run.stats.typed_native;
    assert!(native(&run.stats) > 500, "{:?}", run.stats);
    // Two views that reach the same bytes cannot each hold a copy of them in runs.
    assert!(
        stats.runs_demoted > 0 || stats.runs_windows == 0,
        "{stats:?}"
    );
    assert_eq!(stats.write_failures, 0);
}

// One function for each element type, so that no site meets more than one, and two to a program
// to stay under 2,048 loop iterations with enough of each left once the tier has compiled it.
const SRC_STRIDED_NARROW_TYPES: &str = "
    function k0(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i * 40] = i * 0.25; s += a[i * 40]; } return s; }
    function k1(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i * 40] = i * 0.5; s += a[i * 40]; } return s; }
    const out = [];
    { const a = new Float32Array(40000); out.push(k0(a, 1000), a[40], a[41], a[40 * 999]); }
    { const a = new Float16Array(40000); out.push(k1(a, 1000), a[40], a[41], a[40 * 999]); }
    print(out.join(' '));
";

const SRC_STRIDED_BYTE_AND_WIDE_TYPES: &str = "
    function k0(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i * 40] = i * 3 - 200; s += a[i * 40]; } return s; }
    function k1(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i * 40] = -1 - i; s += a[i * 40]; } return s; }
    const out = [];
    { const a = new Uint8ClampedArray(40000); out.push(k0(a, 1000), a[40], a[41], a[40 * 999]); }
    { const a = new Uint32Array(40000); out.push(k1(a, 1000), a[40], a[41], a[40 * 999]); }
    print(out.join(' '));
";

const SRC_STRIDED_INTEGER_TYPES: &str = "
    function k0(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i * 40] = i * 77 - 20000; s += a[i * 40]; } return s; }
    function k1(a, n) { let s = 0; for (let i = 0; i < n; i++) { a[i * 40] = i * 5 - 300; s += a[i * 40]; } return s; }
    const out = [];
    { const a = new Int16Array(40000); out.push(k0(a, 1000), a[40], a[41], a[40 * 999]); }
    { const a = new Int8Array(40000); out.push(k1(a, 1000), a[40], a[41], a[40 * 999]); }
    print(out.join(' '));
";

#[test]
fn every_element_type_reads_and_writes_through_runs_as_the_interpreter_does() {
    // Elements of one byte at this stride are a window the dense copy serves for less, which is
    // the plan's choice and not a failure to find a stride: runs are asserted for the programs
    // the model says should have them, and every program must print what the interpreter does.
    for (source, runs) in [
        (SRC_STRIDED_NARROW_TYPES, true),
        (SRC_STRIDED_BYTE_AND_WIDE_TYPES, true),
        (SRC_STRIDED_INTEGER_TYPES, true),
    ] {
        let run = both(source);
        let stats = &run.stats.typed_native;
        assert_eq!(stats.runs_windows > 0, runs, "{stats:?}");
        assert_eq!(stats.write_failures, 0);
        assert!(native(&run.stats) > 500, "{:?}", run.stats);
    }
}

const SRC_STRIDED_THROWN_CONVERSION: &str = "
    const f = new Float64Array(24000);
    const bad = { valueOf() { throw new Error('no number'); } };
    const sly = { n: 0, valueOf() { f[(this.n++ * 33) % 19000] = -1; return 2.5; } };
    function run(f, n, trip, v) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            f[i * 33] = i === trip ? v : i + 0.25;
            s += f[i * 33];
        }
        return s;
    }
    let caught = '';
    let total = run(f, 640, -1, 0);
    try { run(f, 640, 500, bad); } catch (e) { caught = e.message; }
    total += run(f, 640, 100, sly);
    print(total, caught, f[0], f[33], f[33 * 499], f[33 * 500], f[33 * 501], f[0] + f[33 * 100] + f[33 * 101]);
";

#[test]
fn a_conversion_that_throws_or_writes_in_the_middle_of_a_strided_sweep_changes_nothing_else() {
    let run = both(SRC_STRIDED_THROWN_CONVERSION);
    assert!(native(&run.stats) > 300, "{:?}", run.stats);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

const SRC_STRIDED_TRANSFER: &str = "
    let buf = new ArrayBuffer(40000 * 8);
    let f = new Float64Array(buf);
    let moved = null;
    function mid(i) {
        if (i === 700) moved = buf.transfer();
        if (i === 900) { const g = new Float64Array(moved); g[33 * 10] = 123; }
        return i;
    }
    function run(f, n) {
        let s = 0;
        for (let i = 0; i < n; i++) {
            f[i * 33] = mid(i) + 0.5;
            s += f[i * 33 + 1] + f[i * 33];
        }
        return s;
    }
    let out = '';
    try { out = String(run(f, 1200)); } catch (e) { out = e.constructor.name; }
    print(out, f.length, new Float64Array(moved)[330], new Float64Array(moved)[33 * 699], new Float64Array(moved)[33 * 701]);
";

#[test]
fn a_transfer_in_the_middle_of_a_strided_sweep_is_seen_at_the_next_access() {
    let run = both(SRC_STRIDED_TRANSFER);
    assert_eq!(run.stats.typed_native.write_failures, 0);
}

fn strided_between_entries(poke: &str) -> String {
    // One load an iteration, so that entries span iterations and the stride shows; a call every
    // 97th, which writes the buffer through the path under test and ends the entry, between the
    // entries that end where a window of runs ends.
    format!(
        "
        const buf = new ArrayBuffer(1 << 19);
        const f = new Float64Array(buf), u8 = new Uint8Array(buf), dv = new DataView(buf);
        const f32 = new Float32Array(buf, 0, 8), u16 = new Uint16Array(buf);
        const word = {{ valueOf() {{ u8[(this.n++ * 11) & 255] = 77; return 4.5; }}, n: 0 }};
        for (let b = 0; b < 100; b++) f.fill(b * 0.25 + 1, b * 327, (b + 1) * 327);
        function poke(i) {{ {poke} return i; }}
        function run(f, n) {{
            let s = 0;
            for (let i = 0; i < n; i++) {{
                s += f[i * 33];
                if (i % 97 === 96) f[i * 33 + 2] = poke(i) + s;
            }}
            return s;
        }}
        print(run(f, 1900), u8[0], u8[7], u8[40], f[3], f[5], f[16], f[31], f[33], f[35]);
        "
    )
}

#[test]
fn bytes_staged_as_runs_are_never_used_after_anything_writes_the_buffer_in_between() {
    // Every entry here follows a write, so a window of runs is a gather for the eight accesses
    // before the next one, which the host answers for less: what is asserted is that the
    // answers are the interpreter's however the plan chose, that windows of runs were tried,
    // and that the plan did not go on paying for them.
    let (mut windows, mut copied, mut accesses) = (0, 0, 0);
    for (path, poke) in write_paths() {
        let source = strided_between_entries(&poke);
        let run = both(&source);
        assert_eq!(run.stats.typed_native.write_failures, 0, "{path}");
        windows += run.stats.typed_native.runs_windows;
        copied += run.stats.typed_native.bytes_copied;
        accesses += loads(&run.stats) + stores(&run.stats);
    }
    assert!(windows > 0, "{windows}");
    assert!(accesses > 2000, "{accesses}");
    assert!(copied < 600_000, "{copied}");
}

#[test]
fn a_budget_that_runs_out_during_strided_windows_ends_where_the_interpreter_ends() {
    let source = "
        function bump(x) { return x + 1; }
        function run(f, n) {
            let s = 0;
            for (let i = 0; i < n; i++) { f[i * 33] = bump(i); s += f[i * 33 + 1] + f[i * 33]; }
            return s;
        }
        print(run(new Float64Array(20000), 400));
    ";
    let interp = least_budget(source, |source, budget| interpreted(source, budget).is_ok());
    let tier = least_budget(source, |source, budget| baseline(source, budget).is_ok());
    assert_eq!(tier, interp);
    let (value, printed) = interpreted(source, interp).unwrap();
    let run = baseline(source, interp).unwrap();
    assert_eq!((run.value, run.printed), (value, printed));
}
