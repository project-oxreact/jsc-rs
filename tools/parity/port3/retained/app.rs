// SPDX-License-Identifier: BSD-3-Clause
//! One retained Application function per process. See bench.py for the protocol.
use jsc_rs::application::{Context, Primitive};
use std::cell::Cell;
use std::time::Instant;

const BUDGET: usize = 10_000_000;

fn main() {
    let args: Vec<_> = std::env::args().collect();
    assert_eq!(args.len(), 8);
    let arity: usize = args[2].parse().unwrap();
    let calls: usize = args[3].parse().unwrap();
    let warmups: usize = args[4].parse().unwrap();
    let rounds: usize = args[5].parse().unwrap();
    let expected: u64 = args[6].parse().unwrap();
    let callbacks: usize = args[7].parse().unwrap();
    assert!(arity <= 3 && calls > 0 && warmups > 0 && rounds > 0);

    let setup = std::env::var_os("JSCRS_BENCH_SETUP").map(|_| Instant::now());
    let effects = Cell::new(0);
    let mut app = Context::new(&[("host", 0)], &[], |_, values| {
        assert_eq!(values.len(), arity);
        effects.set(effects.get() + 1);
        let mut result = 1.;
        for (value, weight) in values.iter().zip([1., 10., 100.]) {
            result += weight * value.as_scalar().unwrap().as_number().unwrap();
        }
        Ok(Primitive::Number(result))
    })
    .unwrap();
    let source = args[1].encode_utf16().collect::<Vec<_>>();
    let before = setup.map(|_| Instant::now());
    let function = app.evaluate(&source, BUDGET).unwrap();
    if let (Some(start), Some(before)) = (setup, before) {
        eprintln!(
            "driver setup_ns={} evaluate_ns={}",
            (before - start).as_nanos(),
            before.elapsed().as_nanos()
        );
    }
    let inputs: [[Primitive; 3]; 8] = std::array::from_fn(|i| {
        std::array::from_fn(|j| Primitive::Number((1 + i + 10 * j) as f64))
    });

    let mut consume = std::time::Duration::ZERO;
    for batch in 0..warmups + rounds {
        effects.set(0);
        let mut sum = 0.;
        let start = (batch >= warmups).then(Instant::now);
        for i in 0..calls {
            let value = app
                .call(&function, &inputs[i % 8][..arity], BUDGET)
                .unwrap();
            let read = setup.map(|_| Instant::now());
            sum += value.value().as_scalar().unwrap().as_number().unwrap();
            if let Some(start) = read {
                consume += start.elapsed();
            }
        }
        let elapsed = start.map_or(0, |t| t.elapsed().as_nanos());
        assert_eq!(sum, expected as f64, "batch {batch}");
        assert_eq!(effects.get(), callbacks, "batch {batch}");
        println!("{batch}\t{elapsed}\t{sum}\t{}", effects.get());
    }
    if setup.is_some() {
        eprintln!("driver consume_ns={}", consume.as_nanos());
    }
}
