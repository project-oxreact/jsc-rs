// SPDX-License-Identifier: BSD-3-Clause
//! A worker that spins on a refused `Atomics.compareExchange` is polling, as
//! one that spins on `Atomics.load` is. It must not spend its whole
//! instruction budget before the agent that holds the lock runs again, however
//! fast an instruction is. Only a release build is fast enough for the budget
//! to run out without the back-off:
//!
//! ```text
//! cargo test --release --all-features --test parity2_05_agent_exchange_poll
//! ```

use jsc_rs::compiler;

/// The main agent holds the lock far longer than an unthrottled worker needs
/// to run through its budget.
fn source(kind: &str, zero: &str, one: &str) -> String {
    format!(
        "let a=$.agent,sab=new SharedArrayBuffer(16),v=new {kind}(sab);v[0]={one};\
         a.start(`$.agent.receiveBroadcast(b=>{{let v=new {kind}(b);Atomics.store(v,1,{one});\
         let n=0;while(Atomics.compareExchange(v,0,{zero},{one})!=={zero})n++;$.agent.report(n)}})`);\
         a.broadcast(sab);while(Atomics.load(v,1)==={zero})a.sleep(1);\
         a.sleep(1000);Atomics.store(v,0,{zero});\
         let r=null;for(let i=0;i<2000&&r===null;i++){{r=a.getReport();if(r===null)a.sleep(1)}}\
         print(r)"
    )
}

fn output(source: &str) -> String {
    let script = compiler::compile(&source.encode_utf16().collect::<Vec<_>>()).unwrap();
    let mut lines = vec![];
    script
        .execute_value_with_output(2_000_000, |args| {
            let line = args.iter().map(ToString::to_string).collect::<Vec<_>>();
            lines.push(line.join(" "));
        })
        .unwrap_or_else(|error| panic!("{error:?}"));
    lines.join("\n")
}

#[test]
fn refused_exchange_outlasts_the_lock_holder() {
    for (kind, zero, one) in [("Int32Array", "0", "1"), ("BigInt64Array", "0n", "1n")] {
        // The worker reports how many exchanges were refused. Backing off
        // keeps that far below what a second of spinning would reach.
        let refused: u64 = output(&source(kind, zero, one)).parse().unwrap();
        assert!(refused < 150_000, "{kind}: {refused} refused exchanges");
    }
}
