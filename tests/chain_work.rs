// SPDX-License-Identifier: BSD-3-Clause
#![cfg(all(feature = "baseline-jit", target_os = "linux", target_arch = "x86_64"))]

use jsc_rs::{baseline::BaselineTier, compiler::compile};
use std::time::Instant;

fn compare(label: &str, source: &str) {
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let expected = code.execute_value(60_000).unwrap();
    let start = Instant::now();
    let value = code.execute_value(60_000).unwrap();
    let interp = start.elapsed();
    assert_eq!(value, expected);
    let mut reference = None;
    for active in [false, true] {
        let mut tier = BaselineTier::new(&code);
        tier.set_active_calls(active);
        assert_eq!(tier.execute_value(60_000).unwrap(), expected);
        let before = tier.stats().clone();
        let exits = tier.exit_writes().exits;
        let start = Instant::now();
        let value = tier.execute_value(60_000).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(value, expected);
        let after = tier.stats();
        let calls = after.direct_call_chain_entries - before.direct_call_chain_entries;
        let poly = after.call_ic_polymorphic_hits - before.call_ic_polymorphic_hits;
        let native = after.native_entries - before.native_entries;
        let inline = after.inlined_call_hits - before.inlined_call_hits;
        assert_eq!(after.active_stack_growths, before.active_stack_growths);
        let returns = after.active_returns - before.active_returns;
        let windows = after.active_windows - before.active_windows;
        let writes = tier.exit_writes().exits - exits;
        let work = [
            calls,
            poly,
            native,
            after.native_call_resumes - before.native_call_resumes,
            after.native_returns - before.native_returns,
            after.native_call_handoffs - before.native_call_handoffs,
        ];
        eprintln!(
            "{label} active={active} interp={interp:?} tier={elapsed:?} calls={calls} poly={poly} windows={windows} fast={returns} writebacks={writes}"
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
        assert_eq!(calls, if label == "recursive" { 288 } else { 320 });
        assert_eq!(inline, 0);
        if let Some((expected_work, full)) = reference {
            assert_eq!(work, expected_work);
            {
                assert_eq!(returns, calls);
                assert_eq!(writes + returns, full);
                assert!(windows <= if label == "recursive" { 16 } else { 4 });
            }
        } else {
            assert_eq!(returns, 0);
            reference = Some((work, writes));
        }
    }
}

#[test]
fn numeric_direct() {
    compare(
        "direct",
        "function add(a,b){return (a+b)%65521} function via(x){for(var i=0;i<80;i++)x=add(x,i);return x} var x=1;for(var j=0;j<4;j++)x=via(x);x;",
    );
}
#[test]
fn numeric_indirect() {
    compare(
        "indirect",
        "function add(a,b){return (a+b)%65521} function via(fn,x){for(var i=0;i<80;i++)x=fn(x,i);return x} var x=1;for(var j=0;j<4;j++)x=via(add,x);x;",
    );
}
#[test]
fn numeric_polymorphic() {
    compare(
        "poly",
        "function add(a,b){return (a+b)%65521} function sub(a,b){return a-b} function via(f,g,x){for(var i=0;i<80;i++){var fn=(i&1)?f:g;x=fn(x,i)}return x} var x=1;for(var j=0;j<4;j++)x=via(add,sub,x);x;",
    );
}
#[test]
fn numeric_recursion() {
    compare(
        "recursive",
        "function sum(n){if(n<=0)return 0;return sum(n-1)+n} var x=0;for(var i=0;i<16;i++)x+=sum(18);x;",
    );
}

#[test]
fn child_exits_keep_exact_pc_and_budget() {
    let source = "function add(a,b){return (a+b)%65521} function via(x){for(var i=0;i<32;i++)x=add(x,i===28?2147483647:i);return x} var x=1;for(var j=0;j<4;j++)x=via(x);x;";
    let code = compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let expected = code.execute_value(5000).unwrap();
    let mut tier = BaselineTier::new(&code);
    for _ in 0..2 {
        assert_eq!(tier.execute_value(5000).unwrap(), expected);
    }
    assert!(tier.stats().active_returns > 0, "{:?}", tier.stats());
    for limit in 230..236 {
        assert_eq!(
            tier.execute_value(limit),
            code.execute_value(limit),
            "budget {limit}"
        );
        assert_eq!(tier.capacity_stats().resident.pins, 0);
    }
    assert!(tier.stats().active_side_exits > 0, "{:?}", tier.stats());
}
