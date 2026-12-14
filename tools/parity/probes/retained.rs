// SPDX-License-Identifier: BSD-3-Clause
//! Pair with JSC-Parity/probes/warm.py. One Context and one retained
//! function per process. Statistics are written outside the timed batch.
use jsc_rs::application::{Context, Primitive};
use std::io::Write;
use std::time::Instant;

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let calls: usize = args[2].parse().unwrap();
    let rounds: i32 = args[3].parse().unwrap();
    let mut app = Context::new(&[], &[], |_, _| unreachable!()).unwrap();
    app.set_scalar_tier(true);
    let source = args[1].encode_utf16().collect::<Vec<_>>();
    let f = app.evaluate(&source, 10_000_000).unwrap();
    for batch in -3..rounds {
        let mut sum = 0.0;
        let start = Instant::now();
        for i in 0..calls {
            let x = Primitive::Number((i % 8 + 1) as f64);
            let v = app.call(&f, &[x], 10_000_000).unwrap();
            sum += v.value().as_scalar().unwrap().as_number().unwrap();
        }
        println!("{batch}\t{}\t{sum}", start.elapsed().as_nanos());
    }
    if let Some(path) = std::env::var_os("RETAINED_STATS") {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .unwrap();
        let s = app.scalar_tier_stats();
        writeln!(
            file,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            args[1], s.compiled, s.declined, s.returns, s.exits, s.budget_exits, s.mapped_bytes
        )
        .unwrap();
    }
}
