// SPDX-License-Identifier: BSD-3-Clause
//! Force only the VM's warm-up opportunity. Feedback, identity tests,
//! native publication, stack and budget checks all run normally.
use super::*;
use crate::{compiler, tiering::Event};
use std::time::Instant;

const SOURCE: &str = "
function plus(x){return x+1}
function minus(x){return x-3}
function third(x){return x+2}
function fourth(x){return x-2}
function loop(h,n,s){for(var i=0;i<n;i++)s=h(s);return s}
var s=0;
for(var i=0;i<8;i++)s=loop(i%2?plus:minus,4,s);
print(s);
for(var j=0;j<70;j++)s=loop(j%2?plus:minus,20,s);
print(s);
for(var k=0;k<3;k++)s=loop(third,2,s);
loop(fourth,2,s)";

fn sample(mode: &str) {
    let script = compiler::compile(&SOURCE.encode_utf16().collect::<Vec<_>>()).unwrap();
    for counter in script.function_warm_up() {
        for _ in 0..128 {
            counter.observe(Event::Entry, 0);
            if counter.opportunity().is_some() {
                break;
            }
        }
        assert!(counter.opportunity().is_some());
    }
    let mut tier = match mode {
        "vm" => None,
        "mono" => Some(FtlTier::monomorphic(&script)),
        "poly" => Some(FtlTier::new(&script)),
        _ => unreachable!(),
    };
    let mut marks = Vec::with_capacity(2);
    let mut start = Instant::now();
    let mark = |args: &[RuntimeValue]| {
        marks.push((args[0].to_number(), start.elapsed().as_nanos()));
        start = Instant::now();
    };
    let output = if let Some(tier) = &mut tier {
        tier.execute_with_output(55000, mark)
    } else {
        script.execute_value_with_output(55000, mark)
    }
    .unwrap();
    assert_eq!(output.to_number(), -1424.);
    assert_eq!([marks[0].0, marks[1].0], [-32., -1432.]);
    let st = tier.as_ref().map(|t| t.stats().clone()).unwrap_or_default();
    assert_eq!(st.errors, 0);
    assert_eq!(
        st.guarded_attempts,
        st.guarded_entries + st.inline_handbacks
    );
    if mode == "poly" {
        assert_eq!(st.guarded_entries, 78);
        assert!(st.polymorphic_entries > 70 && st.megamorphic_sites == 1);
        assert_eq!(st.inline_retired, 3);
    }
    if mode == "mono" {
        assert_eq!(st.polymorphic_entries, 0);
        assert!(st.inline_handbacks >= 78);
    }
    eprintln!(
        "{mode} cold={} warm={} attempts={} native={} guarded={} handbacks={} admitted={} retired={} bytes={} inline={} instructions={} resident={}",
        marks[0].1,
        marks[1].1,
        st.guarded_attempts,
        st.native_calls,
        st.guarded_entries,
        st.inline_handbacks,
        st.inlined_sites,
        st.inline_retired,
        st.code_bytes,
        st.inline_bytes,
        st.inline_instructions,
        st.resident_bytes
    );
}
#[test]
#[ignore = "bounded release timing"]
fn measure_vm() {
    sample("vm")
}
#[test]
#[ignore = "bounded release timing"]
fn measure_mono() {
    sample("mono")
}
#[test]
#[ignore = "bounded release timing"]
fn measure_poly() {
    sample("poly")
}
