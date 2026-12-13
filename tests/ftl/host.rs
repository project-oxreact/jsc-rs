// SPDX-License-Identifier: BSD-3-Clause
use super::*;
use jsc_rs::{
    interpreter::Error,
    modules::{self, Evaluation},
};
use std::collections::HashMap;

const SUM: &str = "function sum(n){let i=0;let s=0;while(i<n){s=s+i;i=i+1}return s}";

#[test]
fn print_failure_preserves_native_counters_and_stops_effects() {
    let s = script(&format!("{SUM} print(sum(550));print(sum(4))"));
    let mut tier = ftl::FtlTier::new(&s);
    let mut calls = 0;
    let result = tier.execute_value_with_output_result(10000, |args| {
        assert_eq!(args, &[int(150975)]);
        calls += 1;
        Err(Error::Quit)
    });
    assert!(matches!(result, Err(Error::Quit)));
    assert_eq!(
        (calls, tier.stats().native_returns, tier.stats().osr_entries),
        (1, 1, 1)
    );
}

#[test]
fn promise_callbacks_promote_but_dynamic_code_stays_separate() {
    let src = format!(
        "{SUM}
        Promise.resolve(550).then(sum).then(x=>print(x));
        print(Function('n','let i=0;while(i<n){{i=i+1}}return -i')(565));
        print(1)"
    );
    let s = script(&src);
    let mut tier = ftl::FtlTier::new(&s);
    let mut output = Vec::new();
    tier.execute_with_output(24000, |args| output.push(args[0].to_number()))
        .unwrap();
    assert_eq!(output, [-565., 1., 150975.]);
    assert_eq!(
        (
            tier.stats().compiled,
            tier.stats().osr_entries,
            tier.stats().native_returns
        ),
        (1, 1, 1)
    );
    assert!(tier.compiled(0).is_some());
}

#[test]
fn ordinary_module_helper_promotes_across_await() {
    let helper = format!("export {SUM}");
    let sources = HashMap::from([
        (
            "main.js",
            "import {sum} from './math.js';print(await sum(550));print(sum(4))",
        ),
        ("math.js", helper.as_str()),
    ]);
    let graph = modules::link("main.js", &sources)
        .unwrap()
        .compile_async()
        .unwrap();
    let mut out = Vec::new();
    let (result, stats) = graph.execute_with_ftl_output_result(15000, |args| {
        out.push(args[0].to_number());
        Ok(())
    });
    assert!(matches!(result, Ok(Evaluation::Fulfilled(_))), "{result:?}");
    assert_eq!(out, [150975., 6.]);
    assert_eq!(
        (stats.compiled, stats.osr_entries, stats.native_returns),
        (1, 1, 2),
        "{stats:?}"
    );
}

#[test]
fn preserve_module_rejection_and_pending_jobs() {
    for (source, rejected) in [
        ("await Promise.reject(41)", true),
        ("await new Promise(()=>{})", false),
    ] {
        let sources = HashMap::from([("main.js", source)]);
        let graph = modules::link("main.js", &sources)
            .unwrap()
            .compile_async()
            .unwrap();
        let (result, stats) = graph.execute_with_ftl_output_result(1000, |_| panic!());
        match result.unwrap() {
            Evaluation::Rejected(reason) if rejected => assert_eq!(reason, int(41)),
            Evaluation::Pending if !rejected => (),
            other => panic!("{other:?}"),
        }
        assert_eq!(stats.machine_entries, 0);
    }
}
