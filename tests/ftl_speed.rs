// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{
    compiler,
    ftl::{self, Completion, Rep, Scalar},
    interpreter::RuntimeValue,
    values::ValueBits,
};
use std::{sync::atomic::AtomicBool, time::Instant};

#[test]
#[ignore = "bounded release measurement, run explicitly"]
fn native_loop() {
    measure(
        "sum",
        "function sum(n){let i=0;let s=0;while(i<n){s=s+i;i=i+1}return s}",
        512,
        None,
        Scalar::Int32(130816),
        512,
    );
    measure(
        "nested",
        "function f(n){var s=0;var j=0;for(var i=0;i<n;i++){for(j=0;j<n;j++){if(j<i)s++;else s--}}return s}",
        16,
        None,
        Scalar::Int32(-16),
        272,
    );
    measure(
        "double sum",
        "function f(n,b){var x=0;for(var i=0;i<n;i++)x=x+b;return x}",
        512,
        Some(0.25),
        Scalar::double(128.),
        512,
    );
    measure(
        "mixed branch",
        "function f(n,b){var x=0;for(var i=0;i<n;i++){if(i<b)x=x+0.5;else x=x-0.25}return x}",
        512,
        Some(255.5),
        Scalar::double(64.),
        512,
    );
}

// Pair timings on the same sealed image. Both modes check the same
// cancellation flag. Scheduling and frequency vary, so only assert
// semantic and accounting invariants, never a wall-clock threshold.
fn measure(label: &str, source: &str, n: i32, extra: Option<f64>, expected: Scalar, edges: usize) {
    let units: Vec<_> = source.encode_utf16().collect();
    let script = compiler::compile(&units).unwrap();
    let stop = AtomicBool::new(false);
    let mut args = vec![RuntimeValue::Scalar(ValueBits::from_i32(n))];
    let mut signature = vec![Rep::Int32];
    if let Some(x) = extra {
        args.push(RuntimeValue::Scalar(ValueBits::encode_double(x).unwrap()));
        signature.push(Rep::Double);
    }
    let f = ftl::compile_function(&script, 0, &signature, &stop).unwrap();
    let run = |batched| {
        if batched {
            f.run(&args, 20000, &stop).unwrap()
        } else {
            f.run_with_poll(&args, 20000, || {
                stop.load(std::sync::atomic::Ordering::Acquire)
            })
            .unwrap()
        }
    };
    let first = [run(false), run(true)];
    for (result, interval) in first.iter().zip([1, ftl::POLL_INTERVAL]) {
        assert_eq!(result.completion, Completion::Return(expected));
        assert_eq!(result.backedges, edges);
        assert_eq!(result.entries, 1 + edges / interval);
        assert_eq!(result.steps, first[0].steps);
        assert_eq!(result.remaining, first[0].remaining);
    }
    let mut samples = [[0; 2]; 7];
    for (sample, pair) in samples.iter_mut().enumerate() {
        for mode in [sample % 2, 1 - sample % 2] {
            let start = Instant::now();
            for _ in 0..16 {
                assert_eq!(run(mode == 1), first[mode]);
            }
            pair[mode] = start.elapsed().as_nanos() / 16;
        }
    }
    for (mode, result) in first.iter().enumerate() {
        let mut times = samples.map(|pair| pair[mode]);
        times.sort_unstable();
        println!(
            "{label} median {} ns/call, {} entries, {} bytecodes, {} backedges",
            times[3], result.entries, result.steps, result.backedges
        );
    }
}
