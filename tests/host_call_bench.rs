// SPDX-License-Identifier: BSD-3-Clause
// Original Rust test suite (see LICENSE).
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

//! Matched scripts for typed host calls. Ignored by default: run in release
//! with `cargo test --release --features baseline-jit --test host_call_bench
//! -- --ignored --nocapture`. Each case runs the same script and prints the
//! best of a few runs and the counters, so two builds can be compared.

use jsc_rs::baseline::BaselineTier;
use jsc_rs::compiler::{Script, compile};
use jsc_rs::dfg::SpeculatedType;
use jsc_rs::domjit::{Call, Effect, HostFunction, Receiver, Signature, spec};
use jsc_rs::interpreter::RuntimeValue;
use jsc_rs::values::ValueBits;
use std::time::Instant;

const BUDGET: usize = 400_000_000;
const CALLS: u32 = 1_800;

fn int32() -> SpeculatedType {
    spec::of(SpeculatedType::INT32_ONLY)
}

fn add(call: &Call<'_>) -> Result<RuntimeValue, RuntimeValue> {
    let n = |v: &RuntimeValue| v.as_scalar().and_then(|w| w.as_i32()).unwrap_or(0);
    Ok(RuntimeValue::Scalar(ValueBits::from_number_purified(
        f64::from(n(&call.arguments[0])) + f64::from(n(&call.arguments[1])),
    )))
}

fn scalar_add(words: &[ValueBits]) -> Result<ValueBits, RuntimeValue> {
    let n = |word: &ValueBits| word.as_i32().unwrap_or(0);
    Ok(ValueBits::from_number_purified(
        f64::from(n(&words[0])) + f64::from(n(&words[1])),
    ))
}

fn host(name: &str, effect: Effect) -> HostFunction {
    HostFunction {
        name: name.to_owned(),
        length: 2,
        signature: Signature::new(
            Receiver::Any,
            &[int32(), int32()],
            spec::of(SpeculatedType::BYTECODE_NUMBER),
            effect,
        )
        .unwrap(),
        fast: add,
        slow: Some(add),
        scalar: None,
        revocation: None,
    }
}

fn functions() -> Vec<HostFunction> {
    // `typed` runs in place. `opaque` has unknown effects, so every call
    // takes the checked entry point through the generic path.
    let mut scalar = host("scalar", Effect::for_pure());
    scalar.scalar = Some(scalar_add);
    vec![
        host("typed", Effect::for_pure()),
        scalar,
        host("opaque", Effect::default()),
    ]
}

fn script(callee: &str) -> Script {
    // `plain` is the control: the same loop with an inline add and no call.
    let step = if callee == "plain" {
        "(s & 1023) + (i & 7)"
    } else {
        "f(s & 1023, i & 7)"
    };
    let global = if callee == "plain" { "typed" } else { callee };
    let source = format!(
        "const f = globalThis.{global};
         function run(n) {{ let s = 0; for (let i = 0; i < n; i++) s = {step}; return s; }}
         run({CALLS});"
    );
    compile(&source.encode_utf16().collect::<Vec<_>>()).expect("compile")
}

fn best_of(runs: u32, mut once: impl FnMut() -> String) -> (f64, String) {
    let mut best = f64::MAX;
    let mut report = String::new();
    for _ in 0..runs {
        let start = Instant::now();
        report = once();
        best = best.min(start.elapsed().as_secs_f64());
    }
    (best, report)
}

#[test]
#[ignore = "a measurement, not a check"]
fn matched_host_call_scripts() {
    let only = std::env::var("BENCH_CASE").ok();
    for callee in ["plain", "typed", "scalar", "opaque"] {
        if only.as_deref().is_some_and(|name| name != callee) {
            continue;
        }
        let (seconds, report) = best_of(5, || {
            let compiled = script(callee);
            let mut tier = BaselineTier::new(&compiled);
            for f in functions() {
                tier.install_host_function(f);
            }
            tier.execute_value(BUDGET).expect("run");
            let stats = tier.stats();
            let calls = &stats.host_calls;
            format!(
                "settled={} direct={} inline={} exits={} copies={} lookups={}",
                stats.host_call_fast_paths,
                calls.direct,
                calls.inline,
                calls.exits,
                calls.copies,
                calls.lookups
            )
        });
        println!(
            "baseline  {callee:7} {:8.1} ns/call  {report}",
            seconds * 1e9 / f64::from(CALLS)
        );
        let (seconds, report) = best_of(5, || {
            let run = script(callee)
                .execute_with_host_functions(BUDGET, &functions(), |_| Ok(()))
                .expect("run");
            let calls = &run.stats;
            format!(
                "inline={} exits={} copies={} lookups={} allocs={}",
                calls.inline, calls.exits, calls.copies, calls.lookups, calls.allocations
            )
        });
        println!(
            "interp    {callee:7} {:8.1} ns/call  {report}",
            seconds * 1e9 / f64::from(CALLS)
        );
    }
}
