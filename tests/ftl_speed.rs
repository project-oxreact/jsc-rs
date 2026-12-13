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
    let units: Vec<_> = "function sum(n){let i=0;let s=0;while(i<n){s=s+i;i=i+1}return s}"
        .encode_utf16()
        .collect();
    let script = compiler::compile(&units).unwrap();
    let stop = AtomicBool::new(false);
    let f = ftl::compile_function(&script, 0, &[Rep::Int32], &stop).unwrap();
    let args = [RuntimeValue::Scalar(ValueBits::from_i32(512))];
    let run = || f.run(&args, 20000, &stop).unwrap();
    let first = run();
    assert_eq!(first.completion, Completion::Return(Scalar::Int32(130816)));
    assert_eq!(first.backedges, 512);
    let mut samples = [0; 7];
    for ns in &mut samples {
        let start = Instant::now();
        for _ in 0..16 {
            assert_eq!(run(), first);
        }
        *ns = start.elapsed().as_nanos() / 16;
    }
    samples.sort_unstable();
    println!(
        "median {} ns/call, {} entries, {} bytecodes, {} backedges",
        samples[3], first.entries, first.steps, first.backedges
    );
}
